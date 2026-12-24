#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod icons;
mod loader;
mod viewer;

use app::PhotexApp;
use config::AppConfig;
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    let config = AppConfig::load();
    let initial_file = std::env::args_os().nth(1).map(PathBuf::from);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Photex")
        .with_decorations(false)
        .with_inner_size([config.window_width, config.window_height])
        .with_min_inner_size([520.0, 360.0])
        .with_drag_and_drop(true);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Photex",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            setup_japanese_fonts(&cc.egui_ctx);
            Ok(Box::new(PhotexApp::new(cc, config, initial_file)))
        }),
    )
}

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn setup_japanese_fonts(ctx: &egui::Context) {
    let candidates: &[(&str, f32)] = &[
        (r"C:\Windows\Fonts\meiryo.ttc", -0.02),
        (r"C:\Windows\Fonts\YuGothR.ttc", 0.02),
        (r"C:\Windows\Fonts\msgothic.ttc", -0.02),
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0.0),
    ];

    for &(path, y_offset) in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            let mut data = egui::FontData::from_owned(bytes);
            data.tweak.y_offset_factor = y_offset;
            fonts.font_data.insert("os_jp".to_owned(), data);
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("os_jp".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("os_jp".to_owned());
            ctx.set_fonts(fonts);
            return;
        }
    }
}
