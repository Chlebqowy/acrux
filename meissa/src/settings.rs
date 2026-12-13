//! Acrux's Settings sheet in Meissa: tabbed pages (General, Look, Conversation, Agents, Sync, About)
//! editing the shared `AppConfig` (`config.toml`) and the applicable slice of Acrux's `Prefs`
//! (`prefs.toml`), leaving Acrux-only fields (tabs, editor, files, terminal, app tabs) untouched.

use acrux::orbit::acp::ModelOption;
use acrux::orbit::backend::BackendKind;
use acrux::orbit::config::AppConfig;
use acrux::orbit::modes::modes_for;
use acrux::orbit::state::AppState;
use acrux::orbit::sync::SetupAgent;
use acrux::orbit::theme::Theme;
use acrux::ui::chat_fold::FilesFoldMode;
use acrux::ui::chat_subagents::SubagentVisibility;
use acrux::ui::prefs::Prefs;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const AGENTS: [BackendKind; 5] = [
    BackendKind::Agy,
    BackendKind::Claude,
    BackendKind::Codex,
    BackendKind::Kimi,
    BackendKind::Local,
];

const EFFORTS: [&str; 5] = ["Low", "Medium", "High", "XHigh", "Max"];
const KIMI_MODELS: [&str; 3] = ["kimi-k3.1-pro", "kimi-k3.1-pro-highspeed", "kimi-k3"];
const LOCAL_MODELS: [&str; 2] = ["gemma4:12b", "coder"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    General,
    Look,
    Conversation,
    Agents,
    Sync,
    About,
}

impl Page {
    pub const ALL: [Self; 6] = [
        Self::General,
        Self::Look,
        Self::Conversation,
        Self::Agents,
        Self::Sync,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Look => "Look",
            Self::Conversation => "Conversation",
            Self::Agents => "Agents",
            Self::Sync => "Sync",
            Self::About => "About",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "general" | "gen" => Some(Self::General),
            "look" | "theme" | "appearance" => Some(Self::Look),
            "conversation" | "chat" | "ui" => Some(Self::Conversation),
            "agents" | "agent" | "models" => Some(Self::Agents),
            "sync" | "cloud" => Some(Self::Sync),
            "about" | "info" => Some(Self::About),
            _ => None,
        }
    }

    fn step(self, delta: isize) -> Self {
        let n = Self::ALL.len() as isize;
        let i = Self::ALL.iter().position(|p| *p == self).unwrap_or(0) as isize;
        Self::ALL[(i + delta).rem_euclid(n) as usize]
    }
}

/// Actions a settings row can ask `Keys` to run outside the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    OpenSetup,
    OpenLinks,
    SyncNow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingId {
    // General
    ShowSidebar,
    ShowInspector,
    ShowModeTips,
    PersistAgentMode,
    NotifySystem,
    ConfigRepo,
    ConfigBranch,
    OpenSetup,
    OpenLinks,
    // Look
    Theme,
    PerAgentColors,
    // Conversation
    ExpandTools,
    SubagentVisibility,
    FilesFoldDefault,
    // Agents
    DefaultAgent,
    DefaultEffort,
    ModelEffort,
    StartupMode(BackendKind),
    DefaultModel(BackendKind),
    OllamaUrl,
    Agy5hCap,
    Agy7dCap,
    Claude5hCap,
    Claude7dCap,
    // Sync
    AutoSyncCloud,
    CloudLocation,
    CloudRepo,
    CloudBranch,
    CloudLocalPath,
    ConfigSyncBase,
    SetupRepo,
    SyncClaude,
    ClaudeBranch,
    SyncGemini,
    GeminiBranch,
    SyncCodex,
    CodexBranch,
    AutoSyncSetup,
    LiteBranches,
    MergeBranch,
    SyncNow,
    // About (read-only)
    ReadOnly,
}

#[derive(Debug, Clone)]
pub enum Row {
    Section(&'static str),
    Item {
        id: SettingId,
        label: String,
        value: String,
        hint: &'static str,
    },
}

pub struct SettingsSheet {
    pub page: Page,
    pub row: usize,
    pub editing: bool,
    pub buf: String,
    pub prefs: Prefs,
    demo: bool,
}

impl SettingsSheet {
    pub fn new(demo: bool) -> Self {
        let prefs = if demo { Prefs::demo() } else { Prefs::load() };
        crate::theme::set_per_agent_colors(prefs.per_agent_colors);
        acrux::orbit::notify::set_system_enabled(prefs.notify_system);
        Self {
            page: Page::General,
            row: 0,
            editing: false,
            buf: String::new(),
            prefs,
            demo,
        }
    }

