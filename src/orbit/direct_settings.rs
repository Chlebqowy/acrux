//! The direct APIs' settings, copied from Orbit mobile (`android-egui/src/settings.rs`:
//! `DirectApiEntry`, `DirectApiSettings`). They hold the user's API keys, so they live in their
//! own file that Config sync never reads (`config_host`'s file list; its name also matches the
//! secret filter), and they are not part of `AppConfig`, which travels between threads and tabs.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::orbit::backend::BackendKind;
use crate::ui::tos::ApiProvider;

const FILE: &str = "direct_api_keys.toml";

/// One model found through a provider's `/models` endpoint.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CachedModel {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectApiEntry {
    pub enabled: bool,
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub cached_models: Vec<CachedModel>,
}

// By hand, so a key can't end up in a log.
impl std::fmt::Debug for DirectApiEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectApiEntry").field("enabled", &self.enabled).finish_non_exhaustive()
    }
}

impl DirectApiEntry {
    pub fn effective_model(&self, provider: ApiProvider) -> String {
        let m = self.model.trim();
        if m.is_empty() { provider.default_model().to_owned() } else { m.to_owned() }
    }

    pub fn effective_base_url(&self, provider: ApiProvider) -> String {
        let u = self.base_url.trim();
        if u.is_empty() { provider.default_base_url().to_owned() } else { u.to_owned() }
    }

    /// Ready to send requests without the agent's CLI.
    pub fn is_ready(&self, provider: ApiProvider) -> bool {
        self.enabled
            && match provider {
                ApiProvider::Custom => !self.base_url.trim().is_empty() && !self.model.trim().is_empty(),
                _ => !self.api_key.trim().is_empty(),
            }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectApiSettings {
    pub gemini: DirectApiEntry,
    pub anthropic: DirectApiEntry,
    pub openai: DirectApiEntry,
    pub kimi: DirectApiEntry,
    pub custom: DirectApiEntry,
}

fn path() -> Option<PathBuf> {
    crate::config_dir().map(|dir| dir.join(FILE))
}

impl DirectApiSettings {
    pub fn entry(&self, provider: ApiProvider) -> &DirectApiEntry {
        match provider {
            ApiProvider::Gemini => &self.gemini,
            ApiProvider::Anthropic => &self.anthropic,
            ApiProvider::OpenAi => &self.openai,
            ApiProvider::Kimi => &self.kimi,
            ApiProvider::Custom => &self.custom,
        }
    }

    pub fn entry_mut(&mut self, provider: ApiProvider) -> &mut DirectApiEntry {
        match provider {
            ApiProvider::Gemini => &mut self.gemini,
            ApiProvider::Anthropic => &mut self.anthropic,
            ApiProvider::OpenAi => &mut self.openai,
            ApiProvider::Kimi => &mut self.kimi,
            ApiProvider::Custom => &mut self.custom,
        }
    }

    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = path().ok_or("No config folder")?;
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_private(&path, &text).map_err(|e| format!("Couldn't save the API settings: {e}"))
    }
}

/// Written beside the file and renamed over it. `tempfile` creates it readable by the user only
/// on Unix; on Windows the profile folder's permissions apply.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no parent folder"))?;
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// Whether this agent's chat goes straight to its provider.
pub fn ready(backend: BackendKind) -> bool {
    let provider = ApiProvider::from_backend(backend);
    DirectApiSettings::load().entry(provider).is_ready(provider)
}
