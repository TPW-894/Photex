use crate::config::{AppConfig, SortMode};
use crate::icons::{
    self, action_btn, ctx_menu_item, ctx_menu_sep, icon_btn, icon_btn_enabled, icon_btn_holdable,
    photex_tooltip, separator_v, sharp_zoom_slider, text_toggle_btn, titlebar_win_btn, Icon,
    ACCENT_SKY, BG, INFO_TEXT, LINE, LINE2, PANEL, PANEL2, PANEL_GLASS, SUB, TEXT,
};
use crate::loader::{list_sibling_images, ChannelMask, LoadedImage, SUPPORTED_EXTS};
use crate::viewer::{
    create_checker_texture, render_image_viewport, CropState, SyncBasis, ViewCamera,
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

struct Pane {
    id: &'static str,
    image: Option<LoadedImage>,
    texture: Option<TextureHandle>,
    applied_mask: ChannelMask,
    applied_filter: crate::config::FilterMode,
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
            applied_mask: ChannelMask::default(),
            applied_filter: filter,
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
        let color_img = loaded.to_color_image(mask);
        let opts = egui::TextureOptions {
            magnification: filter.to_egui(),
            minification: filter.to_egui(),
            ..Default::default()
        };

        let tex = ctx.load_texture(format!("photex_{}", self.id), color_img, opts);
        self.texture = Some(tex);
        self.applied_mask = mask;
        self.applied_filter = filter;

        if !preserve_camera {
            self.camera = ViewCamera::default();
            self.setup_watcher(ctx, path);
            self.refresh_siblings(path, sort_mode);
        }

        self.image = Some(loaded);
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

    fn sync_texture_if_needed(
        &mut self,
        ctx: &egui::Context,
        mask: ChannelMask,
        filter: crate::config::FilterMode,
    ) {
        let Some(img) = &self.image else { return };
        if self.applied_mask != mask || self.applied_filter != filter {
            let color_img = img.to_color_image(mask);
            let opts = egui::TextureOptions {
                magnification: filter.to_egui(),
                minification: filter.to_egui(),
                ..Default::default()
            };
            self.texture = Some(ctx.load_texture(format!("photex_{}", self.id), color_img, opts));
            self.applied_mask = mask;
            self.applied_filter = filter;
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
                if let Some(path) = self.image.as_ref().map(|i| i.path.clone()) {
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
    checker_tex: TextureHandle,
    left: Pane,
    right: Pane,
    active_pane: PaneSide,
    channel_mask: ChannelMask,
    compare_open: bool,
    sync_enabled: bool,
    sync_basis: SyncBasis,
    crop: CropState,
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
        let checker_tex = create_checker_texture(&cc.egui_ctx);
        let filter = config.filter_mode;
        Self {
            config,
            checker_tex,
            left: Pane::new("left", filter),
            right: Pane::new("right", filter),
            active_pane: PaneSide::Left,
            channel_mask: ChannelMask::default(),
            compare_open: false,
            sync_enabled: true,
            sync_basis: SyncBasis::WindowSize,
            crop: CropState::default(),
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
        let res = match side {
            PaneSide::Right => self.right.load_file(ctx, path, mask, filter, sort, false),
            PaneSide::Left => {
                self.crop.active = false;
                self.left.load_file(ctx, path, mask, filter, sort, false)
            }
        };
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

    fn navigate_sibling(&mut self, ctx: &egui::Context, side: PaneSide, delta: isize) {
        let pane = match side {
            PaneSide::Left => &self.left,
            PaneSide::Right => &self.right,
        };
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
        let pane = match side {
            PaneSide::Left => &self.left,
            PaneSide::Right => &self.right,
        };
        let Some(img) = &pane.image else { return };
        if side == PaneSide::Left && self.crop.active {
            let (x, y, w, h) = self.crop.as_u32(img.width, img.height);
            let cropped = img.crop_rgba(x, y, w, h);
            self.copy_rgba_to_clipboard(cropped, w, h);
        } else {
            self.copy_rgba_to_clipboard(img.rgba.clone(), img.width, img.height);
        }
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
        let pane = match side {
            PaneSide::Left => &self.left,
            PaneSide::Right => &self.right,
        };
        let Some(img) = &pane.image else { return };
        let path_str = img.path.to_string_lossy().into_owned();
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if cb.set_text(path_str).is_ok() {
                self.toast("パスをコピーしました");
            }
        }
    }

    fn reveal_in_explorer(&mut self, side: PaneSide) {
        let pane = match side {
            PaneSide::Left => &self.left,
            PaneSide::Right => &self.right,
        };
        let Some(img) = &pane.image else { return };

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let abs = std::fs::canonicalize(&img.path).unwrap_or_else(|_| img.path.clone());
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
            if let Some(parent) = img.path.parent() {
                let _ = Command::new("xdg-open").arg(parent).spawn();
            }
        }
    }

    fn save_cropped_image(&mut self) {
        let Some(img) = &self.left.image else { return };
        let (x, y, w, h) = self.crop.as_u32(img.width, img.height);
        let stem = img
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("cropped");
        let default_name = format!("{stem}_crop.png");

        let mut dialog = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("PNG", &["png"])
            .add_filter("JPEG", &["jpg", "jpeg"])
            .add_filter("WebP", &["webp"])
            .add_filter("TGA", &["tga"])
            .add_filter("BMP", &["bmp"]);
        if let Some(dir) = img.path.parent() {
            dialog = dialog.set_directory(dir);
        }

        if let Some(save_path) = dialog.save_file() {
            let cropped = img.crop_rgba(x, y, w, h);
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
        let (Some(s_img), Some(d_img)) = (&src.image, &dst.image) else {
            return;
        };
        dst.camera.rotation_rad = src.camera.rotation_rad;
        let s_size = Vec2::new(s_img.width as f32, s_img.height as f32);
        let d_size = Vec2::new(d_img.width as f32, d_img.height as f32);

        match basis {
            SyncBasis::WindowSize => {
                let s_fit = src.camera.calc_fit_zoom(src.last_viewport, s_img.width, s_img.height, ppp);
                let d_fit = dst.camera.calc_fit_zoom(dst.last_viewport, d_img.width, d_img.height, ppp);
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

    fn draw_responsive_file_info(ui: &mut egui::Ui, img: &LoadedImage, max_w: f32) {
        if max_w < 24.0 {
            return;
        }
        let font_name = egui::FontId::proportional(11.5);
        let font_meta = egui::FontId::monospace(11.0);

        let dpi_part = img.dpi.map(|d| format!("{d}dpi"));
        let build_meta = |spaced: bool, with_ext: bool| -> String {
            let sep = if spaced { " · " } else { "·" };
            let mut parts: Vec<String> = Vec::with_capacity(5);
            if with_ext && !img.extension.is_empty() {
                parts.push(img.extension.clone());
            }
            parts.push(format!("{}×{}", img.width, img.height));
            parts.push(format!("{}bit", img.bit_depth));
            if let Some(d) = &dpi_part {
                parts.push(d.clone());
            }
            parts.push(img.formatted_size());
            format!("{sep}{}", parts.join(sep))
        };

        let measure = |ui: &egui::Ui, name: &str, meta: &str| -> f32 {
            ui.fonts(|f| {
                let w1 = f.layout_no_wrap(name.to_string(), font_name.clone(), TEXT).size().x;
                let w2 = f.layout_no_wrap(meta.to_string(), font_meta.clone(), INFO_TEXT).size().x;
                w1 + w2
            })
        };

        let meta0 = build_meta(true, true);
        if measure(ui, &img.file_name, &meta0) <= max_w {
            ui.label(egui::RichText::new(&img.file_name).font(font_name).color(TEXT));
            ui.label(egui::RichText::new(meta0).font(font_meta).color(INFO_TEXT));
            return;
        }

        let meta1 = build_meta(false, true);
        if measure(ui, &img.file_name, &meta1) <= max_w {
            ui.label(egui::RichText::new(&img.file_name).font(font_name).color(TEXT));
            ui.label(egui::RichText::new(meta1).font(font_meta).color(INFO_TEXT));
            return;
        }

        let meta2 = build_meta(false, false);
        if measure(ui, &img.file_name, &meta2) <= max_w {
            ui.label(egui::RichText::new(&img.file_name).font(font_name).color(TEXT));
            ui.label(egui::RichText::new(meta2).font(font_meta).color(INFO_TEXT));
            return;
        }

        let chars: Vec<char> = img.file_name.chars().collect();
        let meta_w = ui.fonts(|f| f.layout_no_wrap(meta2.clone(), font_meta.clone(), INFO_TEXT).size().x);
        let avail_name = (max_w - meta_w).max(0.0);

        if avail_name > 18.0 {
            let mut trimmed = String::new();
            for start in 1..chars.len() {
                let candidate: String = std::iter::once('…')
                    .chain(chars[start..].iter().copied())
                    .collect();
                let w = ui.fonts(|f| f.layout_no_wrap(candidate.clone(), font_name.clone(), TEXT).size().x);
                if w <= avail_name {
                    trimmed = candidate;
                    break;
                }
            }
            if !trimmed.is_empty() {
                ui.label(egui::RichText::new(trimmed).font(font_name).color(TEXT));
            }
        }
        if meta_w <= max_w {
            ui.label(egui::RichText::new(meta2).font(font_meta).color(INFO_TEXT));
        }
    }

    fn handle_global_inputs(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.initial_file.take() {
            self.load_into_pane(ctx, &path, PaneSide::Left);
        }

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

        // ドラッグ＆ドロップ（拡張子違いもマジックバイトで自動判別、非対応時はエラー表示）
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let side = if self.compare_open {
                match is_pointer_on_right_half(ctx) {
                    Some(true) => PaneSide::Right,
                    Some(false) => PaneSide::Left,
                    None if self.right.image.is_none() && self.left.image.is_some() => PaneSide::Right,
                    None => PaneSide::Left,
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

        let copy_pressed = ctx.input(|i| {
            i.events.iter().any(|e| matches!(e, egui::Event::Copy))
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::C))
        });
        if copy_pressed {
            let target = if self.compare_open {
                self.active_pane
            } else {
                PaneSide::Left
            };
            self.copy_pane_image(target);
        }

        let prev = ctx.input(|i| {
            i.key_pressed(egui::Key::ArrowLeft)
                || i.pointer.button_clicked(egui::PointerButton::Extra1)
        });
        let next = ctx.input(|i| {
            i.key_pressed(egui::Key::ArrowRight)
                || i.pointer.button_clicked(egui::PointerButton::Extra2)
        });
        if prev || next {
            let target = if self.compare_open {
                is_pointer_on_right_half(ctx)
                    .map(|r| if r { PaneSide::Right } else { PaneSide::Left })
                    .unwrap_or(self.active_pane)
            } else {
                PaneSide::Left
            };
            self.navigate_sibling(ctx, target, if prev { -1 } else { 1 });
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
        ui.set_min_width(225.0);
        let (has_img, has_siblings, has_rot) = {
            let pane = match side {
                PaneSide::Left => &self.left,
                PaneSide::Right => &self.right,
            };
            (
                pane.image.is_some(),
                pane.siblings.len() > 1,
                pane.camera.rotation_rad.abs() > 0.001,
            )
        };
        let ppp = ctx.pixels_per_point();

        if ctx_menu_item(ui, "画像を開く...", "", true) {
            self.open_file_dialog(ctx, side);
        }
        if ctx_menu_item(ui, "画像をコピー", "Ctrl+C", has_img) {
            self.copy_pane_image(side);
        }
        if ctx_menu_item(ui, "ファイルパスをコピー", "", has_img) {
            self.copy_path_to_clipboard(side);
        }
        if ctx_menu_item(ui, "ファイルの場所を開く", "", has_img) {
            self.reveal_in_explorer(side);
        }

        ctx_menu_sep(ui);

        if ctx_menu_item(ui, "ウィンドウに合わせる", "F", has_img) {
            match side {
                PaneSide::Left => {
                    if let Some(img) = &self.left.image {
                        self.left.camera.fit(self.left.last_viewport, img.width, img.height, ppp);
                        if self.compare_open && self.sync_enabled {
                            Self::sync_camera_from_to(&self.left, &mut self.right, self.sync_basis, ppp);
                        }
                    }
                }
                PaneSide::Right => {
                    if let Some(img) = &self.right.image {
                        self.right.camera.fit(self.right.last_viewport, img.width, img.height, ppp);
                        if self.compare_open && self.sync_enabled {
                            Self::sync_camera_from_to(&self.right, &mut self.left, self.sync_basis, ppp);
                        }
                    }
                }
            }
        }
        if ctx_menu_item(ui, "100% で表示", "X / 中クリック", has_img) {
            match side {
                PaneSide::Left => {
                    self.left.camera.set_100_percent();
                    if self.compare_open && self.sync_enabled {
                        Self::sync_camera_from_to(&self.left, &mut self.right, self.sync_basis, ppp);
                    }
                }
                PaneSide::Right => {
                    self.right.camera.set_100_percent();
                    if self.compare_open && self.sync_enabled {
                        Self::sync_camera_from_to(&self.right, &mut self.left, self.sync_basis, ppp);
                    }
                }
            }
        }

        ctx_menu_sep(ui);

        let can_rot = has_img && !self.crop.active;
        if ctx_menu_item(ui, "左に90°回転", "Shift+Z", can_rot) {
            match side {
                PaneSide::Left => {
                    self.left.camera.rotation_rad -= std::f32::consts::FRAC_PI_2;
                    if self.compare_open && self.sync_enabled {
                        self.right.camera.rotation_rad = self.left.camera.rotation_rad;
                    }
                }
                PaneSide::Right => {
                    self.right.camera.rotation_rad -= std::f32::consts::FRAC_PI_2;
                    if self.compare_open && self.sync_enabled {
                        self.left.camera.rotation_rad = self.right.camera.rotation_rad;
                    }
                }
            }
        }
        if ctx_menu_item(ui, "右に90°回転", "Shift+C", can_rot) {
            match side {
                PaneSide::Left => {
                    self.left.camera.rotation_rad += std::f32::consts::FRAC_PI_2;
                    if self.compare_open && self.sync_enabled {
                        self.right.camera.rotation_rad = self.left.camera.rotation_rad;
                    }
                }
                PaneSide::Right => {
                    self.right.camera.rotation_rad += std::f32::consts::FRAC_PI_2;
                    if self.compare_open && self.sync_enabled {
                        self.left.camera.rotation_rad = self.right.camera.rotation_rad;
                    }
                }
            }
        }
        if ctx_menu_item(ui, "回転をリセット", "V", can_rot && has_rot) {
            self.left.camera.rotation_rad = 0.0;
            if self.compare_open && self.sync_enabled {
                self.right.camera.rotation_rad = 0.0;
            }
        }

        ctx_menu_sep(ui);

        if ctx_menu_item(ui, "前の画像", "←", has_siblings) {
            self.navigate_sibling(ctx, side, -1);
        }
        if ctx_menu_item(ui, "次の画像", "→", has_siblings) {
            self.navigate_sibling(ctx, side, 1);
        }

        ctx_menu_sep(ui);

        let crop_label = if self.crop.active {
            "トリミングを終了"
        } else {
            "トリミング"
        };
        if ctx_menu_item(ui, crop_label, "", self.left.image.is_some()) {
            self.crop.active = !self.crop.active;
            if self.crop.active {
                if let Some(img) = &self.left.image {
                    self.left.camera.rotation_rad = 0.0;
                    self.crop.reset_to_image(img.width, img.height);
                }
            }
        }
        let split_label = if self.compare_open {
            "1ペイン表示に戻す"
        } else {
            "2ペイン比較を開く"
        };
        if ctx_menu_item(ui, split_label, "", true) {
            self.compare_open = !self.compare_open;
            self.left.camera.fit_pending = true;
            self.right.camera.fit_pending = true;
        }
        let fs_label = if self.fullscreen {
            "フルスクリーン解除"
        } else {
            "フルスクリーン"
        };
        if ctx_menu_item(ui, fs_label, if self.fullscreen { "Esc" } else { "" }, true) {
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
                235.0 + win_ctl_w
            } else {
                295.0 + win_ctl_w
            };
            let avail_info_w = (bar_rect.width() - right_btns_w - 28.0).max(0.0);

            if !self.compare_open {
                if let Some(img) = self.left.image.clone() {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    Self::draw_responsive_file_info(ui, &img, avail_info_w);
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

            if let Some((msg, _)) = &self.status_toast {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(msg)
                        .monospace()
                        .color(ACCENT_SKY)
                        .size(11.0),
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

                let has_left = self.left.image.is_some();

                if icon_btn(ui, Icon::Shortcuts, self.show_shortcuts, "ショートカット一覧")
                    .clicked()
                {
                    self.show_shortcuts = !self.show_shortcuts;
                }

                if icon_btn_enabled(
                    ui,
                    Icon::Crop,
                    self.crop.active,
                    has_left,
                    "トリミング",
                )
                .clicked()
                {
                    self.crop.active = !self.crop.active;
                    if self.crop.active {
                        if let Some(img) = &self.left.image {
                            self.left.camera.rotation_rad = 0.0;
                            self.crop.reset_to_image(img.width, img.height);
                        }
                    }
                }

                if self.compare_open {
                    separator_v(ui);
                    let ppp = ctx.pixels_per_point();

                    if icon_btn(ui, Icon::Swap, false, "左右の画像を入れ替え").clicked() {
                        std::mem::swap(&mut self.left.image, &mut self.right.image);
                        std::mem::swap(&mut self.left.texture, &mut self.right.texture);
                        std::mem::swap(&mut self.left.siblings, &mut self.right.siblings);
                        std::mem::swap(&mut self.left.sibling_index, &mut self.right.sibling_index);
                        std::mem::swap(&mut self.left._watcher, &mut self.right._watcher);
                        std::mem::swap(&mut self.left.reload_rx, &mut self.right.reload_rx);
                        self.left.camera.fit_pending = true;
                        self.right.camera.fit_pending = true;
                        self.crop.active = false;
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

                    // 2ペイン時：同期設定の左隣に配置
                    if icon_btn(ui, Icon::SplitPane, self.compare_open, "2ペイン比較を閉じる")
                        .clicked()
                    {
                        self.compare_open = false;
                        self.left.camera.fit_pending = true;
                    }
                } else {
                    if icon_btn_enabled(
                        ui,
                        Icon::RevealFolder,
                        false,
                        has_left,
                        "ファイルの場所を開く",
                    )
                    .clicked()
                    {
                        self.reveal_in_explorer(PaneSide::Left);
                    }

                    if icon_btn_enabled(ui, Icon::CopyPath, false, has_left, "ファイルパスをコピー")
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

                    // 1ペイン時：「開く」の左にセパレータを挟んで配置
                    separator_v(ui);
                    if icon_btn(ui, Icon::SplitPane, self.compare_open, "2ペイン比較を開く")
                        .clicked()
                    {
                        self.compare_open = true;
                        self.left.camera.fit_pending = true;
                        self.right.camera.fit_pending = true;
                    }
                }
            });
        });
    }

    fn draw_crop_bar_contents(&mut self, ui: &mut egui::Ui, bar_rect: Rect) {
        let Some((img_w, img_h)) = self.left.image.as_ref().map(|i| (i.width, i.height)) else {
            return;
        };
        ui.painter().line_segment(
            [bar_rect.left_bottom(), bar_rect.right_bottom()],
            Stroke::new(1.0_f32, LINE),
        );

        ui.horizontal_centered(|ui| {
            ui.label(egui::RichText::new("CROP").monospace().color(ACCENT_SKY).size(11.0));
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
                    self.copy_pane_image(PaneSide::Left);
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
            let has_siblings = match nav_side {
                PaneSide::Left => self.left.siblings.len() > 1,
                PaneSide::Right => self.right.siblings.len() > 1,
            };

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
                if let Some(p) = self.left.image.as_ref().map(|i| i.path.clone()) {
                    self.left.refresh_siblings(&p, self.config.sort_mode);
                }
                if let Some(p) = self.right.image.as_ref().map(|i| i.path.clone()) {
                    self.right.refresh_siblings(&p, self.config.sort_mode);
                }
                self.toast(format!("並び替え: {}", self.config.sort_mode.label()));
            }

            separator_v(ui);

            if text_toggle_btn(ui, "R", self.channel_mask.r, 26.0, "赤チャンネル（単独でグレースケール表示）")
                .clicked()
            {
                self.channel_mask.r = !self.channel_mask.r;
            }
            if text_toggle_btn(ui, "G", self.channel_mask.g, 26.0, "緑チャンネル（単独でグレースケール表示）")
                .clicked()
            {
                self.channel_mask.g = !self.channel_mask.g;
            }
            if text_toggle_btn(ui, "B", self.channel_mask.b, 26.0, "青チャンネル（単独でグレースケール表示）")
                .clicked()
            {
                self.channel_mask.b = !self.channel_mask.b;
            }
            if text_toggle_btn(ui, "A", self.channel_mask.a, 26.0, "アルファチャンネル（単独でグレースケール表示）")
                .clicked()
            {
                self.channel_mask.a = !self.channel_mask.a;
            }

            separator_v(ui);

            let bg_icon = match self.config.background {
                crate::config::BackgroundMode::Black => Icon::BgBlack,
                crate::config::BackgroundMode::White => Icon::BgWhite,
                crate::config::BackgroundMode::Checker => Icon::BgChecker,
            };
            if icon_btn(
                ui,
                bg_icon,
                false,
                &format!("{}（クリックで切替）", self.config.background.label()),
            )
            .clicked()
            {
                self.config.background = self.config.background.next();
            }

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
                        "フルスクリーン解除 (Esc)"
                    } else {
                        "フルスクリーン"
                    },
                )
                .clicked()
                {
                    self.fullscreen = !self.fullscreen;
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
                }

                separator_v(ui);

                let pct = (self.left.camera.zoom * 100.0).round() as u32;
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
                                self.left.camera.zoom = (v / 100.0).clamp(0.05, 32.0);
                                self.left.camera.fit_pending = false;
                                if self.compare_open && self.sync_enabled {
                                    let ppp = ctx.pixels_per_point();
                                    Self::sync_camera_from_to(
                                        &self.left,
                                        &mut self.right,
                                        self.sync_basis,
                                        ppp,
                                    );
                                }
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

                let mut z = self.left.camera.zoom;
                if sharp_zoom_slider(ui, &mut z, 96.0) {
                    self.left.camera.zoom = z;
                    self.left.camera.fit_pending = false;
                    if self.compare_open && self.sync_enabled {
                        let ppp = ctx.pixels_per_point();
                        Self::sync_camera_from_to(&self.left, &mut self.right, self.sync_basis, ppp);
                    }
                }

                let has_img = self.left.image.is_some();
                // 1:1ボタンはハイライトなし
                if icon_btn_enabled(
                    ui,
                    Icon::Zoom100,
                    false,
                    has_img,
                    "100% で表示 (X / 中クリック)",
                )
                .clicked()
                {
                    self.left.camera.set_100_percent();
                    if self.compare_open && self.sync_enabled {
                        let ppp = ctx.pixels_per_point();
                        Self::sync_camera_from_to(&self.left, &mut self.right, self.sync_basis, ppp);
                    }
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
                    if let Some(img) = &self.left.image {
                        let ppp = ctx.pixels_per_point();
                        self.left
                            .camera
                            .fit(self.left.last_viewport, img.width, img.height, ppp);
                        if self.compare_open && self.sync_enabled {
                            Self::sync_camera_from_to(
                                &self.left,
                                &mut self.right,
                                self.sync_basis,
                                ppp,
                            );
                        }
                    }
                }

                separator_v(ui);

                // 回転UI（左長押し: なめらか回転 / Shift+クリック: 90°回転）
                let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.05);
                let shift = ui.input(|i| i.modifiers.shift);
                let primary_down = ui.input(|i| i.pointer.primary_down());
                let rot_speed = 110.0_f32.to_radians();
                let has_rot = self.left.camera.rotation_rad.abs() > 0.001
                    || (self.compare_open && self.right.camera.rotation_rad.abs() > 0.001);

                if icon_btn_enabled(
                    ui,
                    Icon::RotateReset,
                    false,
                    has_img && has_rot && !self.crop.active,
                    "回転をリセット (V)",
                )
                .clicked()
                {
                    self.left.camera.rotation_rad = 0.0;
                    if self.compare_open && self.sync_enabled {
                        self.right.camera.rotation_rad = 0.0;
                    }
                }

                let cw_resp = icon_btn_holdable(
                    ui,
                    Icon::RotateCw,
                    false,
                    has_img && !self.crop.active,
                    "右に回転（長押し: なめらか / Shift+クリック: 90° / C）",
                );
                if shift && cw_resp.clicked() {
                    self.left.camera.rotation_rad += std::f32::consts::FRAC_PI_2;
                    if self.compare_open && self.sync_enabled {
                        self.right.camera.rotation_rad = self.left.camera.rotation_rad;
                    }
                } else if !shift
                    && primary_down
                    && (cw_resp.is_pointer_button_down_on()
                        || cw_resp.dragged_by(egui::PointerButton::Primary))
                {
                    self.left.camera.rotation_rad += rot_speed * dt;
                    if self.compare_open && self.sync_enabled {
                        self.right.camera.rotation_rad = self.left.camera.rotation_rad;
                    }
                    ctx.request_repaint();
                }

                let ccw_resp = icon_btn_holdable(
                    ui,
                    Icon::RotateCcw,
                    false,
                    has_img && !self.crop.active,
                    "左に回転（長押し: なめらか / Shift+クリック: 90° / Z）",
                );
                if shift && ccw_resp.clicked() {
                    self.left.camera.rotation_rad -= std::f32::consts::FRAC_PI_2;
                    if self.compare_open && self.sync_enabled {
                        self.right.camera.rotation_rad = self.left.camera.rotation_rad;
                    }
                } else if !shift
                    && primary_down
                    && (ccw_resp.is_pointer_button_down_on()
                        || ccw_resp.dragged_by(egui::PointerButton::Primary))
                {
                    self.left.camera.rotation_rad -= rot_speed * dt;
                    if self.compare_open && self.sync_enabled {
                        self.right.camera.rotation_rad = self.left.camera.rotation_rad;
                    }
                    ctx.request_repaint();
                }
            });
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

        if self.crop.active && self.left.image.is_some() {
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

            if self.crop.active && self.left.image.is_some() {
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

    fn ui_pane_header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, header_rect: Rect, side: PaneSide) {
        ui.painter().rect_filled(header_rect, Rounding::ZERO, PANEL);
        ui.painter().line_segment(
            [header_rect.left_bottom(), header_rect.right_bottom()],
            Stroke::new(1.0_f32, LINE),
        );

        let (img_opt, has_siblings) = {
            let pane = match side {
                PaneSide::Left => &self.left,
                PaneSide::Right => &self.right,
            };
            (pane.image.clone(), pane.siblings.len() > 1)
        };
        let has_img = img_opt.is_some();

        let mut header_ui = ui.new_child(
            egui::UiBuilder::new().max_rect(header_rect.shrink2(Vec2::new(8.0, 3.0))),
        );
        header_ui.horizontal_centered(|ui| {
            let avail_info_w = (header_rect.width() - 210.0).max(0.0);
            if let Some(img) = img_opt {
                ui.spacing_mut().item_spacing.x = 0.0;
                Self::draw_responsive_file_info(ui, &img, avail_info_w);
                ui.spacing_mut().item_spacing.x = 6.0;
            } else {
                let label = match side {
                    PaneSide::Left => "左ペイン（未選択）",
                    PaneSide::Right => "右ペイン（未選択）",
                };
                ui.label(egui::RichText::new(label).color(SUB).size(11.0));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, Icon::Open, false, "このペインに画像を開く").clicked() {
                    self.open_file_dialog(ctx, side);
                }
                if icon_btn_enabled(ui, Icon::RevealFolder, false, has_img, "ファイルの場所を開く")
                    .clicked()
                {
                    self.reveal_in_explorer(side);
                }
                if icon_btn_enabled(ui, Icon::CopyPath, false, has_img, "ファイルパスをコピー")
                    .clicked()
                {
                    self.copy_path_to_clipboard(side);
                }
                if icon_btn_enabled(ui, Icon::CopyImage, false, has_img, "画像をコピー").clicked() {
                    self.copy_pane_image(side);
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
            PaneSide::Right => "比較する画像をここにドラッグ＆ドロップ",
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

                let box_size = Vec2::new(470.0, 360.0);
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
                        ("中クリック / X", "100% で表示"),
                        ("Z / C", "左 / 右になめらかに回転"),
                        ("Shift + Z / C", "左 / 右に90°回転"),
                        ("V", "回転をリセット (0°)"),
                        ("戻る・進むボタン / ← →", "フォルダ内の前・次の画像へ切替"),
                        ("Ctrl + C", "画像をコピー（トリミング中は選択範囲）"),
                        ("右クリック", "コンテキストメニューを開く"),
                        ("Esc", "トリミング解除 / フルスクリーン解除"),
                    ];
                    egui::Grid::new("shortcuts_custom_grid")
                        .num_columns(2)
                        .spacing([20.0, 7.0])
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

        let checker_id = self.checker_tex.id();

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG))
            .show(ctx, |ui| {
                let total_rect = ui.available_rect_before_wrap();
                let allow_kb = !ctx.wants_keyboard_input() && !self.show_shortcuts;
                let ppp = ctx.pixels_per_point();

                if !self.compare_open {
                    self.left.last_viewport = total_rect;
                    if let (Some(img), Some(tex)) = (&self.left.image, &self.left.texture) {
                        let res = render_image_viewport(
                            ui,
                            total_rect,
                            tex.id(),
                            checker_id,
                            img.width,
                            img.height,
                            self.config.background,
                            &mut self.left.camera,
                            Some(&mut self.crop),
                            allow_kb,
                        );
                        res.response.context_menu(|ui| {
                            self.ui_viewport_context_menu(ui, ctx, PaneSide::Left);
                        });
                    } else {
                        self.ui_empty_dropzone(ui, total_rect, PaneSide::Left);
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
                    let left_view = Rect::from_min_max(
                        Pos2::new(left_full.left(), left_full.top() + header_h),
                        left_full.max,
                    );
                    let right_view = Rect::from_min_max(
                        Pos2::new(right_full.left(), right_full.top() + header_h),
                        right_full.max,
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

                    let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                    let on_right = hover_pos.map(|p| right_view.contains(p)).unwrap_or(false);
                    if let Some(pos) = hover_pos {
                        if left_view.contains(pos) {
                            self.active_pane = PaneSide::Left;
                        } else if right_view.contains(pos) {
                            self.active_pane = PaneSide::Right;
                        }
                    }

                    let kb_left = allow_kb && !on_right;
                    let kb_right = allow_kb && on_right;

                    let mut left_changed = false;
                    let mut left_resp = None;
                    if let (Some(img), Some(tex)) = (&self.left.image, &self.left.texture) {
                        let res = render_image_viewport(
                            ui,
                            left_view,
                            tex.id(),
                            checker_id,
                            img.width,
                            img.height,
                            self.config.background,
                            &mut self.left.camera,
                            Some(&mut self.crop),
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
                    if let (Some(img), Some(tex)) = (&self.right.image, &self.right.texture) {
                        let res = render_image_viewport(
                            ui,
                            right_view,
                            tex.id(),
                            checker_id,
                            img.width,
                            img.height,
                            self.config.background,
                            &mut self.right.camera,
                            None,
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