//! Orbit Deck's agent/session logic (lifted from agytui `src/main.rs`): backend start/switch,
//! prompts, slash commands, palette and picker actions, pause/rollover, remote bridge.
//! The terminal UI, key handling and CLI parsing were removed; `core.rs` drives these.
#![allow(dead_code, clippy::too_many_arguments)]

use crate::orbit::acp::{AcpClient, AcpEvent, AcpPool, SessionSummary};
use crate::orbit::backend::{
    discover_agy_sessions, discover_claude_sessions, discover_codex_sessions,
    discover_local_sessions, run_agy_subcommand, AgentClient, BackendKind,
    ClaudeClient, CodexClient, LocalClient, LocalRuntimeManager, ResumeMode,
};
use crate::orbit::checkpoint::{
    clear_paused_state_file, load_paused_state,
    mark_all_active_halted, save_last_layout, save_paused_state,
};
use crate::orbit::remote::{peer_ops, RemoteCommand, RemoteEvent, RemotePhoneClient, RemoteServer, RemoteSnapshot};
use crate::orbit::agents::AgentRegistry;
use crate::orbit::state::{
    AppState, ConnectionState, FocusPane, PickerKind, PickerOption, QueuedPrompt, RolloverPhase,
    SecondaryPane, SidebarSection, StreamItem,
};
use std::sync::atomic::{AtomicU64, Ordering};
use crate::orbit::{cloud, modes, sync};
use crate::orbit::acp::PermissionRequest;
use crate::orbit::question;
use crate::orbit::session_meta;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

#[derive(Clone)]
pub struct BinPaths {
    pub agy: String,
    pub claude: String,
    pub codex: String,
    pub kimi: String,
    pub remote_port: u16,
    pub remote_token: String,
    pub local_rt: std::sync::Arc<LocalRuntimeManager>,
    pub acp_pool: std::sync::Arc<AcpPool>,
    pub(crate) sessions: watch::Sender<Vec<SessionSummary>>,
    pub(crate) agents: watch::Sender<AgentRegistry>,
}

impl BinPaths {
    /// Orbit Deck's CLI defaults (`--agy-bin agy`, `--claude-bin claude`, ...).
    pub fn defaults(ollama_url: &str) -> Self {
        let agents = AgentRegistry::detect_fast("agy", "claude", "codex", "kimi", ollama_url);
        Self {
            agy: "agy".to_string(),
            claude: "claude".to_string(),
            codex: "codex".to_string(),
            kimi: "kimi".to_string(),
            remote_port: 8787,
            remote_token: String::new(),
            local_rt: std::sync::Arc::new(LocalRuntimeManager::new(ollama_url.to_string())),
            acp_pool: std::sync::Arc::new(AcpPool::new("agy".to_string())),
            sessions: watch::Sender::new(Vec::new()),
            agents: watch::Sender::new(agents),
        }
    }
}

pub(crate) async fn start_backend_session(
    bins: &BinPaths,
    cwd: &str,
    resume: &ResumeMode,
    acp_tx: mpsc::UnboundedSender<AcpEvent>,
    state: &mut AppState,
) -> Option<AgentClient> {
    start_backend_session_inner(bins, cwd, resume, acp_tx, state, false).await
}

fn worker_events(
    state: &mut AppState,
    tab_events: mpsc::UnboundedSender<AcpEvent>,
) -> mpsc::UnboundedSender<AcpEvent> {
    state.worker_generation = state.worker_generation.wrapping_add(1);
    let generation = state.worker_generation;
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if tab_events
                .send(AcpEvent::WorkerEvent { generation, event: Box::new(event) })
                .is_err()
            {
                break;
            }
        }
    });
    tx
}

async fn start_backend_session_inner(
    bins: &BinPaths,
    cwd: &str,
    resume: &ResumeMode,
    acp_tx: mpsc::UnboundedSender<AcpEvent>,
    state: &mut AppState,
    keep_local_slot: bool,
) -> Option<AgentClient> {
    let acp_tx = worker_events(state, acp_tx);
    state.connection = ConnectionState::Connecting;
    state.error_banner = None;
    state.agent_name = state.backend.label().to_string();
    let initial_model = state.new_session_settings.as_ref()
        .map(|(model, _)| model.clone()).filter(|model| !model.is_empty());
    let initial_mode = state.new_session_settings.as_ref()
        .map(|(_, mode)| mode.clone())
        .or_else(|| state.config.preferred_mode_for(state.backend))
        .map(|m| modes::normalize_mode(state.backend, &m))
        .unwrap_or_else(|| modes::default_mode_for(state.backend));
    state.modes = modes::modes_for(state.backend);
    state.current_mode = initial_mode.to_string();
    if state.remote_peer {
        state.remote_peer = false;
        state.peer_link = None;
        state.limits = std::mem::take(&mut state.local_limits);
        state.peer_url.clear();
        state.peer_workspace.clear();
        state.sessions.clone_from(&bins.sessions.borrow());
    }
    state.order_sessions();

    // Start / acquire the backend client FIRST so process boot and handshake overlap with
    // loading any saved transcript from disk.
    let client = match state.backend {
        backend if crate::orbit::direct_chat::wants(backend, resume) => Some(AgentClient::Direct(
            crate::orbit::direct_chat::DirectClient::start(backend, resume, initial_model.as_deref(), cwd, acp_tx),
        )),
        BackendKind::Agy => {
            if let Some((c, init_info)) = bins.acp_pool.take(acp_tx.clone()).await {
                bins.acp_pool.prewarm();
                if let Some((agent_name, agent_version)) = init_info {
                    let _ = acp_tx.send(AcpEvent::Connected {
                        agent_name,
                        agent_version,
                    });
                }
                Some(AgentClient::Agy(c))
            } else {
                match AcpClient::spawn(&bins.agy, cwd, acp_tx) {
                    Ok(c) => {
                        if let Err(e) = c.initialize().await {
                            state.connection = ConnectionState::Error;
                            state.error_banner = Some(format!("ACP initialize failed: {e}"));
                            None
                        } else {
                            bins.acp_pool.prewarm();
                            Some(AgentClient::Agy(c))
                        }
                    }
                    Err(e) => {
                        state.connection = ConnectionState::Error;
                        state.error_banner = Some(format!(
                            "{e}. Make sure `agy` is on PATH, or press Alt+1…4 to switch to Claude Code."
                        ));
                        None
                    }
                }
            }
        }
        BackendKind::Claude => {
            let initial_model = initial_model.or_else(|| state.config.default_model_for(BackendKind::Claude));
            match ClaudeClient::spawn(&bins.claude, cwd, initial_model.as_deref(), Some(initial_mode), resume, acp_tx) {
                Ok(c) => Some(AgentClient::Claude(c)),
                Err(e) => {
                    state.connection = ConnectionState::Error;
                    state.error_banner = Some(format!(
                        "{e}. Make sure `claude` is on PATH, or press Alt+1…4 to switch engines."
                    ));
                    None
                }
            }
        }
        BackendKind::Kimi => match AcpClient::spawn_kimi(&bins.kimi, cwd, acp_tx) {
            Ok(c) => {
                if let Err(e) = c.initialize().await {
                    state.connection = ConnectionState::Error;
                    state.error_banner = Some(format!("Kimi ACP initialize failed: {e}"));
                    None
                } else {
                    Some(AgentClient::Agy(c))
                }
            }
            Err(e) => {
                state.connection = ConnectionState::Error;
                state.error_banner = Some(format!(
                    "{e}. Install Kimi Code in Settings > Accounts, or enable its direct API."
                ));
                None
            }
        }
        BackendKind::Codex => {
            state.models.clear();
            let initial_model = initial_model.or_else(|| state.config.default_model_for(BackendKind::Codex));
            let codex = CodexClient::start(
                bins.codex.clone(),
                cwd.to_string(),
                initial_model.as_deref(),
                Some(initial_mode),
                resume,
                acp_tx,
            );
            Some(AgentClient::Codex(codex))
        }
        BackendKind::Local => {
            if !keep_local_slot {
                let ready = bins.local_rt.acquire_fast(acp_tx.clone()).await;
                if !ready {
                    state.set_toast("Local LLM: starting Ollama / coder on demand");
                }
            }
            let local = LocalClient::start(
                state.config.ollama_url.clone(),
                cwd.to_string(),
                Some(initial_mode),
                resume,
                acp_tx,
            );
            Some(AgentClient::Local(local))
        }
    };

    if let ResumeMode::ResumeId(id) = resume {
        super::session_journal::restore_async(state, id).await;
    }

    client
}

pub(crate) async fn switch_backend(
    target: BackendKind,
    resume: &ResumeMode,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
) {
    // A peer tab keeps its link: the other agent starts over there.
    if state.remote_peer && matches!(client, Some(AgentClient::RemotePhone(_))) {
        if matches!(resume, ResumeMode::Fresh) {
            peer_ops::switch_agent(state, client, target);
        }
        return;
    }
    let was_local = matches!(client.as_ref(), Some(AgentClient::Local(_)));
    let can_recycle_agy = state.backend == BackendKind::Agy
        && !state.turn_active
        && state.pending_permission.is_none();
    if let Some(old) = client.take() {
        match old {
            AgentClient::Agy(acp) if can_recycle_agy => {
                // Recycle synchronously before starting the target so Agy->Agy switches
                // immediately reuse the warm language-server-connected process.
                bins.acp_pool.recycle(acp).await;
            }
            other => {
                tokio::spawn(async move {
                    other.shutdown_quietly().await;
                });
            }
        }
    }
    let keep_local_slot =
        was_local && target == BackendKind::Local && !crate::orbit::direct_chat::wants(target, resume);
    if was_local && !keep_local_slot {
        let local_rt = bins.local_rt.clone();
        tokio::spawn(async move {
            let _ = local_rt.release().await;
        });
    }
    super::session_journal::flush_async(state).await;
    super::session_journal::reset(state);
    state.set_backend(target);
    state.config.backend = target;
    state.config.save();
    state.items.clear();
    state.queued_prompts.clear();
    state.tools.clear();
    state.plan.clear();
    state.subagents.clear();
    state.background_tasks.clear();
    state.pending_permission = None;
    state.permission_queue.clear();
    state.reset_usage();
    state.turn_active = false;
    state.local_status = None;
    state.session_id = None;
    state.opening_session_id = match resume {
        ResumeMode::ResumeId(id) => Some(id.clone()),
        _ => None,
    };

    let cwd_clone = state.cwd.clone();
    *client = start_backend_session_inner(
        bins,
        &cwd_clone,
        resume,
        acp_tx.clone(),
        state,
        keep_local_slot,
    )
    .await;
    state.set_toast(format!("Switched engine to {}", target.label()));
}

pub(crate) async fn open_secondary_tile(
    backend: BackendKind,
    cwd: String,
    resume: &ResumeMode,
    bins: &BinPaths,
    state: &mut AppState,
    sec_client: &mut Option<AgentClient>,
    sec_acp_tx: mpsc::UnboundedSender<AcpEvent>,
) {
    let was_local = matches!(sec_client.as_ref(), Some(AgentClient::Local(_)));
    if let Some(old) = sec_client.take() {
        old.shutdown().await;
    }
    if was_local {
        let _ = bins.local_rt.release().await;
    }
    let mut pane = SecondaryPane::new(backend, cwd.clone());
    let spawned = match backend {
        backend if crate::orbit::direct_chat::wants(backend, resume) => Some(AgentClient::Direct(
            crate::orbit::direct_chat::DirectClient::start(backend, resume, None, &cwd, sec_acp_tx),
        )),
        BackendKind::Agy => match AcpClient::spawn(&bins.agy, &cwd, sec_acp_tx) {
            Ok(c) => {
                if let Err(e) = c.initialize().await {
                    pane.connection = ConnectionState::Error;
                    pane.error_banner = Some(format!("ACP init failed: {e}"));
                    None
                } else {
                    Some(AgentClient::Agy(c))
                }
            }
            Err(e) => {
                pane.connection = ConnectionState::Error;
                pane.error_banner = Some(e.to_string());
                None
            }
        },
        BackendKind::Claude => {
            let initial_model = state.config.default_model_for(BackendKind::Claude);
            match ClaudeClient::spawn(&bins.claude, &cwd, initial_model.as_deref(), None, resume, sec_acp_tx) {
                Ok(c) => Some(AgentClient::Claude(c)),
                Err(e) => {
                    pane.connection = ConnectionState::Error;
                    pane.error_banner = Some(e.to_string());
                    None
                }
            }
        }
        BackendKind::Kimi => match AcpClient::spawn_kimi(&bins.kimi, &cwd, sec_acp_tx) {
            Ok(c) => match c.initialize().await {
                Ok(()) => Some(AgentClient::Agy(c)),
                Err(e) => {
                    pane.connection = ConnectionState::Error;
                    pane.error_banner = Some(format!("Kimi ACP init failed: {e}"));
                    None
                }
            },
            Err(e) => {
                pane.connection = ConnectionState::Error;
                pane.error_banner = Some(e.to_string());
                None
            }
        }
        BackendKind::Codex => {
            let initial_model = state.config.default_model_for(BackendKind::Codex);
            Some(AgentClient::Codex(CodexClient::start(
                bins.codex.clone(),
                cwd,
                initial_model.as_deref(),
                None,
                resume,
                sec_acp_tx,
            )))
        }
        BackendKind::Local => {
            let _ = bins.local_rt.acquire().await;
            Some(AgentClient::Local(LocalClient::start(
                state.config.ollama_url.clone(),
                cwd,
                None,
                resume,
                sec_acp_tx,
            )))
        }
    };
    *sec_client = spawned;
    state.split_pane = Some(pane);
    state.active_tile = 1;
    save_last_layout(state);
}

