use crate::orbit::backend::BackendKind;
use crate::orbit::cloud::CloudLocation;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

/// The colour themes: Orbit's mobile app's, plus `Laptop`, Orbit Deck's warm-paper theme
/// (shown as "Paper"). Labels are the mobile app's names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum ThemeMode {
    #[default]
    #[serde(alias = "chezmoi")]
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
}

impl ThemeMode {
    /// Cycle order (Ctrl+T, the sidebar's theme button): darks, lights, then the user's own.
    pub const ALL: [ThemeMode; 6] = [
        Self::Dark,
        Self::BlackHole,
        Self::Slate,
        Self::Light,
        Self::LightColor,
        Self::Laptop,
    ];

    /// The next theme (`step` 1) or the previous one (`step` -1).
    pub fn cycle(self, step: i32) -> Self {
        let n = Self::ALL.len() as i32;
        let i = Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as i32;
        Self::ALL[(i + step).rem_euclid(n) as usize]
    }

    pub fn toggle(self) -> Self {
        self.cycle(1)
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
        }
    }

    /// Built-in dark themes (Custom depends on the user's file).
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark | Self::BlackHole | Self::Slate | Self::Custom)
    }

    /// Whether the colours follow the active agent. Paper and the user's own palettes keep
    /// one accent everywhere.
    pub fn agent_colors(self) -> bool {
        !matches!(self, Self::Laptop | Self::Custom)
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "dark" | "orbit" => Some(Self::Dark),
            "black-hole" | "blackhole" | "black" => Some(Self::BlackHole),
            "light" | "starlight" => Some(Self::Light),
            "lightcolor" | "light-color" | "aurora-light" | "aurora" | "daybreak" => Some(Self::LightColor),
            "slate" | "gray" | "dark-gray" => Some(Self::Slate),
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
    /// Remember each agent's last selected mode across sessions and restarts.
    #[serde(default = "default_true")]
    pub persist_agent_mode: bool,
    #[serde(default)]
    pub default_modes: BTreeMap<String, String>,
    /// Explicit startup modes, independent of the last-used modes above.
    #[serde(default)]
    pub startup_modes: BTreeMap<String, String>,
    #[serde(default)]
    pub model_efforts: BTreeMap<String, String>,
    #[serde(default)]
    pub cloud_repo_url: String,
    #[serde(default = "default_cloud_branch")]
    pub cloud_branch: String,
    /// Every cloud location; empty until a second one or an option is saved, then the truth
    /// (`cloud_repo_url` / `cloud_branch` mirror the active one for Deck).
    #[serde(default)]
    pub cloud_locations: Vec<CloudLocation>,
    #[serde(default)]
    pub active_cloud_location: String,
    /// Automatically sync Orbit Cloud conversations with the configured Git repo.
    #[serde(default = "default_true")]
    pub auto_sync_cloud: bool,
    /// Automatically sync the enabled agent setup repositories.
    #[serde(default = "default_true")]
    pub auto_sync_agent_setup: bool,
    /// Optional Git URL for the setup repo (auto-detected from the base agent's origin if empty).
    #[serde(default)]
    pub setup_repo_url: String,
    #[serde(default = "default_cloud_branch")]
    pub claude_branch: String,
    #[serde(default = "default_gemini_branch")]
    pub gemini_branch: String,
    #[serde(default = "default_codex_branch")]
    pub codex_branch: String,
    #[serde(default)]
    pub setup_base_agent: super::sync::SetupAgent,
    #[serde(default = "default_true")]
    pub sync_claude: bool,
    #[serde(default = "default_true")]
    pub sync_gemini: bool,
    #[serde(default)]
    pub sync_codex: bool,
    #[serde(default)]
    pub setup_merge_branch: String,
    /// Automatically maintain stripped portable branches (`main-lite`, `gemini-lite`) for phone/laptop use.
    #[serde(default = "default_true")]
    pub auto_publish_lite_branches: bool,
    #[serde(default = "default_true")]
    pub runtime_note: bool,
    #[serde(default)]
    pub custom_instructions: String,
    /// Ask the model to generate a short title on the first turn of an unnamed conversation.
    #[serde(default = "default_true")]
    pub auto_title: bool,
    /// Custom prompt for model-generated titles (blank uses [`crate::orbit::title::DEFAULT_TITLE_PROMPT`]).
    #[serde(default)]
    pub title_prompt: String,
}

fn default_cloud_branch() -> String {
    "main".to_string()
}

fn default_gemini_branch() -> String {
    "gemini".to_string()
}

fn default_codex_branch() -> String {
    "codex".to_owned()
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
            persist_agent_mode: true,
            default_modes: BTreeMap::new(),
            startup_modes: BTreeMap::new(),
            model_efforts: BTreeMap::new(),
            cloud_repo_url: String::new(),
            cloud_branch: default_cloud_branch(),
            cloud_locations: Vec::new(),
            active_cloud_location: String::new(),
            auto_sync_cloud: true,
            auto_sync_agent_setup: true,
            setup_repo_url: String::new(),
            claude_branch: default_cloud_branch(),
            gemini_branch: default_gemini_branch(),
            codex_branch: default_codex_branch(),
            setup_base_agent: Default::default(),
            sync_claude: true,
            sync_gemini: true,
            sync_codex: false,
            setup_merge_branch: String::new(),
            auto_publish_lite_branches: true,
            runtime_note: true,
            custom_instructions: String::new(),
            auto_title: true,
            title_prompt: String::new(),
        }
    }
}

