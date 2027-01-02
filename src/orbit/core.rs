//! One agent tab: an async task that owns Orbit Deck's `AppState` and agent client, runs the
//! Deck's event loop (lifted from agytui `run_event_loop`, terminal input replaced by [`Cmd`]s
//! from the UI) and publishes a cloned snapshot of the state for egui to draw.

use crate::orbit::state::ConnectionState;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, watch};

use crate::orbit::acp::AcpEvent;
use crate::orbit::backend::{AgentClient, BackendKind, ResumeMode};
use crate::orbit::checkpoint::load_paused_state;
use crate::orbit::cloud;
use crate::orbit::config::AppConfig;
use crate::orbit::agents::AgentRegistry;
use crate::orbit::engine::*;
use crate::orbit::remote::{RemoteEvent, RemoteServer, peer_ops};
use crate::orbit::session_usage::Transcript;
use crate::orbit::state::{AppState, PickerKind, PickerOption, RolloverPhase, SidebarSection};
use crate::orbit::usage::{AUTO_REFRESH_INTERVAL, IDLE_REFRESH_INTERVAL, LimitsSnapshot, UsageCommand, UsageTracker, now_ms};

fn update_prompt_title(
    state: &mut AppState,
    prompt: Option<&str>,
    persist: bool,
    worker: &super::session_journal::PersistWorker,
    bins: &BinPaths,
) {
    if let Some((id, title)) = state.name_session_from_prompt(prompt) && persist {
        let backend = state.backend;
        worker.enqueue_name_from_prompt(backend, id.clone(), title.clone());
        bins.sessions.send_modify(|saved| {
            if let Some(row) = saved.iter_mut().find(|row| row.matches(backend, Some(&id))) {
                row.title = title;
            }
        });
    }
}

async fn apply_model_title(
    state: &mut AppState,
    raw_title: &str,
    persist: bool,
    worker: &super::session_journal::PersistWorker,
    bins: &BinPaths,
    remote_srv: &Option<RemoteServer>,
) {
    if state.remote_peer || state.manual_title_set {
        return;
    }
    let title = super::title::clean_title(raw_title);
    if title.is_empty() {
        return;
    }
    state.provisional_title = false;
    let backend = state.backend;
    let id = state
        .session_id
        .as_deref()
        .filter(|id| !super::session_journal::is_placeholder_id(id))
        .map(ToOwned::to_owned);
    if let Some(id) = id {
        if let Some(row) = state.sessions.iter_mut().find(|row| row.matches(backend, Some(&id))) {
            row.title.clone_from(&title);
        }
        if persist {
            worker.enqueue_model_title(backend, id.clone(), title.clone());
            bins.sessions.send_modify(|saved| {
                if let Some(row) = saved.iter_mut().find(|row| row.matches(backend, Some(&id))) {
                    row.title = title.clone();
                }
            });
        }
        if let Some(srv) = remote_srv.as_ref() {
            srv.update_snapshot(build_remote_snapshot(state)).await;
            sync_remote_sessions(state, remote_srv).await;
        }
    } else if let Some(journal) = state.session_journal.as_mut() {
        journal.pending_title = Some(title);
    }
}

/// What the UI asks a tab to do.
#[derive(Debug, Clone)]
pub enum Cmd {
    /// Composer Enter: a `/slash` command, a `!shell` command or a prompt.
    Submit(String),
    EditQueued { id: String, text: String },
    /// Alt+Enter: resend messages the agent never saw.
    ResendUnseen,
    /// Keep this conversation in a mode of its own; `None` returns it to the usual one.
    PinMode(Option<String>),
    /// Esc / Alt+X: stop the running turn.
    Halt,
    /// Answer the pending permission prompt with the first option of these kinds.
    Permission(u64, Vec<&'static str>),
    /// Answer the pending question card.
    Answer(u64, crate::orbit::question::Answers),
    /// Answer the pending request with this option of its own.
    Choose(u64, String),
    /// A command-palette entry id (see `AppState::palette_items`).
    Palette(String),
    OpenPicker(PickerKind),
    OpenSessionPicker,
    Pick(PickerKind, PickerOption),
    ClosePicker,
    /// Activate a sidebar row (workspace, session, engine, model, mode, quick command).
    Sidebar(SidebarSection, usize),
    /// Ctrl+Y: host / stop the phone bridge.
    ToggleRemote,
    /// The person compared a joining device's code.
    PairDecision(bool),
    ForgetDevices,
    /// Settings changed in the UI (shared config file).
    Config(Box<AppConfig>),
    /// Settings another window saved: like `Config`, but this session keeps its effort.
    SyncConfig(Box<AppConfig>),
    /// Settings "Use" on a bridge: drive the agent on another machine. Not a composer command, so
    /// the token never lands in the prompt history.
    DisconnectPeer,
    Connect { url: String, token: String, workspace: String, fingerprint: Option<String> },
    /// Settings changed the default folder of a connected peer.
    PeerWorkspace(String),
    /// Ask the linked computer to rescan its usage limits.
    RefreshPeerUsage,
    /// Look for the agent CLIs again (the home screen's "Check again").
    DetectAgents,
    /// Show a saved cloud conversation in this tab.
    CloudOpen(Box<cloud::CloudConversation>),
    /// Clear the overlay flags the engine raised (settings, keybinds, setup, palette).
    DismissOverlays,
    ToggleThought(usize),
    ToggleTool(String),
    /// Sidebar: give a past session a title.
    RenameSession { backend: BackendKind, id: String, title: String },
    /// Sidebar: pin or unpin a session at the top of the list.
    PinSession { backend: BackendKind, id: String, pinned: bool },
    /// Sidebar: take a past session off the list (the agent's own history stays).
    DeleteSession { backend: BackendKind, id: String },
    /// Reuse an already-connected idle Agy ACP process for a fresh session without respawning.
    NewSession { cwd: String, model: String, mode: String },
    /// Reuse an already-connected idle Agy ACP process to load an inactive session without respawning.
    LoadSession { session: crate::orbit::acp::SessionSummary, cwd: String },
    NewPeerSession,
    Shutdown,
}

/// Process-wide services shared by every tab.
#[derive(Clone)]
pub struct Globals {
    pub bins: BinPaths,
    pub limits: watch::Receiver<LimitsSnapshot>,
    pub usage_cmd: mpsc::UnboundedSender<UsageCommand>,
    pub sync_trigger: mpsc::UnboundedSender<AppConfig>,
    /// The usage budgets the limits scanner works with ([`caps_of`]).
    pub caps: Arc<watch::Sender<[u64; 4]>>,
    pub repaint: Arc<dyn Fn() + Send + Sync>,
}

/// How a tab starts.
#[derive(Debug, Clone)]
pub struct TabSpec {
    pub backend: BackendKind,
    pub cwd: String,
    pub resume: ResumeMode,
    /// Show a demo scenario instead of starting an agent (screenshots, previews).
    pub demo: Option<String>,
}

/// The UI's handle to a running tab.
pub struct TabHandle {
    pub tx: mpsc::UnboundedSender<Cmd>,
    pub snapshot: Arc<Mutex<Arc<AppState>>>,
    pub alive: Arc<std::sync::atomic::AtomicBool>,
}

impl TabHandle {
    /// Another handle to the same running tab.
    pub(crate) fn share(&self) -> Self {
        Self { tx: self.tx.clone(), snapshot: self.snapshot.clone(), alive: self.alive.clone() }
    }