    pub fn open(&mut self, page: Option<Page>) {
        if !self.demo {
            self.prefs = Prefs::load();
            crate::theme::set_per_agent_colors(self.prefs.per_agent_colors);
            acrux::orbit::notify::set_system_enabled(self.prefs.notify_system);
        }
        if let Some(p) = page {
            self.page = p;
        }
        self.row = 0;
        self.editing = false;
        self.buf.clear();
    }

    pub fn scroll(&mut self, up: bool, state: &AppState) {
        let items = self.selectable_count(state);
        if items == 0 {
            return;
        }
        if up {
            self.row = self.row.saturating_sub(1);
        } else if self.row + 1 < items {
            self.row += 1;
        }
    }

    fn selectable_count(&self, state: &AppState) -> usize {
        self.rows(state)
            .iter()
            .filter(|r| matches!(r, Row::Item { .. }))
            .count()
    }

    fn selected_id(&self, state: &AppState) -> Option<SettingId> {
        let items: Vec<SettingId> = self
            .rows(state)
            .into_iter()
            .filter_map(|r| match r {
                Row::Item { id, .. } => Some(id),
                Row::Section(_) => None,
            })
            .collect();
        if items.is_empty() {
            None
        } else {
            Some(items[self.row.min(items.len() - 1)])
        }
    }

