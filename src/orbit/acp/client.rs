use crate::orbit::acp::protocol::*;
use anyhow::{Context, Result};
use chrono::Local;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawDirection {
    Tx,
    Rx,
    Stderr,
}

#[derive(Debug, Clone)]
pub struct RawLogEntry {
    pub timestamp: String,
    pub direction: RawDirection,
    pub payload: String,
}

#[derive(Debug, Clone)]
pub enum AcpEvent {
    /// Internal envelope used by the tab's active backend worker.
    WorkerEvent {
        generation: u64,
        event: Box<AcpEvent>,
    },
    RawLog(RawLogEntry),
    Connected {
        agent_name: String,
        agent_version: String,
    },
    SessionReady {
        session_id: String,
        modes: Vec<ModeOption>,
        current_mode: Option<String>,
        models: Vec<ModelOption>,
        current_model: Option<String>,
    },
    SessionList(Vec<SessionSummary>),
    LocalHistory { id: String, events: Vec<AcpEvent> },
    BackgroundTask { id: String, running: bool },
    PeerSessions(Vec<SessionSummary>),
    /// What the linked bridge reports about its agents and settings.
    Peer(Box<crate::orbit::remote::hello::PeerChange>),
    PeerCreated(SessionSummary),
    /// The linked computer's `/rollover` finished: the conversation `from` went on as `to`.
    PeerMoved { from: String, to: String },
    PeerHistory { id: String, events: Vec<AcpEvent>, streaming: bool },
    PeerUpdate { id: String, event: Box<AcpEvent> },
    AgentMessageChunk(String),
    AgentThoughtChunk(String),
    UserMessageChunk(String),
    ToolCall(ToolUpdatePayload),
    ToolCallUpdate(ToolUpdatePayload),
    SubagentMessage {
        parent_id: String,
        text: String,
    },
    PlanUpdate(Vec<PlanEntry>),
    /// Absolute paths of files modified on disk by shell commands during the finishing turn.
    FilesChanged(Vec<String>),
    ModeChanged(String),
    ModelChanged(String),
    ModelsUpdated(Vec<ModelOption>),
    CommandsUpdated(Vec<SlashCommandInfo>),
    /// What the agent reports while it works; 0 and `None` leave what is known alone.
    UsageUpdated {
        /// Prompt tokens of the last call: how full the context window is.
        used_tokens: u64,
        max_tokens: u64,
        turn_cost: Option<f64>,
        tokens_per_sec: Option<f32>,
    },
    /// Exact usage of the whole conversation `id`.
    SessionUsage { id: String, usage: Box<crate::orbit::session_usage::SessionUsage> },
    /// Claude Code `rate_limit_event.rate_limit_info` JSON payload.
    ClaudeRateLimit(Value),
    PermissionRequested(PermissionRequest),
    /// Another device answered a permission card (`acp:permission_resolved`, by `rpcId`).
    PermissionResolved(Value),
    PromptFinished {
        stop_reason: String,
    },
    /// Claude echoed a mid-turn steered user message (`isReplay: true`, `uuid`).
    QueuedDelivered(String),
    LocalStatus(String),
    /// A command typed in the composer (`shell_run`) ended; `markdown` is its output.
    ShellFinished { id: u64, markdown: String },
    RpcError {
        context: String,
        message: String,
    },
    Disconnected(String),
}

enum PendingKind {
    Initialize,
    SessionNew,
    SessionLoad { id: String, history: Vec<AcpEvent> },
    SessionList,
    SessionPrompt,
    SetMode(String),
    SetModel(String),
    SetEffort,
}

struct SinkState {
    tx: Option<mpsc::UnboundedSender<AcpEvent>>,
    initialized: Option<(String, String)>,
    /// The agent takes images in a prompt.
    images: bool,
    backend: crate::orbit::backend::BackendKind,
}

type EventSink = Arc<std::sync::Mutex<SinkState>>;