pub(crate) async fn close_secondary_tile(
    state: &mut AppState,
    sec_client: &mut Option<AgentClient>,
    bins: &BinPaths,
) {
    let was_local = matches!(sec_client.as_ref(), Some(AgentClient::Local(_)));
    if let Some(old) = sec_client.take() {
        old.shutdown().await;
    }
    if was_local && bins.local_rt.release().await {
        state.set_toast("Local LLM stopped · GPU VRAM freed");
    }
    state.split_pane = None;
    state.active_tile = 0;
    save_last_layout(state);
}

fn cancel_permissions(
    pending: &mut Option<PermissionRequest>,
    queued: &mut std::collections::VecDeque<PermissionRequest>,
    client: &Option<AgentClient>,
) {
    for req in pending.take().into_iter().chain(queued.drain(..)) {
        if let Some(c) = client {
            let _ = c.respond_permission(req.rpc_id, None, &req.raw_input);
        }
    }
}

pub(crate) async fn halt_active_agent(
    state: &mut AppState,
    client: &Option<AgentClient>,
    sec_client: &Option<AgentClient>,
) {
    if state.active_tile == 1
        && let Some(sec) = &mut state.split_pane {
            if let (Some(c), Some(sid)) = (sec_client.as_ref(), sec.session_id.as_deref()) {
                let _ = c.session_cancel(sid);
            }
            cancel_permissions(&mut sec.pending_permission, &mut sec.permission_queue, sec_client);
            sec.turn_active = false;
            for item in &mut sec.items {
                if let StreamItem::Assistant { streaming, .. } = item {
                    *streaming = false;
                }
            }
            mark_all_active_halted(&mut sec.tools, &mut sec.subagents);
            sec.items.push(StreamItem::SystemNote {
                text: "Agent halted by user (Alt+X / /halt).".to_string(),
                is_error: false,
            });
            state.set_toast("Halted Pane 2 agent");
            return;
        }

    if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
        let _ = c.session_cancel(sid);
    }
    let _ = clear_queued_prompts(state, client, &None).await;
    cancel_permissions(&mut state.pending_permission, &mut state.permission_queue, client);
    let elapsed = state.turn_started_at.map(|t| t.elapsed().as_secs_f32());
    state.turn_active = false;
    state.local_status = None;
    state.rollover = RolloverPhase::Idle;
    for item in &mut state.items {
        if let StreamItem::Assistant {
            streaming,
            elapsed_secs,
            ..
        } = item
            && *streaming {
                *streaming = false;
                if elapsed_secs.is_none() {
                    *elapsed_secs = elapsed;
                }
            }
    }
    mark_all_active_halted(&mut state.tools, &mut state.subagents);
    state.items.push(StreamItem::SystemNote {
        text: "Agent halted by user (Alt+X / /halt).".to_string(),
        is_error: false,
    });
    state.set_toast("Halted active agent");
}

pub(crate) async fn start_rollover_macro(
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    state.rollover = RolloverPhase::WritingHandoff {
        backend: state.backend,
        cwd: state.cwd.clone(),
        model: state.current_model.clone(),
        mode: state.current_mode.clone(),
    };
    state.set_toast("Rollover 1/3: Writing handoff…");
    let prompt = "/handoff Write a complete handoff file to ~/.gemini/handoffs/ so a fresh session can immediately pick up this work.".to_string();
    send_prompt_to_active_backend(prompt, state, client, remote_srv).await;
}

pub(crate) async fn pause_all_work(
    state: &mut AppState,
    client: &Option<AgentClient>,
    sec_client: &Option<AgentClient>,
) {
    // 1. Halt primary pane
    state.rollover = RolloverPhase::Idle;
    if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
        let _ = c.session_cancel(sid);
    }
    let _ = clear_queued_prompts(state, client, &None).await;
    cancel_permissions(&mut state.pending_permission, &mut state.permission_queue, client);
    state.turn_active = false;
    mark_all_active_halted(&mut state.tools, &mut state.subagents);

    // 2. Halt secondary tiled pane if open
    if let Some(sec) = &mut state.split_pane {
        if let (Some(c), Some(sid)) = (sec_client.as_ref(), sec.session_id.as_deref()) {
            let _ = c.session_cancel(sid);
        }
        cancel_permissions(&mut sec.pending_permission, &mut sec.permission_queue, sec_client);
        sec.turn_active = false;
        mark_all_active_halted(&mut sec.tools, &mut sec.subagents);
    }

    // 3. Save full checkpoint JSON + human-readable handoff markdown
    match save_paused_state(state) {
        Ok(snap) => {
            state.paused = true;
            state.paused_handoff_path = if snap.handoff_path.is_empty() {
                None
            } else {
                Some(snap.handoff_path.clone())
            };
            save_last_layout(state);
            state.items.push(StreamItem::SystemNote {
                text: format!(
                    "Paused all work ({} pane(s)) & saved snapshot to {}",
                    snap.panes.len(),
                    snap.handoff_path
                ),
                is_error: false,
            });
            state.set_toast("All work paused & saved (Alt+Z to resume)");
        }
        Err(e) => {
            state.error_banner = Some(format!("Failed to save pause snapshot: {e}"));
        }
    }
}

pub(crate) async fn resume_paused_work(
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    sec_client: &mut Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
    sec_acp_tx: &mpsc::UnboundedSender<AcpEvent>,
) {
    let Some(snap) = load_paused_state() else {
        state.paused = false;
        state.set_toast("No saved pause checkpoint found");
        return;
    };

    state.paused = false;
    let handoff = snap.handoff_path.clone();

    if let Some(p1) = snap.panes.first() {
        if !p1.draft_input.is_empty() {
            state.input_lines = p1.draft_input.lines().map(ToString::to_string).collect();
            if state.input_lines.is_empty() {
                state.input_lines.push(String::new());
            }
            state.cursor_row = state.input_lines.len() - 1;
            state.cursor_col = state.input_lines[state.cursor_row].chars().count();
        }
        if p1.backend != state.backend {
            let r = p1
                .session_id
                .clone()
                .map(ResumeMode::ResumeId)
                .unwrap_or(ResumeMode::ContinueLatest);
            switch_backend(p1.backend, &r, state, client, bins, acp_tx).await;
        }
    }

    if let Some(p2) = snap.panes.get(1)
        && state.split_pane.is_none() {
            let r = p2
                .session_id
                .clone()
                .map(ResumeMode::ResumeId)
                .unwrap_or(ResumeMode::ContinueLatest);
            open_secondary_tile(
                p2.backend,
                p2.cwd.clone(),
                &r,
                bins,
                state,
                sec_client,
                sec_acp_tx.clone(),
            )
            .await;
        }

    clear_paused_state_file();
    state.paused_handoff_path = None;
    let resume_prompt = if !handoff.is_empty() {
        format!("/pickup {handoff} Resume the paused work, including any interrupted steps, skills, and subagents.")
    } else {
        "Resume the paused work from where we stopped, including any interrupted steps, skills, and subagents.".to_string()
    };
    send_prompt_to_active_backend(resume_prompt, state, client, remote_srv).await;
    state.set_toast("Resumed paused workspace");
}

static NEXT_QUEUE_ID: AtomicU64 = AtomicU64::new(1);
static QUEUE_ID_PREFIX: std::sync::LazyLock<u64> = std::sync::LazyLock::new(|| {
    getrandom::u64().unwrap_or_else(|_| chrono::Utc::now().timestamp_micros().unsigned_abs())
});

pub(crate) fn next_queue_id() -> String {
    format!("q_{:x}_{}", *QUEUE_ID_PREFIX, NEXT_QUEUE_ID.fetch_add(1, Ordering::Relaxed))
}

fn queue_edit_ids(state: &AppState) -> Vec<Option<String>> {
    state.queued_prompts.iter().map(|q| (!q.steered).then(|| q.id.clone())).collect()
}

pub(crate) async fn broadcast_queue(state: &AppState, remote_srv: &Option<RemoteServer>) {
    if let Some(srv) = remote_srv.as_ref() {
        let queued = state.queued_prompts.iter().map(|q| q.text.clone()).collect();
        srv.update_queue(state.session_id.as_deref().unwrap_or("live"), queued, queue_edit_ids(state)).await;
    }
}

pub(crate) async fn edit_queued_prompt(
    id: &str, text: String, state: &mut AppState, remote_srv: &Option<RemoteServer>,
) -> Result<(), &'static str> {
    edit_queued_prompt_with_persist(id, text, state, remote_srv, None).await
}

pub(super) async fn edit_queued_prompt_with_persist(
    id: &str,
    text: String,
    state: &mut AppState,
    remote_srv: &Option<RemoteServer>,
    persist: Option<&super::session_journal::PersistWorker>,
) -> Result<(), &'static str> {
    if text.trim().is_empty() {
        return Err("Message cannot be blank");
    }
    let Some(index) = state.queued_prompts.iter().position(|q| q.id == id && !q.steered) else {
        return Err("Message is no longer editable");
    };
    let original = std::mem::replace(&mut state.queued_prompts[index].text, text);
    super::session_journal::persist_queue(state);
    let saved = match persist {
        Some(worker) => worker.save_queue_and_wait(state).await,
        None => super::session_journal::flush_queue_async(state).await,
    };
    if !saved {
        state.queued_prompts[index].text = original;
        super::session_journal::persist_queue(state);
        return Err("Couldn't save queued message");
    }
    broadcast_queue(state, remote_srv).await;
    Ok(())
}

/// Queues a prompt sent while a turn is running (1:1 with `agy-pocket/bridge/server.mjs` `_enqueue`).
/// Claude takes a steered message in after its current step without stopping; other agents wait
/// until the current turn finishes and then drain the queue in FIFO order.
pub(crate) async fn enqueue_prompt(
    text: String,
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    let id = next_queue_id();
    let mut steered = false;
    let all_steered = state.queued_prompts.iter().all(|q| q.steered);
    if state.turn_active
        && state.backend == BackendKind::Claude
        && all_steered
        && let Some(AgentClient::Claude(c)) = client.as_ref()
        && c.replays_user_messages()
        && c.send_steered_message(&id, &text).is_ok()
    {
        steered = true;
    }
    state.queued_prompts.push(QueuedPrompt { id, text, steered });
    super::session_journal::persist_queue(state);
    broadcast_queue(state, remote_srv).await;
}

/// Claude echoed a steered message (`isReplay: true`): move it from the queue into the transcript.
pub(crate) async fn deliver_queued_prompt(
    id: &str,
    state: &mut AppState,
    remote_srv: &Option<RemoteServer>,
) {
    let Some(pos) = state.queued_prompts.iter().position(|q| q.id == id) else {
        return;
    };
    let item = state.queued_prompts.remove(pos);
    state.push_user_message(item.text.clone());
    super::session_journal::record(state, &AcpEvent::UserMessageChunk(item.text.clone()));
    super::session_journal::persist_queue(state);
    broadcast_queue(state, remote_srv).await;
    if let Some(srv) = remote_srv.as_ref() {
        srv.push_history(json!({
            "sessionUpdate": "user_message",
            "content": { "type": "text", "text": item.text }
        }))
        .await;
        srv.broadcast_json(json!({
            "type": "acp:prompt_started",
            "sessionId": state.session_id.as_deref().unwrap_or("live"),
            "text": item.text
        }));
    }
}

/// Starts the next queued prompt after a turn ends (`server.mjs` `_drainQueue`).
pub(crate) async fn drain_queued_prompt(
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    // A peer drains its own queue.
    if state.remote_peer || state.turn_active || state.queued_prompts.is_empty() {
        return;
    }
    let next = state.queued_prompts.remove(0);
    super::session_journal::persist_queue(state);
    broadcast_queue(state, remote_srv).await;
    dispatch_prompt_now(next.text, state, client, remote_srv).await;
}

/// Drops all queued prompts (Stop / Halt). Marks Claude for restart if it already held a steered
/// message (`server.mjs` `_clearQueue`).
pub(crate) async fn clear_queued_prompts(
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) -> bool {
    if state.queued_prompts.is_empty() {
        return false;
    }
    let had_steered = state.queued_prompts.iter().any(|q| q.steered);
    state.queued_prompts.clear();
    if had_steered
        && let Some(AgentClient::Claude(c)) = client.as_ref()
    {
        c.mark_restart_after_turn();
    }
    super::session_journal::persist_queue(state);
    broadcast_queue(state, remote_srv).await;
    had_steered
}

pub(crate) async fn send_prompt_to_active_backend(
    text: String,
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    if state.remote_peer && state.session_id.is_some() {
        if state.turn_active || !state.queued_prompts.is_empty() {
            peer_ops::queue_prompt(state, client, &text);
        } else {
            dispatch_prompt_now(text, state, client, remote_srv).await;
        }
        return;
    }
    if state.turn_active
        || (state.connection == ConnectionState::Connecting
            && state.session_id.is_none()
            && client.is_some())
    {
        enqueue_prompt(text, state, client, remote_srv).await;
        return;
    }
    if !state.queued_prompts.is_empty() {
        enqueue_prompt(text, state, client, remote_srv).await;
        drain_queued_prompt(state, client, remote_srv).await;
        return;
    }
    dispatch_prompt_now(text, state, client, remote_srv).await;
}

