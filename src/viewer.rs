use crate::config::BackgroundTone;
use crate::icons::{
    ACCENT_SKY, CHECKER_DARK_A, CHECKER_DARK_B, CHECKER_LIGHT_A, CHECKER_LIGHT_B, TEXT,
};
use eframe::egui::{
    self, Color32, ColorImage, CursorIcon, Painter, Pos2, Rect, Response, Rounding, Sense, Stroke,
    TextureHandle, TextureId, TextureOptions, TextureWrapMode, Ui, Vec2,
};

#[derive(Debug, Clone, Copy)]
pub struct ViewCamera {
    pub zoom: f32,
    pub center_uv: Vec2,
    pub rotation_rad: f32,
    pub fit_pending: bool,
}

impl Default for ViewCamera {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            center_uv: Vec2::new(0.5, 0.5),
            rotation_rad: 0.0,
            fit_pending: true,
        }
    }
}

impl ViewCamera {
    pub fn rotated_bounds(&self, img_w: u32, img_h: u32) -> Vec2 {
        let w = img_w as f32;
        let h = img_h as f32;
        let c = self.rotation_rad.cos().abs();
        let s = self.rotation_rad.sin().abs();
        Vec2::new(w * c + h * s, w * s + h * c)
    }

    pub fn calc_fit_zoom(&self, viewport: Rect, img_w: u32, img_h: u32, ppp: f32) -> f32 {
        let bounds = self.rotated_bounds(img_w, img_h);
        let pad = 12.0;
        let vw = (viewport.width() - pad).max(16.0) * ppp;
        let vh = (viewport.height() - pad).max(16.0) * ppp;
        (vw / bounds.x.max(1.0))
            .min(vh / bounds.y.max(1.0))
            .clamp(0.05, 32.0)
    }

    pub fn fit(&mut self, viewport: Rect, img_w: u32, img_h: u32, ppp: f32) {
        self.zoom = self.calc_fit_zoom(viewport, img_w, img_h, ppp);
        self.center_uv = Vec2::new(0.5, 0.5);
        self.fit_pending = false;
    }

    pub fn set_100_percent(&mut self) {
        self.zoom = 1.0;
        self.center_uv = Vec2::new(0.5, 0.5);
        self.fit_pending = false;
    }

    pub fn pt_per_px(&self, ppp: f32) -> f32 {
        self.zoom / ppp.max(0.5)
    }

    pub fn image_rect_unrotated(&self, viewport: Rect, img_size: Vec2, ppp: f32) -> Rect {
        let s = self.pt_per_px(ppp);
        let disp = img_size * s;
        let min =
            viewport.center() - Vec2::new(self.center_uv.x * disp.x, self.center_uv.y * disp.y);
        Rect::from_min_size(min, disp)
    }

    pub fn zoom_at(
        &mut self,
        viewport: Rect,
        img_size: Vec2,
        ppp: f32,
        anchor_screen: Pos2,
        factor: f32,
    ) {
        let old_s = self.pt_per_px(ppp);
        let rel = anchor_screen - viewport.center();
        let uv_at_anchor = Vec2::new(
            self.center_uv.x + rel.x / (img_size.x * old_s),
            self.center_uv.y + rel.y / (img_size.y * old_s),
        );

        self.zoom = (self.zoom * factor).clamp(0.05, 32.0);
        let new_s = self.pt_per_px(ppp);
        self.center_uv = Vec2::new(
            uv_at_anchor.x - rel.x / (img_size.x * new_s),
            uv_at_anchor.y - rel.y / (img_size.y * new_s),
        );
        self.clamp_center();
        self.fit_pending = false;
    }

    pub fn pan_by_screen_delta(&mut self, delta_pt: Vec2, img_size: Vec2, ppp: f32) {
        let s = self.pt_per_px(ppp);
        self.center_uv.x -= delta_pt.x / (img_size.x * s).max(1.0);
        self.center_uv.y -= delta_pt.y / (img_size.y * s).max(1.0);
        self.clamp_center();
        self.fit_pending = false;
    }