fn emit(sink: &EventSink, ev: AcpEvent) {
    if let Ok(guard) = sink.lock()
        && let Some(tx) = guard.tx.as_ref()
    {
        let _ = tx.send(ev);
    }
}

pub struct AcpClient {
    tx: mpsc::UnboundedSender<String>,
    next_id: AtomicU64,
    /// The session and thinking level last sent (Kimi).
    effort: Mutex<Option<(String, String)>>,
    pending: Arc<Mutex<HashMap<u64, PendingKind>>>,
    sink: EventSink,
    child: Arc<Mutex<Option<Child>>>,
    alive: Arc<AtomicBool>,
    suppress_disconnect: Arc<AtomicBool>,
    backend: crate::orbit::backend::BackendKind,
}

impl AcpClient {
    pub fn spawn(
        agy_bin: &str,
        cwd: &str,
        events_tx: mpsc::UnboundedSender<AcpEvent>,
    ) -> Result<Self> {
        Self::spawn_inner(
            agy_bin,
            &["acp", "--stdio"],
            cwd,
            Some(events_tx),
            crate::orbit::backend::BackendKind::Agy,
        )
    }

    pub fn spawn_kimi(
        kimi_bin: &str,
        cwd: &str,
        events_tx: mpsc::UnboundedSender<AcpEvent>,
    ) -> Result<Self> {
        Self::spawn_inner(
            kimi_bin,
            &["acp"],
            cwd,
            Some(events_tx),
            crate::orbit::backend::BackendKind::Kimi,
        )
    }

    /// Spawns a standby `agy acp --stdio` process with no attached event sink yet.
    pub fn spawn_standby(agy_bin: &str, cwd: &str) -> Result<Self> {
        Self::spawn_inner(
            agy_bin,
            &["acp", "--stdio"],
            cwd,
            None,
            crate::orbit::backend::BackendKind::Agy,
        )
    }

    fn spawn_inner(
        bin: &str,
        args: &[&str],
        cwd: &str,
        events_tx: Option<mpsc::UnboundedSender<AcpEvent>>,
        backend: crate::orbit::backend::BackendKind,
    ) -> Result<Self> {
        let resolved = crate::orbit::agents::find_on_path(bin)
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| bin.to_owned());
        let mut cmd = Command::new(&resolved);
        #[cfg(windows)]
        if resolved.to_ascii_lowercase().ends_with(".cmd")
            || resolved.to_ascii_lowercase().ends_with(".bat")
        {
            cmd = Command::new("cmd");
            cmd.arg("/C").arg(&resolved);
        }
        cmd.args(args)
            .current_dir(cwd)
            .envs(crate::orbit::credit::env(backend))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed to spawn `{bin} {}`", args.join(" ")))?;

        let stdin = child.stdin.take().context("Missing ACP child stdin")?;
        let stdout = child.stdout.take().context("Missing ACP child stdout")?;
        let stderr = child.stderr.take().context("Missing ACP child stderr")?;

        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let pending: Arc<Mutex<HashMap<u64, PendingKind>>> = Arc::new(Mutex::new(HashMap::new()));
        let sink: EventSink = Arc::new(std::sync::Mutex::new(SinkState {
            tx: events_tx,
            initialized: None,
            images: false,
            backend,
        }));
        let alive = Arc::new(AtomicBool::new(true));
        let suppress_disconnect = Arc::new(AtomicBool::new(false));

        // Writer task
        let log_sink = Arc::clone(&sink);
        tokio::spawn(async move {
            let mut writer = stdin;
            while let Some(line) = rx.recv().await {
                emit(
                    &log_sink,
                    AcpEvent::RawLog(RawLogEntry {
                        timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
                        direction: RawDirection::Tx,
                        payload: log_payload(&line),
                    }),
                );
                if writer.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                if writer.write_all(b"\n").await.is_err() {
                    break;
                }
                if writer.flush().await.is_err() {
                    break;
                }
            }
        });

