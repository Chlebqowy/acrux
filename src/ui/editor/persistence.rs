//! Commit a destination and saved baseline together, only after the write succeeds.
use super::{EditorMode, EditorPane, EditorState};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use std::borrow::Cow;

/// TextEdit uses LF. Preserve existing line terminators by row, and use the first
/// line's convention for additional lines in mixed files.
#[derive(Clone, Debug, Default)]
pub(super) enum LineEndings {
    #[default]
    Lf,
    Crlf,
    Mixed(Vec<bool>),
}

impl LineEndings {
    pub(super) fn detect(text: &str) -> Self {
        if !text.contains("\r\n") {
            return Self::Lf;
        }
        let rows: Vec<_> =
            text.split_inclusive('\n').filter(|s| s.ends_with('\n')).map(|s| s.ends_with("\r\n")).collect();
        if rows.iter().all(|&cr| cr) { Self::Crlf } else { Self::Mixed(rows) }
    }

    pub(super) fn encode<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match self {
            Self::Lf => Cow::Borrowed(text),
            Self::Crlf => Cow::Owned(text.replace('\n', "\r\n")),
            Self::Mixed(rows) => {
                let mut out = String::with_capacity(text.len());
                for (i, line) in text.split('\n').enumerate() {
                    if i > 0 {
                        if *rows.get(i - 1).unwrap_or(&rows[0]) {
                            out.push('\r');
                        }
                        out.push('\n');
                    }
                    out.push_str(line);
                }
                Cow::Owned(out)
            }
        }
    }
}

#[derive(Debug)]
pub enum SaveOutcome {
    Saved(String),
    Pending(String),
}

impl EditorPane {
    fn resolve_path(&self, path: &str) -> PathBuf {
        match &self.remote {
            Some(remote) => Path::new(&remote.base).join(path),
            None => PathBuf::from(path),
        }
    }

    fn reserved_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let pending = self.remote.as_ref().and_then(|r| r.pending_destination());
        self.open_path.as_deref().into_iter().chain(pending).map(|p| self.resolve_path(p))
    }
}

impl EditorState {
    /// Snapshot other tabs only while the command bar can submit Save As.
    pub(crate) fn other_paths<'a>(&self, others: impl Iterator<Item = &'a Self>) -> Vec<PathBuf> {
        if self.cmd_bar.is_none() {
            return Vec::new();
        }
        let peer = self.linked().map(|link| link.url());
        others
            .filter(|ed| ed.linked().map(|link| link.url()) == peer)
            .flat_map(|ed| &ed.panes)
            .flat_map(EditorPane::reserved_paths)
            .collect()
    }

    pub(crate) fn set_other_paths(&mut self, paths: Vec<PathBuf>) {
        self.other_tab_paths = paths;
    }

    pub(super) fn destination_in_use(&self, destination: &str) -> bool {
        let active = self.active();
        let target = active.resolve_path(destination);
        let canonical = active.remote.is_none().then(|| target.canonicalize().ok()).flatten();
        let conflicts = |path: &Path| {
            path == target
                || canonical.as_ref().is_some_and(|resolved| path.canonicalize().as_ref().ok() == Some(resolved))
        };
        self.other_tab_paths.iter().any(|path| conflicts(path))
            || self
                .panes
                .iter()
                .filter(|pane| !Arc::ptr_eq(&pane.document, &active.document))
                .flat_map(EditorPane::reserved_paths)
                .any(|path| conflicts(&path))
    }
}

impl EditorPane {
    pub fn save_file(&mut self, demo: bool) -> Result<SaveOutcome, String> {
        self.save_as(None, demo, false)
    }