    pub(crate) fn is_alive(&self) -> bool {
        self.alive.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn state(&self) -> Arc<AppState> {
        self.snapshot.lock().map(|s| s.clone()).unwrap_or_else(|p| p.into_inner().clone())
    }
}

/// Build the tab's initial state (like Orbit Deck's `main`) and start its task.
pub fn spawn_tab(rt: &tokio::runtime::Handle, spec: TabSpec, config: AppConfig, globals: Globals) -> TabHandle {
    spawn_tab_with_settings(rt, spec, config, globals, None, TabStartup::default())
}

/// Like [`spawn_tab`], while applying an explicit `(model, mode)` pair to a fresh session.
pub fn spawn_tab_with_model_mode(
    rt: &tokio::runtime::Handle,
    spec: TabSpec,
    config: AppConfig,
    globals: Globals,
    model_mode: Option<(String, String)>,
) -> TabHandle {
    spawn_tab_with_settings(rt, spec, config, globals, model_mode, TabStartup::default())
}

#[derive(Debug, Clone, Default)]
pub(crate) enum RestoredWork {
    #[default]
    Normal,
    Continue(BackendKind, String),
    Interrupted,
    Waiting,
}

pub(crate) struct StartupPeer {
    pub prompt: Option<String>,
    pub url: String,
    pub credentials: Option<PeerCredentials>,
}

pub(crate) struct PeerCredentials {
    pub token: String,
    pub workspace: String,
    pub fingerprint: Option<String>,
}

#[derive(Default)]
pub(crate) struct TabStartup {
    pub queued: Vec<String>,
    /// See `AppState::pinned_mode`.
    pub pinned_mode: Option<String>,
    pub work: RestoredWork,
    pub peer: Option<StartupPeer>,
}

pub(crate) fn spawn_tab_with_settings(
    rt: &tokio::runtime::Handle, spec: TabSpec, config: AppConfig, globals: Globals,
    settings: Option<(String, String)>, startup: TabStartup,
) -> TabHandle {
    let mut state = AppState::new(spec.cwd.clone(), config);
    state.backend = spec.backend;
    state.session_journal = spec.demo.is_none().then(Default::default);
    state.new_session_settings = settings;
    state.restored_work = startup.work;
    state.pinned_mode = startup.pinned_mode;
    if let Some(peer) = &startup.peer {
        state.remote_peer = true;
        state.peer_url.clone_from(&peer.url);
    }
    for text in startup.queued {
        if !text.trim().is_empty() {
            state.queued_prompts.push(crate::orbit::state::QueuedPrompt {
                id: next_queue_id(),
                text,
                steered: false,
            });
        }
    }
    if let ResumeMode::ResumeId(id) = &spec.resume {
        state.opening_session_id = Some(id.clone());
    }
    if let Some(name) = &spec.demo
        && let Some(scenario) = crate::orbit::demo::DemoScenario::parse(name) {
            crate::orbit::demo::apply_demo(&mut state, scenario);
            crate::orbit::demo::show_as(&mut state, spec.backend);
            if let ResumeMode::ResumeId(id) = &spec.resume {
                state.session_id = Some(id.clone());
                state.cwd.clone_from(&spec.cwd);
            } else if state.new_session_settings.is_some() && scenario == crate::orbit::demo::DemoScenario::Empty {
                state.session_id = None;
                state.cwd.clone_from(&spec.cwd);
            }
        }
    if spec.demo.is_none() {
        state.agent_registry = globals.bins.agents.borrow().clone();
        state.update_saved_sessions(&globals.bins.sessions.borrow());
    } else {
        state.order_sessions();
    }
    crate::ui::commands::advertise(&mut state.slash_commands);
    state.stream_revision.invalidate();
    let snapshot = Arc::new(Mutex::new(Arc::new(state.clone())));
    let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (tx, rx) = mpsc::unbounded_channel();
    let core = Core {
        state,
        snapshot: snapshot.clone(),
        alive: alive.clone(),
        globals,
        demo: spec.demo.is_some(),
        restoring_peer_session: None,
        startup_prompt: None,
        last_publish: Instant::now(),
        dirty: false,
        watch: crate::orbit::notify::Watch::default(),
        usage: UsageWatch::default(),
        title_filter: None,
        comment_filter: Default::default(),
    };
    rt.spawn(core.run(spec.resume, startup.peer, rx));
    TabHandle { tx, snapshot, alive }
}

struct Core {
    state: AppState,
    snapshot: Arc<Mutex<Arc<AppState>>>,
    alive: Arc<std::sync::atomic::AtomicBool>,
    globals: Globals,
    demo: bool,
    restoring_peer_session: Option<(BackendKind, String)>,
    startup_prompt: Option<(BackendKind, String)>,
    last_publish: Instant,
    dirty: bool,
    /// Finished turns, approvals and questions, for desktop notifications.
    watch: crate::orbit::notify::Watch,
    usage: UsageWatch,
    title_filter: Option<super::title::TitleFilter>,
    comment_filter: super::companion::CommentFilter,
}

/// Follows the agent's transcript of the open conversation for exact token counts.
#[derive(Default)]
struct UsageWatch {
    transcript: Arc<tokio::sync::Mutex<Option<Transcript>>>,
    /// Agent, conversation and `AppState::usage_epoch` of the last look.
    seen: Option<(BackendKind, String, u32)>,
    last: Option<Instant>,
    /// Keep looking until then; the last lines of a turn are written just after it ends.
    until: Option<Instant>,
}

impl UsageWatch {
    const EVERY: Duration = Duration::from_secs(2);
    const AFTER_TURN: Duration = Duration::from_secs(6);

    /// Look again if the conversation changed or is being worked on. The reading happens on
    /// another thread; the result comes back as [`AcpEvent::SessionUsage`].
    fn tick(&mut self, state: &AppState, acp_tx: &mpsc::UnboundedSender<AcpEvent>) {
        let Some(id) = state.session_id.as_deref() else { return };
        if state.remote_peer || state.backend == BackendKind::Local || super::session_journal::is_placeholder_id(id) {
            return;
        }
        let now = Instant::now();
        let changed = !self.seen.as_ref().is_some_and(|(backend, seen, epoch)| {
            *backend == state.backend && seen == id && *epoch == state.usage_epoch
        });
        if changed || state.turn_active {
            self.until = Some(now + Self::AFTER_TURN);
        }
        let due = changed || self.last.is_none_or(|last| now.duration_since(last) >= Self::EVERY);
        if !due || self.until.is_none_or(|until| now >= until) {
            return;
        }
        // A long transcript can take longer than this to read the first time.
        let Ok(open) = self.transcript.clone().try_lock_owned() else { return };
        self.last = Some(now);
        self.seen = Some((state.backend, id.to_owned(), state.usage_epoch));
        let (backend, id, estimated, tx) = (state.backend, id.to_owned(), !state.usage_exact, acp_tx.clone());
        tokio::task::spawn_blocking(move || {
            let mut open = open;
            if !open.as_ref().is_some_and(|open| open.is_for(backend, &id)) {
                *open = Some(Transcript::new(backend, &id));
            }
            // Unchanged counts would undo the estimates added since.
            if let Some((usage, grew)) = open.as_mut().and_then(Transcript::read)
                && (grew || estimated)
            {
                let _ = tx.send(AcpEvent::SessionUsage { id, usage: Box::new(usage) });
            }
        });
    }
}

/// Reply text a filter held back and then let go: saved, mirrored and shown like any other chunk.
async fn show_held_text(state: &mut AppState, text: String, remote_srv: &Option<RemoteServer>) {
    if text.is_empty() {
        return;
    }
    let ev = AcpEvent::AgentMessageChunk(text);
    super::session_journal::record(state, &ev);
    mirror_event_to_remote(&ev, state, remote_srv).await;
    state.handle_acp_event(ev);
}

impl Core {
    /// Desktop notifications for what just changed (not for demo tabs).
    fn notify(&mut self) {
        for event in self.watch.changes(&self.state) {
            if !self.demo {
                crate::orbit::notify::system(&event);
            }
        }
    }

    fn publish(&mut self) {
        // The journal belongs to the writer. It can contain a large unflushed batch.
        let journal = self.state.session_journal.take();
        let snapshot = Arc::new(self.state.clone());
        self.state.session_journal = journal;
        if let Ok(mut s) = self.snapshot.lock() {
            *s = snapshot;
        }
        self.last_publish = Instant::now();
        self.dirty = false;
        (self.globals.repaint)();
    }

    /// Publish now if the last snapshot is older than a frame, else on the next tick.
    fn changed(&mut self) {
        if self.last_publish.elapsed() >= Duration::from_millis(30) {
            self.publish();
        } else {
            self.dirty = true;
        }
    }

