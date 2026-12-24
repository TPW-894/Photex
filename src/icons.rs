use eframe::egui::{
    self, Color32, Painter, Pos2, Rect, Response, Rounding, Sense, Stroke, Ui, Vec2,
};

pub const BG: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
pub const PANEL: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
pub const PANEL_GLASS: Color32 = Color32::from_rgba_premultiplied(0x1b, 0x1b, 0x1b, 224);
pub const PANEL2: Color32 = Color32::from_rgb(0x25, 0x25, 0x25);
pub const LINE: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x2e);
pub const LINE2: Color32 = Color32::from_rgb(0x40, 0x40, 0x40);
pub const ACTIVE_BG: Color32 = Color32::from_rgb(0x36, 0x36, 0x36);
pub const ACTIVE_BORDER: Color32 = Color32::from_rgb(0x7e, 0x7e, 0x7e);
pub const TEXT: Color32 = Color32::from_rgb(0xd8, 0xd8, 0xd8);
pub const INFO_TEXT: Color32 = Color32::from_rgb(0xa8, 0xa8, 0xa8);
pub const SUB: Color32 = Color32::from_rgb(0x88, 0x88, 0x88);
pub const CHECKER_DARK_A: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
pub const CHECKER_DARK_B: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
pub const CHECKER_LIGHT_A: Color32 = Color32::from_rgb(0xe0, 0xe0, 0xe0);
pub const CHECKER_LIGHT_B: Color32 = Color32::from_rgb(0xf2, 0xf2, 0xf2);
pub const ACCENT_SKY: Color32 = Color32::from_rgb(0x4c, 0xc2, 0xff);

pub fn apply_photex_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(6.0, 6.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.window_margin = egui::Margin::symmetric(8.0, 4.0);
    style.interaction.tooltip_delay = 0.25;

    let mut v = egui::Visuals::dark();
    v.dark_mode = true;
    v.window_rounding = Rounding::ZERO;
    v.menu_rounding = Rounding::ZERO;
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = PANEL2;
    v.window_stroke = Stroke::new(1.0_f32, LINE2);
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    v.override_text_color = Some(TEXT);

    v.widgets.noninteractive.rounding = Rounding::ZERO;
    v.widgets.noninteractive.bg_fill = PANEL2;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);

    v.widgets.inactive.rounding = Rounding::ZERO;
    v.widgets.inactive.bg_fill = PANEL2;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE2);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);

    v.widgets.hovered.rounding = Rounding::ZERO;
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x2d, 0x2d, 0x2d);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACTIVE_BORDER);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);

    v.widgets.active.rounding = Rounding::ZERO;
    v.widgets.active.bg_fill = ACTIVE_BG;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT);

    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0x4c, 0xc2, 0xff, 60);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT_SKY);

    style.visuals = v;
    ctx.set_style(style);
}

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Open,
    CopyImage,
    CopyPath,
    RevealFolder,
    Crop,
    Shortcuts,
    SplitPane,
    Prev,
    Next,
    SortName,
    SortDate,
    BgBlack,
    BgWhite,
    BgChecker,
    FilterLinear,
    FilterNearest,
    TargetLeft,
    TargetRight,
    RotateCcw,
    RotateCw,
    RotateReset,
    FitWindow,
    Zoom100,
    Fullscreen,
    ExitFullscreen,
    SyncOn,
    SyncOff,
    SyncPixel,
    SyncWindow,
    Swap,
    Save,
    Close,
    Play,
    Pause,
    WinMinimize,
    WinMaximize,
    WinRestore,
}

pub fn separator_v(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(5.0, 18.0), Sense::hover());
    let x = rect.center().x.round() + 0.5;
    ui.painter().line_segment(
        [Pos2::new(x, rect.top() + 2.0), Pos2::new(x, rect.bottom() - 2.0)],
        Stroke::new(1.0_f32, LINE),
    );
}

pub fn photex_tooltip(response: Response, text: &str) -> Response {
    response.on_hover_ui_at_pointer(|ui| {
        ui.label(egui::RichText::new(text).color(TEXT).size(11.0));
    })
}