        // Stderr reader task
        let err_sink = Arc::clone(&sink);
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                if !line.trim().is_empty() {
                    emit(
                        &err_sink,
                        AcpEvent::RawLog(RawLogEntry {
                            timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
                            direction: RawDirection::Stderr,
                            payload: line,
                        }),
                    );
                }
            }
        });

        // Stdout JSON-RPC reader task
        let out_sink = Arc::clone(&sink);
        let pending_clone = Arc::clone(&pending);
        let alive_clone = Arc::clone(&alive);
        let suppress_clone = Arc::clone(&suppress_disconnect);
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                emit(
                    &out_sink,
                    AcpEvent::RawLog(RawLogEntry {
                        timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
                        direction: RawDirection::Rx,
                        payload: log_payload(trimmed),
                    }),
                );

                match serde_json::from_str::<Value>(trimmed) {
                    Ok(msg) => {
                        dispatch_incoming(msg, &pending_clone, &out_sink).await;
                    }
                    Err(e) => {
                        emit(
                            &out_sink,
                            AcpEvent::RpcError {
                                context: "JSON-RPC parse".to_string(),
                                message: e.to_string(),
                            },
                        );
                    }
                }
            }
            alive_clone.store(false, Ordering::Release);
            if !suppress_clone.load(Ordering::Relaxed) {
                emit(
                    &out_sink,
                    AcpEvent::Disconnected(format!("{} ACP process exited", backend.short_label())),
                );
            }
        });

        Ok(Self {
            tx,
            next_id: AtomicU64::new(1),
            effort: Mutex::new(None),
            pending,
            sink,
            child: Arc::new(Mutex::new(Some(child))),
            alive,
            suppress_disconnect,
            backend,
        })
    }

    /// Attaches a tab's event channel to this client. Returns `Some((agent_name, agent_version))`
    /// if `initialize` has already completed, or `None` if it is still in flight (in which case
    /// `AcpEvent::Connected` will be delivered to `events_tx` once `initialize` finishes).
    pub fn attach(&self, events_tx: mpsc::UnboundedSender<AcpEvent>) -> Option<(String, String)> {
        let mut s = self.sink.lock().unwrap_or_else(|p| p.into_inner());
        s.tx = Some(events_tx);
        s.initialized.clone()
    }

    /// Detaches the current event channel so idle pooled clients never emit into a former tab.
    pub fn detach(&self) {
        let mut s = self.sink.lock().unwrap_or_else(|p| p.into_inner());
        s.tx = None;
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    pub fn is_initialized(&self) -> bool {
        self.sink
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .initialized
            .is_some()
    }

    pub async fn has_pending(&self) -> bool {
        !self.pending.lock().await.is_empty()
    }

    async fn send_request(&self, method: &str, params: Value, kind: PendingKind) -> Result<u64> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.pending.lock().await.insert(id, kind);
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: json!(id),
            method: method.to_string(),
            params: Some(params),
        };
        let line = serde_json::to_string(&req)?;
        self.tx
            .send(line)
            .map_err(|_| anyhow::anyhow!("ACP transport closed"))?;
        Ok(id)
    }

    fn send_notification(&self, method: &str, params: Value) -> Result<()> {
        let notif = JsonRpcNotification {
            jsonrpc: "2.0".to_string(),
            method: method.to_string(),
            params: Some(params),
        };
        let line = serde_json::to_string(&notif)?;
        self.tx
            .send(line)
            .map_err(|_| anyhow::anyhow!("ACP transport closed"))?;
        Ok(())
    }

    pub fn send_response(&self, id: Value, result: Value) -> Result<()> {
        let resp = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        };
        let line = serde_json::to_string(&resp)?;
        self.tx
            .send(line)
            .map_err(|_| anyhow::anyhow!("ACP transport closed"))?;
        Ok(())
    }

    pub async fn initialize(&self) -> Result<()> {
        self.send_request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false
                },
                "clientInfo": {
                    "name": "agytui",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
            PendingKind::Initialize,
        )
        .await?;
        Ok(())
    }

    pub async fn session_new(&self, cwd: &str) -> Result<()> {
        self.send_request(
            "session/new",
            json!({
                "cwd": cwd,
                "mcpServers": []
            }),
            PendingKind::SessionNew,
        )
        .await?;
        Ok(())
    }

    pub async fn session_list(&self, cwd: &str) -> Result<()> {
        self.send_request(
            "session/list",
            json!({ "cwd": cwd }),
            PendingKind::SessionList,
        )
        .await?;
        Ok(())
    }

    pub async fn session_load(&self, session_id: &str, cwd: &str) -> Result<()> {
        self.send_request(
            "session/load",
            json!({
                "sessionId": session_id,
                "cwd": cwd,
                "mcpServers": []
            }),
            PendingKind::SessionLoad { id: session_id.to_string(), history: Vec::new() },
        )
        .await?;
        Ok(())
    }

    pub async fn session_prompt(&self, session_id: &str, text: &str) -> Result<()> {
        let images = self.sink.lock().unwrap_or_else(|p| p.into_inner()).images;
        self.send_request(
            "session/prompt",
            json!({
                "sessionId": session_id,
                "prompt": crate::orbit::images::acp_content(text, images)
            }),
            PendingKind::SessionPrompt,
        )
        .await?;
        Ok(())
    }

    /// Which agent's ACP server this process is.
    pub fn backend(&self) -> crate::orbit::backend::BackendKind {
        self.backend
    }

    pub fn session_cancel(&self, session_id: &str) -> Result<()> {
        self.send_notification("session/cancel", json!({ "sessionId": session_id }))
    }

    pub async fn session_set_mode(&self, session_id: &str, mode_id: &str) -> Result<()> {
        use crate::orbit::backend::BackendKind;
        let (orbit_mode, acp_mode) = match self.backend {
            BackendKind::Kimi => {
                let mode = crate::orbit::modes::normalize_mode(BackendKind::Kimi, mode_id);
                (mode, crate::orbit::modes::map_kimi_acp_mode(mode))
            }
            _ => {
                let mode = crate::orbit::modes::normalize_orbit_mode(mode_id);
                (mode, crate::orbit::modes::map_agy_acp_mode(mode))
            }
        };
        self.send_request(
            "session/set_mode",
            json!({
                "sessionId": session_id,
                "modeId": acp_mode
            }),
            PendingKind::SetMode(orbit_mode.to_string()),
        )
        .await?;
        Ok(())
    }

    pub async fn session_set_model(&self, session_id: &str, model_id: &str) -> Result<()> {
        self.send_request(
            "session/set_model",
            json!({
                "sessionId": session_id,
                "modelId": model_id
            }),
            PendingKind::SetModel(model_id.to_string()),
        )
        .await?;
        Ok(())
    }

    /// Kimi's thinking level. It stays with the session, so it is only sent when it changes.
    pub async fn session_set_effort(&self, session_id: &str, effort: &str) -> Result<()> {
        let chosen = (session_id.to_owned(), effort.to_owned());
        let mut sent = self.effort.lock().await;
        if sent.as_ref() == Some(&chosen) {
            return Ok(());
        }
        self.send_request(
            "session/set_config_option",
            json!({ "sessionId": session_id, "configId": "thinking", "value": effort }),
            PendingKind::SetEffort,
        )
        .await?;
        *sent = Some(chosen);
        Ok(())
    }

    pub fn respond_permission(&self, rpc_id: Value, option_id: Option<&str>) -> Result<()> {
        let outcome = match option_id {
            Some(id) => json!({ "outcome": "selected", "optionId": id }),
            None => json!({ "outcome": "cancelled" }),
        };
        self.send_response(rpc_id, json!({ "outcome": outcome }))
    }

    /// Stops the child without emitting `Disconnected` (used when switching backends or
    /// discarding a pooled process).
    pub async fn shutdown_quietly(&self) {
        self.suppress_disconnect.store(true, Ordering::Relaxed);
        self.detach();
        self.alive.store(false, Ordering::Release);
        if let Some(mut child) = self.child.lock().await.take() {
            let _ = child.kill().await;
        }
    }

    pub async fn shutdown(&self) {
        self.suppress_disconnect.store(true, Ordering::Relaxed);
        self.alive.store(false, Ordering::Release);
        if let Some(mut child) = self.child.lock().await.take() {
            let _ = child.kill().await;
        }
        emit(&self.sink, AcpEvent::Disconnected("Closed by user".to_string()));
    }
}

