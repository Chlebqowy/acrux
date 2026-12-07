//! `claude:rc_status/rc_start/rc_stop` on [`crate::orbit::claude_rc`], with the bridge's rule
//! that only this computer and the device that started a session see its link or stop it.

use crate::orbit::claude_rc;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

/// Shared by every connection of one server.
#[derive(Clone)]
pub struct RemoteControl {
    /// The client that started the running session (0: none of ours).
    owner: Arc<AtomicU64>,
    last_client: Arc<AtomicU64>,
    changed: broadcast::Sender<()>,
}

impl Default for RemoteControl {
    fn default() -> Self {
        Self { owner: Arc::default(), last_client: Arc::default(), changed: broadcast::channel(16).0 }
    }
}

impl RemoteControl {
    pub fn client(&self, local: bool) -> Client {
        let id = self.last_client.fetch_add(1, Ordering::Relaxed) + 1;
        Client { shared: self.clone(), id, local }
    }
}

#[derive(Clone)]
pub struct Client {
    shared: RemoteControl,
    id: u64,
    local: bool,
}

impl Client {
    pub fn status(&self) -> Value {
        let status = claude_rc::status();
        let sees = self.local || self.shared.owner.load(Ordering::Relaxed) == self.id;
        let private = |text: String| if sees { text } else { String::new() };
        json!({
            "type": "claude:rc_status",
            "rc": {
                "available": claude_rc::available(),
                "running": status.running,
                "url": private(status.url),
                "log": private(status.log),
            },
        })
    }

    /// Sends this client its status after every change, until the task is aborted.
    pub fn forward(&self, to: mpsc::UnboundedSender<String>) -> JoinHandle<()> {
        let client = self.clone();
        let mut changed = self.shared.changed.subscribe();
        tokio::spawn(async move {
            // A lagged receiver only missed older changes: the status below is current.
            while !matches!(changed.recv().await, Err(broadcast::error::RecvError::Closed)) {
                if to.send(client.status().to_string()).is_err() {
                    break;
                }
            }
        })
    }

    fn may_replace(&self) -> bool {
        !claude_rc::status().running || self.local || self.shared.owner.load(Ordering::Relaxed) == self.id
    }

    pub async fn start(&self, cwd: PathBuf) -> Value {
        if !self.may_replace() {
            return error("Another device already started Claude Remote Control.");
        }
        self.shared.owner.store(self.id, Ordering::Relaxed);
        let changed = self.shared.changed.clone();
        let wake = move || {
            let _ = changed.send(());
        };
        match tokio::task::spawn_blocking(move || claude_rc::start(&cwd, wake)).await {
            Ok(Ok(())) => self.status(),
            Ok(Err(message)) => error(&message),
            Err(err) => error(&err.to_string()),
        }
    }

    pub async fn stop(&self) -> Value {
        if !self.may_replace() {
            return error("Only the device that started this session can stop it remotely.");
        }
        let _ = tokio::task::spawn_blocking(claude_rc::stop).await;
        let _ = self.shared.changed.send(());
        self.status()
    }
}

fn error(message: &str) -> Value {
    json!({ "type": "bridge:error", "message": message })
}
