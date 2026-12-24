use crate::config::{AppConfig, BackgroundTone, SortMode};
use crate::icons::{
    self, action_btn, ctx_menu_item, ctx_menu_sep, icon_btn, icon_btn_enabled, icon_btn_holdable,
    photex_tooltip, separator_v, sharp_index_slider, sharp_zoom_slider, small_icon_btn,
    text_toggle_btn, titlebar_win_btn, Icon, ACCENT_SKY, BG, INFO_TEXT, LINE, LINE2, PANEL,
    PANEL2, PANEL_GLASS, SUB, TEXT,
};
use crate::loader::{list_sibling_images, ChannelMask, LoadedImage, MediaKind, SUPPORTED_EXTS};
use crate::viewer::{
    create_checker_textures, render_image_viewport, CropState, SyncBasis, ViewCamera,
};
use eframe::egui::{
    self, Align, Color32, CursorIcon, Layout, Pos2, Rect, ResizeDirection, Rounding, Sense, Stroke,
    TextureHandle, Vec2, ViewportCommand,
};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
mod win_cursor {
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    extern "system" {
        fn GetCursorPos(lp_point: *mut Point) -> i32;
    }
    pub fn cursor_screen_pos_px() -> Option<(f32, f32)> {
        let mut pt = Point { x: 0, y: 0 };
        let ok = unsafe { GetCursorPos(&mut pt) };
        if ok != 0 {
            Some((pt.x as f32, pt.y as f32))
        } else {
            None
        }
    }
}

fn is_pointer_on_right_half(ctx: &egui::Context) -> Option<bool> {
    #[cfg(target_os = "windows")]
    {
        if let (Some((cx_px, _)), Some(inner)) = (
            win_cursor::cursor_screen_pos_px(),
            ctx.input(|i| i.viewport().inner_rect),
        ) {
            let ppp = ctx.pixels_per_point().max(0.5);
            let cx_pt = cx_px / ppp;
            return Some(cx_pt > inner.center().x);
        }
    }
    let pos = ctx.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.hover_pos()))?;
    let screen = ctx.screen_rect();
    Some(pos.x > screen.center().x)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaneSide {
    Left,
    Right,
}

impl PaneSide {
    fn toggle(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

struct Pane {
    id: &'static str,
    image: Option<LoadedImage>,
    texture: Option<TextureHandle>,
    frame_index: usize,
    applied_frame: usize,
    applied_mask: ChannelMask,
    applied_filter: crate::config::FilterMode,
    gif_playing: bool,
    gif_last_tick: Instant,
    camera: ViewCamera,
    siblings: Vec<PathBuf>,
    sibling_index: Option<usize>,
    last_viewport: Rect,
    _watcher: Option<RecommendedWatcher>,
    reload_rx: Option<Receiver<()>>,
    pending_reload_at: Option<Instant>,
    reload_retries: u8,
}

impl Pane {
    fn new(id: &'static str, filter: crate::config::FilterMode) -> Self {
        Self {
            id,
            image: None,
            texture: None,
            frame_index: 0,
            applied_frame: 0,
            applied_mask: ChannelMask::default(),
            applied_filter: filter,
            gif_playing: true,
            gif_last_tick: Instant::now(),
            camera: ViewCamera::default(),
            siblings: Vec::new(),
            sibling_index: None,
            last_viewport: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)),
            _watcher: None,
            reload_rx: None,
            pending_reload_at: None,
            reload_retries: 0,
        }
    }

    fn current_dims(&self) -> Option<(u32, u32)> {
        let img = self.image.as_ref()?;
        let f = img.frame(self.frame_index);
        Some((f.width, f.height))
    }

    fn load_loaded_image(
        &mut self,
        ctx: &egui::Context,
        loaded: LoadedImage,
        mask: ChannelMask,
        filter: crate::config::FilterMode,
        sort_mode: SortMode,
        preserve_camera: bool,
    ) {
        self.frame_index = 0;
        self.applied_frame = 0;
        self.gif_playing = matches!(loaded.kind, MediaKind::AnimatedGif);
        self.gif_last_tick = Instant::now();

        let color_img = loaded.to_color_image(0, mask);
        let opts = egui::TextureOptions {
            magnification: filter.to_egui(),
            minification: filter.to_egui(),
            ..Default::default()
        };
        self.texture = Some(ctx.load_texture(format!("photex_{}", self.id), color_img, opts));
        self.applied_mask = mask;
        self.applied_filter = filter;

        if !preserve_camera {
            self.camera = ViewCamera::default();
            if let Some(p) = &loaded.path {
                self.setup_watcher(ctx, p);
                self.refresh_siblings(p, sort_mode);
            } else {
                self._watcher = None;
                self.reload_rx = None;
                self.siblings.clear();
                self.sibling_index = None;
            }
        }
        self.image = Some(loaded);
    }

    fn load_file(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        mask: ChannelMask,
        filter: crate::config::FilterMode,
        sort_mode: SortMode,
        preserve_camera: bool,
    ) -> Result<(), String> {
        let loaded = LoadedImage::load_from_path(path)?;
        self.load_loaded_image(ctx, loaded, mask, filter, sort_mode, preserve_camera);
        Ok(())
    }