pub fn icon_btn(ui: &mut Ui, icon: Icon, active: bool, tooltip: &str) -> Response {
    icon_btn_inner(ui, icon, active, true, Sense::click(), tooltip)
}

pub fn icon_btn_enabled(
    ui: &mut Ui,
    icon: Icon,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    icon_btn_inner(ui, icon, active, enabled, Sense::click(), tooltip)
}

pub fn icon_btn_holdable(
    ui: &mut Ui,
    icon: Icon,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    icon_btn_inner(ui, icon, active, enabled, Sense::click_and_drag(), tooltip)
}

pub fn small_icon_btn(ui: &mut Ui, icon: Icon, enabled: bool, tooltip: &str) -> Response {
    let size = Vec2::splat(22.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let bg = if !enabled {
        PANEL
    } else if response.hovered() {
        Color32::from_rgb(0x2c, 0x2c, 0x2c)
    } else {
        PANEL2
    };
    let border = if !enabled {
        LINE
    } else if response.hovered() {
        Color32::from_rgb(0x6e, 0x6e, 0x6e)
    } else {
        LINE2
    };
    let fg = if !enabled {
        Color32::from_rgb(0x52, 0x52, 0x52)
    } else {
        TEXT
    };
    let p = ui.painter();
    p.rect_filled(rect, Rounding::ZERO, bg);
    p.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, border));
    draw_icon(p, rect.shrink(4.5), icon, fg, bg);
    photex_tooltip(response, tooltip)
}

fn icon_btn_inner(
    ui: &mut Ui,
    icon: Icon,
    active: bool,
    enabled: bool,
    base_sense: Sense,
    tooltip: &str,
) -> Response {
    let size = Vec2::splat(26.0);
    let sense = if enabled { base_sense } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    let bg = if !enabled {
        PANEL
    } else if active {
        ACTIVE_BG
    } else if response.hovered() {
        Color32::from_rgb(0x2c, 0x2c, 0x2c)
    } else {
        PANEL2
    };
    let border = if !enabled {
        LINE
    } else if active {
        ACTIVE_BORDER
    } else if response.hovered() {
        Color32::from_rgb(0x6e, 0x6e, 0x6e)
    } else {
        LINE2
    };
    let fg = if !enabled {
        Color32::from_rgb(0x52, 0x52, 0x52)
    } else if active {
        Color32::from_rgb(0xec, 0xec, 0xec)
    } else {
        TEXT
    };

    let p = ui.painter();
    p.rect_filled(rect, Rounding::ZERO, bg);
    p.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, border));
    draw_icon(p, rect.shrink(5.5), icon, fg, bg);

    photex_tooltip(response, tooltip)
}

pub fn titlebar_win_btn(ui: &mut Ui, icon: Icon, is_close: bool, tooltip: &str) -> Response {
    let size = Vec2::new(34.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let bg = if response.hovered() {
        if is_close {
            Color32::from_rgb(0x8c, 0x2a, 0x2a)
        } else {
            Color32::from_rgb(0x2f, 0x2f, 0x2f)
        }
    } else {
        Color32::TRANSPARENT
    };
    let fg = if response.hovered() && is_close {
        Color32::WHITE
    } else {
        TEXT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Rounding::ZERO, bg);
    }
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(11.0));
    draw_icon(ui.painter(), icon_rect, icon, fg, PANEL);
    photex_tooltip(response, tooltip)
}

pub fn text_toggle_btn(ui: &mut Ui, label: &str, active: bool, width: f32, tooltip: &str) -> Response {
    let size = Vec2::new(width, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let bg = if active {
        ACTIVE_BG
    } else if response.hovered() {
        Color32::from_rgb(0x2c, 0x2c, 0x2c)
    } else {
        PANEL2
    };
    let border = if active {
        ACTIVE_BORDER
    } else if response.hovered() {
        Color32::from_rgb(0x6e, 0x6e, 0x6e)
    } else {
        LINE2
    };
    let fg = if active {
        Color32::from_rgb(0xec, 0xec, 0xec)
    } else {
        SUB
    };

    let p = ui.painter();
    p.rect_filled(rect, Rounding::ZERO, bg);
    p.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, border));
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::monospace(11.0),
        fg,
    );

    photex_tooltip(response, tooltip)
}

