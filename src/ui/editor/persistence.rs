//! Commit a destination and saved baseline together, only after the write succeeds.
use super::{EditorMode, EditorPane};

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
        let rows: Vec<_> = text
            .split_inclusive('\n')
            .filter(|s| s.ends_with('\n'))
            .map(|s| s.ends_with("\r\n"))
            .collect();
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
    pub fn save_file(&mut self, demo: bool) -> Result<SaveOutcome, String> {
        self.save_as(None, demo)
    }

    pub(super) fn save_as(
        &mut self,
        destination: Option<&str>,
        demo: bool,
    ) -> Result<SaveOutcome, String> {
        if self.mode == EditorMode::Terminal {
            return Err("Save in the terminal editor".into());
        }
        if self.unreadable {
            return Err(self.file_error.clone().unwrap_or_else(|| "File could not be read".into()));
        }
        let path = destination
            .or(self.open_path.as_deref())
            .ok_or("No file path set (use > save <path> or Open)")?
            .to_owned();
        if !demo {
            if self.remote.is_some() {
                // poll_remote commits the path and the exact snapshot sent.
                return self.write_remote(&path).map(SaveOutcome::Pending);
            }
            let text;
            let bytes = if self.mode == EditorMode::Hex {
                &self.hex.bytes[..]
            } else {
                text = self.endings.encode(&self.draft);
                text.as_bytes()
            };
            if let Err(error) = std::fs::write(&path, bytes) {
                let message = format!("Could not save file: {error}");
                self.file_error = Some(message.clone());
                return Err(message);
            }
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
    use crate::ui::editor::{BarKind, EditorState};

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