pub(crate) async fn dispatch_prompt_now(
    text: String,
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    state.push_user_message(text.clone());
    if let Some(srv) = remote_srv.as_ref() {
        srv.push_history(json!({
            "sessionUpdate": "user_message",
            "content": { "type": "text", "text": text }
        }))
        .await;
        srv.broadcast_json(json!({
            "type": "acp:prompt_started",
            "sessionId": state.session_id.as_deref().unwrap_or("live"),
            "text": text
        }));
    }
    if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
        let (auto_title, custom_prompt) = state.title_override.take().unwrap_or_else(|| {
            let prompt = state.config.title_prompt.trim();
            (
                state.config.auto_title,
                (!prompt.is_empty()).then(|| prompt.to_owned()),
            )
        });
        if let AgentClient::RemotePhone(peer) = c {
            if let Err(e) = peer.session_prompt_with_title(
                sid,
                &text,
                auto_title,
                custom_prompt.as_deref(),
            ) {
                state.mark_last_user_undelivered();
                state.error_banner = Some(format!("Failed to send prompt: {e}"));
                state.turn_active = false;
            }
            return;
        }
        // Inject the lightweight in-memory `[Acrux runtime]` note once on the first turn of a
        // fresh local session without mutating the user's visible/persisted message.
        let use_inline_note = !state.remote_peer
            && !state.runtime_context_sent
            && !c.skips_inline_note()
            && state.items.len() <= 1;
        state.runtime_context_sent = true;
        // The local coder must reply with one JSON object, so it can't put a title first.
        let want_model_title = auto_title
            && !state.remote_peer
            && !state.runs_local_coder()
            && !state.model_title_requested
            && !state.manual_title_set
            && state.items.len() <= 1
            && (state.provisional_title || state.current_session_is_placeholder());
        let mut prefixes = Vec::new();
        if use_inline_note {
            prefixes.push(crate::orbit::runtime_env::runtime_note());
        }
        if want_model_title {
            state.model_title_requested = true;
            state.title_filter_armed = true;
            prefixes.push(crate::orbit::title::build_instruction(
                custom_prompt.as_deref().unwrap_or(""),
            ));
        }
        let wire_text = if prefixes.is_empty() {
            text.clone()
        } else {
            format!("{}\n\n{text}", prefixes.join("\n\n"))
        };
        c.set_codex_effort(codex_effort(state)).await;
        if let Err(e) = c.session_prompt(sid, &wire_text).await {
            state.title_filter_armed = false;
            state.mark_last_user_undelivered();
            state.error_banner = Some(format!("Failed to send prompt: {e}"));
            state.turn_active = false;
        } else {
            super::session_journal::record(state, &AcpEvent::UserMessageChunk(text));
        }
    } else {
        state.mark_last_user_undelivered();
        state.set_toast("Offline preview — message not seen by agent (/reconnect)");
        state.turn_active = false;
    }
}

pub(crate) async fn resend_unseen_messages(
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    let unseen = state.unseen_user_messages();
    if unseen.is_empty() {
        state.set_toast("No unseen messages to send");
        return;
    }
    let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.clone()) else {
        state.set_toast("Still offline — run /reconnect then press Alt+Enter");
        return;
    };

    let indices: Vec<usize> = unseen.iter().map(|(i, _)| *i).collect();
    let combined = unseen
        .iter()
        .map(|(_, t)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");

    state.set_user_delivered(&indices, true);
    state.turn_active = true;
    state.randomize_thinking_anim();
    state.turn_started_at = Some(std::time::Instant::now());
    state.fixed_turn_elapsed_secs = None;
    state.stream_auto_follow = true;
    state.error_banner = None;

    if let Some(srv) = remote_srv.as_ref() {
        srv.broadcast_json(json!({
            "type": "acp:prompt_started",
            "sessionId": sid,
            "text": combined
        }));
    }

    c.set_codex_effort(codex_effort(state)).await;
    if let Err(e) = c.session_prompt(&sid, &combined).await {
        state.set_user_delivered(&indices, false);
        state.error_banner = Some(format!("Failed to resend: {e}"));
        state.turn_active = false;
    } else {
        super::session_journal::record(state, &AcpEvent::UserMessageChunk(combined));
        let n = indices.len();
        state.set_toast(format!(
            "Sent {} unseen message{}",
            n,
            if n == 1 { "" } else { "s" }
        ));
    }
}

pub(crate) fn answer_permission(
    state: &mut AppState,
    client: &Option<AgentClient>,
    preferred_kinds: &[&str],
) {
    // "Allow" can't answer a question: only the card's picks can.
    if state.pending_permission.as_ref().is_some_and(|r| !question::questions(r).is_empty())
        && preferred_kinds.first().is_some_and(|k| k.starts_with("allow"))
    {
        state.set_toast("Pick an answer in the question card");
        return;
    }
    let Some(req) = &state.pending_permission else {
        return;
    };
    // Never substitute the first option: a missing denial could become an approval.
    let Some(option) = req.find_option(preferred_kinds) else {
        state.set_toast("Choose an available response in the permission card");
        return;
    };
    if let Some(c) = client.as_ref() {
        let _ = c.respond_permission(req.rpc_id.clone(), Some(&option.option_id), &req.raw_input);
    }
    state.set_toast(format!("{}: {}", req.title, option.name));
    state.advance_permission_queue();
}

/// Answers the pending question with the picks made in its card.
pub(crate) fn answer_question(state: &mut AppState, client: &Option<AgentClient>, answers: &[(String, Vec<String>)]) {
    if state.pending_permission.as_ref().is_none_or(|r| question::questions(r).is_empty()) {
        return;
    }
    let Some(req) = state.pending_permission.take() else {
        return;
    };
    if let Some(c) = client.as_ref() {
        let input = question::answered_input(&req.raw_input, answers);
        let _ = c.respond_permission(req.rpc_id, Some("allow_once"), &input);
    }
    state.set_toast("Answers sent");
    state.advance_permission_queue();
}

/// Answers the pending request with one of its own options (Antigravity's `ask_question`).
pub(crate) fn choose_option(state: &mut AppState, client: &Option<AgentClient>, option_id: &str) {
    let Some(req) = state.pending_permission.take() else {
        return;
    };
    if let Some(c) = client.as_ref() {
        let _ = c.respond_permission(req.rpc_id, Some(option_id), &req.raw_input);
    }
    state.set_toast("Answer sent");
    state.advance_permission_queue();
}

pub(crate) async fn run_palette_action(
    id: &str,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    sec_client: &mut Option<AgentClient>,
    remote_srv: &mut Option<RemoteServer>,
    pending_agy_resume: &mut ResumeMode,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
    sec_acp_tx: &mpsc::UnboundedSender<AcpEvent>,
    remote_tx: &mpsc::UnboundedSender<RemoteEvent>,
) {
    state.show_palette = false;
                match id {
                    "open_settings" => {
                        state.show_settings = true;
                        state.settings_editing = false;
                    }
                    "show_keybinds" => {
                        state.show_keybinds = true;
                        state.keybinds_scroll = 0;
                    }
                    "open_setup" => {
                        state.agent_registry = AgentRegistry::detect(
                            &bins.agy,
                            &bins.claude,
                            &bins.codex,
                            &bins.kimi,
                            &state.config.ollama_url,
                        );
                        state.show_setup = true;
                    }
                    "halt_agent" => halt_active_agent(state, client, sec_client).await,
                    "resend_unseen" => resend_unseen_messages(state, client, remote_srv).await,
                    "sync_all" => {
                        let cfg = state.config.clone();
                        state.set_toast("Syncing Cloud, Claude & Gemini…");
                        if let Ok(rep) = tokio::task::spawn_blocking(move || sync::sync_all(&cfg)).await {
                            state.items.push(StreamItem::SystemNote {
                                text: format!("{}\n{}", rep.summary, rep.details),
                                is_error: !rep.ok,
                            });
                            state.set_toast(rep.summary);
                        }
                    }
                    "rollover_session" => start_rollover_macro(state, client, remote_srv).await,
                    "toggle_pause" => {
                        if state.paused || load_paused_state().is_some() {
                            resume_paused_work(
                                state,
                                client,
                                sec_client,
                                remote_srv,
                                bins,
                                acp_tx,
                                sec_acp_tx,
                            )
                            .await;
                        } else {
                            pause_all_work(state, client, sec_client).await;
                        }
                    }
                    "toggle_split" => {
                        if state.split_pane.is_some() {
                            close_secondary_tile(state, sec_client, bins).await;
                        } else {
                            let next_bk = state.backend.toggle();
                            let cwd = state.cwd.clone();
                            open_secondary_tile(
                                next_bk,
                                cwd,
                                &ResumeMode::Fresh,
                                bins,
                                state,
                                sec_client,
                                sec_acp_tx.clone(),
                            )
                            .await;
                        }
                    }
                    "switch_tile" => {
                        if state.split_pane.is_some() {
                            state.active_tile = if state.active_tile == 0 { 1 } else { 0 };
                        }
                    }
                    "switch_backend" => state.open_picker(PickerKind::Backend),
                    "pick_model" => state.open_picker(PickerKind::Model),
                    "pick_mode" => state.open_picker(PickerKind::Mode),
                    "pick_effort" => state.open_picker(PickerKind::Effort),
                    "pick_workspace" => state.open_picker(PickerKind::Workspace),
                    "pick_session" => state.open_picker(PickerKind::Session),
                    "toggle_remote" => {
                        toggle_remote_server(bins, state, remote_srv, remote_tx.clone()).await;
                    }
                    "new_session" => {
                        execute_slash_command("/new", state, client, sec_client, remote_srv, pending_agy_resume, bins, acp_tx, sec_acp_tx, remote_tx).await;
                    }
                    "toggle_theme" => state.toggle_theme(),
                    "toggle_sidebar" => state.toggle_sidebar(),
                    "toggle_inspector" => state.toggle_inspector(),
                    "toggle_log" => state.show_acp_log = !state.show_acp_log,
                    "cycle_model" => state.open_picker(PickerKind::Model),
                    "cycle_mode" => state.open_picker(PickerKind::Mode),
                    "cycle_effort" => state.open_picker(PickerKind::Effort),
                    "agy_models" => {
                        execute_slash_command("/models", state, client, sec_client, remote_srv, pending_agy_resume, bins, acp_tx, sec_acp_tx, remote_tx).await;
                    }
                    "agy_agents" => {
                        execute_slash_command("/agents", state, client, sec_client, remote_srv, pending_agy_resume, bins, acp_tx, sec_acp_tx, remote_tx).await;
                    }
                    "agy_mcp" => {
                        execute_slash_command("/mcp", state, client, sec_client, remote_srv, pending_agy_resume, bins, acp_tx, sec_acp_tx, remote_tx).await;
                    }
                    "agy_plugins" => {
                        execute_slash_command("/plugins", state, client, sec_client, remote_srv, pending_agy_resume, bins, acp_tx, sec_acp_tx, remote_tx).await;
                    }
                    "toggle_thought" => state.toggle_last_thought(),
                    "reconnect" => {
                        execute_slash_command("/reconnect", state, client, sec_client, remote_srv, pending_agy_resume, bins, acp_tx, sec_acp_tx, remote_tx).await;
                    }
                    "clear_stream" => {
                        execute_slash_command("/clear", state, client, sec_client, remote_srv, pending_agy_resume, bins, acp_tx, sec_acp_tx, remote_tx).await;
                    }
                    "quit" => state.should_quit = true,
                    _ => {}
                }
}


pub(crate) async fn apply_picker_choice(
    kind: PickerKind,
    chosen: Option<PickerOption>,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
    pending_agy_resume: &mut ResumeMode,
) {
    state.active_picker = None;
            if let Some(opt) = chosen {
                match kind {
                    PickerKind::Model => apply_model_selection(&opt.id, &opt.label, state, client).await,
                    PickerKind::Mode => apply_mode_selection(&opt.id, &opt.label, state, client, bins, acp_tx).await,
                    PickerKind::Effort => {
                        choose_effort(state, client, &opt.label);
                    }
                    PickerKind::Backend => {
                        if let Some(target) = BackendKind::parse(&opt.id)
                            && target != state.backend {
                                switch_backend(
                                    target,
                                    &ResumeMode::Fresh,
                                    state,
                                    client,
                                    bins,
                                    acp_tx,
                                )
                                .await;
                            }
                    }
                    PickerKind::Workspace => {
                        switch_workspace(opt.id, state, client, bins, acp_tx).await;
                    }
                    PickerKind::Session => {
                        if let Some(session) = state.sessions.iter().find(|s| s.key() == opt.id).cloned() {
                            resume_listed_session(session, state, client, bins, acp_tx, pending_agy_resume).await;
                        }
                    }
                }
            }
}


