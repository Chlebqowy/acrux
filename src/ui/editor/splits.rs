//! A document has one writer. Other views keep their own egui buffers and cursor
//! state. Publish edits after input and before transferring focus or replacing a pane.
use super::{EditorMode, EditorPane, EditorState, remote::PaneRemote};
use std::{path::Path, sync::Arc};

impl EditorPane {
    fn mirror(&mut self, source: &Self) {
        self.document = source.document.clone();
        self.open_path.clone_from(&source.open_path);
        self.file_error.clone_from(&source.file_error);
        self.unreadable = source.unreadable;
        if source.mode == EditorMode::Hex {
            self.mode = EditorMode::Hex;
            self.hex.mirror(&source.hex);
            return;
        }
        if self.draft != source.draft {
            self.draft.clone_from(&source.draft);
        }
        if self.saved_content != source.saved_content {
            self.saved_content.clone_from(&source.saved_content);
        }
        self.revision.clone_from(&source.revision);
        self.endings.clone_from(&source.endings);
        if !self.history.same_revision(&source.history) {
            self.history.clone_from(&source.history);
        }
        if self.git_baseline != source.git_baseline {
            self.git_baseline.clone_from(&source.git_baseline);
        }
    }
}

impl EditorState {
    pub(super) fn sync_document(&mut self, index: usize) {
        let (before, rest) = self.panes.split_at_mut(index);
        let (source, after) = rest.split_first_mut().unwrap();
        for other in before.iter_mut().chain(after) {
            if Arc::ptr_eq(&source.document, &other.document) {
                other.mirror(source);
            }
        }
    }

    pub(super) fn sync_splits(&mut self) {
        if self.panes.len() > 1 {
            self.sync_document(self.active_pane);
        }
    }

    pub(super) fn select_split(&mut self, index: usize) {
        self.sync_splits();
        // Keep the sole outstanding request with the newly focused view.
        let doc = self.panes[index].document.clone();
        if let Some(mut target) = self.panes[index].remote.take() {
            for pane in &mut self.panes {
                if Arc::ptr_eq(&doc, &pane.document)
                    && let Some(remote) = &mut pane.remote
                {
                    remote.move_request_to(&mut target);
                }
            }
            self.panes[index].remote = Some(target);
        }
        self.active_pane = index;
        self.active_mut().focus_editor = true;
    }

    pub fn split_pane(&mut self, vertical: bool, path: Option<&Path>) {
        self.sync_splits();
        self.split_vertical = vertical;
        let mut pane = EditorPane::new(self.next_pane_id, &self.settings);
        self.next_pane_id += 1;
        pane.remote = self.active().remote.as_ref().map(PaneRemote::fresh);
        match path {
            None => pane.mirror(self.active()),
            Some(path) => {
                if let Some(existing) =
                    self.panes.iter().find(|p| p.open_path.as_deref().map(Path::new) == Some(path))
                {
                    pane.mirror(existing);
                } else {
                    pane.load_file(path, self.file_mode());
                }
            }
        }
        let at = self.active_pane + 1;
        self.panes.insert(at, pane);
        self.select_split(at);
    }

    pub fn next_split(&mut self) {
        self.select_split((self.active_pane + 1) % self.panes.len());
    }

    pub fn prev_split(&mut self) {
        self.select_split((self.active_pane + self.panes.len() - 1) % self.panes.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successive_saves_from_two_views_keep_both_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, "a").unwrap();
        let mut ed = EditorState::new();
        ed.open_file(&path, None);
        ed.split_pane(true, None);
        ed.active_mut().draft.push('X');
        ed.active_mut().record_draft();
        ed.active_mut().save_file(false).unwrap();
        ed.prev_split();
        ed.active_mut().draft.push('Y');
        ed.active_mut().record_draft();
        ed.active_mut().save_file(false).unwrap();
        ed.next_split();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "aXY");
        assert!(!ed.is_dirty());
        ed.active_mut().undo();
        assert_eq!(ed.active().draft, "aX");
    }

    #[test]
    fn pending_bridge_operations_follow_focus_and_a_failed_save_keeps_the_path() {
        let mut ed = EditorState::new();
        let link = crate::orbit::remote::link::PeerLink::demo("https://studio-linux.local:8787");
        ed.link(link, "/home/sam".into());
        ed.open_file(Path::new("one.rs"), None);
        ed.split_pane(false, None);
        ed.poll_remote();
        assert_eq!(ed.panes[0].draft, ed.panes[1].draft);
        assert!(!ed.active().draft.is_empty());
        ed.active_mut().draft.push('!');
        let _ = ed.active_mut().save_as(Some("two.rs"), false, false);
        ed.prev_split();
        assert!(ed.close_active_pane().unwrap().starts_with("Wait"));
        assert!(ed.poll_remote().unwrap().text().contains("Not saved"));
        assert_eq!(ed.open_path(), Some("one.rs"));
        assert!(ed.active().draft.ends_with('!'));
    }

    #[test]
    fn hex_views_keep_independent_cursors_and_share_changes() {
        let mut ed = EditorState::new_hex();
        ed.active_mut().hex.load(vec![1, 2]);
        ed.split_pane(false, None);
        ed.active_mut().hex.goto(1);
        ed.active_mut().hex.set_byte(1, 3);
        ed.prev_split();
        assert_eq!(ed.active().hex.bytes, [1, 3]);
        assert_eq!(ed.active().hex.cursor, 0);
        ed.active_mut().hex.undo();
        ed.next_split();
        assert_eq!(ed.active().hex.bytes, [1, 2]);
        assert_eq!(ed.active().hex.cursor, 1);
    }
}
