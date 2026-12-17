//! What a terminal tab talks to: its own PTY, or one on the linked computer (`/ws/tui`).

use tokio::sync::mpsc::{Sender, Receiver};

use base64::Engine as _;
use serde_json::{Value, json};


use super::pty::{LocalPty, PtyMsg};
use crate::orbit::remote::link::PeerLink;

pub(super) enum Pty {
    Local(LocalPty),
    Remote(RemotePty),
}

pub(super) struct RemotePty {
    input: Sender<Value>,
    link: PeerLink,
    events: Receiver<Value>,
    exited: bool,
    label: String,
}

impl Pty {
    pub(super) fn remote(link: &PeerLink, cwd: &str, cols: u16, rows: u16) -> Self {
        // A name of its own, so Restart gets a new shell and not the one still closing.
        let mut random = [0u8; 8];
        let _ = getrandom::fill(&mut random);
        let id = format!("acrux-{:x}", u64::from_le_bytes(random));
        let (input, events) = link.terminal(&id, cwd, cols, rows);
        Self::Remote(RemotePty { input, events, link: link.clone(), exited: false, label: "shell".to_owned() })
    }

    pub(super) fn remote_editor(
        link: &PeerLink,
        cwd: &str,
        file: &str,
        editor: Option<&str>,
        cols: u16,
        rows: u16,
        fresh: bool,
    ) -> Self {
        let (input, events) = link.terminal_editor(cwd, file, editor, cols, rows, fresh);
        let fallback = editor
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
            .unwrap_or("editor")
            .to_owned();
        Self::Remote(RemotePty { input, events, link: link.clone(), exited: false, label: fallback })
    }

    pub(super) fn shell_name(&self) -> &str {
        match self {
            Self::Local(pty) => pty.shell_name(),
            Self::Remote(pty) => &pty.label,
        }
    }

    pub(super) fn poll(&mut self) -> Vec<PtyMsg> {
        let pty = match self {
            Self::Local(pty) => return pty.poll(),
            Self::Remote(pty) => pty,
        };
        let mut out = Vec::new();
        for _ in 0..32 {
            let Ok(event) = pty.events.try_recv() else { break };
            match event["type"].as_str() {
                Some("tui:meta") => {
                    if let Some(name) = event["editor"]
                        .as_str()
                        .or_else(|| event["label"].as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        pty.label = name.to_owned();
                    }
                }
                Some("tui:output") => {
                    let data = event["data"].as_str().unwrap_or_default();
                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
                        out.push(PtyMsg::Output(bytes));
                    }
                }
                Some("tui:exit") if !pty.exited => {
                    pty.exited = true;
                    out.push(PtyMsg::Exited(event["code"].as_i64().map(|code| code as i32)));
                }
                Some("tui:lost") if !pty.exited => {
                    pty.exited = true;
                    let why = event["message"].as_str().unwrap_or_default();
                    out.push(PtyMsg::Output(format!("\r\n[{why}]\r\n").into_bytes()));
                    out.push(PtyMsg::Exited(None));
                }
                _ => {}
            }
        }
        if !pty.events.is_empty() { pty.link.repaint(); }
        out
    }

    pub(super) fn write(&self, data: &str) -> bool {
        match self {
            Self::Local(pty) => pty.write(data),
            Self::Remote(pty) => {
                pty.input.capacity() > 1 && data.len() <= 1024 * 1024 && pty.input.try_send(json!({ "type": "input", "data": data })).is_ok()
            }
        }
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) {
        match self {
            Self::Local(pty) => pty.resize(cols, rows),
            Self::Remote(pty) => {
                // Keep one slot for the kill message sent by Drop.
                if pty.input.capacity() > 1 {
                    let _ = pty.input.try_send(json!({ "type": "resize", "cols": cols, "rows": rows }));
                }
            }
        }
    }
}

impl Drop for RemotePty {
    fn drop(&mut self) {
        // Closing the tab ends its shell there; the host would otherwise keep it for a while.
        let _ = self.input.try_send(json!({ "type": "kill" }));
    }
}