/// The combined session list, newest first, as in Orbit mobile's drawer.
pub(crate) fn listed_sessions() -> Vec<SessionSummary> {
    const LIMIT: usize = 40;
    let metadata = session_meta::SessionMeta::load();
    let mut list = Vec::new();
    for (backend, mut sessions) in [
        (BackendKind::Agy, discover_agy_sessions("", LIMIT)),
        (BackendKind::Claude, discover_claude_sessions("", LIMIT)),
        (BackendKind::Codex, discover_codex_sessions(LIMIT)),
        (BackendKind::Local, discover_local_sessions(LIMIT)),
    ] {
        metadata.apply(backend, &mut sessions);
        list.extend(sessions);
    }
    match super::session_store::catalog() {
        Ok(stored) => {
            for row in stored {
                if !list.iter().any(|session| session.matches(row.backend, Some(&row.id))) {
                    list.push(row);
                }
            }
        }
        Err(error) => eprintln!("Couldn't load saved Acrux sessions: {error}"),
    }
    metadata.apply_all(&mut list);
    list.sort_by_key(|s| std::cmp::Reverse(s.updated_ms));
    list
}

/// Resume a row in a single-session frontend such as Meissa.
async fn resume_listed_session(
    session: crate::orbit::acp::SessionSummary,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
    pending_agy_resume: &mut ResumeMode,
) {
    if session.matches(state.backend, state.session_id.as_deref()) {
        return;
    }
    if state.remote_peer {
        if let Some(AgentClient::RemotePhone(peer)) = client {
            match peer.session_history(&session.id) {
                Ok(()) => {
                    state.handle_acp_event(AcpEvent::PeerCreated(session));
                }
                Err(error) => state.set_toast(format!("Open session failed: {error}")),
            }
        }
        return;
    }
    if !state.agent_registry.is_installed(session.backend) {
        state.set_toast(format!("{} is unavailable", session.backend.label()));
        return;
    }
    if state.is_working() || state.pending_permission.is_some() {
        state.set_toast("Finish or stop the active session before switching");
        return;
    }
    if std::path::Path::new(&session.cwd).is_dir() {
        state.cwd = session.cwd;
    }
    let resume = ResumeMode::ResumeId(session.id);
    if matches!(session.backend, BackendKind::Agy | BackendKind::Kimi) {
        *pending_agy_resume = resume.clone();
    }
    switch_backend(session.backend, &resume, state, client, bins, acp_tx).await;
}

/// Sidebar rename: through the bridge on a phone tab (its own session list), else in Acrux's
/// session file (`persist` is off for demo tabs, which only change what they show).
pub(crate) fn rename_session(state: &mut AppState, client: &Option<AgentClient>, persist: bool, backend: BackendKind, id: &str, title: &str) -> Option<String> {
    let title = session_meta::clean_title(title);
    if title.is_empty() {
        state.set_toast("Session title cannot be empty");
        return None;
    }
    if let Some(AgentClient::RemotePhone(pc)) = client {
        match pc.session_rename(id, &title) {
            Ok(()) => state.set_toast("Session renamed"),
            Err(e) => state.set_toast(format!("Rename failed: {e}")),
        }
        return None;
    }
    let stored = if persist { session_meta::rename(backend, id, &title) } else { Ok(title) };
    match stored {
        Ok(title) => {
            if let Some(s) = state.sessions.iter_mut().find(|s| s.matches(backend, Some(id))) {
                s.title.clone_from(&title);
            }
            if backend == state.backend && state.session_id.as_deref() == Some(id) {
                state.manual_title_set = true;
                state.provisional_title = false;
            }
            state.set_toast("Session renamed");
            Some(title)
        }
        Err(e) => {
            state.set_toast(e);
            None
        }
    }
}

/// Sidebar delete: takes the session off the list (the agent's own history stays, as in Orbit's
/// bridge). A phone tab asks the bridge.
pub(crate) fn delete_session(state: &mut AppState, client: &Option<AgentClient>, persist: bool, backend: BackendKind, id: &str) -> bool {
    if let Some(AgentClient::RemotePhone(pc)) = client {
        match pc.session_delete(id) {
            Ok(()) => state.set_toast("Session deleted"),
            Err(e) => state.set_toast(format!("Delete failed: {e}")),
        }
        return false;
    }
    let stored = if persist { session_meta::remove(backend, id) } else { Ok(()) };
    match stored {
        Ok(()) => {
            state.sessions.retain(|s| !s.matches(backend, Some(id)));
            state.sidebar_index = state.sidebar_index.min(state.sessions.len().saturating_sub(1));
            state.set_toast("Session deleted");
            true
        }
        Err(e) => {
            state.set_toast(e);
            false
        }
    }
}

/// The effort a Codex turn runs with: the chosen one if the model supports it, else the middle
/// level the selector shows. A model missing from the catalog only gets the common levels.
fn codex_effort(state: &AppState) -> Option<String> {
    if state.backend != BackendKind::Codex {
        return None;
    }
    let chosen = state.current_effort().to_ascii_lowercase();
    let levels = state.models.iter()
        .find(|model| model.id == state.current_model)
        .map(|model| &model.efforts)
        .filter(|levels| !levels.is_empty());
    let Some(levels) = levels else {
        return Some(match chosen.as_str() {
            "low" | "high" => chosen,
            _ => "medium".to_owned(),
        });
    };
    let selected = levels.iter()
        .find(|level| level.eq_ignore_ascii_case(&chosen))
        .unwrap_or(&levels[(levels.len() - 1) / 2]);
    Some(selected.to_ascii_lowercase())
}

/// Sets the effort; a peer tab also tells the linked computer.
fn choose_effort(state: &mut AppState, client: &Option<AgentClient>, level: &str) -> bool {
    let set = state.set_effort(level);
    if set && state.remote_peer {
        peer_ops::set_effort(state, client);
    }
    set
}

pub(crate) async fn switch_workspace(
    raw_path: String,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
) {
    if state.remote_peer {
        peer_ops::set_cwd(state, client, raw_path);
        return;
    }
    let expanded = if let Some(rest) = raw_path.strip_prefix('~') {
        if let Some(home) = dirs::home_dir() {
            let trimmed = rest.trim_start_matches(['/', '\\']);
            home.join(trimmed).to_string_lossy().to_string()
        } else {
            raw_path
        }
    } else {
        raw_path
    };
    let p = std::path::PathBuf::from(&expanded);
    let resolved = if p.is_absolute() {
        p
    } else {
        std::path::Path::new(&state.cwd).join(p)
    };
    if !resolved.is_dir() {
        state.set_toast(format!("Folder not found: {}", resolved.display()));
        return;
    }
    let ws = resolved.to_string_lossy().to_string();
    state.cwd = ws.clone();
    state.config.push_workspace(&ws);
    state.config.save();
    if !state.workspaces.iter().any(|w| w.eq_ignore_ascii_case(&ws)) {
        state.workspaces.insert(0, ws.clone());
    }
    state.items.clear();
    if state.backend == BackendKind::Agy {
        if let Some(c) = client.as_ref() {
            let _ = c.session_new(&ws).await;
            let _ = c.session_list(&ws).await;
        }
    } else {
        switch_backend(state.backend, &ResumeMode::Fresh, state, client, bins, acp_tx).await;
    }
    save_last_layout(state);
    state.set_toast(format!("Workspace: {}", state.workspace_short_name()));
}

pub(crate) async fn apply_model_selection(
    model_id: &str,
    model_name: &str,
    state: &mut AppState,
    client: &Option<AgentClient>,
) {
    let model_id = if state.backend == BackendKind::Claude {
        crate::orbit::backend::resolve_claude_model(model_id)
    } else {
        model_id
    };
    state.current_model = model_id.to_string();
    // Apply per-model saved default effort if configured (a linked computer keeps its own)
    let eff = state.config.effort_for_model(model_id);
    if !state.remote_peer && let Some(idx) = state
        .effort_levels
        .iter()
        .position(|e| e.eq_ignore_ascii_case(&eff))
    {
        state.effort_idx = idx;
    }
    if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
        let resolved = crate::orbit::backend::resolve_live_model_id(
            &state.models,
            model_id,
            state.current_effort(),
        );
        state.current_model = resolved.clone();
        let _ = c.session_set_model(sid, &resolved).await;
    } else {
        let mode = state
            .new_session_settings
            .as_ref()
            .map(|(_, m)| m.clone())
            .unwrap_or_else(|| state.current_mode.clone());
        state.new_session_settings = Some((model_id.to_string(), mode));
    }
    state.set_toast(format!("Model: {model_name} (effort: {})", state.current_effort()));
}

/// Immediately approves a non-question permission request when the session is in an Orbit
/// auto-approve mode (`server.mjs` `session/request_permission` + `can_use_tool`). Returns true
/// when handled so the caller skips queuing an approval card.
pub(crate) fn try_auto_approve_permission(
    req: &PermissionRequest,
    state: &AppState,
    client: &Option<AgentClient>,
) -> bool {
    if modes::is_question_permission(req) || !modes::auto_approves(state.backend, &state.current_mode) {
        return false;
    }
    match client.as_ref() {
        Some(AgentClient::Claude(c)) => {
            let _ = c.respond_permission(req.rpc_id.clone(), Some("allow_once"), &req.raw_input);
            true
        }
        Some(AgentClient::Agy(c)) => {
            let Some(opt) = modes::pick_auto_allow_option(&req.options) else {
                return false;
            };
            let _ = c.respond_permission(req.rpc_id.clone(), Some(&opt.option_id));
            true
        }
        _ => false,
    }
}

/// Approves any already-pending non-question permission requests after switching into `auto`
/// (`server.mjs` `_autoApprovePendingPermissions`).
pub(crate) fn auto_approve_pending_permissions(
    state: &mut AppState,
    client: &Option<AgentClient>,
) {
    if !modes::auto_approves(state.backend, &state.current_mode) {
        return;
    }
    let mut queued = std::collections::VecDeque::new();
    if let Some(req) = state.pending_permission.take() {
        queued.push_back(req);
    }
    queued.append(&mut state.permission_queue);
    let mut kept = std::collections::VecDeque::new();
    for req in queued {
        if !try_auto_approve_permission(&req, state, client) {
            kept.push_back(req);
        }
    }
    state.pending_permission = kept.pop_front();
    state.permission_queue = kept;
}

/// Restarts the persistent Claude worker with the current Orbit mode & model, resuming its
/// Claude session if one has started (Claude only allows `bypassPermissions` from launch).
pub(crate) async fn restart_claude_worker(
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
) {
    let resume = match client.as_ref() {
        Some(AgentClient::Claude(c)) => match c.claude_session_id() {
            Some(sid) if !sid.is_empty() && sid != "claude-live" => ResumeMode::ResumeId(sid),
            _ => ResumeMode::Fresh,
        },
        _ => ResumeMode::Fresh,
    };
    if let Some(old) = client.take() {
        match old {
            AgentClient::Claude(c) => c.shutdown_quietly().await,
            other => other.shutdown().await,
        }
    }
    let events = worker_events(state, acp_tx.clone());
    let model = (!state.current_model.is_empty()).then_some(state.current_model.as_str());
    let mode = Some(state.current_mode.as_str());
    match ClaudeClient::spawn(&bins.claude, &state.cwd, model, mode, &resume, events) {
        Ok(c) => {
            *client = Some(AgentClient::Claude(c));
        }
        Err(e) => {
            state.connection = ConnectionState::Error;
            state.error_banner = Some(format!("Failed to restart Claude Code: {e}"));
        }
    }
}

pub(crate) async fn apply_mode_selection(
    mode_id: &str,
    mode_name: &str,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
) {
    let next_mode = modes::normalize_mode(state.backend, mode_id);
    let label = if mode_name.is_empty() || mode_name.eq_ignore_ascii_case(mode_id) {
        modes::mode_label(state.backend, next_mode)
    } else {
        mode_name.to_string()
    };
    state.current_mode = next_mode.to_string();
    // The direct API's `chat` must not become the CLI agent's saved mode.
    if state.config.persist_agent_mode && !matches!(client.as_ref(), Some(AgentClient::Direct(_))) {
        state.config.set_saved_mode(state.backend, next_mode);
    }
    let claude_bypass_change = matches!(
        client.as_ref(),
        Some(AgentClient::Claude(c)) if c.needs_bypass_restart(next_mode)
    );
    if claude_bypass_change && !state.turn_active {
        // Claude only allows `bypassPermissions` from launch: restart the worker while idle.
        restart_claude_worker(state, client, bins, acp_tx).await;
    } else {
        if claude_bypass_change
            && let Some(AgentClient::Claude(c)) = client.as_ref()
        {
            c.mark_restart_after_turn();
        }
        if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
            let _ = c.session_set_mode(sid, next_mode).await;
        }
    }
    auto_approve_pending_permissions(state, client);
    state.set_toast(format!("Mode: {label}"));
}