    /// Every row on the current page: single source of truth for rendering and keys.
    pub fn rows(&self, state: &AppState) -> Vec<Row> {
        let cfg = &state.config;
        let p = &self.prefs;
        let on_off = |b: bool| if b { "On" } else { "Off" }.to_string();
        let show_opt = |s: &str, empty: &str| {
            if s.trim().is_empty() { empty.to_string() } else { s.to_string() }
        };

        match self.page {
            Page::General => vec![
                Row::Section("Panels & modes"),
                item(SettingId::ShowSidebar, "Show left sidebar", on_off(cfg.show_sidebar), "←/→ toggle"),
                item(SettingId::ShowInspector, "Show right inspector", on_off(cfg.show_inspector), "←/→ toggle"),
                item(SettingId::ShowModeTips, "Keep mode tips visible", on_off(p.show_mode_tips), "←/→ toggle"),
                Row::Section("Startup & notifications"),
                item(SettingId::PersistAgentMode, "Remember last agent mode", on_off(cfg.persist_agent_mode), "←/→ toggle"),
                item(SettingId::NotifySystem, "Desktop notifications", on_off(p.notify_system), "←/→ toggle"),
                Row::Section("Acrux config in Git"),
                item(SettingId::ConfigRepo, "Config repository", show_opt(&p.config_repo, "(setup repo)"), "Enter edit"),
                item(SettingId::ConfigBranch, "Config branch", show_opt(&p.config_branch, "acrux-config"), "Enter edit"),
                Row::Section("Other sheets"),
                item(SettingId::OpenSetup, "Accounts & agent setup", "Ctrl+U".into(), "Enter open"),
                item(SettingId::OpenLinks, "Phone & PC bridges (Links)", "Ctrl+Y".into(), "Enter open"),
            ],
            Page::Look => vec![
                Row::Section("Theme"),
                item(SettingId::Theme, "Theme", cfg.theme_mode.label().to_string(), "←/→ cycle"),
                item(SettingId::PerAgentColors, "Per-agent colours", on_off(p.per_agent_colors), "←/→ toggle"),
            ],
            Page::Conversation => vec![
                Row::Section("Conversation UI"),
                item(
                    SettingId::ExpandTools,
                    "Skills & tools used",
                    if p.expand_tools_by_default { "Expanded" } else { "Collapsed" }.into(),
                    "←/→ toggle",
                ),
                item(
                    SettingId::SubagentVisibility,
                    "Sub-agents",
                    subagent_label(p.subagent_visibility).into(),
                    "←/→ cycle",
                ),
                item(
                    SettingId::FilesFoldDefault,
                    "File list",
                    files_fold_label(p.files_fold_default).into(),
                    "←/→ cycle",
                ),
            ],
            Page::Agents => {
                let cur_model = state.current_model.clone();
                let per_model_effort = cfg
                    .model_efforts
                    .get(&cur_model)
                    .cloned()
                    .unwrap_or_else(|| "Inherit".to_string());
                let mut rows = vec![
                    Row::Section("New sessions"),
                    item(SettingId::DefaultAgent, "Default agent", cfg.backend.label().to_string(), "←/→ cycle"),
                    item(
                        SettingId::DefaultEffort,
                        "Default effort (global)",
                        if cfg.effort.is_empty() { "Medium".into() } else { cfg.effort.clone() },
                        "←/→ cycle",
                    ),
                    item(
                        SettingId::ModelEffort,
                        format!("Effort for `{}`", acrux::orbit::state::truncate_ellipsis(&cur_model, 18)),
                        per_model_effort,
                        "←/→ cycle",
                    ),
                    Row::Section("Startup modes"),
                ];
                for kind in AGENTS {
                    let mode_label = cfg
                        .startup_mode_for(kind)
                        .and_then(|id| modes_for(kind).into_iter().find(|m| m.id == id).map(|m| m.name))
                        .unwrap_or_else(|| "Use usual mode".to_string());
                    rows.push(item(
                        SettingId::StartupMode(kind),
                        format!("{} mode", kind.label()),
                        mode_label,
                        "←/→ cycle",
                    ));
                }
                rows.push(Row::Section("Default models"));
                for kind in AGENTS {
                    let val = cfg
                        .default_model_for(kind)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "Agent default".to_string());
                    rows.push(item(
                        SettingId::DefaultModel(kind),
                        format!("{} model", kind.label()),
                        val,
                        "←/→ · Enter edit",
                    ));
                }
                rows.push(Row::Section("Local LLM"));
                rows.push(item(SettingId::OllamaUrl, "Ollama address", cfg.ollama_url.clone(), "Enter edit"));
                rows.push(Row::Section("Usage budgets"));
                rows.push(item(SettingId::Agy5hCap, "Antigravity 5h cap", show_cap(cfg.agy_5h_cap), "←/→ ±5M · Enter"));
                rows.push(item(SettingId::Agy7dCap, "Antigravity 7d cap", show_cap(cfg.agy_7d_cap), "←/→ ±25M · Enter"));
                rows.push(item(SettingId::Claude5hCap, "Claude 5h cap", show_cap(cfg.claude_5h_cap), "←/→ ±2M · Enter"));
                rows.push(item(SettingId::Claude7dCap, "Claude 7d cap", show_cap(cfg.claude_7d_cap), "←/→ ±25M · Enter"));
                rows
            }
            Page::Sync => {
                let loc = cfg.active_location();
                let locs = cfg.locations();
                let loc_label = if locs.len() > 1 {
                    format!("{} ({} total)", loc.name, locs.len())
                } else {
                    loc.name.clone()
                };
                vec![
                    Row::Section("Cloud conversations"),
                    item(SettingId::AutoSyncCloud, "Auto-sync cloud", on_off(cfg.auto_sync_cloud), "←/→ toggle"),
                    item(SettingId::CloudLocation, "Active location", loc_label, "←/→ cycle"),
                    item(SettingId::CloudRepo, "Cloud repo URL", show_opt(&loc.repo_url, "(not set)"), "Enter edit"),
                    item(SettingId::CloudBranch, "Cloud branch", show_opt(&loc.branch, "main"), "Enter edit"),
                    item(SettingId::CloudLocalPath, "Local folder override", show_opt(&loc.local_path, "(default)"), "Enter edit"),
                    Row::Section("Config sync"),
                    item(SettingId::ConfigSyncBase, "Base config agent", cfg.setup_base_agent.label().into(), "←/→ cycle"),
                    item(SettingId::SetupRepo, "Setup repo URL", show_opt(&cfg.setup_repo_url, "(from base agent)"), "Enter edit"),
                    item(SettingId::SyncClaude, "Sync Claude (~/.claude)", on_off(cfg.sync_claude), "←/→ toggle"),
                    item(SettingId::ClaudeBranch, "Claude branch", cfg.claude_branch.clone(), "Enter edit"),
                    item(SettingId::SyncGemini, "Sync Gemini (~/.gemini)", on_off(cfg.sync_gemini), "←/→ toggle"),
                    item(SettingId::GeminiBranch, "Gemini branch", cfg.gemini_branch.clone(), "Enter edit"),
                    item(SettingId::SyncCodex, "Sync Codex (~/.codex)", on_off(cfg.sync_codex), "←/→ toggle"),
                    item(SettingId::CodexBranch, "Codex branch", cfg.codex_branch.clone(), "Enter edit"),
                    item(SettingId::AutoSyncSetup, "Auto-sync setup folders", on_off(cfg.auto_sync_agent_setup), "←/→ toggle"),
                    item(SettingId::LiteBranches, "Publish lite branches", on_off(cfg.auto_publish_lite_branches), "←/→ toggle"),
                    item(SettingId::MergeBranch, "Other merge branch", show_opt(&cfg.setup_merge_branch, "(none)"), "Enter edit"),
                    item(SettingId::SyncNow, "Sync cloud & configs now", "/sync".into(), "Enter run"),
                ]
            }
            Page::About => {
                let config_dir = acrux::config_dir()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "~/.config/acrux-ai".into());
                let state_dir = acrux::state_dir()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "~/.local/state/acrux-ai".into());
                vec![
                    Row::Section("Meissa"),
                    item(SettingId::ReadOnly, "Meissa version", env!("CARGO_PKG_VERSION").into(), ""),
                    item(SettingId::ReadOnly, "Acrux engine", acrux::APP_TITLE.into(), ""),
                    item(SettingId::ReadOnly, "PC link protocol", format!("P{}", acrux::PEER_COMPAT), ""),
                    Row::Section("Storage (shared with Acrux)"),
                    item(SettingId::ReadOnly, "Config directory", config_dir, ""),
                    item(SettingId::ReadOnly, "State directory", state_dir, ""),
                ]
            }
        }
    }

    pub fn key(
        &mut self,
        key: KeyEvent,
        state: &mut AppState,
        codex_models: &[ModelOption],
    ) -> Option<Action> {
        if self.editing {
            return self.edit_key(key, state);
        }

        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Esc => {
                state.show_settings = false;
                return None;
            }
            KeyCode::Tab => {
                self.page = self.page.step(if shift { -1 } else { 1 });
                self.row = 0;
                return None;
            }
            KeyCode::BackTab => {
                self.page = self.page.step(-1);
                self.row = 0;
                return None;
            }
            KeyCode::Char(c @ '1'..='6') if !ctrl => {
                let idx = (c as u8 - b'1') as usize;
                self.page = Page::ALL[idx];
                self.row = 0;
                return None;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.row = self.row.saturating_sub(1);
                return None;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let n = self.selectable_count(state);
                if self.row + 1 < n {
                    self.row += 1;
                }
                return None;
            }
            KeyCode::PageUp => {
                self.row = self.row.saturating_sub(6);
                return None;
            }
            KeyCode::PageDown => {
                let n = self.selectable_count(state);
                if n > 0 {
                    self.row = (self.row + 6).min(n - 1);
                }
                return None;
            }
            KeyCode::Left | KeyCode::Char('h') => {
                if let Some(id) = self.selected_id(state) {
                    self.step(id, false, state, codex_models);
                }
                return None;
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if let Some(id) = self.selected_id(state) {
                    self.step(id, true, state, codex_models);
                }
                return None;
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(id) = self.selected_id(state) {
                    return self.activate(id, state, codex_models);
                }
            }
            _ => {}
        }
        None
    }

    fn edit_key(&mut self, key: KeyEvent, state: &mut AppState) -> Option<Action> {
        match key.code {
            KeyCode::Esc => {
                self.editing = false;
                self.buf.clear();
            }
            KeyCode::Backspace => {
                self.buf.pop();
            }
            KeyCode::Char(c) => {
                self.buf.push(c);
            }
            KeyCode::Enter => {
                let val = self.buf.trim().to_string();
                self.editing = false;
                if let Some(id) = self.selected_id(state) {
                    self.commit_edit(id, val, state);
                }
            }
            _ => {}
        }
        None
    }

    fn activate(
        &mut self,
        id: SettingId,
        state: &mut AppState,
        codex_models: &[ModelOption],
    ) -> Option<Action> {
        match id {
            SettingId::OpenSetup => {
                state.show_settings = false;
                return Some(Action::OpenSetup);
            }
            SettingId::OpenLinks => {
                state.show_settings = false;
                return Some(Action::OpenLinks);
            }
            SettingId::SyncNow => {
                state.show_settings = false;
                return Some(Action::SyncNow);
            }
            SettingId::ReadOnly => return None,
            // Editable text / numeric fields
            SettingId::ConfigRepo => self.begin_edit(self.prefs.config_repo.clone()),
            SettingId::ConfigBranch => self.begin_edit(self.prefs.config_branch.clone()),
            SettingId::DefaultModel(kind) => {
                self.begin_edit(state.config.default_model_for(kind).unwrap_or_default());
            }
            SettingId::OllamaUrl => self.begin_edit(state.config.ollama_url.clone()),
            SettingId::Agy5hCap => self.begin_edit(show_cap(state.config.agy_5h_cap)),
            SettingId::Agy7dCap => self.begin_edit(show_cap(state.config.agy_7d_cap)),
            SettingId::Claude5hCap => self.begin_edit(show_cap(state.config.claude_5h_cap)),
            SettingId::Claude7dCap => self.begin_edit(show_cap(state.config.claude_7d_cap)),
            SettingId::CloudRepo => self.begin_edit(state.config.active_location().repo_url),
            SettingId::CloudBranch => self.begin_edit(state.config.active_location().branch),
            SettingId::CloudLocalPath => self.begin_edit(state.config.active_location().local_path),
            SettingId::SetupRepo => self.begin_edit(state.config.setup_repo_url.clone()),
            SettingId::ClaudeBranch => self.begin_edit(state.config.claude_branch.clone()),
            SettingId::GeminiBranch => self.begin_edit(state.config.gemini_branch.clone()),
            SettingId::CodexBranch => self.begin_edit(state.config.codex_branch.clone()),
            SettingId::MergeBranch => self.begin_edit(state.config.setup_merge_branch.clone()),
            // Toggles / cyclers
            other => self.step(other, true, state, codex_models),
        }
        None
    }

    fn begin_edit(&mut self, initial: String) {
        self.buf = initial;
        self.editing = true;
    }

    fn commit_edit(&mut self, id: SettingId, val: String, state: &mut AppState) {
        match id {
            SettingId::ConfigRepo => {
                self.prefs.config_repo = val.clone();
                self.save_prefs(move |p| p.config_repo = val);
                state.set_toast("Saved to prefs.toml");
            }
            SettingId::ConfigBranch => {
                let v = if val.is_empty() {
                    acrux::orbit::config_host::DEFAULT_BRANCH.to_string()
                } else {
                    val
                };
                self.prefs.config_branch = v.clone();
                self.save_prefs(move |p| p.config_branch = v);
                state.set_toast("Saved to prefs.toml");
            }
            SettingId::DefaultModel(kind) => {
                if val.is_empty() {
                    state.config.default_models.remove(kind.short_label());
                    state.config.save();
                } else {
                    state.config.set_default_model(kind, val);
                }
                state.set_toast("Saved to config.toml");
            }
            SettingId::OllamaUrl => {
                if !val.is_empty() {
                    state.config.ollama_url = val;
                    state.config.save();
                    state.set_toast("Saved to config.toml");
                }
            }
            SettingId::Agy5hCap => {
                if let Some(n) = parse_token_cap(&val) {
                    state.config.agy_5h_cap = n.max(100_000);
                    state.config.save();
                    state.set_toast("Saved to config.toml");
                }
            }
            SettingId::Agy7dCap => {
                if let Some(n) = parse_token_cap(&val) {
                    state.config.agy_7d_cap = n.max(100_000);
                    state.config.save();
                    state.set_toast("Saved to config.toml");
                }
            }
            SettingId::Claude5hCap => {
                if let Some(n) = parse_token_cap(&val) {
                    state.config.claude_5h_cap = n.max(100_000);
                    state.config.save();
                    state.set_toast("Saved to config.toml");
                }
            }
            SettingId::Claude7dCap => {
                if let Some(n) = parse_token_cap(&val) {
                    state.config.claude_7d_cap = n.max(100_000);
                    state.config.save();
                    state.set_toast("Saved to config.toml");
                }
            }
            SettingId::CloudRepo => {
                edit_active_location(&mut state.config, |l| l.repo_url = val);
                state.config.save();
                state.set_toast("Saved to config.toml");
            }
            SettingId::CloudBranch => {
                let branch = if val.is_empty() { "main".into() } else { val };
                edit_active_location(&mut state.config, |l| l.branch = branch);
                state.config.save();
                state.set_toast("Saved to config.toml");
            }
            SettingId::CloudLocalPath => {
                edit_active_location(&mut state.config, |l| l.local_path = val);
                state.config.save();
                state.set_toast("Saved to config.toml");
            }
            SettingId::SetupRepo => {
                state.config.setup_repo_url = val;
                state.config.save();
                state.set_toast("Saved to config.toml");
            }
            SettingId::ClaudeBranch => {
                if !val.is_empty() {
                    state.config.claude_branch = val;
                    state.config.save();
                    state.set_toast("Saved to config.toml");
                }
            }
            SettingId::GeminiBranch => {
                if !val.is_empty() {
                    state.config.gemini_branch = val;
                    state.config.save();
                    state.set_toast("Saved to config.toml");
                }
            }
            SettingId::CodexBranch => {
                if !val.is_empty() {
                    state.config.codex_branch = val;
                    state.config.save();
                    state.set_toast("Saved to config.toml");
                }
            }
            SettingId::MergeBranch => {
                state.config.setup_merge_branch = val;
                state.config.save();
                state.set_toast("Saved to config.toml");
            }
            _ => {}
        }
    }

    fn step(
        &mut self,
        id: SettingId,
        forward: bool,
        state: &mut AppState,
        codex_models: &[ModelOption],
    ) {
        let dir: isize = if forward { 1 } else { -1 };
        match id {
            SettingId::ShowSidebar => state.toggle_sidebar(),
            SettingId::ShowInspector => state.toggle_inspector(),
            SettingId::ShowModeTips => {
                let next = !self.prefs.show_mode_tips;
                self.prefs.show_mode_tips = next;
                self.save_prefs(move |p| p.show_mode_tips = next);
            }
            SettingId::PersistAgentMode => {
                state.config.persist_agent_mode = !state.config.persist_agent_mode;
                state.config.save();
            }
            SettingId::NotifySystem => {
                let next = !self.prefs.notify_system;
                self.prefs.notify_system = next;
                acrux::orbit::notify::set_system_enabled(next);
                self.save_prefs(move |p| p.notify_system = next);
            }
            SettingId::Theme => {
                let next = state.config.theme_mode.cycle(dir as i32);
                state.config.theme_mode = next;
                state.theme = Theme::load(next);
                state.config.save();
            }
            SettingId::PerAgentColors => {
                let next = !self.prefs.per_agent_colors;
                self.prefs.per_agent_colors = next;
                crate::theme::set_per_agent_colors(next);
                self.save_prefs(move |p| p.per_agent_colors = next);
            }
            SettingId::ExpandTools => {
                let next = !self.prefs.expand_tools_by_default;
                self.prefs.expand_tools_by_default = next;
                self.save_prefs(move |p| p.expand_tools_by_default = next);
            }
            SettingId::SubagentVisibility => {
                let order = [
                    SubagentVisibility::ActiveOnly,
                    SubagentVisibility::ActiveOrIdle,
                    SubagentVisibility::Collapsed,
                ];
                let i = order.iter().position(|x| *x == self.prefs.subagent_visibility).unwrap_or(0);
                let next = order[(i as isize + dir).rem_euclid(order.len() as isize) as usize];
                self.prefs.subagent_visibility = next;
                self.save_prefs(move |p| p.subagent_visibility = next);
            }
            SettingId::FilesFoldDefault => {
                let order = [
                    FilesFoldMode::CollapsedChangedOnly,
                    FilesFoldMode::Collapsed,
                    FilesFoldMode::ChangedOnly,
                    FilesFoldMode::Expanded,
                ];
                let i = order.iter().position(|x| *x == self.prefs.files_fold_default).unwrap_or(0);
                let next = order[(i as isize + dir).rem_euclid(order.len() as isize) as usize];
                self.prefs.files_fold_default = next;
                self.save_prefs(move |p| p.files_fold_default = next);
            }
            SettingId::DefaultAgent => {
                let pos = AGENTS.iter().position(|b| *b == state.config.backend).unwrap_or(0);
                let next = AGENTS[(pos as isize + dir).rem_euclid(AGENTS.len() as isize) as usize];
                state.config.backend = next;
                state.config.save();
            }
            SettingId::DefaultEffort => {
                let cur = if state.config.effort.is_empty() { "Medium" } else { &state.config.effort };
                let next = cycle_str(cur, &EFFORTS, forward);
                let _ = state.set_effort(&next);
            }
            SettingId::ModelEffort => {
                let m = state.current_model.clone();
                let cur = state.config.model_efforts.get(&m).map_or("Inherit", String::as_str);
                let list = ["Inherit", "Low", "Medium", "High", "XHigh", "Max"];
                let next = cycle_str(cur, &list, forward);
                if next == "Inherit" {
                    state.config.set_model_effort(&m, None);
                } else {
                    state.config.set_model_effort(&m, Some(&next));
                    let _ = state.set_effort(&next);
                }
            }
            SettingId::StartupMode(kind) => {
                let modes = modes_for(kind);
                let mut ids: Vec<Option<String>> = vec![None];
                ids.extend(modes.into_iter().map(|m| Some(m.id)));
                let cur = state.config.startup_mode_for(kind);
                let pos = ids.iter().position(|id| *id == cur).unwrap_or(0);
                let next = &ids[(pos as isize + dir).rem_euclid(ids.len() as isize) as usize];
                let key = kind.short_label();
                if let Some(id) = next {
                    state.config.startup_modes.insert(key.to_owned(), id.clone());
                } else {
                    state.config.startup_modes.remove(key);
                }
                state.config.save();
            }
            SettingId::DefaultModel(kind) => {
                let cur = state.config.default_model_for(kind).unwrap_or_default();
                let picks: Vec<&str> = match kind {
                    BackendKind::Agy => crate::backend::AGY_MODEL_IDS.to_vec(),
                    BackendKind::Claude => crate::backend::CLAUDE_MODEL_IDS.to_vec(),
                    BackendKind::Codex => std::iter::once("")
                        .chain(codex_models.iter().map(|m| m.id.as_str()))
                        .collect(),
                    BackendKind::Kimi => KIMI_MODELS.to_vec(),
                    BackendKind::Local => LOCAL_MODELS.to_vec(),
                };
                if picks.is_empty() {
                    return;
                }
                let next = cycle_str(&cur, &picks, forward);
                if next.is_empty() {
                    state.config.default_models.remove(kind.short_label());
                    state.config.save();
                } else {
                    state.config.set_default_model(kind, next);
                }
            }
            SettingId::Agy5hCap => {
                step_cap(&mut state.config.agy_5h_cap, 5_000_000, 1_000_000, forward);
                state.config.save();
            }
            SettingId::Agy7dCap => {
                step_cap(&mut state.config.agy_7d_cap, 25_000_000, 5_000_000, forward);
                state.config.save();
            }
            SettingId::Claude5hCap => {
                step_cap(&mut state.config.claude_5h_cap, 2_000_000, 1_000_000, forward);
                state.config.save();
            }
            SettingId::Claude7dCap => {
                step_cap(&mut state.config.claude_7d_cap, 25_000_000, 5_000_000, forward);
                state.config.save();
            }
            SettingId::AutoSyncCloud => {
                state.config.auto_sync_cloud = !state.config.auto_sync_cloud;
                state.config.save();
            }
            SettingId::CloudLocation => {
                let locs = state.config.locations();
                if locs.len() > 1 {
                    let active = state.config.active_location().id;
                    let pos = locs.iter().position(|l| l.id == active).unwrap_or(0);
                    let next = &locs[(pos as isize + dir).rem_euclid(locs.len() as isize) as usize];
                    let id = next.id.clone();
                    state.config.set_locations(locs, &id);
                    state.config.save();
                }
            }
            SettingId::ConfigSyncBase => {
                let all = SetupAgent::ALL;
                let pos = all.iter().position(|a| *a == state.config.setup_base_agent).unwrap_or(0);
                let next = all[(pos as isize + dir).rem_euclid(all.len() as isize) as usize];
                state.config.setup_base_agent = next;
                match next {
                    SetupAgent::Claude => state.config.sync_claude = true,
                    SetupAgent::Gemini => state.config.sync_gemini = true,
                    SetupAgent::Codex => state.config.sync_codex = true,
                }
                state.config.save();
            }
            SettingId::SyncClaude => {
                if state.config.setup_base_agent != SetupAgent::Claude {
                    state.config.sync_claude = !state.config.sync_claude;
                    state.config.save();
                }
            }
            SettingId::SyncGemini => {
                if state.config.setup_base_agent != SetupAgent::Gemini {
                    state.config.sync_gemini = !state.config.sync_gemini;
                    state.config.save();
                }
            }
            SettingId::SyncCodex => {
                if state.config.setup_base_agent != SetupAgent::Codex {
                    state.config.sync_codex = !state.config.sync_codex;
                    state.config.save();
                }
            }
            SettingId::AutoSyncSetup => {
                state.config.auto_sync_agent_setup = !state.config.auto_sync_agent_setup;
                state.config.save();
            }
            SettingId::LiteBranches => {
                state.config.auto_publish_lite_branches = !state.config.auto_publish_lite_branches;
                state.config.save();
            }
            _ => {}
        }
    }

    fn save_prefs(&self, f: impl FnOnce(&mut Prefs)) {
        if !self.demo {
            let _ = Prefs::update(f);
        }
    }
}