    async fn run(
        mut self, initial_resume: ResumeMode, startup_peer: Option<StartupPeer>,
        mut cmd_rx: mpsc::UnboundedReceiver<Cmd>,
    ) {
        let bins = self.globals.bins.clone();
        let (acp_tx, mut acp_rx) = mpsc::unbounded_channel::<AcpEvent>();
        let (remote_tx, mut remote_rx) = mpsc::unbounded_channel::<RemoteEvent>();
        let mut client: Option<AgentClient> = None;
        let mut remote_srv: Option<RemoteServer> = None;
        let mut pending_agy_resume = initial_resume.clone();
        let mut limits = self.globals.limits.clone();
        let mut sessions = bins.sessions.subscribe();
        let mut agents_rx = bins.agents.subscribe();
        let mut last_auto_sync: Option<Instant> = None;

        if let Some(StartupPeer { url, credentials, prompt }) = startup_peer {
            if let Some(peer) = credentials {
                if let ResumeMode::ResumeId(id) = &initial_resume {
                    self.restoring_peer_session = Some((self.state.backend, id.clone()));
                }
                let pinned = self.state.pinned_mode.clone();
                connect_peer(&url, &peer.token, &peer.workspace, peer.fingerprint.as_deref(),
                    &mut self.state, &mut client, &acp_tx, &bins).await;
                if let Some(mode) = pinned {
                    self.state.current_mode.clone_from(&mode);
                    self.state.pinned_mode = Some(mode);
                }
                if let Some(prompt) = prompt
                    && let Some(AgentClient::RemotePhone(peer)) = client.as_ref()
                {
                    let state = &mut self.state;
                    match peer.create_peer_session(state.backend, &state.peer_workspace, &state.current_mode,
                        &state.current_model, state.current_effort(), true) {
                        Ok(()) => self.startup_prompt = Some((state.backend, prompt)),
                        Err(e) => state.set_toast(format!("Cannot open session: {e}")),
                    }
                }
                self.state.peer_url = url;
            } else {
                self.state.connection = ConnectionState::Error;
                self.state.error_banner = Some("Restore this connection in Settings → Bridges.".to_owned());
            }
        } else if !self.demo {
            self.state.update_saved_sessions(&sessions.borrow_and_update());
            self.state.agent_registry = agents_rx.borrow_and_update().clone();
            // Optional agents: if the backend isn't installed, pick the first available one.
            if matches!(initial_resume, ResumeMode::Fresh) && !self.state.agent_registry.is_installed(self.state.backend) {
                if let Some(avail) = self.state.agent_registry.first_available() {
                    self.state.set_backend(avail);
                    self.state.set_toast(format!("{} isn't installed; using {}", "That engine", avail.label()));
                } else {
                    self.state.show_setup = true;
                }
            }
            let cwd = self.state.cwd.clone();
            if self.state.agent_registry.is_installed(self.state.backend) {
                self.publish();
                client = start_backend_session(&bins, &cwd, &initial_resume, acp_tx.clone(), &mut self.state).await;
            } else {
                if let ResumeMode::ResumeId(id) = &initial_resume {
                    super::session_journal::restore_async(&mut self.state, id).await;
                }
                self.state.connection = crate::orbit::state::ConnectionState::Error;
                self.state.error_banner =
                    Some(format!("{} is unavailable. Run /check-agents after installing or signing in.", self.state.backend.label()));
            }
            if load_paused_state().is_some() {
                self.state.set_toast("Saved pause checkpoint found: Alt+Z or /unpause resumes it");
            }
            self.state.limits = limits.borrow().clone();
        }
        self.publish();

        let (persist_worker, mut persist_status_rx) = super::session_journal::PersistWorker::spawn();
        let mut ticker = tokio::time::interval(Duration::from_millis(120));
        let mut save_tick = tokio::time::interval(Duration::from_millis(600));
        save_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        'run: loop {
            // Prioritize user commands over bursts of streaming events or periodic ticks so
            // sending/queueing a message is never delayed behind incoming chunks.
            while let Ok(cmd) = cmd_rx.try_recv() {
                if matches!(cmd, Cmd::Shutdown) {
                    break 'run;
                }
                self.handle_cmd(
                    cmd,
                    &persist_worker,
                    &mut client,
                    &mut remote_srv,
                    &mut pending_agy_resume,
                    &bins,
                    &acp_tx,
                    &remote_tx,
                )
                .await;
            }
            tokio::select! {
                _ = save_tick.tick(), if !self.demo => persist_worker.enqueue_flush(&mut self.state),
                Some(status) = persist_status_rx.recv() => {
                    status.apply(&mut self.state);
                    self.changed();
                }
                _ = ticker.tick() => {
                    self.state.tick = self.state.tick.wrapping_add(1);
                    // Linked-mode hue target (as in Orbit Deck / the phone app): only while a phone is
                    // connected to this tab's bridge, or this tab drives a phone. Local LLM never shifts.
                    let target = if self.state.backend == BackendKind::Local {
                        0.0
                    } else if matches!(client.as_ref(), Some(AgentClient::RemotePhone(_))) {
                        -34.0
                    } else if self.state.remote_url.is_some() && self.state.remote_clients > 0 {
                        36.0
                    } else {
                        0.0
                    };
                    if target != self.state.link_hue_target {
                        self.state.link_hue_target = target;
                        self.dirty = true;
                    }
                    // Toasts expire and turn timers advance, so refresh while something is live.
                    if self.state.toast.is_some() && self.state.active_toast().is_none() {
                        self.state.toast = None;
                        self.dirty = true;
                    }
                    if self.state.turn_active || self.state.local_status.is_some() {
                        self.dirty = true;
                    }
                    if !self.demo {
                        self.usage.tick(&self.state, &acp_tx);
                    }
                    if self.dirty {
                        self.publish();
                    }
                }
                Ok(()) = limits.changed() => {
                    let updated = limits.borrow_and_update().clone();
                    let backend = self.state.backend;
                    if self.state.limits.for_backend(backend).limit_hit
                        && !updated.for_backend(backend).limit_hit
                        && self.state.token_limit_error.as_deref().is_some_and(crate::orbit::usage::is_limit_error)
                    {
                        self.state.token_limit_error = None;
                    }
                    // A peer tab shows the linked computer's limits.
                    if self.state.remote_peer {
                        self.state.local_limits = updated;
                        continue;
                    }
                    self.state.limits = updated.clone();
                    if let Some(srv) = remote_srv.as_ref() {
                        srv.update_snapshot(build_remote_snapshot(&self.state)).await;
                        srv.broadcast_json(serde_json::json!({
                            "type": "usage:limits",
                            "limits": crate::orbit::remote::limits_to_bridge_json(&updated),
                        }));
                    }
                    self.changed();
                }
                Ok(()) = sessions.changed(), if !self.demo => {
                    let saved = sessions.borrow_and_update().clone();
                    if !self.state.remote_peer {
                        self.state.update_saved_sessions(&saved);
                        self.changed();
                    }
                }
                Ok(()) = agents_rx.changed(), if !self.demo => {
                    self.state.agent_registry = agents_rx.borrow_and_update().clone();
                    self.changed();
                }
                Some(ev) = acp_rx.recv() => {
                    self.on_acp_event(ev, &persist_worker, &mut client, &mut remote_srv, &mut pending_agy_resume, &bins, &acp_tx, &mut last_auto_sync).await;
                    self.notify();
                    self.changed();
                    persist_worker.enqueue_queue(&mut self.state);
                }
                Some(rcmd) = remote_rx.recv() => {
                    if let Some(command) = rcmd.for_server(remote_srv.as_ref()) {
                        #[cfg(target_os = "linux")]
                        if matches!(command, crate::orbit::remote::RemoteCommand::SandboxStopped) {
                            stop_remote_server(&mut self.state, &mut remote_srv).await;
                            self.state.error_banner = Some("Isolated sharing stopped".into());
                            self.changed();
                            continue;
                        }
                        if let crate::orbit::remote::RemoteCommand::RefreshUsage { result } = command {
                            let mut watch_rx = self.globals.limits.clone();
                            watch_rx.borrow_and_update();
                            let _ = self.globals.usage_cmd.send(UsageCommand::Refresh { force: true });
                            tokio::spawn(async move {
                                let _ = tokio::time::timeout(Duration::from_secs(10), watch_rx.changed()).await;
                                let snap = watch_rx.borrow().clone();
                                let _ = result.send(snap);
                            });
                        } else {
                            self.state.stream_revision.invalidate();
                            handle_remote_command(command, &mut self.state, &mut client, &remote_srv, &bins, &acp_tx).await;
                            self.notify();
                            self.changed();
                            persist_worker.enqueue_queue(&mut self.state);
                            persist_worker.enqueue_flush(&mut self.state);
                        }
                    }
                }
                cmd = cmd_rx.recv() => {
                    let Some(cmd) = cmd else { break 'run };
                    if matches!(cmd, Cmd::Shutdown) {
                        break 'run;
                    }
                    self.handle_cmd(
                        cmd,
                        &persist_worker,
                        &mut client,
                        &mut remote_srv,
                        &mut pending_agy_resume,
                        &bins,
                        &acp_tx,
                        &remote_tx,
                    )
                    .await;
                }
            }
        }

        persist_worker.enqueue_flush(&mut self.state);
        super::session_journal::persist_queue(&mut self.state);
        persist_worker.enqueue_queue(&mut self.state);
        if let Err(error) = persist_worker.finish().await {
            eprintln!("{error}");
            let _ = crate::event_log::append("Unsaved session on shutdown", &error);
        }
        if let Some(srv) = remote_srv {
            srv.stop().await;
        }
        if let Some(c) = client {
            match c {
                AgentClient::Agy(acp)
                    if !self.demo
                        && !self.state.turn_active
                        && self.state.pending_permission.is_none() =>
                {
                    bins.acp_pool.recycle(acp).await;
                }
                AgentClient::Local(local) => {
                    local.cancel();
                    bins.local_rt.release().await;
                }
                other => other.shutdown().await,
            }
        }
        self.alive.store(false, std::sync::atomic::Ordering::SeqCst);
        (self.globals.repaint)();
    }