pub(crate) async fn connect_peer(
    url: &str,
    token: &str,
    workspace: &str,
    fingerprint: Option<&str>,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
) {
    if let Some(old) = client.take() {
        old.shutdown().await;
    }
    state.peer_url.clear();
    state.peer_workspace.clear();
    state.peer_link = None;
    state.peer = Default::default();
    if !state.remote_peer {
        state.local_limits = std::mem::take(&mut state.limits);
    }
    state.limits = Default::default();
    state.queued_prompts.clear();
    state.reset_usage();
    state.items.clear();
    state.tools.clear();
    state.plan.clear();
    state.turn_active = false;
    state.local_status = None;
    state.connection = ConnectionState::Connecting;
    let events = worker_events(state, acp_tx.clone());
    match RemotePhoneClient::connect(url, token, fingerprint, events).await {
        Ok(peer) => {
            state.remote_peer = true;
            state.peer_url = url.to_owned();
            state.peer_link = Some(crate::orbit::remote::link::PeerLink::new(url, token, fingerprint));
            state.peer_workspace = workspace.to_owned();
            state.sessions.clear();
            state.background_tasks.clear();
            state.session_id = None;
            *client = Some(AgentClient::RemotePhone(peer));
            state.set_toast("Connected to Naron peer");
        }
        Err(error) => {
            if !state.remote_peer {
                state.limits = std::mem::take(&mut state.local_limits);
            }
            state.connection = ConnectionState::Error;
            state.error_banner = Some(format!(
                "{error}. Check the bridge URL and token, or use USB forwarding on port 8787."
            ));
        }
    }
}

pub(crate) fn new_peer_session(peer: &RemotePhoneClient, state: &mut AppState) {
    if let Err(error) = peer.session_new_for(
        state.backend,
        &state.peer_workspace,
        &state.current_mode,
        &state.current_model,
        state.current_effort(),
    ) {
        state.set_toast(format!("New session failed: {error}"));
    }
}

pub(crate) async fn execute_slash_command(
    cmd: &str,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    sec_client: &mut Option<AgentClient>,
    remote_srv: &mut Option<RemoteServer>,
    pending_agy_resume: &mut ResumeMode,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
    sec_acp_tx: &mpsc::UnboundedSender<AcpEvent>,
    remote_tx: &mpsc::UnboundedSender<RemoteEvent>,
) {
    if let Some(command) = super::shell_run::parse(cmd) {
        super::shell_run::start(cmd, command, state, acp_tx);
        return;
    }
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    let head = parts.first().copied().unwrap_or_default();
    let rest_args: Vec<String> = parts.iter().skip(1).map(|s| (*s).to_string()).collect();

    match head {
        "/halt" | "/stop" => {
            halt_active_agent(state, client, sec_client).await;
        }
        "/resend" => {
            resend_unseen_messages(state, client, remote_srv).await;
        }
        "/rollover" | "/handoff-new" | "/cycle-session" => {
            start_rollover_macro(state, client, remote_srv).await;
        }
        "/pause" => {
            pause_all_work(state, client, sec_client).await;
        }
        "/unpause" => {
            resume_paused_work(
                state,
                client,
                sec_client,
                remote_srv,
                bins,
                acp_tx,
                sec_acp_tx,
            )
            .await;
        }
        "/split" => {
            let target = rest_args
                .first()
                .and_then(|s| BackendKind::parse(s))
                .unwrap_or_else(|| state.backend.toggle());
            let cwd = state.cwd.clone();
            open_secondary_tile(
                target,
                cwd,
                &ResumeMode::Fresh,
                bins,
                state,
                sec_client,
                sec_acp_tx.clone(),
            )
            .await;
            state.set_toast(format!("Opened 2nd tiled pane ({})", target.label()));
        }
        "/unsplit" => {
            close_secondary_tile(state, sec_client, bins).await;
            state.set_toast("Closed 2nd tiled pane");
        }
        "/new" => {
            if let Some(AgentClient::RemotePhone(peer)) = client.as_ref() {
                new_peer_session(peer, state);
                return;
            }
            super::session_journal::reset(state);
            state.items.clear();
            state.queued_prompts.clear();
            state.tools.clear();
            state.plan.clear();
            state.subagents.clear();
            state.reset_usage();
            if state.backend == BackendKind::Claude {
                switch_backend(
                    BackendKind::Claude,
                    &ResumeMode::Fresh,
                    state,
                    client,
                    bins,
                    acp_tx,
                )
                .await;
            } else if let Some(c) = client.as_ref() {
                let _ = c.session_new(&state.cwd).await;
            }
            state.set_toast("Started new session");
        }
        "/continue" => {
            if state.backend == BackendKind::Claude {
                switch_backend(
                    BackendKind::Claude,
                    &ResumeMode::ContinueLatest,
                    state,
                    client,
                    bins,
                    acp_tx,
                )
                .await;
                state.set_toast("Continuing latest Claude Code session");
            } else if let Some(c) = client.as_ref() {
                state.items.clear();
                *pending_agy_resume = ResumeMode::ContinueLatest;
                let _ = c.session_list(&state.cwd).await;
                state.set_toast("Loading latest Antigravity session…");
            }
        }
        "/resume" => {
            let sid = rest_args.first().cloned().unwrap_or_default();
            if sid.is_empty() {
                state.open_picker(PickerKind::Session);
            } else if matches!(state.backend, BackendKind::Claude | BackendKind::Codex) {
                switch_backend(
                    state.backend,
                    &ResumeMode::ResumeId(sid.clone()),
                    state,
                    client,
                    bins,
                    acp_tx,
                )
                .await;
                state.set_toast(format!("Resuming {} session {sid}", state.backend.label()));
            } else if let Some(c) = client.as_ref() {
                super::session_journal::reset(state);
                state.items.clear();
                let _ = c.session_load(&sid, &state.cwd).await;
                state.set_toast(format!("Resuming {} session {sid}", state.backend.label()));
            }
        }
        "/exit" | "/quit" => {
            state.should_quit = true;
        }
        "/clear" => {
            state.items.clear();
            state.set_toast("Cleared stream");
        }
        "/theme" => state.toggle_theme(),
        "/log" => state.show_acp_log = !state.show_acp_log,
        "/backend" => {
            if let Some(target) = rest_args.first().and_then(|s| BackendKind::parse(s)) {
                switch_backend(target, &ResumeMode::Fresh, state, client, bins, acp_tx).await;
            } else {
                state.open_picker(PickerKind::Backend);
            }
        }
        "/settings" | "/config" => {
            state.show_settings = true;
            state.settings_editing = false;
        }
        "/set-default" => {
            let sub = rest_args.first().map(|s| s.to_ascii_lowercase());
            let val = rest_args.get(1).cloned().unwrap_or_default();
            match sub.as_deref() {
                Some("model") => {
                    let target_model = if val.is_empty() {
                        state.current_model.clone()
                    } else {
                        val
                    };
                    let bk = state.backend;
                    state.config.set_default_model(bk, target_model.clone());
                    state.set_toast(format!(
                        "Default {} model set to `{target_model}`",
                        bk.label()
                    ));
                }
                Some("effort") => {
                    let target_eff = if val.is_empty() {
                        state.current_effort().to_string()
                    } else {
                        val
                    };
                    let m = state.current_model.clone();
                    state.config.set_model_effort(&m, Some(&target_eff));
                    let _ = choose_effort(state, client, &target_eff);
                    state.set_toast(format!("Default effort for `{m}` set to {target_eff}"));
                }
                Some("cap") => {
                    let which = rest_args.get(1).map(|s| s.to_ascii_lowercase());
                    let num_val = rest_args.get(2).and_then(|s| parse_token_cap(s));
                    if let (Some(w), Some(n)) = (which.as_deref(), num_val) {
                        match w {
                            "agy5h" => {
                                state.config.agy_5h_cap = n;
                            }
                            "agy7d" => {
                                state.config.agy_7d_cap = n;
                            }
                            "claude5h" => {
                                state.config.claude_5h_cap = n;
                            }
                            "claude7d" => {
                                state.config.claude_7d_cap = n;
                            }
                            _ => {}
                        }
                        state.config.save();
                        state.set_toast(format!("Updated {w} cap to {n}"));
                    } else {
                        state.set_toast("Usage: /set-default cap agy5h|agy7d|claude5h|claude7d 25M");
                    }
                }
                _ => {
                    state.show_settings = true;
                    state.settings_editing = false;
                }
            }
        }
        "/workspace" | "/cd" | "/add-workspace" => {
            let raw = rest_args.join(" ");
            if raw.trim().is_empty() {
                state.open_picker(PickerKind::Workspace);
            } else {
                switch_workspace(raw, state, client, bins, acp_tx).await;
            }
        }
        "/keys" | "/help" | "/keybinds" => {
            state.show_keybinds = true;
            state.keybinds_scroll = 0;
        }
        "/setup" | "/auth" => {
            state.agent_registry = AgentRegistry::detect(
                &bins.agy,
                &bins.claude,
                &bins.codex,
                &bins.kimi,
                &state.config.ollama_url,
            );
            state.show_setup = true;
        }
        "/codex" | "/claude" | "/local" => {
            if let Some(target) = BackendKind::parse(&head[1..]).filter(|target| *target != state.backend) {
                switch_backend(target, &ResumeMode::Fresh, state, client, bins, acp_tx).await;
            }
            // The prompt as typed: its line breaks and spacing count.
            let prompt = cmd.trim_start()[head.len()..].trim();
            if !prompt.is_empty() {
                // On a peer tab the other agent's session isn't open yet: the prompt waits for it.
                if state.remote_peer && BackendKind::parse(&head[1..]) != Some(state.backend) {
                    state.peer_pending_prompt = Some(prompt.to_owned());
                } else {
                    send_prompt_to_active_backend(prompt.to_owned(), state, client, remote_srv).await;
                }
            }
        }
        "/coder" => {
            if state.backend != BackendKind::Local {
                switch_backend(BackendKind::Local, &ResumeMode::Fresh, state, client, bins, acp_tx).await;
            }
            apply_mode_selection("code", "Code", state, client, bins, acp_tx).await;
            apply_model_selection("coder", "Qwen2.5-Coder 14B", state, client).await;
            let prompt = cmd.trim_start()[head.len()..].trim();
            if !prompt.is_empty() {
                send_prompt_to_active_backend(prompt.to_owned(), state, client, remote_srv).await;
            }
        }
        "/connect-phone" | "/connect-pc" | "/connect" => {
            let url = rest_args
                .first()
                .cloned()
                .unwrap_or_else(|| "http://127.0.0.1:8787".to_string());
            let tok = rest_args.get(1).cloned().unwrap_or_default();
            connect_peer(&url, &tok, "", rest_args.get(2).map(String::as_str), state, client, acp_tx).await;
        }
        "/sync" => {
            let sub = rest_args
                .first()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "now".to_string());
            match sub.as_str() {
                "off" => {
                    state.config.auto_sync_cloud = false;
                    state.config.auto_sync_agent_setup = false;
                    state.config.save();
                    state.set_toast("Auto-sync disabled (run `/sync on` to re-enable)");
                }
                "on" => {
                    state.config.auto_sync_cloud = true;
                    state.config.auto_sync_agent_setup = true;
                    state.config.save();
                    state.set_toast("Auto-sync enabled for Cloud, Claude & Gemini");
                }
                "status" => {
                    state.items.push(StreamItem::SystemNote {
                        text: format!(
                            "Auto-sync: cloud={} ({} @ {}), agent_setup={} (claude: {}, gemini: {})",
                            state.config.auto_sync_cloud,
                            if state.config.cloud_repo_url.is_empty() {
                                "(not set)"
                            } else {
                                &state.config.cloud_repo_url
                            },
                            state.config.cloud_branch,
                            state.config.auto_sync_agent_setup,
                            state.config.claude_branch,
                            state.config.gemini_branch,
                        ),
                        is_error: false,
                    });
                }
                _ => {
                    let cfg = state.config.clone();
                    if let Ok(rep) = tokio::task::spawn_blocking(move || sync::sync_all(&cfg)).await {
                        state.items.push(StreamItem::SystemNote {
                            text: format!("{}\n{}", rep.summary, rep.details),
                            is_error: !rep.ok,
                        });
                        state.set_toast(rep.summary);
                    }
                }
            }
        }
        "/cloud" => {
            let sub = rest_args.first().map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| "list".to_string());
            match sub.as_str() {
                "repo" => {
                    let repo = rest_args.get(1).cloned().unwrap_or_default();
                    if repo.is_empty() {
                        state.items.push(StreamItem::SystemNote {
                            text: format!(
                                "Cloud repo: {} (branch: {}). Set with `/cloud repo <git-url> [branch]`.",
                                if state.config.cloud_repo_url.is_empty() { "(not set)" } else { &state.config.cloud_repo_url },
                                state.config.cloud_branch
                            ),
                            is_error: false,
                        });
                    } else {
                        let mut locations = state.config.locations();
                        let active = state.config.active_location().id;
                        if let Some(l) = locations.iter_mut().find(|l| l.id == active) {
                            l.repo_url = repo.clone();
                            if let Some(br) = rest_args.get(2) {
                                l.branch = br.clone();
                            }
                        }
                        state.config.set_locations(locations, &active);
                        state.config.save();
                        state.set_toast(format!("Cloud repo set to {repo}"));
                    }
                }
                "save" => {
                    let title = if rest_args.len() > 1 {
                        Some(rest_args[1..].join(" "))
                    } else {
                        None
                    };
                    match cloud::save_current_conversation(state, title.as_deref(), &state.config.active_location()) {
                        Ok(conv) => {
                            let repo = state.config.cloud_repo_url.clone();
                            if !repo.is_empty() {
                                let (ok, log) = cloud::sync_location(&state.config.active_location());
                                state.items.push(StreamItem::SystemNote {
                                    text: format!("Saved cloud conversation `{}` ({}) & synced:\n{log}", conv.title, conv.id),
                                    is_error: !ok,
                                });
                                state.set_toast(if ok { "Saved & synced to cloud" } else { "Saved locally (cloud push failed)" });
                            } else {
                                state.items.push(StreamItem::SystemNote {
                                    text: format!("Saved cloud conversation `{}` (`{}`). Configure `/cloud repo <git-url>` to push across PC & phone.", conv.title, conv.id),
                                    is_error: false,
                                });
                                state.set_toast("Saved to Naron Cloud");
                            }
                        }
                        Err(e) => {
                            state.items.push(StreamItem::SystemNote {
                                text: format!("Cloud save failed: {e}"),
                                is_error: true,
                            });
                        }
                    }
                }
                "sync" => {
                    let (ok, log) = cloud::sync_location(&state.config.active_location());
                    let count = cloud::list_conversations(&state.config.locations()).len();
                    state.items.push(StreamItem::SystemNote {
                        text: format!("Cloud sync ({count} conversations):\n{log}"),
                        is_error: !ok,
                    });
                    state.set_toast(if ok { format!("Cloud synced ({count})") } else { "Cloud sync failed".to_string() });
                }
                "open" | "load" => {
                    let q = rest_args.get(1).map(String::as_str).unwrap_or("");
                    match cloud::load_conversation(q, &state.config.locations()) {
                        Some(conv) => {
                            show_cloud_conversation(state, &conv);
                            if !conv.queued.is_empty() {
                                state.items.push(StreamItem::SystemNote {
                                    text: format!("Waiting messages, not sent:\n{}", conv.queued.join("\n")),
                                    is_error: false,
                                });
                            }
                        }
                        None => state.set_toast("No matching cloud conversation found"),
                    }
                }
                _ => {
                    let convs: Vec<_> =
                        cloud::list_conversations(&state.config.locations()).into_iter().map(|c| c.conversation).collect();
                    if convs.is_empty() {
                        state.items.push(StreamItem::SystemNote {
                            text: "No cloud conversations yet. Use `/cloud save`, `/cloud repo <git-url>`, `/cloud sync`, `/cloud open <id>`.".to_string(),
                            is_error: false,
                        });
                    } else {
                        let lines: Vec<String> = convs
                            .iter()
                            .take(20)
                            .map(|c| {
                                format!(
                                    "- `{}` — **{}** ({}, {} msgs, from {})",
                                    c.id,
                                    c.title,
                                    c.backend,
                                    c.messages.len(),
                                    if c.source_host.is_empty() { "local" } else { &c.source_host }
                                )
                            })
                            .collect();
                        state.items.push(StreamItem::SystemNote {
                            text: format!("Cloud conversations ({}):\n{}\n\nOpen one with `/cloud open <id>`.", convs.len(), lines.join("\n")),
                            is_error: false,
                        });
                    }
                }
            }
        }
        "/remote" => {
            match rest_args.first().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("off") | Some("stop") => {
                    stop_remote_server(state, remote_srv).await;
                    state.set_toast("Remote control stopped");
                }
                Some(answer @ ("accept" | "reject")) => match remote_srv.as_ref() {
                    Some(srv) if state.remote_pair_code.is_some() => {
                        srv.decide_pairing(answer == "accept");
                        state.remote_pair_code = None;
                    }
                    _ => state.set_toast("No device is asking to pair"),
                },
                Some("forget") => forget_devices(state),
                Some("on") | Some("start") => {
                    if remote_srv.is_none() {
                        start_remote_server(bins, state, remote_srv, remote_tx.clone()).await;
                    }
                }
                _ => {
                    toggle_remote_server(bins, state, remote_srv, remote_tx.clone()).await;
                }
            }
        }
        "/agy" => {
            if rest_args.is_empty() {
                if state.backend != BackendKind::Agy {
                    switch_backend(
                        BackendKind::Agy,
                        &ResumeMode::Fresh,
                        state,
                        client,
                        bins,
                        acp_tx,
                    )
                    .await;
                } else {
                    run_and_show_agy_cli(&bins.agy, &["help".to_string()], state).await;
                }
            } else {
                run_and_show_agy_cli(&bins.agy, &rest_args, state).await;
            }
        }
        "/models" => {
            run_and_show_agy_cli(&bins.agy, &["models".to_string()], state).await;
        }
        "/agents" => {
            run_and_show_agy_cli(&bins.agy, &["agents".to_string()], state).await;
        }
        "/mcp" => {
            let mut args = vec!["mcp".to_string()];
            if rest_args.is_empty() {
                args.push("list".to_string());
            } else {
                args.extend(rest_args);
            }
            run_and_show_agy_cli(&bins.agy, &args, state).await;
        }
        "/plugins" => {
            let mut args = vec!["plugins".to_string()];
            if rest_args.is_empty() {
                args.push("list".to_string());
            } else {
                args.extend(rest_args);
            }
            run_and_show_agy_cli(&bins.agy, &args, state).await;
        }
        "/model" => {
            if let Some(wanted) = rest_args.first() {
                if let Some(found) = state.models.iter().find(|m| {
                    m.id.eq_ignore_ascii_case(wanted)
                        || m.name.to_ascii_lowercase().contains(&wanted.to_ascii_lowercase())
                }) {
                    let id = found.id.clone();
                    let name = found.name.clone();
                    apply_model_selection(&id, &name, state, client).await;
                } else {
                    state.open_picker(PickerKind::Model);
                    state.picker_query = wanted.clone();
                }
            } else {
                state.open_picker(PickerKind::Model);
            }
        }
        "/mode" => {
            if let Some(wanted) = rest_args.first() {
                if let Some(found) = state.modes.iter().find(|m| {
                    m.id.eq_ignore_ascii_case(wanted)
                        || m.name.to_ascii_lowercase().contains(&wanted.to_ascii_lowercase())
                }) {
                    let id = found.id.clone();
                    let name = found.name.clone();
                    apply_mode_selection(&id, &name, state, client, bins, acp_tx).await;
                } else {
                    state.open_picker(PickerKind::Mode);
                    state.picker_query = wanted.clone();
                }
            } else {
                state.open_picker(PickerKind::Mode);
            }
        }
        // Mobile's `execute_command` sets the approval mode with these; an agent that doesn't
        // offer the mode (Codex, Kimi's `yolo`, the local chat) keeps its own.
        "/auto" | "/manual" | "/accept-edits" => {
            let wanted = head.trim_start_matches('/');
            if let Some(found) = state.modes.iter().find(|m| m.id == wanted) {
                let (id, name) = (found.id.clone(), found.name.clone());
                apply_mode_selection(&id, &name, state, client, bins, acp_tx).await;
            } else {
                state.set_toast(format!("{} has no {wanted} mode: /mode lists its modes", state.backend.label()));
            }
        }
        "/effort" => {
            if let Some(wanted) = rest_args.first() {
                if !choose_effort(state, client, wanted) {
                    state.open_picker(PickerKind::Effort);
                    state.picker_query = wanted.clone();
                }
            } else {
                state.open_picker(PickerKind::Effort);
            }
        }
        "/reconnect" => {
            if let Some(old) = client.take() {
                old.shutdown().await;
            }
            let reconnect_cwd = state.cwd.clone();
            *client = start_backend_session(
                bins,
                &reconnect_cwd,
                &ResumeMode::Fresh,
                acp_tx.clone(),
                state,
            )
            .await;
            state.set_toast(format!("Reconnecting {}…", state.backend.label()));
        }
        _ => {
            // Forward all agy / Claude slash commands (/goal, /plan, /compact, /boost, /swarm, /grill-me, etc.)
            send_prompt_to_active_backend(cmd.to_string(), state, client, remote_srv).await;
        }
    }
}