pub fn action_btn(ui: &mut Ui, label: &str, accent: bool) -> Response {
    let font = egui::FontId::monospace(11.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, TEXT);
    let size = Vec2::new(galley.size().x + 16.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let bg = if response.hovered() {
        Color32::from_rgb(0x2c, 0x2c, 0x2c)
    } else {
        PANEL2
    };
    let border = if response.hovered() {
        ACTIVE_BORDER
    } else if accent {
        ACCENT_SKY
    } else {
        LINE2
    };
    let p = ui.painter();
    p.rect_filled(rect, Rounding::ZERO, bg);
    p.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, border));
    p.text(
        Pos2::new(rect.center().x, rect.center().y - 0.5),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::monospace(11.0),
        TEXT,
    );
    response
}

/// コンテキストメニューの1行（幅約3/4にコンパクト化＋日本語位置微調整）
pub fn ctx_menu_item(ui: &mut Ui, label: &str, shortcut: &str, enabled: bool) -> bool {
    let width = ui.available_width().max(176.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 23.0), sense);

    if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::ZERO, ACTIVE_BG);
    }

    let fg = if enabled {
        TEXT
    } else {
        Color32::from_rgb(0x5a, 0x5a, 0x5a)
    };
    let sc_fg = if enabled {
        SUB
    } else {
        Color32::from_rgb(0x4a, 0x4a, 0x4a)
    };

    ui.painter().text(
        Pos2::new(rect.left() + 7.0, rect.center().y - 1.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(11.0),
        fg,
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            Pos2::new(rect.right() - 7.0, rect.center().y - 0.5),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            egui::FontId::monospace(10.0),
            sc_fg,
        );
    }

    if enabled && resp.clicked() {
        ui.close_menu();
        true
    } else {
        false
    }
}

pub fn ctx_menu_sep(ui: &mut Ui) {
    let width = ui.available_width().max(176.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    let y = rect.center().y.round() + 0.5;
    ui.painter().line_segment(
        [Pos2::new(rect.left() + 4.0, y), Pos2::new(rect.right() - 4.0, y)],
        Stroke::new(1.0_f32, LINE),
    );
}

/// 拡大率スライダ（左右5pxの余白を設けてツマミが隣ボタンと接しないように調整）
pub fn sharp_zoom_slider(ui: &mut Ui, zoom: &mut f32, width: f32) -> bool {
    let min_log = 0.05_f32.ln();
    let max_log = 32.0_f32.ln();

    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click_and_drag());
    let pad = 6.0;
    let track_l = rect.left() + pad;
    let track_r = (rect.right() - pad).max(track_l + 1.0);
    let track_w = track_r - track_l;

    let mut changed = false;
    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let t = ((pos.x - track_l) / track_w).clamp(0.0, 1.0);
            *zoom = (min_log + t * (max_log - min_log)).exp();
            changed = true;
        }
    }

    let t = (((*zoom).clamp(0.05, 32.0).ln() - min_log) / (max_log - min_log)).clamp(0.0, 1.0);
    let p = ui.painter();
    let cy = rect.center().y.round() + 0.5;
    p.line_segment(
        [Pos2::new(track_l, cy), Pos2::new(track_r, cy)],
        Stroke::new(1.0_f32, LINE2),
    );
    let thumb_x = track_l + t * track_w;
    let thumb = Rect::from_center_size(Pos2::new(thumb_x, cy), Vec2::splat(9.0));
    p.rect_filled(thumb, Rounding::ZERO, PANEL);
    p.rect_stroke(thumb, Rounding::ZERO, Stroke::new(1.0_f32, TEXT));

    changed
}

