#![allow(dead_code)]
use crate::orbit::acp::protocol::ToolUpdatePayload;
use crate::orbit::acp::{
    AcpEvent, ModeOption, ModelOption, PermissionRequest, PlanEntry, RawLogEntry, SessionSummary,
    SlashCommandInfo, ToolCallKind, ToolCallStatus,
};
use crate::orbit::backend::BackendKind;
use crate::orbit::config::{AppConfig, ThemeMode};
use crate::orbit::agents::AgentRegistry;
use crate::orbit::theme::Theme;
use crate::orbit::usage::LimitsSnapshot;
use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::time::{Duration, Instant};

fn is_auxiliary_rpc_error(context: &str) -> bool {
    matches!(
        context,
        "JSON-RPC parse" | "rpc" | "session/list" | "session/set_mode" | "session/set_model"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Composer,
    Stream,
    Sidebar,
    Inspector,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Reconnecting,
    Error,
    Demo,
}

impl ConnectionState {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Connecting | Self::Reconnecting => "◐",
            Self::Connected => "●",
            Self::Error => "×",
            Self::Demo => "◆",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Connecting => "Connecting",
            Self::Connected => "Connected",
            Self::Reconnecting => "Reconnecting",
            Self::Error => "Disconnected",
            Self::Demo => "Preview",
        }
    }
}

#[derive(Debug, Clone)]
pub enum StreamItem {
    User {
        text: String,
        timestamp: String,
        /// False when the message was sent while offline or rejected before the agent saw it.
        delivered: bool,
    },
    Assistant {
        thought: String,
        thought_expanded: bool,
        thought_seconds: Option<f32>,
        markdown: String,
        streaming: bool,
        elapsed_secs: Option<f32>,
    },
    ToolInline {
        tool_call_id: String,
    },
    SystemNote {
        text: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone)]
pub struct ToolCallRecord {
    pub id: String,
    pub title: String,
    pub kind: ToolCallKind,
    pub status: ToolCallStatus,
    pub raw_input: String,
    pub raw_output: String,
    pub diff_preview: Option<String>,
    pub locations: Vec<String>,
    /// Sub-agent tool calls point at their Task/Agent call; the UI nests them.
    pub parent_id: Option<String>,
    /// Text a sub-agent wrote (on its Task/Agent call).
    pub agent_text: Option<String>,
    pub started_at: Instant,
    pub duration_ms: Option<u64>,
    pub expanded: bool,
}

impl ToolCallRecord {
    /// Whether this call represents a sub-agent (Claude Task/Agent, normalized agy sub-agent,
    /// or a legacy unnormalized `invoke_subagent` call).
    pub fn is_sub_agent(&self) -> bool {
        if self.kind == ToolCallKind::Agent {
            return true;
        }
        let lower = self.title.to_ascii_lowercase();
        lower.starts_with("sub-agent")
            || lower.starts_with("subagent")
            || lower.starts_with("task")
            || lower.starts_with("agent")
            || lower == "run invoke_subagent"
            || lower == "invoke_subagent"
            || self.raw_input.contains("\"subagent_type\"")
    }

    /// Whether this is a shell command the agent left running in the background: Claude Code's
    /// `Bash`/`PowerShell` with `run_in_background` (or moved there later) and its `Monitor`,
    /// Kimi's `Shell`, or an agy command that went asynchronous.
    pub fn is_background_shell(&self) -> bool {
        let title = self.title.to_ascii_lowercase();
        let shell = self.kind == ToolCallKind::Execute
            || matches!(title.as_str(), "bash" | "powershell" | "shell" | "run_command" | "monitor")
            || title.starts_with("shell:");
        if !shell || self.is_sub_agent() {
            return false;
        }
        if title == "monitor" {
            return true;
        }
        if self.raw_input.contains("run_in_background")
            && serde_json::from_str::<serde_json::Value>(&self.raw_input)
                .is_ok_and(|v| v["run_in_background"] == true)
        {
            return true;
        }
        launched_in_background(&self.raw_output)
    }

    pub fn duration_label(&self) -> String {
        let ms = self
            .duration_ms
            .unwrap_or_else(|| self.started_at.elapsed().as_millis() as u64);
        if ms < 1000 {
            format!("{ms}ms")
        } else {
            format!("{:.1}s", ms as f64 / 1000.0)
        }
    }
}

/// Whether a shell call's result is the launch note of a background command. Only its start is
/// checked, so a command that merely prints these words isn't one.
fn launched_in_background(output: &str) -> bool {
    let block = output.starts_with('[').then(|| serde_json::from_str::<serde_json::Value>(output).ok()).flatten();
    let text = block.as_ref().and_then(|v| v[0]["text"].as_str()).unwrap_or(output);
    [
        "Command running in background with ID",
        "Command was manually backgrounded",
        "Tool is running as a background",
        "Background command ID",
    ]
    .iter()
    .any(|note| text.starts_with(note))
}

#[derive(Debug, Clone)]
pub struct SubagentTask {
    pub name: String,
    pub role: String,
    pub status: ToolCallStatus,
    pub elapsed_label: String,
}

#[derive(Debug, Clone)]
pub struct CommandPaletteItem {
    pub id: &'static str,
    pub label: String,
    pub shortcut: String,
    pub category: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Model,
    Mode,
    Effort,
    Backend,
    Session,
    Workspace,
}

