//! Orbit's save-first behavior for operations that replace or destroy a buffer.
use super::{EditorMode, EditorPane, Message};

impl super::EditorState {
    pub(crate) fn close_blocker(&self) -> Option<String> {
        self.panes.iter().find_map(EditorPane::protected)
    }
}

impl EditorPane {
    pub(crate) fn protected(&self) -> Option<String> {
        if self.remote.as_ref().is_some_and(|remote| remote.busy()) {
            return Some("Wait for the current file operation to finish".into());
        }
        self.is_dirty().then(|| {
            let path = self.open_path.as_deref().unwrap_or("untitled");
            format!("Unsaved changes in {path}. Save or use > discard first")
        })
    }

    pub(super) fn discard(&mut self) -> Option<Message> {
        if self.remote.as_ref().is_some_and(|remote| remote.busy()) {
            return self.protected().map(Message::Error);
        }
        if !self.is_dirty() {
            return Some(Message::Info("No unsaved changes".into()));
        }
        if self.mode == EditorMode::Hex {
            self.hex.load(self.hex.saved.clone());
        } else {
            self.draft.clone_from(&self.saved_content);
            self.history = super::history::History::new(self.saved_content.clone());
        }
        self.file_error = None;
        Some(Message::Info("Discarded changes".into()))
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::editor::{BarKind, EditorState};

    #[test]
    fn failed_open_cannot_restore_previous_text_or_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("first");
        let ctx = egui::Context::default();
        for mut ed in [EditorState::new(), EditorState::new_hex()] {
            std::fs::write(&path, "original").unwrap();
            ed.open_file(&path, None);
            let edit = if ed.hex_tab { "insert ff" } else { "replace original edited" };
            ed.run_bar_command(BarKind::Command, edit, &ctx, false);
            ed.active_mut().save_file(false).unwrap();
            assert!(ed.active().can_undo());
            ed.open_file(&dir.path().join("missing"), None);
            assert!(ed.active().unreadable);
            assert!(!ed.active().can_undo());
            for cmd in ["undo", "redo", "duplicateLine", edit] {
                ed.run_bar_command(BarKind::Command, cmd, &ctx, false);
                assert!(ed.active().draft.is_empty() && ed.active().hex.bytes.is_empty());
                assert!(!ed.is_dirty());
            }
            assert!(ed.close_active_pane().is_none());
        }
    }

    #[test]
    fn dirty_panes_survive_destructive_commands_until_discard() {
        let mut ed = EditorState::demo();
        let ctx = egui::Context::default();
        ed.split_pane(true, None);
        ed.active_mut().draft.push('!');
        for cmd in ["open missing", "reload", "quit"] {
            assert!(
                ed.run_bar_command(BarKind::Command, cmd, &ctx, false).unwrap().text().contains("Unsaved")
            );
            assert!(ed.active().draft.ends_with('!'));
            assert_eq!(ed.panes.len(), 2);
        }
        ed.run_bar_command(BarKind::Command, "discard", &ctx, false);
        assert!(!ed.is_dirty());
        ed.close_active_pane();
        assert_eq!(ed.panes.len(), 1);
    }
}