/// フレーム / ICO インデックス用スライダ
pub fn sharp_index_slider(ui: &mut Ui, index: &mut usize, count: usize, width: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click_and_drag());
    let pad = 6.0;
    let track_l = rect.left() + pad;
    let track_r = (rect.right() - pad).max(track_l + 1.0);
    let track_w = track_r - track_l;
    let max_idx = count.saturating_sub(1);

    let mut changed = false;
    if max_idx > 0 && (response.dragged() || response.clicked()) {
        if let Some(pos) = response.interact_pointer_pos() {
            let t = ((pos.x - track_l) / track_w).clamp(0.0, 1.0);
            let next = (t * max_idx as f32).round() as usize;
            if next != *index {
                *index = next;
                changed = true;
            }
        }
    }

    let t = if max_idx == 0 {
        0.0
    } else {
        (*index as f32 / max_idx as f32).clamp(0.0, 1.0)
    };
    let p = ui.painter();
    let cy = rect.center().y.round() + 0.5;
    p.line_segment(
        [Pos2::new(track_l, cy), Pos2::new(track_r, cy)],
        Stroke::new(1.0_f32, LINE2),
    );
    let thumb_x = track_l + t * track_w;
    let thumb = Rect::from_center_size(Pos2::new(thumb_x, cy), Vec2::splat(8.0));
    p.rect_filled(thumb, Rounding::ZERO, PANEL);
    p.rect_stroke(thumb, Rounding::ZERO, Stroke::new(1.0_f32, TEXT));

    changed
}