impl PickerKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Model => "Select model",
            Self::Mode => "Select mode",
            Self::Effort => "Select reasoning effort",
            Self::Backend => "Select agent engine",
            Self::Session => "Resume conversation",
            Self::Workspace => "Switch workspace",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "model" | "models" => Some(Self::Model),
            "mode" | "modes" => Some(Self::Mode),
            "effort" => Some(Self::Effort),
            "backend" | "engine" => Some(Self::Backend),
            "session" | "sessions" | "resume" => Some(Self::Session),
            "workspace" | "workspaces" | "cd" => Some(Self::Workspace),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PickerOption {
    pub id: String,
    pub label: String,
    pub description: String,
    pub active: bool,
    pub restricted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RolloverPhase {
    Idle,
    WritingHandoff {
        backend: BackendKind,
        cwd: String,
        model: String,
        mode: String,
    },
    WaitingNewSession {
        handoff_path: Option<String>,
        model: String,
        mode: String,
    },
}

/// Independent state for the second tiled agent pane (`Ctrl+\` or `/split`).
#[derive(Debug, Clone)]
pub struct SecondaryPane {
    pub backend: BackendKind,
    pub connection: ConnectionState,
    pub agent_name: String,
    pub session_id: Option<String>,
    pub cwd: String,
    pub current_model: String,
    pub current_mode: String,
    pub items: Vec<StreamItem>,
    pub tools: Vec<ToolCallRecord>,
    pub plan: Vec<PlanEntry>,
    pub subagents: Vec<SubagentTask>,
    pub pending_permission: Option<PermissionRequest>,
    pub permission_queue: VecDeque<PermissionRequest>,
    pub error_banner: Option<String>,
    pub turn_active: bool,
    pub turn_started_at: Option<Instant>,
    pub stream_scroll: u16,
    pub stream_auto_follow: bool,
    pub input_lines: Vec<String>,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub used_tokens: u64,
    pub max_tokens: u64,
}

impl SecondaryPane {
    pub fn new(backend: BackendKind, cwd: String) -> Self {
        let (default_model, default_mode) = match backend {
            BackendKind::Agy => (crate::orbit::backend::AGY_DEFAULT_MODEL, "code"),
            BackendKind::Claude => (crate::orbit::backend::CLAUDE_DEFAULT_MODEL, "default"),
            BackendKind::Codex => (crate::orbit::backend::CODEX_DEFAULT_MODEL, "workspace-write"),
            BackendKind::Kimi => ("kimi-k3.1-pro", "manual"),
            BackendKind::Local => ("gemma4:12b", "chat"),
        };
        Self {
            backend,
            connection: ConnectionState::Connecting,
            agent_name: backend.label().to_string(),
            session_id: None,
            cwd,
            current_model: default_model.to_string(),
            current_mode: default_mode.to_string(),
            items: Vec::new(),
            tools: Vec::new(),
            plan: Vec::new(),
            subagents: Vec::new(),
            pending_permission: None,
            permission_queue: VecDeque::new(),
            error_banner: None,
            turn_active: false,
            turn_started_at: None,
            stream_scroll: 0,
            stream_auto_follow: true,
            input_lines: vec![String::new()],
            cursor_row: 0,
            cursor_col: 0,
            used_tokens: 0,
            max_tokens: 200_000,
        }
    }

    pub fn push_user_message(&mut self, text: String) {
        let ts = chrono::Local::now().format("%H:%M").to_string();
        self.items.push(StreamItem::User {
            text,
            timestamp: ts,
            delivered: true,
        });
        self.turn_active = true;
        self.turn_started_at = Some(Instant::now());
        self.stream_auto_follow = true;
        self.error_banner = None;
    }

    pub fn handle_event(&mut self, ev: AcpEvent) {
        match ev {
            AcpEvent::Connected { agent_name, .. } => {
                self.connection = ConnectionState::Connected;
                self.agent_name = agent_name;
                self.error_banner = None;
            }
            AcpEvent::SessionReady {
                session_id,
                current_mode,
                current_model,
                ..
            } => {
                self.session_id = Some(session_id);
                self.connection = ConnectionState::Connected;
                if let Some(m) = current_mode {
                    self.current_mode = m;
                }
                if let Some(m) = current_model {
                    self.current_model = m;
                }
            }
            AcpEvent::AgentMessageChunk(chunk) => {
                let needs_new = !matches!(
                    self.items.last(),
                    Some(StreamItem::Assistant {
                        streaming: true,
                        ..
                    })
                );
                if needs_new {
                    self.items.push(StreamItem::Assistant {
                        thought: String::new(),
                        thought_expanded: false,
                        thought_seconds: None,
                        markdown: String::new(),
                        streaming: true,
                        elapsed_secs: None,
                    });
                }
                if let Some(StreamItem::Assistant { markdown, .. }) = self.items.last_mut() {
                    markdown.push_str(&chunk);
                    self.used_tokens = self
                        .used_tokens
                        .saturating_add((chunk.len() as u64 / 4).max(1));
                }
            }
            AcpEvent::AgentThoughtChunk(chunk) => {
                if let Some(StreamItem::Assistant { streaming, markdown, .. }) = self.items.last_mut()
                    && *streaming
                    && !markdown.trim_matches('\n').is_empty()
                {
                    *streaming = false;
                }
                let needs_new = !matches!(
                    self.items.last(),
                    Some(StreamItem::Assistant {
                        streaming: true,
                        ..
                    })
                );
                if needs_new {
                    self.items.push(StreamItem::Assistant {
                        thought: String::new(),
                        thought_expanded: false,
                        thought_seconds: None,
                        markdown: String::new(),
                        streaming: true,
                        elapsed_secs: None,
                    });
                }
                if let Some(StreamItem::Assistant { thought, .. }) = self.items.last_mut() {
                    thought.push_str(&chunk);
                }
            }
            AcpEvent::UserMessageChunk(chunk) => {
                if let Some(StreamItem::Assistant { streaming, .. }) = self.items.last_mut() {
                    *streaming = false;
                }
                self.items.push(StreamItem::User {
                    text: chunk,
                    timestamp: String::new(),
                    delivered: true,
                });
            }
            AcpEvent::ToolCall(p) => {
                if let Some(entries) = crate::orbit::acp::protocol::parse_plan_from_tool(
                    p.title.as_deref(),
                    p.raw_input.as_deref(),
                ) {
                    self.plan = entries;
                }
                let id = p.tool_call_id.clone();
                self.tools.push(ToolCallRecord {
                    id: id.clone(),
                    title: p.title.unwrap_or_else(|| "Tool".to_string()),
                    kind: p.kind.unwrap_or(ToolCallKind::Other),
                    status: p.status.unwrap_or(ToolCallStatus::InProgress),
                    raw_input: p.raw_input.unwrap_or_default(),
                    raw_output: p.raw_output.unwrap_or_default(),
                    diff_preview: p.diff_preview,
                    locations: p.locations,
                    parent_id: p.parent_id,
                    agent_text: None,
                    started_at: Instant::now(),
                    duration_ms: None,
                    expanded: false,
                });
                self.items.push(StreamItem::ToolInline { tool_call_id: id });
            }
            AcpEvent::ToolCallUpdate(p) => {
                if let Some(tc) = self.tools.iter_mut().find(|t| t.id == p.tool_call_id) {
                    if let Some(title) = p.title {
                        tc.title = title;
                    }
                    if let Some(s) = p.status {
                        tc.status = s;
                    }
                    if let Some(inp) = p.raw_input {
                        tc.raw_input = inp;
                    }
                    if let Some(o) = p.raw_output {
                        tc.raw_output = o;
                    }
                    if let Some(entries) = crate::orbit::acp::protocol::parse_plan_from_tool(
                        Some(&tc.title),
                        Some(&tc.raw_input),
                    ) {
                        self.plan = entries;
                    }
                }
            }
            AcpEvent::PlanUpdate(entries) => {
                self.plan = entries;
            }
            AcpEvent::PermissionResolved(rpc_id) => {
                self.permission_queue.retain(|req| req.rpc_id != rpc_id);
                if self.pending_permission.as_ref().is_some_and(|req| req.rpc_id == rpc_id) {
                    self.pending_permission = self.permission_queue.pop_front();
                }
            }
            AcpEvent::PermissionRequested(req) => {
                if self.pending_permission.is_none() {
                    self.pending_permission = Some(req);
                } else {
                    self.permission_queue.push_back(req);
                }
            }
            AcpEvent::PromptFinished { .. } => {
                self.turn_active = false;
                let elapsed = self.turn_started_at.map(|t| t.elapsed().as_secs_f32());
                if let Some(StreamItem::Assistant {
                    streaming,
                    elapsed_secs,
                    ..
                }) = self.items.last_mut()
                {
                    *streaming = false;
                    *elapsed_secs = elapsed;
                }
            }
            AcpEvent::RpcError { context, message } => {
                if !is_auxiliary_rpc_error(&context) {
                    self.turn_active = false;
                }
                self.error_banner = Some(format!("{context}: {message}"));
            }
            AcpEvent::Disconnected(reason) => {
                self.turn_active = false;
                self.connection = ConnectionState::Error;
                self.error_banner = Some(reason);
            }
            _ => {}
        }
    }
}

/// A prompt queued while a turn is running (matches `agy-pocket/bridge/server.mjs` `_enqueue`
/// and `android-egui/src/chat.rs` `model.queued`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedPrompt {
    pub id: String,
    pub text: String,
    pub steered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarSection {
    Workspaces,
    Sessions,
    Backend,
    Models,
    Modes,
    Commands,
}

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub theme: Theme,
    pub focus: FocusPane,
    pub backend: BackendKind,

    // Connection & session metadata
    pub connection: ConnectionState,
    pub agent_name: String,
    pub agent_version: String,
    pub session_id: Option<String>,
    pub(super) session_journal: Option<super::session_journal::Journal>,
    pub cwd: String,
    pub workspaces: Vec<String>,
    pub sessions: Vec<SessionSummary>,
    pub remote_peer: bool,
    /// The way to the linked computer's files and shells, while connected.
    pub peer_link: Option<crate::orbit::remote::link::PeerLink>,
    /// This computer's limits while `limits` shows a peer's.
    pub local_limits: crate::orbit::usage::LimitsSnapshot,
    /// Typed with `/codex …` on a peer tab: sent once that session opens.
    pub peer_pending_prompt: Option<String>,
    pub peer_url: String,
    pub peer_workspace: String,
    pub(crate) background_tasks: BTreeSet<String>,
    pub(crate) new_session_settings: Option<(String, String)>,
    pub(crate) worker_generation: u64,
    pub(crate) opening_session_id: Option<String>,
    pub(crate) restored_work: super::core::RestoredWork,
    pub modes: Vec<ModeOption>,
    pub current_mode: String,
    pub models: Vec<ModelOption>,
    pub current_model: String,
    pub effort_levels: Vec<&'static str>,
    pub effort_idx: usize,
    pub slash_commands: Vec<SlashCommandInfo>,

    // Conversation & live state
    pub items: Vec<StreamItem>,
    pub queued_prompts: Vec<QueuedPrompt>,
    pub tools: Vec<ToolCallRecord>,
    pub plan: Vec<PlanEntry>,
    pub subagents: Vec<SubagentTask>,
    pub pending_permission: Option<PermissionRequest>,
    pub permission_queue: VecDeque<PermissionRequest>,
    pub error_banner: Option<String>,
    pub token_limit_error: Option<String>,
    pub toast: Option<(String, Instant)>,

    // Turn & usage metrics
    pub turn_active: bool,
    pub turn_started_at: Option<Instant>,
    pub thought_started_at: Option<Instant>,
    pub turn_started_wall: Option<std::time::SystemTime>,
    pub fixed_turn_elapsed_secs: Option<u64>,
    /// Whether the lightweight `[Acrux runtime]` capability note was already sent for this session.
    pub runtime_context_sent: bool,
    /// Whether a model-generated title was already requested for this session.
    pub model_title_requested: bool,
    /// Whether the current session's title is only a provisional first-prompt fallback.
    pub provisional_title: bool,
    /// Whether the user manually renamed this session (suppresses overwriting with a model title).
    pub manual_title_set: bool,
    /// Armed when the active turn injected a `[Title]` instruction so `Core` filters its reply.
    pub title_filter_armed: bool,
    /// Optional per-prompt `(auto_title, title_prompt)` override sent by a linked phone.
    pub title_override: Option<(bool, Option<String>)>,
    /// Shell-modified files detected via `changed_files_since`, keyed by the turn's `User` item index
    /// (or `usize::MAX` if no preceding `User` item exists).
    pub turn_changed_files: std::collections::BTreeMap<usize, Vec<String>>,
    /// Prompt tokens of the last call: how full the context window is.
    pub used_tokens: u64,
    /// Size of the context window; 0 until it is known ([`Self::context_window`]).
    pub max_tokens: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    pub turn_count: u32,
    /// What the last turn cost.
    pub cost_usd: Option<f64>,
    /// `cost_usd` is the agent's own figure for this turn, not worked out from list prices.
    pub cost_reported: bool,
    pub tokens_per_sec: Option<f32>,
    pub stream_rate: crate::orbit::session_usage::StreamRate,
    /// The counts come from the agent; before that they are estimates.
    pub usage_exact: bool,
    /// The window the agent reported, and the model it was for.
    pub reported_window: Option<(String, u64)>,
    /// Goes up when the counts are cleared, so they are read again.
    pub usage_epoch: u32,
    pub limits: LimitsSnapshot,

    // Mobile remote control (agy-pocket bridge)
    pub remote_url: Option<String>,
    /// The pairing link that invites the next device, while sharing.
    pub remote_link: Option<String>,
    /// A device is asking to pair: the code both sides have to show.
    pub remote_pair_code: Option<String>,
    pub remote_clients: usize,

    // Tiled 2-agent split, rollover macro, and full pause state
    pub split_pane: Option<SecondaryPane>,
    pub active_tile: usize, // 0 = primary, 1 = secondary
    pub rollover: RolloverPhase,
    pub paused: bool,
    pub paused_handoff_path: Option<String>,
    pub local_status: Option<String>,
    /// Commands typed in the composer (`!cmd`) that are still running, and the last one's id.
    pub shell_runs: Vec<crate::orbit::shell_run::ShellRun>,
    pub shell_seq: u64,

    // Layout toggles
    pub show_sidebar: bool,
    pub show_inspector: bool,
    pub show_acp_log: bool,
    pub show_palette: bool,

    // Navigation & scroll
    pub stream_scroll: u16,
    pub stream_auto_follow: bool,
    pub sidebar_section: SidebarSection,
    pub sidebar_index: usize,
    pub inspector_tool_index: usize,
    pub acp_log: VecDeque<RawLogEntry>,
    pub acp_log_scroll: u16,

    // Composer input + undo/redo stacks + sent prompt history
    pub input_lines: Vec<String>,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub autocomplete_idx: usize,
    pub undo_stack: Vec<(Vec<String>, usize, usize)>,
    pub redo_stack: Vec<(Vec<String>, usize, usize)>,
    pub prompt_history: Vec<String>,
    pub history_idx: Option<usize>,
    pub history_draft: Option<String>,

    // Command palette, picker menus & Agent Setup/Auth manager
    pub palette_query: String,
    pub palette_idx: usize,
    pub active_picker: Option<PickerKind>,
    pub picker_query: String,
    pub picker_idx: usize,
    pub show_setup: bool,
    pub setup_idx: usize,
    pub show_keybinds: bool,
    pub keybinds_scroll: u16,
    pub show_settings: bool,
    pub settings_idx: usize,
    pub settings_editing: bool,
    pub settings_edit_buf: String,
    pub agent_registry: AgentRegistry,
    /// What the linked computer reported (peer tabs).
    pub peer: crate::orbit::remote::hello::PeerInfo,

    // Animation tick
    pub tick: u64,
    pub thinking_anim_style: usize,
    pub thinking_phrase_idx: usize,
    pub link_hue_current: f32,
    pub link_hue_target: f32,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(cwd: String, config: AppConfig) -> Self {
        let theme = Theme::load(config.theme_mode);
        let show_sidebar = config.show_sidebar;
        let show_inspector = config.show_inspector;

        let mut workspaces = config.recent_workspaces.clone();
        if !workspaces.iter().any(|w| w.eq_ignore_ascii_case(&cwd)) {
            workspaces.insert(0, cwd.clone());
        }
        // Discover sibling folders in ~/Projects if list is small
        if workspaces.len() < 4
            && let Some(home) = dirs::home_dir() {
                let projects = home.join("Projects");
                if let Ok(entries) = std::fs::read_dir(&projects) {
                    for entry in entries.flatten() {
                        if entry.path().is_dir() {
                            let p = entry.path().to_string_lossy().to_string();
                            if !workspaces.iter().any(|w| w.eq_ignore_ascii_case(&p)) {
                                workspaces.push(p);
                                if workspaces.len() >= 6 {
                                    break;
                                }
                            }
                        }
                    }
                }
            }

        let effort_levels = vec!["Low", "Medium", "High", "XHigh", "Max", "Minimal", "Ultra", "Persistent"];
        let effort_idx = effort_levels
            .iter()
            .position(|e| e.eq_ignore_ascii_case(&config.effort))
            .unwrap_or(1);

        let slash_commands = default_slash_commands();
        let backend = config.backend;
        let modes = crate::orbit::modes::modes_for(backend);
        let initial_mode = config
            .preferred_mode_for(backend)
            .map(|m| crate::orbit::modes::normalize_mode(backend, &m))
            .unwrap_or_else(|| crate::orbit::modes::default_mode_for(backend))
            .to_string();

        Self {
            config,
            theme,
            focus: FocusPane::Composer,
            backend,
            connection: ConnectionState::Connecting,
            agent_name: backend.label().to_string(),
            agent_version: String::new(),
            session_id: None,
            session_journal: None,
            cwd,
            workspaces,
            sessions: Vec::new(),
            remote_peer: false,
            peer_link: None,
            local_limits: Default::default(),
            peer_pending_prompt: None,
            peer_url: String::new(),
            peer_workspace: String::new(),
            background_tasks: BTreeSet::new(),
            new_session_settings: None,
            worker_generation: 0,
            opening_session_id: None,
            restored_work: Default::default(),
            modes,
            current_mode: initial_mode,
            models: crate::orbit::backend::agy_default_models(),
            current_model: crate::orbit::backend::AGY_DEFAULT_MODEL.to_string(),
            effort_levels,
            effort_idx,
            slash_commands,
            items: Vec::new(),
            queued_prompts: Vec::new(),
            tools: Vec::new(),
            plan: Vec::new(),
            subagents: Vec::new(),
            pending_permission: None,
            permission_queue: VecDeque::new(),
            error_banner: None,
            token_limit_error: None,
            toast: None,
            turn_active: false,
            turn_started_at: None,
            thought_started_at: None,
            turn_started_wall: None,
            fixed_turn_elapsed_secs: None,
            runtime_context_sent: false,
            model_title_requested: false,
            provisional_title: false,
            manual_title_set: false,
            title_filter_armed: false,
            title_override: None,
            turn_changed_files: std::collections::BTreeMap::new(),
            used_tokens: 0,
            max_tokens: 0,
            input_tokens: 0,
            output_tokens: 0,
            cached_tokens: 0,
            turn_count: 0,
            cost_usd: None,
            cost_reported: false,
            tokens_per_sec: None,
            stream_rate: Default::default(),
            usage_exact: false,
            reported_window: None,
            usage_epoch: 0,
            limits: LimitsSnapshot::default(),
            remote_url: None,
            remote_link: None,
            remote_pair_code: None,
            remote_clients: 0,
            split_pane: None,
            active_tile: 0,
            rollover: RolloverPhase::Idle,
            paused: false,
            paused_handoff_path: None,
            local_status: None,
            shell_runs: Vec::new(),
            shell_seq: 0,
            show_sidebar,
            show_inspector,
            show_acp_log: false,
            show_palette: false,
            stream_scroll: 0,
            stream_auto_follow: true,
            sidebar_section: SidebarSection::Sessions,
            sidebar_index: 0,
            inspector_tool_index: 0,
            acp_log: VecDeque::with_capacity(400),
            acp_log_scroll: 0,
            input_lines: vec![String::new()],
            cursor_row: 0,
            cursor_col: 0,
            autocomplete_idx: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            prompt_history: Vec::new(),
            history_idx: None,
            history_draft: None,
            palette_query: String::new(),
            palette_idx: 0,
            active_picker: None,
            picker_query: String::new(),
            picker_idx: 0,
            show_setup: false,
            setup_idx: 0,
            show_keybinds: false,
            keybinds_scroll: 0,
            show_settings: false,
            settings_idx: 0,
            settings_editing: false,
            settings_edit_buf: String::new(),
            agent_registry: AgentRegistry::default(),
            peer: Default::default(),
            tick: 0,
            thinking_anim_style: 0,
            thinking_phrase_idx: 0,
            link_hue_current: 0.0,
            link_hue_target: 0.0,
            should_quit: false,
        }
    }

    /// Smooth ~4s ease-out hue transition when entering/exiting linked modes.
    pub fn step_link_hue(&mut self) {
        let diff = self.link_hue_target - self.link_hue_current;
        if diff.abs() < 0.25 {
            self.link_hue_current = self.link_hue_target;
        } else {
            let step = (diff * 0.08).clamp(-1.4, 1.4);
            self.link_hue_current += step;
        }
    }

    pub fn workspace_short_name(&self) -> String {
        Path::new(&self.cwd)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.cwd.clone())
    }

    pub(crate) fn set_backend(&mut self, backend: BackendKind) {
        if self.backend != backend {
            self.backend = backend;
            self.current_model.clear();
            self.models.clear();
            self.new_session_settings = None;
        }
    }

    pub(crate) fn active_worker_event(&self, event: AcpEvent) -> Option<AcpEvent> {
        match event {
            AcpEvent::WorkerEvent { generation, event } => {
                (generation == self.worker_generation).then_some(*event)
            }
            other => Some(other),
        }
    }

    /// Whether this tab's messages go to the local `coder` agent rather than an Ollama chat.
    pub fn runs_local_coder(&self) -> bool {
        self.backend == BackendKind::Local
            && crate::orbit::modes::is_local_code_mode(&self.current_mode, &self.current_model)
    }

    /// The model that answers: the selected one, except that the local coder always runs its own.
    pub fn active_model_id(&self) -> &str {
        if self.runs_local_coder() {
            crate::orbit::modes::LOCAL_CODER_MODEL
        } else {
            &self.current_model
        }
    }

    /// Whether `id` can be chosen in the current mode: the local Code mode only runs the coder.
    pub fn model_selectable(&self, id: &str) -> bool {
        self.backend != BackendKind::Local
            || crate::orbit::modes::normalize_mode(self.backend, &self.current_mode) != "code"
            || id == crate::orbit::modes::LOCAL_CODER_MODEL
    }

    pub fn current_model_name(&self) -> &str {
        let id = self.active_model_id();
        self.models
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.name.as_str())
            .unwrap_or(id)
    }

    pub fn current_mode_name(&self) -> &str {
        self.modes
            .iter()
            .find(|m| m.id == self.current_mode)
            .map(|m| m.name.as_str())
            .unwrap_or(&self.current_mode)
    }

    pub fn current_effort(&self) -> &'static str {
        self.effort_levels
            .get(self.effort_idx)
            .copied()
            .unwrap_or("Medium")
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn active_toast(&self) -> Option<&str> {
        self.toast.as_ref().and_then(|(msg, at)| {
            if at.elapsed() < Duration::from_secs(4) {
                Some(msg.as_str())
            } else {
                None
            }
        })
    }

    pub fn toggle_theme(&mut self) {
        let next = self.theme.mode.toggle();
        self.set_theme(next);
        self.config.theme_mode = next;
        self.config.save();
        self.set_toast(format!("Theme: {}", next.label()));
    }

    pub fn set_theme(&mut self, mode: ThemeMode) {
        self.theme = Theme::load(mode);
    }

    pub fn toggle_sidebar(&mut self) {
        self.show_sidebar = !self.show_sidebar;
        self.config.show_sidebar = self.show_sidebar;
        self.config.save();
    }

    pub fn toggle_inspector(&mut self) {
        self.show_inspector = !self.show_inspector;
        self.config.show_inspector = self.show_inspector;
        self.config.save();
    }

    pub fn cycle_effort(&mut self) {
        self.effort_idx = (self.effort_idx + 1) % self.effort_levels.len();
        self.config.effort = self.current_effort().to_string();
        self.config.save();
        self.set_toast(format!("Effort set to {}", self.current_effort()));
    }

    pub fn set_effort(&mut self, level: &str) -> bool {
        if let Some(idx) = self
            .effort_levels
            .iter()
            .position(|e| e.eq_ignore_ascii_case(level))
        {
            self.effort_idx = idx;
            // A linked computer's effort isn't this one's default.
            if !self.remote_peer {
                self.config.effort = self.current_effort().to_string();
                self.config.save();
            }
            self.set_toast(format!("Effort set to {}", self.current_effort()));
            true
        } else {
            false
        }
    }

    pub fn open_picker(&mut self, kind: PickerKind) {
        self.show_palette = false;
        self.active_picker = Some(kind);
        self.picker_query.clear();
        let opts = self.picker_options();
        self.picker_idx = opts.iter().position(|o| o.active).unwrap_or(0);
    }

    pub fn picker_options(&self) -> Vec<PickerOption> {
        let Some(kind) = self.active_picker else {
            return Vec::new();
        };
        let all: Vec<PickerOption> = match kind {
            PickerKind::Model => self
                .models
                .iter()
                .filter(|m| self.model_selectable(&m.id))
                .map(|m| PickerOption {
                    id: m.id.clone(),
                    label: m.name.clone(),
                    description: m.description.clone(),
                    active: m.id == self.active_model_id(),
                    restricted: m.restricted,
                })
                .collect(),
            PickerKind::Mode => self
                .modes
                .iter()
                .map(|m| PickerOption {
                    id: m.id.clone(),
                    label: m.name.clone(),
                    description: m.description.clone(),
                    active: m.id == self.current_mode,
                    ..Default::default()
                })
                .collect(),
            PickerKind::Effort => {
                let descs = [
                    ("Low", "Fastest, minimal reasoning tokens"),
                    ("Medium", "Balanced daily coding & speed"),
                    ("High", "Deeper analysis for tricky bugs"),
                    ("XHigh", "Extended reasoning for hard architecture"),
                    ("Max", "Maximum thinking budget"),
                ];
                descs
                    .iter()
                    .map(|(name, desc)| PickerOption {
                        id: name.to_ascii_lowercase(),
                        label: (*name).to_string(),
                        description: (*desc).to_string(),
                        active: self.current_effort().eq_ignore_ascii_case(name),
                        ..Default::default()
                    })
                    .collect()
            }
            PickerKind::Backend => {
                let badge = |k: BackendKind| -> String {
                    self.availability(k)
                        .map(|a| format!("[{} {}] ", a.symbol(), a.label()))
                        .unwrap_or_default()
                };
                vec![
                    PickerOption {
                        id: "agy".to_string(),
                        label: "Antigravity".to_string(),
                        description: format!("{}agy acp --stdio", badge(BackendKind::Agy)),
                        active: self.backend == BackendKind::Agy,
                        ..Default::default()
                    },
                    PickerOption {
                        id: "claude".to_string(),
                        label: "Claude Code".to_string(),
                        description: format!("{}claude stream-json", badge(BackendKind::Claude)),
                        active: self.backend == BackendKind::Claude,
                        ..Default::default()
                    },
                    PickerOption {
                        id: "codex".to_string(),
                        label: "Codex".to_string(),
                        description: format!("{}codex exec --json", badge(BackendKind::Codex)),
                        active: self.backend == BackendKind::Codex,
                        ..Default::default()
                    },
                    PickerOption {
                        id: "local".to_string(),
                        label: "Local LLM".to_string(),
                        description: format!("{}Ollama / local coder ($0)", badge(BackendKind::Local)),
                        active: self.backend == BackendKind::Local,
                        ..Default::default()
                    },
                ]
            }
            PickerKind::Session => self
                .sessions
                .iter()
                .map(|s| {
                    let ws = Path::new(&s.cwd)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let short_id: String = s.id.chars().take(8).collect();
                    let mut meta = vec![s.backend.label().to_owned()];
                    if !ws.is_empty() {
                        meta.push(ws);
                    }
                    if !s.updated_at.is_empty() {
                        meta.push(s.updated_at.clone());
                    }
                    meta.push(short_id);
                    PickerOption {
                        id: s.key(),
                        label: s.title.clone(),
                        description: meta.join(" · "),
                        active: s.matches(self.backend, self.selected_session_id()),
                        ..Default::default()
                    }
                })
                .collect(),
            PickerKind::Workspace => self
                .folders()
                .iter()
                .map(|w| {
                    let name = Path::new(w)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| w.clone());
                    PickerOption {
                        id: w.clone(),
                        label: name,
                        description: w.clone(),
                        active: w.eq_ignore_ascii_case(&self.cwd),
                        ..Default::default()
                    }
                })
                .collect(),
        };

        let q = self.picker_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return all;
        }
        all.into_iter()
            .filter(|o| {
                o.label.to_ascii_lowercase().contains(&q)
                    || o.id.to_ascii_lowercase().contains(&q)
                    || o.description.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn turn_elapsed_secs(&self) -> u64 {
        if let Some(fixed) = self.fixed_turn_elapsed_secs {
            return fixed;
        }
        self.turn_started_at
            .map(|t| t.elapsed().as_secs())
            .unwrap_or(0)
    }

    pub fn context_ratio(&self) -> f64 {
        let window = self.context_window();
        if window == 0 {
            0.0
        } else {
            (self.used_tokens as f64 / window as f64).clamp(0.0, 1.0)
        }
    }

    /// Size of the context window, from the model's name until the agent says; 0 when unknown.
    pub fn context_window(&self) -> u64 {
        if self.max_tokens > 0 {
            self.max_tokens
        } else {
            crate::orbit::session_usage::context_window(self.backend, &self.current_model)
        }
    }

    /// Another conversation: forget this one's usage.
    pub fn reset_usage(&mut self) {
        self.used_tokens = 0;
        self.max_tokens = 0;
        self.input_tokens = 0;
        self.output_tokens = 0;
        self.cached_tokens = 0;
        self.turn_count = 0;
        self.cost_usd = None;
        self.cost_reported = false;
        self.tokens_per_sec = None;
        self.stream_rate = Default::default();
        self.usage_exact = false;
        self.reported_window = None;
        self.usage_epoch = self.usage_epoch.wrapping_add(1);
    }

    /// Replace the estimates with the agent's own counts.
    pub fn apply_usage(&mut self, usage: crate::orbit::session_usage::SessionUsage) {
        self.usage_exact = true;
        self.input_tokens = usage.input;
        self.output_tokens = usage.output;
        self.cached_tokens = usage.cache_read;
        self.turn_count = usage.turns;
        if usage.context_tokens > 0 {
            self.used_tokens = usage.context_tokens;
        }
        let reported = self.reported_window.as_ref().filter(|(model, _)| *model == self.current_model);
        self.max_tokens = match (usage.context_window, reported) {
            (0, Some((_, window))) => *window,
            (0, None) => crate::orbit::session_usage::context_window(self.backend, &usage.model),
            (window, _) => window,
        };
        if !self.cost_reported {
            self.cost_usd = usage.turn_cost;
        }
        if usage.tokens_per_sec.is_some() {
            self.tokens_per_sec = usage.tokens_per_sec;
        }
    }

    /// Text just streamed in: update the speed. Replayed history has no running turn.
    fn measure_stream(&mut self, chunk: &str) {
        if self.turn_active
            && let Some(tps) = self.stream_rate.chunk(chunk, Instant::now())
        {
            self.tokens_per_sec = Some(tps);
        }
    }

    pub fn randomize_thinking_anim(&mut self) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as usize)
            .unwrap_or(0);
        let seed = nanos ^ (self.tick as usize).wrapping_mul(2654435761) ^ (self.turn_count as usize * 31);
        self.thinking_anim_style = seed % 6;
        self.thinking_phrase_idx = (seed / 7) % 6;
    }

    pub fn spinner_glyph(&self) -> &'static str {
        const STYLES: &[&[&str]] = &[
            &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"], // Braille orbit
            &["◐", "◓", "◑", "◒"],                                 // Orbital ring
            &["✦", "✧", "⋆", "✧", "✶", "✧"],                       // Starlight pulse
            &["▁", "▂", "▃", "▄", "▅", "▆", "▇", "▆", "▅", "▄", "▃", "▂"], // Audio wave
            &["▖", "▘", "▝", "▗"],                                 // Quadrant scan
            &["·  ", "·· ", "···", " ··", "  ·", "   "],           // Traveling dots
        ];
        let frames = STYLES[self.thinking_anim_style % STYLES.len()];
        frames[(self.tick as usize) % frames.len()]
    }

    pub fn completed_glyph(&self) -> &'static str {
        const FULL: &[&str] = &[
            "⠿",   // Full 6-dot braille
            "●",   // Full solid circle
            "✦",   // Full starlight
            "█",   // Full wave bar
            "█",   // Full quadrant block
            "···", // Full 3 dots
        ];
        FULL[self.thinking_anim_style % FULL.len()]
    }

    pub fn thinking_label(&self) -> &'static str {
        const PHRASES: &[&str] = &[
            "Thinking…",
            "Orbiting…",
            "Synthesizing…",
            "Reasoning…",
            "Analyzing…",
            "Charting…",
        ];
        PHRASES[self.thinking_phrase_idx % PHRASES.len()]
    }

    pub fn thinking_past_label(&self) -> &'static str {
        const PAST: &[&str] = &[
            "Thought",
            "Orbited",
            "Synthesized",
            "Reasoned",
            "Analyzed",
            "Charted",
        ];
        PAST[self.thinking_phrase_idx % PAST.len()]
    }

    pub fn input_text(&self) -> String {
        self.input_lines.join("\n")
    }

    pub fn snapshot_undo(&mut self) {
        let snap = (self.input_lines.clone(), self.cursor_row, self.cursor_col);
        if self.undo_stack.last() != Some(&snap) {
            self.undo_stack.push(snap);
            if self.undo_stack.len() > 100 {
                self.undo_stack.remove(0);
            }
            self.redo_stack.clear();
        }
    }

    pub fn undo_input(&mut self) -> bool {
        let Some((lines, row, col)) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack
            .push((self.input_lines.clone(), self.cursor_row, self.cursor_col));
        self.input_lines = lines;
        self.cursor_row = row;
        self.cursor_col = col;
        true
    }

    pub fn redo_input(&mut self) -> bool {
        let Some((lines, row, col)) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack
            .push((self.input_lines.clone(), self.cursor_row, self.cursor_col));
        self.input_lines = lines;
        self.cursor_row = row;
        self.cursor_col = col;
        true
    }

    pub fn insert_str(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.snapshot_undo();
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        for (i, ch) in normalized.chars().enumerate() {
            let _ = i;
            if ch == '\n' {
                self.insert_newline_raw();
            } else {
                self.insert_char_raw(ch);
            }
        }
        self.autocomplete_idx = 0;
    }

    pub fn latest_output_text(&self) -> Option<String> {
        for item in self.items.iter().rev() {
            if let StreamItem::Assistant { markdown, .. } = item
                && !markdown.trim().is_empty() {
                    return Some(markdown.clone());
                }
        }
        None
    }

    pub fn clear_input(&mut self) {
        self.input_lines = vec![String::new()];
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.autocomplete_idx = 0;
        self.history_idx = None;
        self.history_draft = None;
    }

    pub fn record_prompt_history(&mut self, text: &str) {
        let t = text.trim();
        if t.is_empty() {
            return;
        }
        if self.prompt_history.last().map(|s| s.as_str()) != Some(t) {
            self.prompt_history.push(t.to_string());
            if self.prompt_history.len() > 100 {
                self.prompt_history.remove(0);
            }
        }
        self.history_idx = None;
        self.history_draft = None;
    }

    pub fn history_prev(&mut self) {
        if self.prompt_history.is_empty() {
            return;
        }
        let next_idx = match self.history_idx {
            None => {
                self.history_draft = Some(self.input_text());
                self.prompt_history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_idx = Some(next_idx);
        self.set_input_from_str(&self.prompt_history[next_idx].clone());
    }

    pub fn history_next(&mut self) {
        let Some(cur) = self.history_idx else {
            return;
        };
        if cur + 1 < self.prompt_history.len() {
            let next_idx = cur + 1;
            self.history_idx = Some(next_idx);
            self.set_input_from_str(&self.prompt_history[next_idx].clone());
        } else {
            self.history_idx = None;
            let draft = self.history_draft.take().unwrap_or_default();
            self.set_input_from_str(&draft);
        }
    }

    fn set_input_from_str(&mut self, text: &str) {
        let lines: Vec<String> = text.lines().map(ToString::to_string).collect();
        self.input_lines = if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        };
        self.cursor_row = self.input_lines.len() - 1;
        self.cursor_col = self.input_lines[self.cursor_row].chars().count();
        self.autocomplete_idx = 0;
    }

    pub fn move_left(&mut self) {
        if self.cursor_col > 0 {
            self.cursor_col -= 1;
        } else if self.cursor_row > 0 {
            self.cursor_row -= 1;
            self.cursor_col = self.input_lines[self.cursor_row].chars().count();
        }
    }

    pub fn move_right(&mut self) {
        let len = self.input_lines[self.cursor_row].chars().count();
        if self.cursor_col < len {
            self.cursor_col += 1;
        } else if self.cursor_row + 1 < self.input_lines.len() {
            self.cursor_row += 1;
            self.cursor_col = 0;
        }
    }

    pub fn move_word_left(&mut self) {
        if self.cursor_col == 0 {
            self.move_left();
            return;
        }
        let chars: Vec<char> = self.input_lines[self.cursor_row].chars().collect();
        let mut i = self.cursor_col.min(chars.len());
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        self.cursor_col = i;
    }

    pub fn move_word_right(&mut self) {
        let chars: Vec<char> = self.input_lines[self.cursor_row].chars().collect();
        if self.cursor_col >= chars.len() {
            self.move_right();
            return;
        }
        let mut i = self.cursor_col;
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        self.cursor_col = i;
    }

    pub fn delete_char_forward(&mut self) {
        let len = self.input_lines[self.cursor_row].chars().count();
        if self.cursor_col < len {
            self.snapshot_undo();
            let line = &mut self.input_lines[self.cursor_row];
            let start = char_to_byte_idx(line, self.cursor_col);
            let end = char_to_byte_idx(line, self.cursor_col + 1);
            line.replace_range(start..end, "");
        } else if self.cursor_row + 1 < self.input_lines.len() {
            self.snapshot_undo();
            let next = self.input_lines.remove(self.cursor_row + 1);
            self.input_lines[self.cursor_row].push_str(&next);
        }
    }

    pub fn delete_word_backward(&mut self) {
        let orig_row = self.cursor_row;
        let orig_col = self.cursor_col;
        if orig_col == 0 {
            self.backspace();
            return;
        }
        self.snapshot_undo();
        self.move_word_left();
        let new_col = self.cursor_col;
        if self.cursor_row == orig_row && new_col < orig_col {
            let line = &mut self.input_lines[orig_row];
            let start = char_to_byte_idx(line, new_col);
            let end = char_to_byte_idx(line, orig_col);
            line.replace_range(start..end, "");
        }
    }

    pub fn delete_word_forward(&mut self) {
        let orig_row = self.cursor_row;
        let orig_col = self.cursor_col;
        let len = self.input_lines[orig_row].chars().count();
        if orig_col >= len {
            self.delete_char_forward();
            return;
        }
        self.snapshot_undo();
        self.move_word_right();
        let end_col = self.cursor_col;
        self.cursor_col = orig_col;
        if self.cursor_row == orig_row && end_col > orig_col {
            let line = &mut self.input_lines[orig_row];
            let start = char_to_byte_idx(line, orig_col);
            let end = char_to_byte_idx(line, end_col);
            line.replace_range(start..end, "");
        }
    }

    pub fn insert_char(&mut self, c: char) {
        self.snapshot_undo();
        self.insert_char_raw(c);
        self.autocomplete_idx = 0;
    }

    fn insert_char_raw(&mut self, c: char) {
        if let Some(line) = self.input_lines.get_mut(self.cursor_row) {
            let byte_idx = char_to_byte_idx(line, self.cursor_col);
            line.insert(byte_idx, c);
            self.cursor_col += 1;
        }
    }

    pub fn insert_newline(&mut self) {
        self.snapshot_undo();
        self.insert_newline_raw();
    }

    fn insert_newline_raw(&mut self) {
        if let Some(line) = self.input_lines.get_mut(self.cursor_row) {
            let byte_idx = char_to_byte_idx(line, self.cursor_col);
            let rest = line.split_off(byte_idx);
            self.cursor_row += 1;
            self.cursor_col = 0;
            self.input_lines.insert(self.cursor_row, rest);
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor_col == 0 && self.cursor_row == 0 {
            return;
        }
        self.snapshot_undo();
        if self.cursor_col > 0 {
            if let Some(line) = self.input_lines.get_mut(self.cursor_row) {
                let end = char_to_byte_idx(line, self.cursor_col);
                let start = char_to_byte_idx(line, self.cursor_col - 1);
                line.replace_range(start..end, "");
                self.cursor_col -= 1;
            }
        } else if self.cursor_row > 0 {
            let current = self.input_lines.remove(self.cursor_row);
            self.cursor_row -= 1;
            let prev_len = self.input_lines[self.cursor_row].chars().count();
            self.input_lines[self.cursor_row].push_str(&current);
            self.cursor_col = prev_len;
        }
        self.autocomplete_idx = 0;
    }

    pub fn matching_slash_commands(&self) -> Vec<&SlashCommandInfo> {
        if self.input_lines.len() != 1 {
            return Vec::new();
        }
        let line = self.input_lines[0].trim_start();
        if !line.starts_with('/') || line.contains(' ') {
            return Vec::new();
        }
        let prefix = &line[1..].to_ascii_lowercase();
        self.slash_commands
            .iter()
            .filter(|c| c.name.to_ascii_lowercase().starts_with(prefix))
            .collect()
    }

    /// Toggles the latest thinking window (its fold state lives on that window's first thinking
    /// item, see [`AppState::thought_group_head`]).
    pub fn toggle_last_thought(&mut self) {
        let last = self.items.iter().rposition(|item| {
            matches!(item, StreamItem::Assistant { thought, .. } if !thought.trim().is_empty())
        });
        if let Some(head) = last.and_then(|i| self.thought_group_head(i))
            && let Some(StreamItem::Assistant { thought_expanded, .. }) = self.items.get_mut(head)
        {
            *thought_expanded = !*thought_expanded;
        }
    }

    /// The first item with thinking in the contiguous thinking group (between prompts, notes, or
    /// assistant reply text) that holds `item`. Consecutive thoughts separated only by tool calls
    /// share one thinking window anchored on that item; any reply text splits them into separate
    /// windows.
    pub fn thought_group_head(&self, item: usize) -> Option<usize> {
        let idx = item.min(self.items.len().checked_sub(1)?);
        let start = self.items[..idx]
            .iter()
            .rposition(breaks_thought_group)
            .map_or(0, |i| i + 1);
        for (i, item) in self.items.iter().enumerate().skip(start) {
            match item {
                StreamItem::Assistant { thought, markdown, .. } => {
                    if !thought.trim().is_empty() {
                        return Some(i);
                    }
                    if !markdown.trim_matches('\n').is_empty() {
                        break;
                    }
                }
                other if breaks_thought_group(other) => break,
                _ => {}
            }
        }
        None
    }

    /// All thinking in the contiguous thinking group starting at `head` (see
    /// [`AppState::thought_group_head`]), joined in order, and the total thinking time of that
    /// group. Stops at any prompt, note, or assistant reply text.
    pub fn thought_group(&self, head: usize) -> (String, Option<f32>) {
        let mut text = String::new();
        let mut seconds: Option<f32> = None;
        for item in self.items.iter().skip(head) {
            match item {
                StreamItem::User { .. } | StreamItem::SystemNote { .. } => break,
                StreamItem::ToolInline { .. } => {}
                StreamItem::Assistant { thought, thought_seconds, markdown, .. } => {
                    let piece = thought.trim();
                    if !piece.is_empty() {
                        if !text.is_empty() {
                            text.push_str("\n\n");
                        }
                        text.push_str(piece);
                        if let Some(secs) = thought_seconds {
                            *seconds.get_or_insert(0.0) += *secs;
                        }
                    }
                    if !markdown.trim_matches('\n').is_empty() {
                        break;
                    }
                }
            }
        }
        (text, seconds)
    }

    pub fn toggle_selected_tool_expand(&mut self) {
        if let Some(t) = self.tools.get_mut(self.inspector_tool_index) {
            t.expanded = !t.expanded;
        }
    }

    pub fn palette_items(&self) -> Vec<CommandPaletteItem> {
        let all = vec![
            CommandPaletteItem {
                id: "switch_backend",
                label: "Select agent engine (Antigravity / Claude Code)".to_string(),
                shortcut: "Ctrl+G".to_string(),
                category: "Backend",
            },
            CommandPaletteItem {
                id: "pick_model",
                label: "Select model…".to_string(),
                shortcut: "Ctrl+M".to_string(),
                category: "Agent",
            },
            CommandPaletteItem {
                id: "pick_mode",
                label: "Select mode…".to_string(),
                shortcut: "Ctrl+O".to_string(),
                category: "Agent",
            },
            CommandPaletteItem {
                id: "pick_effort",
                label: "Select reasoning effort…".to_string(),
                shortcut: "Ctrl+E".to_string(),
                category: "Agent",
            },
            CommandPaletteItem {
                id: "open_settings",
                label: "Settings & Defaults…".to_string(),
                shortcut: "Ctrl+,".to_string(),
                category: "Config",
            },
            CommandPaletteItem {
                id: "show_keybinds",
                label: "Show all keybindings…".to_string(),
                shortcut: "F1".to_string(),
                category: "Help",
            },
            CommandPaletteItem {
                id: "open_setup",
                label: "Agent Setup & Auth Manager…".to_string(),
                shortcut: "Ctrl+U".to_string(),
                category: "Setup",
            },
            CommandPaletteItem {
                id: "halt_agent",
                label: "Halt active agent turn".to_string(),
                shortcut: "Alt+X".to_string(),
                category: "Control",
            },
            CommandPaletteItem {
                id: "resend_unseen",
                label: "Send unseen messages immediately".to_string(),
                shortcut: "Alt+Enter".to_string(),
                category: "Control",
            },
            CommandPaletteItem {
                id: "sync_all",
                label: "Sync Cloud, Claude (main) & Gemini (gemini branch)".to_string(),
                shortcut: "/sync".to_string(),
                category: "Sync",
            },
            CommandPaletteItem {
                id: "rollover_session",
                label: "Handoff & roll over to fresh session".to_string(),
                shortcut: "Ctrl+H".to_string(),
                category: "Macro",
            },
            CommandPaletteItem {
                id: "toggle_pause",
                label: if self.paused {
                    "Resume all paused work from checkpoint".to_string()
                } else {
                    "Pause & save all work (agents, steps, subagents)".to_string()
                },
                shortcut: "Alt+Z".to_string(),
                category: "Control",
            },
            CommandPaletteItem {
                id: "toggle_split",
                label: if self.split_pane.is_some() {
                    "Close second tiled agent pane".to_string()
                } else {
                    "Open 2nd tiled agent pane (side-by-side)".to_string()
                },
                shortcut: "Ctrl+\\".to_string(),
                category: "Layout",
            },
            CommandPaletteItem {
                id: "switch_tile",
                label: "Switch focus between tiled panes".to_string(),
                shortcut: "Ctrl+W".to_string(),
                category: "Layout",
            },
            CommandPaletteItem {
                id: "toggle_remote",
                label: if self.remote_url.is_some() {
                    "Stop mobile remote control (agy-pocket)".to_string()
                } else {
                    "Start mobile remote control (agy-pocket)".to_string()
                },
                shortcut: "Ctrl+Y".to_string(),
                category: "Remote",
            },
            CommandPaletteItem {
                id: "pick_workspace",
                label: "Switch workspace…".to_string(),
                shortcut: "Ctrl+D".to_string(),
                category: "Workspace",
            },
            CommandPaletteItem {
                id: "pick_session",
                label: "Resume conversation…".to_string(),
                shortcut: "Ctrl+S".to_string(),
                category: "Session",
            },
            CommandPaletteItem {
                id: "new_session",
                label: "Start new session".to_string(),
                shortcut: "/new".to_string(),
                category: "Session",
            },
            CommandPaletteItem {
                id: "toggle_theme",
                label: format!("Theme: {}", self.theme.mode.toggle().label()),
                shortcut: "Ctrl+T".to_string(),
                category: "Appearance",
            },
            CommandPaletteItem {
                id: "toggle_sidebar",
                label: "Toggle left sidebar".to_string(),
                shortcut: "Ctrl+B".to_string(),
                category: "Layout",
            },
            CommandPaletteItem {
                id: "toggle_inspector",
                label: "Toggle right inspector".to_string(),
                shortcut: "Ctrl+I".to_string(),
                category: "Layout",
            },
            CommandPaletteItem {
                id: "toggle_log",
                label: "Toggle raw protocol log drawer".to_string(),
                shortcut: "Ctrl+L".to_string(),
                category: "Debug",
            },
            CommandPaletteItem {
                id: "cycle_model",
                label: "Cycle active model".to_string(),
                shortcut: "/model".to_string(),
                category: "Agent",
            },
            CommandPaletteItem {
                id: "cycle_mode",
                label: "Cycle agent mode".to_string(),
                shortcut: "/mode".to_string(),
                category: "Agent",
            },
            CommandPaletteItem {
                id: "cycle_effort",
                label: "Cycle reasoning effort".to_string(),
                shortcut: "Ctrl+E".to_string(),
                category: "Agent",
            },
            CommandPaletteItem {
                id: "agy_models",
                label: "List agy models".to_string(),
                shortcut: "/models".to_string(),
                category: "agy CLI",
            },
            CommandPaletteItem {
                id: "agy_agents",
                label: "List agy agents".to_string(),
                shortcut: "/agents".to_string(),
                category: "agy CLI",
            },
            CommandPaletteItem {
                id: "agy_mcp",
                label: "List agy MCP servers".to_string(),
                shortcut: "/mcp".to_string(),
                category: "agy CLI",
            },
            CommandPaletteItem {
                id: "agy_plugins",
                label: "List agy plugins".to_string(),
                shortcut: "/plugins".to_string(),
                category: "agy CLI",
            },
            CommandPaletteItem {
                id: "toggle_thought",
                label: "Expand or collapse latest thinking trace".to_string(),
                shortcut: "Ctrl+R".to_string(),
                category: "Stream",
            },
            CommandPaletteItem {
                id: "reconnect",
                label: format!("Reconnect {}", self.backend.label()),
                shortcut: "/reconnect".to_string(),
                category: "Connection",
            },
            CommandPaletteItem {
                id: "clear_stream",
                label: "Clear visible stream".to_string(),
                shortcut: "/clear".to_string(),
                category: "Session",
            },
            CommandPaletteItem {
                id: "quit",
                label: "Quit Orbit Deck".to_string(),
                shortcut: "Ctrl+Q".to_string(),
                category: "App",
            },
        ];

        let q = self.palette_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return all;
        }
        all.into_iter()
            .filter(|item| {
                item.label.to_ascii_lowercase().contains(&q)
                    || item.category.to_ascii_lowercase().contains(&q)
                    || item.shortcut.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn push_user_message(&mut self, text: String) {
        let est_in = (text.len() as u64 / 4).max(1);
        self.input_tokens = self.input_tokens.saturating_add(est_in);
        self.used_tokens = self.used_tokens.saturating_add(est_in);
        self.turn_count = self.turn_count.saturating_add(1);
        self.cost_reported = false;
        self.stream_rate = Default::default();
        let ts = chrono::Local::now().format("%H:%M").to_string();
        self.items.push(StreamItem::User {
            text,
            timestamp: ts,
            delivered: true,
        });
        self.turn_active = true;
        self.randomize_thinking_anim();
        let now = Instant::now();
        self.turn_started_at = Some(now);
        self.thought_started_at = Some(now);
        self.turn_started_wall = Some(std::time::SystemTime::now());
        self.fixed_turn_elapsed_secs = None;
        self.stream_auto_follow = true;
        self.error_banner = None;
    }

    pub fn mark_last_user_undelivered(&mut self) {
        for item in self.items.iter_mut().rev() {
            if let StreamItem::User { delivered, .. } = item {
                *delivered = false;
                break;
            }
        }
    }

    pub fn unseen_user_count(&self) -> usize {
        self.items
            .iter()
            .filter(|it| matches!(it, StreamItem::User { delivered: false, .. }))
            .count()
    }

    /// Collect indices & texts of all unseen (`delivered == false`) user messages in order.
    pub fn unseen_user_messages(&self) -> Vec<(usize, String)> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| match it {
                StreamItem::User {
                    text,
                    delivered: false,
                    ..
                } => Some((i, text.clone())),
                _ => None,
            })
            .collect()
    }

    pub fn set_user_delivered(&mut self, indices: &[usize], val: bool) {
        for &i in indices {
            if let Some(StreamItem::User { delivered, .. }) = self.items.get_mut(i) {
                *delivered = val;
            }
        }
    }

    /// Concrete, real-time description of what the agent is currently doing instead of just "Thinking…".
    pub fn live_activity_detail(&self) -> String {
        if let Some(loc) = &self.local_status {
            return loc.clone();
        }
        if let Some(req) = &self.pending_permission {
            if !crate::orbit::question::questions(req).is_empty() || crate::orbit::question::is_choice(req) {
                return "Waiting for your answer".to_string();
            }
            return format!("Waiting for approval: {}", req.title);
        }
        if let Some(tc) = self
            .tools
            .iter()
            .rev()
            .find(|t| t.status == ToolCallStatus::InProgress)
        {
            return format!("Running {} ({})", tc.title, tc.duration_label());
        }
        if let Some(step) = self
            .plan
            .iter()
            .find(|p| p.status == crate::orbit::acp::PlanStatus::InProgress)
        {
            let done = self
                .plan
                .iter()
                .filter(|p| p.status == crate::orbit::acp::PlanStatus::Completed)
                .count();
            return format!(
                "Step {}/{}: {}",
                done + 1,
                self.plan.len(),
                truncate_ellipsis(&step.content, 48)
            );
        }
        if let Some(StreamItem::Assistant {
            thought,
            markdown,
            streaming: true,
            ..
        }) = self.items.last()
        {
            let elapsed = self.turn_elapsed_secs();
            if markdown.is_empty() && !thought.is_empty()
                && let Some(last_line) = thought
                    .lines()
                    .rev()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                {
                    return format!("Reasoning: {}", truncate_ellipsis(last_line, 54));
                }
            if !markdown.is_empty() {
                let est_tok = (markdown.len() / 4).max(1);
                return format!("Writing response · ~{est_tok} tok · {elapsed}s");
            }
        }
        let elapsed = self.turn_elapsed_secs();
        format!(
            "{} · waiting for {} ({elapsed}s)",
            self.thinking_label(),
            self.current_model_name()
        )
    }

    pub fn handle_acp_event(&mut self, ev: AcpEvent) {
        match ev {
            AcpEvent::RawLog(entry) => {
                if self.acp_log.len() >= 400 {
                    self.acp_log.pop_front();
                }
                self.acp_log.push_back(entry);
            }
            AcpEvent::Connected {
                agent_name,
                agent_version,
            } => {
                self.connection = ConnectionState::Connected;
                self.agent_name = agent_name;
                self.agent_version = agent_version;
                self.error_banner = None;
            }
            AcpEvent::SessionReady {
                session_id,
                modes,
                current_mode,
                models,
                current_model,
            } => {
                self.opening_session_id = None;
                self.session_id = Some(session_id.clone());
                self.connection = ConnectionState::Connected;
                self.error_banner = None;
                self.token_limit_error = None;
                if !modes.is_empty() {
                    self.modes = modes;
                }
                if let Some(m) = current_mode {
                    self.current_mode = m;
                }
                if !models.is_empty() {
                    self.models = models;
                }
                if let Some(m) = current_model {
                    self.current_model = m;
                }
                if !self.sessions.iter().any(|s| s.matches(self.backend, Some(&session_id))) {
                    self.sessions.insert(
                        0,
                        SessionSummary {
                            backend: self.backend,
                            updated_ms: chrono::Utc::now().timestamp_millis(),
                            id: session_id,
                            title: "Current session".to_string(),
                            cwd: self.cwd.clone(),
                            updated_at: "now".to_string(),
                        },
                    );
                }
                self.order_sessions();
            }
            AcpEvent::SessionList(list) => {
                if !self.remote_peer {
                    self.update_saved_sessions(&list);
                }
            }
            AcpEvent::Peer(change) => self.apply_peer_change(*change),
            AcpEvent::PeerSessions(list) => {
                if self.remote_peer {
                    self.sessions = list;
                    self.order_sessions();
                }
            }
            AcpEvent::AgentMessageChunk(chunk) => {
                self.token_limit_error = None;
                self.measure_stream(&chunk);
                self.ensure_streaming_assistant();
                if let Some(StreamItem::Assistant { markdown, .. }) = self.items.last_mut() {
                    markdown.push_str(&chunk);
                    let delta = (chunk.len() as u64 / 4).max(1);
                    self.output_tokens = self.output_tokens.saturating_add(delta);
                    self.used_tokens = self.used_tokens.saturating_add(delta);
                }
                if self.turn_active && self.turn_started_at.is_some() {
                    self.thought_started_at = Some(Instant::now());
                }
            }
            AcpEvent::AgentThoughtChunk(chunk) => {
                self.measure_stream(&chunk);
                if let Some(StreamItem::Assistant { streaming, markdown, .. }) = self.items.last_mut()
                    && *streaming
                    && !markdown.trim_matches('\n').is_empty()
                {
                    *streaming = false;
                }
                self.ensure_streaming_assistant();
                if let Some(StreamItem::Assistant {
                    thought,
                    thought_seconds,
                    ..
                }) = self.items.last_mut()
                {
                    thought.push_str(&chunk);
                    if self.turn_active && self.turn_started_at.is_some() {
                        let start = *self.thought_started_at.get_or_insert_with(Instant::now);
                        *thought_seconds = Some(start.elapsed().as_secs_f32());
                    }
                }
            }
            AcpEvent::UserMessageChunk(chunk) => {
                if let Some(StreamItem::Assistant { streaming, .. }) = self.items.last_mut() {
                    *streaming = false;
                }
                self.items.push(StreamItem::User {
                    text: chunk,
                    timestamp: String::new(),
                    delivered: true,
                });
            }
            AcpEvent::ToolCall(payload) => {
                self.upsert_tool(payload, true);
            }
            AcpEvent::ToolCallUpdate(payload) => {
                self.upsert_tool(payload, false);
            }
            AcpEvent::SubagentMessage { parent_id, text } => {
                if let Some(t) = self.tools.iter_mut().rev().find(|t| t.id == parent_id) {
                    t.agent_text = Some(match t.agent_text.take() {
                        Some(prev) if !prev.is_empty() => format!("{prev}\n\n{text}"),
                        _ => text,
                    });
                }
            }
            AcpEvent::PlanUpdate(entries) => {
                self.plan = entries;
            }
            AcpEvent::ModeChanged(mode_id) => {
                let is_std = matches!(self.backend, BackendKind::Agy | BackendKind::Claude);
                if is_std
                    && mode_id.eq_ignore_ascii_case("default")
                    && matches!(self.current_mode.as_str(), "auto" | "manual")
                {
                    // Both `auto` and `manual` run `agy` / `claude` in `default`; Orbit's mode is the source of truth.
                } else {
                    self.current_mode = crate::orbit::modes::normalize_mode(self.backend, &mode_id).to_string();
                }
            }
            AcpEvent::ModelChanged(model_id) => {
                self.current_model = model_id;
            }
            AcpEvent::ModelsUpdated(models) => {
                if self.backend == BackendKind::Codex || !models.is_empty() {
                    self.models = models;
                }
            }
            AcpEvent::CommandsUpdated(cmds) => {
                if !cmds.is_empty() {
                    for c in cmds {
                        if !self.slash_commands.iter().any(|x| x.name == c.name) {
                            self.slash_commands.push(c);
                        }
                    }
                }
            }
            AcpEvent::UsageUpdated { used_tokens, max_tokens, turn_cost, tokens_per_sec } => {
                if used_tokens > 0 {
                    self.used_tokens = used_tokens;
                }
                if max_tokens > 0 {
                    self.max_tokens = max_tokens;
                    self.reported_window = Some((self.current_model.clone(), max_tokens));
                }
                if let Some(cost) = turn_cost {
                    // A message steered into the turn ends it with a second result.
                    let earlier = self.cost_usd.filter(|_| self.cost_reported).unwrap_or(0.0);
                    self.cost_usd = Some(earlier + cost);
                    self.cost_reported = true;
                }
                if tokens_per_sec.is_some() {
                    self.tokens_per_sec = tokens_per_sec;
                }
            }
            AcpEvent::SessionUsage { id, usage } => {
                if self.session_id.as_deref() == Some(id.as_str()) {
                    self.apply_usage(*usage);
                }
            }
            AcpEvent::ClaudeRateLimit(_) => {}
            AcpEvent::ShellFinished { id, markdown } => crate::orbit::shell_run::finish(self, id, markdown),
            AcpEvent::PermissionResolved(rpc_id) => self.drop_permission(&rpc_id),
            AcpEvent::PermissionRequested(req) => {
                if self.pending_permission.is_none() {
                    self.pending_permission = Some(req);
                } else {
                    self.permission_queue.push_back(req);
                }
            }
            AcpEvent::LocalStatus(msg) => {
                self.local_status = if msg.trim().is_empty() {
                    None
                } else {
                    Some(msg)
                };
            }
            AcpEvent::FilesChanged(files) => {
                let turn_key = self
                    .items
                    .iter()
                    .rposition(|i| matches!(i, StreamItem::User { .. }))
                    .unwrap_or(usize::MAX);
                let entry = self.turn_changed_files.entry(turn_key).or_default();
                for file in files {
                    if !entry.iter().any(|existing| existing.eq_ignore_ascii_case(&file)) {
                        entry.push(file);
                    }
                }
            }
            AcpEvent::PromptFinished { stop_reason } => {
                self.local_status = None;
                self.turn_active = false;
                self.thought_started_at = None;
                self.turn_started_wall = None;
                let elapsed = self.turn_started_at.map(|t| t.elapsed().as_secs_f32());
                for item in &mut self.items {
                    if let StreamItem::Assistant { streaming, .. } = item {
                        *streaming = false;
                    }
                }
                if let Some(StreamItem::Assistant {
                    elapsed_secs,
                    ..
                }) = self.items.last_mut()
                {
                    *elapsed_secs = elapsed;
                }
                if matches!(stop_reason.as_str(), "cancelled" | "error") {
                    for tool in &mut self.tools {
                        if tool.status.is_active() {
                            tool.status = ToolCallStatus::Failed;
                        }
                    }
                    for agent in &mut self.subagents {
                        if agent.status.is_active() {
                            agent.status = ToolCallStatus::Failed;
                        }
                    }
                }
                if stop_reason == "cancelled" {
                    self.items.push(StreamItem::SystemNote {
                        text: "Turn cancelled.".to_string(),
                        is_error: false,
                    });
                }
            }
            AcpEvent::RpcError { context, message } => {
                if !is_auxiliary_rpc_error(&context) {
                    self.local_status = None;
                    self.turn_active = false;
                    self.thought_started_at = None;
                    for item in &mut self.items {
                        if let StreamItem::Assistant { streaming, .. } = item {
                            *streaming = false;
                        }
                    }
                    if matches!(self.items.last(), Some(StreamItem::User { .. })) {
                        self.mark_last_user_undelivered();
                    }
                }
                if is_token_limit_message(&message) {
                    self.token_limit_error = Some(message);
                } else {
                    self.error_banner = Some(format!("{context}: {message}"));
                }
                if matches!(context.as_str(), "session/new" | "session/load" | "initialize") {
                    self.opening_session_id = None;
                    self.connection = ConnectionState::Error;
                }
            }
            AcpEvent::Disconnected(reason) => {
                self.pending_permission = None;
                self.permission_queue.clear();
                self.background_tasks.clear();
                self.opening_session_id = None;
                self.local_status = None;
                self.turn_active = false;
                self.thought_started_at = None;
                self.connection = ConnectionState::Error;
                if matches!(self.items.last(), Some(StreamItem::User { .. })) {
                    self.mark_last_user_undelivered();
                }
                if is_token_limit_message(&reason) {
                    self.token_limit_error = Some(reason);
                } else {
                    self.error_banner = Some(reason);
                }
            }
            AcpEvent::BackgroundTask { id, running } => {
                if running {
                    self.background_tasks.insert(id);
                } else {
                    self.background_tasks.remove(&id);
                }
            }
            AcpEvent::PeerCreated(session) => {
                self.set_backend(session.backend);
                self.agent_name = session.backend.label().to_owned();
                self.session_id = Some(session.id.clone());
                self.cwd.clone_from(&session.cwd);
                self.sessions.retain(|s| !s.matches(session.backend, Some(&session.id)));
                self.sessions.insert(0, session);
                self.order_sessions();
                self.connection = ConnectionState::Connected;
                self.items.clear();
                self.turn_changed_files.clear();
                self.runtime_context_sent = false;
                self.reset_title_state();
                self.tools.clear();
                self.plan.clear();
                self.subagents.clear();
                self.background_tasks.clear();
                self.queued_prompts.clear();
                self.pending_permission = None;
                self.permission_queue.clear();
                self.turn_active = false;
                self.thought_started_at = None;
                self.reset_usage();
                self.apply_peer_settings();
            }
            AcpEvent::PeerHistory { id, events, streaming } => {
                if self.session_id.as_deref() == Some(&id) {
                    self.items.clear();
                    self.turn_changed_files.clear();
                    self.tools.clear();
                    self.turn_active = false;
                    self.thought_started_at = None;
                    for event in events {
                        self.handle_acp_event(event);
                    }
                    self.runtime_context_sent = !self.items.is_empty();
                    self.turn_active = streaming;
                    if !streaming {
                        for item in &mut self.items {
                            if let StreamItem::Assistant { streaming, .. } = item {
                                *streaming = false;
                            }
                        }
                    }
                }
            }
            AcpEvent::WorkerEvent { .. } | AcpEvent::PeerUpdate { .. } | AcpEvent::LocalHistory { .. }
            | AcpEvent::QueuedDelivered(_) => {}
        }
    }

    pub fn selected_session_id(&self) -> Option<&str> {
        self.opening_session_id.as_deref().or(self.session_id.as_deref())
    }

    /// The current session's name, once it has one (renamed, or named by its first prompt).
    pub fn session_title(&self) -> Option<&str> {
        let id = self.session_id.as_deref()?;
        let row = self.sessions.iter().find(|row| row.matches(self.backend, Some(id)))?;
        let title = row.title.trim();
        (!crate::orbit::session_meta::is_placeholder(title, &row.cwd)).then_some(title)
    }

    pub(crate) fn reset_title_state(&mut self) {
        self.model_title_requested = false;
        self.provisional_title = false;
        self.manual_title_set = false;
        self.title_filter_armed = false;
        self.title_override = None;
    }

    pub(crate) fn current_session_is_placeholder(&self) -> bool {
        let Some(id) = self.session_id.as_deref() else {
            return true;
        };
        if super::session_journal::is_placeholder_id(id) {
            return true;
        }
        let Some(row) = self.sessions.iter().find(|row| row.matches(self.backend, Some(id))) else {
            return true;
        };
        super::session_meta::is_placeholder(&row.title, &row.cwd)
            || super::runtime_env::is_runtime_note_prefix(&row.title)
            || row.title.starts_with("[Title] ")
    }

    /// Orbit's automatic naming (`_runPrompt` in `agy-pocket/bridge/server.mjs`): a prompt names
    /// the current session while it still has a placeholder title. A phone's bridge names its own
    /// sessions. Returns the session id and its new title.
    pub(crate) fn name_session_from_prompt(&mut self, prompt: Option<&str>) -> Option<(String, String)> {
        if self.remote_peer {
            return None;
        }
        let backend = self.backend;
        let row = self.session_id.as_deref()
            .filter(|id| !super::session_journal::is_placeholder_id(id))
            .and_then(|id| self.sessions.iter_mut().find(|row| row.matches(backend, Some(id))));
        let pending = self.session_journal.as_mut().map(|journal| &mut journal.pending_title);
        let Some(row) = row else {
            if let (Some(slot), Some(prompt)) = (pending, prompt) {
                slot.get_or_insert_with(|| super::session_meta::auto_title(prompt));
                self.provisional_title = true;
            }
            return None;
        };
        let deferred = pending.and_then(Option::take);
        let overlay_title = deferred.is_some()
            && (super::runtime_env::is_runtime_note_prefix(&row.title)
                || row.title.starts_with("[Title] "));
        if !overlay_title && !super::session_meta::is_placeholder(&row.title, &row.cwd) {
            return None;
        }
        let title = deferred.or_else(|| prompt.map(super::session_meta::auto_title))?;
        if title.is_empty() {
            return None;
        }
        let id = row.id.clone();
        row.title.clone_from(&title);
        if prompt.is_some() {
            self.provisional_title = true;
        }
        Some((id, title))
    }

    pub(crate) fn order_sessions(&mut self) {
        let selected = self.opening_session_id.as_ref().or(self.session_id.as_ref()).cloned();
        let selected = selected.as_deref();
        let backend = self.backend;
        self.sessions.sort_by(|a, b| {
            b.matches(backend, selected).cmp(&a.matches(backend, selected))
                .then_with(|| b.updated_ms.cmp(&a.updated_ms))
                .then_with(|| a.backend.short_label().cmp(b.backend.short_label()))
                .then_with(|| a.id.cmp(&b.id))
        });
    }

    pub(crate) fn update_saved_sessions(&mut self, sessions: &[SessionSummary]) {
        let selected = self.opening_session_id.as_ref().or(self.session_id.as_ref());
        self.sessions.retain(|row| !row.id.ends_with("-live")
            || row.matches(self.backend, selected.map(String::as_str)));
        SessionSummary::merge_into(&mut self.sessions, sessions);
        crate::orbit::session_meta::SessionMeta::load().apply_all(&mut self.sessions);
        self.order_sessions();
    }

    /// Activity can outlive a foreground response (for example a Claude background task).
    pub fn is_working(&self) -> bool {
        self.turn_active || self.local_status.is_some()
            || (self.connection == ConnectionState::Connected
                && (!self.background_tasks.is_empty()
                    || self.tools.iter().any(|tool| tool.status.is_active())
                    || self.subagents.iter().any(|agent| agent.status.is_active())))
    }

    fn ensure_streaming_assistant(&mut self) {
        let needs_new = !matches!(
            self.items.last(),
            Some(StreamItem::Assistant {
                streaming: true,
                ..
            })
        );
        if needs_new {
            self.items.push(StreamItem::Assistant {
                thought: String::new(),
                thought_expanded: false,
                thought_seconds: None,
                markdown: String::new(),
                streaming: true,
                elapsed_secs: None,
            });
        }
    }

    fn upsert_tool(&mut self, payload: ToolUpdatePayload, is_new: bool) {
        let mut resolved_parent = payload.parent_id;
        let mut synthetic_parent_id: Option<String> = None;
        if let Some(sub_uuid) = resolved_parent
            .is_none()
            .then(|| uuid_colon_prefix(&payload.tool_call_id))
            .flatten()
        {
            let syn_id = format!("subagent:{}", sub_uuid.to_ascii_lowercase());
            if !self.tools.iter().any(|t| t.id == syn_id) {
                self.tools.push(ToolCallRecord {
                    id: syn_id.clone(),
                    title: format!("Sub-agent ({})", &sub_uuid[..8]),
                    kind: ToolCallKind::Agent,
                    status: ToolCallStatus::InProgress,
                    raw_input: String::new(),
                    raw_output: String::new(),
                    diff_preview: None,
                    locations: Vec::new(),
                    parent_id: None,
                    agent_text: None,
                    started_at: Instant::now(),
                    duration_ms: None,
                    expanded: false,
                });
                if let Some(StreamItem::Assistant { streaming, .. }) = self.items.last_mut() {
                    *streaming = false;
                }
                self.items.push(StreamItem::ToolInline { tool_call_id: syn_id.clone() });
            }
            synthetic_parent_id = Some(syn_id.clone());
            resolved_parent = Some(syn_id);
        }

        if let Some(existing) = self.tools.iter_mut().find(|t| t.id == payload.tool_call_id) {
            if let Some(title) = payload.title {
                existing.title = title;
            }
            if let Some(kind) = payload.kind {
                existing.kind = kind;
            }
            if let Some(parent) = resolved_parent {
                existing.parent_id = Some(parent);
            }
            if let Some(status) = payload.status {
                existing.status = status;
                if matches!(status, ToolCallStatus::Completed | ToolCallStatus::Failed)
                    && existing.duration_ms.is_none()
                {
                    existing.duration_ms = Some(existing.started_at.elapsed().as_millis() as u64);
                }
            }
            if let Some(inp) = payload.raw_input {
                existing.raw_input = inp;
            }
            if let Some(out) = payload.raw_output {
                existing.raw_output = out;
            }
            if let Some(diff) = payload.diff_preview {
                existing.diff_preview = Some(diff);
            }
            if !payload.locations.is_empty() {
                existing.locations = payload.locations;
            }
            if let Some(entries) = crate::orbit::acp::protocol::parse_plan_from_tool(
                Some(&existing.title),
                Some(&existing.raw_input),
            ) {
                self.plan = entries;
            }
        } else {
            let id = payload.tool_call_id.clone();
            let status = payload.status.unwrap_or(ToolCallStatus::InProgress);
            let duration_ms =
                matches!(status, ToolCallStatus::Completed | ToolCallStatus::Failed).then_some(0);
            let title = payload.title.unwrap_or_else(|| "Tool call".to_string());
            let raw_input = payload.raw_input.unwrap_or_default();
            if let Some(entries) = crate::orbit::acp::protocol::parse_plan_from_tool(
                Some(&title),
                Some(&raw_input),
            ) {
                self.plan = entries;
            }
            let rec = ToolCallRecord {
                id: id.clone(),
                title,
                kind: payload.kind.unwrap_or(ToolCallKind::Other),
                status,
                raw_input,
                raw_output: payload.raw_output.unwrap_or_default(),
                diff_preview: payload.diff_preview,
                locations: payload.locations,
                parent_id: resolved_parent,
                agent_text: None,
                started_at: Instant::now(),
                duration_ms,
                expanded: false,
            };
            self.tools.push(rec);
            self.inspector_tool_index = self.tools.len().saturating_sub(1);
            if is_new {
                if let Some(StreamItem::Assistant { streaming, .. }) = self.items.last_mut() {
                    *streaming = false;
                }
                self.items.push(StreamItem::ToolInline { tool_call_id: id });
            }
        }

        if let Some(syn_id) = synthetic_parent_id {
            let any_active = self
                .tools
                .iter()
                .any(|t| t.parent_id.as_deref() == Some(syn_id.as_str()) && t.status.is_active());
            if let Some(parent) = self.tools.iter_mut().find(|t| t.id == syn_id) {
                parent.status = if any_active {
                    ToolCallStatus::InProgress
                } else {
                    ToolCallStatus::Completed
                };
            }
        }

        if self.turn_active && self.turn_started_at.is_some() {
            if self.tools.iter().any(|t| t.status.is_active()) {
                self.thought_started_at = None;
            } else {
                self.thought_started_at = Some(Instant::now());
            }
        }
    }

    /// Removes the card answered elsewhere (by another device), whichever place it waits in.
    pub fn drop_permission(&mut self, rpc_id: &serde_json::Value) {
        self.permission_queue.retain(|req| req.rpc_id != *rpc_id);
        if self.pending_permission.as_ref().is_some_and(|req| req.rpc_id == *rpc_id) {
            self.advance_permission_queue();
        }
    }

    /// A model is still loading: the status the local backend (or a linked bridge's `acp:phase`) reports.
    pub fn launching(&self) -> bool {
        self.local_status.as_deref().is_some_and(|status| status.starts_with("Launching"))
    }

    pub fn advance_permission_queue(&mut self) {
        self.pending_permission = self.permission_queue.pop_front();
    }

    /// Resolves the shared quota and the session's most recent limit error.
    pub fn usage_view(&self) -> crate::orbit::usage::UsageView {
        use crate::orbit::usage::{UsageLevel, UsageNotice, describe_limits, now_ms};

        let mut view = describe_limits(
            self.backend,
            self.backend.label(),
            Some(self.limits.for_backend(self.backend)),
            now_ms(),
        );
        if let Some(err) = &self.token_limit_error
            && view.notice.as_ref().is_none_or(|n| n.level != UsageLevel::Limit)
        {
            view.fraction = Some(1.0);
            view.notice = Some(UsageNotice {
                level: UsageLevel::Limit,
                key: format!("limit-err-{}", self.backend.short_label()),
                title: format!("{} usage limit reached", self.backend.label()),
                body: err.clone(),
            });
        }
        view
    }

    /// Returns `(headline, detail)` when the active engine has hit its token/usage limit.
    pub fn out_of_tokens_notice(&self) -> Option<(String, String)> {
        self.usage_view()
            .notice
            .filter(|n| n.level == crate::orbit::usage::UsageLevel::Limit)
            .map(|n| (n.title, n.body))
    }
}

fn breaks_thought_group(item: &StreamItem) -> bool {
    match item {
        StreamItem::User { .. } | StreamItem::SystemNote { .. } => true,
        StreamItem::Assistant { markdown, .. } => !markdown.trim_matches('\n').is_empty(),
        StreamItem::ToolInline { .. } => false,
    }
}

pub fn is_token_limit_message(msg: &str) -> bool {
    let l = msg.to_ascii_lowercase();
    [
        "out of tokens",
        "usage limit",
        "rate limit",
        "rate_limit",
        "limit reached",
        "hit your limit",
        "quota exceeded",
        "insufficient_quota",
        "credit balance",
        "429",
        "too many requests",
        "context window",
        "context length exceeded",
        "token limit",
        "capacity limit",
    ]
    .iter()
    .any(|needle| l.contains(needle))
}

pub fn default_slash_commands() -> Vec<SlashCommandInfo> {
    vec![
        // Shell runner (Orbit mobile)
        SlashCommandInfo {
            name: "run".to_string(),
            description: "Run a shell command in this folder (or !cmd)".to_string(),
        },
        SlashCommandInfo {
            name: "sh".to_string(),
            description: "Alias for /run: run a shell command".to_string(),
        },
        // agytui local controls
        SlashCommandInfo {
            name: "new".to_string(),
            description: "Start a fresh session".to_string(),
        },
        SlashCommandInfo {
            name: "continue".to_string(),
            description: "Continue most recent session (agy / claude)".to_string(),
        },
        SlashCommandInfo {
            name: "resume".to_string(),
            description: "Open conversation picker (or /resume <id>)".to_string(),
        },
        SlashCommandInfo {
            name: "clear".to_string(),
            description: "Clear the visible stream".to_string(),
        },
        SlashCommandInfo {
            name: "backend".to_string(),
            description: "Switch Antigravity / Claude Code".to_string(),
        },
        SlashCommandInfo {
            name: "settings".to_string(),
            description: "Open visual Settings & Defaults (Ctrl+,)".to_string(),
        },
        SlashCommandInfo {
            name: "config".to_string(),
            description: "Open visual Settings & Defaults modal".to_string(),
        },
        SlashCommandInfo {
            name: "set-default".to_string(),
            description: "Set default manually (/set-default model|effort <val>)".to_string(),
        },
        SlashCommandInfo {
            name: "workspace".to_string(),
            description: "Add or switch workspace (/workspace <path>, or Ctrl+D)".to_string(),
        },
        SlashCommandInfo {
            name: "cd".to_string(),
            description: "Add & switch to a workspace folder (/cd <path>)".to_string(),
        },
        SlashCommandInfo {
            name: "keys".to_string(),
            description: "Show all commands and keys (F1 / /help)".to_string(),
        },
        SlashCommandInfo {
            name: "help".to_string(),
            description: "Show all commands and keys (F1)".to_string(),
        },
        SlashCommandInfo {
            name: "setup".to_string(),
            description: "Open Agent Setup & Auth Manager".to_string(),
        },
        SlashCommandInfo {
            name: "auth".to_string(),
            description: "Authenticate an agent engine in Acrux".to_string(),
        },
        SlashCommandInfo {
            name: "codex".to_string(),
            description: "Switch to OpenAI Codex CLI (optional prompt)".to_string(),
        },
        SlashCommandInfo {
            name: "claude".to_string(),
            description: "Switch to Claude Code (optional prompt)".to_string(),
        },
        SlashCommandInfo {
            name: "local".to_string(),
            description: "Switch to Local LLM (optional prompt)".to_string(),
        },
        SlashCommandInfo {
            name: "coder".to_string(),
            description: "Ask verified local Qwen2.5-Coder-14B".to_string(),
        },
        SlashCommandInfo {
            name: "model".to_string(),
            description: "Open model picker (or /model <name>)".to_string(),
        },
        SlashCommandInfo {
            name: "mode".to_string(),
            description: "Open mode picker (or /mode <name>)".to_string(),
        },
        SlashCommandInfo {
            name: "effort".to_string(),
            description: "Open effort picker (or /effort <level>)".to_string(),
        },
        SlashCommandInfo {
            name: "theme".to_string(),
            description: "Toggle Dark / Light theme".to_string(),
        },
        SlashCommandInfo {
            name: "log".to_string(),
            description: "Toggle raw protocol log drawer".to_string(),
        },
        SlashCommandInfo {
            name: "halt".to_string(),
            description: "Immediately halt active agent turn (Alt+X)".to_string(),
        },
        SlashCommandInfo {
            name: "resend".to_string(),
            description: "Immediately send unseen messages (Alt+Enter)".to_string(),
        },
        SlashCommandInfo {
            name: "sync".to_string(),
            description: "Sync Cloud, Claude main & forked Gemini branch (/sync [now|on|off|status])".to_string(),
        },
        SlashCommandInfo {
            name: "rollover".to_string(),
            description: "Macro: /handoff -> new session -> /pickup".to_string(),
        },
        SlashCommandInfo {
            name: "pause".to_string(),
            description: "Pause & save all panes/steps/subagents (Alt+Z)".to_string(),
        },
        SlashCommandInfo {
            name: "unpause".to_string(),
            description: "Restore & resume saved pause checkpoint".to_string(),
        },
        SlashCommandInfo {
            name: "split".to_string(),
            description: "Open 2nd tiled agent (/split agy|claude|local)".to_string(),
        },
        SlashCommandInfo {
            name: "unsplit".to_string(),
            description: "Close 2nd tiled agent pane".to_string(),
        },
        SlashCommandInfo {
            name: "remote".to_string(),
            description: "Host remote control for agy-pocket phone (Ctrl+Shift+L)".to_string(),
        },
        SlashCommandInfo {
            name: "connect-phone".to_string(),
            description: "Connect TUI to phone agy-pocket (/connect-phone <url> [token])".to_string(),
        },
        SlashCommandInfo {
            name: "exit".to_string(),
            description: "Quit agytui (alias: /quit)".to_string(),
        },
        SlashCommandInfo {
            name: "reconnect".to_string(),
            description: "Restart active backend process".to_string(),
        },
        // agy CLI subcommands
        SlashCommandInfo {
            name: "agy".to_string(),
            description: "Switch to Antigravity, or run an agy CLI subcommand (/agy mcp list)".to_string(),
        },
        SlashCommandInfo {
            name: "models".to_string(),
            description: "Run `agy models`".to_string(),
        },
        SlashCommandInfo {
            name: "agents".to_string(),
            description: "Run `agy agents`".to_string(),
        },
        SlashCommandInfo {
            name: "mcp".to_string(),
            description: "Run `agy mcp list`".to_string(),
        },
        SlashCommandInfo {
            name: "plugins".to_string(),
            description: "Run `agy plugins list`".to_string(),
        },
        // Built-in agy slash commands (forwarded directly to session/prompt)
        SlashCommandInfo {
            name: "plan".to_string(),
            description: "agy: step-by-step planning before execution".to_string(),
        },
        SlashCommandInfo {
            name: "goal".to_string(),
            description: "agy: thorough long-running goal mode".to_string(),
        },
        SlashCommandInfo {
            name: "compact".to_string(),
            description: "agy / claude: compact conversation context".to_string(),
        },
        SlashCommandInfo {
            name: "boost".to_string(),
            description: "agy: deep thinking & rigorous verification".to_string(),
        },
        SlashCommandInfo {
            name: "grill-me".to_string(),
            description: "agy: interactive interview on a plan".to_string(),
        },
        SlashCommandInfo {
            name: "teamwork".to_string(),
            description: "agy: multi-agent team workflow".to_string(),
        },
        SlashCommandInfo {
            name: "swarm".to_string(),
            description: "agy: shared-board agent swarm".to_string(),
        },
        SlashCommandInfo {
            name: "browser".to_string(),
            description: "agy: web browsing & interaction".to_string(),
        },
        SlashCommandInfo {
            name: "schedule".to_string(),
            description: "agy: one-shot timer or recurring cron".to_string(),
        },
        SlashCommandInfo {
            name: "learn".to_string(),
            description: "agy: persist learned behavior".to_string(),
        },
        SlashCommandInfo {
            name: "handoff".to_string(),
            description: "Write a handoff for another session".to_string(),
        },
        SlashCommandInfo {
            name: "pickup".to_string(),
            description: "Pick up a handoff from another session".to_string(),
        },
    ]
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

pub fn truncate_ellipsis(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars <= 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

pub fn truncate_middle_path(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars < 6 {
        return truncate_ellipsis(s, max_chars);
    }
    let head = (max_chars - 1) / 3;
    let tail = max_chars - 1 - head;
    let start: String = s.chars().take(head).collect();
    let end: String = s.chars().skip(count.saturating_sub(tail)).collect();
    format!("{start}…{end}")
}

/// Extracts a leading 36-character UUID prefix from legacy agy subagent tool call IDs
/// (`<uuid>:call_<digits>`). Copied 1:1 from `agy-pocket/core/orbit-proto/src/chat.rs`.
fn uuid_colon_prefix(id: &str) -> Option<&str> {
    let bytes = id.as_bytes();
    if bytes.len() <= 37 || bytes[36] != b':' {
        return None;
    }
    let prefix = &id[..36];
    let valid = prefix.bytes().enumerate().all(|(i, b)| match i {
        8 | 13 | 18 | 23 => b == b'-',
        _ => b.is_ascii_hexdigit(),
    });
    valid.then_some(prefix)
}

#[cfg(test)]
mod turn_state_tests {
    use super::*;

    #[test]
    fn auxiliary_rpc_errors_do_not_end_a_turn() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.push_user_message("prompt".into());
        for context in ["JSON-RPC parse", "rpc", "session/list", "session/set_mode", "session/set_model"] {
            state.handle_acp_event(AcpEvent::RpcError {
                context: context.into(),
                message: "Failed".into(),
            });
            assert!(state.turn_active, "{context} ended the turn");
            assert!(matches!(state.items.last(), Some(StreamItem::User { delivered: true, .. })));
        }
        state.handle_acp_event(AcpEvent::RpcError {
            context: "session/prompt".into(),
            message: "Prompt rejected".into(),
        });
        assert!(!state.turn_active);
        assert!(matches!(state.items.last(), Some(StreamItem::User { delivered: false, .. })));
    }

    #[test]
    fn switching_providers_clears_the_previous_model_selection() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.set_backend(BackendKind::Codex);
        state.current_model = "codex-selection".into();
        state.models = vec![ModelOption { id: "codex-selection".into(), ..Default::default() }];
        state.new_session_settings = Some(("pending-codex-model".into(), "default".into()));

        state.set_backend(BackendKind::Codex);
        assert_eq!(state.current_model, "codex-selection");
        assert!(!state.models.is_empty());
        assert!(state.new_session_settings.is_some());

        state.set_backend(BackendKind::Agy);
        assert!(state.current_model.is_empty());
        assert!(state.models.is_empty());
        assert!(state.new_session_settings.is_none());
    }
}

#[cfg(test)]
mod subagent_tests {
    use super::*;

    #[test]
    fn legacy_agy_uuid_prefixed_calls_group_under_synthetic_subagent() {
        let mut s = AppState::new(".".into(), AppConfig::default());
        let uuid = "3edddb05-f4f9-460e-89e1-13d4487c8dd6";
        s.handle_acp_event(AcpEvent::ToolCall(ToolUpdatePayload {
            tool_call_id: format!("{uuid}:call_1"),
            title: Some("Write logo.svg".into()),
            kind: Some(ToolCallKind::Edit),
            status: Some(ToolCallStatus::InProgress),
            raw_input: None,
            raw_output: None,
            diff_preview: None,
            locations: Vec::new(),
            parent_id: None,
        }));
        assert_eq!(s.tools.len(), 2);
        assert!(s.tools[0].is_sub_agent());
        assert_eq!(s.tools[0].id, format!("subagent:{uuid}"));
        assert!(s.tools[0].status.is_active());
        assert_eq!(s.tools[1].parent_id.as_deref(), Some(s.tools[0].id.as_str()));

        s.handle_acp_event(AcpEvent::ToolCallUpdate(ToolUpdatePayload {
            tool_call_id: format!("{uuid}:call_1"),
            title: None,
            kind: None,
            status: Some(ToolCallStatus::Completed),
            raw_input: None,
            raw_output: None,
            diff_preview: None,
            locations: Vec::new(),
            parent_id: None,
        }));
        assert_eq!(s.tools[0].status, ToolCallStatus::Completed);
        assert!(!s.tools[0].status.is_active());
    }

    #[test]
    fn subagent_message_appends_to_parent_agent_text() {
        let mut s = AppState::new(".".into(), AppConfig::default());
        s.handle_acp_event(AcpEvent::ToolCall(ToolUpdatePayload {
            tool_call_id: "task_1".into(),
            title: Some("Sub-agent (Explore): scan".into()),
            kind: Some(ToolCallKind::Agent),
            status: Some(ToolCallStatus::InProgress),
            raw_input: None,
            raw_output: None,
            diff_preview: None,
            locations: Vec::new(),
            parent_id: None,
        }));
        s.handle_acp_event(AcpEvent::SubagentMessage {
            parent_id: "task_1".into(),
            text: "first note".into(),
        });
        s.handle_acp_event(AcpEvent::SubagentMessage {
            parent_id: "task_1".into(),
            text: "second note".into(),
        });
        assert_eq!(s.tools[0].agent_text.as_deref(), Some("first note\n\nsecond note"));
    }
}

#[cfg(test)]
mod background_shell_tests {
    use super::*;

    fn call(title: &str, kind: ToolCallKind, input: &str, output: &str) -> ToolCallRecord {
        ToolCallRecord {
            id: "t".into(),
            title: title.into(),
            kind,
            status: ToolCallStatus::Completed,
            raw_input: input.into(),
            raw_output: output.into(),
            diff_preview: None,
            locations: Vec::new(),
            parent_id: None,
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: None,
            expanded: false,
        }
    }

    #[test]
    fn only_shell_commands_left_running_are_background() {
        use ToolCallKind::{Execute, Other, Read};
        let asked = r#"{"command":"cargo run","run_in_background":true}"#;
        assert!(call("Bash", Execute, asked, "").is_background_shell());
        assert!(call("Monitor", Other, r#"{"command":"tail -f log"}"#, "").is_background_shell());
        let moved = r#"[{"type":"text","text":"Command running in background with ID: b1"}]"#;
        assert!(call("Bash", Execute, r#"{"command":"sleep 900"}"#, moved).is_background_shell());
        assert!(!call("Bash", Execute, r#"{"command":"ls","run_in_background":false}"#, "").is_background_shell());
        let printed = "notes: Command running in background with ID: b1";
        assert!(!call("Bash", Execute, r#"{"command":"cat notes"}"#, printed).is_background_shell());
        assert!(!call("Read", Read, asked, "").is_background_shell());
    }
}
