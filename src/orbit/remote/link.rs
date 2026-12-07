//! A second way to the linked computer, for its files, shells and `/run`: the bridge's `file:*`,
//! `fs:*` and `cmd:exec` messages on a connection of its own, and its `/ws/tui` terminals.
//! Both dial like the conversation's link does, with the same token and pinned certificate.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc as std_mpsc};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use super::{WsFrame, open_ws, read_ws_frame, write_ws_client_text};

/// Longer than `cmd:exec`'s own limit.
const TIMEOUT: Duration = Duration::from_secs(70);
const LOST: &str = "Lost the link to the other computer";

type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>>;
pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Conn {
    tx: mpsc::UnboundedSender<String>,
    pending: Pending,
}

struct Shared {
    url: String,
    token: String,
    fingerprint: Option<String>,
    /// `None`: the demo's computer, which answers from here and never dials.
    rt: Option<tokio::runtime::Handle>,
    conn: tokio::sync::Mutex<Option<Conn>>,
    next: AtomicU64,
}

#[derive(Clone)]
pub struct PeerLink {
    /// What the tabs call the other computer.
    pub name: String,
    shared: Arc<Shared>,
    /// Asks the UI for a frame when something arrives.
    wake: Option<Wake>,
}

impl std::fmt::Debug for PeerLink {
    // The token stays out of logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PeerLink").field("name", &self.name).field("url", &self.shared.url).finish_non_exhaustive()
    }
}

/// A reply still on its way.
#[derive(Debug, Clone)]
pub struct Reply(Arc<Mutex<std_mpsc::Receiver<Result<Value, String>>>>);

impl Reply {
    /// The reply, once; `None` while it is still coming.
    pub fn take(&self) -> Option<Result<Value, String>> {
        match self.0.lock().map(|rx| rx.try_recv()) {
            Ok(Ok(result)) => Some(result),
            Ok(Err(std_mpsc::TryRecvError::Empty)) => None,
            _ => Some(Err(LOST.to_owned())),
        }
    }
}

impl PeerLink {
    fn build(url: &str, token: &str, fingerprint: Option<&str>, rt: Option<tokio::runtime::Handle>) -> Self {
        let host = url.split_once("://").map_or(url, |(_, rest)| rest).trim_end_matches('/');
        Self {
            name: host.to_owned(),
            wake: None,
            shared: Arc::new(Shared {
                url: url.to_owned(),
                token: token.to_owned(),
                fingerprint: fingerprint.map(str::to_owned),
                rt,
                conn: Default::default(),
                next: AtomicU64::new(1),
            }),
        }
    }

    /// Must be called inside the Tokio runtime.
    pub fn new(url: &str, token: &str, fingerprint: Option<&str>) -> Self {
        Self::build(url, token, fingerprint, tokio::runtime::Handle::try_current().ok())
    }

    pub fn demo(url: &str) -> Self {
        Self::build(url, "", None, None)
    }

    /// This link with the name and repaint call of the tab that holds it.
    pub fn for_tab(&self, name: String, wake: Wake) -> Self {
        Self { name, wake: Some(wake), shared: Arc::clone(&self.shared) }
    }

    pub fn url(&self) -> &str {
        &self.shared.url
    }

    pub fn is_demo(&self) -> bool {
        self.shared.rt.is_none()
    }

    /// Sends `message` and waits for its reply; a `bridge:error` is the `Err`.
    pub async fn call(&self, mut message: Value) -> Result<Value, String> {
        if self.is_demo() {
            return super::link_demo::answer(&message);
        }
        let conn = self.connection().await?;
        let id = format!("link-{}", self.shared.next.fetch_add(1, Ordering::Relaxed));
        message["reqId"] = json!(id);
        let (done, reply) = oneshot::channel();
        if let Ok(mut pending) = conn.pending.lock() {
            pending.insert(id.clone(), done);
        }
        conn.tx.send(message.to_string()).map_err(|_| LOST.to_owned())?;
        let reply = tokio::time::timeout(TIMEOUT, reply).await;
        if let Ok(mut pending) = conn.pending.lock() {
            pending.remove(&id);
        }
        let reply = reply.map_err(|_| "The other computer didn't answer".to_owned())?.map_err(|_| LOST.to_owned())?;
        match reply["type"].as_str() {
            Some("bridge:error") => Err(reply["message"].as_str().unwrap_or("The other computer refused").to_owned()),
            _ => Ok(reply),
        }
    }

