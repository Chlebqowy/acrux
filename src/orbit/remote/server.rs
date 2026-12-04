//! This computer's bridge for Orbit: a TLS WebSocket server with `/pair?invite=…` (one-time,
//! confirmed on both sides) and `/ws` (a linked phone's token), showing one tab.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot, watch};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use super::{RemoteCommand, RemoteSnapshot, devices, link, tls};

/// Connections served at once.
const MAX_CONNECTIONS: usize = 16;
const HANDSHAKE: Duration = Duration::from_secs(10);
/// Orbit gives up on an invitation after 100 s.
const PAIRING: Duration = Duration::from_secs(95);

pub struct ServerConfig {
    /// Tried first; the next few ports follow if it is taken (Orbit's own PC bridge uses 8787).
    pub port: u16,
    /// Where the certificate and the linked phones are kept.
    pub dir: PathBuf,
    /// An extra token set by hand; empty = linked phones only.
    pub token: String,
    /// Listen here, and put this host in the link. `None`: all interfaces, the LAN address.
    pub host: Option<String>,
}

/// The shared tab's state plus the number of the conversation it is on.
#[derive(Debug, Clone, Default)]
struct View {
    snapshot: RemoteSnapshot,
    conversation: u64,
}

impl View {
    fn session_id(&self) -> String {
        format!("{}-acrux-{}", self.snapshot.backend, self.conversation)
    }

    fn session(&self) -> Value {
        let s = &self.snapshot;
        json!({
            "id": self.session_id(), "backend": s.backend, "title": s.title, "cwd": s.cwd,
            "mode": s.mode_id, "availableModes": s.modes, "model": s.model_id, "availableModels": s.models,
            "createdAt": self.conversation, "updatedAt": chrono::Utc::now().timestamp_millis(),
            "eventCount": s.history.len()
        })
    }

    fn permissions(&self) -> Vec<Value> {
        self.snapshot
            .permissions
            .iter()
            .map(|p| {
                let mut p = p.clone();
                p["sessionId"] = self.session_id().into();
                p["backend"] = self.snapshot.backend.clone().into();
                p
            })
            .collect()
    }
}

struct Shared {
    url: String,
    fingerprint: String,
    dir: PathBuf,
    token: String,
    cmds: mpsc::UnboundedSender<RemoteCommand>,
    view: watch::Sender<View>,
    events: broadcast::Sender<String>,
    clients: AtomicUsize,
    invite: Mutex<String>,
    /// The phone waiting for this computer's answer.
    pending: Mutex<Option<oneshot::Sender<bool>>>,
}

impl Shared {
    fn invitation(&self) -> String {
        let invite = self.invite.lock().expect("invite lock").clone();
        link::invitation(&self.url, &invite, &self.fingerprint, &format!("Acrux on {}", host_name()))
    }

    fn command(&self, cmd: RemoteCommand) {
        let _ = self.cmds.send(cmd);
    }

    fn broadcast(&self, message: Value) {
        let _ = self.events.send(message.to_string());
    }
}

pub struct RemoteServer {
    shared: Arc<Shared>,
    shutdown: watch::Sender<bool>,
    port: u16,
}

