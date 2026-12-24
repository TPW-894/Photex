use directories::ProjectDirs;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackgroundTone {
    Black,
    White,
}

impl Default for BackgroundTone {
    fn default() -> Self {
        Self::Black
    }
}

impl BackgroundTone {
    pub fn toggle(self) -> Self {
        match self {
            Self::Black => Self::White,
            Self::White => Self::Black,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Black => "背景: 黒",
            Self::White => "背景: 白",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterMode {
    Linear,
    Nearest,
}

impl Default for FilterMode {
    fn default() -> Self {
        Self::Linear
    }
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
            Self::Linear => "バイリニア",
            Self::Nearest => "ニアレスト",
        }
    }

    pub fn to_egui(self) -> egui::TextureFilter {
        match self {
            Self::Linear => egui::TextureFilter::Linear,
            Self::Nearest => egui::TextureFilter::Nearest,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortMode {
    Name,
    Modified,
}

impl Default for SortMode {
    fn default() -> Self {
        Self::Name
    }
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
            Self::Name => "名前順",
            Self::Modified => "更新日時順",
        }
    }
}

fn default_width() -> f32 {
    1200.0
}
fn default_height() -> f32 {
    800.0
}
fn default_checker() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_width")]
    pub window_width: f32,
    #[serde(default = "default_height")]
    pub window_height: f32,
    #[serde(default)]
    pub background_tone: BackgroundTone,
    #[serde(default = "default_checker")]
    pub checker_enabled: bool,
    #[serde(default)]
    pub filter_mode: FilterMode,
    #[serde(default)]
    pub sort_mode: SortMode,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            window_width: default_width(),
            window_height: default_height(),
            background_tone: BackgroundTone::Black,
            checker_enabled: true,
            filter_mode: FilterMode::Linear,
            sort_mode: SortMode::Name,
        }
    }
}

impl AppConfig {
    fn config_path() -> Option<PathBuf> {
        let dirs = ProjectDirs::from("com", "photex", "Photex")?;
        Some(dirs.config_dir().join("config.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, text);
        }
    }
}
