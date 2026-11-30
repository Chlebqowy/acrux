use crate::orbit::backend::BackendKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

/// The colour themes: Orbit Deck's (PC) and Orbit's mobile app's, merged. Labels are the
/// mobile app's names; `Laptop` is Deck's warm-paper theme, shown as "Paper".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    #[serde(alias = "black-hole")]
    BlackHole,
    Light,
    #[serde(alias = "light-color", alias = "aurora-light")]
    LightColor,
    #[serde(alias = "paper")]
    Laptop,
    Slate,
    Custom,
    Chezmoi,
}

impl ThemeMode {
    /// Cycle order (Ctrl+T, the sidebar's theme button): darks, lights, then the user's own.
    pub const ALL: [ThemeMode; 8] = [
        Self::Dark,
        Self::BlackHole,
        Self::Slate,
        Self::Light,
        Self::LightColor,
        Self::Laptop,
        Self::Custom,
        Self::Chezmoi,
    ];

    /// The next theme (`step` 1) or the previous one (`step` -1); Chezmoi only when enabled.
    pub fn cycle(self, step: i32, enable_chezmoi: bool) -> Self {
        let all: Vec<ThemeMode> = Self::ALL.into_iter().filter(|m| enable_chezmoi || *m != Self::Chezmoi).collect();
        let n = all.len() as i32;
        let i = all.iter().position(|m| *m == self).unwrap_or(0) as i32;
        all[(i + step).rem_euclid(n) as usize]
    }

    pub fn toggle(self, enable_chezmoi: bool) -> Self {
        self.cycle(1, enable_chezmoi)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Orbit",
            Self::BlackHole => "Black Hole",
            Self::Light => "Starlight",
            Self::LightColor => "Aurora Light",
            Self::Laptop => "Paper",
            Self::Slate => "Slate",
            Self::Custom => "Custom",
            Self::Chezmoi => "Chezmoi",
        }
    }

    /// Built-in dark themes (Custom and Chezmoi depend on the user's file).
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark | Self::BlackHole | Self::Slate | Self::Custom | Self::Chezmoi)
    }

    /// Whether the colours follow the active agent. Paper and the user's own palettes keep
    /// one accent everywhere.
    pub fn agent_colors(self) -> bool {
        !matches!(self, Self::Laptop | Self::Custom | Self::Chezmoi)
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "dark" | "orbit" => Some(Self::Dark),
            "black-hole" | "blackhole" | "black" => Some(Self::BlackHole),
            "light" | "starlight" => Some(Self::Light),
            "lightcolor" | "light-color" | "aurora-light" | "aurora" | "daybreak" => Some(Self::LightColor),
            "slate" | "gray" | "dark-gray" => Some(Self::Slate),
            "custom" => Some(Self::Custom),
            "chezmoi" => Some(Self::Chezmoi),
            "laptop" | "paper" => Some(Self::Laptop),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub backend: BackendKind,
    #[serde(default = "default_true")]
    pub show_sidebar: bool,
    #[serde(default = "default_true")]
    pub show_inspector: bool,
    #[serde(default)]
    pub recent_workspaces: Vec<String>,
    #[serde(default)]
    pub effort: String,
    #[serde(default = "default_agy_5h")]
    pub agy_5h_cap: u64,
    #[serde(default = "default_agy_7d")]
    pub agy_7d_cap: u64,
    #[serde(default = "default_claude_5h")]
    pub claude_5h_cap: u64,
    #[serde(default = "default_claude_7d")]
    pub claude_7d_cap: u64,
    #[serde(default = "default_ollama_url")]
    pub ollama_url: String,
    #[serde(default)]
    pub default_models: BTreeMap<String, String>,
    #[serde(default)]
    pub model_efforts: BTreeMap<String, String>,
    #[serde(default)]
    pub cloud_repo_url: String,
    #[serde(default = "default_cloud_branch")]
    pub cloud_branch: String,
    /// Automatically sync `~/.orbit-cloud` conversations with the configured Git repo.
    #[serde(default = "default_true")]
    pub auto_sync_cloud: bool,
    /// Automatically sync `~/.claude` (`main`) and forked `~/.gemini` (`gemini` branch).
    #[serde(default = "default_true")]
    pub auto_sync_agent_setup: bool,
    /// Optional explicit Git URL for Claude/Gemini setup repo (auto-detected from `~/.claude` origin if empty).
    #[serde(default)]
    pub setup_repo_url: String,
    #[serde(default = "default_cloud_branch")]
    pub claude_branch: String,
    #[serde(default = "default_gemini_branch")]
    pub gemini_branch: String,
    /// Automatically maintain stripped portable branches (`main-lite`, `gemini-lite`) for phone/laptop use.
    #[serde(default = "default_true")]
    pub auto_publish_lite_branches: bool,
    /// Config-gated toggle for the personal Chezmoi theme (`~/.config/agytui/theme.toml`).
    /// Off by default for general users; Custom (`custom-theme.toml`) is always available.
    #[serde(default)]
    pub enable_chezmoi_theme: bool,
}

fn default_cloud_branch() -> String {
    "main".to_string()
}