impl RemoteServer {
    pub async fn start(config: ServerConfig, snapshot: RemoteSnapshot, cmds: mpsc::UnboundedSender<RemoteCommand>) -> Result<Self> {
        let (tls_config, fingerprint) = tls::server_identity(&config.dir)?;
        let bind = config.host.clone().unwrap_or_else(|| "0.0.0.0".to_owned());
        let mut listener = None;
        for port in (0..10).map(|i| config.port.saturating_add(if config.port == 0 { 0 } else { i })) {
            match TcpListener::bind((bind.as_str(), port)).await {
                Ok(l) => {
                    listener = Some(l);
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {}
                Err(e) => return Err(e).with_context(|| format!("Could not listen on {bind}:{port}")),
            }
        }
        let listener = listener.with_context(|| format!("Ports from {} on are all taken", config.port))?;
        let port = listener.local_addr()?.port();
        let host = config.host.or_else(lan_ip).context("No network address found; is this computer online?")?;
        let (shutdown, stopped) = watch::channel(false);
        let shared = Arc::new(Shared {
            url: format!("https://{host}:{port}"),
            fingerprint,
            dir: config.dir,
            token: config.token,
            cmds,
            view: watch::Sender::new(View { snapshot, conversation: chrono::Utc::now().timestamp_millis() as u64 }),
            events: broadcast::channel(1024).0,
            clients: AtomicUsize::new(0),
            invite: Mutex::new(devices::secret()?),
            pending: Mutex::new(None),
        });
        tokio::spawn(accept(listener, TlsAcceptor::from(tls_config), shared.clone(), stopped));
        Ok(Self { shared, shutdown, port })
    }

    pub fn url(&self) -> &str {
        &self.shared.url
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The link to give the phone that should be paired next.
    pub fn invitation(&self) -> String {
        self.shared.invitation()
    }

    /// The person here compared the codes.
    pub fn decide_pairing(&self, accept: bool) {
        if let Some(answer) = self.shared.pending.lock().expect("pairing lock").take() {
            let _ = answer.send(accept);
        }
    }

    /// Shows linked phones the tab's current state and tells them what changed.
    pub fn update(&self, snapshot: RemoteSnapshot) {
        let old = self.shared.view.borrow().clone();
        if old.snapshot == snapshot {
            return;
        }
        // Another agent, or a history that no longer continues the old one: a new conversation.
        let restarted = old.snapshot.backend != snapshot.backend
            || (!old.snapshot.history.is_empty() && old.snapshot.history.first() != snapshot.history.first());
        let new = View { conversation: old.conversation + u64::from(restarted), snapshot };
        let listed = |v: &View| {
            let s = &v.snapshot;
            (v.session_id(), s.title.clone(), s.cwd.clone(), s.mode_id.clone(), s.model_id.clone())
        };
        let relist = listed(&old) != listed(&new);
        let (before, after) = (old.permissions(), new.permissions());
        self.shared.view.send_replace(new.clone());
        if relist {
            self.shared.broadcast(json!({ "type": "sessions:list", "sessions": [new.session()] }));
        }
        for p in before.iter().filter(|p| !after.contains(p)) {
            self.shared.broadcast(json!({ "type": "acp:permission_resolved", "rpcId": p["rpcId"] }));
        }
        for p in after.iter().filter(|p| !before.contains(p)) {
            self.shared.broadcast(json!({ "type": "acp:permission_request", "permission": p }));
        }
    }

    /// Sends a live event of the shown conversation (`sessionId` is filled in).
    pub fn emit(&self, kind: &str, mut fields: Value) {
        fields["type"] = kind.into();
        fields["sessionId"] = self.shared.view.borrow().session_id().into();
        self.shared.broadcast(fields);
    }

    /// Stops listening and drops every connection.
    pub fn stop(self) {}
}

impl Drop for RemoteServer {
    fn drop(&mut self) {
        self.shutdown.send_replace(true);
    }
}

async fn accept(listener: TcpListener, tls: TlsAcceptor, shared: Arc<Shared>, mut stopped: watch::Receiver<bool>) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let stream = tokio::select! {
            _ = stopped.changed() => return,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => stream,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
            },
        };
        let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
        let (tls, shared, mut stopped) = (tls.clone(), shared.clone(), stopped.clone());
        tokio::spawn(async move {
            tokio::select! {
                _ = stopped.changed() => {}
                _ = serve(stream, tls, shared) => {}
            }
            drop(slot);
        });
    }
}

enum Route {
    Pair,
    Chat,
}

type Ws = WebSocketStream<TlsStream<TcpStream>>;

async fn serve(stream: TcpStream, tls: TlsAcceptor, shared: Arc<Shared>) -> Result<()> {
    let mut route = None;
    #[allow(clippy::result_large_err)] // the callback's type is tungstenite's
    let check = |request: &Request, response: Response| {
        route = authorise(request, &shared);
        if route.is_some() {
            Ok(response)
        } else {
            let mut refused = ErrorResponse::new(Some("Unauthorized".to_owned()));
            *refused.status_mut() = StatusCode::UNAUTHORIZED;
            Err(refused)
        }
    };
    let limit = WebSocketConfig::default().max_message_size(Some(4 << 20)).max_frame_size(Some(4 << 20));
    let socket = tokio::time::timeout(HANDSHAKE, async {
        let stream = tls.accept(stream).await?;
        anyhow::Ok(tokio_tungstenite::accept_hdr_async_with_config(stream, check, Some(limit)).await?)
    })
    .await??;
    match route {
        Some(Route::Pair) => pair(socket, &shared).await,
        Some(Route::Chat) => chat(socket, &shared).await,
        None => Ok(()),
    }
}

