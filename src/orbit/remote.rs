#![allow(dead_code)]
use crate::orbit::acp::{
    AcpEvent, PermissionOption, PermissionRequest,
    RawDirection, RawLogEntry, SessionSummary, ToolCallKind,
};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
#[cfg(not(test))]
use tokio::net::TcpListener;
#[cfg(test)]
mod test_loopback;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex, Semaphore};
use tokio::task::{JoinHandle, JoinSet};
use std::time::Duration;
#[cfg(target_os = "linux")]
mod desktop_lock;
#[cfg(target_os = "linux")]
pub mod sandbox;
mod analytics;
mod auth;
pub mod devices;
pub mod pair;
pub mod peer_flow;
pub mod peer_skills;
pub mod peers;
pub(crate) mod diagnostics;
mod config_repo;
mod editor_info;
pub(super) mod files;
pub mod flow;
mod images;
pub mod hello;
pub mod link;
mod link_demo;
pub(crate) mod peer_ops;
mod rc;
mod phase;
mod pty;
mod setup;
mod skills_list;
mod speech;
mod sync;
mod tasks_list;
mod transport;
mod unhandled;
use auth::AuthManager;
pub use diagnostics::{RemoteBins, limits_to_bridge_json};
pub use phase::event as phase_event;
pub use flow::{FlowAction, FlowOutcome};
use diagnostics::VersionCache;
use pty::{PtyRegistry, TuiRequest};
use transport::{BridgeStream, Endpoint};
use pair::Invitations;
pub use pair::{PairClient, PairEvent, invitation_link};

/// Cap on concurrent client connections, so a hostile peer can't exhaust tasks/sockets.
const MAX_CONNECTIONS: usize = 64;
/// How long a client may take to send its complete HTTP request line + headers before we
/// drop it. Bounds slowloris-style connection holding during the handshake phase.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Commands sent from a connected `agy-pocket` mobile client to `agytui`.
#[derive(Debug)]
pub enum RemoteCommand {
    #[cfg(target_os = "linux")]
    SandboxStopped,
    ClientCountChanged(usize),
    /// A device with the invitation asks to be let in; `code` has to match on both sides.
    PairRequest { code: String },
    /// That request is over; `link` is the next invitation.
    PairEnded { linked: bool, link: String },
    /// A phone changed the saved settings.
    ReloadConfig,
    Prompt {
        text: String,
        auto_title: Option<bool>,
        title_prompt: Option<String>,
        overlay: Option<(bool, String)>,
    },
    EditQueued {
        session_id: String,
        id: String,
        text: String,
        result: oneshot::Sender<Result<(), &'static str>>,
    },
    NewSession {
        cwd: Option<String>,
        backend: Option<crate::orbit::backend::BackendKind>,
        mode: String,
        model: String,
        effort: String,
    },
    Cancel,
    SetMode {
        mode_id: String,
    },
    SetModel {
        model_id: String,
    },
    SetEffort {
        effort: String,
    },
    RenameSession {
        session_id: String,
        title: String,
        result: oneshot::Sender<Result<Value, String>>,
    },
    PinSession {
        session_id: String,
        pinned: bool,
        result: oneshot::Sender<Result<Value, String>>,
    },
    DeleteSessions {
        session_ids: Vec<String>,
        result: oneshot::Sender<Result<Vec<String>, String>>,
    },
    SetCwd {
        session_id: Option<String>,
        cwd: String,
        create_new: bool,
        result: oneshot::Sender<Result<(Value, String), String>>,
    },
    RefreshUsage {
        result: oneshot::Sender<crate::orbit::usage::LimitsSnapshot>,
    },
    /// `flow:pause|unpause|resend|rollover`: the PC's `/pause` and friends, on the shared conversation.
    Flow {
        action: FlowAction,
        session_id: String,
        result: oneshot::Sender<FlowOutcome>,
    },
    PermissionRespond {
        result: oneshot::Sender<bool>,
        rpc_id: Value,
        option_id: Option<String>,
        cancelled: bool,
        /// Picks for a question card (question text -> labels, already comma-joined).
        answers: Option<crate::orbit::question::Answers>,
    },
}

static NEXT_SERVER_ID: AtomicU64 = AtomicU64::new(1);

pub struct RemoteEvent {
    server_id: u64,
    command: RemoteCommand,
}

impl RemoteEvent {
    pub fn for_server(self, server: Option<&RemoteServer>) -> Option<RemoteCommand> {
        server.filter(|server| server.id == self.server_id).map(|_| self.command)
    }
}

#[derive(Clone)]
struct RemoteSender {
    server_id: u64,
    events: mpsc::UnboundedSender<RemoteEvent>,
}

impl RemoteSender {
    fn send(&self, command: RemoteCommand) {
        let _ = self.events.send(RemoteEvent { server_id: self.server_id, command });
    }
}

/// Snapshot of live `agytui` state exposed to `/health`, `/api/sessions`, and `bridge:hello`.
#[derive(Debug, Clone, Default)]
pub struct RemoteSnapshot {
    pub host: String,
    pub cwd: String,
    pub session_id: String,
    pub session_title: String,
    pub session_pinned: bool,
    pub backend_name: String,
    pub backend_id: String,
    pub model_id: String,
    pub mode_id: String,
    pub effort: String,
    pub acp_running: bool,
    pub available_modes: Vec<Value>,
    pub available_models: Vec<Value>,
    pub pending_permissions: Vec<Value>,
    pub history_events: Vec<Value>,
    pub queued_prompts: Vec<String>,
    pub queue_edit_ids: Vec<Option<String>>,
    pub limits: crate::orbit::usage::LimitsSnapshot,
    /// Which agents are installed; empty while unknown.
    pub available: Vec<(crate::orbit::backend::BackendKind, bool)>,
    /// A pause checkpoint waits (`/unpause` resumes it).
    pub paused: bool,
}

impl RemoteSnapshot {
    fn has(&self, kind: crate::orbit::backend::BackendKind) -> Option<bool> {
        self.available.iter().find(|(k, _)| *k == kind).map(|(_, on)| *on)
    }

    fn queue_event(&self) -> Value {
        json!({
            "type": "acp:queue", "sessionId": self.session_id,
            "queued": self.queued_prompts, "queuedEditIds": self.queue_edit_ids,
        })
    }
}

/// Server-wide state that every connection shares.
#[derive(Clone, Default)]
struct Hosted {
    #[cfg(target_os = "linux")]
    _desktop_lock: Option<Arc<std::os::unix::net::UnixListener>>,
    bins: Arc<RemoteBins>,
    versions: VersionCache,
    ptys: PtyRegistry,
    auth: AuthManager,
    /// One Git job at a time: `cloud:*` and `sync:*` share checkouts and the config file.
    git: Arc<Mutex<()>>,
    /// What `bridge:pairing_info` answers, once the current invitation is put in.
    pairing: Arc<LinkBase>,
    invitations: Invitations,
    /// Where the linked devices are kept.
    devices_dir: Arc<std::path::PathBuf>,
    rc: rc::RemoteControl,
    /// This connection comes from the computer itself.
    local: bool,
}

/// Where this server is reached, for its pairing links.
#[derive(Default)]
struct LinkBase {
    url: String,
    port: u16,
    fingerprint: String,
    label: String,
}

impl LinkBase {
    fn link(&self, invite: &str) -> String {
        invitation_link(&self.url, invite, &self.fingerprint, &self.label)
    }
}

pub struct RemoteServer {
    id: u64,
    pub bind_addr: String,
    pub lan_url: String,
    pub port: u16,
    pub fingerprint: String,
    client_count: Arc<AtomicUsize>,
    local: Option<Box<ListenerState>>,
    #[cfg(target_os = "linux")]
    sandbox: Option<sandbox::Controller>,
}

struct ListenerState {
    broadcast_tx: broadcast::Sender<String>,
    snapshot: Arc<Mutex<RemoteSnapshot>>,
    hosted: Hosted,
    shutdown_tx: mpsc::Sender<()>,
    listener_task: JoinHandle<()>,
}

impl RemoteServer {
    pub async fn start(
        port: u16,
        token: String,
        initial_snapshot: RemoteSnapshot,
        bins: RemoteBins,
        events: mpsc::UnboundedSender<RemoteEvent>,
    ) -> Result<Self> {
        #[cfg(target_os = "linux")]
        if !sandbox::inside() {
            anyhow::ensure!(token.is_empty(), "Isolated sharing requires device pairing");
            return sandbox::launch(port, &initial_snapshot.backend_id, events).await;
        }
        let identity = crate::orbit::tls::server_identity().map_err(anyhow::Error::msg)?;
        #[cfg(target_os = "linux")]
        let devices = std::path::PathBuf::from("/pairing");
        #[cfg(not(target_os = "linux"))]
        let devices = crate::config_dir().context("Cannot locate the bridge configuration directory")?;
        Self::start_on(([0, 0, 0, 0], port).into(), token, initial_snapshot, bins, events, identity, devices).await
    }