    pub(super) fn save_as(&mut self, destination: Option<&str>, demo: bool, close: bool) -> Result<SaveOutcome, String> {
        if self.mode == EditorMode::Terminal {
            return Err("Save in the terminal editor".into());
        }
        if self.unreadable {
            return Err(self.file_error.clone().unwrap_or_else(|| "File could not be read".into()));
        }
        let path =
            destination.or(self.open_path.as_deref()).ok_or("No file path set (use > save <path> or Open)")?.to_owned();
        if !demo {
            if self.remote.is_some() {
                // poll_remote commits the path and the exact snapshot sent.
                return self.write_remote(&path, close).map(SaveOutcome::Pending);
            }
            let text;
            let bytes = if self.mode == EditorMode::Hex {
                &self.hex.bytes[..]
            } else {
                text = self.endings.encode(&self.draft);
                text.as_bytes()
            };
            use crate::file_io::{save, Expected};
            let expected = self.revision.as_deref().filter(|_| self.open_path.as_ref() == Some(&path))
                .map_or(Expected::New, Expected::Revision);
            self.revision = Some(save(Path::new(&path), bytes, expected).map_err(|error| {
                let message = format!("Could not save file: {error}");
                self.file_error = Some(message.clone());
                message
            })?);
        }
        if self.mode == EditorMode::Hex {
            self.hex.mark_saved();
        } else {
            self.saved_content.clone_from(&self.draft);
        }
        if self.open_path.as_ref() != Some(&path) {
            self.git_baseline = None;
            self.pending_git_baseline = None;
        }
        self.open_path = Some(path.clone());
        self.file_error = None;
        Ok(SaveOutcome::Saved(path))
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::editor::{BarKind, EditorState, Message};

    #[test]
    fn external_edit_keeps_draft_dirty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit");
        std::fs::write(&path, "original").unwrap();
        let mut ed = EditorState::new();
        ed.open_file(&path, None);
        ed.active_mut().draft.push('!');
        std::fs::write(&path, "external").unwrap();
        assert!(ed.active_mut().save_file(false).is_err());
        assert!(ed.active().is_dirty());
        assert_eq!(std::fs::read(&path).unwrap(), b"external");
    }

    #[test]
    fn save_as_preserves_other_documents_in_splits_and_tabs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b");
        std::fs::write(&path, "original").unwrap();
        let mut ed = EditorState::new();
        ed.active_mut().draft.push_str("first");
        ed.split_pane(true, Some(&path));
        ed.active_mut().draft.push_str(" edited");
        ed.prev_split();
        assert!(matches!(ed.save_command(path.to_str(), false, false), Some(Message::Error(_))));
        assert_eq!(ed.panes[1].draft, "original edited");
        assert!(ed.open_path().is_none());
        let mut other = EditorState::new_hex();
        other.open_bar("save ");
        other.set_other_paths(other.other_paths(std::iter::once(&ed)));
        assert!(matches!(other.save_command(path.to_str(), false, false), Some(Message::Error(_))));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
        ed.split_pane(true, None);
        assert!(matches!(ed.save_command(dir.path().join("c").to_str(), false, false), Some(Message::Info(_))));
    }

    #[test]
    fn edits_preserve_line_endings_and_missing_final_newline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        let mut ed = EditorState::new();
        for original in ["a\r\nb\r\nc", "a\nb\nc", "a\r\nb\nc"] {
            std::fs::write(&path, original).unwrap();
            ed.open_file(&path, None);
            ed.active_mut().draft.push('!');
            ed.active_mut().save_file(false).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{original}!"));
            assert!(!ed.is_dirty());
        }
    }

    #[test]
    fn failed_save_as_keeps_original_destination_and_dirty_state() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original");
        std::fs::write(&original, "a").unwrap();
        let mut ed = EditorState::new();
        ed.open_file(&original, None);
        ed.active_mut().draft.push('b');
        let cmd = format!("save {}", dir.path().display());
        ed.run_bar_command(BarKind::Command, &cmd, &egui::Context::default(), false);
        assert!(ed.is_dirty());
        assert_eq!(ed.open_path(), original.to_str());
        ed.active_mut().save_file(false).unwrap();
        assert_eq!(std::fs::read_to_string(original).unwrap(), "ab");
    }
}