    fn setup_watcher(&mut self, ctx: &egui::Context, path: &Path) {
        self._watcher = None;
        self.reload_rx = None;
        self.pending_reload_at = None;

        let Some(parent) = path.parent() else { return };
        let target_name = path.file_name().map(|n| n.to_os_string());
        let (tx, rx) = mpsc::channel();
        let ctx_clone = ctx.clone();

        if let Ok(mut watcher) = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                let is_modify = matches!(ev.kind, EventKind::Modify(_) | EventKind::Create(_));
                if is_modify {
                    let matched = ev
                        .paths
                        .iter()
                        .any(|p| p.file_name().map(|n| n.to_os_string()) == target_name);
                    if matched {
                        let _ = tx.send(());
                        ctx_clone.request_repaint();
                    }
                }
            }
        }) {
            if watcher.watch(parent, RecursiveMode::NonRecursive).is_ok() {
                self._watcher = Some(watcher);
                self.reload_rx = Some(rx);
            }
        }
    }

    fn refresh_siblings(&mut self, current: &Path, sort_mode: SortMode) {
        self.siblings = list_sibling_images(current, sort_mode);
        self.sibling_index = self.siblings.iter().position(|p| p == current);
    }

    fn advance_gif_if_needed(&mut self, ctx: &egui::Context) {
        let Some(img) = &self.image else { return };
        if img.kind != MediaKind::AnimatedGif || !self.gif_playing || img.frame_count() <= 1 {
            return;
        }
        let delay = Duration::from_millis(img.frame(self.frame_index).delay_ms.max(20) as u64);
        let elapsed = self.gif_last_tick.elapsed();
        if elapsed >= delay {
            self.frame_index = (self.frame_index + 1) % img.frame_count();
            self.gif_last_tick = Instant::now();
            let next_delay =
                Duration::from_millis(img.frame(self.frame_index).delay_ms.max(20) as u64);
            ctx.request_repaint_after(next_delay);
        } else {
            ctx.request_repaint_after(delay.saturating_sub(elapsed));
        }
    }

    fn sync_texture_if_needed(
        &mut self,
        ctx: &egui::Context,
        mask: ChannelMask,
        filter: crate::config::FilterMode,
    ) {
        let Some(img) = &self.image else { return };
        if self.applied_mask != mask
            || self.applied_filter != filter
            || self.applied_frame != self.frame_index
        {
            let color_img = img.to_color_image(self.frame_index, mask);
            let opts = egui::TextureOptions {
                magnification: filter.to_egui(),
                minification: filter.to_egui(),
                ..Default::default()
            };
            self.texture = Some(ctx.load_texture(format!("photex_{}", self.id), color_img, opts));
            self.applied_mask = mask;
            self.applied_filter = filter;
            self.applied_frame = self.frame_index;
        }
    }

    fn poll_hot_reload(
        &mut self,
        ctx: &egui::Context,
        mask: ChannelMask,
        filter: crate::config::FilterMode,
        sort_mode: SortMode,
    ) -> Option<String> {
        if let Some(rx) = &self.reload_rx {
            let mut triggered = false;
            while rx.try_recv().is_ok() {
                triggered = true;
            }
            if triggered {
                self.pending_reload_at = Some(Instant::now() + Duration::from_millis(120));
                self.reload_retries = 0;
            }
        }

        if let Some(due) = self.pending_reload_at {
            if Instant::now() >= due {
                self.pending_reload_at = None;
                if let Some(path) = self.image.as_ref().and_then(|i| i.path.clone()) {
                    match self.load_file(ctx, &path, mask, filter, sort_mode, true) {
                        Ok(()) => return Some("画像を再読み込みしました".to_string()),
                        Err(_) if self.reload_retries < 3 => {
                            self.reload_retries += 1;
                            self.pending_reload_at =
                                Some(Instant::now() + Duration::from_millis(180));
                            ctx.request_repaint_after(Duration::from_millis(190));
                        }
                        Err(_) => {}
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
        }
        None
    }
}

pub struct PhotexApp {
    config: AppConfig,
    checker_dark_tex: TextureHandle,
    checker_light_tex: TextureHandle,
    left: Pane,
    right: Pane,
    active_pane: PaneSide,
    bar_target_pane: PaneSide,
    channel_mask: ChannelMask,
    compare_open: bool,
    sync_enabled: bool,
    sync_basis: SyncBasis,
    crop: CropState,
    crop_pane: PaneSide,
    show_shortcuts: bool,
    fullscreen: bool,
    fs_top_visible: bool,
    fs_bottom_visible: bool,
    status_toast: Option<(String, Instant)>,
    initial_file: Option<PathBuf>,
    zoom_input_buf: String,
    zoom_input_editing: bool,
    zoom_input_just_opened: bool,
}

impl PhotexApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: AppConfig,
        initial_file: Option<PathBuf>,
    ) -> Self {
        icons::apply_photex_style(&cc.egui_ctx);
        let (checker_dark_tex, checker_light_tex) = create_checker_textures(&cc.egui_ctx);
        let filter = config.filter_mode;
        Self {
            config,
            checker_dark_tex,
            checker_light_tex,
            left: Pane::new("left", filter),
            right: Pane::new("right", filter),
            active_pane: PaneSide::Left,
            bar_target_pane: PaneSide::Left,
            channel_mask: ChannelMask::default(),
            compare_open: false,
            sync_enabled: true,
            sync_basis: SyncBasis::WindowSize,
            crop: CropState::default(),
            crop_pane: PaneSide::Left,
            show_shortcuts: false,
            fullscreen: false,
            fs_top_visible: false,
            fs_bottom_visible: false,
            status_toast: None,
            initial_file,
            zoom_input_buf: String::new(),
            zoom_input_editing: false,
            zoom_input_just_opened: false,
        }
    }

    fn effective_bar_target(&self) -> PaneSide {
        if self.compare_open && !self.sync_enabled {
            self.bar_target_pane
        } else {
            PaneSide::Left
        }
    }

    fn pane(&self, side: PaneSide) -> &Pane {
        match side {
            PaneSide::Left => &self.left,
            PaneSide::Right => &self.right,
        }
    }

    fn pane_mut(&mut self, side: PaneSide) -> &mut Pane {
        match side {
            PaneSide::Left => &mut self.left,
            PaneSide::Right => &mut self.right,
        }
    }

    fn sync_from_side(&mut self, side: PaneSide, ppp: f32) {
        if !self.compare_open || !self.sync_enabled {
            return;
        }
        match side {
            PaneSide::Left => {
                Self::sync_camera_from_to(&self.left, &mut self.right, self.sync_basis, ppp)
            }
            PaneSide::Right => {
                Self::sync_camera_from_to(&self.right, &mut self.left, self.sync_basis, ppp)
            }
        }
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.status_toast = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
    }

    fn open_file_dialog(&mut self, ctx: &egui::Context, side: PaneSide) {
        let dialog = rfd::FileDialog::new()
            .add_filter("画像ファイル", SUPPORTED_EXTS)
            .add_filter("すべてのファイル", &["*"]);
        if let Some(path) = dialog.pick_file() {
            self.load_into_pane(ctx, &path, side);
        }
    }

    fn load_into_pane(&mut self, ctx: &egui::Context, path: &Path, side: PaneSide) {
        let mask = self.channel_mask;
        let filter = self.config.filter_mode;
        let sort = self.config.sort_mode;
        if self.crop.active && self.crop_pane == side {
            self.crop.active = false;
        }
        let res = self.pane_mut(side).load_file(ctx, path, mask, filter, sort, false);
        match res {
            Ok(()) => {
                self.active_pane = side;
                if side == PaneSide::Left {
                    if let Some(img) = &self.left.image {
                        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
                            "{} - Photex",
                            img.file_name
                        )));
                    }
                }
            }
            Err(e) => self.toast(e),
        }
    }

    fn paste_from_clipboard(&mut self, ctx: &egui::Context, side: PaneSide) {
        let Ok(mut cb) = arboard::Clipboard::new() else {
            self.toast("クリップボードにアクセスできません");
            return;
        };

        // 1. まずテキストとしてパス貼り付けを試行（前後の引用符 " を考慮）
        if let Ok(text) = cb.get_text() {
            let trimmed = text.trim();
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| trimmed.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(trimmed)
                .trim();

            if !unquoted.is_empty() {
                let p = Path::new(unquoted);
                if p.is_file() {
                    self.load_into_pane(ctx, p, side);
                    return;
                }
            }
        }

        // 2. 画像データの貼り付けを試行
        if let Ok(img) = cb.get_image() {
            let loaded = LoadedImage::from_clipboard_rgba(
                img.width as u32,
                img.height as u32,
                img.bytes.into_owned(),
            );
            if self.crop.active && self.crop_pane == side {
                self.crop.active = false;
            }
            let mask = self.channel_mask;
            let filter = self.config.filter_mode;
            let sort = self.config.sort_mode;
            self.pane_mut(side)
                .load_loaded_image(ctx, loaded, mask, filter, sort, false);
            self.active_pane = side;
            self.toast("クリップボードから画像を読み込みました");
            return;
        }

        self.toast("貼り付け可能な画像またはファイルパスがありません");
    }

    fn toggle_crop_for_pane(&mut self, side: PaneSide) {
        let Some((w, h)) = self.pane(side).current_dims() else {
            return;
        };
        if self.crop.active && self.crop_pane == side {
            self.crop.active = false;
        } else {
            self.crop_pane = side;
            self.crop.active = true;
            self.pane_mut(side).camera.rotation_rad = 0.0;
            self.crop.reset_to_image(w, h);
        }
    }

    fn navigate_sibling(&mut self, ctx: &egui::Context, side: PaneSide, delta: isize) {
        let pane = self.pane(side);
        if pane.siblings.is_empty() {
            return;
        }
        let len = pane.siblings.len() as isize;
        let cur = pane.sibling_index.unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(len) as usize;
        if let Some(path) = pane.siblings.get(next).cloned() {
            self.load_into_pane(ctx, &path, side);
        }
    }

    fn copy_pane_image(&mut self, side: PaneSide) {
        let (rgba, w, h) = {
            let pane = self.pane(side);
            let Some(img) = &pane.image else { return };
            let f = img.frame(pane.frame_index);
            if self.crop.active && self.crop_pane == side {
                let (x, y, cw, ch) = self.crop.as_u32(f.width, f.height);
                (img.crop_rgba(pane.frame_index, x, y, cw, ch), cw, ch)
            } else {
                (f.rgba.clone(), f.width, f.height)
            }
        };
        self.copy_rgba_to_clipboard(rgba, w, h);
    }

    fn copy_rgba_to_clipboard(&mut self, rgba: Vec<u8>, width: u32, height: u32) {
        match arboard::Clipboard::new() {
            Ok(mut cb) => {
                let img_data = arboard::ImageData {
                    width: width as usize,
                    height: height as usize,
                    bytes: rgba.into(),
                };
                match cb.set_image(img_data) {
                    Ok(()) => self.toast("画像をコピーしました"),
                    Err(e) => self.toast(format!("コピー失敗: {e}")),
                }
            }
            Err(e) => self.toast(format!("クリップボードエラー: {e}")),
        }
    }

    fn copy_path_to_clipboard(&mut self, side: PaneSide) {
        let Some(path) = self.pane(side).image.as_ref().and_then(|i| i.path.clone()) else {
            return;
        };
        let path_str = path.to_string_lossy().into_owned();
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if cb.set_text(path_str).is_ok() {
                self.toast("パスをコピーしました");
            }
        }
    }

    fn reveal_in_explorer(&mut self, side: PaneSide) {
        let Some(path) = self.pane(side).image.as_ref().and_then(|i| i.path.clone()) else {
            return;
        };

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let abs = std::fs::canonicalize(&path).unwrap_or(path);
            let mut s = abs.to_string_lossy().replace('/', "\\");
            if let Some(stripped) = s.strip_prefix(r"\\?\") {
                s = stripped.to_string();
            }
            let _ = Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{s}\""))
                .spawn();
        }
        #[cfg(not(target_os = "windows"))]
        {
            if let Some(parent) = path.parent() {
                let _ = Command::new("xdg-open").arg(parent).spawn();
            }
        }
    }

    fn save_cropped_image(&mut self) {
        let side = self.crop_pane;
        let (frame_idx, img_w, img_h, stem, dir) = {
            let pane = self.pane(side);
            let Some(img) = &pane.image else { return };
            let f = img.frame(pane.frame_index);
            let stem = img
                .path
                .as_ref()
                .and_then(|p| p.file_stem())
                .and_then(|s| s.to_str())
                .unwrap_or("cropped")
                .to_string();
            let dir = img.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf());
            (pane.frame_index, f.width, f.height, stem, dir)
        };

        let (x, y, w, h) = self.crop.as_u32(img_w, img_h);
        let default_name = format!("{stem}_crop.png");

        let mut dialog = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("PNG", &["png"])
            .add_filter("JPEG", &["jpg", "jpeg"])
            .add_filter("WebP", &["webp"])
            .add_filter("TGA", &["tga"])
            .add_filter("BMP", &["bmp"]);
        if let Some(d) = dir {
            dialog = dialog.set_directory(d);
        }

        if let Some(save_path) = dialog.save_file() {
            let cropped = {
                let Some(img) = &self.pane(side).image else { return };
                img.crop_rgba(frame_idx, x, y, w, h)
            };
            let Some(buf) = image::RgbaImage::from_raw(w, h, cropped) else {
                self.toast("トリミングデータの生成に失敗しました");
                return;
            };
            let ext = save_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("png")
                .to_ascii_lowercase();
            let res = if ext == "jpg" || ext == "jpeg" {
                image::DynamicImage::ImageRgba8(buf).to_rgb8().save(&save_path)
            } else {
                buf.save(&save_path)
            };
            match res {
                Ok(()) => {
                    self.toast(format!("保存しました ({w}×{h})"));
                    self.crop.active = false;
                }
                Err(e) => self.toast(format!("保存失敗: {e}")),
            }
        }
    }

    fn sync_camera_from_to(src: &Pane, dst: &mut Pane, basis: SyncBasis, ppp: f32) {
        let (Some((sw, sh)), Some((dw, dh))) = (src.current_dims(), dst.current_dims()) else {
            return;
        };
        dst.camera.rotation_rad = src.camera.rotation_rad;
        let s_size = Vec2::new(sw as f32, sh as f32);
        let d_size = Vec2::new(dw as f32, dh as f32);

        match basis {
            SyncBasis::WindowSize => {
                let s_fit = src.camera.calc_fit_zoom(src.last_viewport, sw, sh, ppp);
                let d_fit = dst.camera.calc_fit_zoom(dst.last_viewport, dw, dh, ppp);
                let rel_zoom = src.camera.zoom / s_fit.max(0.0001);
                dst.camera.zoom = (rel_zoom * d_fit).clamp(0.05, 32.0);
                dst.camera.center_uv = src.camera.center_uv;
                dst.camera.fit_pending = false;
            }
            SyncBasis::PixelSize => {
                dst.camera.zoom = src.camera.zoom;
                let offset_px = Vec2::new(
                    (src.camera.center_uv.x - 0.5) * s_size.x,
                    (src.camera.center_uv.y - 0.5) * s_size.y,
                );
                dst.camera.center_uv = Vec2::new(
                    0.5 + offset_px.x / d_size.x.max(1.0),
                    0.5 + offset_px.y / d_size.y.max(1.0),
                );
                dst.camera.clamp_center();
                dst.camera.fit_pending = false;
            }
        }
    }

    fn handle_window_resize(&self, ctx: &egui::Context) {
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if self.fullscreen || is_max {
            return;
        }
        let screen = ctx.screen_rect();
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let m = 5.0;
        let left = pos.x <= screen.left() + m;
        let right = pos.x >= screen.right() - m;
        let top = pos.y <= screen.top() + m;
        let bottom = pos.y >= screen.bottom() - m;

        let dir = match (left, right, top, bottom) {
            (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
            (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
            (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
            (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
            (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
            (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
            (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
            (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
            _ => None,
        };

        if let Some((resize_dir, cursor)) = dir {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
            }
        }
    }

    /// 情報削り順:
    /// 1. 中黒スペース → 2. サイズ単位前スペース → 3. 形式 → 4. ファイル名残り10文字まで末尾から
    /// → 5. dpi → 6. bit → 7. サイズ → 8. 解像度 → 9. ファイル名末尾からさらに削る
    fn draw_responsive_file_info(ui: &mut egui::Ui, img: &LoadedImage, frame_idx: usize, max_w: f32) {
        if max_w < 20.0 {
            return;
        }
        let font_name = egui::FontId::proportional(11.5);
        let font_meta = egui::FontId::monospace(11.0);
        let fr = img.frame(frame_idx);

        let build_meta = |dot_sp: bool,
                          size_sp: bool,
                          with_ext: bool,
                          with_dpi: bool,
                          with_bit: bool,
                          with_size: bool,
                          with_res: bool|
         -> String {
            let sep = if dot_sp { " · " } else { "·" };
            let mut parts: Vec<String> = Vec::with_capacity(5);
            if with_ext && !img.extension.is_empty() {
                parts.push(img.extension.clone());
            }
            if with_res {
                parts.push(format!("{}×{}", fr.width, fr.height));
            }
            if with_bit {
                parts.push(format!("{}bit", img.bit_depth));
            }
            if with_dpi {
                if let Some(d) = img.dpi {
                    parts.push(format!("{d}dpi"));
                }
            }
            if with_size {
                parts.push(img.formatted_size(size_sp));
            }
            if parts.is_empty() {
                String::new()
            } else {
                format!("{sep}{}", parts.join(sep))
            }
        };

        let measure_name = |ui: &egui::Ui, s: &str| -> f32 {
            ui.fonts(|f| f.layout_no_wrap(s.to_string(), font_name.clone(), TEXT).size().x)
        };
        let measure_meta = |ui: &egui::Ui, s: &str| -> f32 {
            if s.is_empty() {
                0.0
            } else {
                ui.fonts(|f| f.layout_no_wrap(s.to_string(), font_meta.clone(), INFO_TEXT).size().x)
            }
        };
        let render_pair = |ui: &mut egui::Ui, name: &str, meta: &str| {
            if !name.is_empty() {
                ui.label(egui::RichText::new(name).font(font_name.clone()).color(TEXT));
            }
            if !meta.is_empty() {
                ui.label(egui::RichText::new(meta).font(font_meta.clone()).color(INFO_TEXT));
            }
        };

        let full_name = &img.file_name;
        let full_name_w = measure_name(ui, full_name);

        // 0: フル表示
        let m0 = build_meta(true, true, true, true, true, true, true);
        if full_name_w + measure_meta(ui, &m0) <= max_w {
            render_pair(ui, full_name, &m0);
            return;
        }
        // 1: 中黒スペース削り
        let m1 = build_meta(false, true, true, true, true, true, true);
        if full_name_w + measure_meta(ui, &m1) <= max_w {
            render_pair(ui, full_name, &m1);
            return;
        }
        // 2: サイズ単位前のスペース削り
        let m2 = build_meta(false, false, true, true, true, true, true);
        if full_name_w + measure_meta(ui, &m2) <= max_w {
            render_pair(ui, full_name, &m2);
            return;
        }
        // 3: 形式削り
        let m3 = build_meta(false, false, false, true, true, true, true);
        if full_name_w + measure_meta(ui, &m3) <= max_w {
            render_pair(ui, full_name, &m3);
            return;
        }

        // 4: ファイル名を残り10文字分まで末尾から削る
        let chars: Vec<char> = full_name.chars().collect();
        let truncate_end = |keep: usize| -> String {
            if keep >= chars.len() {
                full_name.clone()
            } else if keep == 0 {
                String::new()
            } else {
                let mut s: String = chars[..keep].iter().collect();
                s.push('…');
                s
            }
        };

        let min_keep = chars.len().min(10);
        let m3_w = measure_meta(ui, &m3);
        if chars.len() > 10 {
            for keep in (min_keep..chars.len()).rev() {
                let cand = truncate_end(keep);
                if measure_name(ui, &cand) + m3_w <= max_w {
                    render_pair(ui, &cand, &m3);
                    return;
                }
            }
        }

        let name10 = truncate_end(min_keep);
        let name10_w = measure_name(ui, &name10);

        // 5: dpi削り → 6: bit削り → 7: サイズ削り → 8: 解像度削り
        let stages = [
            build_meta(false, false, false, false, true, true, true),  // no dpi
            build_meta(false, false, false, false, false, true, true), // no bit
            build_meta(false, false, false, false, false, false, true), // no size
            String::new(),                                              // no res
        ];
        for meta in &stages {
            if name10_w + measure_meta(ui, meta) <= max_w {
                render_pair(ui, &name10, meta);
                return;
            }
        }

        // 9: ファイル名を10文字未満から末尾からさらに削る
        for keep in (1..min_keep).rev() {
            let cand = truncate_end(keep);
            if measure_name(ui, &cand) <= max_w {
                render_pair(ui, &cand, "");
                return;
            }
        }
    }

    fn handle_global_inputs(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.initial_file.take() {
            self.load_into_pane(ctx, &path, PaneSide::Left);
        }

        self.left.advance_gif_if_needed(ctx);
        self.right.advance_gif_if_needed(ctx);

        if let Some(msg) = self.left.poll_hot_reload(
            ctx,
            self.channel_mask,
            self.config.filter_mode,
            self.config.sort_mode,
        ) {
            self.toast(msg);
        }
        if let Some(msg) = self.right.poll_hot_reload(
            ctx,
            self.channel_mask,
            self.config.filter_mode,
            self.config.sort_mode,
        ) {
            self.toast(msg);
        }

        if let Some((_, until)) = self.status_toast {
            if Instant::now() >= until {
                self.status_toast = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }

        if self.fullscreen {
            let screen = ctx.screen_rect();
            let pos = ctx.input(|i| i.pointer.hover_pos());
            if let Some(p) = pos {
                let top_h = if self.crop.active { 76.0 } else { 44.0 };
                self.fs_top_visible = if self.fs_top_visible {
                    p.y <= screen.top() + top_h
                } else {
                    p.y <= screen.top() + 10.0
                };
                self.fs_bottom_visible = if self.fs_bottom_visible {
                    p.y >= screen.bottom() - 44.0
                } else {
                    p.y >= screen.bottom() - 10.0
                };
            } else {
                self.fs_top_visible = false;
                self.fs_bottom_visible = false;
            }
        } else {
            self.fs_top_visible = true;
            self.fs_bottom_visible = true;
        }

        // ドラッグ＆ドロップ
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let side = if self.compare_open {
                match is_pointer_on_right_half(ctx) {
                    Some(true) => PaneSide::Right,
                    Some(false) => PaneSide::Left,
                    None => self.active_pane,
                }
            } else {
                PaneSide::Left
            };

            for file in dropped {
                if let Some(path) = file.path {
                    self.load_into_pane(ctx, &path, side);
                    break;
                }
            }
        }

        if ctx.wants_keyboard_input() {
            return;
        }

        let target_pane = if self.compare_open {
            self.active_pane
        } else {
            PaneSide::Left
        };

        // Ctrl+C: 画像コピー
        let copy_pressed = ctx.input(|i| {
            i.events.iter().any(|e| matches!(e, egui::Event::Copy))
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::C))
        });
        if copy_pressed {
            self.copy_pane_image(target_pane);
        }

        // Ctrl+V: 画像またはパス貼り付けで開く
        let paste_pressed = ctx.input(|i| {
            i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::V))
        });
        if paste_pressed {
            self.paste_from_clipboard(ctx, target_pane);
        }

        // 1/2/3/4: R/G/B/A チャンネルトグル
        let (k1, k2, k3, k4, kv, ctrl) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Num1),
                i.key_pressed(egui::Key::Num2),
                i.key_pressed(egui::Key::Num3),
                i.key_pressed(egui::Key::Num4),
                i.key_pressed(egui::Key::V),
                i.modifiers.ctrl,
            )
        });
        if !ctrl {
            if k1 {
                self.channel_mask.r = !self.channel_mask.r;
            }
            if k2 {
                self.channel_mask.g = !self.channel_mask.g;
            }
            if k3 {
                self.channel_mask.b = !self.channel_mask.b;
            }
            if k4 {
                self.channel_mask.a = !self.channel_mask.a;
            }
            // V: フルスクリーン切り替え
            if kv {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
            }
        }

        // 前・次の画像（2ペイン外でも最後にいた active_pane を操作）
        let prev = ctx.input(|i| {
            i.key_pressed(egui::Key::ArrowLeft)
                || i.pointer.button_clicked(egui::PointerButton::Extra1)
        });
        let next = ctx.input(|i| {
            i.key_pressed(egui::Key::ArrowRight)
                || i.pointer.button_clicked(egui::PointerButton::Extra2)
        });
        if prev || next {
            self.navigate_sibling(ctx, target_pane, if prev { -1 } else { 1 });
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.show_shortcuts {
                self.show_shortcuts = false;
            } else if self.crop.active {
                self.crop.active = false;
            } else if self.fullscreen {
                self.fullscreen = false;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            }
        }
    }

    fn ui_viewport_context_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, side: PaneSide) {
        self.active_pane = side;
        ui.set_min_width(176.0);
        let (has_img, has_path, has_siblings, has_rot) = {
            let pane = self.pane(side);
            (
                pane.image.is_some(),
                pane.image.as_ref().and_then(|i| i.path.as_ref()).is_some(),
                pane.siblings.len() > 1,
                pane.camera.rotation_rad.abs() > 0.001,
            )
        };
        let ppp = ctx.pixels_per_point();

        if ctx_menu_item(ui, "画像を開く...", "", true) {
            self.open_file_dialog(ctx, side);
        }
        if ctx_menu_item(ui, "貼り付けで開く", "Ctrl+V", true) {
            self.paste_from_clipboard(ctx, side);
        }
        if ctx_menu_item(ui, "画像をコピー", "Ctrl+C", has_img) {
            self.copy_pane_image(side);
        }
        if ctx_menu_item(ui, "パスをコピー", "", has_path) {
            self.copy_path_to_clipboard(side);
        }
        if ctx_menu_item(ui, "場所を開く", "", has_path) {
            self.reveal_in_explorer(side);
        }

        ctx_menu_sep(ui);

        if ctx_menu_item(ui, "ウィンドウ合わせ", "F", has_img) {
            if let Some((w, h)) = self.pane(side).current_dims() {
                let vp = self.pane(side).last_viewport;
                self.pane_mut(side).camera.fit(vp, w, h, ppp);
                self.sync_from_side(side, ppp);
            }
        }
        if ctx_menu_item(ui, "100% で表示", "R", has_img) {
            self.pane_mut(side).camera.set_100_percent();
            self.sync_from_side(side, ppp);
        }

        ctx_menu_sep(ui);

        let can_rot = has_img && !(self.crop.active && self.crop_pane == side);
        if ctx_menu_item(ui, "左に90°回転", "Shift+Z", can_rot) {
            self.pane_mut(side).camera.rotation_rad -= std::f32::consts::FRAC_PI_2;
            self.sync_from_side(side, ppp);
        }
        if ctx_menu_item(ui, "右に90°回転", "Shift+C", can_rot) {
            self.pane_mut(side).camera.rotation_rad += std::f32::consts::FRAC_PI_2;
            self.sync_from_side(side, ppp);
        }
        if ctx_menu_item(ui, "回転をリセット", "X", can_rot && has_rot) {
            self.pane_mut(side).camera.rotation_rad = 0.0;
            self.sync_from_side(side, ppp);
        }

        ctx_menu_sep(ui);

        if ctx_menu_item(ui, "前の画像", "←", has_siblings) {
            self.navigate_sibling(ctx, side, -1);
        }
        if ctx_menu_item(ui, "次の画像", "→", has_siblings) {
            self.navigate_sibling(ctx, side, 1);
        }

        ctx_menu_sep(ui);

        let bg_label = match self.config.background_tone {
            BackgroundTone::Black => "背景: 黒 → 白",
            BackgroundTone::White => "背景: 白 → 黒",
        };
        if ctx_menu_item(ui, bg_label, "", true) {
            self.config.background_tone = self.config.background_tone.toggle();
        }
        let chk_label = if self.config.checker_enabled {
            "市松模様: ON"
        } else {
            "市松模様: OFF"
        };
        if ctx_menu_item(ui, chk_label, "", true) {
            self.config.checker_enabled = !self.config.checker_enabled;
        }
        let flt_label = format!("補間: {}", self.config.filter_mode.label());
        if ctx_menu_item(ui, &flt_label, "", true) {
            self.config.filter_mode = self.config.filter_mode.toggle();
            self.toast(format!("補間方式: {}", self.config.filter_mode.label()));
        }

        ctx_menu_sep(ui);

        let crop_label = if self.crop.active && self.crop_pane == side {
            "トリミング終了"
        } else {
            "トリミング"
        };
        if ctx_menu_item(ui, crop_label, "", has_img) {
            self.toggle_crop_for_pane(side);
        }
        let split_label = if self.compare_open {
            "1ペインに戻す"
        } else {
            "2ペイン比較"
        };
        if ctx_menu_item(ui, split_label, "", true) {
            self.compare_open = !self.compare_open;
            if !self.compare_open && self.crop_pane == PaneSide::Right {
                self.crop.active = false;
            }
            self.left.camera.fit_pending = true;
            self.right.camera.fit_pending = true;
        }
        let fs_label = if self.fullscreen {
            "フルスクリーン解除"
        } else {
            "フルスクリーン"
        };
        if ctx_menu_item(ui, fs_label, "V", true) {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
        }
    }

    fn draw_top_bar_contents(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, bar_rect: Rect) {
        ui.painter().line_segment(
            [bar_rect.left_bottom(), bar_rect.right_bottom()],
            Stroke::new(1.0_f32, LINE),
        );

        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

        if !self.fullscreen {
            let drag_resp = ui.interact(
                bar_rect,
                egui::Id::new("photex_titlebar_drag"),
                Sense::click_and_drag(),
            );
            if drag_resp.double_clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
            } else if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
        }

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            let win_ctl_w = if self.fullscreen { 0.0 } else { 118.0 };
            let right_btns_w = if self.compare_open {
                205.0 + win_ctl_w
            } else {
                275.0 + win_ctl_w
            };
            let toast_w = if let Some((msg, _)) = &self.status_toast {
                ui.fonts(|f| {
                    f.layout_no_wrap(msg.clone(), egui::FontId::proportional(11.0), ACCENT_SKY)
                        .size()
                        .x
                }) + 16.0
            } else {
                0.0
            };
            let avail_info_w = (bar_rect.width() - right_btns_w - toast_w - 28.0).max(0.0);

            if !self.compare_open {
                if let Some(img) = self.left.image.clone() {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    Self::draw_responsive_file_info(ui, &img, self.left.frame_index, avail_info_w);
                    ui.spacing_mut().item_spacing.x = 6.0;
                } else {
                    ui.label(
                        egui::RichText::new("PHOTEX")
                            .monospace()
                            .strong()
                            .color(TEXT)
                            .size(12.0),
                    );
                }
            }

            // 切り替え通知（日本語の縦位置を中央に揃える）
            if let Some((msg, _)) = &self.status_toast {
                ui.add_space(4.0);
                let font = egui::FontId::proportional(11.0);
                let w = ui.fonts(|f| f.layout_no_wrap(msg.clone(), font.clone(), ACCENT_SKY).size().x);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w + 4.0, 24.0), Sense::hover());
                ui.painter().text(
                    Pos2::new(rect.left() + 2.0, rect.center().y - 1.0),
                    egui::Align2::LEFT_CENTER,
                    msg,
                    font,
                    ACCENT_SKY,
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.fullscreen {
                    if titlebar_win_btn(ui, Icon::Close, true, "閉じる").clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    let max_icon = if is_max {
                        Icon::WinRestore
                    } else {
                        Icon::WinMaximize
                    };
                    if titlebar_win_btn(
                        ui,
                        max_icon,
                        false,
                        if is_max { "元のサイズに戻す" } else { "最大化" },
                    )
                    .clicked()
                    {
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                    }
                    if titlebar_win_btn(ui, Icon::WinMinimize, false, "最小化").clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                    }
                    separator_v(ui);
                }

                // 共通（右端）: ショートカット一覧 → セパレータ → ペイン切り替え
                if icon_btn(ui, Icon::Shortcuts, self.show_shortcuts, "ショートカット一覧")
                    .clicked()
                {
                    self.show_shortcuts = !self.show_shortcuts;
                }
                separator_v(ui);

                if !self.compare_open {
                    // 1ペイン時（右から）: ペイン切替、セパレータ、トリミング、場所開く、リンク、コピー、開く
                    if icon_btn(ui, Icon::SplitPane, false, "2ペイン比較を開く").clicked() {
                        self.compare_open = true;
                        self.left.camera.fit_pending = true;
                        self.right.camera.fit_pending = true;
                    }
                    separator_v(ui);

                    let has_left = self.left.image.is_some();
                    let has_left_path =
                        self.left.image.as_ref().and_then(|i| i.path.as_ref()).is_some();

                    if icon_btn_enabled(
                        ui,
                        Icon::Crop,
                        self.crop.active && self.crop_pane == PaneSide::Left,
                        has_left,
                        "トリミング",
                    )
                    .clicked()
                    {
                        self.toggle_crop_for_pane(PaneSide::Left);
                    }

                    if icon_btn_enabled(
                        ui,
                        Icon::RevealFolder,
                        false,
                        has_left_path,
                        "ファイルの場所を開く",
                    )
                    .clicked()
                    {
                        self.reveal_in_explorer(PaneSide::Left);
                    }

                    if icon_btn_enabled(
                        ui,
                        Icon::CopyPath,
                        false,
                        has_left_path,
                        "ファイルパスをコピー",
                    )
                    .clicked()
                    {
                        self.copy_path_to_clipboard(PaneSide::Left);
                    }

                    if icon_btn_enabled(
                        ui,
                        Icon::CopyImage,
                        false,
                        has_left,
                        "画像をコピー (Ctrl+C)",
                    )
                    .clicked()
                    {
                        self.copy_pane_image(PaneSide::Left);
                    }

                    if icon_btn(ui, Icon::Open, false, "画像を開く").clicked() {
                        self.open_file_dialog(ctx, PaneSide::Left);
                    }
                } else {
                    // 2ペイン時（右から）: ペイン切替、入れ替え、同期切替、同期サイズ
                    let ppp = ctx.pixels_per_point();

                    if icon_btn(ui, Icon::SplitPane, true, "2ペイン比較を閉じる").clicked() {
                        self.compare_open = false;
                        if self.crop_pane == PaneSide::Right {
                            self.crop.active = false;
                        }
                        self.left.camera.fit_pending = true;
                    }

                    if icon_btn(ui, Icon::Swap, false, "左右の画像を入れ替え").clicked() {
                        std::mem::swap(&mut self.left.image, &mut self.right.image);
                        std::mem::swap(&mut self.left.texture, &mut self.right.texture);
                        std::mem::swap(&mut self.left.frame_index, &mut self.right.frame_index);
                        std::mem::swap(&mut self.left.applied_frame, &mut self.right.applied_frame);
                        std::mem::swap(&mut self.left.gif_playing, &mut self.right.gif_playing);
                        std::mem::swap(&mut self.left.siblings, &mut self.right.siblings);
                        std::mem::swap(&mut self.left.sibling_index, &mut self.right.sibling_index);
                        std::mem::swap(&mut self.left._watcher, &mut self.right._watcher);
                        std::mem::swap(&mut self.left.reload_rx, &mut self.right.reload_rx);
                        self.left.camera.fit_pending = true;
                        self.right.camera.fit_pending = true;
                        self.crop.active = false;
                    }

                    let sync_icon = if self.sync_enabled {
                        Icon::SyncOn
                    } else {
                        Icon::SyncOff
                    };
                    if icon_btn(
                        ui,
                        sync_icon,
                        false,
                        if self.sync_enabled {
                            "表示同期: ON（クリックでOFF）"
                        } else {
                            "表示同期: OFF（クリックでON）"
                        },
                    )
                    .clicked()
                    {
                        self.sync_enabled = !self.sync_enabled;
                        if self.sync_enabled {
                            Self::sync_camera_from_to(
                                &self.left,
                                &mut self.right,
                                self.sync_basis,
                                ppp,
                            );
                        }
                        self.toast(if self.sync_enabled {
                            "表示同期: ON"
                        } else {
                            "表示同期: OFF"
                        });
                    }

                    let basis_icon = match self.sync_basis {
                        SyncBasis::PixelSize => Icon::SyncPixel,
                        SyncBasis::WindowSize => Icon::SyncWindow,
                    };
                    if icon_btn_enabled(
                        ui,
                        basis_icon,
                        false,
                        self.sync_enabled,
                        &format!("{}（クリックで切替）", self.sync_basis.label()),
                    )
                    .clicked()
                    {
                        self.sync_basis = self.sync_basis.toggle();
                        Self::sync_camera_from_to(&self.left, &mut self.right, self.sync_basis, ppp);
                        self.toast(self.sync_basis.label());
                    }
                }
            });
        });
    }

    fn draw_crop_bar_contents(&mut self, ui: &mut egui::Ui, bar_rect: Rect) {
        let Some((img_w, img_h)) = self.pane(self.crop_pane).current_dims() else {
            return;
        };
        ui.painter().line_segment(
            [bar_rect.left_bottom(), bar_rect.right_bottom()],
            Stroke::new(1.0_f32, LINE),
        );

        ui.horizontal_centered(|ui| {
            let label = if self.compare_open {
                match self.crop_pane {
                    PaneSide::Left => "CROP [1]",
                    PaneSide::Right => "CROP [2]",
                }
            } else {
                "CROP"
            };
            ui.label(egui::RichText::new(label).monospace().color(ACCENT_SKY).size(11.0));
            separator_v(ui);

            let mut x = self.crop.rect.x.round() as u32;
            let mut y = self.crop.rect.y.round() as u32;
            let mut w = self.crop.rect.w.round() as u32;
            let mut h = self.crop.rect.h.round() as u32;
            let mut edited = false;

            ui.label(egui::RichText::new("X").monospace().color(SUB).size(11.0));
            edited |= ui
                .add(egui::DragValue::new(&mut x).range(0..=img_w.saturating_sub(1)).speed(1))
                .changed();

            ui.label(egui::RichText::new("Y").monospace().color(SUB).size(11.0));
            edited |= ui
                .add(egui::DragValue::new(&mut y).range(0..=img_h.saturating_sub(1)).speed(1))
                .changed();

            ui.label(egui::RichText::new("W").monospace().color(SUB).size(11.0));
            edited |= ui
                .add(egui::DragValue::new(&mut w).range(1..=img_w).speed(1))
                .changed();

            ui.label(egui::RichText::new("H").monospace().color(SUB).size(11.0));
            edited |= ui
                .add(egui::DragValue::new(&mut h).range(1..=img_h).speed(1))
                .changed();

            if edited {
                self.crop.rect.x = x as f32;
                self.crop.rect.y = y as f32;
                self.crop.rect.w = w as f32;
                self.crop.rect.h = h as f32;
                self.crop.clamp_to_image(img_w, img_h);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, Icon::Close, false, "トリミングを終了 (Esc)").clicked() {
                    self.crop.active = false;
                }
                if icon_btn(ui, Icon::CopyImage, false, "選択範囲をコピー (Ctrl+C)").clicked() {
                    self.copy_pane_image(self.crop_pane);
                }
                if icon_btn(ui, Icon::Save, false, "選択範囲を別名で保存").clicked() {
                    self.save_cropped_image();
                }
            });
        });
    }

    fn draw_bottom_bar_contents(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, bar_rect: Rect) {
        ui.painter().line_segment(
            [bar_rect.left_top(), bar_rect.right_top()],
            Stroke::new(1.0_f32, LINE),
        );

        ui.horizontal_centered(|ui| {
            let nav_side = if self.compare_open {
                self.active_pane
            } else {
                PaneSide::Left
            };
            let has_siblings = self.pane(nav_side).siblings.len() > 1;

            if icon_btn_enabled(ui, Icon::Prev, false, has_siblings, "前の画像 (← / 戻るボタン)")
                .clicked()
            {
                self.navigate_sibling(ctx, nav_side, -1);
            }
            if icon_btn_enabled(ui, Icon::Next, false, has_siblings, "次の画像 (→ / 進むボタン)")
                .clicked()
            {
                self.navigate_sibling(ctx, nav_side, 1);
            }

            let sort_icon = match self.config.sort_mode {
                SortMode::Name => Icon::SortName,
                SortMode::Modified => Icon::SortDate,
            };
            if icon_btn(
                ui,
                sort_icon,
                false,
                &format!("並び替え: {}（クリックで切替）", self.config.sort_mode.label()),
            )
            .clicked()
            {
                self.config.sort_mode = self.config.sort_mode.toggle();
                if let Some(p) = self.left.image.as_ref().and_then(|i| i.path.clone()) {
                    self.left.refresh_siblings(&p, self.config.sort_mode);
                }
                if let Some(p) = self.right.image.as_ref().and_then(|i| i.path.clone()) {
                    self.right.refresh_siblings(&p, self.config.sort_mode);
                }
                self.toast(format!("並び替え: {}", self.config.sort_mode.label()));
            }

            separator_v(ui);

            if text_toggle_btn(ui, "R", self.channel_mask.r, 26.0, "赤チャンネル (1)").clicked() {
                self.channel_mask.r = !self.channel_mask.r;
            }
            if text_toggle_btn(ui, "G", self.channel_mask.g, 26.0, "緑チャンネル (2)").clicked() {
                self.channel_mask.g = !self.channel_mask.g;
            }
            if text_toggle_btn(ui, "B", self.channel_mask.b, 26.0, "青チャンネル (3)").clicked() {
                self.channel_mask.b = !self.channel_mask.b;
            }
            if text_toggle_btn(ui, "A", self.channel_mask.a, 26.0, "アルファチャンネル (4)")
                .clicked()
            {
                self.channel_mask.a = !self.channel_mask.a;
            }

            separator_v(ui);

            // 背景色（黒/白）と市松模様（ON/OFF）を分離
            let bg_icon = match self.config.background_tone {
                BackgroundTone::Black => Icon::BgBlack,
                BackgroundTone::White => Icon::BgWhite,
            };
            if icon_btn(
                ui,
                bg_icon,
                false,
                &format!("{}（クリックで黒/白切替）", self.config.background_tone.label()),
            )
            .clicked()
            {
                self.config.background_tone = self.config.background_tone.toggle();
            }

            if icon_btn(
                ui,
                Icon::BgChecker,
                self.config.checker_enabled,
                if self.config.checker_enabled {
                    "市松模様: ON（クリックでOFF）"
                } else {
                    "市松模様: OFF（クリックでON）"
                },
            )
            .clicked()
            {
                self.config.checker_enabled = !self.config.checker_enabled;
            }

            separator_v(ui);

            let filter_icon = match self.config.filter_mode {
                crate::config::FilterMode::Linear => Icon::FilterLinear,
                crate::config::FilterMode::Nearest => Icon::FilterNearest,
            };
            if icon_btn(
                ui,
                filter_icon,
                false,
                &format!("補間方式: {}（クリックで切替）", self.config.filter_mode.label()),
            )
            .clicked()
            {
                self.config.filter_mode = self.config.filter_mode.toggle();
                self.toast(format!("補間方式: {}", self.config.filter_mode.label()));
            }

            // 右側コントロール（対象ペイン: effective_bar_target）
            let target = self.effective_bar_target();
            let ppp = ctx.pixels_per_point();

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let fs_icon = if self.fullscreen {
                    Icon::ExitFullscreen
                } else {
                    Icon::Fullscreen
                };
                if icon_btn(
                    ui,
                    fs_icon,
                    self.fullscreen,
                    if self.fullscreen {
                        "フルスクリーン解除 (V / Esc)"
                    } else {
                        "フルスクリーン (V)"
                    },
                )
                .clicked()
                {
                    self.fullscreen = !self.fullscreen;
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
                }

                separator_v(ui);

                let cur_zoom = self.pane(target).camera.zoom;
                let pct = (cur_zoom * 100.0).round() as u32;
                if self.zoom_input_editing {
                    let resp = ui.add_sized(
                        [52.0, 24.0],
                        egui::TextEdit::singleline(&mut self.zoom_input_buf)
                            .font(egui::FontId::monospace(11.0))
                            .horizontal_align(Align::Center)
                            .vertical_align(Align::Center)
                            .margin(egui::Margin::symmetric(4.0, 2.0)),
                    );

                    if self.zoom_input_just_opened {
                        resp.request_focus();
                        self.zoom_input_just_opened = false;
                    } else {
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                        if esc {
                            self.zoom_input_editing = false;
                        } else if enter || resp.lost_focus() {
                            if let Ok(v) = self
                                .zoom_input_buf
                                .trim()
                                .trim_end_matches('%')
                                .parse::<f32>()
                            {
                                let p = self.pane_mut(target);
                                p.camera.zoom = (v / 100.0).clamp(0.05, 32.0);
                                p.camera.fit_pending = false;
                                self.sync_from_side(target, ppp);
                            }
                            self.zoom_input_editing = false;
                        }
                    }
                } else {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(52.0, 24.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, Rounding::ZERO, PANEL2);
                    }
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{pct}%"),
                        egui::FontId::monospace(11.0),
                        TEXT,
                    );
                    if photex_tooltip(resp, "拡大率を数値入力").clicked() {
                        self.zoom_input_buf = format!("{pct}");
                        self.zoom_input_editing = true;
                        self.zoom_input_just_opened = true;
                    }
                }

                let mut z = cur_zoom;
                if sharp_zoom_slider(ui, &mut z, 102.0) {
                    let p = self.pane_mut(target);
                    p.camera.zoom = z;
                    p.camera.fit_pending = false;
                    self.sync_from_side(target, ppp);
                }

                let has_img = self.pane(target).image.is_some();
                if icon_btn_enabled(
                    ui,
                    Icon::Zoom100,
                    false,
                    has_img,
                    "100% で表示 (R / 中クリック)",
                )
                .clicked()
                {
                    self.pane_mut(target).camera.set_100_percent();
                    self.sync_from_side(target, ppp);
                }

                if icon_btn_enabled(
                    ui,
                    Icon::FitWindow,
                    false,
                    has_img,
                    "ウィンドウに合わせる (F / ダブルクリック)",
                )
                .clicked()
                {
                    if let Some((w, h)) = self.pane(target).current_dims() {
                        let vp = self.pane(target).last_viewport;
                        self.pane_mut(target).camera.fit(vp, w, h, ppp);
                        self.sync_from_side(target, ppp);
                    }
                }

                separator_v(ui);

                // 回転UI（左長押し: なめらか回転 / Shift+クリック: 90°回転）
                let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.05);
                let shift = ui.input(|i| i.modifiers.shift);
                let primary_down = ui.input(|i| i.pointer.primary_down());
                let rot_speed = 110.0_f32.to_radians();
                let crop_blocks_rot = self.crop.active && self.crop_pane == target;
                let has_rot = self.pane(target).camera.rotation_rad.abs() > 0.001;

                if icon_btn_enabled(
                    ui,
                    Icon::RotateReset,
                    false,
                    has_img && has_rot && !crop_blocks_rot,
                    "回転をリセット (X)",
                )
                .clicked()
                {
                    self.pane_mut(target).camera.rotation_rad = 0.0;
                    self.sync_from_side(target, ppp);
                }

                let cw_resp = icon_btn_holdable(
                    ui,
                    Icon::RotateCw,
                    false,
                    has_img && !crop_blocks_rot,
                    "右に回転（長押し: なめらか / Shift+クリック: 90° / C）",
                );
                if shift && cw_resp.clicked() {
                    self.pane_mut(target).camera.rotation_rad += std::f32::consts::FRAC_PI_2;
                    self.sync_from_side(target, ppp);
                } else if !shift
                    && primary_down
                    && (cw_resp.is_pointer_button_down_on()
                        || cw_resp.dragged_by(egui::PointerButton::Primary))
                {
                    self.pane_mut(target).camera.rotation_rad += rot_speed * dt;
                    self.sync_from_side(target, ppp);
                    ctx.request_repaint();
                }

                let ccw_resp = icon_btn_holdable(
                    ui,
                    Icon::RotateCcw,
                    false,
                    has_img && !crop_blocks_rot,
                    "左に回転（長押し: なめらか / Shift+クリック: 90° / Z）",
                );
                if shift && ccw_resp.clicked() {
                    self.pane_mut(target).camera.rotation_rad -= std::f32::consts::FRAC_PI_2;
                    self.sync_from_side(target, ppp);
                } else if !shift
                    && primary_down
                    && (ccw_resp.is_pointer_button_down_on()
                        || ccw_resp.dragged_by(egui::PointerButton::Primary))
                {
                    self.pane_mut(target).camera.rotation_rad -= rot_speed * dt;
                    self.sync_from_side(target, ppp);
                    ctx.request_repaint();
                }

                // 回転の左にセパレータを挟んで操作対象ペイン切替ボタン
                separator_v(ui);
                let target_enabled = self.compare_open && !self.sync_enabled;
                let target_icon = match target {
                    PaneSide::Left => Icon::TargetLeft,
                    PaneSide::Right => Icon::TargetRight,
                };
                let target_tip = if !target_enabled {
                    "操作対象ペイン切替（2ペイン・同期OFF時に有効）"
                } else if target == PaneSide::Left {
                    "操作対象: ペイン1（クリックでペイン2へ切替）"
                } else {
                    "操作対象: ペイン2（クリックでペイン1へ切替）"
                };
                if icon_btn_enabled(ui, target_icon, false, target_enabled, target_tip).clicked() {
                    self.bar_target_pane = self.bar_target_pane.toggle();
                }
            });
        });
    }

    fn ui_pane_media_bar(&mut self, ui: &mut egui::Ui, bar_rect: Rect, side: PaneSide) {
        ui.painter().rect_filled(bar_rect, Rounding::ZERO, PANEL2);
        ui.painter().line_segment(
            [bar_rect.left_top(), bar_rect.right_top()],
            Stroke::new(1.0_f32, LINE),
        );

        let Some((kind, count, cur_idx, playing, sub_info)) = self.pane(side).image.as_ref().map(|img| {
            let pane = self.pane(side);
            let f = img.frame(pane.frame_index);
            (
                img.kind,
                img.frame_count(),
                pane.frame_index,
                pane.gif_playing,
                f.sub_info.clone(),
            )
        }) else {
            return;
        };

        if !matches!(kind, MediaKind::AnimatedGif | MediaKind::Ico) {
            return;
        }

        let mut bar_ui = ui.new_child(
            egui::UiBuilder::new().max_rect(bar_rect.shrink2(Vec2::new(8.0, 3.0))),
        );
        bar_ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            if kind == MediaKind::AnimatedGif {
                let play_icon = if playing { Icon::Pause } else { Icon::Play };
                if small_icon_btn(
                    ui,
                    play_icon,
                    true,
                    if playing { "一時停止" } else { "再生" },
                )
                .clicked()
                {
                    let p = self.pane_mut(side);
                    p.gif_playing = !p.gif_playing;
                    p.gif_last_tick = Instant::now();
                }
            }

            if small_icon_btn(ui, Icon::Prev, count > 1, "前へ").clicked() {
                let p = self.pane_mut(side);
                p.gif_playing = false;
                p.frame_index = if p.frame_index == 0 {
                    count.saturating_sub(1)
                } else {
                    p.frame_index - 1
                };
            }

            let mut idx = cur_idx;
            let slider_w = (bar_rect.width() - if kind == MediaKind::Ico { 270.0 } else { 180.0 })
                .clamp(70.0, 220.0);
            if sharp_index_slider(ui, &mut idx, count, slider_w) {
                let p = self.pane_mut(side);
                p.gif_playing = false;
                p.frame_index = idx;
            }

            if small_icon_btn(ui, Icon::Next, count > 1, "次へ").clicked() {
                let p = self.pane_mut(side);
                p.gif_playing = false;
                p.frame_index = (p.frame_index + 1) % count.max(1);
            }

            ui.label(
                egui::RichText::new(format!("{}/{}", cur_idx + 1, count))
                    .monospace()
                    .color(TEXT)
                    .size(11.0),
            );

            if let Some(info) = sub_info {
                separator_v(ui);
                ui.label(
                    egui::RichText::new(info)
                        .monospace()
                        .color(INFO_TEXT)
                        .size(11.0),
                );
            }
        });
    }

    fn ui_bars_normal(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_bar")
            .exact_height(38.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(Vec2::new(10.0, 6.0));
                self.draw_top_bar_contents(ui, ctx, bar_rect);
            });

        if self.crop.active && self.pane(self.crop_pane).image.is_some() {
            egui::TopBottomPanel::top("crop_bar")
                .exact_height(34.0)
                .show_separator_line(false)
                .frame(
                    egui::Frame::none()
                        .fill(PANEL2)
                        .inner_margin(egui::Margin::symmetric(10.0, 4.0)),
                )
                .show(ctx, |ui| {
                    let bar_rect = ui.max_rect().expand2(Vec2::new(10.0, 4.0));
                    self.draw_crop_bar_contents(ui, bar_rect);
                });
        }

        egui::TopBottomPanel::bottom("bottom_bar")
            .exact_height(38.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(Vec2::new(10.0, 6.0));
                self.draw_bottom_bar_contents(ui, ctx, bar_rect);
            });
    }

    fn ui_bars_fullscreen_overlay(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();

        if self.fs_top_visible {
            let top_rect = Rect::from_min_size(screen.min, Vec2::new(screen.width(), 38.0));
            egui::Area::new(egui::Id::new("fs_top_bar"))
                .order(egui::Order::Foreground)
                .fixed_pos(top_rect.min)
                .show(ctx, |ui| {
                    ui.painter().rect_filled(top_rect, Rounding::ZERO, PANEL_GLASS);
                    let mut child = ui.new_child(
                        egui::UiBuilder::new().max_rect(top_rect.shrink2(Vec2::new(10.0, 6.0))),
                    );
                    self.draw_top_bar_contents(&mut child, ctx, top_rect);
                });

            if self.crop.active && self.pane(self.crop_pane).image.is_some() {
                let crop_rect = Rect::from_min_size(
                    Pos2::new(screen.left(), screen.top() + 38.0),
                    Vec2::new(screen.width(), 34.0),
                );
                egui::Area::new(egui::Id::new("fs_crop_bar"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(crop_rect.min)
                    .show(ctx, |ui| {
                        ui.painter().rect_filled(crop_rect, Rounding::ZERO, PANEL_GLASS);
                        let mut child = ui.new_child(
                            egui::UiBuilder::new().max_rect(crop_rect.shrink2(Vec2::new(10.0, 4.0))),
                        );
                        self.draw_crop_bar_contents(&mut child, crop_rect);
                    });
            }
        }

        if self.fs_bottom_visible {
            let bot_rect = Rect::from_min_size(
                Pos2::new(screen.left(), screen.bottom() - 38.0),
                Vec2::new(screen.width(), 38.0),
            );
            egui::Area::new(egui::Id::new("fs_bottom_bar"))
                .order(egui::Order::Foreground)
                .fixed_pos(bot_rect.min)
                .show(ctx, |ui| {
                    ui.painter().rect_filled(bot_rect, Rounding::ZERO, PANEL_GLASS);
                    let mut child = ui.new_child(
                        egui::UiBuilder::new().max_rect(bot_rect.shrink2(Vec2::new(10.0, 6.0))),
                    );
                    self.draw_bottom_bar_contents(&mut child, ctx, bot_rect);
                });
        }
    }

    /// 2ペイン時ヘッダー：1ペイン表示時と同じボタン順（右から：トリミング、場所開く、リンク、コピー、開く、セパレータ、次へ、前へ）
    fn ui_pane_header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, header_rect: Rect, side: PaneSide) {
        ui.painter().rect_filled(header_rect, Rounding::ZERO, PANEL);
        ui.painter().line_segment(
            [header_rect.left_bottom(), header_rect.right_bottom()],
            Stroke::new(1.0_f32, LINE),
        );

        let (img_opt, frame_idx, has_siblings) = {
            let pane = self.pane(side);
            (pane.image.clone(), pane.frame_index, pane.siblings.len() > 1)
        };
        let has_img = img_opt.is_some();
        let has_path = img_opt.as_ref().and_then(|i| i.path.as_ref()).is_some();

        let mut header_ui = ui.new_child(
            egui::UiBuilder::new().max_rect(header_rect.shrink2(Vec2::new(8.0, 3.0))),
        );
        header_ui.horizontal_centered(|ui| {
            let avail_info_w = (header_rect.width() - 245.0).max(0.0);
            if let Some(img) = img_opt {
                ui.spacing_mut().item_spacing.x = 0.0;
                Self::draw_responsive_file_info(ui, &img, frame_idx, avail_info_w);
                ui.spacing_mut().item_spacing.x = 6.0;
            } else {
                let label = match side {
                    PaneSide::Left => "ペイン1（未選択）",
                    PaneSide::Right => "ペイン2（未選択）",
                };
                ui.label(egui::RichText::new(label).color(SUB).size(11.0));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn_enabled(
                    ui,
                    Icon::Crop,
                    self.crop.active && self.crop_pane == side,
                    has_img,
                    "トリミング",
                )
                .clicked()
                {
                    self.toggle_crop_for_pane(side);
                }
                if icon_btn_enabled(ui, Icon::RevealFolder, false, has_path, "ファイルの場所を開く")
                    .clicked()
                {
                    self.reveal_in_explorer(side);
                }
                if icon_btn_enabled(ui, Icon::CopyPath, false, has_path, "ファイルパスをコピー")
                    .clicked()
                {
                    self.copy_path_to_clipboard(side);
                }
                if icon_btn_enabled(ui, Icon::CopyImage, false, has_img, "画像をコピー").clicked() {
                    self.copy_pane_image(side);
                }
                if icon_btn(ui, Icon::Open, false, "このペインに画像を開く").clicked() {
                    self.open_file_dialog(ctx, side);
                }
                separator_v(ui);
                if icon_btn_enabled(ui, Icon::Next, false, has_siblings, "次の画像").clicked() {
                    self.navigate_sibling(ctx, side, 1);
                }
                if icon_btn_enabled(ui, Icon::Prev, false, has_siblings, "前の画像").clicked() {
                    self.navigate_sibling(ctx, side, -1);
                }
            });
        });
    }

    fn ui_empty_dropzone(&mut self, ui: &mut egui::Ui, rect: Rect, side: PaneSide) {
        let resp = ui.allocate_rect(rect, Sense::click());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, Rounding::ZERO, BG);
        let inner = rect.shrink(18.0);
        p.rect_stroke(inner, Rounding::ZERO, Stroke::new(1.0_f32, LINE));

        let center = rect.center();
        let label = match side {
            PaneSide::Right => "比較する画像をドラッグ＆ドロップ",
            PaneSide::Left => "画像をドラッグ＆ドロップ、またはボタンから選択",
        };
        p.text(
            Pos2::new(center.x, center.y - 16.0),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(12.5),
            SUB,
        );

        let btn_rect =
            Rect::from_center_size(Pos2::new(center.x, center.y + 18.0), Vec2::new(120.0, 28.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(btn_rect));
        child.centered_and_justified(|ui| {
            if action_btn(ui, "画像を選択", false).clicked() {
                self.open_file_dialog(ui.ctx(), side);
            }
        });

        let ctx = ui.ctx().clone();
        resp.context_menu(|ui| self.ui_viewport_context_menu(ui, &ctx, side));
    }

    fn ui_shortcuts_overlay(&mut self, ctx: &egui::Context) {
        if !self.show_shortcuts {
            return;
        }
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("shortcuts_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let bg_resp = ui.allocate_rect(screen, Sense::click());
                ui.painter().rect_filled(
                    screen,
                    Rounding::ZERO,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 155),
                );

                let box_size = Vec2::new(470.0, 410.0);
                let box_rect = Rect::from_center_size(screen.center(), box_size);

                if bg_resp.clicked() {
                    if let Some(pos) = bg_resp.interact_pointer_pos() {
                        if !box_rect.contains(pos) {
                            self.show_shortcuts = false;
                        }
                    }
                }

                ui.painter().rect_filled(box_rect, Rounding::ZERO, PANEL);
                ui.painter().rect_stroke(box_rect, Rounding::ZERO, Stroke::new(1.0_f32, LINE2));

                let mut box_ui = ui.new_child(
                    egui::UiBuilder::new().max_rect(box_rect.shrink2(Vec2::new(20.0, 16.0))),
                );
                box_ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("ショートカット一覧")
                                .strong()
                                .color(TEXT)
                                .size(12.5),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_btn(ui, Icon::Close, false, "閉じる (Esc)").clicked() {
                                self.show_shortcuts = false;
                            }
                        });
                    });

                    ui.add_space(6.0);
                    let line_y = ui.cursor().top();
                    ui.painter().line_segment(
                        [
                            Pos2::new(box_rect.left() + 20.0, line_y),
                            Pos2::new(box_rect.right() - 20.0, line_y),
                        ],
                        Stroke::new(1.0_f32, LINE),
                    );
                    ui.add_space(12.0);

                    let rows = [
                        ("ホイール / Q・E", "カーソル位置を中心にズーム"),
                        ("左・中ドラッグ / WASD", "画像の移動（中ドラッグはトリミング中も有効）"),
                        ("ダブルクリック / F", "ウィンドウに合わせて表示"),
                        ("中クリック / R", "100% で表示"),
                        ("Z / C", "左 / 右になめらかに回転"),
                        ("Shift + Z / C", "左 / 右に90°回転"),
                        ("X", "回転をリセット (0°)"),
                        ("1 / 2 / 3 / 4", "R / G / B / A チャンネルの切り替え"),
                        ("V", "フルスクリーン切り替え"),
                        ("戻る・進むボタン / ← →", "フォルダ内の前・次の画像へ切替"),
                        ("Ctrl + C", "画像をコピー（トリミング中は選択範囲）"),
                        ("Ctrl + V", "クリップボードの画像またはパスを開く"),
                        ("右クリック", "コンテキストメニューを開く"),
                        ("Esc", "トリミング解除 / フルスクリーン解除"),
                    ];
                    egui::Grid::new("shortcuts_custom_grid")
                        .num_columns(2)
                        .spacing([20.0, 6.0])
                        .show(ui, |ui| {
                            for (k, desc) in rows {
                                ui.label(egui::RichText::new(k).monospace().color(TEXT).size(11.0));
                                ui.label(egui::RichText::new(desc).color(INFO_TEXT).size(11.0));
                                ui.end_row();
                            }
                        });
                });
            });
    }
}

