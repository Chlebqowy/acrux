//! Commit a destination and saved baseline together, only after the write succeeds.
use super::{EditorMode, EditorPane};

impl EditorPane {
    pub fn save_file(&mut self, demo: bool) -> Result<String, String> {
        self.save_as(None, demo)
    }

    pub(super) fn save_as(&mut self, destination: Option<&str>, demo: bool) -> Result<String, String> {
        if self.mode == EditorMode::Terminal {
            return Err("Save in the terminal editor".into());
        }
        if self.unreadable {
            return Err(self.file_error.clone().unwrap_or_else(|| "File could not be read".into()));
        }
        let path = destination.or(self.open_path.as_deref())
            .ok_or("No file path set (use > save <path> or Open)")?.to_owned();
        if !demo {
            if self.remote.is_some() {
                // poll_remote commits the path and the exact snapshot sent.
                return Err(self.write_remote(&path));
            }
            let bytes = if self.mode == EditorMode::Hex { &self.hex.bytes[..] } else { self.draft.as_bytes() };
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
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::editor::{BarKind, EditorState};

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