async fn dispatch_incoming(
    msg: Value,
    pending: &Arc<Mutex<HashMap<u64, PendingKind>>>,
    sink: &EventSink,
) {
    let has_method = msg.get("method").and_then(Value::as_str);
    let has_id = msg.get("id").filter(|v| !v.is_null());

    // 1. Server-to-client request (both method and id)
    if let (Some(method), Some(id)) = (has_method, has_id) {
        if method == "session/request_permission"
            && let Some(req) = parse_permission_request(id.clone(), msg.get("params")) {
                emit(sink, AcpEvent::PermissionRequested(req));
            }
        return;
    }

    // 2. Notification (method, no id)
    if let Some(method) = has_method {
        if method == "session/update"
            && let Some(params) = msg.get("params") {
                if let Some(id) = params.get("sessionId").and_then(Value::as_str)
                    && let Some(history) = pending.lock().await.values_mut().find_map(|request| match request {
                        PendingKind::SessionLoad { id: loading, history } if loading == id => Some(history),
                        _ => None,
                    })
                    && let Some(update) = params.get("update")
                    && let Some(event) = decode_update(update)
                {
                    let extra_plan = extract_plan_event(update, &event);
                    history.push(event);
                    if let Some(plan) = extra_plan {
                        history.push(plan);
                    }
                    return;
                }
                if let Some(tx) = sink.lock().unwrap_or_else(|p| p.into_inner()).tx.clone() {
                    handle_session_update(params, &tx);
                }
            }
        return;
    }

    // 3. Response to our request (id, no method)
    if let Some(id_val) = has_id {
        let Some(id_num) = id_val.as_u64() else {
            return;
        };
        let kind = pending.lock().await.remove(&id_num);
        if let Some(err) = msg.get("error") {
            let err_msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Unknown JSON-RPC error")
                .to_string();
            let ctx = match kind {
                Some(PendingKind::Initialize) => "initialize",
                Some(PendingKind::SessionNew) => "session/new",
                Some(PendingKind::SessionLoad { .. }) => "session/load",
                Some(PendingKind::SessionList) => "session/list",
                Some(PendingKind::SessionPrompt) => "session/prompt",
                Some(PendingKind::SetMode(_)) => "session/set_mode",
                Some(PendingKind::SetModel(_)) => "session/set_model",
                Some(PendingKind::SetEffort) => "session/set_config_option",
                None => "rpc",
            };
            emit(
                sink,
                AcpEvent::RpcError {
                    context: ctx.to_string(),
                    message: err_msg,
                },
            );
            return;
        }

        let Some(result) = msg.get("result") else {
            return;
        };

        if let Some(PendingKind::Initialize) = kind {
            let agent_name = result
                .pointer("/agentInfo/name")
                .and_then(Value::as_str)
                .unwrap_or("Antigravity ACP")
                .to_string();
            let agent_version = result
                .pointer("/agentInfo/version")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut guard = sink.lock().unwrap_or_else(|p| p.into_inner());
            guard.initialized = Some((agent_name.clone(), agent_version.clone()));
            guard.images = result.pointer("/agentCapabilities/promptCapabilities/image") == Some(&Value::Bool(true));
            if let Some(tx) = guard.tx.as_ref() {
                let _ = tx.send(AcpEvent::Connected {
                    agent_name,
                    agent_version,
                });
            }
            return;
        }

        let backend = sink.lock().unwrap_or_else(|p| p.into_inner()).backend;
        let Some(events_tx) = sink.lock().unwrap_or_else(|p| p.into_inner()).tx.clone() else {
            return;
        };
        let events_tx = &events_tx;

        match kind {
            Some(PendingKind::Initialize) => unreachable!(),
            Some(PendingKind::SessionNew) => {
                emit_session_ready(None, result, events_tx, backend);
            }
            Some(PendingKind::SessionLoad { id, history }) => {
                let _ = events_tx.send(AcpEvent::LocalHistory { id: id.clone(), events: history });
                emit_session_ready(Some(id), result, events_tx, backend);
            }
            Some(PendingKind::SessionList) => {
                let mut sessions = Vec::new();
                if let Some(arr) = result.get("sessions").and_then(Value::as_array) {
                    for s in arr {
                        let id = s
                            .get("sessionId")
                            .or_else(|| s.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        if id.is_empty() {
                            continue;
                        }
                        let short_id: String = id.chars().take(12).collect();
                        let title = s
                            .get("title")
                            .and_then(Value::as_str)
                            .filter(|t| !t.trim().is_empty())
                            .unwrap_or(&short_id)
                            .to_string();
                        let cwd = s
                            .get("cwd")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let updated_at = s
                            .get("updatedAt")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        sessions.push(SessionSummary {
                            backend,
                            updated_ms: chrono::DateTime::parse_from_rfc3339(&updated_at)
                                .map_or(0, |time| time.timestamp_millis()),
                            id,
                            title,
                            cwd,
                            updated_at,
                            pinned: false,
                        });
                    }
                }
                let _ = events_tx.send(AcpEvent::SessionList(sessions));
            }
            Some(PendingKind::SessionPrompt) => {
                let stop_reason = result
                    .get("stopReason")
                    .and_then(Value::as_str)
                    .unwrap_or("end_turn")
                    .to_string();
                let _ = events_tx.send(AcpEvent::PromptFinished { stop_reason });
            }
            Some(PendingKind::SetMode(mode_id)) => {
                let _ = events_tx.send(AcpEvent::ModeChanged(mode_id));
            }
            Some(PendingKind::SetModel(model_id)) => {
                let _ = events_tx.send(AcpEvent::ModelChanged(model_id));
            }
            Some(PendingKind::SetEffort) | None => {}
        }
    }
}

fn emit_session_ready(
    fallback_id: Option<String>,
    result: &Value,
    events_tx: &mpsc::UnboundedSender<AcpEvent>,
    backend: crate::orbit::backend::BackendKind,
) {
    use crate::orbit::backend::BackendKind;

    let session_id = result
        .get("sessionId")
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .or(fallback_id)
        .unwrap_or_else(|| "session".to_string());

    let (modes, current_mode) = if backend == BackendKind::Kimi {
        let modes = result
            .pointer("/modes/availableModes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|mode| {
                Some(ModeOption {
                    // Orbit's mode ids, so `current_mode` and saved modes match the list.
                    id: crate::orbit::modes::normalize_mode(backend, mode.get("id")?.as_str()?).to_string(),
                    name: mode.get("name")?.as_str()?.to_string(),
                    description: mode
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                })
            })
            .collect::<Vec<_>>();
        let modes = if modes.is_empty() {
            crate::orbit::modes::modes_for(backend)
        } else {
            modes
        };
        let current = result
            .pointer("/modes/currentModeId")
            .and_then(Value::as_str)
            .map(|mode| crate::orbit::modes::normalize_mode(backend, mode).to_string());
        (modes, current)
    } else {
        (crate::orbit::modes::standard_orbit_modes(), None)
    };

    let mut models = Vec::new();
    let mut current_model = result
        .pointer("/models/currentModelId")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    if let Some(arr) = result
        .pointer("/models/availableModels")
        .and_then(Value::as_array)
    {
        for m in arr {
            let id = m
                .get("modelId")
                .or_else(|| m.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let name = m.get("name").and_then(Value::as_str).unwrap_or(id);
            let description = m
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            models.push(ModelOption {
                id: id.to_string(),
                name: name.to_string(),
                description: description.to_string(),
                efforts: m.get("efforts").and_then(Value::as_array).into_iter().flatten()
                    .filter_map(|value| value.as_str().map(str::to_owned)).collect(),
                restricted: m.get("restricted").and_then(Value::as_bool).unwrap_or(false),
                images: None,
            });
        }
    }
    if backend == BackendKind::Kimi {
        let (config_models, config_current) = super::kimi::config_models(result);
        if !config_models.is_empty() {
            models = config_models;
        }
        if config_current.is_some() {
            current_model = config_current;
        }
    }

    let _ = events_tx.send(AcpEvent::SessionReady {
        session_id,
        modes,
        current_mode,
        models,
        current_model,
    });
}

/// The transcript event for an agent's update; its images become files the conversation shows.
fn decode_update(update: &Value) -> Option<AcpEvent> {
    if update["sessionUpdate"] == "agent_message_chunk"
        && let Some(image) = crate::orbit::images::from_acp(&update["content"])
    {
        return Some(AcpEvent::AgentMessageChunk(image));
    }
    super::transcript::decode(update).map(|event| match event {
        AcpEvent::UserMessageChunk(text) => AcpEvent::UserMessageChunk(crate::orbit::images::restore(&text)),
        event => event,
    })
}

/// A raw message for the log: its start, if it carries a file.
pub(crate) fn log_payload(line: &str) -> String {
    const MAX: usize = 64 * 1024;
    if line.len() <= MAX {
        return line.to_owned();
    }
    let end = (0..=2048).rev().find(|&i| line.is_char_boundary(i)).unwrap_or(0);
    format!("{}… ({} KB)", &line[..end], line.len() / 1024)
}

fn extract_plan_event(update: &Value, event: &AcpEvent) -> Option<AcpEvent> {
    let (AcpEvent::ToolCall(payload) | AcpEvent::ToolCallUpdate(payload)) = event else {
        return None;
    };
    let name = update
        .get("name")
        .and_then(Value::as_str)
        .or(payload.title.as_deref());
    let entries = parse_plan_from_tool_value(name, update.get("rawInput"))
        .or_else(|| parse_plan_from_tool(name, payload.raw_input.as_deref()))?;
    Some(AcpEvent::PlanUpdate(entries))
}

fn handle_session_update(params: &Value, events_tx: &mpsc::UnboundedSender<AcpEvent>) {
    let Some(update) = params.get("update") else {
        return;
    };
    if let Some(event) = decode_update(update) {
        let extra_plan = extract_plan_event(update, &event);
        let _ = events_tx.send(event);
        if let Some(plan) = extra_plan {
            let _ = events_tx.send(plan);
        }
        return;
    }
    let kind = update.get("sessionUpdate").and_then(Value::as_str).unwrap_or_default();
    match kind {
        "current_mode_update" => {
            if let Some(mode_id) = update.get("currentModeId").and_then(Value::as_str) {
                let _ = events_tx.send(AcpEvent::ModeChanged(mode_id.to_string()));
            }
        }
        // Kimi's: the levels follow the model.
        "config_option_update" => {
            let (models, _) = super::kimi::config_models(update);
            if !models.is_empty() {
                let _ = events_tx.send(AcpEvent::ModelsUpdated(models));
            }
        }
        "available_commands_update" => {
            let mut cmds = Vec::new();
            if let Some(arr) = update.get("availableCommands").and_then(Value::as_array) {
                for c in arr {
                    let name = c
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let description = c
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if !name.is_empty() {
                        cmds.push(SlashCommandInfo { name, description });
                    }
                }
            }
            let _ = events_tx.send(AcpEvent::CommandsUpdated(cmds));
        }
        "usage_update" | "token_usage" => {
            let used = update
                .get("usedTokens")
                .or_else(|| update.get("used"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let max = update
                .get("maxTokens")
                .or_else(|| update.get("limit"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if used > 0 {
                let _ = events_tx.send(AcpEvent::UsageUpdated {
                    used_tokens: used,
                    max_tokens: max,
                    turn_cost: None,
                    tokens_per_sec: None,
                });
            }
        }
        _ => {}
    }
}

pub(super) fn parse_tool_payload(update: &Value) -> ToolUpdatePayload {
    let tool_call_id = update
        .get("toolCallId")
        .and_then(Value::as_str)
        .unwrap_or("tool")
        .to_string();
    let title = update
        .get("title")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let kind = update
        .get("kind")
        .and_then(Value::as_str)
        .map(|s| ToolCallKind::from_str_opt(Some(s)));
    let status = update
        .get("status")
        .and_then(Value::as_str)
        .map(|s| ToolCallStatus::from_str_opt(Some(s)));
    let raw_input = update.get("rawInput").filter(|value| !value.is_null()).map(pretty_json_compact);

    let mut raw_output = update.get("rawOutput").filter(|value| !value.is_null()).map(pretty_json_compact);
    let mut diff_preview = None;
    if let Some(content) = update.get("content") {
        let extracted = extract_content_text(content);
        if extracted.starts_with("--- ") {
            diff_preview = Some(extracted);
        } else if !extracted.is_empty() && raw_output.is_none() {
            raw_output = Some(extracted);
        }
    }

    let mut locations = Vec::new();
    if let Some(arr) = update.get("locations").and_then(Value::as_array) {
        for loc in arr {
            if let Some(path) = loc.get("path").and_then(Value::as_str) {
                if let Some(line) = loc.get("line").and_then(Value::as_u64) {
                    locations.push(format!("{path}:{line}"));
                } else {
                    locations.push(path.to_string());
                }
            }
        }
    }

    let parent_id = update
        .get("parentToolCallId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    ToolUpdatePayload {
        tool_call_id,
        title,
        kind,
        status,
        raw_input,
        raw_output,
        diff_preview,
        locations,
        parent_id,
    }
}

fn parse_permission_request(rpc_id: Value, params: Option<&Value>) -> Option<PermissionRequest> {
    let params = params?;
    let session_id = params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let tc = params.get("toolCall")?;
    let tool_call_id = tc
        .get("toolCallId")
        .and_then(Value::as_str)
        .unwrap_or("tool")
        .to_string();
    let tc_name = tc.get("name").and_then(Value::as_str);
    let title = if let Some(name) = tc_name
        .filter(|n| n.eq_ignore_ascii_case("ask_question") || n.eq_ignore_ascii_case("askuserquestion"))
    {
        name.to_string()
    } else {
        tc.get("title")
            .or(tc.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("Tool call")
            .to_string()
    };
    let kind = ToolCallKind::from_str_opt(tc.get("kind").and_then(Value::as_str));
    let raw_input = tc
        .get("rawInput")
        .map(pretty_json_compact)
        .unwrap_or_default();
    let summary = if let Some(cmd) = tc
        .pointer("/rawInput/CommandLine")
        .or_else(|| tc.pointer("/rawInput/command"))
        .and_then(Value::as_str)
    {
        cmd.to_string()
    } else if let Some(path) = tc
        .pointer("/rawInput/Path")
        .or_else(|| tc.pointer("/rawInput/path"))
        .and_then(Value::as_str)
    {
        path.to_string()
    } else {
        title.clone()
    };

    let mut options = Vec::new();
    if let Some(arr) = params.get("options").and_then(Value::as_array) {
        for o in arr {
            let option_id = o
                .get("optionId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let name = o
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&option_id)
                .to_string();
            let kind = o
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("allow_once")
                .to_string();
            if !option_id.is_empty() {
                options.push(PermissionOption {
                    option_id,
                    name,
                    kind,
                });
            }
        }
    }

    Some(PermissionRequest {
        card_id: PermissionRequest::next_card_id(),
        rpc_id,
        session_id,
        tool_call_id,
        title,
        kind,
        summary,
        raw_input,
        options,
    })
}