    async fn start_on(
        address: SocketAddr,
        token: String,
        initial_snapshot: RemoteSnapshot,
        bins: RemoteBins,
        events: mpsc::UnboundedSender<RemoteEvent>,
        (config, fingerprint): (Arc<rustls::ServerConfig>, String),
        devices_dir: std::path::PathBuf,
    ) -> Result<Self> {
        #[cfg(target_os = "linux")]
        let _desktop_lock = if address.ip().is_loopback() { None } else { Some(Arc::new(desktop_lock::acquire()?)) };
        let acceptor = tokio_rustls::TlsAcceptor::from(config);
        let id = NEXT_SERVER_ID.fetch_add(1, Ordering::Relaxed);
        let cmd_tx = RemoteSender { server_id: id, events };
        #[cfg(test)]
        let mut listener = test_loopback::Listener::bind(address).await?;
        #[cfg(not(test))]
        let listener = TcpListener::bind(address)
            .await
            .with_context(|| format!("Failed to bind remote control server on {address}"))?;
        let bind_addr = listener.local_addr()?.to_string();

        let lan_ip = if address.ip().is_loopback() {
            address.ip().to_string()
        } else {
            detect_lan_ip().unwrap_or_else(|| "127.0.0.1".to_owned())
        };
        let port = listener.local_addr()?.port();
        let lan_url = format!("https://{lan_ip}:{port}");

        let (broadcast_tx, _) = broadcast::channel::<String>(256);
        let snapshot = Arc::new(Mutex::new(initial_snapshot));
        let client_count = Arc::new(AtomicUsize::new(0));
        let label = snapshot.lock().await.host.clone();
        let hosted = Hosted {
            #[cfg(target_os = "linux")]
            _desktop_lock,
            bins: Arc::new(bins),
            pairing: Arc::new(LinkBase { url: lan_url.clone(), port, fingerprint: fingerprint.clone(), label }),
            invitations: Invitations::new().map_err(anyhow::Error::msg)?,
            devices_dir: Arc::new(devices_dir),
            ..Hosted::default()
        };
        let (shutdown_tx, mut shutdown_rx) = mpsc::channel::<()>(1);

        let b_tx = broadcast_tx.clone();
        let snap_arc = Arc::clone(&snapshot);
        let cnt_arc = Arc::clone(&client_count);
        let tok_clone = token.clone();
        let conn_limit = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let shared = hosted.clone();

        let mut revoked = devices::revocations();
        let listener_task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    _ = shutdown_rx.recv() => break,
                    () = revoked.next(&shared.devices_dir) => {
                        // Forgotten devices lose what they have open, and what they started.
                        connections.shutdown().await;
                        shared.ptys.kill_all().await;
                        shared.auth.kill_all().await;
                    }
                    _ = connections.join_next(), if !connections.is_empty() => {}
                    accept_res = listener.accept() => {
                        let Ok((stream, peer)) = accept_res else {
                            continue;
                        };
                        // Bound concurrent handlers; drop the connection when saturated so a
                        // hostile peer can't exhaust tasks/sockets (slowloris, connection flood).
                        let Ok(permit) = Arc::clone(&conn_limit).try_acquire_owned() else {
                            continue;
                        };
                        let b_tx = b_tx.clone();
                        let snap = Arc::clone(&snap_arc);
                        let cnt = Arc::clone(&cnt_arc);
                        let cmd_tx = cmd_tx.clone();
                        let tok = tok_clone.clone();
                        let acceptor = acceptor.clone();
                        let hosted = Hosted { local: peer.ip().is_loopback(), ..shared.clone() };
                        connections.spawn(async move {
                            let _permit = permit; // released when this connection ends
                            if let Ok(Ok(stream)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await {
                                let _ = handle_connection(stream, tok, snap, b_tx, cnt, cmd_tx, hosted).await;
                            }
                        });
                    }
                }
            }
            connections.shutdown().await;
        });

        Ok(Self {
            id,
            bind_addr,
            lan_url,
            port,
            fingerprint,
            client_count,
            local: Some(Box::new(ListenerState { broadcast_tx, snapshot, hosted, shutdown_tx, listener_task })),
            #[cfg(target_os = "linux")]
            sandbox: None,
        })
    }

    /// The link that invites the next device.
    pub fn pairing_link(&self) -> String {
        #[cfg(target_os = "linux")]
        if let Some(worker) = &self.sandbox {
            return worker.link.clone();
        }
        let local = self.local.as_ref().expect("local listener");
        local.hosted.pairing.link(&local.hosted.invitations.current())
    }

    /// The person here compared the codes.
    pub fn decide_pairing(&self, accept: bool) {
        if let Some(local) = &self.local {
            local.hosted.invitations.decide(accept);
        }
        #[cfg(target_os = "linux")]
        if let Some(worker) = &self.sandbox {
            worker.decide(accept);
        }
    }

    pub fn client_count(&self) -> usize {
        self.client_count.load(Ordering::Relaxed)
    }

    /// The history is the server's own (`push_history`): a snapshot of the same conversation
    /// keeps it.
    pub async fn update_snapshot(&self, mut snap: RemoteSnapshot) {
        let Some(local) = &self.local else { return };
        let mut current = local.snapshot.lock().await;
        // "live" is the conversation before its agent named it.
        if current.session_id == snap.session_id || current.session_id == "live" {
            snap.history_events = std::mem::take(&mut current.history_events);
        }
        *current = snap;
    }

    pub async fn update_queue(&self, session_id: &str, queued: Vec<String>, edit_ids: Vec<Option<String>>) {
        let Some(local) = &self.local else { return };
        let mut snap = local.snapshot.lock().await;
        if snap.session_id == session_id {
            snap.queued_prompts = queued;
            snap.queue_edit_ids = edit_ids;
            self.broadcast_json(snap.queue_event());
        }
    }

    pub async fn push_history(&self, update: Value) {
        let Some(local) = &self.local else { return };
        let mut s = local.snapshot.lock().await;
        s.history_events.push(json!({
            "ts": chrono::Utc::now().timestamp_millis(),
            "update": update
        }));
        if s.history_events.len() > 800 {
            let excess = s.history_events.len() - 800;
            s.history_events.drain(0..excess);
        }
    }

    pub fn broadcast_json(&self, mut payload: Value) {
        if let Some(rows) = payload.get_mut("sessions").and_then(Value::as_array_mut) {
            rows.retain(phone_visible);
        }
        if payload.get("session").is_some_and(|s| !phone_visible(s)) {
            return;
        }
        let Some(local) = &self.local else { return };
        // A turn that ended or an approval that opened leaves the session unread for phones.
        let unread = flow::observe(&payload);
        for event in std::iter::once(payload).chain(unread) {
            if let Ok(text) = serde_json::to_string(&event) {
                let _ = local.broadcast_tx.send(text);
            }
        }
    }

    pub async fn stop(self) {
        #[cfg(target_os = "linux")]
        if let Some(worker) = self.sandbox {
            worker.stop().await;
        }
        let Some(local) = self.local else { return };
        let _ = local.shutdown_tx.send(()).await;
        let _ = local.listener_task.await;
        local.hosted.ptys.kill_all().await;
        local.hosted.auth.kill_all().await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_connection(
    mut stream: impl BridgeStream + 'static,
    token: String,
    snapshot: Arc<Mutex<RemoteSnapshot>>,
    broadcast_tx: broadcast::Sender<String>,
    client_count: Arc<AtomicUsize>,
    cmd_tx: RemoteSender,
    hosted: Hosted,
) -> Result<()> {
    // Bound the handshake phase so a slow/stalled client can't hold the connection (and its
    // semaphore permit) open indefinitely.
    let Ok(read_res) = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_http_request(&mut stream)).await
    else {
        return Ok(());
    };
    let Some((method, target, headers)) = read_res? else {
        return Ok(());
    };

    let (path, query) = split_path_query(&target);

    // CORS preflight
    if method == "OPTIONS" {
        write_http_response(&mut stream, "204 No Content", "text/plain", "").await?;
        return Ok(());
    }

    // Public health endpoint (matches agy-pocket bridge). Kept reachable without a token so a
    // paired client can probe reachability / version / whether auth is on — but sensitive
    // details (absolute workspace path, hostname, backend) are only revealed to an authorized
    // caller, so an unauthenticated LAN scanner learns nothing about what's open.
    if path == "/health" {
        let s = snapshot.lock().await.clone();
        let agy = s.has(crate::orbit::backend::BackendKind::Agy).unwrap_or(true);
        let authed = is_authorized(&token, &hosted.devices_dir, &headers, query);
        let body = json!({
            "ok": true,
            "name": "agytui-remote",
            "version": env!("CARGO_PKG_VERSION"),
            "peerCompat": crate::PEER_COMPAT,
            "host": if authed { s.host } else { String::new() },
            "platform": if cfg!(target_os = "windows") { "win32" } else { std::env::consts::OS },
            "arch": std::env::consts::ARCH,
            "agyBin": "agytui",
            "agyAvailable": agy,
            "acpRunning": s.acp_running,
            "promptQueue": true,
            "backend": if authed { s.backend_name } else { String::new() },
            "workspaceRoot": if authed { s.cwd } else { String::new() },
            "authRequired": true,
            "sessionCount": 1
        })
        .to_string();
        write_http_response(&mut stream, "200 OK", "application/json", &body).await?;
        return Ok(());
    }

    // The one door open without a device token: the current invitation, which still has to be
    // confirmed here before it is worth anything.
    if path == "/pair" {
        let invite = pty::parse_query(query).get("invite").cloned().unwrap_or_default();
        let key = headers.get("sec-websocket-key");
        if let Some(key) = key.filter(|_| !headers.contains_key("origin") && hosted.invitations.accepts(&invite)) {
            accept_upgrade(&mut stream, key).await?;
            let link = |invite: &str| hosted.pairing.link(invite);
            return pair::host(stream, &hosted.invitations, &hosted.devices_dir, &link, &cmd_tx).await;
        }
        write_http_response(&mut stream, "401 Unauthorized", "application/json", r#"{"error":"This invitation is no longer valid"}"#).await?;
        return Ok(());
    }

    // Bearer / ?token= auth
    if !is_authorized(&token, &hosted.devices_dir, &headers, query) {
        write_http_response(
            &mut stream,
            "401 Unauthorized",
            "application/json",
            r#"{"error":"Unauthorized: invalid or missing bridge token"}"#,
        )
        .await?;
        return Ok(());
    }

    // Reject any WebSocket upgrade that carries a browser `Origin` header. The only legitimate
    // clients (the Orbit phone app and Acrux's own Rust client) are native and send no Origin;
    // a cross-site script driving `new WebSocket(...)` always does. This blocks drive-by
    // CSWSH independently of the token (defense in depth).
    if (path == "/ws" || path == "/ws/tui") && headers.contains_key("origin") {
        write_http_response(
            &mut stream,
            "403 Forbidden",
            "application/json",
            r#"{"error":"Forbidden: cross-origin WebSocket connections are not allowed"}"#,
        )
        .await?;
        return Ok(());
    }

    // Like the bridge's `isLocalRequest`: a loopback peer that also asked for a loopback host.
    let hosted = Hosted { local: hosted.local && is_loopback_host(headers.get("host")), ..hosted };

    // WebSocket upgrades on /ws (structured ACP/bridge) and /ws/tui (persistent PTYs)
    let is_upgrade = headers
        .get("upgrade")
        .map(|v| v.eq_ignore_ascii_case("websocket"))
        .unwrap_or(false);
    if is_upgrade
        && (path == "/ws" || path == "/ws/tui")
        && let Some(ws_key) = headers.get("sec-websocket-key")
    {
        accept_upgrade(&mut stream, ws_key).await?;
        if path == "/ws/tui" {
            run_tui_ws_session(stream, query, snapshot, hosted).await?;
        } else {
            run_ws_session(stream, snapshot, broadcast_tx, client_count, cmd_tx, hosted).await?;
        }
        return Ok(());
    }

    // REST API endpoints used by agy-pocket
    if path == "/api/sessions" {
        let s = snapshot.lock().await.clone();
        let body = json!({ "sessions": phone_rows(&s) }).to_string();
        write_http_response(&mut stream, "200 OK", "application/json", &body).await?;
        return Ok(());
    }

    if path == "/api/file" {
        let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
        return files::serve(&mut stream, &pty::parse_query(query), &workspace).await;
    }

    if path == "/api/workspaces" {
        let s = snapshot.lock().await.clone();
        let mut dirs = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&s.cwd) {
            for e in rd.flatten().take(60) {
                if e.path().is_dir() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if !name.starts_with('.') {
                        dirs.push(json!({
                            "name": name,
                            "path": e.path().to_string_lossy()
                        }));
                    }
                }
            }
        }
        let body = json!({ "root": s.cwd, "dirs": dirs }).to_string();
        write_http_response(&mut stream, "200 OK", "application/json", &body).await?;
        return Ok(());
    }

    write_http_response(
        &mut stream,
        "200 OK",
        "text/plain; charset=utf-8",
        "agytui remote control server is running. Connect from agy-pocket (PC target).",
    )
    .await?;
    Ok(())
}

async fn accept_upgrade(stream: &mut impl BridgeStream, key: &str) -> Result<()> {
    let accept = compute_ws_accept(key);
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await?;
    Ok(())
}