    #[allow(clippy::too_many_arguments)]
    async fn handle_cmd(
        &mut self,
        cmd: Cmd,
        persist_worker: &super::session_journal::PersistWorker,
        client: &mut Option<AgentClient>,
        remote_srv: &mut Option<RemoteServer>,
        pending_agy_resume: &mut ResumeMode,
        bins: &BinPaths,
        acp_tx: &mpsc::UnboundedSender<AcpEvent>,
        remote_tx: &mpsc::UnboundedSender<RemoteEvent>,
    ) {
        let needs_barrier = matches!(
            &cmd,
            Cmd::NewSession { .. }
                | Cmd::LoadSession { .. }
                | Cmd::DeleteSession { .. }
                | Cmd::RenameSession { .. }
                | Cmd::PinSession { .. }
                | Cmd::Pick(PickerKind::Session | PickerKind::Backend, _)
                | Cmd::Palette(_)
                | Cmd::Sidebar(_, _)
                | Cmd::DisconnectPeer
                | Cmd::Connect { .. }
        ) || matches!(&cmd, Cmd::Submit(t) if t.trim_start().starts_with(['/', '!']));
        if needs_barrier {
            persist_worker.enqueue_flush(&mut self.state);
            persist_worker.enqueue_queue(&mut self.state);
            if let Err(error) = persist_worker.barrier().await {
                self.state.persistence_error = Some(error);
                self.changed();
                return;
            }
        }
        if needs_barrier || matches!(&cmd, Cmd::Submit(_) | Cmd::Halt | Cmd::ResendUnseen | Cmd::CloudOpen(_)) {
            self.state.restored_work = RestoredWork::Normal;
            self.restoring_peer_session = None;
        }
        if self.state.remote_peer && (matches!(&cmd, Cmd::Submit(t) if t.trim() == "/reconnect")
            || matches!(&cmd, Cmd::Palette(id) if id == "reconnect"))
        {
            self.restoring_peer_session = self.state.session_id.clone().map(|id| (self.state.backend, id));
        }
        self.preview_switch(&cmd);
        self.state.stream_revision.invalidate();
        self.on_cmd(
            cmd,
            persist_worker,
            client,
            remote_srv,
            pending_agy_resume,
            bins,
            acp_tx,
            remote_tx,
        )
        .await;
        self.publish();
        persist_worker.enqueue_queue(&mut self.state);
        persist_worker.enqueue_flush(&mut self.state);
    }