fn authorise(request: &Request, shared: &Shared) -> Option<Route> {
    // Browsers always send an Origin; Orbit's app does not. No web page gets in.
    if request.headers().contains_key("origin") {
        return None;
    }
    match request.uri().path() {
        "/pair" => {
            let given = request.uri().query()?.split('&').find_map(|kv| kv.strip_prefix("invite="))?;
            let invite = shared.invite.lock().ok()?;
            (tls::sha256_hex(given.as_bytes()) == tls::sha256_hex(invite.as_bytes())).then_some(Route::Pair)
        }
        "/ws" => {
            let token = request.headers().get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")?;
            let manual = !shared.token.is_empty() && tls::sha256_hex(token.as_bytes()) == tls::sha256_hex(shared.token.as_bytes());
            (manual || devices::knows(&shared.dir, token)).then_some(Route::Chat)
        }
        _ => None,
    }
}

async fn send(socket: &mut Ws, message: Value) -> Result<()> {
    socket.send(Message::Text(message.to_string().into())).await?;
    Ok(())
}

/// Orbit's confirmation exchange: we send a code, the phone says `confirm` once its user agrees,
/// the person here accepts it too, and only then does the phone get its token.
async fn pair(mut socket: Ws, shared: &Shared) -> Result<()> {
    let (answer, mut decided) = oneshot::channel();
    let busy = {
        let mut pending = shared.pending.lock().expect("pairing lock");
        let busy = pending.is_some();
        if !busy {
            *pending = Some(answer);
        }
        busy
    };
    if busy {
        return send(&mut socket, json!({ "type": "pair:error", "message": "Another device is pairing right now." })).await;
    }
    let n = u32::from_be_bytes(devices::random::<4>()?) % 1_000_000;
    let code = format!("{n:06}");
    shared.command(RemoteCommand::PairRequest { code: code.clone() });
    let exchange = async {
        send(&mut socket, json!({ "type": "pair:code", "code": code })).await?;
        let (mut phone, mut here) = (false, false);
        while !(phone && here) {
            tokio::select! {
                message = socket.next() => match message {
                    Some(Ok(Message::Text(text))) if text.as_str() == "confirm" => phone = true,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    _ => return anyhow::Ok(false),
                },
                decision = &mut decided, if !here => {
                    if !decision.unwrap_or(false) {
                        send(&mut socket, json!({ "type": "pair:error", "message": "Declined on the computer." })).await?;
                        return Ok(false);
                    }
                    here = true;
                }
            }
        }
        let token = devices::add(&shared.dir)?;
        send(&mut socket, json!({ "type": "pair:linked", "token": token })).await?;
        Ok(true)
    };
    let linked = tokio::time::timeout(PAIRING, exchange).await.is_ok_and(|r| r.unwrap_or(false));
    // The invitation is single use, whatever the outcome.
    *shared.invite.lock().expect("invite lock") = devices::secret()?;
    shared.pending.lock().expect("pairing lock").take();
    shared.command(RemoteCommand::LinkChanged(shared.invitation()));
    shared.command(RemoteCommand::PairEnded { linked });
    let _ = socket.close(None).await;
    Ok(())
}

/// Counts a connected phone for as long as it lives (also when the connection is aborted).
struct Connected<'a>(&'a Shared);

impl<'a> Connected<'a> {
    fn new(shared: &'a Shared) -> Self {
        let n = shared.clients.fetch_add(1, Ordering::SeqCst) + 1;
        shared.command(RemoteCommand::ClientCountChanged(n));
        Self(shared)
    }
}

impl Drop for Connected<'_> {
    fn drop(&mut self) {
        let n = self.0.clients.fetch_sub(1, Ordering::SeqCst) - 1;
        self.0.command(RemoteCommand::ClientCountChanged(n));
    }
}

fn hello(view: &View) -> Value {
    let s = &view.snapshot;
    let mut hello = json!({
        "type": "bridge:hello",
        "peerCompat": crate::PEER_COMPAT,
        "version": env!("CARGO_PKG_VERSION"),
        "host": s.host,
        "platform": match std::env::consts::OS { "windows" => "win32", "macos" => "darwin", os => os },
        "workspaceRoot": s.cwd,
        "sessions": [view.session()],
        "pendingPermissions": view.permissions(),
        "availableModelsByBackend": { s.backend.as_str(): s.models },
    });
    // Only the shared tab's agent can be driven.
    for backend in ["agy", "claude", "codex", "local"] {
        hello[format!("{backend}Available")] = (backend == s.backend).into();
    }
    hello["authStatus"] = json!({ s.backend.as_str(): true });
    hello
}