async fn run_ws_session(
    mut stream: impl BridgeStream,
    snapshot: Arc<Mutex<RemoteSnapshot>>,
    broadcast_tx: broadcast::Sender<String>,
    client_count: Arc<AtomicUsize>,
    cmd_tx: RemoteSender,
    hosted: Hosted,
) -> Result<()> {
    let Hosted { bins, versions: version_cache, auth, git, pairing, invitations, local, rc, .. } = hosted;
    let count = client_count.fetch_add(1, Ordering::Relaxed) + 1;
    cmd_tx.send(RemoteCommand::ClientCountChanged(count));

    // Send bridge:hello (matches agy-pocket bridge/server.mjs)
    let initial_limits = {
        let s = snapshot.lock().await.clone();
        let mut hello = json!({
            "type": "bridge:hello",
            "filenameColors": crate::filename_colors::snapshot(),
            "peerCompat": crate::PEER_COMPAT,
            "host": s.host,
            "platform": if cfg!(target_os = "windows") { "win32" } else { std::env::consts::OS },
            "agyAvailable": true,
            "acpRunning": s.acp_running,
            "workspaceRoot": s.cwd,
            "sessions": phone_rows(&s),
            "pendingPermissions": s.pending_permissions,
            // Session flow (`remote/flow.rs`); the PC's Autoresume is its own and a phone can't set it.
            "features": flow::FEATURES.iter().copied().chain(["images", "tasks", "forge"]).chain(speech::features()).collect::<Vec<_>>(),
            "flowPaused": s.paused,
            "flowAutoresume": flow::autoresume(),
            // Prompts sent during a turn queue (and can be edited) here; shells are keyed by
            // `shellId` in `remote/pty.rs`, so a phone may open as many as it likes.
            "promptQueue": true,
            "multipleShells": cfg!(not(target_os = "android"))
        });
        // Lets the phone offer Bash beside another default shell (`server.mjs` sends '' on Windows).
        #[cfg(all(not(windows), not(target_os = "android")))]
        if let Some((program, _)) = crate::ui::terminal::pty::Shell::Default.program() {
            hello["shell"] = json!(crate::ui::terminal::pty::shell_short_name(&program));
        }
        // `agyAvailable` and its siblings, as Orbit's bridge names them.
        for (kind, on) in &s.available {
            hello[format!("{}Available", kind.short_label())] = json!(on);
        }
        let _ = write_ws_text(&mut stream, &hello.to_string()).await;
        s.limits
    };

    let mut rx = broadcast_tx.subscribe();
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (direct_tx, mut direct_rx) = mpsc::unbounded_channel::<String>();

    // Push initial usage limits and cached/probed version info on connect (matches server.mjs).
    let _ = direct_tx.send(
        json!({ "type": "usage:limits", "limits": diagnostics::limits_to_bridge_json(&initial_limits) }).to_string(),
    );
    {
        let tx = direct_tx.clone();
        let bins = Arc::clone(&bins);
        let cache = version_cache.clone();
        tokio::spawn(async move {
            let version_info = diagnostics::collect_version_info(&bins, false, &cache).await;
            let _ = tx.send(json!({ "type": "bridge:versions", "versionInfo": version_info }).to_string());
        });
    }

    {
        let tx = direct_tx.clone();
        let bins = Arc::clone(&bins);
        let auth = auth.clone();
        tokio::spawn(async move {
            let auth_status = auth.refresh_status(&bins).await;
            let _ = tx.send(json!({ "type": "auth:status", "authStatus": auth_status }).to_string());
        });
    }

    {
        let tx = direct_tx.clone();
        tokio::spawn(async move {
            let ollama = crate::orbit::config::AppConfig::load().ollama_url;
            let _ = tx.send(setup::local_status(&ollama).await.to_string());
        });
    }

    // This device's own view of Claude Remote Control, sent again whenever it changes.
    let rc_client = rc.client(local);
    let rc_updates = rc_client.forward(direct_tx.clone());

    let write = async move {
        loop {
            tokio::select! {
                Some(msg) = direct_rx.recv() => {
                    if write_ws_text(&mut writer, &msg).await.is_err() {
                        break;
                    }
                }
                res = rx.recv() => {
                    match res {
                        Ok(msg) => {
                            if write_ws_text(&mut writer, &msg).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    };

    let mut speech = speech::Speech::new({
        let tx = direct_tx.clone();
        move |event| {
            let _ = tx.send(event.to_string());
        }
    });

    let read = async {
        while let Ok(Some(frame)) = read_ws_frame(&mut reader).await {
            match frame {
                WsFrame::Text(txt) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&txt) {
                        if speech.handle(&msg) {
                            continue;
                        }
                        let req_id = msg.get("reqId").cloned();
                        let msg_type = msg.get("type").and_then(Value::as_str).unwrap_or_default();
                        let reply = |mut payload: Value| {
                            if let (Some(rid), Some(obj)) = (&req_id, payload.as_object_mut()) {
                                obj.insert("reqId".to_string(), rid.clone());
                            }
                            let _ = direct_tx.send(payload.to_string());
                        };

                        match msg_type {
                            "session:prompt" => {
                                if let Some(text) = msg.get("text").and_then(Value::as_str) {
                                    let target = match msg["sessionId"].as_str().filter(|id| !id.is_empty()) {
                                        Some(id) => id.to_owned(),
                                        None => snapshot.lock().await.session_id.clone(),
                                    };
                                    if let Some(event) = flow::set_unread(&target, false) {
                                        let _ = broadcast_tx.send(event.to_string());
                                    }
                                    cmd_tx.send(RemoteCommand::Prompt {
                                        text: text.to_string(),
                                        auto_title: msg.get("autoTitle").and_then(Value::as_bool),
                                        overlay: msg["runtimeNote"].as_bool().map(|enabled| (
                                            enabled, msg["customInstructions"].as_str().unwrap_or_default().to_owned(),
                                        )),
                                        title_prompt: msg
                                            .get("titlePrompt")
                                            .and_then(Value::as_str)
                                            .map(ToString::to_string),
                                    });
                                    reply(json!({ "type": "session:prompt_result", "result": { "ok": true } }));
                                }
                            }
                            "session:edit_queued" => {
                                let error = if let (Some(session_id), Some(id), Some(text)) =
                                    (msg["sessionId"].as_str(), msg["queueId"].as_str(), msg["text"].as_str())
                                {
                                    let (result, rx) = oneshot::channel();
                                    cmd_tx.send(RemoteCommand::EditQueued {
                                        session_id: session_id.into(), id: id.into(), text: text.into(), result,
                                    });
                                    rx.await.unwrap_or(Err("Couldn't save queued message")).err()
                                } else {
                                    Some("Invalid queued message edit")
                                };
                                reply(json!({ "type": "session:edit_queued_result", "error": error }));
                            }
                            "session:new" => {
                                let field = |key: &str| msg[key].as_str().unwrap_or_default().to_owned();
                                let cwd = msg.get("cwd").and_then(Value::as_str).map(ToString::to_string);
                                let backend = msg["backend"].as_str().and_then(crate::orbit::backend::BackendKind::parse);
                                let before = snapshot.lock().await.clone();
                                if let Some(kind) = backend.filter(|kind| before.has(*kind) == Some(false)) {
                                    reply(json!({ "type": "bridge:error", "message": format!("{} is unavailable here", kind.label()) }));
                                } else {
                                    cmd_tx.send(RemoteCommand::NewSession {
                                        cwd, backend, mode: field("mode"), model: field("model"), effort: field("effort"),
                                    });
                                    // Answer once the new conversation has its id (or give up and say what's there).
                                    let snapshot = Arc::clone(&snapshot);
                                    let tx = direct_tx.clone();
                                    let rid = req_id.clone();
                                    tokio::spawn(async move {
                                        let wanted = backend.map_or(before.backend_id.as_str(), |kind| kind.short_label());
                                        for _ in 0..100 {
                                            tokio::time::sleep(Duration::from_millis(100)).await;
                                            let s = snapshot.lock().await;
                                            if s.backend_id == wanted && s.session_id != before.session_id && s.session_id != "live" {
                                                break;
                                            }
                                        }
                                        let current = snapshot.lock().await;
                                        let mut payload = if current.backend_id == wanted && current.session_id != before.session_id && current.session_id != "live" {
                                            json!({ "type": "session:created", "session": session_json(&current) })
                                        } else {
                                            json!({ "type": "bridge:error", "message": "The requested session did not open in time" })
                                        };
                                        if let Some(rid) = rid {
                                            payload["reqId"] = rid;
                                        }
                                        let _ = tx.send(payload.to_string());
                                    });
                                }
                            }
                            "session:cancel" => {
                                cmd_tx.send(RemoteCommand::Cancel);
                                reply(json!({ "type": "session:cancelled" }));
                            }
                            "session:set_mode" => {
                                if let Some(mode_id) = msg.get("modeId").and_then(Value::as_str) {
                                    cmd_tx.send(RemoteCommand::SetMode {
                                        mode_id: mode_id.to_string(),
                                    });
                                    reply(json!({ "type": "session:mode_updated", "modeId": mode_id }));
                                }
                            }
                            "session:set_model" => {
                                if let Some(model_id) = msg.get("modelId").and_then(Value::as_str) {
                                    cmd_tx.send(RemoteCommand::SetModel {
                                        model_id: model_id.to_string(),
                                    });
                                    reply(json!({ "type": "session:model_updated", "modelId": model_id }));
                                }
                            }
                            "session:set_effort" => {
                                let effort = msg.get("effort").and_then(Value::as_str).unwrap_or_default();
                                cmd_tx.send(RemoteCommand::SetEffort { effort: effort.to_owned() });
                                reply(json!({ "type": "session:effort_updated", "effort": effort }));
                            }
                            "session:rename" => {
                                let session_id = msg.get("sessionId").and_then(Value::as_str).unwrap_or_default().to_owned();
                                let title = msg.get("title").and_then(Value::as_str).unwrap_or_default().to_owned();
                                let (result, rx) = oneshot::channel();
                                cmd_tx.send(RemoteCommand::RenameSession { session_id, title, result });
                                match tokio::time::timeout(Duration::from_secs(5), rx).await {
                                    Ok(Ok(Ok(session))) => reply(json!({ "type": "session:renamed", "session": session })),
                                    Ok(Ok(Err(message))) => reply(json!({ "type": "bridge:error", "message": message })),
                                    _ => reply(json!({ "type": "bridge:error", "message": "Session rename timed out" })),
                                }
                            }
                            "session:pin" => {
                                let session_id = msg.get("sessionId").and_then(Value::as_str).unwrap_or_default().to_owned();
                                let pinned = msg.get("pinned").and_then(Value::as_bool).unwrap_or(false);
                                let (result, rx) = oneshot::channel();
                                cmd_tx.send(RemoteCommand::PinSession { session_id, pinned, result });
                                match tokio::time::timeout(Duration::from_secs(5), rx).await {
                                    Ok(Ok(Ok(session))) => reply(json!({ "type": "session:pinned", "session": session })),
                                    Ok(Ok(Err(message))) => reply(json!({ "type": "bridge:error", "message": message })),
                                    _ => reply(json!({ "type": "bridge:error", "message": "Session pin timed out" })),
                                }
                            }
                            "session:delete" => {
                                let ids: Vec<String> = if let Some(arr) = msg.get("sessionIds").and_then(Value::as_array) {
                                    arr.iter()
                                        .filter_map(|v| v.as_str().map(str::to_owned).or_else(|| Some(v.to_string())))
                                        .filter(|s| !s.is_empty())
                                        .collect()
                                } else {
                                    msg.get("sessionId")
                                        .and_then(Value::as_str)
                                        .filter(|s| !s.is_empty())
                                        .map(|s| vec![s.to_owned()])
                                        .unwrap_or_default()
                                };
                                let (result, rx) = oneshot::channel();
                                cmd_tx.send(RemoteCommand::DeleteSessions { session_ids: ids.clone(), result });
                                match tokio::time::timeout(Duration::from_secs(5), rx).await {
                                    Ok(Ok(Ok(deleted))) => reply(json!({ "type": "session:deleted", "sessionIds": deleted })),
                                    Ok(Ok(Err(message))) => reply(json!({ "type": "bridge:error", "message": message })),
                                    _ => reply(json!({ "type": "bridge:error", "message": "Session delete timed out" })),
                                }
                            }
                            "session:set_cwd" => {
                                let raw_cwd = msg.get("cwd").and_then(Value::as_str).unwrap_or_default();
                                let base = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let resolved = files::resolve_dir(raw_cwd, &base);
                                if !resolved.is_dir() {
                                    reply(json!({ "type": "bridge:error", "message": format!("Directory not found: {raw_cwd}") }));
                                } else {
                                    let session_id = msg.get("sessionId").and_then(Value::as_str).map(ToString::to_string);
                                    let create_new = msg.get("createNew").and_then(Value::as_bool).unwrap_or(false);
                                    let (result, rx) = oneshot::channel();
                                    cmd_tx.send(RemoteCommand::SetCwd {
                                        session_id,
                                        cwd: resolved.to_string_lossy().into_owned(),
                                        create_new,
                                        result,
                                    });
                                    match tokio::time::timeout(Duration::from_secs(10), rx).await {
                                        Ok(Ok(Ok((session, cwd)))) => reply(json!({ "type": "session:cwd_updated", "session": session, "cwd": cwd })),
                                        Ok(Ok(Err(message))) => reply(json!({ "type": "bridge:error", "message": message })),
                                        _ => reply(json!({ "type": "bridge:error", "message": "Changing directory timed out" })),
                                    }
                                }
                            }
                            "logs:read" => {
                                let cached = version_cache.cached().await;
                                reply(diagnostics::read_logs(cached.as_ref()));
                            }
                            "logs:set_terminal" => {
                                let enabled = msg.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                                reply(diagnostics::set_terminal_log(enabled));
                            }
                            "usage:refresh" => {
                                let (result, rx) = oneshot::channel();
                                cmd_tx.send(RemoteCommand::RefreshUsage { result });
                                let limits_snap = match tokio::time::timeout(Duration::from_secs(12), rx).await {
                                    Ok(Ok(snap)) => snap,
                                    _ => snapshot.lock().await.limits.clone(),
                                };
                                let limits = diagnostics::limits_to_bridge_json(&limits_snap);
                                let event = json!({ "type": "usage:limits", "limits": limits });
                                let _ = broadcast_tx.send(event.to_string());
                                reply(event);
                            }
                            "versions:refresh" => {
                                let version_info = diagnostics::collect_version_info(&bins, true, &version_cache).await;
                                let event = json!({ "type": "bridge:versions", "versionInfo": version_info });
                                let _ = broadcast_tx.send(event.to_string());
                                reply(event);
                            }
                            "cmd:exec" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let msg_owned = msg.clone();
                                let bins = Arc::clone(&bins);
                                let tx = direct_tx.clone();
                                let rid = req_id.clone();
                                tokio::spawn(async move {
                                    let mut payload = pty::run_captured_command(&msg_owned, &workspace, &bins).await;
                                    if let (Some(rid), Some(obj)) = (rid, payload.as_object_mut()) {
                                        obj.insert("reqId".to_owned(), rid);
                                    }
                                    let _ = tx.send(payload.to_string());
                                });
                            }
                            "auth:status" => {
                                reply(json!({ "type": "auth:status", "authStatus": auth.status() }));
                            }
                            "auth:start" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let backend = msg["backend"].as_str().unwrap_or_default();
                                let mode = msg["mode"].as_str().unwrap_or_default();
                                reply(auth.start(backend, mode, &workspace, Arc::clone(&bins), broadcast_tx.clone()).await);
                            }
                            "auth:input" => {
                                let backend = msg["backend"].as_str().unwrap_or_default();
                                let text = msg["text"].as_str().unwrap_or_default().to_owned();
                                reply(auth.send_input(backend, text).await
                                    .unwrap_or_else(|message| json!({ "type": "bridge:error", "message": message })));
                            }
                            "auth:cancel" => {
                                reply(auth.cancel(msg["backend"].as_str().unwrap_or_default()).await);
                            }
                            kind if sync::is_sync_or_cloud(kind) => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let msg = msg.clone();
                                let rid = req_id.clone();
                                let tx = direct_tx.clone();
                                let everyone = broadcast_tx.clone();
                                let host = cmd_tx.clone();
                                // Reading saved conversations needs no Git, so it doesn't queue.
                                let git = (!matches!(kind, "cloud:list" | "cloud:load")).then(|| Arc::clone(&git));
                                tokio::spawn(async move {
                                    let _guard = match &git {
                                        Some(git) => Some(git.lock().await),
                                        None => None,
                                    };
                                    let done = tokio::task::spawn_blocking(move || sync::handle_blocking(&msg, &workspace))
                                        .await
                                        .unwrap_or_else(|err| Err(err.to_string()));
                                    let mut payload = match done {
                                        Ok(done) => {
                                            if done.reply["type"] == "sync:configured" {
                                                host.send(RemoteCommand::ReloadConfig);
                                            }
                                            if let Some(event) = done.broadcast {
                                                let _ = everyone.send(event.to_string());
                                            }
                                            done.reply
                                        }
                                        Err(message) => json!({ "type": "bridge:error", "message": message }),
                                    };
                                    if let (Some(rid), Some(obj)) = (rid, payload.as_object_mut()) {
                                        obj.insert("reqId".to_owned(), rid);
                                    }
                                    let _ = tx.send(payload.to_string());
                                });
                            }
                            kind if kind.starts_with("setup:") => {
                                reply(setup::start(&msg, Arc::clone(&bins), version_cache.clone(), broadcast_tx.clone()));
                            }
                            "bridge:pairing_info" => {
                                reply(if local {
                                    let info = setup::pairing_info(&pairing.url, pairing.port, &pairing.fingerprint, &pairing.label, &pairing.link(&invitations.current()));
                                    json!({ "type": "bridge:pairing_info", "pairing": info })
                                } else {
                                    json!({ "type": "bridge:error", "message": "Pairing details are available on the host device." })
                                });
                            }
                            "bridge:enable_lan" => {
                                // Only Termux's bridge can do this; sharing from Acrux is already on the LAN.
                                reply(json!({ "type": "bridge:error", "message": "LAN hosting can only be enabled from the local Android Termux connection." }));
                            }
                            "claude:rc_status" => reply(rc_client.status()),
                            "claude:rc_start" => {
                                let workspace = snapshot.lock().await.cwd.clone();
                                let cwd = msg["cwd"].as_str().filter(|s| !s.is_empty()).unwrap_or(&workspace);
                                reply(rc_client.start(std::path::PathBuf::from(cwd)).await);
                            }
                            "claude:rc_stop" => reply(rc_client.stop().await),
                            "permission:respond" => {
                                let rpc_id = msg.get("rpcId").cloned().unwrap_or(Value::Null);
                                let option_id = msg
                                    .get("optionId")
                                    .and_then(Value::as_str)
                                    .map(ToString::to_string);
                                let cancelled = msg
                                    .get("cancelled")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                let answers = msg.get("answers").and_then(Value::as_object).and_then(|map| {
                                    map.iter()
                                        .map(|(q, a)| Some((q.clone(), vec![a.as_str()?.to_string()])))
                                        .collect::<Option<_>>()
                                });
                                if msg.get("answers").is_some() && answers.is_none() {
                                    reply(json!({ "type": "permission:ack", "ok": false }));
                                    continue;
                                }
                                let (result, rx) = oneshot::channel();
                                cmd_tx.send(RemoteCommand::PermissionRespond {
                                    result,
                                    answers,
                                    rpc_id,
                                    option_id,
                                    cancelled,
                                });
                                let ok = rx.await.unwrap_or(false);
                                reply(json!({ "type": "permission:ack", "ok": ok }));
                            }
                            kind if config_repo::is_config_host(kind) => {
                                let msg = msg.clone();
                                let done = tokio::task::spawn_blocking(move || config_repo::handle(&msg)).await;
                                reply(done.unwrap_or_else(|e| json!({ "type": "bridge:error", "message": e.to_string() })));
                            }
                            "usage:analytics" => {
                                let report = tokio::task::spawn_blocking(analytics::reply).await;
                                reply(report.unwrap_or_else(|e| json!({ "type": "bridge:error", "message": e.to_string() })));
                            }
                            "editor:config" => reply(editor_info::config()),
                            "file:baseline" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let msg = msg.clone();
                                let found = tokio::task::spawn_blocking(move || editor_info::baseline(&msg, &workspace)).await;
                                reply(found.unwrap_or_else(|e| json!({ "type": "bridge:error", "message": e.to_string() })));
                            }
                            "file:compare" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let cwd = files::resolve_dir(msg["cwd"].as_str().unwrap_or_default(), &workspace);
                                let input = msg.clone();
                                let out = tokio::task::spawn_blocking(move || crate::orbit::git::compare_files(&input, &cwd)).await;
                                reply(out.unwrap_or_else(|e| Err(e.to_string())).unwrap_or_else(|e| json!({"type":"bridge:error","message":e})));
                            }
                            "git:log" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let cwd = files::resolve_dir(msg["cwd"].as_str().unwrap_or_default(), &workspace);
                                let limit = msg["limit"].as_u64().unwrap_or(250) as usize;
                                let out = tokio::task::spawn_blocking(move || crate::orbit::git::repo_log(&cwd, limit)).await;
                                reply(out.unwrap_or_else(|e| json!({ "type": "bridge:error", "message": e.to_string() })));
                            }
                            "git:commit_files" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let cwd = files::resolve_dir(msg["cwd"].as_str().unwrap_or_default(), &workspace);
                                let hash = msg["hash"].as_str().unwrap_or_default().to_owned();
                                let out = tokio::task::spawn_blocking(move || crate::orbit::git::commit_files(&cwd, &hash)).await;
                                reply(out.unwrap_or_else(|e| json!({ "type": "bridge:error", "message": e.to_string() })));
                            }
                            "git:file_diff" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let cwd = files::resolve_dir(msg["cwd"].as_str().unwrap_or_default(), &workspace);
                                let hash = msg["hash"].as_str().unwrap_or_default().to_owned();
                                let path = msg["path"].as_str().unwrap_or_default().to_owned();
                                let old_path = msg["oldPath"].as_str().map(str::to_owned);
                                let out = tokio::task::spawn_blocking(move || {
                                    crate::orbit::git::commit_file_diff(&cwd, &hash, &path, old_path.as_deref())
                                })
                                .await;
                                reply(out.unwrap_or_else(|e| json!({ "type": "bridge:error", "message": e.to_string() })));
                            }
                            // Beside the loop: a page asks for several things at once, and the server may be slow.
                            "forge:repo" | "forge:call" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let (msg, direct_tx) = (msg.clone(), direct_tx.clone());
                                tokio::task::spawn_blocking(move || {
                                    let mut answer = crate::orbit::forge::answer(&msg, &workspace);
                                    if let Some(id) = msg.get("reqId") {
                                        answer["reqId"] = id.clone();
                                    }
                                    let _ = direct_tx.send(answer.to_string());
                                });
                            }
                            "git:sync" | "git:checkout" => {
                                let sync = msg["type"] == "git:sync";
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let cwd = files::resolve_dir(msg["cwd"].as_str().unwrap_or_default(), &workspace);
                                let hash = msg["hash"].as_str().unwrap_or_default().to_owned();
                                let branch = msg["branch"].as_str().map(str::to_owned);
                                let out = tokio::task::spawn_blocking(move || {
                                    if sync { crate::orbit::git::sync_origin(&cwd) } else { crate::orbit::git::checkout(&cwd, &hash, branch.as_deref()) }
                                })
                                .await;
                                reply(out.unwrap_or_else(|e| json!({ "type": "bridge:error", "message": e.to_string() })));
                            }
                            kind if FlowAction::parse(kind).is_some() => {
                                let Some(action) = FlowAction::parse(kind) else { continue };
                                let session_id = msg["sessionId"].as_str().unwrap_or_default().to_owned();
                                let (result, rx) = oneshot::channel();
                                cmd_tx.send(RemoteCommand::Flow { action, session_id: session_id.clone(), result });
                                // A rollover answers when its handoff turn starts; its end comes as another `flow:result`.
                                let outcome = match tokio::time::timeout(Duration::from_secs(20), rx).await {
                                    Ok(Ok(outcome)) => outcome,
                                    _ => FlowOutcome::refused("Acrux didn't answer in time", false),
                                };
                                reply(flow::result_json(action, &session_id, &outcome));
                                if matches!(action, FlowAction::Pause | FlowAction::Unpause) && outcome.ok {
                                    let _ = broadcast_tx.send(flow::state_json(outcome.paused, flow::autoresume()).to_string());
                                }
                            }
                            // The phone's Autoresume never replaces the PC user's own setting: it is told what the PC has.
                            "flow:options" => {
                                let paused = snapshot.lock().await.paused;
                                reply(flow::state_json(paused, flow::autoresume()));
                            }
                            "session:seen" => {
                                if let Some(event) = flow::set_unread(msg["sessionId"].as_str().unwrap_or_default(), false) {
                                    let _ = broadcast_tx.send(event.to_string());
                                }
                            }
                            "skills:list" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                reply(skills_list::reply(&msg, &workspace));
                            }
                            "tasks:list" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                reply(tasks_list::reply(&msg, &workspace));
                            }
                            "image:read" | "image:upload" => {
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                let msg = msg.clone();
                                let done = tokio::task::spawn_blocking(move || images::reply(&msg, &workspace)).await;
                                reply(done.unwrap_or_else(|e| json!({ "type": "bridge:error", "message": e.to_string() })));
                            }
                            "session:history" => {
                                let s = snapshot.lock().await.clone();
                                reply(json!({
                                    "type": "session:history",
                                    "sessionId": s.session_id,
                                    "events": s.history_events
                                }));
                                reply(s.queue_event());
                            }
                            other => {
                                // Files: the bridge's `file:*` and `fs:*` messages.
                                let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
                                if let Some(result) = files::handle(&msg, &workspace) {
                                    reply(result.unwrap_or_else(|message| json!({ "type": "bridge:error", "message": message })));
                                } else if let Some(answer) = unhandled::answer(other) {
                                    reply(answer);
                                }
                            }
                        }
                    }
                }
                WsFrame::Close => break,
                WsFrame::Ping(_) | WsFrame::Pong => {}
            }
        }
    };

    tokio::select! {
        () = write => {}
        () = read => {}
    }
    rc_updates.abort();
    let remaining = client_count.fetch_sub(1, Ordering::Relaxed).saturating_sub(1);
    cmd_tx.send(RemoteCommand::ClientCountChanged(remaining));
    Ok(())
}