    #[allow(clippy::too_many_arguments)]
    async fn on_acp_event(
        &mut self,
        ev: AcpEvent,
        persist_worker: &super::session_journal::PersistWorker,
        client: &mut Option<AgentClient>,
        remote_srv: &mut Option<RemoteServer>,
        pending_agy_resume: &mut ResumeMode,
        bins: &BinPaths,
        acp_tx: &mpsc::UnboundedSender<AcpEvent>,
        last_auto_sync: &mut Option<Instant>,
    ) {
        let state = &mut self.state;
        let Some(ev) = state.active_worker_event(ev) else {
            return;
        };
        state.stream_revision.event(&ev);
        if std::mem::take(&mut state.title_filter_armed) {
            self.title_filter = Some(super::title::TitleFilter::new());
        }
        let mut ev = match ev {
            AcpEvent::LocalHistory { id, events } => {
                super::session_journal::restore(state, &id, events);
                return;
            }
            AcpEvent::PeerUpdate { id, event } => {
                if state.session_id.as_deref() != Some(&id) {
                    return;
                }
                *event
            }
            other => other,
        };
        if let AcpEvent::AgentMessageChunk(chunk) = &mut ev
            && let Some(filter) = self.title_filter.as_mut()
        {
            let filtered = filter.push(chunk);
            if let Some(title) = filtered.title {
                apply_model_title(state, &title, !self.demo, persist_worker, bins, remote_srv).await;
            }
            if filtered.text.is_empty() {
                return;
            }
            *chunk = filtered.text;
        }
        let whole_messages = matches!(client, Some(AgentClient::Codex(_)) | Some(AgentClient::Agy(_)));
        let held = match &ev {
            // Codex sends whole messages; Agy also streams pieces of one.
            AcpEvent::AgentMessageChunk(_) if matches!(client, Some(AgentClient::Codex(_))) => self.comment_filter.new_message(),
            AcpEvent::ToolCall(_) | AcpEvent::UserMessageChunk(_) => self.comment_filter.new_message(),
            _ => String::new(),
        };
        show_held_text(state, held, remote_srv).await;
        if let AcpEvent::AgentMessageChunk(chunk) = &mut ev {
            let (text, comment) = self.comment_filter.push(chunk);
            // A replayed history has nothing new to say.
            if let Some(comment) = comment.filter(|_| state.turn_active) {
                state.companion_comment = Some((comment, Instant::now()));
                self.dirty = true;
            }
            if text.is_empty() {
                return;
            }
            *chunk = text;
        }
        // Only the CLI emits whole Codex messages. Direct API and peer updates are deltas.
        if whole_messages
            && let AcpEvent::AgentMessageChunk(text) = &mut ev
        {
            super::message_breaks::live(state, text);
        }
        if matches!(ev, AcpEvent::PromptFinished { .. } | AcpEvent::RpcError { .. } | AcpEvent::Disconnected(_))
        {
            let title_tail = self.title_filter.take().map(|mut filter| filter.finish()).unwrap_or_default();
            let (mut tail, _) = self.comment_filter.push(&title_tail);
            tail.push_str(&self.comment_filter.new_message());
            show_held_text(state, tail, remote_srv).await;
        }
        if !self.demo {
            let entry = match &ev {
                AcpEvent::RawLog(raw) => Some((format!("{} {:?}", state.backend.label(), raw.direction), raw.payload.as_str())),
                AcpEvent::RpcError { message, .. } => Some((format!("{} error", state.backend.label()), message.as_str())),
                AcpEvent::Disconnected(reason) => Some((format!("{} disconnected", state.backend.label()), reason.as_str())),
                _ => None,
            };
            if let Some((source, message)) = entry
                && let Err(error) = crate::event_log::append(&source, message)
            {
                eprintln!("Couldn't write Acrux event log: {error}");
            }
        }
        // Orbit "auto": approve non-question permission requests immediately without showing a card.
        if let AcpEvent::PermissionRequested(ref req) = ev
            && try_auto_approve_permission(req, state, client)
        {
            return;
        }
        // Claude echoed a mid-turn steered message: move it from the queue into the transcript.
        if let AcpEvent::QueuedDelivered(ref id) = ev {
            deliver_queued_prompt(id, state, remote_srv).await;
            return;
        }
        // A steered message Claude hasn't taken in yet runs right after this result: same turn.
        if let AcpEvent::PromptFinished { ref stop_reason } = ev
            && !state.remote_peer
            && state.backend == BackendKind::Claude
            && state.queued_prompts.iter().any(|q| q.steered)
        {
            if stop_reason != "error" {
                return;
            }
            let _ = clear_queued_prompts(state, client, remote_srv).await;
        }
        if matches!(ev, AcpEvent::Disconnected(_)) && state.queued_prompts.iter().any(|q| q.steered) {
            for q in &mut state.queued_prompts {
                q.steered = false;
            }
            broadcast_queue(state, remote_srv).await;
        }

        let acp_connected_now = matches!(ev, AcpEvent::Connected { .. })
            && matches!(state.backend, BackendKind::Agy | BackendKind::Kimi)
            && !state.remote_peer;
        let got_session_list = matches!(ev, AcpEvent::SessionList(_));
        if let AcpEvent::SessionReady { session_id, .. } = &ev
            && let Some(expected) = &state.opening_session_id
            && expected != session_id && !super::session_journal::is_placeholder_id(session_id)
        {
            state.connection = ConnectionState::Error;
            state.error_banner = Some("Agent opened a different session. Queued work was not sent.".into());
            state.worker_generation = state.worker_generation.wrapping_add(1);
            return;
        }
        let got_session_ready = matches!(ev, AcpEvent::SessionReady { .. });
        // A saved conversation keeps its model, and a rollover hands its own on.
        let new_session = matches!(&ev, AcpEvent::SessionReady { session_id, .. }
            if state.opening_session_id.is_none()
                && !state.sessions.iter().any(|s| s.matches(state.backend, Some(session_id))))
            && !matches!(state.rollover, RolloverPhase::WaitingNewSession { .. });
        let prompt_stop_reason = match &ev {
            AcpEvent::PromptFinished { stop_reason } => Some(stop_reason.clone()),
            _ => None,
        };
        let prompt_done = prompt_stop_reason.is_some();
        if matches!(prompt_stop_reason.as_deref(), Some("end_turn" | "success" | "stop"))
            && state.turn_active && !self.demo && !state.remote_peer
            && matches!(state.rollover, RolloverPhase::Idle)
            && let Some(crate::orbit::state::StreamItem::User { text, delivered: true, .. }) =
                state.items.iter().rev().find(|item| matches!(item, crate::orbit::state::StreamItem::User { .. }))
        {
            super::memory::learn(&state.cwd, text);
        }

        // Forward rate-limit and turn-completion signals to the background UsageTracker
        // (mirrors Orbit's bridge/server.mjs hooks).
        match &ev {
            AcpEvent::ClaudeRateLimit(info) => {
                let _ = self.globals.usage_cmd.send(UsageCommand::ClaudeRateLimit(info.clone()));
            }
            AcpEvent::RpcError { message, .. } => {
                let _ = self.globals.usage_cmd.send(UsageCommand::LimitError {
                    backend: state.backend,
                    text: message.clone(),
                });
            }
            AcpEvent::Disconnected(reason) => {
                let _ = self.globals.usage_cmd.send(UsageCommand::LimitError {
                    backend: state.backend,
                    text: reason.clone(),
                });
            }
            AcpEvent::PromptFinished { stop_reason } if stop_reason != "error" => {
                let _ = self.globals.usage_cmd.send(UsageCommand::TurnSucceeded {
                    backend: state.backend,
                });
            }
            _ => {}
        }

        if prompt_done
            && !self.demo
            && !state.remote_peer
            && let (Some(turn_start), Some(since)) = (state.turn_started_at, state.turn_started_wall)
        {
            let commands = super::runtime_env::extract_shell_commands(&state.tools, turn_start);
            if !commands.is_empty() {
                let cwd = state.cwd.clone();
                let files = tokio::task::spawn_blocking(move || {
                    super::runtime_env::changed_files_since(&cwd, since, &commands)
                })
                .await
                .unwrap_or_default();
                if !files.is_empty() {
                    let changed_ev = AcpEvent::FilesChanged(files);
                    super::session_journal::record(state, &changed_ev);
                    mirror_event_to_remote(&changed_ev, state, remote_srv).await;
                    state.handle_acp_event(changed_ev);
                }
            }
        }

        super::session_journal::record(state, &ev);
        mirror_event_to_remote(&ev, state, remote_srv).await;
        let got_peer_sessions = matches!(ev, AcpEvent::PeerSessions(_));
        // A hello also selects a session. Only the reply to this tab's request may release the prompt.
        if matches!(&ev, AcpEvent::Peer(change) if matches!(**change, super::remote::hello::PeerChange::StartupReady))
            && let Some((target, prompt)) = self.startup_prompt.take()
        {
            if state.remote_peer && state.backend == target && state.session_id.is_some() {
                state.peer_pending_prompt = Some(prompt);
            } else {
                state.set_toast("Unexpected agent. Nothing sent.");
            }
        }
        if matches!(ev, AcpEvent::Disconnected(_)) { self.startup_prompt = None; }
        if matches!(ev, AcpEvent::RpcError { .. } | AcpEvent::Disconnected(_)) {
            state.rollover = RolloverPhase::Idle;
        }
        state.handle_acp_event(ev);
        if state.remote_peer
            && state.connection == ConnectionState::Connected
            && state.session_id.is_some()
            && let Some(prompt) = state.peer_pending_prompt.take()
        {
            send_prompt_to_active_backend(prompt, state, client, remote_srv).await;
        }
        if got_peer_sessions
            && let Some((backend, id)) = self.restoring_peer_session.take()
            && let Some(AgentClient::RemotePhone(peer)) = client.as_ref()
        {
            if let Some(session) = state.sessions.iter().find(|row| row.matches(backend, Some(&id))).cloned() {
                match peer.session_history(&id) {
                    Ok(()) => state.handle_acp_event(AcpEvent::PeerCreated(session)),
                    Err(error) => state.set_toast(format!("Couldn't restore peer history: {error}")),
                }
            } else {
                state.set_toast("The previous conversation is unavailable on this peer");
            }
        }
        if prompt_done || got_session_ready {
            persist_worker.enqueue_flush(state);
        }

        if got_session_ready {
            update_prompt_title(state, None, !self.demo, persist_worker, bins);
            if !self.demo && !state.remote_peer
                && let Some(sid) = state.session_id.clone()
            {
                if state.queued_prompts.is_empty() {
                    super::session_journal::restore_queue(state, &sid);
                } else {
                    super::session_journal::persist_queue(state);
                }
            }
            if !self.demo && !state.remote_peer
                && let Some(session) = state.sessions.first()
                    .filter(|s| s.matches(state.backend, state.session_id.as_deref()) && !s.id.ends_with("-live"))
                    .cloned()
            {
                bins.sessions.send_if_modified(|saved| {
                    if saved.iter().any(|row| row.matches(session.backend, Some(&session.id))) {
                        return false;
                    }
                    saved.push(session);
                    true
                });
            }
            // Phase 3 of /rollover: pick up the handoff in the brand-new session.
            if let RolloverPhase::WaitingNewSession { handoff_path, model, mode } = state.rollover.clone() {
                state.rollover = RolloverPhase::Idle;
                apply_model_selection(&model, &model, state, client).await;
                apply_mode_selection(&mode, &mode, state, client, bins, acp_tx).await;
                let pickup_cmd = format!("/pickup {handoff_path}");
                state.set_toast("Rollover 3/3: picking up handoff…");
                // A phone that asked for it learns which conversation to move to.
                if let (Some(from), Some(srv)) = (state.flow_rollover_from.take(), remote_srv.as_ref()) {
                    let new = state.session_id.clone();
                    srv.broadcast_json(crate::orbit::remote::flow::rollover_done(&from, new.as_deref(), "Rolled over to a fresh session"));
                }
                send_prompt_to_active_backend(pickup_cmd, state, client, remote_srv).await;
            // A linked computer keeps its own mode; the direct API has only `chat`.
            } else if !state.remote_peer && !matches!(client, Some(AgentClient::Direct(_))) {
                let fresh = AppConfig::load();
                state.config.persist_agent_mode = fresh.persist_agent_mode;
                state.config.default_modes = fresh.default_modes;
                state.config.startup_modes = fresh.startup_modes;
                state.config.runtime_note = fresh.runtime_note;
                state.config.custom_instructions = fresh.custom_instructions;
                state.config.auto_title = fresh.auto_title;
                state.config.title_prompt = fresh.title_prompt;
                let desired = state.pinned_mode.clone()
                    .or_else(|| state.new_session_settings.as_ref().map(|(_, mode)| mode.clone()))
                    // Carried over from a direct API session: not a Kimi CLI mode.
                    .filter(|mode| state.backend != BackendKind::Kimi || mode != "chat")
                    .or_else(|| state.config.preferred_mode_for(state.backend))
                    .map(|m| crate::orbit::modes::normalize_mode(state.backend, &m))
                    .unwrap_or_else(|| crate::orbit::modes::normalize_mode(state.backend, &state.current_mode));
                let changed = desired != state.current_mode;
                state.current_mode = desired.to_string();
                let sync_agy = state.backend == BackendKind::Agy;
                if (changed || sync_agy)
                    && let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref())
                {
                    let _ = c.session_set_mode(sid, desired).await;
                }
            }
        }