fn default_gemini_branch() -> String {
    "gemini".to_string()
}

fn default_true() -> bool {
    true
}
fn default_agy_5h() -> u64 {
    25_000_000
}
fn default_agy_7d() -> u64 {
    200_000_000
}
fn default_claude_5h() -> u64 {
    19_200_000
}
fn default_claude_7d() -> u64 {
    150_000_000
}
fn default_ollama_url() -> String {
    "127.0.0.1:11434".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            backend: BackendKind::Agy,
            show_sidebar: true,
            show_inspector: true,
            recent_workspaces: Vec::new(),
            effort: "Medium".to_string(),
            agy_5h_cap: default_agy_5h(),
            agy_7d_cap: default_agy_7d(),
            claude_5h_cap: default_claude_5h(),
            claude_7d_cap: default_claude_7d(),
            ollama_url: default_ollama_url(),
            default_models: BTreeMap::new(),
            model_efforts: BTreeMap::new(),
            cloud_repo_url: String::new(),
            cloud_branch: default_cloud_branch(),
            auto_sync_cloud: true,
            auto_sync_agent_setup: true,
            setup_repo_url: String::new(),
            claude_branch: default_cloud_branch(),
            gemini_branch: default_gemini_branch(),
            auto_publish_lite_branches: true,
            enable_chezmoi_theme: true,
        }
    }
}

impl AppConfig {
    pub fn default_model_for(&self, kind: BackendKind) -> Option<String> {
        self.default_models
            .get(kind.short_label())
            .filter(|s| !s.trim().is_empty())
            .cloned()
    }

    pub fn set_default_model(&mut self, kind: BackendKind, model: impl Into<String>) {
        self.default_models
            .insert(kind.short_label().to_string(), model.into());
        self.save();
    }

    pub fn effort_for_model(&self, model: &str) -> String {
        self.model_efforts
            .get(model)
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| {
                if self.effort.is_empty() {
                    "Medium".to_string()
                } else {
                    self.effort.clone()
                }
            })
    }

    pub fn set_model_effort(&mut self, model: &str, effort: Option<&str>) {
        match effort {
            Some(e) if !e.trim().is_empty() => {
                self.model_efforts.insert(model.to_string(), e.to_string());
            }
            _ => {
                self.model_efforts.remove(model);
            }
        }
        self.save();
    }
}

impl AppConfig {
    pub fn config_dir() -> Option<PathBuf> {
        crate::config_dir()
    }

    pub fn config_path() -> Option<PathBuf> {
        Self::config_dir().map(|d| d.join("config.toml"))
    }

    pub fn theme_path() -> Option<PathBuf> {
        Self::config_dir().map(|d| d.join("theme.toml"))
    }

    pub fn custom_theme_path() -> Option<PathBuf> {
        Self::config_dir().map(|d| d.join("custom-theme.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        // First run: start from Orbit Deck's settings (~/.config/agytui/config.toml).
        let text = fs::read_to_string(&path).ok().or_else(|| {
            let deck = dirs::home_dir()?.join(".config").join("agytui").join("config.toml");
            fs::read_to_string(deck).ok()
        });
        let mut cfg: Self = text.and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
        // Chezmoi is always available in Acrux.
        cfg.enable_chezmoi_theme = true;
        cfg
    }

    pub fn save(&self) {
        let Some(dir) = Self::config_dir() else {
            return;
        };
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("config.toml");
        if let Ok(text) = toml::to_string_pretty(self) {
            let _ = fs::write(path, text);
        }
    }

    pub fn push_workspace(&mut self, path: &str) {
        let normalized = path.trim().to_string();
        if normalized.is_empty() {
            return;
        }
        self.recent_workspaces.retain(|w| !w.eq_ignore_ascii_case(&normalized));
        self.recent_workspaces.insert(0, normalized);
        self.recent_workspaces.truncate(8);
    }
}

#[cfg(test)]
mod theme_mode_tests {
    use super::ThemeMode;

    #[test]
    fn cycle_visits_every_theme_and_wraps() {
        let mut seen = vec![ThemeMode::Dark];
        let mut m = ThemeMode::Dark;
        loop {
            m = m.cycle(1, true);
            if m == ThemeMode::Dark {
                break;
            }
            seen.push(m);
        }
        assert_eq!(seen, ThemeMode::ALL.to_vec());
        assert_eq!(ThemeMode::Dark.cycle(-1, true), ThemeMode::Chezmoi);
        assert_eq!(ThemeMode::Dark.cycle(-1, false), ThemeMode::Custom);
    }

    #[test]
    fn paper_parses_and_has_no_agent_colours() {
        assert_eq!(ThemeMode::parse("paper"), Some(ThemeMode::Laptop));
        assert_eq!(ThemeMode::Laptop.label(), "Paper");
        assert!(!ThemeMode::Laptop.agent_colors());
        assert!(ThemeMode::BlackHole.agent_colors());
        let saved: ThemeMode = toml::Value::String("paper".into()).try_into().unwrap();
        assert_eq!(saved, ThemeMode::Laptop);
    }
}