/// Hosts the `/ws/tui` persistent PTY WebSocket (shells, editors, agent TUIs), matching
/// `wssTui` in `agy-pocket/bridge/server.mjs`.
async fn run_tui_ws_session(
    mut stream: impl BridgeStream,
    query: &str,
    snapshot: Arc<Mutex<RemoteSnapshot>>,
    hosted: Hosted,
) -> Result<()> {
    use base64::Engine as _;

    let Hosted { bins, ptys: pty_registry, .. } = hosted;

    let workspace = std::path::PathBuf::from(snapshot.lock().await.cwd.clone());
    let req = match TuiRequest::from_query(query, &workspace) {
        Ok(req) => req,
        Err(reason) => {
            let err_msg = json!({
                "type": "tui:output",
                "data": base64::engine::general_purpose::STANDARD.encode(format!("\r\n[Naron] {reason}\r\n")),
            });
            let _ = write_ws_text(&mut stream, &err_msg.to_string()).await;
            return Ok(());
        }
    };

    let (session, reattached) = match pty_registry.attach(&req, &bins).await {
        Ok(pair) => pair,
        Err(reason) => {
            let err_msg = json!({
                "type": "tui:output",
                "data": base64::engine::general_purpose::STANDARD.encode(format!("\r\n[Naron] Could not start PTY: {reason}\r\n")),
            });
            let _ = write_ws_text(&mut stream, &err_msg.to_string()).await;
            return Ok(());
        }
    };

    let mut rx = session.subscribe();
    let _ = write_ws_text(&mut stream, &session.meta_event(reattached).to_string()).await;
    if reattached && let Some(replay) = session.replay_event() {
        let _ = write_ws_text(&mut stream, &replay.to_string()).await;
    }
    session.resize(req.cols, req.rows);

    let (mut reader, mut writer) = tokio::io::split(stream);
    let key = req.key.clone();
    let session_in = Arc::clone(&session);
    let registry_in = pty_registry.clone();

    let write = async move {
        loop {
            match rx.recv().await {
                Ok(msg) => {
                    if write_ws_text(&mut writer, &msg).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    };

    let read = async move {
        while let Ok(Some(frame)) = read_ws_frame(&mut reader).await {
            match frame {
                WsFrame::Text(txt) => {
                    let Ok(msg) = serde_json::from_str::<Value>(&txt) else { continue };
                    match msg.get("type").and_then(Value::as_str).unwrap_or_default() {
                        "input" => {
                            if let Some(data) = msg.get("data").and_then(Value::as_str) {
                                session_in.write_input(data);
                            }
                        }
                        "resize" => {
                            let cols = msg.get("cols").and_then(Value::as_u64).unwrap_or(80) as u16;
                            let rows = msg.get("rows").and_then(Value::as_u64).unwrap_or(28) as u16;
                            session_in.resize(cols, rows);
                        }
                        "kill" => {
                            registry_in.kill_key(&key, &session_in).await;
                            break;
                        }
                        _ => {}
                    }
                }
                WsFrame::Close => break,
                WsFrame::Ping(_) | WsFrame::Pong => {}
            }
        }
    };

    tokio::select! {
        () = write => {}
        () = read => {}
    }
    pty_registry.detach(req.key, session).await;
    Ok(())
}

fn phone_visible(row: &Value) -> bool {
    let backend = row["backend"].as_str().unwrap_or("agy");
    let id = row["id"].as_str().unwrap_or_default();
    acrux_core::visible(&format!("{backend}:{id}"), "naron")
}

fn phone_rows(s: &RemoteSnapshot) -> Vec<Value> {
    let row = session_json(s);
    if phone_visible(&row) { vec![row] } else { Vec::new() }
}

pub(crate) fn session_json(s: &RemoteSnapshot) -> Value {
    let backend = if s.backend_id.is_empty() { "agy" } else { s.backend_id.as_str() };
    json!({
        "id": s.session_id,
        "title": s.session_title,
        "cwd": s.cwd,
        "backend": backend,
        "mode": s.mode_id,
        "availableModes": s.available_modes,
        "model": s.model_id,
        "availableModels": s.available_models,
        "effort": s.effort,
        "updatedAt": chrono::Utc::now().timestamp_millis(),
        "eventCount": s.history_events.len(),
        "unread": flow::is_unread(&s.session_id),
        "pinned": s.session_pinned
    })
}

fn split_path_query(target: &str) -> (&str, &str) {
    match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    }
}

/// Constant-time string compare, so matching a token can't be timed byte by byte.
fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// A linked device's own token, or the one given on the command line.
fn is_authorized(token: &str, devices_dir: &std::path::Path, headers: &HashMap<String, String>, query: &str) -> bool {
    let valid = |presented: &str| {
        (!token.is_empty() && ct_eq(presented, token)) || devices::knows(devices_dir, presented)
    };
    if let Some(auth) = headers.get("authorization")
        && let Some(presented) = auth.trim().strip_prefix("Bearer ")
        && valid(presented.trim())
    {
        return true;
    }
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == "token"
            && valid(v)
        {
            return true;
        }
    }
    false
}

fn is_loopback_host(host: Option<&String>) -> bool {
    let Some(host) = host else { return false };
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|local| name.eq_ignore_ascii_case(local))
}