impl eframe::App for PhotexApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_window_resize(ctx);
        self.handle_global_inputs(ctx);

        self.left.sync_texture_if_needed(ctx, self.channel_mask, self.config.filter_mode);
        self.right.sync_texture_if_needed(ctx, self.channel_mask, self.config.filter_mode);

        if !self.fullscreen {
            self.ui_bars_normal(ctx);
        }

        let checker_dark = self.checker_dark_tex.id();
        let checker_light = self.checker_light_tex.id();

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG))
            .show(ctx, |ui| {
                let total_rect = ui.available_rect_before_wrap();
                let allow_kb = !ctx.wants_keyboard_input() && !self.show_shortcuts;
                let ppp = ctx.pixels_per_point();

                if !self.compare_open {
                    let show_media = !self.fullscreen
                        && self.left.image.as_ref().map(|i| i.has_media_bar()).unwrap_or(false);
                    let media_h = if show_media { 30.0 } else { 0.0 };
                    let view_rect = Rect::from_min_max(
                        total_rect.min,
                        Pos2::new(total_rect.right(), total_rect.bottom() - media_h),
                    );
                    self.left.last_viewport = view_rect;

                    if let (Some((w, h)), Some(tex_id)) = (
                        self.left.current_dims(),
                        self.left.texture.as_ref().map(|t| t.id()),
                    ) {
                        let crop_opt = if self.crop_pane == PaneSide::Left {
                            Some(&mut self.crop)
                        } else {
                            None
                        };
                        let res = render_image_viewport(
                            ui,
                            view_rect,
                            tex_id,
                            checker_dark,
                            checker_light,
                            w,
                            h,
                            self.config.background_tone,
                            self.config.checker_enabled,
                            &mut self.left.camera,
                            crop_opt,
                            allow_kb,
                        );
                        res.response.context_menu(|ui| {
                            self.ui_viewport_context_menu(ui, ctx, PaneSide::Left);
                        });
                    } else {
                        self.ui_empty_dropzone(ui, view_rect, PaneSide::Left);
                    }

                    if show_media {
                        let bar_rect = Rect::from_min_max(
                            Pos2::new(total_rect.left(), total_rect.bottom() - media_h),
                            total_rect.max,
                        );
                        self.ui_pane_media_bar(ui, bar_rect, PaneSide::Left);
                    }
                } else {
                    let half_w = (total_rect.width() * 0.5).floor();
                    let left_full = Rect::from_min_max(
                        total_rect.min,
                        Pos2::new(total_rect.left() + half_w, total_rect.bottom()),
                    );
                    let right_full = Rect::from_min_max(
                        Pos2::new(total_rect.left() + half_w + 1.0, total_rect.top()),
                        total_rect.max,
                    );

                    ui.painter().line_segment(
                        [
                            Pos2::new(left_full.right() + 0.5, total_rect.top()),
                            Pos2::new(left_full.right() + 0.5, total_rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, LINE),
                    );

                    let header_h = if self.fullscreen { 0.0 } else { 32.0 };
                    let any_media = !self.fullscreen
                        && (self.left.image.as_ref().map(|i| i.has_media_bar()).unwrap_or(false)
                            || self.right.image.as_ref().map(|i| i.has_media_bar()).unwrap_or(false));
                    let media_h = if any_media { 30.0 } else { 0.0 };

                    let left_view = Rect::from_min_max(
                        Pos2::new(left_full.left(), left_full.top() + header_h),
                        Pos2::new(left_full.right(), left_full.bottom() - media_h),
                    );
                    let right_view = Rect::from_min_max(
                        Pos2::new(right_full.left(), right_full.top() + header_h),
                        Pos2::new(right_full.right(), right_full.bottom() - media_h),
                    );

                    if !self.fullscreen {
                        let left_header =
                            Rect::from_min_size(left_full.min, Vec2::new(left_full.width(), header_h));
                        let right_header = Rect::from_min_size(
                            right_full.min,
                            Vec2::new(right_full.width(), header_h),
                        );
                        self.ui_pane_header(ui, ctx, left_header, PaneSide::Left);
                        self.ui_pane_header(ui, ctx, right_header, PaneSide::Right);
                    }

                    self.left.last_viewport = left_view;
                    self.right.last_viewport = right_view;

                    // 最後にカーソルが入ったペインを記憶（ペイン外に出ても保持）
                    if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                        if left_view.contains(pos) {
                            self.active_pane = PaneSide::Left;
                        } else if right_view.contains(pos) {
                            self.active_pane = PaneSide::Right;
                        }
                    }

                    let kb_left = allow_kb && self.active_pane == PaneSide::Left;
                    let kb_right = allow_kb && self.active_pane == PaneSide::Right;

                    let mut left_changed = false;
                    let mut left_resp = None;
                    if let (Some((w, h)), Some(tex_id)) = (
                        self.left.current_dims(),
                        self.left.texture.as_ref().map(|t| t.id()),
                    ) {
                        let crop_opt = if self.crop_pane == PaneSide::Left {
                            Some(&mut self.crop)
                        } else {
                            None
                        };
                        let res = render_image_viewport(
                            ui,
                            left_view,
                            tex_id,
                            checker_dark,
                            checker_light,
                            w,
                            h,
                            self.config.background_tone,
                            self.config.checker_enabled,
                            &mut self.left.camera,
                            crop_opt,
                            kb_left,
                        );
                        left_changed = res.camera_changed;
                        left_resp = Some(res.response);
                    } else {
                        self.ui_empty_dropzone(ui, left_view, PaneSide::Left);
                    }
                    if let Some(resp) = left_resp {
                        resp.context_menu(|ui| {
                            self.ui_viewport_context_menu(ui, ctx, PaneSide::Left);
                        });
                    }

                    if left_changed && self.sync_enabled {
                        Self::sync_camera_from_to(&self.left, &mut self.right, self.sync_basis, ppp);
                    }

                    let mut right_changed = false;
                    let mut right_resp = None;
                    if let (Some((w, h)), Some(tex_id)) = (
                        self.right.current_dims(),
                        self.right.texture.as_ref().map(|t| t.id()),
                    ) {
                        let crop_opt = if self.crop_pane == PaneSide::Right {
                            Some(&mut self.crop)
                        } else {
                            None
                        };
                        let res = render_image_viewport(
                            ui,
                            right_view,
                            tex_id,
                            checker_dark,
                            checker_light,
                            w,
                            h,
                            self.config.background_tone,
                            self.config.checker_enabled,
                            &mut self.right.camera,
                            crop_opt,
                            kb_right,
                        );
                        right_changed = res.camera_changed;
                        right_resp = Some(res.response);
                    } else {
                        self.ui_empty_dropzone(ui, right_view, PaneSide::Right);
                    }
                    if let Some(resp) = right_resp {
                        resp.context_menu(|ui| {
                            self.ui_viewport_context_menu(ui, ctx, PaneSide::Right);
                        });
                    }

                    if right_changed && self.sync_enabled {
                        Self::sync_camera_from_to(&self.right, &mut self.left, self.sync_basis, ppp);
                    }

                    // どちらかがGIF/ICOなら両ペインにバーを表示（フィットずれ防止）
                    if any_media {
                        let left_bar = Rect::from_min_max(
                            Pos2::new(left_full.left(), left_full.bottom() - media_h),
                            left_full.max,
                        );
                        let right_bar = Rect::from_min_max(
                            Pos2::new(right_full.left(), right_full.bottom() - media_h),
                            right_full.max,
                        );
                        self.ui_pane_media_bar(ui, left_bar, PaneSide::Left);
                        self.ui_pane_media_bar(ui, right_bar, PaneSide::Right);
                    }
                }

                if !ctx.input(|i| i.raw.hovered_files.is_empty()) {
                    let drop_rect = if self.compare_open {
                        let on_right = is_pointer_on_right_half(ctx).unwrap_or(false);
                        if on_right {
                            Rect::from_min_max(
                                Pos2::new(total_rect.center().x + 1.0, total_rect.top()),
                                total_rect.max,
                            )
                        } else {
                            Rect::from_min_max(
                                total_rect.min,
                                Pos2::new(total_rect.center().x, total_rect.bottom()),
                            )
                        }
                    } else {
                        total_rect
                    };
                    ui.painter().rect_filled(
                        drop_rect,
                        Rounding::ZERO,
                        Color32::from_rgba_unmultiplied(0x4c, 0xc2, 0xff, 24),
                    );
                    ui.painter().rect_stroke(
                        drop_rect.shrink(2.0),
                        Rounding::ZERO,
                        Stroke::new(2.0_f32, ACCENT_SKY),
                    );
                    ctx.request_repaint();
                }
            });

        if self.fullscreen {
            self.ui_bars_fullscreen_overlay(ctx);
        }

        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if !self.fullscreen && !is_max {
            let screen = ctx.screen_rect();
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("win_border"),
            ))
            .rect_stroke(screen, Rounding::ZERO, Stroke::new(1.0_f32, LINE2));
        }

        self.ui_shortcuts_overlay(ctx);

        if !self.fullscreen && !is_max {
            if let Some(rect) = ctx.input(|i| i.viewport().inner_rect) {
                if rect.width() >= 320.0 && rect.height() >= 240.0 {
                    self.config.window_width = rect.width();
                    self.config.window_height = rect.height();
                }
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.config.save();
    }
}