        // If Claude switched into/out of `bypassPermissions` mid-turn, restart it now that the turn ended.
        if prompt_done
            && matches!(client.as_ref(), Some(AgentClient::Claude(c)) if c.take_restart_after_turn())
        {
            restart_claude_worker(state, client, bins, acp_tx).await;
        }

        // Drain the next queued prompt once a normal turn finishes (`server.mjs` `_drainQueue`).
        if let Some(ref reason) = prompt_stop_reason
            && reason != "error"
            && matches!(state.rollover, RolloverPhase::Idle)
            && !state.turn_active
            && !state.queued_prompts.is_empty()
        {
            drain_queued_prompt(state, client, remote_srv).await;
            persist_worker.enqueue_flush(state);
        }

        if let Some(reason) = prompt_stop_reason.as_deref()
            && let RolloverPhase::WritingHandoff { handoff_path, model, mode, worker, turn } = state.rollover.clone()
        {
            state.rollover = RolloverPhase::Idle;
            if worker != state.worker_generation || turn != state.turn_count
                || !state.queued_prompts.is_empty() || state.pending_permission.is_some()
                || !super::checkpoint::complete_handoff(&handoff_path, reason)
            {
                state.error_banner = Some("Rollover stopped. Check the handoff and any queued messages.".into());
                if let (Some(from), Some(srv)) = (state.flow_rollover_from.take(), remote_srv.as_ref()) {
                    srv.broadcast_json(crate::orbit::remote::flow::rollover_done(&from, None, "Rollover stopped: the handoff wasn't completed"));
                }
            } else if let Err(error) = persist_worker.barrier().await {
                state.persistence_error = Some(error);
            } else {
                *pending_agy_resume = ResumeMode::Fresh;
                switch_backend(state.backend, &ResumeMode::Fresh, state, client, bins, acp_tx).await;
                if client.is_some() {
                    state.rollover = RolloverPhase::WaitingNewSession { handoff_path, model, mode };
                    state.set_toast("Rollover 2/3: creating fresh session…");
                } else {
                    state.error_banner = Some(format!("Cannot open the new session. Handoff saved at {handoff_path}"));
                    if let (Some(from), Some(srv)) = (state.flow_rollover_from.take(), remote_srv.as_ref()) {
                        srv.broadcast_json(crate::orbit::remote::flow::rollover_done(&from, None, &format!("Couldn't open the new session; handoff saved at {handoff_path}")));
                    }
                }
            }
        }

        if let Some(srv) = remote_srv.as_ref() {
            srv.update_snapshot(build_remote_snapshot(state)).await;
        }
        if prompt_done && (state.config.auto_sync_cloud || state.config.auto_cloud()) && !state.items.is_empty() {
            // Syncs what was saved by hand; nothing saves a conversation by itself.
            let due = last_auto_sync.map(|t| t.elapsed().as_secs() >= 25).unwrap_or(true);
            if due {
                *last_auto_sync = Some(Instant::now());
                let _ = self.globals.sync_trigger.send(state.config.clone());
            }
        }
        if got_session_ready {
            let requested_model = state
                .new_session_settings
                .take()
                .map(|(model, _)| model)
                .filter(|m| !m.is_empty())
                .or_else(|| {
                    (state.backend == BackendKind::Agy)
                        .then(|| state.config.default_model_for(BackendKind::Agy))
                        .flatten()
                        .filter(|m| !crate::orbit::backend::is_legacy_agy_model(m))
                });
            let kimi = matches!(client.as_ref(), Some(AgentClient::Agy(c)) if c.backend() == BackendKind::Kimi);
            let requested_model = if kimi {
                let wanted = requested_model.or_else(|| state.config.default_model_for(BackendKind::Kimi));
                new_session
                    .then(|| crate::orbit::acp::kimi::session_model(&state.models, wanted.as_deref()))
                    .flatten()
            } else {
                requested_model
            };
            if let (Some(requested), Some(client), Some(id)) =
                (requested_model, client.as_ref(), state.session_id.as_deref())
            {
                let resolved = crate::orbit::backend::resolve_live_model_id(
                    &state.models,
                    &requested,
                    state.current_effort(),
                );
                if !resolved.is_empty() && resolved != state.current_model {
                    match client.session_set_model(id, &resolved).await {
                        Ok(()) => state.current_model = resolved,
                        Err(error) => state.set_toast(format!("Couldn't set session model: {error}")),
                    }
                }
            }
        }
        // Continue a saved turn before its queued follow-ups, once the exact session is ready.
        if got_session_ready
            && !self.demo
            && !state.remote_peer
            && matches!(state.rollover, RolloverPhase::Idle)
            && !state.turn_active
            && state.pending_permission.is_none()
            && client.is_some()
        {
            match &state.restored_work {
                RestoredWork::Continue(backend, id)
                    if state.backend == *backend && state.session_id.as_deref() == Some(id.as_str()) =>
                {
                    state.restored_work = RestoredWork::Interrupted;
                    dispatch_prompt_now(
                        "Continue the interrupted work from where you left off.".to_owned(),
                        state, client, remote_srv,
                    ).await;
                    if state.turn_active {
                        state.restored_work = RestoredWork::Normal;
                    }
                }
                RestoredWork::Continue(..) => state.restored_work = RestoredWork::Waiting,
                RestoredWork::Normal if !state.queued_prompts.is_empty() => {
                    drain_queued_prompt(state, client, remote_srv).await;
                }
                _ => {}
            }
            persist_worker.enqueue_flush(state);
            if let Some(srv) = remote_srv.as_ref() {
                srv.update_snapshot(build_remote_snapshot(state)).await;
            }
        }
        if acp_connected_now {
            if let Some(c) = client.as_ref() {
                match pending_agy_resume.clone() {
                    ResumeMode::Fresh => {
                        let _ = c.session_new(&state.cwd).await;
                    }
                    ResumeMode::ContinueLatest => {
                        let _ = c.session_list(&state.cwd).await;
                    }
                    ResumeMode::ResumeId(sid) => {
                        *pending_agy_resume = ResumeMode::Fresh;
                        let _ = c.session_load(&sid, &state.cwd).await;
                        state.set_toast(format!("Resuming {} session {sid}", state.backend.label()));
                    }
                }
            }
        } else if got_session_list && matches!(pending_agy_resume, ResumeMode::ContinueLatest) {
            *pending_agy_resume = ResumeMode::Fresh;
            if let Some(c) = client.as_ref() {
                if let Some(latest) = state.sessions.iter().filter(|s| s.backend == state.backend).max_by_key(|s| s.updated_ms).cloned() {
                    let _ = c.session_load(&latest.id, &state.cwd).await;
                    state.set_toast(format!("Continued session: {}", latest.title));
                } else {
                    let _ = c.session_new(&state.cwd).await;
                }
            }
        }
    }

    /// Publishes the agent being switched to before the (slow) switch itself runs.
    fn preview_switch(&mut self, cmd: &Cmd) {
        let Cmd::Pick(PickerKind::Backend, opt) = cmd else { return };
        let Some(target) = BackendKind::parse(&opt.id).filter(|t| *t != self.state.backend) else { return };
        // A peer tab stays on its link until the new session arrives.
        if self.state.remote_peer {
            return;
        }
        let old = self.state.clone();
        self.state.stream_revision.invalidate();
        self.state.set_backend(target);
        self.state.agent_name = target.label().to_string();
        self.state.connection = ConnectionState::Connecting;
        self.state.items.clear();
        self.state.session_id = None;
        self.state.opening_session_id = None;
        self.state.order_sessions();
        self.publish();
        self.state = old;
    }