pub(crate) async fn run_and_show_agy_cli(agy_bin: &str, args: &[String], state: &mut AppState) {
    let label = format!("agy {}", args.join(" "));
    state.items.push(StreamItem::User {
        text: format!("/{label}"),
        timestamp: chrono::Local::now().format("%H:%M").to_string(),
        delivered: true,
    });
    match run_agy_subcommand(agy_bin, &state.cwd, args).await {
        Ok(out) => {
            state.items.push(StreamItem::Assistant {
                thought: String::new(),
                thought_expanded: false,
                thought_seconds: None,
                markdown: format!("```text\n{out}\n```"),
                streaming: false,
                elapsed_secs: None,
            });
            state.stream_auto_follow = true;
        }
        Err(e) => {
            state.items.push(StreamItem::SystemNote {
                text: format!("{label} failed: {e}"),
                is_error: true,
            });
        }
    }
}

pub(crate) async fn activate_sidebar_selection(
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    sec_client: &mut Option<AgentClient>,
    remote_srv: &mut Option<RemoteServer>,
    pending_agy_resume: &mut ResumeMode,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
    sec_acp_tx: &mpsc::UnboundedSender<AcpEvent>,
    remote_tx: &mpsc::UnboundedSender<RemoteEvent>,
) {
    match state.sidebar_section {
        SidebarSection::Workspaces => {
            if let Some(ws) = state.workspaces.get(state.sidebar_index).cloned() {
                state.cwd = ws.clone();
                state.config.push_workspace(&ws);
                state.config.save();
                state.items.clear();
                if state.backend == BackendKind::Claude {
                    switch_backend(
                        BackendKind::Claude,
                        &ResumeMode::Fresh,
                        state,
                        client,
                        bins,
                        acp_tx,
                    )
                    .await;
                } else if let Some(c) = client.as_ref() {
                    let _ = c.session_new(&ws).await;
                    let _ = c.session_list(&ws).await;
                }
                state.set_toast(format!("Workspace: {}", state.workspace_short_name()));
            }
        }
        SidebarSection::Sessions => {
            if let Some(sess) = state.sessions.get(state.sidebar_index).cloned() {
                resume_listed_session(sess, state, client, bins, acp_tx, pending_agy_resume).await;
            }
        }
        SidebarSection::Backend => {
            state.open_picker(PickerKind::Backend);
        }
        SidebarSection::Models => {
            state.open_picker(PickerKind::Model);
        }
        SidebarSection::Modes => {
            state.open_picker(PickerKind::Mode);
        }
        SidebarSection::Commands => {
            if let Some(cmd) = state.slash_commands.get(state.sidebar_index).cloned() {
                let full = format!("/{}", cmd.name);
                execute_slash_command(
                    &full,
                    state,
                    client,
                    sec_client,
                    remote_srv,
                    pending_agy_resume,
                    bins,
                    acp_tx,
                    sec_acp_tx,
                    remote_tx,
                )
                .await;
            }
        }
    }
    state.focus = FocusPane::Composer;
}

pub(crate) async fn start_remote_server(
    bins: &BinPaths,
    state: &mut AppState,
    remote_srv: &mut Option<RemoteServer>,
    remote_tx: mpsc::UnboundedSender<RemoteEvent>,
) {
    let snap = build_remote_snapshot(state);
    let remote_bins = crate::orbit::remote::RemoteBins {
        agy: bins.agy.clone(),
        claude: bins.claude.clone(),
        codex: bins.codex.clone(),
        ..Default::default()
    };
    match RemoteServer::start(bins.remote_port, bins.remote_token.clone(), snap, remote_bins, remote_tx).await {
        Ok(srv) => {
            let url = srv.lan_url.clone();
            state.remote_url = Some(url.clone());
            state.remote_link = Some(srv.pairing_link());
            state.remote_clients = 0;
            *remote_srv = Some(srv);
            state.set_toast(format!("Remote control listening on {url}"));
        }
        Err(e) => {
            state.error_banner = Some(format!("Remote control failed: {e}"));
        }
    }
}

async fn stop_remote_server(state: &mut AppState, remote_srv: &mut Option<RemoteServer>) {
    if let Some(srv) = remote_srv.take() {
        srv.stop().await;
    }
    state.remote_url = None;
    state.remote_link = None;
    state.remote_pair_code = None;
    state.remote_clients = 0;
}

/// Revokes every linked device, sharing or not.
pub(crate) fn forget_devices(state: &mut AppState) {
    let forgotten = crate::config_dir()
        .ok_or_else(|| "Cannot locate the bridge configuration directory".to_owned())
        .and_then(|dir| crate::orbit::remote::devices::forget_all(&dir));
    match forgotten {
        Ok(()) => state.set_toast("Forgot every linked device"),
        Err(error) => state.error_banner = Some(error),
    }
}

pub(crate) async fn toggle_remote_server(
    bins: &BinPaths,
    state: &mut AppState,
    remote_srv: &mut Option<RemoteServer>,
    remote_tx: mpsc::UnboundedSender<RemoteEvent>,
) {
    if remote_srv.is_some() {
        stop_remote_server(state, remote_srv).await;
        state.set_toast("Mobile remote control stopped");
    } else {
        start_remote_server(bins, state, remote_srv, remote_tx).await;
    }
}