    /// [`Self::call`] for the UI thread.
    pub fn request(&self, message: Value) -> Reply {
        let (tx, rx) = std_mpsc::channel();
        match &self.shared.rt {
            Some(rt) => {
                let link = self.clone();
                rt.spawn(async move {
                    let _ = tx.send(link.call(message).await);
                    link.repaint();
                });
            }
            None => {
                let _ = tx.send(super::link_demo::answer(&message));
                self.repaint();
            }
        }
        Reply(Arc::new(Mutex::new(rx)))
    }

    fn repaint(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    async fn connection(&self) -> Result<Conn, String> {
        let mut slot = self.shared.conn.lock().await;
        if let Some(conn) = slot.as_ref().filter(|conn| !conn.tx.is_closed()) {
            return Ok(conn.clone());
        }
        let (mut reader, mut writer, _) = self.dial("/ws").await?;
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let pending = Pending::default();
        let waiting = Arc::clone(&pending);
        let reading = tokio::spawn(async move {
            while let Ok(Some(frame)) = read_ws_frame(&mut reader).await {
                match frame {
                    WsFrame::Text(text) => {
                        // Everything else on this socket is the host's news; the tab's own link has it.
                        let Ok(reply) = serde_json::from_str::<Value>(&text) else { continue };
                        let Some(id) = reply["reqId"].as_str() else { continue };
                        let done = waiting.lock().ok().and_then(|mut waiting| waiting.remove(id));
                        if let Some(done) = done {
                            let _ = done.send(reply);
                        }
                    }
                    WsFrame::Close => break,
                    _ => {}
                }
            }
        });
        let waiting = Arc::clone(&pending);
        tokio::spawn(async move {
            let mut reading = reading;
            loop {
                tokio::select! {
                    message = rx.recv() => match message {
                        Some(message) if write_ws_client_text(&mut writer, &message).await.is_ok() => {}
                        _ => break,
                    },
                    _ = &mut reading => break,
                }
            }
            reading.abort();
            rx.close();
            // Dropping the senders tells the waiting calls.
            if let Ok(mut waiting) = waiting.lock() {
                waiting.clear();
            }
        });
        let conn = Conn { tx, pending };
        *slot = Some(conn.clone());
        Ok(conn)
    }

    async fn dial(&self, path: &str) -> Result<(super::WsReader, super::WsWriter, String), String> {
        let shared = &self.shared;
        open_ws(&shared.url, path, &shared.token, shared.fingerprint.as_deref()).await.map_err(|e| format!("{e:#}"))
    }

    /// A shell on the other computer (`/ws/tui`). Messages go in; its events come out, and a
    /// `tui:lost` when the link ends. Dropping the sender closes the socket.
    pub fn terminal(
        &self, id: &str, cwd: &str, cols: u16, rows: u16,
    ) -> (mpsc::UnboundedSender<Value>, std_mpsc::Receiver<Value>) {
        let (tx, mut input) = mpsc::unbounded_channel::<Value>();
        let (events, rx) = std_mpsc::channel();
        let Some(rt) = &self.shared.rt else { return (tx, rx) };
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("cmd", "shell")
            .append_pair("shellId", id)
            .append_pair("cwd", cwd)
            .append_pair("cols", &cols.to_string())
            .append_pair("rows", &rows.to_string())
            .finish();
        let link = self.clone();
        rt.spawn(async move {
            let lost = |why: String| {
                let _ = events.send(json!({ "type": "tui:lost", "message": why }));
                link.repaint();
            };
            let (mut reader, mut writer, _) = match link.dial(&format!("/ws/tui?{query}")).await {
                Ok(ws) => ws,
                Err(error) => return lost(error),
            };
            let out = events.clone();
            let repaint = link.clone();
            let mut reading = tokio::spawn(async move {
                while let Ok(Some(frame)) = read_ws_frame(&mut reader).await {
                    match frame {
                        WsFrame::Text(text) => {
                            if let Ok(event) = serde_json::from_str::<Value>(&text) {
                                let _ = out.send(event);
                                repaint.repaint();
                            }
                        }
                        WsFrame::Close => break,
                        _ => {}
                    }
                }
            });
            loop {
                tokio::select! {
                    message = input.recv() => match message {
                        Some(message) if write_ws_client_text(&mut writer, &message.to_string()).await.is_ok() => {}
                        _ => break,
                    },
                    _ = &mut reading => break,
                }
            }
            reading.abort();
            lost(LOST.to_owned());
        });
        (tx, rx)
    }
}