fn item(id: SettingId, label: impl Into<String>, value: String, hint: &'static str) -> Row {
    Row::Item { id, label: label.into(), value, hint }
}

fn subagent_label(v: SubagentVisibility) -> &'static str {
    match v {
        SubagentVisibility::ActiveOnly => "Active only",
        SubagentVisibility::ActiveOrIdle => "Active or idle",
        SubagentVisibility::Collapsed => "Always collapsed",
    }
}

fn files_fold_label(v: FilesFoldMode) -> &'static str {
    match v {
        FilesFoldMode::CollapsedChangedOnly => "Collapsed, changed only",
        FilesFoldMode::Collapsed => "Collapsed",
        FilesFoldMode::ChangedOnly => "Changed only",
        FilesFoldMode::Expanded => "Expanded",
    }
}

fn show_cap(value: u64) -> String {
    if value.is_multiple_of(1_000_000) {
        format!("{}M", value / 1_000_000)
    } else if value.is_multiple_of(100_000) {
        format!("{:.1}M", value as f64 / 1_000_000.0)
    } else {
        value.to_string()
    }
}

fn parse_token_cap(s: &str) -> Option<u64> {
    let t = s.trim().to_ascii_lowercase();
    if let Some(m) = t.strip_suffix('m') {
        return m.parse::<f64>().ok().map(|v| (v * 1_000_000.0).round() as u64);
    }
    if let Some(k) = t.strip_suffix('k') {
        return k.parse::<f64>().ok().map(|v| (v * 1_000.0).round() as u64);
    }
    t.parse::<u64>().ok()
}