pub(crate) fn build_remote_snapshot(state: &AppState) -> RemoteSnapshot {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "orbit-host".to_string());
    let available_modes = state
        .modes
        .iter()
        .map(|m| json!({ "id": m.id, "name": m.name, "description": m.description }))
        .collect();
    let available_models = state
        .models
        .iter()
        .map(|m| json!({
            "modelId": m.id, "id": m.id, "name": m.name, "description": m.description,
            "efforts": m.efforts, "restricted": m.restricted,
        }))
        .collect();
    let pending_permissions = state.pending_permission.iter().map(permission_json).collect();

    let session_title = state
        .session_id
        .as_deref()
        .and_then(|id| state.sessions.iter().find(|s| s.matches(state.backend, Some(id))))
        .map(|s| s.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| state.workspace_short_name());

    RemoteSnapshot {
        host,
        cwd: state.cwd.clone(),
        session_id: state
            .session_id
            .clone()
            .unwrap_or_else(|| "live".to_string()),
        session_title,
        backend_name: state.backend.label().to_string(),
        backend_id: state.backend.short_label().to_string(),
        model_id: state.current_model.clone(),
        mode_id: state.current_mode.clone(),
        effort: state.current_effort().to_string(),
        acp_running: state.connection == ConnectionState::Connected,
        available_modes,
        available_models,
        pending_permissions,
        history_events: Vec::new(),
        queued_prompts: state.queued_prompts.iter().map(|q| q.text.clone()).collect(),
        queue_edit_ids: queue_edit_ids(state),
        limits: state.limits.clone(),
        available: [BackendKind::Agy, BackendKind::Claude, BackendKind::Codex, BackendKind::Kimi, BackendKind::Local]
            .into_iter()
            .filter(|_| !state.agent_registry.statuses.is_empty())
            .map(|kind| (kind, state.agent_registry.is_installed(kind)))
            .collect(),
    }
}

