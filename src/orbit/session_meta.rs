//! Acrux's own edits to the session lists: custom titles and removed sessions, kept in
//! `sessions.json` in the Acrux state directory. Like Orbit's bridge (`renameSession` / `deleteSession` in
//! `agy-pocket/bridge/server.mjs`), a rename or delete only changes Acrux's list; the agent CLI's
//! own history (Claude's `.jsonl`, Antigravity's brain folder, Codex logs, local chats) is never
//! touched.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::orbit::acp::SessionSummary;
use crate::orbit::backend::BackendKind;

/// The longest title kept (Orbit's bridge cuts at 80 characters too).
pub const MAX_TITLE: usize = 80;

/// The stored edits, keyed by `<engine>:<session id>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionMeta {
    pub titles: BTreeMap<String, String>,
    pub removed: BTreeSet<String>,
}

fn key(backend: BackendKind, id: &str) -> String {
    format!("{}:{id}", format!("{backend:?}").to_ascii_lowercase())
}

fn path() -> Option<PathBuf> {
    crate::state_dir().map(|dir| dir.join("sessions.json"))
}

/// Whitespace collapsed to single spaces, trimmed, at most [`MAX_TITLE`] characters.
pub fn clean_title(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_TITLE).collect()
}

impl SessionMeta {
    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text)
    }

    /// The user's file (empty when there is none or it can't be read).
    pub fn load() -> Self {
        path().map(|p| Self::load_from(&p)).unwrap_or_default()
    }

    fn save(&self) -> std::io::Result<()> {
        let path = path().ok_or_else(|| std::io::Error::other("no home folder"))?;
        self.save_to(&path)
    }

    /// Give a session a title; an empty title is refused.
    pub fn rename(&mut self, backend: BackendKind, id: &str, title: &str) -> Result<String, String> {
        let title = clean_title(title);
        if title.is_empty() {
            return Err("Session title cannot be empty".into());
        }
        self.titles.insert(key(backend, id), title.clone());
        Ok(title)
    }

    /// Take a session off Acrux's list (its title goes too).
    pub fn remove(&mut self, backend: BackendKind, id: &str) {
        let key = key(backend, id);
        self.titles.remove(&key);
        self.removed.insert(key);
    }

    pub(crate) fn apply_all(&self, list: &mut Vec<SessionSummary>) {
        list.retain(|row| !self.removed.contains(&row.key()));
        for row in list {
            if let Some(title) = self.titles.get(&row.key()) {
                row.title.clone_from(title);
            }
        }
    }

    /// Drops removed sessions from `list` and puts custom titles on the rest.
    pub fn apply(&self, backend: BackendKind, list: &mut Vec<SessionSummary>) {
        list.retain(|s| !self.removed.contains(&key(backend, &s.id)));
        for s in list.iter_mut() {
            if let Some(title) = self.titles.get(&key(backend, &s.id)) {
                s.title = title.clone();
            }
        }
    }
}

/// [`SessionMeta::apply`] with the user's file.
pub fn apply(backend: BackendKind, list: &mut Vec<SessionSummary>) {
    SessionMeta::load().apply(backend, list);
}

/// Renames a session in the user's file. Returns the title as stored.
pub fn rename(backend: BackendKind, id: &str, title: &str) -> Result<String, String> {
    let mut meta = SessionMeta::load();
    let title = meta.rename(backend, id, title)?;
    meta.save().map_err(|e| format!("Couldn't save the session title: {e}"))?;
    Ok(title)
}

/// Removes a session from Acrux's list in the user's file.
pub fn remove(backend: BackendKind, id: &str) -> Result<(), String> {
    let mut meta = SessionMeta::load();
    meta.remove(backend, id);
    meta.save().map_err(|e| format!("Couldn't save the session list: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(id: &str, title: &str) -> SessionSummary {
        SessionSummary { backend: BackendKind::Agy, updated_ms: 0, id: id.into(), title: title.into(), cwd: ".".into(), updated_at: "now".into() }
    }

    #[test]
    fn titles_and_removals_apply_per_engine() {
        let mut meta = SessionMeta::default();
        assert_eq!(meta.rename(BackendKind::Claude, "a", "  Fix   the\tbridge  ").as_deref(), Ok("Fix the bridge"));
        assert!(meta.rename(BackendKind::Claude, "a", "   ").is_err());
        meta.remove(BackendKind::Claude, "b");

        let mut list = vec![summary("a", "old"), summary("b", "gone"), summary("c", "kept")];
        meta.apply(BackendKind::Claude, &mut list);
        let titles: Vec<_> = list.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Fix the bridge", "kept"]);

        // Another engine's session with the same id is untouched.
        let mut other = vec![summary("a", "old"), summary("b", "here")];
        meta.apply(BackendKind::Codex, &mut other);
        assert_eq!(other.len(), 2);
        assert_eq!(other[0].title, "old");
    }

    #[test]
    fn titles_are_cut_at_80_characters_and_round_trip() {
        let mut meta = SessionMeta::default();
        let long = "x".repeat(200);
        assert_eq!(meta.rename(BackendKind::Agy, "id", &long).map(|t| t.chars().count()), Ok(MAX_TITLE));
        meta.remove(BackendKind::Local, "chat");
        let dir = std::env::temp_dir().join(format!("acrux-session-meta-{}", std::process::id()));
        let file = dir.join("sessions.json");
        meta.save_to(&file).unwrap();
        assert_eq!(SessionMeta::load_from(&file), meta);
        let _ = std::fs::remove_dir_all(dir);
    }
}
