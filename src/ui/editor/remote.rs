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
    Write { path: String, data: Vec<u8> },
}

#[derive(Debug, Clone)]
pub struct PaneRemote {
    pub link: PeerLink,
    /// The folder relative paths start in.
    pub base: String,
    pub(super) goto: Option<usize>,
    pending: Option<(Reply, Io)>,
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
        Self { link: self.link.clone(), base: self.base.clone(), goto: None, pending: None, shell: None }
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
        self.unreadable = true;
        self.draft.clear();
        self.saved_content.clear();
        self.hex.clear();
        self.git_baseline = None;
        let kind = if self.mode == EditorMode::Hex { "file:read_bytes" } else { "file:read" };
        if let Some(remote) = self.remote.as_mut() {
            let reply = remote.link.request(json!({ "type": kind, "path": path, "cwd": remote.base }));
            remote.pending = Some((reply, Io::Read));
        }
    }

    /// Sends the buffer; returns what to say meanwhile.
    pub(super) fn write_remote(&mut self, path: &str) -> Result<String, String> {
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
        let reply = remote.link.request(message);
        remote.pending = Some((reply, Io::Write { path: path.to_owned(), data }));
        Ok(format!("Saving to {}…", remote.link.name))
    }

    fn poll_remote(&mut self) -> Option<Message> {
        let remote = self.remote.as_mut()?;
        let result = remote.pending.as_ref()?.0.take()?;
        let (_, io) = remote.pending.take()?;
        let name = remote.link.name.clone();
        let goto = remote.goto.take();
        match (io, result) {
            (Io::Read, result) => {
                self.unreadable = false;
                if let Some(path) = result.as_ref().ok().and_then(|reply| reply["path"].as_str()) {
                    self.open_path = Some(path.to_owned());
                }
                self.apply_read(result.and_then(|reply| content(&reply)));
                if let Some(at) = goto {
                    if self.mode == EditorMode::Hex {
                        self.hex.goto(at);
                    } else {
                        self.goto_line(at);
                    }
                }
                None
            }
            (Io::Write { path, data }, Ok(reply)) => {
                self.open_path = Some(reply["path"].as_str().map(str::to_owned).unwrap_or(path));
                self.file_error = None;
                if self.mode == EditorMode::Hex {
                    self.hex.saved = data;
                } else {
                    self.saved_content = String::from_utf8(data).expect("sent UTF-8 draft");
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
            pane.remote = Some(PaneRemote { link: link.clone(), base: base.clone(), goto: None, pending: None, shell: None });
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
        for index in 0..self.panes.len() {
            let pane = &mut self.panes[index];
            let pending = pane.remote.as_ref().is_some_and(|r| r.pending.is_some());
            toast = pane.poll_remote().or(toast);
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
        if output.is_some() {
            self.shell_output = output;
        }
        toast
    }
}