pub(crate) async fn mirror_event_to_remote(
    ev: &AcpEvent,
    state: &AppState,
    remote_srv: &Option<RemoteServer>,
) {
    let Some(srv) = remote_srv.as_ref() else {
        return;
    };
    let sid = state.session_id.as_deref().unwrap_or("live");
    match ev {
        AcpEvent::AgentMessageChunk(text) => {
            let upd = json!({
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": text }
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::AgentThoughtChunk(text) => {
            let upd = json!({
                "sessionUpdate": "agent_thought_chunk",
                "content": { "type": "text", "text": text }
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::ToolCall(tc) => {
            let upd = json!({
                "sessionUpdate": "tool_call",
                "toolCallId": tc.tool_call_id,
                "title": tc.title.as_deref().unwrap_or("Tool"),
                "status": "in_progress"
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::ToolCallUpdate(tc) => {
            let upd = json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": tc.tool_call_id,
                "status": tc.status.map(|s| s.label().to_ascii_lowercase()).unwrap_or_else(|| "completed".to_string()),
                "rawOutput": tc.raw_output
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::PlanUpdate(entries) => {
            let upd = json!({
                "sessionUpdate": "plan",
                "entries": entries.iter().map(|e| json!({
                    "content": e.content,
                    "status": e.status.as_str(),
                })).collect::<Vec<_>>()
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::FilesChanged(files) => {
            let upd = json!({ "sessionUpdate": "files_changed", "files": files });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::PermissionRequested(req) => {
            srv.broadcast_json(json!({ "type": "acp:permission_request", "permission": permission_json(req) }));
        }
        AcpEvent::LocalStatus(status) if state.backend == BackendKind::Local => {
            if let Some(phase) = crate::orbit::remote::phase_event(sid, status) {
                srv.broadcast_json(phase);
            }
        }
        AcpEvent::PromptFinished { stop_reason } => {
            if state.used_tokens > 0 || state.tokens_per_sec.is_some() {
                srv.broadcast_json(json!({ "type": "session:usage", "sessionId": sid, "usage": {
                    "inputTokens": state.input_tokens,
                    "outputTokens": state.output_tokens,
                    "cacheReadTokens": state.cached_tokens,
                    "turns": state.turn_count,
                    "contextTokens": state.used_tokens,
                    "contextWindow": state.max_tokens,
                    "costUsd": state.cost_usd,
                    "tokensPerSec": state.tokens_per_sec,
                }}));
            }
            srv.broadcast_json(json!({
                "type": "acp:prompt_finished",
                "sessionId": sid,
                "stopReason": stop_reason
            }));
        }
        _ => {}
    }
}

/// A pending request as the phone link sends it.
fn permission_json(p: &PermissionRequest) -> Value {
    let mut value = json!({
        "rpcId": p.rpc_id,
        "sessionId": p.session_id,
        "toolCall": { "toolCallId": p.tool_call_id, "title": p.title, "kind": p.kind.label() },
        "options": p.options.iter().map(|o| json!({
            "optionId": o.option_id,
            "name": o.name,
            "kind": o.kind
        })).collect::<Vec<_>>()
    });
    question::describe(p, &mut value);
    value
}

pub(crate) async fn handle_remote_command(
    rcmd: RemoteCommand,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
) {
    match rcmd {
        RemoteCommand::PairRequest { code } => {
            state.set_toast(format!("A device wants to pair. Code {code}: check it in Settings > Bridges"));
            state.remote_pair_code = Some(code);
        }
        RemoteCommand::PairEnded { linked, link } => {
            state.remote_pair_code = None;
            state.remote_link = Some(link);
            state.set_toast(if linked { "Device paired" } else { "Pairing ended without linking" });
        }
        RemoteCommand::ClientCountChanged(n) => {
            state.remote_clients = n;
            if n > 0 {
                state.set_toast(format!("agy-pocket phone connected ({n})"));
            } else {
                state.set_toast("agy-pocket phone disconnected");
            }
        }
        // Or this tab's next save would undo what the phone just set.
        RemoteCommand::ReloadConfig => state.config = crate::orbit::config::AppConfig::load(),
        RemoteCommand::Prompt { text, auto_title, title_prompt } => {
            state.title_override = auto_title.map(|enabled| (enabled, title_prompt));
            send_prompt_to_active_backend(text, state, client, remote_srv).await;
        }
        RemoteCommand::EditQueued { session_id, id, text, result } => {
            let outcome = if session_id == state.session_id.as_deref().unwrap_or("live") {
                edit_queued_prompt(&id, text, state, remote_srv).await
            } else {
                Err("Message is no longer editable")
            };
            let _ = result.send(outcome);
        }
        RemoteCommand::NewSession { cwd, backend, mode, model, effort } => {
            if let Some(dir) = cwd
                && std::path::Path::new(&dir).is_dir() {
                    state.cwd = dir;
                }
            state.items.clear();
            state.tools.clear();
            state.plan.clear();
            let changed = backend.is_some_and(|target| target != state.backend);
            if let Some(target) = backend {
                state.set_backend(target);
            }
            if !effort.is_empty() {
                state.set_effort(&effort);
            }
            if !model.is_empty() || !mode.is_empty() {
                let mode = if mode.is_empty() { modes::default_mode_for(state.backend).to_owned() } else { mode };
                state.new_session_settings = Some((model, mode));
            }
            state.session_id = None;
            state.reset_usage();
            match client.as_ref() {
                Some(c @ AgentClient::Agy(_)) if !changed => {
                    let _ = c.session_new(&state.cwd).await;
                }
                _ => switch_backend(state.backend, &ResumeMode::Fresh, state, client, bins, acp_tx).await,
            }
        }
        RemoteCommand::Cancel => {
            if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
                let _ = c.session_cancel(sid);
            }
            cancel_permissions(&mut state.pending_permission, &mut state.permission_queue, client);
            // A cancelled turn can still emit PromptFinished and trigger queued work.
            state.rollover = RolloverPhase::Idle;
            clear_queued_prompts(state, client, remote_srv).await;
        }
        RemoteCommand::SetMode { mode_id } => {
            apply_mode_selection(&mode_id, &mode_id, state, client, bins, acp_tx).await;
        }
        RemoteCommand::SetModel { model_id } => {
            apply_model_selection(&model_id, &model_id, state, client).await;
            sync_remote_sessions(state, remote_srv).await;
        }
        RemoteCommand::SetEffort { effort } => {
            let changed = !state.current_effort().eq_ignore_ascii_case(&effort);
            if state.set_effort(&effort) && changed && state.backend == BackendKind::Claude && !state.turn_active {
                restart_claude_worker(state, client, bins, acp_tx).await;
            }
            sync_remote_sessions(state, remote_srv).await;
        }
        RemoteCommand::RenameSession { session_id, title, result } => {
            let clean = session_meta::clean_title(&title);
            let outcome = if clean.is_empty() {
                Err("Session title cannot be empty".to_owned())
            } else {
                let active_id = state.session_id.clone().unwrap_or_else(|| "live".to_owned());
                let target_backend = state
                    .sessions
                    .iter()
                    .find(|s| s.id == session_id)
                    .map(|s| s.backend)
                    .or_else(|| (session_id == active_id).then_some(state.backend));
                if let Some(backend) = target_backend {
                    if let Some(renamed) = rename_session(state, client, true, backend, &session_id, &clean) {
                        bins.sessions.send_modify(|saved| {
                            if let Some(row) = saved.iter_mut().find(|s| s.matches(backend, Some(&session_id))) {
                                row.title = renamed.clone();
                            }
                        });
                        let snap = build_remote_snapshot(state);
                        let mut session = crate::orbit::remote::session_json(&snap);
                        if session_id != active_id {
                            session["id"] = json!(session_id);
                            session["title"] = json!(renamed);
                        }
                        if let Some(srv) = remote_srv.as_ref() {
                            srv.update_snapshot(snap).await;
                            srv.broadcast_json(json!({ "type": "sessions:list", "sessions": [session.clone()] }));
                        }
                        Ok(session)
                    } else {
                        Err("Could not rename session".to_owned())
                    }
                } else {
                    Err(format!("Session '{session_id}' not found"))
                }
            };
            let _ = result.send(outcome);
        }
        RemoteCommand::DeleteSessions { session_ids, result } => {
            let mut deleted = Vec::new();
            for id in session_ids {
                if id.is_empty() {
                    continue;
                }
                let active_id = state.session_id.as_deref().unwrap_or("live");
                let backend = state
                    .sessions
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.backend)
                    .unwrap_or(state.backend);
                if id == active_id {
                    if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
                        let _ = c.session_cancel(sid);
                    }
                    state.pending_permission = None;
                    state.permission_queue.clear();
                }
                if delete_session(state, client, true, backend, &id) {
                    bins.sessions.send_modify(|saved| saved.retain(|row| !row.matches(backend, Some(&id))));
                }
                deleted.push(id);
            }
            sync_remote_sessions(state, remote_srv).await;
            let _ = result.send(Ok(deleted));
        }
        RemoteCommand::SetCwd { session_id: _, cwd, create_new, result } => {
            if !std::path::Path::new(&cwd).is_dir() {
                let _ = result.send(Err(format!("Directory not found: {cwd}")));
            } else {
                state.cwd = cwd.clone();
                state.config.push_workspace(&cwd);
                state.config.save();
                if !state.workspaces.iter().any(|w| w.eq_ignore_ascii_case(&cwd)) {
                    state.workspaces.insert(0, cwd.clone());
                }
                if create_new {
                    state.items.clear();
                    state.tools.clear();
                    state.plan.clear();
                    if state.backend == BackendKind::Agy {
                        if let Some(c) = client.as_ref() {
                            let _ = c.session_new(&cwd).await;
                            let _ = c.session_list(&cwd).await;
                        }
                    } else {
                        switch_backend(state.backend, &ResumeMode::Fresh, state, client, bins, acp_tx).await;
                    }
                } else if state.backend == BackendKind::Claude && !state.turn_active {
                    restart_claude_worker(state, client, bins, acp_tx).await;
                }
                let snap = build_remote_snapshot(state);
                let session = crate::orbit::remote::session_json(&snap);
                if let Some(srv) = remote_srv.as_ref() {
                    srv.update_snapshot(snap).await;
                    srv.broadcast_json(json!({ "type": "sessions:list", "sessions": [session.clone()] }));
                }
                let _ = result.send(Ok((session, cwd)));
            }
        }
        RemoteCommand::RefreshUsage { result } => {
            let _ = result.send(state.limits.clone());
        }
        RemoteCommand::PermissionRespond {
            rpc_id,
            option_id,
            cancelled,
            answers,
        } => {
            if let Some(mut req) = state.pending_permission.take() {
                let mut chosen = if cancelled { None } else { option_id.as_deref() };
                // Orbit answers a question with "answer" and the picked labels.
                if let Some(answers) = answers.filter(|_| !cancelled) {
                    req.raw_input = question::answered_input(&req.raw_input, &answers);
                    chosen = Some("allow_once");
                }
                if let Some(c) = client.as_ref() {
                    let _ = c.respond_permission(req.rpc_id.clone(), chosen, &req.raw_input);
                }
                if let Some(srv) = remote_srv.as_ref() {
                    srv.broadcast_json(json!({
                        "type": "acp:permission_resolved",
                        "rpcId": rpc_id,
                        "outcome": if cancelled { json!({"outcome":"cancelled"}) } else { json!({"outcome":"selected","optionId": chosen}) }
                    }));
                }
                state.set_toast("Permission answered from phone");
                state.advance_permission_queue();
            }
        }
    }
}

pub(crate) async fn sync_remote_sessions(state: &AppState, remote_srv: &Option<RemoteServer>) {
    if let Some(srv) = remote_srv.as_ref() {
        let snap = build_remote_snapshot(state);
        let session = crate::orbit::remote::session_json(&snap);
        srv.update_snapshot(snap).await;
        srv.broadcast_json(json!({ "type": "sessions:list", "sessions": [session] }));
    }
}

pub(crate) fn parse_token_cap(s: &str) -> Option<u64> {
    let t = s.trim().to_ascii_lowercase();
    if let Some(m) = t.strip_suffix('m') {
        return m.parse::<f64>().ok().map(|v| (v * 1_000_000.0).round() as u64);
    }
    if let Some(k) = t.strip_suffix('k') {
        return k.parse::<f64>().ok().map(|v| (v * 1_000.0).round() as u64);
    }
    t.parse::<u64>().ok()
}

#[cfg(target_os = "windows")]
pub(crate) fn clipboard_set(text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "[Console]::InputEncoding = [System.Text.Encoding]::UTF8; Set-Clipboard -Value ([Console]::In.ReadToEnd())",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn clipboard_set(text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
        ("pbcopy", &[]),
    ];
    for (prog, args) in candidates {
        if let Ok(mut child) = Command::new(prog)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if child.wait().map(|s| s.success()).unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

#[cfg(target_os = "windows")]
pub(crate) fn clipboard_get() -> Option<String> {
    use std::process::{Command, Stdio};
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Get-Clipboard -Raw",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn clipboard_get() -> Option<String> {
    use std::process::{Command, Stdio};
    let candidates: &[(&str, &[&str])] = &[
        ("wl-paste", &["--no-newline"]),
        ("xclip", &["-selection", "clipboard", "-o"]),
        ("xsel", &["--clipboard", "--output"]),
        ("pbpaste", &[]),
    ];
    for (prog, args) in candidates {
        if let Ok(out) = Command::new(prog)
            .args(*args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            && out.status.success()
        {
            return Some(String::from_utf8_lossy(&out.stdout).to_string());
        }
    }
    None
}

/// Replaces the conversation on screen with a saved one, restoring thinking and used tools.
pub fn show_cloud_conversation(state: &mut AppState, conv: &cloud::CloudConversation) {
    use crate::orbit::acp::protocol::ToolUpdatePayload;
    use crate::orbit::acp::{ToolCallKind, ToolCallStatus};

    state.items.clear();
    state.tools.clear();
    state.plan.clear();
    state.subagents.clear();
    state.pending_permission = None;
    state.permission_queue.clear();
    state.turn_active = false;
    state.local_status = None;

    for m in &conv.messages {
        match m.role.as_str() {
            "user" => state.items.push(StreamItem::User {
                text: m.text.clone(),
                timestamp: String::new(),
                delivered: true,
            }),
            "system" => state.items.push(StreamItem::SystemNote {
                text: m.text.clone(),
                is_error: false,
            }),
            _ => {
                for tc in &m.tool_calls {
                    let locations = tc
                        .input
                        .as_deref()
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        .and_then(|v| {
                            ["file_path", "path", "Path", "TargetFile", "AbsolutePath", "notebook_path"]
                                .iter()
                                .find_map(|k| v.get(*k).and_then(Value::as_str))
                                .filter(|s| !s.is_empty())
                                .map(|s| vec![s.to_string()])
                        })
                        .unwrap_or_default();
                    let kind = tc.kind.as_deref().map(|k| ToolCallKind::from_str_opt(Some(k)));
                    let status = ToolCallStatus::from_str_opt(Some(&tc.status));
                    state.handle_acp_event(AcpEvent::ToolCall(ToolUpdatePayload {
                        tool_call_id: tc.id.clone(),
                        title: (!tc.title.is_empty()).then(|| tc.title.clone()),
                        kind,
                        status: Some(status),
                        raw_input: tc.input.clone(),
                        raw_output: tc.output.clone(),
                        diff_preview: None,
                        locations,
                        parent_id: tc.parent_id.clone(),
                    }));
                    if let Some(agent_text) = tc.agent_text.as_ref().filter(|s| !s.is_empty()) {
                        state.handle_acp_event(AcpEvent::SubagentMessage {
                            parent_id: tc.id.clone(),
                            text: agent_text.clone(),
                        });
                    }
                }
                let thought = m.thinking.clone().unwrap_or_default();
                if !m.text.is_empty() || !thought.is_empty() || m.tool_calls.is_empty() {
                    state.items.push(StreamItem::Assistant {
                        thought,
                        thought_expanded: false,
                        thought_seconds: None,
                        markdown: m.text.clone(),
                        streaming: false,
                        elapsed_secs: None,
                    });
                }
            }
        }
    }
    state.set_toast(format!("Loaded cloud conversation: {}", conv.title));
}

#[cfg(test)]
mod worker_tests {
    use super::*;
    use crate::orbit::config::AppConfig;

    #[tokio::test]
    async fn only_current_worker_events_are_applied() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let retired = worker_events(&mut state, tx.clone());
        let current = worker_events(&mut state, tx);
        retired.send(AcpEvent::ModelChanged("old-model".into())).unwrap();
        current.send(AcpEvent::ModelChanged("new-model".into())).unwrap();
        drop(retired);
        drop(current);
        let mut models = Vec::new();
        while let Some(event) = rx.recv().await {
            if let Some(AcpEvent::ModelChanged(model)) = state.active_worker_event(event) {
                models.push(model);
            }
        }
        assert_eq!(models, ["new-model"]);
    }
}

#[cfg(test)]
mod turn_tests {
    use super::*;
    use crate::orbit::acp::{ModelOption, PermissionOption, ToolCallKind};
    use crate::orbit::config::AppConfig;

    fn allow_only() -> PermissionRequest {
        PermissionRequest {
            rpc_id: json!(1),
            session_id: "session".into(),
            tool_call_id: "tool".into(),
            title: "Read".into(),
            kind: ToolCallKind::Read,
            summary: String::new(),
            raw_input: "{}".into(),
            options: vec![PermissionOption {
                option_id: "yes".into(), name: "Allow".into(), kind: "allow_once".into(),
            }],
        }
    }

    #[test]
    fn unavailable_denial_does_not_select_an_approval() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.pending_permission = Some(allow_only());
        answer_permission(&mut state, &None, &["reject_once"]);
        assert!(state.pending_permission.is_some());
        answer_permission(&mut state, &None, &["allow_once"]);
        assert!(state.pending_permission.is_none());
    }

    #[tokio::test]
    async fn halt_discards_all_outstanding_permissions() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.pending_permission = Some(allow_only());
        state.permission_queue.push_back(allow_only());
        halt_active_agent(&mut state, &None, &None).await;
        assert!(state.pending_permission.is_none());
        assert!(state.permission_queue.is_empty());
    }

    #[test]
    fn codex_effort_matches_selector_with_and_without_catalog() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.backend = BackendKind::Codex;
        state.current_model = "test".into();
        state.effort_idx = state.effort_levels.iter().position(|e| *e == "XHigh").unwrap();
        state.models.clear();
        assert_eq!(codex_effort(&state).as_deref(), Some("medium"));
        state.models.push(ModelOption {
            id: "test".into(),
            efforts: vec!["Low".into(), "High".into(), "XHigh".into()],
            ..Default::default()
        });
        assert_eq!(codex_effort(&state).as_deref(), Some("xhigh"));
        state.models[0].efforts.pop();
        assert_eq!(codex_effort(&state).as_deref(), Some("low"));
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;
    use crate::orbit::config::AppConfig;

    #[tokio::test]
    async fn remote_cancel_prevents_followup_after_turn_finishes() {
        let mut state = AppState::new(".".to_string(), AppConfig::default());
        state.turn_active = true;
        let mut client = None;
        send_prompt_to_active_backend("follow-up".into(), &mut state, &client, &None).await;
        assert_eq!(state.queued_prompts.len(), 1);

        let (tx, _rx) = mpsc::unbounded_channel();
        let bins = BinPaths::defaults("http://localhost:11434");
        handle_remote_command(RemoteCommand::Cancel, &mut state, &mut client, &None, &bins, &tx).await;
        assert!(state.queued_prompts.is_empty());
        state.turn_active = false;
        drain_queued_prompt(&mut state, &client, &None).await;
        assert!(state.items.is_empty());
    }

    #[tokio::test]
    async fn queues_during_active_turn_and_drains_in_fifo_order() {
        let mut state = AppState::new(".".to_string(), AppConfig::default());
        state.turn_active = true;
        let client: Option<AgentClient> = None;
        let remote: Option<RemoteServer> = None;

        send_prompt_to_active_backend("first".to_string(), &mut state, &client, &remote).await;
        send_prompt_to_active_backend("second".to_string(), &mut state, &client, &remote).await;

        assert!(state.items.is_empty());
        assert_eq!(state.queued_prompts.len(), 2);
        assert_eq!(state.queued_prompts[0].text, "first");
        assert_eq!(state.queued_prompts[1].text, "second");

        // Turn finishes -> drain pops "first" and pushes it as a user message.
        state.turn_active = false;
        drain_queued_prompt(&mut state, &client, &remote).await;
        assert_eq!(state.queued_prompts.len(), 1);
        assert_eq!(state.queued_prompts[0].text, "second");
        assert!(matches!(state.items.last(), Some(StreamItem::User { text, .. }) if text == "first"));

        // Second turn finishes -> drain pops "second".
        state.turn_active = false;
        drain_queued_prompt(&mut state, &client, &remote).await;
        assert!(state.queued_prompts.is_empty());
        assert!(matches!(state.items.last(), Some(StreamItem::User { text, .. }) if text == "second"));
    }

    #[tokio::test]
    async fn deliver_queued_moves_steered_message_into_transcript() {
        let mut state = AppState::new(".".to_string(), AppConfig::default());
        state.turn_active = true;
        state.queued_prompts.push(QueuedPrompt {
            id: "q_42".to_string(),
            text: "steered follow-up".to_string(),
            steered: true,
        });
        let remote: Option<RemoteServer> = None;

        deliver_queued_prompt("q_42", &mut state, &remote).await;
        assert!(state.queued_prompts.is_empty());
        assert!(matches!(
            state.items.last(),
            Some(StreamItem::User { text, .. }) if text == "steered follow-up"
        ));
    }

    #[tokio::test]
    async fn clear_queued_drops_all_items_and_reports_steered() {
        let mut state = AppState::new(".".to_string(), AppConfig::default());
        state.queued_prompts.push(QueuedPrompt {
            id: "q_1".to_string(),
            text: "hello".to_string(),
            steered: true,
        });
        let client: Option<AgentClient> = None;
        let remote: Option<RemoteServer> = None;

        assert!(clear_queued_prompts(&mut state, &client, &remote).await);
        assert!(state.queued_prompts.is_empty());
        assert!(!clear_queued_prompts(&mut state, &client, &remote).await);
    }

    #[tokio::test]
    async fn sending_while_idle_with_restored_queue_preserves_fifo_order() {
        let mut state = AppState::new(".".to_string(), AppConfig::default());
        state.turn_active = false;
        state.queued_prompts.push(QueuedPrompt {
            id: "q_1".to_string(),
            text: "restored first".to_string(),
            steered: false,
        });
        state.queued_prompts.push(QueuedPrompt {
            id: "q_2".to_string(),
            text: "restored second".to_string(),
            steered: false,
        });
        let client: Option<AgentClient> = None;
        let remote: Option<RemoteServer> = None;

        send_prompt_to_active_backend("new third".to_string(), &mut state, &client, &remote).await;
        assert!(matches!(
            state.items.last(),
            Some(StreamItem::User { text, .. }) if text == "restored first"
        ));
        let remaining: Vec<&str> = state.queued_prompts.iter().map(|q| q.text.as_str()).collect();
        assert_eq!(remaining, ["restored second", "new third"]);
    }

    #[tokio::test]
    async fn sending_while_connecting_queues_prompt_instead_of_marking_offline() {
        let mut state = AppState::new(".".to_string(), AppConfig::default());
        state.backend = BackendKind::Codex;
        state.connection = ConnectionState::Connecting;
        state.session_id = None;
        state.turn_active = false;
        let (tx, _rx) = mpsc::unbounded_channel();
        let client = Some(AgentClient::Codex(CodexClient::start(
            "codex".to_string(),
            ".".to_string(),
            None,
            None,
            &ResumeMode::Fresh,
            tx,
        )));
        let remote: Option<RemoteServer> = None;

        send_prompt_to_active_backend("early prompt".to_string(), &mut state, &client, &remote).await;
        assert!(state.items.is_empty(), "should queue rather than mark undelivered");
        assert_eq!(state.queued_prompts.len(), 1);
        assert_eq!(state.queued_prompts[0].text, "early prompt");
        assert!(!state.queued_prompts[0].steered);
    }

    #[tokio::test]
    async fn edits_only_the_matching_waiting_item_and_keeps_its_position() {
        let mut state = AppState::new(String::new(), crate::orbit::config::AppConfig::default());
        state.queued_prompts = ["handed-off", "first", "second"].into_iter().map(|id| QueuedPrompt {
            id: id.into(), text: "same message".into(), steered: id == "handed-off",
        }).collect();
        let remote = None;
        assert!(edit_queued_prompt("first", " \n ".into(), &mut state, &remote).await.is_err());
        assert!(edit_queued_prompt("handed-off", "replacement".into(), &mut state, &remote).await.is_err());
        edit_queued_prompt("second", "edited\nmessage".into(), &mut state, &remote).await.unwrap();
        state.queued_prompts.remove(1);
        assert!(edit_queued_prompt("first", "stale edit".into(), &mut state, &remote).await.is_err());
        assert_eq!(state.queued_prompts[0].text, "same message");
        assert_eq!(state.queued_prompts[1].id, "second");
        assert_eq!(state.queued_prompts[1].text, "edited\nmessage");
    }
}