async fn read_http_request(
    stream: &mut impl BridgeStream,
) -> Result<Option<(String, String, HashMap<String, String>)>> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16384 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.split("\r\n");
    let Some(first) = lines.next() else {
        return Ok(None);
    };
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Ok(Some((method, target, headers)))
}

async fn write_http_response(
    stream: &mut impl BridgeStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> Result<()> {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Authorization, Content-Type\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await?;
    Ok(())
}

enum WsFrame {
    Text(String),
    Ping(Vec<u8>),
    Pong,
    Close,
}

async fn read_ws_frame<R: tokio::io::AsyncRead + Unpin>(reader: &mut R) -> Result<Option<WsFrame>> {
    let mut hdr = [0u8; 2];
    if reader.read_exact(&mut hdr).await.is_err() {
        return Ok(None);
    }
    let opcode = hdr[0] & 0x0F;
    let masked = (hdr[1] & 0x80) != 0;
    let mut len = (hdr[1] & 0x7F) as u64;
    if len == 126 {
        let mut ext = [0u8; 2];
        reader.read_exact(&mut ext).await?;
        len = u16::from_be_bytes(ext) as u64;
    } else if len == 127 {
        let mut ext = [0u8; 8];
        reader.read_exact(&mut ext).await?;
        len = u64::from_be_bytes(ext);
    }
    // Holds an image of `images::WIRE_MAX` after base64 + JSON framing.
    if len > 16 * 1024 * 1024 {
        return Ok(Some(WsFrame::Close));
    }
    let mask_key = if masked {
        let mut mk = [0u8; 4];
        reader.read_exact(&mut mk).await?;
        Some(mk)
    } else {
        None
    };
    let mut payload = vec![0u8; len as usize];
    if len > 0 {
        reader.read_exact(&mut payload).await?;
    }
    if let Some(mk) = mask_key {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mk[i % 4];
        }
    }
    match opcode {
        0x1 => Ok(Some(WsFrame::Text(
            String::from_utf8_lossy(&payload).to_string(),
        ))),
        0x8 => Ok(Some(WsFrame::Close)),
        0x9 => Ok(Some(WsFrame::Ping(payload))),
        0xA => Ok(Some(WsFrame::Pong)),
        _ => Ok(Some(WsFrame::Pong)),
    }
}

async fn write_ws_text<W: tokio::io::AsyncWrite + Unpin>(writer: &mut W, text: &str) -> Result<()> {
    let bytes = text.as_bytes();
    let mut frame = Vec::with_capacity(bytes.len() + 10);
    frame.push(0x81); // FIN + text frame
    if bytes.len() < 126 {
        frame.push(bytes.len() as u8);
    } else if bytes.len() <= u16::MAX as usize {
        frame.push(126);
        frame.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(bytes);
    writer.write_all(&frame).await?;
    writer.flush().await?;
    Ok(())
}

/// RFC 6455 Sec-WebSocket-Accept = base64(SHA-1(key + GUID))
fn compute_ws_accept(key: &str) -> String {
    const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    let mut input = Vec::with_capacity(key.len() + GUID.len());
    input.extend_from_slice(key.trim().as_bytes());
    input.extend_from_slice(GUID.as_bytes());
    let digest = sha1_digest(&input);
    b64_encode(&digest)
}

fn b64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Minimal FIPS 180-4 SHA-1 for RFC 6455 WebSocket handshake (zero extra dependencies).
fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (i, &word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

async fn verify_upgrade(reader: &mut (impl tokio::io::AsyncBufRead + Unpin), key: &str) -> Result<()> {
    let mut reader = reader.take(8192);
    let mut line = Vec::new();
    reader.read_until(b'\n', &mut line).await?;
    let status = std::str::from_utf8(&line)?.split_whitespace().take(2).collect::<Vec<_>>();
    anyhow::ensure!(status == ["HTTP/1.1", "101"], "Naron bridge rejected the WebSocket upgrade");
    let expected = compute_ws_accept(key);
    let mut accept = false;
    loop {
        line.clear();
        anyhow::ensure!(reader.read_until(b'\n', &mut line).await? > 0, "Incomplete Naron bridge handshake");
        if line == b"\r\n" {
            break;
        }
        if let Some((name, value)) = std::str::from_utf8(&line)?.split_once(':')
            && name.eq_ignore_ascii_case("Sec-WebSocket-Accept")
        {
            anyhow::ensure!(!accept && value.trim() == expected, "Invalid WebSocket handshake response");
            accept = true;
        }
    }
    anyhow::ensure!(accept, "Missing WebSocket handshake response");
    Ok(())
}

type WsReader = BufReader<tokio::io::ReadHalf<Box<dyn BridgeStream>>>;
type WsWriter = tokio::io::WriteHalf<Box<dyn BridgeStream>>;

/// Dials a bridge and upgrades `path` to a WebSocket; also returns the host it dialled.
async fn open_ws(url: &str, path: &str, token: &str, fingerprint: Option<&str>) -> Result<(WsReader, WsWriter, String)> {
    anyhow::ensure!(token.bytes().all(|byte| byte.is_ascii_graphic()), "Invalid Naron bridge token");
    let endpoint = Endpoint::parse(url)?;
    let stream = tokio::time::timeout(HANDSHAKE_TIMEOUT, endpoint.connect(fingerprint))
        .await.context("Naron bridge connection timed out")??;
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).map_err(|error| anyhow::anyhow!("Could not generate WebSocket nonce: {error}"))?;
    let key = b64_encode(&nonce);
    let host_port = endpoint.authority;
    let mut req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
    );
    if !token.is_empty() {
        req.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    req.push_str("\r\n");
    tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
        writer.write_all(req.as_bytes()).await?;
        writer.flush().await?;
        verify_upgrade(&mut reader, &key).await
    }).await.context("Naron bridge WebSocket upgrade timed out")??;
    Ok((reader, writer, host_port))
}

/// Outbound Orbit bridge client. Plaintext is reserved for loopback USB forwarding.
pub struct RemotePhoneClient {
    tx: mpsc::UnboundedSender<String>,
    events_tx: mpsc::UnboundedSender<AcpEvent>,
    abort_handle: std::sync::Mutex<Option<tokio::task::AbortHandle>>,
}

impl RemotePhoneClient {
    pub async fn connect(
        url: &str,
        token: &str,
        fingerprint: Option<&str>,
        events_tx: mpsc::UnboundedSender<AcpEvent>,
    ) -> Result<Self> {
        let (mut reader, mut writer, host_port) = open_ws(url, "/ws", token, fingerprint).await?;

        let (tx, mut rx) = mpsc::unbounded_channel::<String>();

        let tx_log = events_tx.clone();
        let writing = async move {
            while let Some(msg) = rx.recv().await {
                let _ = tx_log.send(AcpEvent::RawLog(RawLogEntry {
                    timestamp: chrono::Local::now().format("%H:%M:%S%.3f").to_string(),
                    direction: RawDirection::Tx,
                    payload: msg.clone(),
                }));
                if write_ws_client_text(&mut writer, &msg).await.is_err() {
                    break;
                }
            }
        };

        let rx_events = events_tx.clone();
        let history_tx = tx.clone();
        let reading = async move {
            let _ = rx_events.send(AcpEvent::Connected {
                agent_name: format!("Phone ({host_port})"),
                agent_version: "agy-pocket".to_string(),
            });
            while let Ok(Some(frame)) = read_ws_frame(&mut reader).await {
                match frame {
                    WsFrame::Text(txt) => {
                        let _ = rx_events.send(AcpEvent::RawLog(RawLogEntry {
                            timestamp: chrono::Local::now().format("%H:%M:%S%.3f").to_string(),
                            direction: RawDirection::Rx,
                            payload: txt.clone(),
                        }));
                        if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                            // A rollover's new conversation: its history is asked for as it is opened.
                            if v["type"] == "flow:result"
                                && let Some(new) = v["newSessionId"].as_str()
                            {
                                let _ = history_tx.send(json!({ "type": "session:history", "sessionId": new }).to_string());
                            }
                            dispatch_phone_bridge_event(&v, &rx_events);
                        }
                    }
                    WsFrame::Close => break,
                    _ => {}
                }
            }
        };