impl AppConfig {
    /// The cloud locations; never empty.
    pub fn locations(&self) -> Vec<CloudLocation> {
        if !self.cloud_locations.is_empty() {
            return self.cloud_locations.clone();
        }
        vec![CloudLocation {
            repo_url: self.cloud_repo_url.clone(),
            branch: self.cloud_branch.clone(),
            ..CloudLocation::default()
        }]
    }

    pub fn active_location(&self) -> CloudLocation {
        let mut all = self.locations();
        let i = all.iter().position(|l| l.id == self.active_cloud_location).unwrap_or(0);
        all.swap_remove(i)
    }

    /// Stores the locations with `active` selected, mirroring it into Deck's two fields.
    pub fn set_locations(&mut self, locations: Vec<CloudLocation>, active: &str) {
        self.cloud_locations = locations;
        self.active_cloud_location = active.to_owned();
        let a = self.active_location();
        self.active_cloud_location = a.id;
        self.cloud_repo_url = a.repo_url;
        self.cloud_branch = a.branch;
    }

    /// Some location syncs in the background.
    pub fn auto_cloud(&self) -> bool {
        self.locations().iter().any(|l| l.auto(self.auto_sync_cloud))
    }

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

    pub fn startup_mode_for(&self, kind: BackendKind) -> Option<String> {
        let id = self.startup_modes.get(kind.short_label())?;
        crate::orbit::modes::modes_for(kind)
            .into_iter()
            .find(|mode| mode.id == id.trim())
            .map(|mode| mode.id)
    }

    pub fn preferred_mode_for(&self, kind: BackendKind) -> Option<String> {
        self.startup_mode_for(kind).or_else(|| self.saved_mode_for(kind))
    }

    pub fn saved_mode_for(&self, kind: BackendKind) -> Option<String> {
        if !self.persist_agent_mode {
            return None;
        }
        self.default_modes
            .get(kind.short_label())
            // `chat` is the direct API's mode (and was Kimi's only one before it had CLI modes).
            .filter(|s| !s.trim().is_empty() && !(kind == BackendKind::Kimi && s.trim() == "chat"))
            .cloned()
    }

    pub fn set_saved_mode(&mut self, kind: BackendKind, mode: impl Into<String>) {
        let mut latest = Self::load();
        if !latest.persist_agent_mode {
            return;
        }
        latest.default_modes
            .insert(kind.short_label().to_string(), mode.into());
        latest.save();
        self.default_modes = latest.default_modes;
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

    pub fn effective_title_prompt(&self) -> &str {
        super::title::effective_prompt(&self.title_prompt)
    }
}

impl AppConfig {
    pub fn config_dir() -> Option<PathBuf> {
        crate::config_dir()
    }

    pub fn config_path() -> Option<PathBuf> {
        Self::config_dir().map(|d| d.join("config.toml"))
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
            let deck = crate::storage::home()?.join(".config").join("agytui").join("config.toml");
            fs::read_to_string(deck).ok()
        });
        text.and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    /// The saved settings, or `None` when the file is missing or can't be read.
    pub(crate) fn stored() -> Option<Self> {
        toml::from_str(&fs::read_to_string(Self::config_path()?).ok()?).ok()
    }

    pub fn save(&self) {
        if let Err(error) = self.try_save() { eprintln!("{error}"); }
    }

    pub(crate) fn try_save(&self) -> Result<(), String> {
        let path = Self::config_path().ok_or("Missing config directory")?;
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        crate::file_io::write_settings::<Self>(&path, &text)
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
mod startup_mode_tests {
    use super::{AppConfig, BackendKind};

    #[test]
    fn configured_modes_take_precedence_without_replacing_remembered_modes() {
        let mut config: AppConfig = toml::from_str("[default_modes]\nclaude = \"plan\"").unwrap();
        let claude = BackendKind::Claude;
        assert_eq!(config.preferred_mode_for(claude).as_deref(), Some("plan"));

        config.startup_modes.insert("claude".into(), "manual".into());
        config.startup_modes.insert("codex".into(), "manual".into());
        let saved = toml::to_string(&config).unwrap();
        let mut config: AppConfig = toml::from_str(&saved).unwrap();
        assert_eq!(config.preferred_mode_for(claude).as_deref(), Some("manual"));
        assert_eq!(config.saved_mode_for(claude).as_deref(), Some("plan"));
        assert_eq!(config.preferred_mode_for(BackendKind::Codex), None);

        config.persist_agent_mode = false;
        assert_eq!(config.preferred_mode_for(claude).as_deref(), Some("manual"));
        config.startup_modes.remove("claude");
        assert_eq!(config.preferred_mode_for(claude), None);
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
            m = m.cycle(1);
            if m == ThemeMode::Dark {
                break;
            }
            seen.push(m);
        }
        assert_eq!(seen, ThemeMode::ALL.to_vec());
        assert_eq!(ThemeMode::Dark.cycle(-1), ThemeMode::Laptop);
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

#[test]
fn legacy_overlay_defaults_and_custom_round_trip() {
    let mut value = serde_json::to_value(AppConfig::default()).unwrap();
    value.as_object_mut().unwrap().retain(|key, _| !matches!(key.as_str(),
        "runtimeNote" | "runtime_note" | "customInstructions" | "custom_instructions"));
    let mut config: AppConfig = serde_json::from_value(value).unwrap();
    assert!(config.runtime_note && config.custom_instructions.is_empty());
    config.runtime_note = false;
    config.custom_instructions = "Concise\nanswers".into();
    let saved: AppConfig = serde_json::from_value(serde_json::to_value(config).unwrap()).unwrap();
    assert!(!saved.runtime_note);
    assert_eq!(saved.custom_instructions, "Concise\nanswers");
}