fn step_cap(cap: &mut u64, step: u64, min: u64, forward: bool) {
    *cap = if forward { cap.saturating_add(step) } else { cap.saturating_sub(step).max(min) };
}

fn cycle_str(cur: &str, list: &[&str], forward: bool) -> String {
    let pos = list.iter().position(|x| x.eq_ignore_ascii_case(cur)).unwrap_or(0);
    let next = if forward { (pos + 1) % list.len() } else { (pos + list.len() - 1) % list.len() };
    list[next].to_string()
}

fn edit_active_location(cfg: &mut AppConfig, f: impl FnOnce(&mut acrux::orbit::cloud::CloudLocation)) {
    let mut locs = cfg.locations();
    let active = cfg.active_location().id;
    let idx = locs.iter().position(|l| l.id == active).unwrap_or(0);
    if let Some(loc) = locs.get_mut(idx) {
        f(loc);
    }
    cfg.set_locations(locs, &active);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_renders_rows_and_tabs_cycle() {
        let state = AppState::new(".".into(), AppConfig::default());
        let mut sheet = SettingsSheet::new(true);
        for p in Page::ALL {
            sheet.page = p;
            assert!(!sheet.rows(&state).is_empty(), "empty page {p:?}");
        }
        sheet.page = Page::General;
        let next = sheet.page.step(1);
        assert_eq!(next, Page::Look);
        assert_eq!(next.step(-1), Page::General);
    }

    #[test]
    fn theme_and_startup_mode_step_cleanly() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        let mut sheet = SettingsSheet::new(true);
        let initial = state.config.theme_mode;
        sheet.step(SettingId::Theme, true, &mut state, &[]);
        assert_eq!(state.config.theme_mode, initial.cycle(1));
        sheet.step(SettingId::Theme, false, &mut state, &[]);
        assert_eq!(state.config.theme_mode, initial);

        sheet.step(SettingId::StartupMode(BackendKind::Kimi), true, &mut state, &[]);
        assert!(state.config.startup_mode_for(BackendKind::Kimi).is_some());
    }
}