        // Keep both socket halves in one task so either EOF or shutdown releases both.
        let closed = events_tx.clone();
        let connection = tokio::spawn(async move {
            tokio::select! {
                _ = reading => {}
                _ = writing => {}
            }
            let _ = closed.send(AcpEvent::Disconnected(
                "Disconnected from agy-pocket phone bridge".to_string(),
            ));
        });

        Ok(Self {
            tx,
            events_tx,
            abort_handle: std::sync::Mutex::new(Some(connection.abort_handle())),
        })
    }

    pub(super) fn send_json(&self, v: Value) -> Result<()> {
        self.tx
            .send(v.to_string())
            .map_err(|_| anyhow::anyhow!("Phone bridge WebSocket closed"))
    }

    pub fn session_new(&self, cwd: &str) -> Result<()> {
        self.send_json(json!({ "type": "session:new", "cwd": cwd }))
    }

    pub fn session_new_for(
        &self, backend: crate::orbit::backend::BackendKind, cwd: &str, mode: &str, model: &str, effort: &str,
    ) -> Result<()> {
        self.create_peer_session(backend, cwd, mode, model, effort, false)
    }

    pub(super) fn create_peer_session(
        &self, backend: crate::orbit::backend::BackendKind, cwd: &str, mode: &str, model: &str, effort: &str, startup: bool,
    ) -> Result<()> {
        let mut request = json!({ "type": "session:new", "backend": backend.short_label() });
        if startup { request["reqId"] = json!("tab-startup"); }
        for (key, value) in [("cwd", Some(cwd)), ("mode", Some(mode)), ("model", Some(model)), ("effort", Some(effort))] {
            if let Some(value) = value.filter(|value| !value.trim().is_empty()) {
                request[key] = json!(value);
            }
        }
        self.send_json(request)
    }

    pub fn session_history(&self, session_id: &str) -> Result<()> {
        self.send_json(json!({ "type": "session:history", "sessionId": session_id }))
    }

    pub fn session_prompt(&self, session_id: &str, text: &str) -> Result<()> {
        self.send_json(json!({
            "type": "session:prompt",
            "sessionId": session_id,
            "text": text
        }))
    }

    pub fn session_prompt_with_title(
        &self,
        session_id: &str,
        text: &str,
        auto_title: bool,
        title_prompt: Option<&str>,
        overlay: (bool, &str),
    ) -> Result<()> {
        let mut payload = json!({
            "type": "session:prompt",
            "sessionId": session_id,
            "text": text,
            "autoTitle": auto_title,
            "runtimeNote": overlay.0,
            "customInstructions": overlay.1,
        });
        if let Some(prompt) = title_prompt.map(str::trim).filter(|s| !s.is_empty()) {
            payload["titlePrompt"] = json!(prompt);
        }
        self.send_json(payload)
    }

    /// Orbit bridge `session:rename` (`orbit-proto/src/request.rs`).
    pub fn session_rename(&self, session_id: &str, title: &str) -> Result<()> {
        let title: String = title.chars().take(80).collect();
        self.send_json(json!({ "type": "session:rename", "sessionId": session_id, "title": title }))
    }

    /// Orbit bridge `session:pin` (`naron-proto/src/request.rs`).
    pub fn session_pin(&self, session_id: &str, pinned: bool) -> Result<()> {
        self.send_json(json!({ "type": "session:pin", "sessionId": session_id, "pinned": pinned }))
    }

    /// Orbit bridge `session:delete` (`orbit-proto/src/request.rs`).
    pub fn session_delete(&self, session_id: &str) -> Result<()> {
        self.send_json(json!({ "type": "session:delete", "sessionIds": [session_id] }))
    }

    pub fn session_cancel(&self, session_id: &str) -> Result<()> {
        self.send_json(json!({ "type": "session:cancel", "sessionId": session_id }))
    }

    pub fn session_set_mode(&self, session_id: &str, mode_id: &str) -> Result<()> {
        self.send_json(json!({
            "type": "session:set_mode",
            "sessionId": session_id,
            "modeId": mode_id
        }))
    }

    pub fn session_set_model(&self, session_id: &str, model_id: &str) -> Result<()> {
        self.send_json(json!({
            "type": "session:set_model",
            "sessionId": session_id,
            "modelId": model_id
        }))
    }

    pub fn respond_permission(&self, rpc_id: Value, option_id: Option<&str>, raw_input: &str) -> Result<()> {
        let mut message = json!({
            "type": "permission:respond",
            "rpcId": rpc_id,
            "optionId": option_id,
            "cancelled": option_id.is_none() || option_id == Some("reject_once")
        });
        let input: Value = serde_json::from_str(raw_input).unwrap_or(Value::Null);
        if option_id.is_some() && input["answers"].is_object() {
            message["optionId"] = json!("answer");
            message["answers"] = input["answers"].clone();
        }
        self.send_json(message)
    }

    pub fn shutdown(&self) {
        if let Ok(mut g) = self.abort_handle.lock()
            && let Some(h) = g.take() {
            h.abort();
            let _ = self.events_tx.send(AcpEvent::Disconnected("Closed phone connection".to_string()));
        }
    }
}