    pub fn clamp_center(&mut self) {
        self.center_uv.x = self.center_uv.x.clamp(-0.6, 1.6);
        self.center_uv.y = self.center_uv.y.clamp(-0.6, 1.6);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncBasis {
    PixelSize,
    WindowSize,
}

impl SyncBasis {
    pub fn toggle(self) -> Self {
        match self {
            Self::PixelSize => Self::WindowSize,
            Self::WindowSize => Self::PixelSize,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PixelSize => "同期基準: ピクセルサイズ",
            Self::WindowSize => "同期基準: ウィンドウサイズ",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CropRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropHandle {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Top,
    Bottom,
    Left,
    Right,
    Move,
}

#[derive(Debug, Clone)]
pub struct CropState {
    pub active: bool,
    pub rect: CropRect,
    pub dragging: Option<CropHandle>,
    pub drag_start_pos: Pos2,
    pub drag_start_rect: CropRect,
}

impl Default for CropState {
    fn default() -> Self {
        let r = CropRect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
        };
        Self {
            active: false,
            rect: r,
            dragging: None,
            drag_start_pos: Pos2::ZERO,
            drag_start_rect: r,
        }
    }
}

impl CropState {
    pub fn reset_to_image(&mut self, img_w: u32, img_h: u32) {
        let margin_x = (img_w as f32 * 0.1).floor();
        let margin_y = (img_h as f32 * 0.1).floor();
        self.rect = CropRect {
            x: margin_x,
            y: margin_y,
            w: (img_w as f32 - margin_x * 2.0).max(1.0).floor(),
            h: (img_h as f32 - margin_y * 2.0).max(1.0).floor(),
        };
        self.dragging = None;
    }

    pub fn clamp_to_image(&mut self, img_w: u32, img_h: u32) {
        let mw = img_w as f32;
        let mh = img_h as f32;
        self.rect.w = self.rect.w.round().clamp(1.0, mw);
        self.rect.h = self.rect.h.round().clamp(1.0, mh);
        self.rect.x = self.rect.x.round().clamp(0.0, (mw - self.rect.w).max(0.0));
        self.rect.y = self.rect.y.round().clamp(0.0, (mh - self.rect.h).max(0.0));
    }

    pub fn as_u32(&self, img_w: u32, img_h: u32) -> (u32, u32, u32, u32) {
        let w = (self.rect.w.round() as u32).clamp(1, img_w);
        let h = (self.rect.h.round() as u32).clamp(1, img_h);
        let x = (self.rect.x.round() as u32).min(img_w.saturating_sub(w));
        let y = (self.rect.y.round() as u32).min(img_h.saturating_sub(h));
        (x, y, w, h)
    }
}

pub fn create_checker_textures(ctx: &egui::Context) -> (TextureHandle, TextureHandle) {
    let opts = TextureOptions {
        magnification: egui::TextureFilter::Nearest,
        minification: egui::TextureFilter::Nearest,
        wrap_mode: TextureWrapMode::Repeat,
        mipmap_mode: None,
    };
    let dark = ctx.load_texture(
        "photex_checker_dark",
        ColorImage {
            size: [2, 2],
            pixels: vec![CHECKER_DARK_A, CHECKER_DARK_B, CHECKER_DARK_B, CHECKER_DARK_A],
        },
        opts,
    );
    let light = ctx.load_texture(
        "photex_checker_light",
        ColorImage {
            size: [2, 2],
            pixels: vec![CHECKER_LIGHT_A, CHECKER_LIGHT_B, CHECKER_LIGHT_B, CHECKER_LIGHT_A],
        },
        opts,
    );
    (dark, light)
}

pub fn draw_background(
    painter: &Painter,
    rect: Rect,
    tone: BackgroundTone,
    checker_enabled: bool,
    checker_dark: TextureId,
    checker_light: TextureId,
) {
    if !checker_enabled {
        let fill = match tone {
            BackgroundTone::Black => Color32::BLACK,
            BackgroundTone::White => Color32::WHITE,
        };
        painter.rect_filled(rect, Rounding::ZERO, fill);
    } else {
        let tex = match tone {
            BackgroundTone::Black => checker_dark,
            BackgroundTone::White => checker_light,
        };
        let tile_pt = 24.0;
        let uv = Rect::from_min_max(
            Pos2::ZERO,
            Pos2::new(rect.width() / tile_pt, rect.height() / tile_pt),
        );
        painter.image(tex, rect, uv, Color32::WHITE);
    }
}

fn draw_rotated_quad(painter: &Painter, img_rect: Rect, texture_id: TextureId, rad: f32) {
    let center = img_rect.center();
    let (sin, cos) = rad.sin_cos();
    let rot = |p: Pos2| {
        let d = p - center;
        Pos2::new(center.x + d.x * cos - d.y * sin, center.y + d.x * sin + d.y * cos)
    };

    let corners = [
        (rot(img_rect.left_top()), Pos2::new(0.0, 0.0)),
        (rot(img_rect.right_top()), Pos2::new(1.0, 0.0)),
        (rot(img_rect.right_bottom()), Pos2::new(1.0, 1.0)),
        (rot(img_rect.left_bottom()), Pos2::new(0.0, 1.0)),
    ];

    let mut mesh = egui::Mesh::with_texture(texture_id);
    for (pos, uv) in corners {
        mesh.vertices.push(egui::epaint::Vertex {
            pos,
            uv,
            color: Color32::WHITE,
        });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

pub struct PaneInteraction {
    pub camera_changed: bool,
    pub response: Response,
}

#[allow(clippy::too_many_arguments)]
pub fn render_image_viewport(
    ui: &mut Ui,
    viewport: Rect,
    texture_id: TextureId,
    checker_dark: TextureId,
    checker_light: TextureId,
    img_w: u32,
    img_h: u32,
    bg_tone: BackgroundTone,
    checker_enabled: bool,
    camera: &mut ViewCamera,
    crop: Option<&mut CropState>,
    allow_keyboard: bool,
) -> PaneInteraction {
    let ppp = ui.ctx().pixels_per_point();
    let img_size = Vec2::new(img_w as f32, img_h as f32);

    if camera.fit_pending {
        camera.fit(viewport, img_w, img_h, ppp);
    }

    let response = ui.allocate_rect(viewport, Sense::click_and_drag());
    let painter = ui.painter_at(viewport);
    draw_background(
        &painter,
        viewport,
        bg_tone,
        checker_enabled,
        checker_dark,
        checker_light,
    );

    let crop_active = crop.as_ref().map(|c| c.active).unwrap_or(false);
    let draw_rad = if crop_active { 0.0 } else { camera.rotation_rad };
    let img_rect = camera.image_rect_unrotated(viewport, img_size, ppp);
    draw_rotated_quad(&painter, img_rect, texture_id, draw_rad);

    let mut camera_changed = false;

    let mut crop_captured_drag = false;
    if let Some(crop_state) = crop {
        if crop_state.active {
            crop_captured_drag =
                handle_and_draw_crop(ui, &painter, viewport, img_rect, img_w, img_h, crop_state);
        }
    }

    let hover_pos = ui.input(|i| i.pointer.hover_pos());
    let pointer_in_view = hover_pos.map(|p| viewport.contains(p)).unwrap_or(false);

    if pointer_in_view {
        let scroll_y = ui.input(|i| i.raw_scroll_delta.y);
        if scroll_y.abs() > 0.01 {
            let factor = if scroll_y > 0.0 { 1.15 } else { 1.0 / 1.15 };
            let anchor = hover_pos.unwrap_or_else(|| viewport.center());
            camera.zoom_at(viewport, img_size, ppp, anchor, factor);
            camera_changed = true;
        }
    }

    // 中クリック単独で 100% 表示
    if response.clicked_by(egui::PointerButton::Middle) {
        camera.set_100_percent();
        camera_changed = true;
    }

    if response.double_clicked() && !crop_captured_drag {
        camera.fit(viewport, img_w, img_h, ppp);
        camera_changed = true;
    }

    // 中ボタンドラッグはトリミング中も常にパン可能 / 左ドラッグはトリミング外でパン
    if response.dragged_by(egui::PointerButton::Middle) {
        let delta = response.drag_delta();
        if delta != Vec2::ZERO {
            camera.pan_by_screen_delta(delta, img_size, ppp);
            camera_changed = true;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    } else if !crop_captured_drag && response.dragged_by(egui::PointerButton::Primary) {
        let delta = response.drag_delta();
        if delta != Vec2::ZERO {
            camera.pan_by_screen_delta(delta, img_size, ppp);
            camera_changed = true;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    if allow_keyboard {
        let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.05);
        let (q, e, w, a, s, d, f_p, r_p, z_down, c_down, z_p, c_p, x_p, ctrl, shift) =
            ui.input(|i| {
                (
                    i.key_down(egui::Key::Q),
                    i.key_down(egui::Key::E),
                    i.key_down(egui::Key::W),
                    i.key_down(egui::Key::A),
                    i.key_down(egui::Key::S),
                    i.key_down(egui::Key::D),
                    i.key_pressed(egui::Key::F),
                    i.key_pressed(egui::Key::R),
                    i.key_down(egui::Key::Z),
                    i.key_down(egui::Key::C),
                    i.key_pressed(egui::Key::Z),
                    i.key_pressed(egui::Key::C),
                    i.key_pressed(egui::Key::X),
                    i.modifiers.ctrl,
                    i.modifiers.shift,
                )
            });

        let anchor = if pointer_in_view {
            hover_pos.unwrap_or_else(|| viewport.center())
        } else {
            viewport.center()
        };

        if !ctrl {
            if e && !q {
                let factor = (2.2_f32).powf(dt);
                camera.zoom_at(viewport, img_size, ppp, anchor, factor);
                camera_changed = true;
                ui.ctx().request_repaint();
            } else if q && !e {
                let factor = (1.0 / 2.2_f32).powf(dt);
                camera.zoom_at(viewport, img_size, ppp, anchor, factor);
                camera_changed = true;
                ui.ctx().request_repaint();
            }

            let pan_speed = 620.0 * dt;
            let mut pan = Vec2::ZERO;
            if w {
                pan.y += pan_speed;
            }
            if s {
                pan.y -= pan_speed;
            }
            if a {
                pan.x += pan_speed;
            }
            if d {
                pan.x -= pan_speed;
            }
            if pan != Vec2::ZERO {
                camera.pan_by_screen_delta(pan, img_size, ppp);
                camera_changed = true;
                ui.ctx().request_repaint();
            }

            if f_p {
                camera.fit(viewport, img_w, img_h, ppp);
                camera_changed = true;
            }
            if r_p {
                camera.set_100_percent();
                camera_changed = true;
            }

            if !crop_active {
                if shift {
                    if z_p {
                        camera.rotation_rad -= std::f32::consts::FRAC_PI_2;
                        camera_changed = true;
                    }
                    if c_p {
                        camera.rotation_rad += std::f32::consts::FRAC_PI_2;
                        camera_changed = true;
                    }
                } else {
                    let rot_speed = 110.0_f32.to_radians();
                    if z_down && !c_down {
                        camera.rotation_rad -= rot_speed * dt;
                        camera_changed = true;
                        ui.ctx().request_repaint();
                    } else if c_down && !z_down {
                        camera.rotation_rad += rot_speed * dt;
                        camera_changed = true;
                        ui.ctx().request_repaint();
                    }
                }
                if x_p && camera.rotation_rad.abs() > 0.0001 {
                    camera.rotation_rad = 0.0;
                    camera_changed = true;
                }
            }
        }
    }

    PaneInteraction {
        camera_changed,
        response,
    }
}

fn handle_and_draw_crop(
    ui: &Ui,
    painter: &Painter,
    viewport: Rect,
    img_rect: Rect,
    img_w: u32,
    img_h: u32,
    crop: &mut CropState,
) -> bool {
    let sx = img_rect.width() / (img_w as f32).max(1.0);
    let sy = img_rect.height() / (img_h as f32).max(1.0);

    let px_to_screen = |px: f32, py: f32| {
        Pos2::new(
            img_rect.left() + px.round() * sx,
            img_rect.top() + py.round() * sy,
        )
    };

    crop.clamp_to_image(img_w, img_h);
    let mut cr = Rect::from_min_max(
        px_to_screen(crop.rect.x, crop.rect.y),
        px_to_screen(crop.rect.x + crop.rect.w, crop.rect.y + crop.rect.h),
    );

    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let primary_pressed = ui.input(|i| i.pointer.primary_pressed());

    let hit_handle = |pos: Pos2, r: Rect| -> Option<CropHandle> {
        let corner_r = 9.0;
        let edge_r = 6.0;
        if pos.distance(r.left_top()) <= corner_r {
            return Some(CropHandle::TopLeft);
        }
        if pos.distance(r.right_top()) <= corner_r {
            return Some(CropHandle::TopRight);
        }
        if pos.distance(r.left_bottom()) <= corner_r {
            return Some(CropHandle::BottomLeft);
        }
        if pos.distance(r.right_bottom()) <= corner_r {
            return Some(CropHandle::BottomRight);
        }
        if (pos.y - r.top()).abs() <= edge_r && pos.x >= r.left() && pos.x <= r.right() {
            return Some(CropHandle::Top);
        }
        if (pos.y - r.bottom()).abs() <= edge_r && pos.x >= r.left() && pos.x <= r.right() {
            return Some(CropHandle::Bottom);
        }
        if (pos.x - r.left()).abs() <= edge_r && pos.y >= r.top() && pos.y <= r.bottom() {
            return Some(CropHandle::Left);
        }
        if (pos.x - r.right()).abs() <= edge_r && pos.y >= r.top() && pos.y <= r.bottom() {
            return Some(CropHandle::Right);
        }
        if r.contains(pos) {
            return Some(CropHandle::Move);
        }
        None
    };

    if primary_pressed {
        if let Some(pos) = pointer_pos {
            if viewport.contains(pos) {
                crop.dragging = hit_handle(pos, cr);
                if crop.dragging.is_some() {
                    crop.drag_start_pos = pos;
                    crop.drag_start_rect = crop.rect;
                }
            }
        }
    }
    if !primary_down {
        crop.dragging = None;
    }

    let hovered_handle = crop
        .dragging
        .or_else(|| pointer_pos.and_then(|p| hit_handle(p, cr)));

    if let Some(h) = hovered_handle {
        let icon = match h {
            CropHandle::TopLeft | CropHandle::BottomRight => CursorIcon::ResizeNwSe,
            CropHandle::TopRight | CropHandle::BottomLeft => CursorIcon::ResizeNeSw,
            CropHandle::Left | CropHandle::Right => CursorIcon::ResizeHorizontal,
            CropHandle::Top | CropHandle::Bottom => CursorIcon::ResizeVertical,
            CropHandle::Move => {
                if crop.dragging.is_some() {
                    CursorIcon::Grabbing
                } else {
                    CursorIcon::Grab
                }
            }
        };
        ui.ctx().set_cursor_icon(icon);
    }

    if let (Some(handle), Some(cur_pos)) = (crop.dragging, pointer_pos) {
        let dx = ((cur_pos.x - crop.drag_start_pos.x) / sx.max(0.0001)).round();
        let dy = ((cur_pos.y - crop.drag_start_pos.y) / sy.max(0.0001)).round();
        let mw = img_w as f32;
        let mh = img_h as f32;

        let sr = crop.drag_start_rect;
        let mut x0 = sr.x;
        let mut y0 = sr.y;
        let mut x1 = sr.x + sr.w;
        let mut y1 = sr.y + sr.h;

        match handle {
            CropHandle::Move => {
                x0 = (sr.x + dx).clamp(0.0, (mw - sr.w).max(0.0));
                y0 = (sr.y + dy).clamp(0.0, (mh - sr.h).max(0.0));
                x1 = x0 + sr.w;
                y1 = y0 + sr.h;
            }
            CropHandle::TopLeft => {
                x0 = (sr.x + dx).clamp(0.0, x1 - 1.0);
                y0 = (sr.y + dy).clamp(0.0, y1 - 1.0);
            }
            CropHandle::TopRight => {
                x1 = (sr.x + sr.w + dx).clamp(x0 + 1.0, mw);
                y0 = (sr.y + dy).clamp(0.0, y1 - 1.0);
            }
            CropHandle::BottomLeft => {
                x0 = (sr.x + dx).clamp(0.0, x1 - 1.0);
                y1 = (sr.y + sr.h + dy).clamp(y0 + 1.0, mh);
            }
            CropHandle::BottomRight => {
                x1 = (sr.x + sr.w + dx).clamp(x0 + 1.0, mw);
                y1 = (sr.y + sr.h + dy).clamp(y0 + 1.0, mh);
            }
            CropHandle::Top => {
                y0 = (sr.y + dy).clamp(0.0, y1 - 1.0);
            }
            CropHandle::Bottom => {
                y1 = (sr.y + sr.h + dy).clamp(y0 + 1.0, mh);
            }
            CropHandle::Left => {
                x0 = (sr.x + dx).clamp(0.0, x1 - 1.0);
            }
            CropHandle::Right => {
                x1 = (sr.x + sr.w + dx).clamp(x0 + 1.0, mw);
            }
        }

        crop.rect.x = x0.round();
        crop.rect.y = y0.round();
        crop.rect.w = (x1 - x0).round().max(1.0);
        crop.rect.h = (y1 - y0).round().max(1.0);

        cr = Rect::from_min_max(
            px_to_screen(crop.rect.x, crop.rect.y),
            px_to_screen(crop.rect.x + crop.rect.w, crop.rect.y + crop.rect.h),
        );
    }

    let shade = Color32::from_black_alpha(155);
    let clip_top = Rect::from_min_max(viewport.min, Pos2::new(viewport.right(), cr.top()));
    let clip_bot = Rect::from_min_max(Pos2::new(viewport.left(), cr.bottom()), viewport.max);
    let clip_left = Rect::from_min_max(
        Pos2::new(viewport.left(), cr.top()),
        Pos2::new(cr.left(), cr.bottom()),
    );
    let clip_right = Rect::from_min_max(
        Pos2::new(cr.right(), cr.top()),
        Pos2::new(viewport.right(), cr.bottom()),
    );
    for r in [clip_top, clip_bot, clip_left, clip_right] {
        if r.width() > 0.0 && r.height() > 0.0 {
            painter.rect_filled(r, Rounding::ZERO, shade);
        }
    }

    let guide_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(214, 214, 214, 70));
    for i in 1..=2 {
        let f = i as f32 / 3.0;
        let gx = cr.left() + cr.width() * f;
        let gy = cr.top() + cr.height() * f;
        painter.line_segment([Pos2::new(gx, cr.top()), Pos2::new(gx, cr.bottom())], guide_stroke);
        painter.line_segment([Pos2::new(cr.left(), gy), Pos2::new(cr.right(), gy)], guide_stroke);
    }

    painter.rect_stroke(cr, Rounding::ZERO, Stroke::new(1.0_f32, ACCENT_SKY));

    let handles = [
        cr.left_top(),
        cr.right_top(),
        cr.left_bottom(),
        cr.right_bottom(),
        Pos2::new(cr.center().x, cr.top()),
        Pos2::new(cr.center().x, cr.bottom()),
        Pos2::new(cr.left(), cr.center().y),
        Pos2::new(cr.right(), cr.center().y),
    ];
    for pos in handles {
        let hr = Rect::from_center_size(pos, Vec2::splat(7.0));
        painter.rect_filled(hr, Rounding::ZERO, Color32::from_rgb(0x18, 0x18, 0x18));
        painter.rect_stroke(hr, Rounding::ZERO, Stroke::new(1.0_f32, TEXT));
    }

    crop.dragging.is_some()
}
