//! Sidebar title overrides and removed sessions, kept beside the Orbit-format transcript store.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::orbit::acp::SessionSummary;
use crate::orbit::backend::BackendKind;

/// The longest title kept (Orbit's bridge cuts at 80 characters too).
pub const MAX_TITLE: usize = 80;

/// How much of the first prompt names a session (Orbit's bridge, `_runPrompt`).
pub const AUTO_TITLE: usize = 48;

/// The stored edits, keyed by `<engine>:<session id>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionMeta {
    pub titles: BTreeMap<String, String>,
    pub removed: BTreeSet<String>,
    pub pinned: BTreeSet<String>,
}

fn key(backend: BackendKind, id: &str) -> String {
    format!("{}:{id}", format!("{backend:?}").to_ascii_lowercase())
}

/// Whitespace collapsed to single spaces, trimmed, at most [`MAX_TITLE`] characters.
pub fn clean_title(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_TITLE).collect()
}

/// Orbit's automatic session name (`_runPrompt` in `agy-pocket/bridge/server.mjs`): the first
/// [`AUTO_TITLE`] characters of the prompt, whitespace collapsed.
pub fn auto_title(prompt: &str) -> String {
    clean_title(&super::images::summary(prompt).chars().take(AUTO_TITLE).collect::<String>())
}

/// A title a session has only until its first prompt names it: empty, its folder's name, or one
/// of the stand-ins Orbit's bridge and Acrux give a session nobody has named yet.
pub fn is_placeholder(title: &str, cwd: &str) -> bool {
    let title = title.trim();
    let folder = Path::new(cwd).file_name().map(|name| name.to_string_lossy());
    title.is_empty()
        || folder.is_some_and(|name| name == title)
        || ["Current session", "New session", "Claude session", "Codex session", "Local LLM"].contains(&title)
}

impl SessionMeta {
    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    #[cfg(test)]
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text)
    }

    /// The user's file (empty when there is none or it can't be read).
    pub fn load() -> Self {
        super::session_store::metadata()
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

    /// The session has a stored title (renamed by the user, or named by its first prompt).
    pub fn has_title(&self, backend: BackendKind, id: &str) -> bool {
        self.titles.contains_key(&key(backend, id))
    }

    /// Take a session off Acrux's list (its title goes too).
    pub fn remove(&mut self, backend: BackendKind, id: &str) {
        let key = key(backend, id);
        self.titles.remove(&key);
        self.pinned.remove(&key);
        self.removed.insert(key);
    }

    pub fn set_pinned(&mut self, backend: BackendKind, id: &str, pinned: bool) {
        let key = key(backend, id);
        if pinned {
            self.pinned.insert(key);
        } else {
            self.pinned.remove(&key);
        }
    }

    pub fn is_pinned(&self, backend: BackendKind, id: &str) -> bool {
        self.pinned.contains(&key(backend, id))
    }

    pub(crate) fn apply_all(&self, list: &mut Vec<SessionSummary>) {
        list.retain(|row| !self.removed.contains(&row.key()) && super::visibility::listed(&row.key(), &row.title));
        for row in list {
            let k = row.key();
            if let Some(title) = self.titles.get(&k) {
                row.title.clone_from(title);
            }
            row.pinned = self.pinned.contains(&k);
        }
    }

    /// Drops removed sessions from `list` and puts custom titles and pin state on the rest.
    pub fn apply(&self, backend: BackendKind, list: &mut Vec<SessionSummary>) {
        list.retain(|s| !self.removed.contains(&key(backend, &s.id)) && super::visibility::listed(&key(backend, &s.id), &s.title));
        for s in list.iter_mut() {
            let k = key(backend, &s.id);
            if let Some(title) = self.titles.get(&k) {
                s.title = title.clone();
            }
            s.pinned = self.pinned.contains(&k);
        }
    }
}

/// [`SessionMeta::apply`] with the user's file.
pub fn apply(backend: BackendKind, list: &mut Vec<SessionSummary>) {
    SessionMeta::load().apply(backend, list);
}

/// Renames a session in the user's file. Returns the title as stored.
pub fn rename(backend: BackendKind, id: &str, title: &str) -> Result<String, String> {
    super::session_store::edit_metadata(|meta| meta.rename(backend, id, title))
        .map_err(|error| format!("Couldn't save the session title: {error}"))
}

/// Names a session after its first prompt in the user's file, unless it already has a stored
/// title (a rename wins, as Orbit's `customTitle` does).
pub fn name_from_prompt(backend: BackendKind, id: &str, title: &str) -> Result<(), String> {
    super::session_store::edit_metadata(|meta| {
        if meta.has_title(backend, id) {
            return Ok(());
        }
        meta.rename(backend, id, title).map(|_| ())
    })
    .map_err(|error| format!("Couldn't save the session title: {error}"))
}

/// Removes a session from Acrux's list in the user's file.
pub fn remove(backend: BackendKind, id: &str) -> Result<(), String> {
    super::session_store::edit_metadata(|meta| {
        meta.remove(backend, id);
        Ok(())
    }).map_err(|error| format!("Couldn't save the session list: {error}"))
}

/// Pins or unpins a session in the user's file.
pub fn set_pinned(backend: BackendKind, id: &str, pinned: bool) -> Result<(), String> {
    super::session_store::edit_metadata(|meta| {
        meta.set_pinned(backend, id, pinned);
        Ok(())
    }).map_err(|error| format!("Couldn't save the session list: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(id: &str, title: &str) -> SessionSummary {
        SessionSummary { backend: BackendKind::Agy, updated_ms: 0, id: id.into(), title: title.into(), cwd: ".".into(), updated_at: "now".into(), pinned: false }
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
    fn first_prompt_names_only_placeholder_sessions() {
        assert_eq!(auto_title("  Fix the

bridge   reconnect "), "Fix the bridge reconnect");
        assert_eq!(auto_title(&"y".repeat(100)).chars().count(), AUTO_TITLE);
        for title in ["", "  ", "Current session", "New session", "acrux"] {
            assert!(is_placeholder(title, "/home/me/acrux"), "{title:?}");
        }
        assert!(!is_placeholder("Audit the parser", "/home/me/acrux"));
        assert!(!is_placeholder("acrux", "/"));
    }

    #[test]
    fn titles_are_cut_at_80_characters_and_round_trip() {
        let mut meta = SessionMeta::default();
        let long = "x".repeat(200);
        assert_eq!(meta.rename(BackendKind::Agy, "id", &long).map(|t| t.chars().count()), Ok(MAX_TITLE));
        meta.remove(BackendKind::Local, "chat");
        meta.set_pinned(BackendKind::Agy, "id", true);
        let dir = std::env::temp_dir().join(format!("acrux-session-meta-{}", std::process::id()));
        let file = dir.join("sessions.json");
        meta.save_to(&file).unwrap();
        assert_eq!(SessionMeta::load_from(&file), meta);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pinned_sessions_apply_and_clear_on_remove() {
        let mut meta = SessionMeta::default();
        meta.set_pinned(BackendKind::Claude, "a", true);
        let mut list = vec![summary("a", "first"), summary("b", "second")];
        meta.apply(BackendKind::Claude, &mut list);
        assert!(list[0].pinned);
        assert!(!list[1].pinned);
        meta.remove(BackendKind::Claude, "a");
        assert!(!meta.is_pinned(BackendKind::Claude, "a"));
    }
}