/// RFC 6455 masked client text frame (client -> server frames MUST be masked).
async fn write_ws_client_text<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    text: &str,
) -> Result<()> {
    let bytes = text.as_bytes();
    let mask: [u8; 4] = [0x37, 0xFA, 0x21, 0x3D];
    let mut frame = Vec::with_capacity(bytes.len() + 14);
    frame.push(0x81);
    if bytes.len() < 126 {
        frame.push(0x80 | (bytes.len() as u8));
    } else if bytes.len() <= u16::MAX as usize {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (i, b) in bytes.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    writer.write_all(&frame).await?;
    writer.flush().await?;
    Ok(())
}

fn phone_session(session: &Value) -> Option<SessionSummary> {
    Some(SessionSummary {
        id: session.get("id")?.as_str()?.to_owned(),
        backend: session.get("backend").and_then(Value::as_str)
            .and_then(crate::orbit::backend::BackendKind::parse).unwrap_or_default(),
        title: session.get("title").and_then(Value::as_str).unwrap_or("Phone session").to_owned(),
        cwd: session.get("cwd").and_then(Value::as_str).unwrap_or_default().to_owned(),
        updated_at: "phone".to_owned(),
        updated_ms: session.get("updatedAt").and_then(Value::as_i64).unwrap_or_default(),
        pinned: session.get("pinned").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn dispatch_phone_bridge_event(msg: &Value, tx: &mpsc::UnboundedSender<AcpEvent>) {
    let kind = msg.get("type").and_then(Value::as_str).unwrap_or_default();
    if matches!(kind, "acp:update" | "acp:prompt_started" | "acp:prompt_finished" | "acp:permission_request" | "acp:phase")
        && let Some(id) = msg.get("sessionId").or_else(|| msg.pointer("/permission/sessionId")).and_then(Value::as_str)
        && !id.is_empty()
    {
        let (events, mut rx) = mpsc::unbounded_channel();
        dispatch_phone_payload(msg, &events);
        while let Ok(event) = rx.try_recv() {
            let _ = tx.send(AcpEvent::PeerUpdate { id: id.to_owned(), event: Box::new(event) });
        }
    } else {
        dispatch_phone_payload(msg, tx);
    }
}

fn send_peer(tx: &mpsc::UnboundedSender<AcpEvent>, change: hello::PeerChange) {
    let _ = tx.send(AcpEvent::Peer(Box::new(change)));
}

/// Runs a bridge message through the client's decoding (the demo's linked computer).
pub(crate) fn replay_bridge_message(state: &mut crate::orbit::state::AppState, msg: &Value) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    dispatch_phone_bridge_event(msg, &tx);
    while let Ok(event) = rx.try_recv() {
        state.handle_acp_event(event);
    }
}

fn dispatch_phone_payload(msg: &Value, tx: &mpsc::UnboundedSender<AcpEvent>) {
    match msg.get("type").and_then(Value::as_str).unwrap_or_default() {
        "bridge:hello" => {
            let rows = msg.get("sessions").and_then(Value::as_array);
            let sessions: Vec<_> = rows.into_iter().flatten().filter_map(phone_session).collect();
            send_peer(tx, hello::PeerChange::Hello(Box::new(hello::parse(msg))));
            if let Some(first) = sessions.first() {
                let _ = tx.send(AcpEvent::PeerCreated(first.clone()));
                let _ = tx.send(AcpEvent::SessionReady {
                    session_id: first.id.clone(),
                    modes: Vec::new(),
                    current_mode: None,
                    models: Vec::new(),
                    current_model: None,
                });
            }
            let _ = tx.send(AcpEvent::PeerSessions(sessions));
        }
        "sessions:list" => {
            if let Some(rows) = msg.get("sessions").and_then(Value::as_array)
                && let Some(sessions) = rows.iter().map(phone_session).collect::<Option<Vec<_>>>()
            {
                let settings = hello::settings(rows);
                if !settings.is_empty() {
                    send_peer(tx, hello::PeerChange::Sessions(settings));
                }
                let _ = tx.send(AcpEvent::PeerSessions(sessions));
            }
        }
        "session:created" => {
            if let Some(row) = msg.get("session")
                && let Some(session) = phone_session(row)
            {
                send_peer(tx, hello::PeerChange::Sessions(hello::settings([row])));
                let _ = tx.send(AcpEvent::PeerCreated(session));
                if msg["reqId"] == "tab-startup" {
                    send_peer(tx, hello::PeerChange::StartupReady);
                }
            }
        }
        "models:list" => {
            if let Some(change) = hello::model_list(msg) {
                send_peer(tx, change);
            }
        }
        "acp:queue" | "usage:limits" | "bridge:versions" | "session:cwd_updated" | "flow:state" => {
            if let Some(change) = hello::change(msg) {
                send_peer(tx, change);
            }
        }
        "acp:prompt_started" => {
            if let Some(text) = msg["text"].as_str() {
                send_peer(tx, hello::PeerChange::Prompt(text.to_owned()));
            }
        }
        // The linked computer's answer to /pause, /resend, /rollover...: its one line, and a rollover's new conversation.
        "flow:result" => {
            if let Some(message) = msg["message"].as_str().filter(|m| !m.is_empty()) {
                send_peer(tx, hello::PeerChange::Notice(message.to_owned()));
            }
            if let (Some(from), Some(to)) = (msg["sessionId"].as_str(), msg["newSessionId"].as_str()) {
                let _ = tx.send(AcpEvent::PeerMoved { from: from.to_owned(), to: to.to_owned() });
            }
        }
        "flow:resumed" => send_peer(tx, hello::PeerChange::Notice("The linked computer is continuing a turn an interruption cut off".to_owned())),
        "session:edit_queued_result" => {
            if let Some(error) = msg["error"].as_str() {
                send_peer(tx, hello::PeerChange::Notice(error.to_owned()));
            }
        }
        "local:status" => {
            if let Some(on) = msg.get("available").and_then(Value::as_bool) {
                send_peer(tx, hello::PeerChange::Local(on));
            }
        }
        "session:history" => {
            let Some(id) = msg.get("sessionId").and_then(Value::as_str) else { return };
            let (events_tx, mut events_rx) = mpsc::unbounded_channel();
            if let Some(events) = msg.get("events").and_then(Value::as_array) {
                for event in events {
                    if let Some(update) = event.get("update") {
                        dispatch_phone_payload(&json!({ "type": "acp:update", "update": update }), &events_tx);
                    }
                }
            }
            let mut events = Vec::new();
            while let Ok(event) = events_rx.try_recv() {
                events.push(event);
            }
            let streaming = msg.get("streaming").and_then(Value::as_bool).unwrap_or(false);
            let _ = tx.send(AcpEvent::PeerHistory { id: id.to_owned(), events, streaming });
        }
        "acp:update" => {
            let Some(u) = msg.get("update") else {
                return;
            };
            if let Some(event) = super::acp::transcript::decode(u) {
                let _ = tx.send(event);
            }
        }
        "acp:permission_request" => {
            if let Some(p) = msg.get("permission") {
                let rpc_id = p.get("rpcId").cloned().unwrap_or(Value::Null);
                let title = p
                    .pointer("/toolCall/title")
                    .and_then(Value::as_str)
                    .unwrap_or("Phone tool")
                    .to_string();
                let options = p
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|o| {
                                Some(PermissionOption {
                                    option_id: o.get("optionId")?.as_str()?.to_string(),
                                    name: o.get("name")?.as_str()?.to_string(),
                                    kind: o
                                        .get("kind")
                                        .and_then(Value::as_str)
                                        .unwrap_or("allow_once")
                                        .to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let questions = p.get("questions").filter(|q| q.is_array());
                let title = if questions.is_some() {
                    crate::orbit::question::CLAUDE_TITLE.to_string()
                } else {
                    title
                };
                let _ = tx.send(AcpEvent::PermissionRequested(PermissionRequest {
                    card_id: PermissionRequest::next_card_id(),
                    rpc_id,
                    session_id: p
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    tool_call_id: title.clone(),
                    title: title.clone(),
                    kind: ToolCallKind::Other,
                    summary: title,
                    raw_input: questions.map(|q| json!({ "questions": q }).to_string()).unwrap_or_default(),
                    options,
                }));
            }
        }
        // Another device answered the card.
        "acp:permission_resolved" => {
            if let Some(rpc_id) = msg.get("rpcId") {
                let _ = tx.send(AcpEvent::PermissionResolved(rpc_id.clone()));
            }
        }
        // A local model is loading, then thinking (mobile shows the same two states).
        "acp:phase" => {
            let status = if msg["phase"] == "launching" { "Launching…" } else { "Thinking…" };
            let _ = tx.send(AcpEvent::LocalStatus(status.to_owned()));
        }
        "acp:prompt_finished" => {
            let stop_reason = msg
                .get("stopReason")
                .and_then(Value::as_str)
                .unwrap_or("end_turn")
                .to_string();
            let _ = tx.send(AcpEvent::PromptFinished { stop_reason });
        }
        "session:usage" => {
            if let Some(id) = msg.get("sessionId").and_then(Value::as_str)
                && let Some(usage) = msg.get("usage").filter(|usage| usage.is_object())
            {
                let usage = Box::new(super::session_usage::from_bridge(usage));
                let _ = tx.send(AcpEvent::SessionUsage { id: id.to_owned(), usage });
            }
        }
        "bridge:error" => {
            let err = msg
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Phone bridge error")
                .to_string();
            let _ = tx.send(AcpEvent::RpcError {
                context: "phone".to_string(),
                message: err,
            });
        }
        _ => {}
    }
}

fn detect_lan_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect(SocketAddr::from(([8, 8, 8, 8], 80))).ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Connecting launches version probes. Keep the real PATH for shell and PTY tests
    // while resolving all agent binaries inside the empty fixture directory.
    fn fixture_bins(dir: &std::path::Path) -> RemoteBins {
        let bin = |name: &str| dir.join(name).to_string_lossy().into_owned();
        RemoteBins {
            agy: bin("agy"),
            claude: bin("claude"),
            codex: bin("codex"),
            kimi: bin("kimi"),
            micro: bin("micro"),
            ollama: bin("ollama"),
            coder: bin("coder"),
        }
    }

    #[tokio::test]
    async fn pinned_local_bridge_disconnects_when_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let identity = crate::orbit::tls::server_identity_at(dir.path()).unwrap();
        let (events, mut remote_rx) = mpsc::unbounded_channel();
        let token = "local-regression-test";
        let server = RemoteServer::start_on(
            ([127, 0, 0, 1], 0).into(),
            token.to_owned(),
            RemoteSnapshot::default(),
            fixture_bins(dir.path()),
            events,
            identity, dir.path().to_path_buf()).await.unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let client = RemotePhoneClient::connect(&server.lan_url, token, Some(&server.fingerprint), tx).await.unwrap();
        let connected = tokio::time::timeout(HANDSHAKE_TIMEOUT, remote_rx.recv()).await.unwrap().unwrap();
        assert!(matches!(connected.for_server(Some(&server)), Some(RemoteCommand::ClientCountChanged(1))));
        client.shutdown();
        tokio::time::timeout(HANDSHAKE_TIMEOUT, client.tx.closed()).await.unwrap();
        let disconnected = tokio::time::timeout(HANDSHAKE_TIMEOUT, remote_rx.recv()).await.unwrap().unwrap();
        assert!(matches!(disconnected.for_server(Some(&server)), Some(RemoteCommand::ClientCountChanged(0))));

        let (tx, mut rx) = mpsc::unbounded_channel();
        let _client = RemotePhoneClient::connect(&server.lan_url, token, Some(&server.fingerprint), tx).await.unwrap();
        let connected = tokio::time::timeout(HANDSHAKE_TIMEOUT, remote_rx.recv()).await.unwrap().unwrap();
        assert!(matches!(connected.for_server(Some(&server)), Some(RemoteCommand::ClientCountChanged(1))));
        server.stop().await;
        tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
            while let Some(event) = rx.recv().await {
                if matches!(event, AcpEvent::Disconnected(_)) {
                    return;
                }
            }
            panic!("Bridge closed without reporting disconnection");
        }).await.unwrap();
    }

    async fn next_pair_event(client: &PairClient) -> PairEvent {
        tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
            loop {
                if let Some(event) = client.poll().next() {
                    return event;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.expect("timed out waiting for a pairing event")
    }

    #[tokio::test]
    async fn pairing_needs_both_sides_and_forgetting_revokes() {
        let dir = tempfile::tempdir().unwrap();
        let identity = crate::orbit::tls::server_identity_at(dir.path()).unwrap();
        let (events, mut remote_rx) = mpsc::unbounded_channel();
        let server = RemoteServer::start_on(
            ([127, 0, 0, 1], 0).into(), String::new(), RemoteSnapshot::default(), fixture_bins(dir.path()),
            events, identity, dir.path().to_path_buf()).await.unwrap();
        let invite = |link: &str| link.split("invite=").nth(1).unwrap().split('&').next().unwrap().to_owned();
        let first = invite(&server.pairing_link());

        let mut token = String::new();
        for accept in [false, true] {
            let current = invite(&server.pairing_link());
            let client = PairClient::start(&server.lan_url, &current, &server.fingerprint, || {}).unwrap();
            let asked = tokio::time::timeout(HANDSHAKE_TIMEOUT, remote_rx.recv()).await.unwrap().unwrap();
            let Some(RemoteCommand::PairRequest { code }) = asked.for_server(Some(&server)) else { panic!("no request") };
            // The UI can confirm only after it has displayed the host's code.
            assert!(matches!(next_pair_event(&client).await, PairEvent::Code(shown) if shown == code));
            client.confirm();
            server.decide_pairing(accept);
            let ended = tokio::time::timeout(HANDSHAKE_TIMEOUT, remote_rx.recv()).await.unwrap().unwrap();
            assert!(matches!(ended.for_server(Some(&server)), Some(RemoteCommand::PairEnded { linked, .. }) if linked == accept));
            match next_pair_event(&client).await {
                PairEvent::Linked(new) if accept => token = new,
                PairEvent::Error(_) if !accept => {}
                _ => panic!("wrong outcome"),
            }
        }
        // Each invitation works once.
        assert_ne!(invite(&server.pairing_link()), first);
        assert!(open_ws(&server.lan_url, &format!("/pair?invite={first}"), "", Some(&server.fingerprint)).await.is_err());

        let (tx, mut rx) = mpsc::unbounded_channel();
        let _client = RemotePhoneClient::connect(&server.lan_url, &token, Some(&server.fingerprint), tx).await.unwrap();
        devices::forget_all(dir.path()).unwrap();
        tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
            while !matches!(rx.recv().await, Some(AcpEvent::Disconnected(_))) {}
        }).await.unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        assert!(RemotePhoneClient::connect(&server.lan_url, &token, Some(&server.fingerprint), tx).await.is_err());
        server.stop().await;
    }

    #[test]
    fn only_a_matching_creation_reply_releases_the_startup_prompt() {
        let session = json!({"id":"codex-123", "backend":"codex", "cwd":"/work"});
        for (msg, ready) in [
            (json!({"type":"bridge:hello", "sessions":[session]}), false),
            (json!({"type":"session:created", "session":session, "reqId":12}), false),
            (json!({"type":"session:created", "session":session, "reqId":"tab-startup"}), true),
        ] {
            let (tx, mut rx) = mpsc::unbounded_channel();
            dispatch_phone_bridge_event(&msg, &tx);
            let mut selected = false;
            let mut released = false;
            while let Ok(event) = rx.try_recv() {
                match event {
                    AcpEvent::PeerCreated(_) => selected = true,
                    AcpEvent::Peer(change) if matches!(*change, hello::PeerChange::StartupReady) => {
                        assert!(selected);
                        released = true;
                    }
                    _ => {}
                }
            }
            assert_eq!(released, ready);
        }
    }

    #[test]
    fn a_card_answered_elsewhere_goes_and_the_phase_shows_launching() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        dispatch_phone_bridge_event(&json!({"type": "acp:permission_resolved", "rpcId": 7, "outcome": "allowed"}), &tx);
        assert!(matches!(rx.try_recv(), Ok(AcpEvent::PermissionResolved(id)) if id == json!(7)));
        dispatch_phone_bridge_event(&json!({"type": "acp:phase", "sessionId": "s1", "phase": "launching"}), &tx);
        assert!(matches!(rx.try_recv(), Ok(AcpEvent::PeerUpdate { id, event }) if id == "s1" && matches!(*event, AcpEvent::LocalStatus(ref m) if m.starts_with("Launching"))));
    }

    #[test]
    fn a_flow_result_toasts_and_a_rollover_moves_the_tab_to_its_new_conversation() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        dispatch_phone_bridge_event(&json!({"type": "flow:result", "action": "rollover", "sessionId": "old", "newSessionId": "new", "ok": true, "message": "Rolled over"}), &tx);
        assert!(matches!(rx.try_recv(), Ok(AcpEvent::Peer(_))));
        let Ok(AcpEvent::PeerMoved { from, to }) = rx.try_recv() else { panic!("no move") };
        let mut state = crate::orbit::state::AppState::new(".".into(), Default::default());
        state.remote_peer = true;
        state.session_id = Some("old".into());
        state.handle_acp_event(AcpEvent::PeerMoved { from: from.clone(), to: to.clone() });
        assert_eq!(state.session_id.as_deref(), Some("new"));
        // A tab on another conversation stays where it is.
        state.handle_acp_event(AcpEvent::PeerMoved { from, to: "elsewhere".into() });
        assert_eq!(state.session_id.as_deref(), Some("new"));
    }

    #[test]
    fn phone_session_refresh_applies_one_complete_snapshot() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        dispatch_phone_bridge_event(&json!({"type": "sessions:list", "sessions": [{}]}), &tx);
        assert!(rx.try_recv().is_err());

        dispatch_phone_bridge_event(&json!({"type": "sessions:list", "sessions": [
            {"id": "open", "backend": "codex", "updatedAt": 10},
            {"id": "recent", "backend": "codex", "updatedAt": 30},
        ]}), &tx);
        let mut state = crate::orbit::state::AppState::new(".".into(), Default::default());
        state.remote_peer = true;
        state.backend = crate::orbit::backend::BackendKind::Codex;
        state.session_id = Some("open".into());
        state.handle_acp_event(rx.try_recv().unwrap());
        assert!(rx.try_recv().is_err());
        assert_eq!(state.sessions[0].id, "open");
        assert_eq!(state.sessions[1].updated_ms, 30);

        dispatch_phone_bridge_event(&json!({"type": "sessions:list", "sessions": []}), &tx);
        state.handle_acp_event(rx.try_recv().unwrap());
        assert!(state.sessions.is_empty());
        assert_eq!(state.session_id.as_deref(), Some("open"));
    }

    #[test]
    fn rfc6455_websocket_accept_vector() {
        // Official RFC 6455 Section 1.3 test vector
        assert_eq!(
            compute_ws_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    async fn connect_raw_ws(
        url: &str,
        token: &str,
        fingerprint: &str,
    ) -> (BufReader<tokio::io::ReadHalf<Box<dyn BridgeStream>>>, tokio::io::WriteHalf<Box<dyn BridgeStream>>) {
        let endpoint = Endpoint::parse(url).unwrap();
        let stream = endpoint.connect(Some(fingerprint)).await.unwrap();
        let (reader, mut writer) = tokio::io::split(stream);
        let mut reader = BufReader::new(reader);
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        let req = format!(
            "GET /ws HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer {token}\r\n\r\n",
            endpoint.authority
        );
        writer.write_all(req.as_bytes()).await.unwrap();
        writer.flush().await.unwrap();
        verify_upgrade(&mut reader, key).await.unwrap();
        (reader, writer)
    }

    async fn recv_by_req_id<R: tokio::io::AsyncRead + Unpin>(reader: &mut R, req_id: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(10), async {
            while let Ok(Some(frame)) = read_ws_frame(reader).await {
                if let WsFrame::Text(txt) = frame
                    && let Ok(v) = serde_json::from_str::<Value>(&txt)
                    && v.get("reqId").and_then(Value::as_str) == Some(req_id)
                {
                    return v;
                }
            }
            panic!("WS closed before reply for reqId={req_id}");
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn ws_handles_session_logs_usage_and_versions() {
        if crate::test_profile::isolated(|cmd, home| {
            cmd.current_dir(home);
        }) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let target_dir = dir.path().join("workspace");
        std::fs::create_dir_all(&target_dir).unwrap();
        let identity = crate::orbit::tls::server_identity_at(dir.path()).unwrap();
        let (events, mut remote_rx) = mpsc::unbounded_channel();
        let token = "slice2-test-token";
        let initial = RemoteSnapshot {
            cwd: dir.path().to_string_lossy().into_owned(),
            session_id: "s-1".to_owned(),
            session_title: "Initial".to_owned(),
            backend_id: "claude".to_owned(),
            ..RemoteSnapshot::default()
        };
        let server = RemoteServer::start_on(
            ([127, 0, 0, 1], 0).into(),
            token.to_owned(),
            initial,
            fixture_bins(dir.path()),
            events,
            identity, dir.path().to_path_buf())
        .await
        .unwrap();

        let (mut reader, mut writer) = connect_raw_ws(&server.lan_url, token, &server.fingerprint).await;

        // Spawn a lightweight mock command handler on the host side.
        let host = tokio::spawn(async move {
            while let Some(ev) = remote_rx.recv().await {
                match ev.command {
                    RemoteCommand::RenameSession { session_id, title, result } => {
                        let _ = result.send(Ok(json!({ "id": session_id, "title": title })));
                    }
                    RemoteCommand::PinSession { session_id, pinned, result } => {
                        let _ = result.send(Ok(json!({ "id": session_id, "pinned": pinned })));
                    }
                    RemoteCommand::DeleteSessions { session_ids, result } => {
                        let _ = result.send(Ok(session_ids));
                    }
                    RemoteCommand::SetCwd { cwd, result, .. } => {
                        let _ = result.send(Ok((json!({ "id": "s-1", "cwd": cwd }), cwd)));
                    }
                    RemoteCommand::SetEffort { .. } => {}
                    RemoteCommand::RefreshUsage { result } => {
                        let mut snap = crate::orbit::usage::LimitsSnapshot::default();
                        snap.agy.pct_5h = Some(0.25);
                        let _ = result.send(snap);
                    }
                    _ => {}
                }
            }
        });

        // session:rename
        write_ws_client_text(&mut writer, &json!({ "type": "session:rename", "reqId": "r1", "sessionId": "s-1", "title": "Renamed" }).to_string()).await.unwrap();
        let r1 = recv_by_req_id(&mut reader, "r1").await;
        assert_eq!(r1["type"], "session:renamed");
        assert_eq!(r1["session"]["title"], "Renamed");

        // session:pin
        write_ws_client_text(&mut writer, &json!({ "type": "session:pin", "reqId": "r1p", "sessionId": "s-1", "pinned": true }).to_string()).await.unwrap();
        let r1p = recv_by_req_id(&mut reader, "r1p").await;
        assert_eq!(r1p["type"], "session:pinned");
        assert_eq!(r1p["session"]["pinned"], true);

        // session:delete
        write_ws_client_text(&mut writer, &json!({ "type": "session:delete", "reqId": "r2", "sessionIds": ["s-1", "s-2"] }).to_string()).await.unwrap();
        let r2 = recv_by_req_id(&mut reader, "r2").await;
        assert_eq!(r2["type"], "session:deleted");
        assert_eq!(r2["sessionIds"], json!(["s-1", "s-2"]));

        // session:set_cwd (valid and invalid)
        write_ws_client_text(&mut writer, &json!({ "type": "session:set_cwd", "reqId": "r3", "cwd": "workspace" }).to_string()).await.unwrap();
        let r3 = recv_by_req_id(&mut reader, "r3").await;
        assert_eq!(r3["type"], "session:cwd_updated");
        assert_eq!(std::path::PathBuf::from(r3["cwd"].as_str().unwrap()), target_dir);

        write_ws_client_text(&mut writer, &json!({ "type": "session:set_cwd", "reqId": "r4", "cwd": "does-not-exist" }).to_string()).await.unwrap();
        let r4 = recv_by_req_id(&mut reader, "r4").await;
        assert_eq!(r4["type"], "bridge:error");

        // session:set_effort
        write_ws_client_text(&mut writer, &json!({ "type": "session:set_effort", "reqId": "r5", "effort": "high" }).to_string()).await.unwrap();
        let r5 = recv_by_req_id(&mut reader, "r5").await;
        assert_eq!(r5["type"], "session:effort_updated");
        assert_eq!(r5["effort"], "high");

        // logs:read
        write_ws_client_text(&mut writer, &json!({ "type": "logs:read", "reqId": "r6" }).to_string()).await.unwrap();
        let r6 = recv_by_req_id(&mut reader, "r6").await;
        assert_eq!(r6["type"], "logs:content");
        assert!(r6["terminalLogEnabled"].is_boolean());

        // usage:refresh
        write_ws_client_text(&mut writer, &json!({ "type": "usage:refresh", "reqId": "r7" }).to_string()).await.unwrap();
        let r7 = recv_by_req_id(&mut reader, "r7").await;
        assert_eq!(r7["type"], "usage:limits");
        assert_eq!(r7["limits"]["agy"]["pct5h"], 0.25);

        // versions:refresh
        write_ws_client_text(&mut writer, &json!({ "type": "versions:refresh", "reqId": "r8" }).to_string()).await.unwrap();
        let r8 = recv_by_req_id(&mut reader, "r8").await;
        assert_eq!(r8["type"], "bridge:versions");
        assert_eq!(r8["versionInfo"]["hostKind"], "pc");
        assert_eq!(r8["versionInfo"]["bridgeCompat"], crate::PEER_COMPAT);
        for agent in ["agy", "claude", "codex", "kimi", "local"] {
            assert_eq!(r8["versionInfo"]["agents"][agent]["installed"], false, "{agent}");
        }
        assert_eq!(r8["versionInfo"]["editors"]["micro"], Value::Null);

        server.stop().await;
        host.abort();
    }

    async fn connect_ws_path(
        url: &str,
        path_and_query: &str,
        token: &str,
        fingerprint: &str,
    ) -> (BufReader<tokio::io::ReadHalf<Box<dyn BridgeStream>>>, tokio::io::WriteHalf<Box<dyn BridgeStream>>) {
        let endpoint = Endpoint::parse(url).unwrap();
        let stream = endpoint.connect(Some(fingerprint)).await.unwrap();
        let (reader, mut writer) = tokio::io::split(stream);
        let mut reader = BufReader::new(reader);
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        let req = format!(
            "GET {path_and_query} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer {token}\r\n\r\n",
            endpoint.authority
        );
        writer.write_all(req.as_bytes()).await.unwrap();
        writer.flush().await.unwrap();
        verify_upgrade(&mut reader, key).await.unwrap();
        (reader, writer)
    }

    #[tokio::test]
    async fn ws_cmd_exec_and_tui_enforce_auth_and_origin() {
        use base64::Engine as _;

        let dir = tempfile::tempdir().unwrap();
        let identity = crate::orbit::tls::server_identity_at(dir.path()).unwrap();
        let (events, _remote_rx) = mpsc::unbounded_channel();
        let token = "slice3-test-token";
        let initial = RemoteSnapshot {
            cwd: dir.path().to_string_lossy().into_owned(),
            ..RemoteSnapshot::default()
        };
        let server = RemoteServer::start_on(
            ([127, 0, 0, 1], 0).into(),
            token.to_owned(),
            initial,
            fixture_bins(dir.path()),
            events,
            identity, dir.path().to_path_buf())
        .await
        .unwrap();

        // /ws/tui with a browser Origin header must be rejected with 403.
        let endpoint = Endpoint::parse(&server.lan_url).unwrap();
        let mut bad_stream = endpoint.connect(Some(&server.fingerprint)).await.unwrap();
        let bad_req = format!(
            "GET /ws/tui?cmd=shell HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer {token}\r\nOrigin: https://evil.example\r\n\r\n",
            endpoint.authority
        );
        bad_stream.write_all(bad_req.as_bytes()).await.unwrap();
        bad_stream.flush().await.unwrap();
        let mut buf = [0u8; 256];
        let n = bad_stream.read(&mut buf).await.unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 403"));

        // cmd:exec over /ws
        let (mut reader, mut writer) = connect_ws_path(&server.lan_url, "/ws", token, &server.fingerprint).await;
        write_ws_client_text(
            &mut writer,
            &json!({ "type": "cmd:exec", "reqId": "c1", "kind": "shell", "command": "echo ws-exec-ok" }).to_string(),
        )
        .await
        .unwrap();
        let reply = recv_by_req_id(&mut reader, "c1").await;
        assert_eq!(reply["type"], "cmd:result");
        assert_eq!(reply["result"]["exitCode"], 0);
        assert!(reply["result"]["stdout"].as_str().unwrap().contains("ws-exec-ok"));

        // /ws/tui shell session
        #[cfg(not(target_os = "android"))]
        {
            let (mut tui_r, mut tui_w) = connect_ws_path(
                &server.lan_url,
                "/ws/tui?cmd=shell&shellId=ws-test&cols=80&rows=24",
                token,
                &server.fingerprint,
            )
            .await;
            let meta_frame = tokio::time::timeout(Duration::from_secs(5), read_ws_frame(&mut tui_r))
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let WsFrame::Text(meta_txt) = meta_frame else { panic!("expected meta frame") };
            let meta: Value = serde_json::from_str(&meta_txt).unwrap();
            assert_eq!(meta["type"], "tui:meta");
            assert_eq!(meta["key"], "shell:ws-test");
            assert_eq!(meta["reattached"], false);

            if cfg!(windows) {
                write_ws_client_text(&mut tui_w, &json!({ "type": "input", "data": "\u{1b}[1;1R" }).to_string())
                    .await
                    .unwrap();
            }
            write_ws_client_text(&mut tui_w, &json!({ "type": "input", "data": "echo tui-ws-ok\r\n" }).to_string())
                .await
                .unwrap();
            let got = tokio::time::timeout(Duration::from_secs(60), async {
                while let Ok(Some(WsFrame::Text(txt))) = read_ws_frame(&mut tui_r).await {
                    if let Ok(v) = serde_json::from_str::<Value>(&txt)
                        && v["type"] == "tui:output"
                        && let Some(b64) = v["data"].as_str()
                        && let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64)
                        && String::from_utf8_lossy(&bytes).contains("tui-ws-ok")
                    {
                        return true;
                    }
                }
                false
            })
            .await
            .unwrap_or(false);
            assert!(got, "expected /ws/tui output to contain tui-ws-ok");
            write_ws_client_text(&mut tui_w, &json!({ "type": "kill" }).to_string()).await.unwrap();
        }

        server.stop().await;
    }
}