fn draw_icon(p: &Painter, r: Rect, icon: Icon, c: Color32, bg: Color32) {
    let s = Stroke::new(1.35_f32, c);
    let pt = |u: f32, v: f32| Pos2::new(r.left() + r.width() * u, r.top() + r.height() * v);

    match icon {
        Icon::Open => {
            p.line_segment([pt(0.06, 0.20), pt(0.42, 0.20)], s);
            p.line_segment([pt(0.42, 0.20), pt(0.54, 0.34)], s);
            p.line_segment([pt(0.54, 0.34), pt(0.94, 0.34)], s);
            p.line_segment([pt(0.94, 0.34), pt(0.94, 0.84)], s);
            p.line_segment([pt(0.94, 0.84), pt(0.06, 0.84)], s);
            p.line_segment([pt(0.06, 0.84), pt(0.06, 0.20)], s);
        }
        Icon::CopyImage => {
            let back = Rect::from_min_max(pt(0.10, 0.30), pt(0.68, 0.90));
            let front = Rect::from_min_max(pt(0.32, 0.10), pt(0.90, 0.70));
            p.rect_stroke(back, Rounding::ZERO, s);
            p.rect_filled(front.expand(0.6), Rounding::ZERO, bg);
            p.rect_stroke(front, Rounding::ZERO, s);
        }
        Icon::CopyPath => {
            p.line_segment([pt(0.42, 0.28), pt(0.06, 0.28)], s);
            p.line_segment([pt(0.06, 0.28), pt(0.06, 0.72)], s);
            p.line_segment([pt(0.06, 0.72), pt(0.42, 0.72)], s);
            p.line_segment([pt(0.58, 0.28), pt(0.94, 0.28)], s);
            p.line_segment([pt(0.94, 0.28), pt(0.94, 0.72)], s);
            p.line_segment([pt(0.94, 0.72), pt(0.58, 0.72)], s);
            p.line_segment([pt(0.30, 0.50), pt(0.70, 0.50)], s);
        }
        Icon::RevealFolder => {
            p.line_segment([pt(0.42, 0.16), pt(0.10, 0.16)], s);
            p.line_segment([pt(0.10, 0.16), pt(0.10, 0.90)], s);
            p.line_segment([pt(0.10, 0.90), pt(0.84, 0.90)], s);
            p.line_segment([pt(0.84, 0.90), pt(0.84, 0.58)], s);
            p.line_segment([pt(0.46, 0.54), pt(0.90, 0.10)], s);
            p.line_segment([pt(0.60, 0.10), pt(0.90, 0.10)], s);
            p.line_segment([pt(0.90, 0.10), pt(0.90, 0.40)], s);
        }
        Icon::Crop => {
            p.line_segment([pt(0.25, 0.05), pt(0.25, 0.75)], s);
            p.line_segment([pt(0.25, 0.75), pt(0.95, 0.75)], s);
            p.line_segment([pt(0.05, 0.25), pt(0.75, 0.25)], s);
            p.line_segment([pt(0.75, 0.25), pt(0.75, 0.95)], s);
        }
        Icon::Shortcuts => {
            p.rect_stroke(Rect::from_min_max(pt(0.05, 0.22), pt(0.95, 0.80)), Rounding::ZERO, s);
            for x in [0.22_f32, 0.42, 0.62, 0.80] {
                p.line_segment([pt(x - 0.05, 0.42), pt(x + 0.04, 0.42)], s);
            }
            p.line_segment([pt(0.28, 0.63), pt(0.72, 0.63)], s);
        }
        Icon::SplitPane => {
            p.rect_stroke(Rect::from_min_max(pt(0.05, 0.15), pt(0.95, 0.85)), Rounding::ZERO, s);
            p.line_segment([pt(0.50, 0.15), pt(0.50, 0.85)], s);
        }
        Icon::TargetLeft => {
            let outer = Rect::from_min_max(pt(0.02, 0.12), pt(0.98, 0.88));
            p.rect_stroke(outer, Rounding::ZERO, Stroke::new(1.1_f32, c));
            p.line_segment([pt(0.50, 0.12), pt(0.50, 0.88)], Stroke::new(1.0_f32, c));
            p.text(
                pt(0.26, 0.51),
                egui::Align2::CENTER_CENTER,
                "1",
                egui::FontId::monospace(8.5),
                c,
            );
        }
        Icon::TargetRight => {
            let outer = Rect::from_min_max(pt(0.02, 0.12), pt(0.98, 0.88));
            p.rect_stroke(outer, Rounding::ZERO, Stroke::new(1.1_f32, c));
            p.line_segment([pt(0.50, 0.12), pt(0.50, 0.88)], Stroke::new(1.0_f32, c));
            p.text(
                pt(0.74, 0.51),
                egui::Align2::CENTER_CENTER,
                "2",
                egui::FontId::monospace(8.5),
                c,
            );
        }
        Icon::Prev => {
            p.line_segment([pt(0.68, 0.15), pt(0.28, 0.50)], s);
            p.line_segment([pt(0.28, 0.50), pt(0.68, 0.85)], s);
        }
        Icon::Next => {
            p.line_segment([pt(0.32, 0.15), pt(0.72, 0.50)], s);
            p.line_segment([pt(0.72, 0.50), pt(0.32, 0.85)], s);
        }
        Icon::SortName => {
            p.line_segment([pt(0.10, 0.22), pt(0.90, 0.22)], s);
            p.line_segment([pt(0.10, 0.50), pt(0.65, 0.50)], s);
            p.line_segment([pt(0.10, 0.78), pt(0.40, 0.78)], s);
        }
        Icon::SortDate => {
            p.rect_stroke(Rect::from_min_max(pt(0.12, 0.12), pt(0.88, 0.88)), Rounding::ZERO, s);
            p.line_segment([pt(0.50, 0.25), pt(0.50, 0.52)], s);
            p.line_segment([pt(0.50, 0.52), pt(0.72, 0.64)], s);
        }
        Icon::BgBlack => {
            let box_r = Rect::from_min_max(pt(0.12, 0.12), pt(0.88, 0.88));
            p.rect_filled(box_r, Rounding::ZERO, Color32::BLACK);
            p.rect_stroke(box_r, Rounding::ZERO, s);
        }
        Icon::BgWhite => {
            let box_r = Rect::from_min_max(pt(0.12, 0.12), pt(0.88, 0.88));
            p.rect_filled(box_r, Rounding::ZERO, Color32::from_rgb(0xf2, 0xf2, 0xf2));
            p.rect_stroke(box_r, Rounding::ZERO, s);
        }
        Icon::BgChecker => {
            let box_r = Rect::from_min_max(pt(0.12, 0.12), pt(0.88, 0.88));
            let mid = box_r.center();
            p.rect_filled(Rect::from_min_max(box_r.min, mid), Rounding::ZERO, c);
            p.rect_filled(Rect::from_min_max(mid, box_r.max), Rounding::ZERO, c);
            p.rect_stroke(box_r, Rounding::ZERO, s);
        }
        Icon::FilterLinear => {
            p.line_segment([pt(0.10, 0.85), pt(0.90, 0.15)], s);
            p.line_segment([pt(0.10, 0.55), pt(0.55, 0.10)], Stroke::new(0.9_f32, SUB));
            p.line_segment([pt(0.45, 0.90), pt(0.90, 0.45)], Stroke::new(0.9_f32, SUB));
        }
        Icon::FilterNearest => {
            p.rect_stroke(Rect::from_min_max(pt(0.10, 0.10), pt(0.90, 0.90)), Rounding::ZERO, s);
            p.line_segment([pt(0.50, 0.10), pt(0.50, 0.90)], s);
            p.line_segment([pt(0.10, 0.50), pt(0.90, 0.50)], s);
            p.rect_filled(Rect::from_min_max(pt(0.12, 0.52), pt(0.48, 0.88)), Rounding::ZERO, c);
        }
        Icon::RotateCcw => {
            p.line_segment([pt(0.24, 0.24), pt(0.84, 0.24)], s);
            p.line_segment([pt(0.84, 0.24), pt(0.84, 0.84)], s);
            p.line_segment([pt(0.84, 0.84), pt(0.24, 0.84)], s);
            p.line_segment([pt(0.24, 0.84), pt(0.24, 0.58)], s);
            p.line_segment([pt(0.24, 0.24), pt(0.42, 0.08)], s);
            p.line_segment([pt(0.24, 0.24), pt(0.42, 0.40)], s);
        }
        Icon::RotateCw => {
            p.line_segment([pt(0.76, 0.24), pt(0.16, 0.24)], s);
            p.line_segment([pt(0.16, 0.24), pt(0.16, 0.84)], s);
            p.line_segment([pt(0.16, 0.84), pt(0.76, 0.84)], s);
            p.line_segment([pt(0.76, 0.84), pt(0.76, 0.58)], s);
            p.line_segment([pt(0.76, 0.24), pt(0.58, 0.08)], s);
            p.line_segment([pt(0.76, 0.24), pt(0.58, 0.40)], s);
        }
        Icon::RotateReset => {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "0°",
                egui::FontId::monospace(10.0),
                c,
            );
        }
        Icon::FitWindow => {
            p.line_segment([pt(0.10, 0.35), pt(0.10, 0.10)], s);
            p.line_segment([pt(0.10, 0.10), pt(0.35, 0.10)], s);
            p.line_segment([pt(0.65, 0.10), pt(0.90, 0.10)], s);
            p.line_segment([pt(0.90, 0.10), pt(0.90, 0.35)], s);
            p.line_segment([pt(0.10, 0.65), pt(0.10, 0.90)], s);
            p.line_segment([pt(0.10, 0.90), pt(0.35, 0.90)], s);
            p.line_segment([pt(0.65, 0.90), pt(0.90, 0.90)], s);
            p.line_segment([pt(0.90, 0.90), pt(0.90, 0.65)], s);
        }
        Icon::Zoom100 => {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "1:1",
                egui::FontId::monospace(9.5),
                c,
            );
        }
        Icon::Fullscreen => {
            p.line_segment([pt(0.10, 0.38), pt(0.10, 0.10)], s);
            p.line_segment([pt(0.10, 0.10), pt(0.38, 0.10)], s);
            p.line_segment([pt(0.10, 0.10), pt(0.40, 0.40)], s);
            p.line_segment([pt(0.90, 0.62), pt(0.90, 0.90)], s);
            p.line_segment([pt(0.90, 0.90), pt(0.62, 0.90)], s);
            p.line_segment([pt(0.90, 0.90), pt(0.60, 0.60)], s);
        }
        Icon::ExitFullscreen => {
            p.line_segment([pt(0.40, 0.12), pt(0.40, 0.40)], s);
            p.line_segment([pt(0.40, 0.40), pt(0.12, 0.40)], s);
            p.line_segment([pt(0.60, 0.88), pt(0.60, 0.60)], s);
            p.line_segment([pt(0.60, 0.60), pt(0.88, 0.60)], s);
        }
        Icon::SyncOn => {
            p.rect_stroke(Rect::from_min_max(pt(0.05, 0.32), pt(0.46, 0.68)), Rounding::ZERO, s);
            p.rect_stroke(Rect::from_min_max(pt(0.54, 0.32), pt(0.95, 0.68)), Rounding::ZERO, s);
            p.line_segment([pt(0.34, 0.50), pt(0.66, 0.50)], s);
        }
        Icon::SyncOff => {
            p.rect_stroke(Rect::from_min_max(pt(0.05, 0.32), pt(0.44, 0.68)), Rounding::ZERO, s);
            p.rect_stroke(Rect::from_min_max(pt(0.56, 0.32), pt(0.95, 0.68)), Rounding::ZERO, s);
            p.line_segment([pt(0.20, 0.12), pt(0.80, 0.88)], s);
        }
        Icon::SyncPixel => {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "PX",
                egui::FontId::monospace(9.5),
                c,
            );
        }
        Icon::SyncWindow => {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "FIT",
                egui::FontId::monospace(8.5),
                c,
            );
        }
        Icon::Swap => {
            p.line_segment([pt(0.12, 0.32), pt(0.88, 0.32)], s);
            p.line_segment([pt(0.66, 0.14), pt(0.88, 0.32)], s);
            p.line_segment([pt(0.66, 0.50), pt(0.88, 0.32)], s);
            p.line_segment([pt(0.88, 0.68), pt(0.12, 0.68)], s);
            p.line_segment([pt(0.34, 0.50), pt(0.12, 0.68)], s);
            p.line_segment([pt(0.34, 0.86), pt(0.12, 0.68)], s);
        }
        Icon::Save => {
            p.rect_stroke(Rect::from_min_max(pt(0.12, 0.12), pt(0.88, 0.88)), Rounding::ZERO, s);
            p.rect_stroke(Rect::from_min_max(pt(0.28, 0.12), pt(0.72, 0.42)), Rounding::ZERO, s);
            p.rect_stroke(Rect::from_min_max(pt(0.26, 0.56), pt(0.74, 0.88)), Rounding::ZERO, s);
        }
        Icon::Close => {
            p.line_segment([pt(0.14, 0.14), pt(0.86, 0.86)], s);
            p.line_segment([pt(0.86, 0.14), pt(0.14, 0.86)], s);
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![pt(0.22, 0.12), pt(0.86, 0.50), pt(0.22, 0.88)],
                c,
                Stroke::NONE,
            ));
        }
        Icon::Pause => {
            p.rect_filled(Rect::from_min_max(pt(0.18, 0.14), pt(0.40, 0.86)), Rounding::ZERO, c);
            p.rect_filled(Rect::from_min_max(pt(0.60, 0.14), pt(0.82, 0.86)), Rounding::ZERO, c);
        }
        Icon::WinMinimize => {
            p.line_segment([pt(0.08, 0.52), pt(0.92, 0.52)], s);
        }
        Icon::WinMaximize => {
            p.rect_stroke(Rect::from_min_max(pt(0.10, 0.10), pt(0.90, 0.90)), Rounding::ZERO, s);
        }
        Icon::WinRestore => {
            let back = Rect::from_min_max(pt(0.28, 0.08), pt(0.92, 0.72));
            let front = Rect::from_min_max(pt(0.08, 0.28), pt(0.72, 0.92));
            p.rect_stroke(back, Rounding::ZERO, s);
            p.rect_filled(front.expand(0.6), Rounding::ZERO, bg);
            p.rect_stroke(front, Rounding::ZERO, s);
        }
    }
}
