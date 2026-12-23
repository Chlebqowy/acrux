//! Editing a file of the linked computer: reads, writes and the `$` bar as bridge messages
//! whose replies arrive later.

use base64::Engine as _;
use serde_json::{Value, json};

use super::highlight::leaf_name;
use super::{EditorMode, EditorPane, EditorState, Message};
use crate::orbit::remote::link::{PeerLink, Reply};

#[derive(Debug, Clone)]
enum Io {
    Read,
    /// What was sent, which is what is saved once the reply is there.
    Write { path: String, data: Vec<u8>, close_pane: Option<u64> },
}

#[derive(Debug, Clone)]
pub struct PaneRemote {
    pub link: PeerLink,
    /// The folder relative paths start in.
    pub base: String,
    pub(super) goto: Option<usize>,
    pending: Option<(Reply, Io)>,
    baseline: Option<Reply>,
    compare: Option<(Reply, String)>,
    shell: Option<(Reply, String)>,
}

impl PaneRemote {
    pub(super) fn move_request_to(&mut self, target: &mut Self) {
        if self.pending.is_none() {
            return;
        }
        target.pending = self.pending.take();
        target.goto = self.goto.take();
    }

    pub(super) fn pending_destination(&self) -> Option<&str> {
        match &self.pending {
            Some((_, Io::Write { path, .. })) => Some(path),
            _ => None,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn fresh(&self) -> Self {
        Self {
            link: self.link.clone(),
            base: self.base.clone(),
            goto: None,
            pending: None,
            baseline: None,
            compare: None,
            shell: None,
        }
    }

    /// What the status bar says about the pane's file.
    pub(super) fn status(&self) -> String {
        match &self.pending {
            Some((_, Io::Read)) => format!("Loading from {}…", self.link.name),
            Some((_, Io::Write { .. })) => format!("Saving to {}…", self.link.name),
            None => format!("On {}", self.link.name),
        }
    }
}

/// The folder of a path that may use either separator.
fn parent(path: &str) -> Option<&str> {
    path.rfind(['/', '\\']).map(|at| &path[..at.max(1)])
}

impl EditorPane {
    pub(super) fn read_remote(&mut self) {
        let Some(path) = self.open_path.clone() else { return };
        // Locked until the content is there, so nothing can be saved over the file.
        self.lock_buffer();
        let kind = if self.mode == EditorMode::Hex { "file:read_bytes" } else { "file:read" };
        if let Some(remote) = self.remote.as_mut() {
            let reply = remote.link.request(json!({ "type": kind, "path": path, "cwd": remote.base }));
            remote.pending = Some((reply, Io::Read));
            if self.mode != EditorMode::Hex {
                remote.baseline = Some(remote.link.request(json!({
                    "type": "file:baseline",
                    "path": path,
                    "cwd": remote.base
                })));
            }
        }
    }

    /// Requests another file on the linked computer to use as the Diff baseline.
    pub(super) fn read_remote_compare(&mut self, path: &str) -> Option<Message> {
        let remote = self.remote.as_mut()?;
        let reply = remote
            .link
            .request(json!({ "type": "file:read", "path": path, "cwd": remote.base }));
        remote.compare = Some((reply, path.to_owned()));
        Some(Message::Info(format!("Loading {} from {}…", leaf_name(path), remote.link.name)))
    }

    /// Sends the buffer; returns what to say meanwhile.
    pub(super) fn write_remote(&mut self, path: &str, close: bool) -> Result<String, String> {
        let hex = self.mode == EditorMode::Hex;
        let data = if hex { self.hex.bytes.clone() } else { self.draft.clone().into_bytes() };
        let message = if hex {
            let content = base64::engine::general_purpose::STANDARD.encode(&data);
            json!({ "type": "file:write_bytes", "path": path, "contentBase64": content })
        } else {
            json!({ "type": "file:write", "path": path, "content": self.endings.encode(&self.draft) })
        };
        let remote = self.remote.as_mut().ok_or("No linked computer")?;
        if remote.pending.is_some() {
            return Err(format!("Still waiting for {}", remote.link.name));
        }
        let mut message = message;
        message["cwd"] = json!(remote.base);
        message["expectedRevision"] = json!(self.revision.as_deref().filter(|_| self.open_path.as_deref() == Some(path)));
        let reply = remote.link.request(message);
        remote.pending = Some((reply, Io::Write { path: path.to_owned(), data, close_pane: close.then_some(self.id) }));
        Ok(format!("Saving to {}…", remote.link.name))
    }

    fn poll_remote(&mut self, completed_quits: &mut Vec<u64>) -> Option<Message> {
        let mut compare_msg = None;
        if let Some(remote) = self.remote.as_mut() {
            if let Some(result) = remote.baseline.as_ref().and_then(Reply::take) {
                remote.baseline = None;
                if let Ok(reply) = result {
                    self.git_baseline = reply["content"].as_str().map(|s| s.replace("\r\n", "\n"));
                }
            }
            if let Some(result) = remote.compare.as_ref().and_then(|(r, _)| r.take())
                && let Some((_, req_path)) = remote.compare.take()
            {
                match result.and_then(|reply| {
                    let resolved = reply["path"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .unwrap_or(req_path);
                    let text = reply["content"]
                        .as_str()
                        .filter(|t| !t.contains('\0'))
                        .ok_or_else(|| "Cannot diff against a binary file.".to_owned())?;
                    Ok((resolved, text.to_owned()))
                }) {
                    Ok((resolved, text)) => {
                        let name = leaf_name(&resolved).to_owned();
                        self.diff.apply_remote_compare(resolved, text);
                        compare_msg = Some(Message::Info(format!("Comparing against {name}")));
                    }
                    Err(err) => {
                        self.diff.compare_error = Some(err.clone());
                        compare_msg = Some(Message::Error(err));
                    }
                }
            }
        }
        let Some(remote) = self.remote.as_mut() else {
            return compare_msg;
        };
        let Some(result) = remote.pending.as_ref().and_then(|(r, _)| r.take()) else {
            return compare_msg;
        };
        let Some((_, io)) = remote.pending.take() else {
            return compare_msg;
        };
        let name = remote.link.name.clone();
        let goto = remote.goto.take();
        match (io, result) {
            (Io::Read, result) => {
                self.unreadable = false;
                if let Some(path) = result.as_ref().ok().and_then(|reply| reply["path"].as_str()) {
                    self.open_path = Some(path.to_owned());
                }
                self.revision = result.as_ref().ok().and_then(|r| r["revision"].as_str()).map(str::to_owned);
                self.apply_read(result.and_then(|reply| content(&reply)));
                if let Some(at) = goto {
                    if self.mode == EditorMode::Hex {
                        self.hex.goto(at);
                    } else {
                        self.goto_line(at);
                    }
                }
                None.or(compare_msg)
            }
            (Io::Write { path, data, close_pane }, Ok(reply)) => {
                self.revision = reply["revision"].as_str().map(str::to_owned);
                self.open_path = Some(reply["path"].as_str().map(str::to_owned).unwrap_or(path));
                self.file_error = None;
                if self.mode == EditorMode::Hex {
                    self.hex.saved = data;
                } else {
                    self.saved_content = String::from_utf8(data).expect("sent UTF-8 draft");
                }
                if let Some(id) = close_pane {
                    if self.is_dirty() {
                        return Some(Message::Info(format!("Saved on {name}. Newer edits remain unsaved.")));
                    }
                    completed_quits.push(id);
                }
                Some(Message::Info(format!("Saved {} on {name}", leaf_name(self.open_path.as_deref().unwrap_or_default()))))
            }
            (Io::Write { .. }, Err(error)) => Some(Message::Error(format!("Not saved on {name}: {error}"))),
        }
    }
}

fn content(reply: &Value) -> Result<Vec<u8>, String> {
    match reply["contentBase64"].as_str() {
        Some(encoded) => base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|e| e.to_string()),
        None => reply["content"].as_str().map(|text| text.as_bytes().to_vec()).ok_or_else(|| "No content".to_owned()),
    }
}

impl EditorState {
    /// An editor tab for the linked computer's files; `base` is where relative paths start.
    pub fn link(&mut self, link: PeerLink, base: String) {
        for pane in &mut self.panes {
            pane.remote = Some(PaneRemote {
                link: link.clone(),
                base: base.clone(),
                goto: None,
                pending: None,
                baseline: None,
                compare: None,
                shell: None,
            });
        }
    }

    pub fn linked(&self) -> Option<&PeerLink> {
        self.active().remote.as_ref().map(|remote| &remote.link)
    }

    pub(super) fn shell_remote(&mut self, line: &str) {
        let folder = self.active().open_path.as_deref().and_then(parent).map(str::to_owned);
        let Some(remote) = self.active_mut().remote.as_mut() else { return };
        let cwd = folder.unwrap_or_else(|| remote.base.clone());
        let reply = remote.link.request(json!({ "type": "cmd:exec", "kind": "shell", "command": line, "cwd": cwd }));
        remote.shell = Some((reply, line.to_owned()));
        self.shell_output = Some(format!("$ {line}\nRunning on the other computer…"));
    }

    /// Takes in what has arrived; returns a message to toast.
    pub(super) fn poll_remote(&mut self) -> Option<Message> {
        let mut toast = None;
        let mut output = None;
        let mut completed_quits = Vec::new();
        for index in 0..self.panes.len() {
            let pane = &mut self.panes[index];
            let pending = pane.remote.as_ref().is_some_and(|r| r.pending.is_some());
            toast = pane.poll_remote(&mut completed_quits).or(toast);
            if pending && pane.remote.as_ref().is_some_and(|r| r.pending.is_none()) {
                self.sync_document(index);
            }
            let pane = &mut self.panes[index];
            if let Some(remote) = pane.remote.as_mut()
                && let Some(result) = remote.shell.as_ref().and_then(|(reply, _)| reply.take())
                && let Some((_, line)) = remote.shell.take()
            {
                let text = match result {
                    Ok(reply) => ["stdout", "stderr"].map(|key| reply["result"][key].as_str().unwrap_or_default()).concat(),
                    Err(error) => error,
                };
                output = Some(format!("$ {line}\n{}", text.trim().chars().take(1200).collect::<String>()));
            }
        }
        // The request may have moved to another view of the same document.
        // Remove the original pane only after all views have received the saved baseline.
        for id in completed_quits {
            let Some(index) = self.panes.iter().position(|pane| pane.id == id) else { continue };
            if index == self.active_pane {
                if let Some(reason) = self.close_active_pane() {
                    toast = Some(Message::Error(reason));
                }
            } else if self.panes[index].protected().is_none() {
                self.panes.remove(index);
                if index < self.active_pane {
                    self.active_pane -= 1;
                }
            }
        }
        if output.is_some() {
            self.shell_output = output;
        }
        toast
    }
}

impl crate::ui::Acrux {
    /// Visible tabs consume replies in their editor view. Hidden tabs also need
    /// to release their close guard when a read or save finishes.
    pub(crate) fn poll_background_editors(&mut self) {
        for index in (0..self.tabs.len()).rev() {
            if index == self.active || self.split == Some(self.tabs[index].id) {
                continue;
            }
            let Some(editor) = self.tabs[index].editor_mut() else { continue };
            let feedback = editor.poll_remote();
            if editor.want_close_tab {
                let focus = self.pane;
                self.close_tab(index);
                self.pane = focus;
            }
            if let Some(message) = feedback {
                self.set_toast(message.text());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::editor::BarKind;

    #[test]
    fn clean_remote_save_as_blocks_close_and_restart_until_confirmed() {
        let mut ed = EditorState::new();
        ed.link(PeerLink::demo("https://studio-linux.local:8787"), "/work".into());
        ed.open_file(std::path::Path::new("one.rs"), None);
        ed.poll_remote();
        ed.save_command(Some("copy.rs"), false, false);
        assert!(!ed.is_dirty());
        assert!(ed.close_blocker().is_some());
        acknowledge(&mut ed);
        assert!(ed.close_blocker().is_none());
    }

    fn pending_quit() -> EditorState {
        let mut ed = EditorState::new();
        ed.link(PeerLink::demo("https://studio-linux.local:8787"), "/work".into());
        ed.open_file(std::path::Path::new("one.rs"), None);
        ed.poll_remote();
        ed.active_mut().draft.push('!');
        ed.run_bar_command(BarKind::Command, "wq", &egui::Context::default(), false);
        assert!(!ed.want_close_tab);
        ed
    }

    #[test]
    fn background_save_and_quit_releases_the_restart_guard() {
        let mut app = crate::ui::Acrux::new(&egui::Context::default(), Some("empty".into()));
        let mut ed = pending_quit();
        let remote = ed.active_mut().remote.as_mut().unwrap();
        remote.pending.as_mut().unwrap().0 = Reply::ready(json!({"path": "one.rs"}));
        let active_id = app.tabs[app.active].id;
        let before = app.tabs.len();
        app.push_tab(crate::ui::TabKind::Editor(Box::new(ed)));
        app.poll_background_editors();
        assert_eq!(app.tabs.len(), before);
        assert_eq!(app.tabs[app.active].id, active_id);
    }

    fn acknowledge(ed: &mut EditorState) {
        let remote = ed.active_mut().remote.as_mut().unwrap();
        remote.pending.as_mut().unwrap().0 = Reply::ready(json!({"path": "one.rs"}));
        ed.poll_remote();
    }

    #[test]
    fn remote_quit_closes_only_the_saved_view_after_success() {
        let mut ed = pending_quit();
        acknowledge(&mut ed);
        assert!(ed.want_close_tab);
        let mut ed = pending_quit();
        ed.split_pane(true, None);
        let focused = ed.active().id;
        acknowledge(&mut ed);
        assert_eq!(ed.panes.len(), 1);
        assert_eq!(ed.active().id, focused);
        assert!(!ed.is_dirty() && !ed.want_close_tab);
    }

    #[test]
    fn remote_quit_keeps_failed_or_edited_buffers_open() {
        let mut ed = pending_quit();
        assert!(matches!(ed.poll_remote(), Some(Message::Error(_))));
        assert!(ed.is_dirty() && !ed.want_close_tab);
        let mut ed = pending_quit();
        ed.active_mut().draft.push('?');
        acknowledge(&mut ed);
        assert!(ed.is_dirty() && !ed.want_close_tab);
    }
}