async fn chat(mut socket: Ws, shared: &Shared) -> Result<()> {
    let _connected = Connected::new(shared);
    let mut events = shared.events.subscribe();
    let (reply, mut replies) = mpsc::unbounded_channel::<Value>();
    let first = hello(&shared.view.borrow());
    send(&mut socket, first).await?;
    loop {
        tokio::select! {
            message = socket.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    if let Ok(request) = serde_json::from_str::<Value>(&text) {
                        handle(&request, shared, &reply);
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return Ok(()),
                Some(Ok(_)) => {}
            },
            Some(message) = replies.recv() => send(&mut socket, message).await?,
            event = events.recv() => match event {
                Ok(text) => socket.send(Message::Text(text.into())).await?,
                // Too far behind: reconnect and read the history again.
                Err(_) => return Ok(()),
            },
        }
    }
}

fn handle(request: &Value, shared: &Shared, replies: &mpsc::UnboundedSender<Value>) {
    let text = |key: &str| request.get(key).and_then(Value::as_str).map(str::to_owned);
    let req_id = request.get("reqId").cloned();
    let answer = move |replies: &mpsc::UnboundedSender<Value>, mut message: Value| {
        if let Some(id) = &req_id {
            message["reqId"] = id.clone();
        }
        let _ = replies.send(message);
    };
    let fail = |message: &str| json!({ "type": "bridge:error", "message": message });
    let view = shared.view.borrow().clone();
    let kind = text("type").unwrap_or_default();
    // Requests about a chat must mean the one that is open now.
    let stale = text("sessionId").is_some_and(|id| id != view.session_id());
    if stale && matches!(kind.as_str(), "session:prompt" | "session:cancel" | "session:set_mode" | "session:set_model") {
        return answer(replies, fail("That chat is no longer open in Acrux."));
    }
    match kind.as_str() {
        "session:prompt" => {
            if !view.snapshot.ready {
                answer(replies, fail("The agent in Acrux isn't ready yet."));
            } else if let Some(text) = text("text") {
                shared.command(RemoteCommand::Prompt { text });
            }
        }
        "session:new" => {
            if text("backend").is_some_and(|b| b != view.snapshot.backend) {
                return answer(replies, fail("Acrux shares one tab: pick the agent it is running."));
            }
            let mut changes = shared.view.subscribe();
            shared.command(RemoteCommand::NewSession { cwd: text("cwd").filter(|c| !c.is_empty()) });
            let replies = replies.clone();
            tokio::spawn(async move {
                let fresh = changes.wait_for(|v| v.conversation > view.conversation && v.snapshot.ready);
                match tokio::time::timeout(Duration::from_secs(30), fresh).await {
                    Ok(Ok(v)) => answer(&replies, json!({ "type": "session:created", "session": v.session() })),
                    _ => answer(&replies, json!({ "type": "bridge:error", "message": "Acrux couldn't start a new chat." })),
                }
            });
        }
        "session:history" => {
            let events: Vec<Value> = if stale { Vec::new() } else {
                view.snapshot.history.iter().map(|u| json!({ "update": u })).collect()
            };
            answer(replies, json!({
                "type": "session:history", "sessionId": text("sessionId"), "events": events,
                "streaming": !stale && view.snapshot.turn_active
            }));
        }
        "session:cancel" => shared.command(RemoteCommand::Cancel),
        "session:set_mode" => {
            if let Some(mode_id) = text("modeId") {
                answer(replies, json!({ "type": "session:mode_updated", "modeId": mode_id }));
                shared.command(RemoteCommand::SetMode { mode_id });
            }
        }
        "session:set_model" => {
            if let Some(model_id) = text("modelId") {
                answer(replies, json!({ "type": "session:model_updated", "modelId": model_id }));
                shared.command(RemoteCommand::SetModel { model_id });
            }
        }
        "permission:respond" => {
            shared.command(RemoteCommand::PermissionRespond {
                rpc_id: request.get("rpcId").cloned().unwrap_or(Value::Null),
                option_id: text("optionId"),
                cancelled: request.get("cancelled").and_then(Value::as_bool).unwrap_or(false),
            });
            answer(replies, json!({ "type": "permission:ack", "ok": true }));
        }
        "session:rename" | "session:delete" | "session:set_cwd" | "session:set_effort" => {
            answer(replies, fail("Acrux doesn't offer that to linked phones."));
        }
        _ => {}
    }
}

pub fn host_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "this computer".to_owned())
}

/// The address of the interface that reaches the internet (nothing is sent).
fn lan_ip() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect(("8.8.8.8", 80)).ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}
