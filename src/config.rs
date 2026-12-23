use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackgroundMode {
    Black,
    White,
    Checker,
}

impl BackgroundMode {
    pub fn next(self) -> Self {
        match self {
            Self::Black => Self::White,
            Self::White => Self::Checker,
            Self::Checker => Self::Black,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Black => "背景: 黒",
            Self::White => "背景: 白",
            Self::Checker => "背景: 市松",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortMode {
    Name,
    Modified,
}

impl SortMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Name => Self::Modified,
            Self::Modified => Self::Name,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "名前順 (自然順)",
            Self::Modified => "更新日時順",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterMode {
    Linear,
    Nearest,
}

impl FilterMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Linear => Self::Nearest,
            Self::Nearest => Self::Linear,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Nearest => "Nearest",
        }
    }

    pub fn to_egui(self) -> eframe::egui::TextureFilter {
        match self {
            Self::Linear => eframe::egui::TextureFilter::Linear,
            Self::Nearest => eframe::egui::TextureFilter::Nearest,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub background: BackgroundMode,
    pub sort_mode: SortMode,
    pub filter_mode: FilterMode,
    pub window_width: f32,
    pub window_height: f32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            background: BackgroundMode::Checker,
            sort_mode: SortMode::Name,
            filter_mode: FilterMode::Linear,
            window_width: 1200.0,
            window_height: 800.0,
        }
    }
}

impl AppConfig {
    fn config_path() -> Option<PathBuf> {
        let proj = ProjectDirs::from("local", "Photex", "Photex")?;
        Some(proj.config_dir().join("config.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}