    #[allow(clippy::too_many_arguments)]
    async fn on_cmd(
        &mut self,
        cmd: Cmd,
        persist_worker: &super::session_journal::PersistWorker,
        client: &mut Option<AgentClient>,
        remote_srv: &mut Option<RemoteServer>,
        pending_agy_resume: &mut ResumeMode,
        bins: &BinPaths,
        acp_tx: &mpsc::UnboundedSender<AcpEvent>,
        remote_tx: &mpsc::UnboundedSender<RemoteEvent>,
    ) {
        let persist = !self.demo;
        let state = &mut self.state;
        match cmd {
            Cmd::RenameSession { backend, id, title } => {
                if let Some(title) = rename_session(state, client, persist, backend, &id, &title)
                    && persist
                {
                    bins.sessions.send_modify(|saved| {
                        if let Some(row) = saved.iter_mut().find(|s| s.matches(backend, Some(&id))) {
                            row.title = title;
                        }
                    });
                }
            }
            Cmd::PinSession { backend, id, pinned } => {
                if pin_session(state, client, persist, backend, &id, pinned) && persist {
                    bins.sessions.send_modify(|saved| {
                        if let Some(row) = saved.iter_mut().find(|s| s.matches(backend, Some(&id))) {
                            row.pinned = pinned;
                        }
                        saved.sort_by_key(|s| (std::cmp::Reverse(s.pinned), std::cmp::Reverse(s.updated_ms)));
                    });
                }
            }
            Cmd::DeleteSession { backend, id } => {
                if delete_session(state, client, persist, backend, &id) && persist {
                    bins.sessions.send_modify(|saved| saved.retain(|row| !row.matches(backend, Some(&id))));
                }
            }
            Cmd::NewSession { cwd, model, mode } => {
                self.title_filter = None;
                self.comment_filter = Default::default();
                super::session_journal::reset(state);
                state.cwd = cwd.clone();
                state.reset_conversation();
                let normalized_mode = crate::orbit::modes::normalize_mode(state.backend, &mode);
                state.current_mode = normalized_mode.to_string();
                state.new_session_settings = Some((model, normalized_mode.to_string()));
                state.connection = ConnectionState::Connecting;
                if let Some(AgentClient::Agy(c)) = client.as_ref()
                    && !crate::orbit::direct_chat::wants(state.backend, &ResumeMode::Fresh)
                {
                    let _ = c.session_new(&cwd).await;
                } else {
                    switch_backend(state.backend, &ResumeMode::Fresh, state, client, bins, acp_tx).await;
                }
            }
            Cmd::LoadSession { session, cwd } => {
                self.title_filter = None;
                self.comment_filter = Default::default();
                super::session_journal::reset(state);
                state.cwd = cwd.clone();
                state.reset_conversation();
                state.opening_session_id = Some(session.id.clone());
                state.connection = ConnectionState::Connecting;
                super::session_journal::restore_async(state, &session.id).await;
                let resume = ResumeMode::ResumeId(session.id.clone());
                if session.backend == BackendKind::Agy
                    && !crate::orbit::direct_chat::is_direct_session(&session.id)
                    && let Some(AgentClient::Agy(c)) = client.as_ref()
                    && c.backend() == BackendKind::Agy
                {
                    let _ = c.session_load(&session.id, &cwd).await;
                } else {
                    if matches!(session.backend, BackendKind::Agy | BackendKind::Kimi) {
                        *pending_agy_resume = resume.clone();
                    }
                    switch_backend(session.backend, &resume, state, client, bins, acp_tx).await;
                }
            }
            Cmd::NewPeerSession => {
                if let Some(AgentClient::RemotePhone(peer)) = client.as_ref() {
                    new_peer_session(peer, state);
                }
            }
            Cmd::Submit(text) => {
                // Orbit Deck's composer Enter (minus autocomplete, which the UI resolves).
                let trimmed = text.trim().to_string();
                if trimmed.is_empty() {
                    return;
                }
                state.record_prompt_history(&trimmed);
                if trimmed.starts_with(['/', '!']) {
                    execute_slash_command(
                        &trimmed, state, client, remote_srv, pending_agy_resume, bins, acp_tx,
                        remote_tx,
                    )
                    .await;
                } else {
                    update_prompt_title(state, Some(&trimmed), persist, persist_worker, bins);
                    state.randomize_thinking_anim();
                    state.fixed_turn_elapsed_secs = None;
                    send_prompt_to_active_backend(trimmed, state, client, remote_srv).await;
                }
            }
            Cmd::EditQueued { id, text } if state.remote_peer => peer_ops::edit_queued(state, client, &id, &text),
            Cmd::RefreshPeerUsage => peer_ops::refresh(state, client, "usage:refresh"),
            Cmd::DetectAgents if state.remote_peer => peer_ops::refresh(state, client, "versions:refresh"),
            Cmd::EditQueued { id, text } => {
                if let Err(message) = edit_queued_prompt_with_persist(&id, text, state, remote_srv, Some(persist_worker)).await {
                    state.set_toast(message);
                }
            }
            Cmd::ResendUnseen => resend_unseen_messages(state, client, remote_srv).await,
            Cmd::PinMode(mode) => pin_mode(mode, state, client, bins, acp_tx).await,
            Cmd::Halt => {
                self.title_filter = None;
                state.title_filter_armed = false;
                let had_queue = !state.queued_prompts.is_empty();
                halt_active_agent(state, client, bins, acp_tx).await;
                if had_queue && state.queued_prompts.is_empty() {
                    broadcast_queue(state, remote_srv).await;
                }
            }
            Cmd::Permission(id, kinds) => {
                respond(state, client, id, Reply::Kinds(&kinds), self.demo);
            }
            Cmd::Answer(id, answers) => {
                respond(state, client, id, Reply::Answers(&answers), self.demo);
            }
            Cmd::Choose(id, option) => {
                respond(state, client, id, Reply::Option(&option), self.demo);
            }
            Cmd::Palette(id) => {
                run_palette_action(
                    &id, state, client, remote_srv, pending_agy_resume, bins, acp_tx,
                    remote_tx,
                )
                .await
            }
            Cmd::OpenPicker(kind) => state.open_picker(kind),
            Cmd::OpenSessionPicker => state.open_picker(PickerKind::Session),
            Cmd::Pick(kind, opt) => apply_picker_choice(kind, Some(opt), state, client, bins, acp_tx, pending_agy_resume).await,
            Cmd::ClosePicker => state.active_picker = None,
            Cmd::Sidebar(section, index) => {
                state.sidebar_section = section;
                state.sidebar_index = index;
                activate_sidebar_selection(
                    state, client, remote_srv, pending_agy_resume, bins, acp_tx, remote_tx,
                )
                .await;
            }
            Cmd::ToggleRemote => toggle_remote_server(bins, state, remote_srv, remote_tx.clone()).await,
            Cmd::PairDecision(accept) => {
                if let Some(server) = remote_srv.as_ref().filter(|_| state.remote_pair_code.take().is_some()) {
                    server.decide_pairing(accept);
                } else {
                    state.set_toast("No device is asking to pair");
                }
            }
            Cmd::ForgetDevices => forget_devices(state),
            Cmd::SyncConfig(cfg) => state.config = *cfg,
            Cmd::Config(cfg) => {
                let model = state.current_model.clone();
                let before = state.config.effort_for_model(&model);
                state.config = *cfg;
                // A changed default effort applies to this session too (without re-saving it,
                // as `set_effort` would, over the global default).
                let after = state.config.effort_for_model(&model);
                if after != before
                    && let Some(i) = state.effort_levels.iter().position(|e| e.eq_ignore_ascii_case(&after))
                {
                    state.effort_idx = i;
                }
            }
            Cmd::DisconnectPeer => {
                if !state.remote_peer { return; }
                if let Some(old) = client.take() { old.shutdown().await; }
                let (backend, cwd) = state.local_workspace.take().unwrap_or_else(|| {
                    (state.config.backend, std::env::current_dir().unwrap_or_default().to_string_lossy().into_owned())
                });
                state.cwd = cwd;
                state.peer = Default::default();
                *pending_agy_resume = ResumeMode::Fresh;
                switch_backend(backend, &ResumeMode::Fresh, state, client, bins, acp_tx).await;
            }
            Cmd::Connect { url, token, workspace, fingerprint } => {
                connect_peer(&url, &token, &workspace, fingerprint.as_deref(), state, client, acp_tx, bins).await;
            }
            Cmd::PeerWorkspace(workspace) => {
                state.peer_workspace = workspace;
            }
            Cmd::DetectAgents => {
                let agy = bins.agy.clone();
                let claude = bins.claude.clone();
                let codex = bins.codex.clone();
                let kimi = bins.kimi.clone();
                let ollama = state.config.ollama_url.clone();
                if let Ok(registry) = tokio::task::spawn_blocking(move || {
                    AgentRegistry::detect(&agy, &claude, &codex, &kimi, &ollama)
                })
                .await
                {
                    let _ = bins.agents.send(registry.clone());
                    state.agent_registry = registry;
                }
            }
            Cmd::CloudOpen(conversation) => show_cloud_conversation(state, &conversation),
            Cmd::DismissOverlays => {
                state.show_settings = false;
                state.show_keybinds = false;
                state.show_setup = false;
                state.show_palette = false;
            }
            Cmd::ToggleThought(index) => {
                if let Some(crate::orbit::state::StreamItem::Assistant { thought_expanded, .. }) =
                    state.items.get_mut(index)
                {
                    *thought_expanded = !*thought_expanded;
                }
            }
            Cmd::ToggleTool(id) => {
                if let Some(t) = state.tools.iter_mut().find(|t| t.id == id) {
                    t.expanded = !t.expanded;
                }
            }
            Cmd::Shutdown => {}
        }
    }
}

/// Start the process-wide background services: the 5 h / 7 day limits scanner (ported from
/// Orbit's `bridge/server.mjs`) and the cloud sync loop. Returns the shared [`Globals`].
pub fn start_globals(
    rt: &tokio::runtime::Handle,
    config: &AppConfig,
    repaint: Arc<dyn Fn() + Send + Sync>,
    toasts: mpsc::UnboundedSender<String>,
) -> Globals {
    let bins = BinPaths::defaults(&config.ollama_url);
    let sessions = bins.sessions.clone();
    rt.spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            if let Ok(discovered) = tokio::task::spawn_blocking(listed_sessions).await {
                sessions.send_modify(|saved| {
                    let metadata = crate::orbit::session_meta::SessionMeta::load();
                    crate::orbit::acp::SessionSummary::merge_into(saved, &discovered);
                    metadata.apply_all(saved);
                });
                // The transcripts just read were parsed on a worker thread, which keeps its memory.
                apphost::memory::give_back();
            }
        }
    });
    // Refresh full agent detection (including the Ollama TCP check) off the UI thread so startup
    // never blocks on a 100 ms loopback connect timeout.
    {
        let agy = bins.agy.clone();
        let claude = bins.claude.clone();
        let codex = bins.codex.clone();
        let kimi = bins.kimi.clone();
        let ollama = config.ollama_url.clone();
        let agents_tx = bins.agents.clone();
        rt.spawn(async move {
            if let Ok(registry) = tokio::task::spawn_blocking(move || {
                AgentRegistry::detect(&agy, &claude, &codex, &kimi, &ollama)
            })
            .await
            {
                let _ = agents_tx.send(registry);
            }
        });
    }
    let agy_available = bins.agents.borrow().is_installed(BackendKind::Agy);
    if agy_available {
        let pool = bins.acp_pool.clone();
        rt.spawn(async move {
            pool.prewarm();
        });
    }
    let (limits_tx, limits_rx) = watch::channel(LimitsSnapshot::default());
    let (usage_cmd_tx, mut usage_cmd_rx) = mpsc::unbounded_channel::<UsageCommand>();
    let (caps_tx, mut caps_rx) = watch::channel(caps_of(config));
    let agy_bin = bins.agy.clone();
    let usage_repaint = repaint.clone();
    rt.spawn(async move {
        let tracker = Arc::new(Mutex::new(UsageTracker::new(agy_bin, agy_available)));
        // Publish persisted + local readings immediately so the sidebar isn't empty while
        // `agy usage --json` and Claude OAuth run.
        {
            let [agy_5h, agy_7d, _, _] = *caps_rx.borrow();
            let tr = tracker.clone();
            if let Ok(initial) = tokio::task::spawn_blocking(move || {
                let mut guard = tr.lock().unwrap_or_else(|p| p.into_inner());
                guard.snapshot_fast(agy_5h, agy_7d)
            })
            .await
            {
                let _ = limits_tx.send(initial);
                (usage_repaint)();
            }
        }
        let mut force_next = false;
        let mut fast_only = false;
        loop {
            let [agy_5h, agy_7d, _, _] = *caps_rx.borrow_and_update();
            let tr = tracker.clone();
            let force = std::mem::take(&mut force_next);
            let fast = std::mem::take(&mut fast_only);
            let snap = tokio::task::spawn_blocking(move || {
                let mut guard = tr.lock().unwrap_or_else(|p| p.into_inner());
                if fast && !force {
                    guard.snapshot_fast(agy_5h, agy_7d)
                } else {
                    guard.scan(force, agy_5h, agy_7d)
                }
            })
            .await;
            let mut interval = IDLE_REFRESH_INTERVAL;
            if let Ok(s) = snap {
                if s.needs_fast_refresh(now_ms()) {
                    interval = AUTO_REFRESH_INTERVAL;
                }
                if limits_tx.send(s).is_err() {
                    break;
                }
                (usage_repaint)();
            }
            tokio::select! {
                () = tokio::time::sleep(interval) => {}
                Ok(()) = caps_rx.changed() => {
                    fast_only = true;
                }
                Some(cmd) = usage_cmd_rx.recv() => {
                    let tr = tracker.clone();
                    match cmd {
                        UsageCommand::Refresh { force } => {
                            force_next = force;
                        }
                        UsageCommand::ClaudeRateLimit(info) => {
                            let _ = tokio::task::spawn_blocking(move || {
                                let mut guard = tr.lock().unwrap_or_else(|p| p.into_inner());
                                guard.note_claude_rate_limit(&info);
                            }).await;
                            fast_only = true;
                        }
                        UsageCommand::LimitError { backend, text } => {
                            let matched = tokio::task::spawn_blocking(move || {
                                let mut guard = tr.lock().unwrap_or_else(|p| p.into_inner());
                                guard.note_limit_error(backend, &text)
                            }).await.unwrap_or(false);
                            if !matched {
                                continue;
                            }
                            fast_only = true;
                        }
                        UsageCommand::TurnSucceeded { backend } => {
                            let _ = tokio::task::spawn_blocking(move || {
                                let mut guard = tr.lock().unwrap_or_else(|p| p.into_inner());
                                guard.clear_limit_error(backend);
                            }).await;
                        }
                    }
                }
            }
        }
    });

    // Auto-sync: at start, every 5 minutes and after turns. It reads the saved config each time,
    // so switching it on or off in Settings needs no restart.
    let (sync_trigger_tx, mut sync_trigger_rx) = mpsc::unbounded_channel::<AppConfig>();
    rt.spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let mut periodic = tokio::time::interval(Duration::from_secs(300));
        loop {
            let triggered = tokio::select! {
                _ = periodic.tick() => None,
                got = sync_trigger_rx.recv() => match got {
                    Some(cfg) => Some(cfg),
                    None => break,
                },
            };
            let cfg = triggered.unwrap_or_else(AppConfig::load);
            let cloud = cfg.auto_cloud();
            if !cloud && !cfg.auto_sync_agent_setup {
                continue;
            }
            if let Ok(rep) = tokio::task::spawn_blocking(move || crate::orbit::sync::sync_all(&cfg)).await
                && !rep.summary.is_empty()
                && rep.summary != "Nothing configured to sync" {
                    let _ = toasts.send(rep.summary);
                }
        }
    });
    Globals {
        bins,
        limits: limits_rx,
        usage_cmd: usage_cmd_tx,
        sync_trigger: sync_trigger_tx,
        caps: Arc::new(caps_tx),
        repaint,
    }
}

/// The four usage budgets of `config`: agy 5 h and 7 d, Claude 5 h and 7 d.
pub fn caps_of(config: &AppConfig) -> [u64; 4] {
    [config.agy_5h_cap, config.agy_7d_cap, config.claude_5h_cap, config.claude_7d_cap]
}

/// Globals for demo/screenshot runs: no limits scanner, no cloud sync.
pub fn demo_globals(config: &AppConfig, repaint: Arc<dyn Fn() + Send + Sync>) -> Globals {
    let (limits_tx, limits_rx) = watch::channel(LimitsSnapshot::default());
    std::mem::forget(limits_tx);
    let (usage_cmd, _usage_rx) = mpsc::unbounded_channel();
    let (sync_trigger, _rx) = mpsc::unbounded_channel();
    let caps = Arc::new(watch::channel(caps_of(config)).0);
    Globals { bins: BinPaths::defaults(&config.ollama_url), limits: limits_rx, usage_cmd, sync_trigger, caps, repaint }
}
