//! Acrux's shell: tabs (agent sessions and the usage view), the shared frame state, and the
//! regions drawn by the template's components (`setup.rs` wires them into the layout).

pub mod app_icon;
pub mod app_tab;
pub mod attachments;
pub mod callout;
pub mod chat_files;
pub mod chat_fold;
pub mod chat_subagents;
pub mod cloud;
pub mod commands;
pub mod composer;
pub mod conversation;
pub mod dotfiles;
pub mod editor;
pub mod fade;
pub mod custom_themes;
pub mod file_drag;
pub mod file_manager;
pub mod file_sidebar;
pub mod files;
pub mod font_sets;
pub mod flags;
pub mod fonts;
pub mod forge;
pub mod fx;
pub mod git;
pub mod glass;
pub mod home;
pub mod icons;
pub mod images;
pub mod inspector;
pub mod letter;
pub mod look;
pub mod snow;
pub mod snow_modal;
pub mod pet;
pub mod manual;
pub mod markdown;
pub mod menus;
pub mod mode;
mod models;
pub mod news;
pub mod recap;
pub mod notices;
pub mod pace;
pub mod paint;
pub mod prefs;
pub mod restart;
mod panel_width;
pub mod sidebar;
pub(crate) mod shortcuts;
pub mod stream;
pub mod style;
pub mod system;
pub mod tabs;
mod continuation;
pub mod tasks;
pub mod terminal;
pub mod tip;
pub mod tool;
pub mod tos;
mod tui_key;
pub mod typography;
pub mod usage;
pub mod voice;
pub mod widgets;
pub mod windows;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tokio::sync::mpsc;

use crate::orbit::backend::{BackendKind, ResumeMode};
use crate::orbit::config::{AppConfig, ThemeMode};
use crate::orbit::core::{self, Cmd, Globals, TabHandle, TabSpec};
use crate::orbit::remote::link::PeerLink;
use crate::orbit::state::{AppState, PickerKind};
use crate::orbit::theme::Theme;
use crate::telemetry::Telemetry;
use prefs::{Prefs, SavedTab};
use style::Tokens;

/// Acrux's shared state, handed to every component and render pass. It is built on the first
/// frame (it needs the egui context for repaints).
#[derive(Clone)]
pub struct Shell {
    cell: Rc<RefCell<Option<Acrux>>>,
    startup_runtime: Rc<RefCell<Option<tokio::runtime::Runtime>>>,
    /// Demo scenario (canned tabs, no agents started), e.g. `populated`.
    demo: Option<String>,
}

impl Shell {
    /// Live agents, or the demo named by `ACRUX_DEMO` (screenshots, previews).
    pub fn from_env() -> Self {
        Self::with_demo(std::env::var("ACRUX_DEMO").ok().filter(|v| !v.is_empty()))
    }

    pub fn with_demo(demo: Option<String>) -> Self {
        Self { cell: Rc::default(), startup_runtime: Rc::default(), demo }
    }

    // The main window guards render callbacks against panics. Start the runtime
    // outside that guard so startup failures can reach main and set the exit code.
    pub(crate) fn prepare_runtime(&self) -> crate::error::Result<()> {
        use crate::error::AppError;
        // Reserve headroom for Tokio's signal sockets, the window and renderer.
        // Tokio itself can panic creating a UnixStream pair at the descriptor limit.
        #[cfg(unix)]
        {
            let _headroom = (0..16)
                .map(|_| std::fs::File::open("/dev/null"))
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|e| AppError::msg(format!("Cannot start Acrux. Check the open file limit (ulimit -n): {e}")))?;
        }
        let rt = std::panic::catch_unwind(Acrux::runtime)
            .map_err(|_| AppError::msg("Cannot start the agent runtime. Check available resources and open file limits."))?
            .map_err(|e| AppError::msg(format!("Cannot start the agent runtime: {e}")))?;
        *self.startup_runtime.borrow_mut() = Some(rt);
        Ok(())
    }

    /// Runs `f` on Acrux, building it first if needed.
    pub fn with<R>(&self, ctx: &egui::Context, f: impl FnOnce(&mut Acrux) -> R) -> R {
        let mut slot = self.cell.borrow_mut();
        f(slot.get_or_insert_with(|| match self.startup_runtime.take() {
            Some(rt) => Acrux::with_runtime(ctx, self.demo.clone(), rt),
            None => Acrux::new(ctx, self.demo.clone()),
        }))
    }

    /// Runs `f` only if Acrux exists already (actions before the first frame are dropped).
    pub fn with_loaded(&self, f: impl FnOnce(&mut Acrux)) {
        if let Some(acrux) = self.cell.borrow_mut().as_mut() {
            f(acrux);
        }
    }

    fn saved_prefs(&self) -> Prefs {
        if self.demo.is_some() { Prefs::demo() } else { Prefs::load() }
    }

    fn panel_width(&self, panel: panel_width::Panel, window: f32) -> f32 {
        match self.cell.try_borrow() {
            Ok(slot) => slot.as_ref().map_or_else(
                || panel.measure(&self.saved_prefs(), panel_width::Room { window, agent: true }),
                |acrux| panel.measure(&acrux.prefs, acrux.room_in(window)),
            ),
            Err(_) => sidebar::WIDTH,
        }
    }
}

pub enum TabKind {
    Agent(TabHandle),
    Usage,
    Editor(Box<editor::EditorState>),
    Terminal(Box<terminal::TerminalState>),
    Files(Box<file_manager::FileManagerState>),
    Git(Box<git::GitState>),
    /// Another application's window (`app_tab`).
    App(Box<app_tab::AppTab>),
}

/// A linked computer and a folder on it.
pub(crate) type Place = (PeerLink, String);
/// A folder to work in, on the linked computer if there is one.
pub(crate) type Folder = (Option<PeerLink>, String);

pub struct Tab {
    pub id: u64,
    pub kind: TabKind,
    /// Name the user gave the tab (F2 / double-click); otherwise it's derived.
    pub title: Option<String>,
    /// Composer text (kept per tab).
    pub draft: String,
    /// Images attached to the draft.
    pub images: attachments::Attachments,
    pub history_pos: Option<usize>,
    /// The unsent draft while browsing the history.
    pub stash: String,
    /// Items seen while this tab was in front; more arriving in the background = unread.
    pub seen_items: usize,
    pub unread: bool,
    /// Kept at the front of the strip, so Ctrl+1…8 always finds it.
    pub pinned: bool,
}

/// ScrollArea combines the supplied salt with its parent UI scope. Remember
/// the actual IDs, including those created only in narrow or split layouts.
#[derive(Clone, Default)]
struct AgentScrolls(Vec<egui::Id>);

fn remember_scroll(ctx: &egui::Context, owner: egui::Id, scroll: egui::Id) {
    ctx.data_mut(|data| {
        let ids = &mut data.get_temp_mut_or_default::<AgentScrolls>(owner).0;
        if !ids.contains(&scroll) {
            ids.push(scroll);
        }
    });
}

// egui 0.37 only prunes its focus cache during directional navigation.
// The session row and attachment button use auto IDs scoped to their layout.
#[derive(Clone, Default)]
struct TabFocus(Vec<egui::Id>);

fn remember_focus(ctx: &egui::Context, tab: u64, widget: egui::Id) {
    ctx.data_mut(|data| {
        let ids = &mut data.get_temp_mut_or_default::<TabFocus>(tab_chip_id(tab)).0;
        if !ids.contains(&widget) {
            ids.push(widget);
        }
    });
}

fn tab_chip_id(tab: u64) -> egui::Id {
    egui::Id::unique(("acrux-tab", tab))
}

fn tab_name_id(tab: u64) -> egui::Id {
    egui::Id::unique(("acrux-tab-name", tab))
}

impl Tab {
    fn shutdown(&self, ctx: &egui::Context) {
        ctx.memory_mut(|mem| {
            let chip = tab_chip_id(self.id);
            let name = tab_name_id(self.id);
            for id in [chip, chip.with("close"), name] {
                mem.ignore_focus(id);
            }
            mem.data.remove::<egui::text_edit::TextEditState>(name);
            mem.data.remove::<bool>(name.with("started"));
            if let Some(targets) = mem.data.remove_temp::<TabFocus>(chip) {
                for id in targets.0 {
                    mem.ignore_focus(id);
                }
            }
            if self.agent().is_some() {
                let prompt = composer::field_id(self);
                for id in [prompt, prompt.with("send"), prompt.with("stop")].into_iter().chain(composer::voice_ids(prompt)) {
                    mem.ignore_focus(id);
                }
            }
        });
        if self.agent().is_some() {
            let prompt = composer::field_id(self);
            let stream = stream::id(self.id);
            let had_scrolls = ctx.data_mut(|data| {
                let mut had_scrolls = false;
                data.remove::<egui::text_edit::TextEditState>(prompt);
                data.remove::<bool>(stream.with("inline-steps-open"));
                data.remove::<stream::QueueEdit>(stream.with("queue-edit"));
                for owner in [prompt, stream] {
                    if let Some(scrolls) = data.remove_temp::<AgentScrolls>(owner) {
                        had_scrolls = true;
                        for scroll in scrolls.0 {
                            data.remove::<egui::scroll_area::State>(scroll);
                        }
                    }
                }
                had_scrolls
            });
            if had_scrolls {
                // egui 0.37 keeps scrollbar transitions outside IdTypeMap forever.
                // Only a context-wide reset is available. Scroll offsets and our
                // frame-cached transitions live separately and survive the reset.
                ctx.clear_animations();
            }
        }
        self.send(Cmd::Shutdown);
    }

    pub fn agent(&self) -> Option<&TabHandle> {
        match &self.kind {
            TabKind::Agent(h) => Some(h),
            TabKind::Usage | TabKind::Editor(_) | TabKind::Terminal(_) | TabKind::Files(_) | TabKind::Git(_) | TabKind::App(_) => None,
        }
    }

    pub fn editor(&self) -> Option<&editor::EditorState> {
        match &self.kind {
            TabKind::Editor(ed) => Some(ed),
            _ => None,
        }
    }

    pub fn editor_mut(&mut self) -> Option<&mut editor::EditorState> {
        match &mut self.kind {
            TabKind::Editor(ed) => Some(ed),
            _ => None,
        }
    }

    pub fn terminal(&self) -> Option<&terminal::TerminalState> {
        match &self.kind {
            TabKind::Terminal(t) => Some(t),
            _ => None,
        }
    }

    pub fn terminal_mut(&mut self) -> Option<&mut terminal::TerminalState> {
        match &mut self.kind {
            TabKind::Terminal(t) => Some(t),
            _ => None,
        }
    }

    pub fn files(&self) -> Option<&file_manager::FileManagerState> {
        match &self.kind {
            TabKind::Files(f) => Some(f),
            _ => None,
        }
    }

    pub fn files_mut(&mut self) -> Option<&mut file_manager::FileManagerState> {
        match &mut self.kind {
            TabKind::Files(f) => Some(f),
            _ => None,
        }
    }

    pub fn git(&self) -> Option<&git::GitState> {
        match &self.kind {
            TabKind::Git(g) => Some(g),
            _ => None,
        }
    }

    pub fn git_mut(&mut self) -> Option<&mut git::GitState> {
        match &mut self.kind {
            TabKind::Git(g) => Some(g),
            _ => None,
        }
    }

    pub fn app(&self) -> Option<&app_tab::AppTab> {
        match &self.kind {
            TabKind::App(app) => Some(app),
            _ => None,
        }
    }

    pub fn app_mut(&mut self) -> Option<&mut app_tab::AppTab> {
        match &mut self.kind {
            TabKind::App(app) => Some(app),
            _ => None,
        }
    }

    pub fn state(&self) -> Option<Arc<AppState>> {
        self.agent().map(TabHandle::state)
    }

    pub fn send(&self, cmd: Cmd) {
        if let Some(h) = self.agent() {
            h.send(cmd);
        }
    }

    /// Label shown in the tab strip.
    pub fn label(&self) -> String {
        if let Some(t) = &self.title {
            return t.clone();
        }
        match &self.kind {
            TabKind::Usage => "Usage".to_string(),
            TabKind::Editor(ed) => ed.tab_label(),
            TabKind::Terminal(term) => term.tab_label(),
            TabKind::Files(fm) => fm.tab_label(),
            TabKind::Git(g) => g.tab_label(),
            TabKind::App(app) => app.tab_label(),
            TabKind::Agent(h) => {
                let s = h.state();
                s.session_title()
                    .map_or_else(|| format!("{} · {}", s.backend.short_label(), s.workspace_short_name()), str::to_owned)
            }
        }
    }
}

/// Modal overlays (drawn inside the window, one at a time).
#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    None,
    Palette { query: String, index: usize },
    Picker { kind: PickerKind, query: String, index: usize },
    /// The new-tab picker; `apps`: its second page, the app list (`tabs::new_tab`).
    NewTab { index: usize, return_to: Option<usize>, from_plus: bool, apps: bool },
    Rename { tab: u64, text: String },
    /// Tab mode (`tabs::mode`): the strip's cursor.
    Tabs { cursor: usize },
    Settings,
    Workspace,
    /// The skills menu and its keyboard row.
    Skills { index: usize },
    Keys,
    Setup { index: usize },
}

type TokensCacheKey = (ThemeMode, Option<BackendKind>, u32, u32, [egui::Color32; 3], u64, u64);
type TokensCache = (TokensCacheKey, Tokens, Vec<Tokens>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionTarget {
    Current,
    Foreground,
    Background,
}

pub struct Acrux {
    /// For actions that run outside a component (`commands`).
    pub ctx: egui::Context,
    pub rt: tokio::runtime::Runtime,
    pub globals: Globals,
    pub config: AppConfig,
    pub prefs: Prefs,
    pub tabs: Vec<Tab>,
    parked_sessions: Vec<Tab>,
    pub active: usize,
    /// Tab shown on the right of the active one (split view), by id.
    pub split: Option<u64>,
    /// Which split pane has focus (0 = left/active, 1 = right).
    pub pane: usize,
    pub telemetry: Option<Telemetry>,
    pub overlay: Overlay,
    /// The chosen colour theme (`config.theme_mode`), loaded once; `tokens` derive from it.
    pub theme: Theme,
    pub tokens: Tokens,
    /// Each agent's own tokens (tiles, tags), in `sidebar::AGENTS` order.
    agent_tokens: Vec<Tokens>,
    /// Fades `tokens` and `agent_tokens` on agent and theme switches.
    fade: fade::ColorFade,
    /// Cached target tokens + per-agent tokens so idle/animating frames don't rebuild 5 token sets.
    tokens_cache: Option<TokensCache>,
    visuals_for: Option<Tokens>,
    /// Linked-mode hue animation (phone connected): current value and 4 s transition.
    pub hue: f32,
    hue_from: f32,
    hue_to: f32,
    hue_started: f64,
    /// The agent last looked at: its colours stay on the editor, terminal and files.
    last_agent: Option<BackendKind>,
    /// The agent tab last looked at: its sessions stay listed on tabs without an agent.
    last_agent_tab: Option<u64>,
    /// The tab last looked at that works in a folder: a new Git tab takes it over.
    last_folder_tab: Option<u64>,
    /// The tab whose tool already took the keyboard (`setup::Body`).
    pub tool_focused: Option<u64>,
    /// Sky animation clock: only advances while an agent works (eased).
    pub sky_clock: f64,
    pub busy: f32,
    last_time: Option<f64>,
    toast_rx: mpsc::UnboundedReceiver<String>,
    /// For background jobs to report back with a toast.
    pub toast_tx: mpsc::UnboundedSender<String>,
    pub toast: Option<(String, f64)>,
    last_engine_toast: Option<std::time::Instant>,
    /// Notification cards for agents in other tabs (`notices`).
    pub notices: notices::Notices,
    /// The CLIs' announcements and the open letter (`news`).
    pub news: news::NewsState,
    /// Usage warning / limit banner above the composer (Orbit mobile `.usage-notice`).
    pub usage_notice: usage::UsageNoticeState,
    pub now: f64,
    next_id: u64,
    pub demo: Option<String>,
    pub quit: bool,
    pub restart: restart::Restart,
    /// Acrux's other windows (`windows`).
    pub windows: windows::Windows,
    pub fonts_installed: bool,
    pub drag_tab: Option<usize>,
    pub focus_composer: bool,
    /// Conversation mode is entered by a shortcut, independently of text focus.
    pub read_conversation: bool,
    /// Where the keyboard is, this pass and the one before (`mode`).
    pub mode: mode::Mode,
    pub last_mode: mode::Mode,
    /// The mode was entered by keyboard: its guide card may show.
    pub mode_card: bool,
    /// Live session override for `prefs.guide_fit` toggled by keyboard shortcut.
    pub guide_fit_override: Option<fx::GuideFit>,
    pub sidebar: sidebar::SidebarState,
    pub file_sidebar: file_sidebar::FileSidebarState,
    pub cloud: cloud::CloudState,
    pub inspector: inspector::InspectorState,
    /// The inspector's pinned Markdown file, as last read.
    pub document: inspector::Document,
    /// The current project and what was run in it.
    pub tasks: tasks::Tasks,
    pub voice: voice::Voice,
    /// Conversation mode's cursor.
    pub reading: conversation::Reading,
    pub menus: menus::MenuState,
    /// Linked-mode saturation boost, with `hue`.
    pub sat: f32,
    /// The blurred sky for glass surfaces, made by the sky pass each frame.
    pub frost: Option<fx::Frost>,
    /// Initial zoom factor before `prefs.look.ui_scale` is applied.
    base_zoom: Option<f32>,
    applied_scale: Option<look::UiScale>,
}

impl Acrux {
    pub fn new(ctx: &egui::Context, demo: Option<String>) -> Self {
        Self::with_runtime(ctx, demo, Self::runtime().expect("tokio runtime"))
    }

    fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(4)
            .thread_name("acrux-agents")
            .build()
    }

    fn with_runtime(ctx: &egui::Context, demo: Option<String>, rt: tokio::runtime::Runtime) -> Self {
        let mut config = if demo.is_some() { AppConfig::default() } else { AppConfig::load() };
        let mut prefs = if demo.is_some() { Prefs::demo() } else { Prefs::load() };
        custom_themes::repair_custom_themes(&mut prefs, config.theme_mode);
        if let Some(ct) = prefs.active_custom_theme.as_deref().and_then(|id| prefs.custom_themes.iter().find(|t| t.id == id)) {
            config.theme_mode = ct.base;
        }
        crate::orbit::notify::set_system_enabled(prefs.notify_system);
        dotfiles::set(&prefs.dotfiles);
        // The window starts with the default one; reinstalling resets the launcher's too.
        if prefs.app_icon != app_icon::AppIcon::Default {
            prefs.app_icon.apply(ctx);
        }
        let repaint_ctx = ctx.clone();
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(move || pace::news(&repaint_ctx));
        let (toast_tx, toast_rx) = mpsc::unbounded_channel();
        let globals = if demo.is_some() {
            core::demo_globals(&config, repaint)
        } else {
            core::start_globals(rt.handle(), &config, repaint, toast_tx.clone())
        };
        // Screenshots pick a theme without touching the user's config.
        if let Some(mode) = std::env::var("ACRUX_THEME").ok().and_then(|v| ThemeMode::parse(&v)) {
            config.theme_mode = mode;
            prefs.active_custom_theme = None;
        }
        let theme = prefs.active_custom_theme.as_deref()
            .and_then(|id| prefs.custom_themes.iter().find(|t| t.id == id))
            .map_or_else(|| Theme::load(config.theme_mode), |t| t.theme());
        let tokens = Tokens::build_with_look(&theme, None, 0.0, 1.0, &prefs.look);
        let manual = prefs.manual_mode;
        let mut acrux = Acrux {
            ctx: ctx.clone(),
            rt,
            globals,
            config,
            prefs,
            tabs: Vec::new(),
            parked_sessions: Vec::new(),
            active: 0,
            split: None,
            pane: 0,
            telemetry: None,
            overlay: Overlay::None,
            theme,
            tokens,
            agent_tokens: Vec::new(),
            fade: fade::ColorFade::default(),
            tokens_cache: None,
            visuals_for: None,
            hue: 0.0,
            hue_from: 0.0,
            hue_to: 0.0,
            hue_started: 0.0,
            last_agent: None,
            last_agent_tab: None,
            last_folder_tab: None,
            tool_focused: None,
            sky_clock: 0.0,
            busy: 0.0,
            last_time: None,
            toast_rx,
            toast_tx,
            toast: None,
            last_engine_toast: None,
            notices: notices::Notices::default(),
            news: news::NewsState::default(),
            usage_notice: usage::UsageNoticeState::default(),
            now: 0.0,
            next_id: 1,
            demo,
            quit: false,
            restart: Default::default(),
            windows: Default::default(),
            fonts_installed: false,
            drag_tab: None,
            focus_composer: true,
            read_conversation: false,
            mode: mode::Mode::Composer,
            last_mode: mode::Mode::Composer,
            mode_card: false,
            guide_fit_override: None,
            cloud: Default::default(),
            sidebar: sidebar::SidebarState::default(),
            file_sidebar: Default::default(),
            document: Default::default(),
            tasks: Default::default(),
            voice: Default::default(),
            inspector: inspector::InspectorState { closed: inspector::closed_in(manual), ..Default::default() },
            reading: conversation::Reading::default(),
            menus: menus::MenuState::default(),
            sat: 1.0,
            frost: None,
            base_zoom: None,
            applied_scale: None,
        };
        acrux.open_initial_tabs(ctx);
        acrux
    }

    fn open_initial_tabs(&mut self, ctx: &egui::Context) {
        let cwd = std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| ".".to_string());
        if let Some(demo) = self.demo.clone() {
            // Screenshot / preview mode: canned conversations, no agents started.
            let engines = std::env::var("ACRUX_DEMO_TABS").unwrap_or_else(|_| "claude,agy,codex".to_string());
            for name in engines.split(',') {
                if name == "usage" {
                    self.open_usage(ctx);
                    continue;
                }
                if name == "editor" {
                    self.open_editor_demo();
                    continue;
                }
                if name == "terminal" {
                    self.open_terminal_demo();
                    continue;
                }
                if name == "files" {
                    self.open_files_demo();
                    continue;
                }
                if name.starts_with("git") {
                    self.push_tab(TabKind::Git(Box::new(git::GitState::demo(name))));
                    continue;
                }
                if name == "app" {
                    self.push_tab(TabKind::App(Box::new(app_tab::AppTab::demo())));
                    continue;
                }
                let backend = BackendKind::parse(name).unwrap_or(BackendKind::Claude);
                let index = self.open_agent(backend, cwd.clone(), ResumeMode::Fresh, Some(demo.clone()), None);
                if demo == "images" {
                    self.tabs[index].images = attachments::Attachments::demo();
                }
            }
            self.active = std::env::var("ACRUX_DEMO_ACTIVE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            return;
        }
        let restarted = std::mem::take(&mut self.prefs.restarting);
        let restore = self.prefs.restore_tabs || restarted;
        windows::reopen(restore);
        if (restore || crate::windows::handed()) && (!self.prefs.tabs.is_empty() || !self.prefs.parked_sessions.is_empty()) {
            let saved_tabs = self.prefs.tabs.clone();
            let pins: Vec<bool> = saved_tabs.iter().map(|t| t.pinned).collect();
            let mut continuing = std::collections::HashSet::new();
            for saved in saved_tabs {
                self.restore_tab(ctx, saved, &cwd, &mut continuing);
            }
            for (tab, pinned) in self.tabs.iter_mut().zip(pins) {
                tab.pinned = pinned;
            }
            self.active = self.prefs.active.min(self.tabs.len().saturating_sub(1));
            for saved in self.prefs.parked_sessions.clone() {
                self.restore_agent_tab(saved, &cwd, &mut continuing);
                self.parked_sessions.push(self.tabs.pop().expect("restored agent tab"));
            }
        }
        if self.tabs.is_empty() {
            if self.prefs.manual_mode {
                self.open_editor_in(None, None, None, false);
            } else {
                self.open_agent(self.config.backend, cwd, ResumeMode::Fresh, None, None);
            }
        }
    }

    /// Opens a saved tab at the end of the strip.
    fn restore_tab(
        &mut self,
        ctx: &egui::Context,
        saved: SavedTab,
        default_cwd: &str,
        continuing: &mut std::collections::HashSet<(BackendKind, String)>,
    ) {
        if saved.kind == "usage" {
            self.open_usage(ctx);
            self.tabs.last_mut().unwrap().title = saved.title;
            return;
        }
        if saved.kind == "editor" || saved.kind == "hex" {
            let path = saved.path.as_deref().map(std::path::PathBuf::from).filter(|p| p.is_file());
            self.open_editor_in(None, path, None, saved.kind == "hex");
            self.tabs.last_mut().unwrap().title = saved.title;
            return;
        }
        if saved.kind == "terminal" {
            let dir = if std::path::Path::new(&saved.cwd).is_dir() {
                saved.cwd.clone()
            } else {
                default_cwd.to_owned()
            };
            self.add_terminal(None, Some(dir), terminal::Shell::parse(&saved.backend).unwrap_or_default(), None, None);
            self.tabs.last_mut().unwrap().title = saved.title;
            return;
        }
        if saved.kind == "files" {
            let dir = if std::path::Path::new(&saved.cwd).is_dir() {
                Some(std::path::PathBuf::from(&saved.cwd))
            } else {
                None
            };
            self.open_files_in(None, dir);
            self.tabs.last_mut().unwrap().title = saved.title;
            return;
        }
        if saved.kind == "git" {
            let dir = if std::path::Path::new(&saved.cwd).is_dir() { saved.cwd.clone() } else { default_cwd.to_owned() };
            self.open_git_in((None, dir));
            self.tabs.last_mut().unwrap().title = saved.title;
            return;
        }
        if saved.kind == "app" {
            if let Some(mut launch) = saved.path.as_deref().and_then(apphost::Launch::parse) {
                launch.cwd = Some(std::path::PathBuf::from(&saved.cwd)).filter(|d| d.is_dir());
                self.push_tab(TabKind::App(Box::new(app_tab::AppTab::launch(launch))));
                self.tabs.last_mut().unwrap().title = saved.title;
            }
            return;
        }
        self.restore_agent_tab(saved, default_cwd, continuing);
    }

    fn restore_agent_tab(
        &mut self,
        saved: SavedTab,
        default_cwd: &str,
        continuing: &mut std::collections::HashSet<(BackendKind, String)>,
    ) {
        let backend = BackendKind::parse(&saved.backend).unwrap_or(self.config.backend);
        let peer = saved.peer_url.map(|url| {
            let credentials = self.prefs.peers.iter().find(|peer| peer.url.trim() == url)
                .map(|peer| core::PeerCredentials {
                    token: peer.token.clone(),
                    workspace: peer.default_workspace.trim().to_owned(),
                    fingerprint: peer.fingerprint.clone(),
                });
            core::StartupPeer { url, credentials, prompt: None }
        });
        let cwd_exists = std::path::Path::new(&saved.cwd).is_dir();
        let cwd = if cwd_exists || peer.is_some() { saved.cwd } else { default_cwd.to_owned() };
        let session_id = saved.session_id.filter(|id| !crate::orbit::session_journal::is_placeholder_id(id));
        let work = if saved.waiting_for_input || peer.is_some() {
            core::RestoredWork::Waiting
        } else if saved.interrupted {
            match session_id.as_ref() {
                Some(id) if (self.prefs.autoresume || saved.cut_off) && cwd_exists && continuing.insert((backend, id.clone())) => {
                    core::RestoredWork::Continue(backend, id.clone())
                }
                _ => core::RestoredWork::Interrupted,
            }
        } else {
            core::RestoredWork::Normal
        };
        let resume = session_id.map(ResumeMode::ResumeId).unwrap_or(ResumeMode::Fresh);
        let index = self.open_agent_tab(
            TabSpec { backend, cwd, resume, demo: None }, saved.title, None,
            core::TabStartup { queued: saved.queued, work, peer, ..Default::default() },
        );
        self.tabs[index].set_draft_message(&saved.draft);
        self.tabs[index].stash = saved.stash;
    }

    fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn open_agent(
        &mut self,
        backend: BackendKind,
        cwd: String,
        resume: ResumeMode,
        demo: Option<String>,
        title: Option<String>,
    ) -> usize {
        self.open_agent_tab(TabSpec { backend, cwd, resume, demo }, title, None, core::TabStartup::default())
    }

    fn open_agent_tab(
        &mut self,
        spec: TabSpec,
        title: Option<String>,
        settings: Option<(String, String)>,
        startup: core::TabStartup,
    ) -> usize {
        let handle = core::spawn_tab_with_settings(
            self.rt.handle(),
            spec,
            self.config.clone(),
            self.globals.clone(),
            settings,
            startup,
        );
        let id = self.take_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Agent(handle),
            title,
            draft: String::new(),
            images: attachments::Attachments::default(),
            history_pos: None,
            stash: String::new(),
            seen_items: 0,
            unread: false,
            pinned: false,
        });
        self.focus_composer = true;
        self.tabs.len() - 1
    }

    /// Open (or focus) the usage tab.
    pub fn open_usage(&mut self, ctx: &egui::Context) {
        if let Some(i) = self.tabs.iter().position(|t| matches!(t.kind, TabKind::Usage)) {
            self.active = i;
            return;
        }
        if self.telemetry.is_none() {
            self.telemetry = Some(if self.demo.is_some() { Telemetry::demo() } else { Telemetry::new(ctx) });
        }
        let id = self.take_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Usage,
            title: None,
            draft: String::new(),
            images: attachments::Attachments::default(),
            history_pos: None,
            stash: String::new(),
            seen_items: 0,
            unread: false,
            pinned: false,
        });
        self.active = self.tabs.len() - 1;
    }

    /// Open a new editor tab (or focus an existing one already showing `path`).
    /// Opens a file requested by a shell's `OSC 7777;acrux-edit;<path>` in the visual editor.
    pub(crate) fn open_from_acrux_edit(&mut self, cwd: &str, shell: terminal::Shell, raw: &str) {
        // Only local shells ask, so the file is this computer's whatever tab is focused.
        let (_, line) = files::split_location(raw);
        let path_part = files::split_location(raw).0;
        let resolved = terminal::resolve_acrux_edit_path(cwd, shell, path_part);
        if self.demo.is_none() && !resolved.is_file() {
            self.set_toast(format!("acrux-edit: {} doesn't exist", resolved.display()));
            return;
        }
        if self.open_editor_in(None, Some(resolved), line.map(|n| n as usize), false) {
            self.set_editor_mode(Some(editor::EditorMode::Visual));
        }
    }

    pub fn open_editor(&mut self, path: Option<std::path::PathBuf>, line: Option<usize>) {
        if let Some(place) = self.place() {
            self.open_editor_at(place, path, line);
        }
    }

    fn open_editor_at(&mut self, place: Option<Place>, path: Option<std::path::PathBuf>, line: Option<usize>) {
        let mode = path.is_some().then_some(editor::EditorMode::Visual);
        if self.open_editor_in(place, path, line, false) {
            self.set_editor_mode(mode);
        }
    }

    /// Opens `path` in an editor tab, rendered when it is Markdown (its source otherwise).
    pub fn open_preview(&mut self, path: std::path::PathBuf) {
        if let Some(place) = self.place() {
            self.open_preview_at(place, path);
        }
    }

    fn open_preview_at(&mut self, place: Option<Place>, path: std::path::PathBuf) {
        let rendered = path.to_str().is_some_and(editor::is_previewable);
        if self.open_editor_in(place, Some(path), None, false) && rendered {
            self.set_editor_mode(Some(editor::EditorMode::Preview));
        }
    }

    /// Shows the focused editor tab's file in `mode`, also when the tab was already open.
    fn set_editor_mode(&mut self, mode: Option<editor::EditorMode>) {
        if let Some(mode) = mode
            && let Some(pane) = self.focused_mut().and_then(Tab::editor_mut).map(|ed| ed.active_mut())
            && pane.mode != mode
            // A running terminal editor may hold unsaved changes.
            && pane.mode != editor::EditorMode::Terminal
            && !pane.unreadable
        {
            pane.switch_text_mode(mode);
        }
    }

    /// Like [`Self::open_editor`]; `hex` opens a hex tab (`/hex`), where `line` is a byte offset.
    pub fn open_editor_as(&mut self, path: Option<std::path::PathBuf>, line: Option<usize>, hex: bool) {
        let Some(place) = self.place() else { return };
        self.open_editor_in(place, path, line, hex);
    }

    fn open_editor_in(&mut self, place: Option<Place>, path: Option<std::path::PathBuf>, line: Option<usize>, hex: bool) -> bool {
        if let Some(target) = &path {
            let Some(target_str) = target.to_str() else {
                self.set_toast(editor::INVALID_PATH);
                return false;
            };
            let url = place.as_ref().map(|(link, _)| link.url());
            if let Some(i) = self.tabs.iter().position(|t| {
                t.editor().is_some_and(|ed| {
                    ed.hex_tab == hex && ed.linked().map(|link| link.url()) == url && ed.open_path() == Some(target_str)
                })
            }) {
                self.active = i;
                if let Some(ln) = line
                    && let Some(ed) = self.tabs[i].editor_mut()
                {
                    if hex {
                        ed.active_mut().hex.goto(ln);
                    } else {
                        ed.active_mut().goto_line(ln);
                    }
                }
                return true;
            }
        }
        let mut ed = if hex {
            editor::EditorState::new_hex()
        } else if self.demo.is_some() && path.is_none() && place.is_none() {
            editor::EditorState::demo()
        } else {
            editor::EditorState::new()
        };
        let local = place.is_none();
        if let Some((link, base)) = place {
            ed.link(link, base);
        }
        if let Some(p) = &path {
            ed.open_file(p, line);
            // Recent files are opened from this computer's disk.
            if local && let Some(path) = p.to_str() {
                self.record_recent_file(path);
            }
        }
        let id = self.take_id();
        let tab = Tab {
            id,
            kind: TabKind::Editor(Box::new(ed)),
            title: None,
            draft: String::new(),
            images: attachments::Attachments::default(),
            history_pos: None,
            stash: String::new(),
            seen_items: 0,
            unread: false,
            pinned: false,
        };
        let at = if self.tabs.is_empty() { 0 } else { (self.active + 1).min(self.tabs.len()) };
        self.tabs.insert(at, tab);
        self.active = at;
        self.focus_composer = false;
        self.save_tabs();
        true
    }

    fn open_editor_demo(&mut self) {
        let id = self.take_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Editor(Box::new(editor::EditorState::demo())),
            title: None,
            draft: String::new(),
            images: attachments::Attachments::default(),
            history_pos: None,
            stash: String::new(),
            seen_items: 0,
            unread: false,
            pinned: false,
        });
    }

    /// Open a new local terminal tab next to the active tab, in `cwd` (or the active tab's folder).
    pub fn open_terminal(&mut self, cwd: Option<String>, shell: terminal::Shell) {
        let Some(place) = self.place() else { return };
        self.add_terminal(place, cwd, shell, None, None);
    }

    /// A program in a local terminal tab of its own, in the active tab's folder.
    pub(crate) fn open_terminal_running(&mut self, launch: apphost::Launch, title: &str) {
        let local = self.active_state().filter(|s| !s.remote_peer).map(|s| s.cwd.clone());
        self.add_terminal(None, local, terminal::Shell::Default, Some(launch), Some(title.to_owned()));
    }

    /// The linked computer the focused tab works on, and the folder there. `Some(None)`: this
    /// computer. `None`: a peer tab without a link, which must not fall back to this disk.
    pub(crate) fn place(&mut self) -> Option<Option<Place>> {
        if self.active_state().is_some_and(|s| s.remote_peer && self.tab_link(&s).is_none()) {
            self.set_toast("The linked computer is disconnected");
            return None;
        }
        let folder = self.focused().and_then(|tab| self.folder_of(tab));
        Some(folder.and_then(|(link, cwd)| link.map(|link| (link, cwd))))
    }

    /// The folder `tab` works in, and the linked computer it is on. `None` for a tab without one:
    /// Usage, an app, a local file in the editor, a peer tab without a link.
    fn folder_of(&self, tab: &Tab) -> Option<Folder> {
        Some(match &tab.kind {
            TabKind::Files(fm) => (fm.remote.clone(), fm.cwd.to_string_lossy().into_owned()),
            TabKind::Git(g) => (g.remote.clone(), g.cwd.to_string_lossy().into_owned()),
            TabKind::Terminal(term) => (term.remote.clone(), term.cwd().to_owned()),
            TabKind::Editor(ed) => {
                let remote = ed.active().remote.as_ref()?;
                (Some(remote.link.clone()), remote.base.clone())
            }
            TabKind::Agent(_) => {
                let state = tab.state()?;
                let link = if state.remote_peer { Some(self.tab_link(&state)?) } else { None };
                (link, state.cwd.clone())
            }
            TabKind::Usage | TabKind::App(_) => return None,
        })
    }

    /// The folder a new Git tab shows: the focused tab's, else that of the tab last looked at
    /// which had one, else the workspace used last. `None`: the linked computer is disconnected.
    pub(crate) fn git_folder(&mut self) -> Option<Folder> {
        self.place()?;
        let exists = |folder: &Folder| folder.0.is_some() || std::path::Path::new(&folder.1).is_dir();
        let last = self.last_folder_tab.and_then(|id| self.tabs.iter().find(|t| t.id == id));
        let open = [self.focused(), last, self.listed_tab()];
        let found = open.into_iter().flatten().filter_map(|tab| self.folder_of(tab)).find(exists);
        let recent = || self.config.recent_workspaces.iter().map(|dir| (None, dir.clone())).find(exists);
        let here = || std::env::current_dir().map_or_else(|_| ".".to_owned(), |dir| dir.to_string_lossy().into_owned());
        Some(found.or_else(recent).unwrap_or_else(|| (None, here())))
    }

    /// The Git tab that shows `folder`.
    pub(crate) fn git_tab_in(&self, (link, cwd): &Folder) -> Option<usize> {
        let url = link.as_ref().map(crate::orbit::remote::link::PeerLink::url);
        self.tabs.iter().position(|tab| {
            tab.git().is_some_and(|g| g.remote.as_ref().map(crate::orbit::remote::link::PeerLink::url) == url && g.cwd == std::path::Path::new(cwd))
        })
    }

    /// A typed or listed location as a path where the focused tab works. The other computer
    /// resolves its own relative paths.
    pub(crate) fn locate(&mut self, location: &str) -> std::path::PathBuf {
        if matches!(self.place(), Some(Some(_))) {
            return files::split_location(location).0.into();
        }
        let cwd = self.active_state().map(|s| s.cwd.clone()).unwrap_or_default();
        files::resolve(&cwd, location)
    }

    /// Opens a file of the linked computer in its default app there.
    pub(crate) fn open_on_peer(&mut self, path: &str) {
        let Some(Some((link, base))) = self.place() else { return };
        link.request(serde_json::json!({ "type": "file:open", "path": path, "cwd": base }));
        self.set_toast(format!("Opening it on {}", link.name));
    }

    /// A peer tab's link, under the saved peer's name (else the address).
    pub(crate) fn tab_link(&self, state: &AppState) -> Option<PeerLink> {
        let link = state.peer_link.as_ref()?;
        let saved = self.prefs.peers.iter().find(|peer| !peer.builtin && peer.url.trim() == link.url());
        let name = saved.map(|peer| peer.name.clone()).filter(|name| !name.is_empty());
        let ctx = self.ctx.clone();
        Some(link.for_tab(name.unwrap_or_else(|| link.name.clone()), Arc::new(move || pace::news(&ctx))))
    }

    /// Where the images of an agent tab's conversation are.
    pub(crate) fn image_source(&self, state: &AppState) -> images::Source {
        images::Source {
            link: if state.remote_peer { self.tab_link(state) } else { None },
            online: !state.remote_peer || state.peer_link.is_some(),
            able: !state.remote_peer || state.peer.images,
            turn_active: state.turn_active,
            demo: self.demo.is_some(),
            ..images::Source::local(state.cwd.clone())
        }
    }

    /// The agent tab whose sessions the sidebar lists: the focused one, or on a terminal,
    /// editor, files or app tab the one last looked at (else one of the agent New starts).
    pub(crate) fn listed_tab(&self) -> Option<&Tab> {
        let focused = self.focused()?;
        if focused.agent().is_some() {
            return Some(focused);
        }
        if matches!(focused.kind, TabKind::Usage) {
            return None;
        }
        let agent = self.terminal_agent();
        let local = |tab: &&Tab| tab.state().is_some_and(|s| !s.remote_peer && s.backend == agent);
        self.session_tabs()
            .find(|tab| Some(tab.id) == self.last_agent_tab && local(tab))
            .or_else(|| self.session_tabs().find(local))
    }

    /// The folder the focused tab works in, empty when it has none.
    pub(crate) fn focused_cwd(&self) -> String {
        let focused = self.focused();
        self.active_state()
            .map(|s| s.cwd.clone())
            .or_else(|| focused.and_then(Tab::terminal).filter(|t| t.remote.is_none()).map(|t| t.cwd().to_string()))
            .or_else(|| focused.and_then(Tab::files).filter(|f| f.remote.is_none()).map(|f| f.cwd.to_string_lossy().to_string()))
            .or_else(|| focused.and_then(Tab::git).filter(|g| g.remote.is_none()).map(|g| g.cwd.to_string_lossy().to_string()))
            .or_else(|| self.listed_tab().and_then(Tab::state).map(|s| s.cwd.clone()))
            .unwrap_or_default()
    }

    /// The agent whose TUI a terminal tab offers: the one last looked at (after a restart
    /// that opens elsewhere, the first agent tab's).
    pub(crate) fn terminal_agent(&self) -> BackendKind {
        self.last_agent
            .or_else(|| self.session_tabs().find_map(|t| t.state().map(|s| s.backend)))
            .unwrap_or(self.config.backend)
    }

    pub(crate) fn cycle_terminal(&mut self) {
        let agent = self.terminal_agent();
        let ctx = self.ctx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        if let Some(term) = self.focused_mut().and_then(Tab::terminal_mut) {
            term.cycle(agent, wake);
        }
    }

    pub(crate) fn open_terminal_editor(&mut self, path: &std::path::Path, line: Option<u32>) {
        if self.demo.is_some() {
            self.set_toast(format!("Open {} in terminal editor", path.display()));
            return;
        }
        let Some(place) = self.place() else {
            return;
        };
        if let Some((link, base)) = place {
            let file = path.to_string_lossy().into_owned();
            let title = Some(format!("{} · Edit · {}", link.name, editor::highlight::leaf_name(&file)));
            let term = terminal::TerminalState::linked_editor(base, link, file, &self.prefs.editor);
            self.push_terminal_tab(term, title);
            return;
        }
        if !path.is_file() {
            self.set_toast(format!("{} doesn't exist any more", path.display()));
            return;
        }
        match terminal::editor::launch(&self.prefs.editor, path, line) {
            Ok(launch) => {
                let cwd = launch.cwd.as_ref().map(|dir| dir.to_string_lossy().into_owned());
                let title = path.file_name().map(|name| format!("Edit · {}", name.to_string_lossy()));
                self.add_terminal(None, cwd, terminal::Shell::Default, Some(launch), title);
            }
            Err(error) => self.set_toast(error),
        }
    }

    fn push_terminal_tab(&mut self, term: terminal::TerminalState, title: Option<String>) {
        let id = self.take_id();
        let tab = Tab {
            id,
            kind: TabKind::Terminal(Box::new(term)),
            title,
            draft: String::new(),
            images: attachments::Attachments::default(),
            history_pos: None,
            stash: String::new(),
            seen_items: 0,
            unread: false,
            pinned: false,
        };
        let at = if self.tabs.is_empty() { 0 } else { (self.active + 1).min(self.tabs.len()) };
        self.tabs.insert(at, tab);
        self.active = at;
        self.focus_composer = false;
        self.save_tabs();
    }

    fn add_terminal(
        &mut self,
        place: Option<Place>,
        cwd: Option<String>,
        shell: terminal::Shell,
        editor: Option<apphost::Launch>,
        title: Option<String>,
    ) {
        let demo = self.demo.is_some();
        let (link, base) = place.map_or((None, None), |(link, base)| (Some(link), Some(base)));
        let dir = cwd
            .filter(|d| !d.is_empty() && (demo || link.is_some() || std::path::Path::new(d).is_dir()))
            .or(base)
            .or_else(|| self.active_state().map(|s| s.cwd.clone()))
            .or_else(|| self.focused().and_then(Tab::terminal).map(|t| t.cwd().to_owned()))
            .or_else(|| self.focused().and_then(Tab::files).map(|f| f.cwd.to_string_lossy().into_owned()))
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|_| ".".to_owned())
            });
        let term = if let Some(link) = link {
            terminal::TerminalState::linked(dir, link)
        } else if demo {
            let mut t = terminal::TerminalState::demo();
            t.cwd = dir;
            t
        } else {
            let wake_ctx = self.ctx.clone();
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake_ctx.request_repaint());
            terminal::TerminalState::start(dir, shell, editor, wake)
        };
        self.push_terminal_tab(term, title);
    }

    fn open_terminal_demo(&mut self) {
        let id = self.take_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Terminal(Box::new(terminal::TerminalState::demo())),
            title: None,
            draft: String::new(),
            images: attachments::Attachments::default(),
            history_pos: None,
            stash: String::new(),
            seen_items: 0,
            unread: false,
            pinned: false,
        });
    }

    /// Open a new file manager tab next to the active tab, starting in `dir` (or the active tab's folder).
    pub fn open_files(&mut self, dir: Option<std::path::PathBuf>) {
        let Some(place) = self.place() else { return };
        self.open_files_in(place, dir);
    }

    fn open_files_in(&mut self, place: Option<Place>, dir: Option<std::path::PathBuf>) {
        if let Some((link, base)) = place {
            let target = dir.map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default();
            let fm = file_manager::FileManagerState::linked(link, &base, &target);
            let at = if self.tabs.is_empty() { 0 } else { (self.active + 1).min(self.tabs.len()) };
            let id = self.take_id();
            self.tabs.insert(at, Self::blank_tab(id, TabKind::Files(Box::new(fm))));
            self.active = at;
            self.focus_composer = false;
            self.save_tabs();
            return;
        }
        let start = dir
            .filter(|p| p.is_dir())
            .or_else(|| self.active_state().map(|s| std::path::PathBuf::from(&s.cwd)).filter(|p| p.is_dir()))
            .or_else(|| self.focused().and_then(Tab::terminal).map(|t| std::path::PathBuf::from(t.cwd())).filter(|p| p.is_dir()))
            .or_else(|| self.focused().and_then(Tab::files).map(|f| f.cwd.clone()));
        let fm = if self.demo.is_some() {
            file_manager::FileManagerState::demo()
        } else {
            file_manager::FileManagerState::new(start)
        };
        let id = self.take_id();
        let tab = Tab {
            id,
            kind: TabKind::Files(Box::new(fm)),
            title: None,
            draft: String::new(),
            images: attachments::Attachments::default(),
            history_pos: None,
            stash: String::new(),
            seen_items: 0,
            unread: false,
            pinned: false,
        };
        let at = if self.tabs.is_empty() { 0 } else { (self.active + 1).min(self.tabs.len()) };
        self.tabs.insert(at, tab);
        self.active = at;
        self.focus_composer = false;
        self.save_tabs();
    }

    fn open_files_demo(&mut self) {
        let id = self.take_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Files(Box::new(file_manager::FileManagerState::demo())),
            title: None,
            draft: String::new(),
            images: attachments::Attachments::default(),
            history_pos: None,
            stash: String::new(),
            seen_items: 0,
            unread: false,
            pinned: false,
        });
    }

    /// Opens a Git tab for the folder being worked in (`git_folder`).
    pub fn open_git(&mut self) {
        if let Some(folder) = self.git_folder() {
            self.open_git_in(folder);
        }
    }

    fn open_git_in(&mut self, (link, cwd): Folder) {
        let state = match link {
            Some(link) => git::GitState::linked(link, &cwd),
            None if self.demo.is_some() => git::GitState::demo("git"),
            None => git::GitState::new(cwd.into()),
        };
        let at = if self.tabs.is_empty() { 0 } else { (self.active + 1).min(self.tabs.len()) };
        let id = self.take_id();
        self.tabs.insert(at, Self::blank_tab(id, TabKind::Git(Box::new(state))));
        self.active = at;
        self.focus_composer = false;
        self.save_tabs();
    }

    pub fn open_commit_diff(&mut self, diff: git::CommitDiffReady) {
        let ed = editor::EditorState::for_commit_diff(
            &diff.full_path,
            diff.old_label,
            diff.new_label,
            diff.old_content,
            diff.new_content,
        );
        let at = if self.tabs.is_empty() { 0 } else { (self.active + 1).min(self.tabs.len()) };
        let id = self.take_id();
        self.tabs.insert(at, Self::blank_tab(id, TabKind::Editor(Box::new(ed))));
        self.active = at;
        self.focus_composer = false;
        self.save_tabs();
    }

    /// A tab of another app, next to the active tab: a command it starts (in the active tab's
    /// folder unless it names one), or an open window it takes over.
    pub fn open_app(&mut self, source: app_tab::Source) {
        let app = match source {
            app_tab::Source::Launch(mut launch) => {
                if launch.cwd.is_none() {
                    launch.cwd = self.active_state().filter(|s| !s.remote_peer).map(|s| std::path::PathBuf::from(&s.cwd)).filter(|d| d.is_dir());
                }
                let line = launch.line();
                self.prefs.recent_apps.retain(|l| *l != line);
                self.prefs.recent_apps.insert(0, line);
                self.prefs.recent_apps.truncate(8);
                app_tab::AppTab::launch(launch)
            }
            app_tab::Source::Window { id, title, program } => {
                app_tab::AppTab::attach(&apphost::WindowInfo { id, title, pid: 0, program })
            }
        };
        let app = if self.demo.is_some() { app_tab::AppTab::demo() } else { app };
        let at = if self.tabs.is_empty() { 0 } else { (self.active + 1).min(self.tabs.len()) };
        let id = self.take_id();
        self.tabs.insert(at, Self::blank_tab(id, TabKind::App(Box::new(app))));
        self.active = at;
        self.focus_composer = false;
        self.save_tabs();
    }

    /// Appends a tab of `kind` (restoring and demos).
    fn push_tab(&mut self, kind: TabKind) {
        let id = self.take_id();
        self.tabs.push(Self::blank_tab(id, kind));
    }

    fn blank_tab(id: u64, kind: TabKind) -> Tab {
        Tab {
            id,
            kind,
            title: None,
            draft: String::new(),
            images: attachments::Attachments::default(),
            history_pos: None,
            stash: String::new(),
            seen_items: 0,
            unread: false,
            pinned: false,
        }
    }

    /// Records a recently opened file (newest first, up to 10 entries) for the file manager toolbar.
    pub fn record_recent_file(&mut self, path: &str) {
        if path.is_empty() {
            return;
        }
        self.prefs.recent_files.retain(|p| p != path);
        self.prefs.recent_files.insert(0, path.to_owned());
        self.prefs.recent_files.truncate(10);
        if self.demo.is_none() {
            self.prefs.save();
        }
    }

    /// Runs what a file listing asks for. `docked`: the file sidebar, whose files are always this
    /// computer's; a Files tab works on the computer it lists.
    pub(crate) fn file_action(&mut self, action: file_manager::FileAction, docked: bool) {
        use file_manager::FileAction;
        let remote = !docked && self.focused().and_then(Tab::files).is_some_and(|fm| fm.remote.is_some());
        let Some(place) = (if docked { Some(None) } else { self.place() }) else { return };
        match action {
            FileAction::OpenEditor(path) => self.open_editor_at(place, Some(path), None),
            FileAction::OpenPreview(path) => self.open_preview_at(place, path),
            FileAction::OpenExternal(path) if remote => self.open_on_peer(&path.to_string_lossy()),
            FileAction::OpenExternal(path) => {
                let p = path.to_string_lossy().into_owned();
                self.record_recent_file(&p);
                if self.demo.is_some() {
                    self.set_toast(format!("Opened {p} in default app"));
                } else if let Err(err) = files::open("", &p) {
                    self.set_toast(err);
                }
            }
            FileAction::OpenTerminal(dir) => {
                self.add_terminal(place, Some(dir.to_string_lossy().into_owned()), terminal::Shell::Default, None, None);
                if let Some(term) = self.focused_mut().and_then(Tab::terminal_mut) {
                    term.focus_requested = true;
                }
            }
            FileAction::LinkToChat(path) => self.link_file_to_chat(&path, docked),
            FileAction::Pin(_) if remote => self.set_toast("The inspector shows this computer's files"),
            FileAction::Pin(path) => inspector::pin(self, &path.to_string_lossy()),
            FileAction::Toast(msg) => self.set_toast(msg),
        }
    }

    /// Links a file to the nearest conversation on its computer: the focused tab's, the one last
    /// looked at, else the first. `docked`: the file is the file sidebar's.
    pub fn link_file_to_chat(&mut self, path: &str, docked: bool) {
        // The conversation has to be on the computer the file is on.
        let url = self.focused().filter(|_| !docked).and_then(Tab::files).and_then(|fm| fm.remote.as_ref()).map(|link| link.url().to_owned());
        let fits = |t: &Tab| t.state().is_some_and(|s| url.as_deref() == s.remote_peer.then_some(s.peer_url.as_str()));
        let nearest = [self.focused().map(|t| t.id), self.last_agent_tab];
        let found = nearest.into_iter().flatten().find_map(|id| self.tabs.iter().position(|t| t.id == id && fits(t)));
        let Some(index) = found.or_else(|| self.tabs.iter().position(fits)) else {
            self.set_toast("Open an agent tab on that computer first to link files");
            return;
        };
        self.link_to_tab(index, path);
    }

    /// Appends a `File: "<path>"` reference to agent tab `agent_idx`'s draft and switches to it.
    fn link_to_tab(&mut self, agent_idx: usize, path: &str) {
        let reference = format!("File: {}", serde_json::Value::String(path.to_owned()));
        let draft = &mut self.tabs[agent_idx].draft;
        if !draft.lines().any(|line| line == reference) {
            if !draft.is_empty() && !draft.ends_with('\n') {
                draft.push('\n');
            }
            draft.push_str(&reference);
            draft.push('\n');
        }
        self.select(agent_idx);
        self.set_toast("Linked file to chat");
    }

    /// New agent tab next to the active one: same engine and folder unless given.
    pub(crate) fn recover_sync(&mut self, cwd: String, prompt: String, link: Option<crate::orbit::remote::link::PeerLink>) {
        self.open_prompt_tab(self.terminal_agent(), cwd, prompt, link);
    }

    fn open_prompt_tab(&mut self, backend: BackendKind, cwd: String, prompt: String, link: Option<PeerLink>) {
        let peer = link.map(|link| {
            let (token, fingerprint) = link.credentials();
            core::StartupPeer {
                prompt: Some(prompt.clone()),
                url: link.url().to_owned(),
                credentials: Some(core::PeerCredentials {
                    token: token.to_owned(),
                    workspace: cwd.clone(),
                    fingerprint: fingerprint.map(str::to_owned),
                }),
            }
        });
        let spec = TabSpec { backend, cwd, resume: ResumeMode::Fresh, demo: self.demo.clone() };
        let startup = core::TabStartup { queued: if peer.is_none() { vec![prompt] } else { vec![] }, peer, ..Default::default() };
        let index = self.open_agent_tab(spec, None, None, startup);
        self.select(index);
        self.overlay = Overlay::None;
        self.focus_composer = true;
        self.save_tabs();
    }

    pub fn new_tab(&mut self, backend: Option<BackendKind>) {
        let (b, cwd) = match self.active_state() {
            Some(s) => (s.backend, s.cwd.clone()),
            // No agent here: the one whose colours and sessions the sidebar shows.
            None => (
                self.terminal_agent(),
                self.listed_tab()
                    .and_then(Tab::state)
                    .map(|s| s.cwd.clone())
                    .or_else(|| std::env::current_dir().ok().map(|p| p.to_string_lossy().to_string()))
                    .unwrap_or_default(),
            ),
        };
        let idx = self.open_agent(backend.unwrap_or(b), cwd, ResumeMode::Fresh, self.demo.clone(), None);
        let tab = self.tabs.remove(idx);
        let at = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(at, tab);
        self.active = at;
        self.save_tabs();
    }

    /// Whether the focused tab holds an idle, connected Agy ACP process that would otherwise be
    /// shut down on switch — so we can reuse it via `session/new` or `session/load` instead of
    /// spawning a fresh `agy acp --stdio` process.
    fn can_reuse_idle_agy(tab: &Tab, demo: bool) -> bool {
        if demo || !tab.draft_is_empty() {
            return false;
        }
        tab.state().is_some_and(|s| {
            !s.remote_peer
                && s.backend == BackendKind::Agy
                && s.connection == crate::orbit::state::ConnectionState::Connected
                && !s.is_working()
                && s.pending_permission.is_none()
                && s.queued_prompts.is_empty()
                && s.remote_url.is_none()
        })
    }

    /// Like the mobile drawer, New changes the conversation shown in the current view.
    pub fn new_session(&mut self) {
        if self.active_state().is_some_and(|s| s.remote_peer) {
            self.send(Cmd::NewPeerSession);
        } else if let Some(state) = self.active_state() {
            let mode = self.config.startup_mode_for(state.backend)
                .unwrap_or_else(|| state.current_mode.clone());
            let index = self.focused_index();
            if self.tabs.get(index).is_some_and(|tab| Self::can_reuse_idle_agy(tab, self.demo.is_some())) {
                let tab = &mut self.tabs[index];
                tab.title = None;
                tab.seen_items = 0;
                tab.unread = false;
                tab.send(Cmd::NewSession {
                    cwd: state.cwd.clone(),
                    model: state.current_model.clone(),
                    mode,
                });
                self.overlay = Overlay::None;
                self.focus_composer = true;
                return;
            }
            let spec = TabSpec {
                backend: state.backend,
                cwd: state.cwd.clone(),
                resume: ResumeMode::Fresh,
                demo: self.demo.as_ref().map(|_| "empty".to_owned()),
            };
            let settings = (state.current_model.clone(), mode);
            self.open_agent_tab(spec, None, Some(settings), core::TabStartup::default());
            let tab = self.tabs.pop().expect("new session tab");
            self.show_session(tab);
        } else {
            self.new_tab(None);
        }
        self.focus_composer = true;
    }

    /// Select a session using its agent, as Orbit's drawer does.
    pub fn open_session(&mut self, session: &crate::orbit::acp::SessionSummary) {
        self.open_session_at(session, SessionTarget::Current);
    }

    fn open_session_in_tab(&mut self, session: &crate::orbit::acp::SessionSummary, background: bool) {
        let target = if background { SessionTarget::Background } else { SessionTarget::Foreground };
        self.open_session_at(session, target);
    }

    fn open_session_at(&mut self, session: &crate::orbit::acp::SessionSummary, target: SessionTarget) {
        let focused = self.active_state();
        if focused.as_ref().is_some_and(|s| s.remote_peer) {
            if target != SessionTarget::Current {
                return;
            }
            self.send(Cmd::Pick(crate::orbit::state::PickerKind::Session, crate::orbit::state::PickerOption {
                id: session.key(),
                label: session.title.clone(),
                description: session.cwd.clone(),
                active: false,
                restricted: false,
            }));
            return;
        }
        let existing = self.session_tabs().find(|tab| tab.state().is_some_and(|s| {
            !s.remote_peer && session.matches(s.backend, s.selected_session_id())
        })).map(|tab| tab.id);
        if let Some(id) = existing {
            if target == SessionTarget::Current {
                self.select_session_tab(id);
            } else if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
                if target == SessionTarget::Foreground {
                    self.select(index);
                }
            } else if let Some(index) = self.parked_sessions.iter().position(|tab| tab.id == id) {
                let tab = self.parked_sessions.remove(index);
                self.insert_session_tab(tab, target);
            }
            return;
        }
        if self.demo.is_none() && focused.as_ref().is_some_and(|s| !s.remote_peer && !s.agent_registry.is_installed(session.backend)) {
            self.set_toast(format!("{} is unavailable", session.backend.label()));
            return;
        }
        // Two agents on one conversation would overwrite each other.
        if windows::show_elsewhere(self, session) {
            return;
        }
        if target == SessionTarget::Foreground && self.prefs.tabs_as_windows && self.demo.is_none() {
            windows::open_session(self, session);
            return;
        }
        let cwd = if std::path::Path::new(&session.cwd).is_dir() || self.demo.is_some() {
            session.cwd.clone()
        } else {
            focused.map(|s| s.cwd.clone()).unwrap_or_default()
        };
        let index = self.focused_index();
        if target == SessionTarget::Current && session.backend == BackendKind::Agy
            && self.tabs.get(index).is_some_and(|tab| Self::can_reuse_idle_agy(tab, self.demo.is_some()))
        {
            let tab = &mut self.tabs[index];
            tab.title = None;
            tab.seen_items = 0;
            tab.unread = false;
            tab.send(Cmd::LoadSession { session: session.clone(), cwd });
            self.overlay = Overlay::None;
            self.focus_composer = true;
            return;
        }
        let focus_composer = self.focus_composer;
        self.open_agent(session.backend, cwd, ResumeMode::ResumeId(session.id.clone()), self.demo.clone(), None);
        let tab = self.tabs.pop().expect("resumed session tab");
        if target == SessionTarget::Current {
            self.show_session(tab);
        } else {
            self.focus_composer = focus_composer;
            self.insert_session_tab(tab, target);
        }
    }

    fn insert_session_tab(&mut self, tab: Tab, target: SessionTarget) {
        let index = (self.focused_index() + 1).min(self.tabs.len());
        self.tabs.insert(index, tab);
        if target == SessionTarget::Foreground {
            self.select(index);
        } else {
            if index <= self.active {
                self.active += 1;
            }
            self.save_tabs();
        }
    }

    /// Agent conversations can keep running after another session takes their view.
    fn show_session(&mut self, mut tab: Tab) {
        let index = self.focused_index();
        if let Some(current) = self.tabs.get_mut(index).filter(|tab| tab.agent().is_some()) {
            std::mem::swap(&mut tab.pinned, &mut current.pinned);
            let previous = std::mem::replace(current, tab);
            if self.split == Some(previous.id) {
                self.split = None;
            }
            if previous.state().is_some_and(|s| {
                s.is_working() || s.pending_permission.is_some() || !s.queued_prompts.is_empty()
                || s.remote_url.is_some() || s.connection == crate::orbit::state::ConnectionState::Connecting
            }) || !previous.draft_is_empty() {
                self.parked_sessions.push(previous);
            } else {
                previous.shutdown(&self.ctx);
            }
            self.select(index);
        } else {
            self.tabs.push(tab);
            self.select(self.tabs.len() - 1);
        }
        self.overlay = Overlay::None;
    }

    pub(crate) fn session_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().chain(&self.parked_sessions)
    }

    pub(crate) fn select_session_tab(&mut self, id: u64) -> bool {
        if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
            self.select(index);
        } else if let Some(index) = self.parked_sessions.iter().position(|tab| tab.id == id) {
            let tab = self.parked_sessions.remove(index);
            self.show_session(tab);
        } else {
            return false;
        }
        true
    }

    /// Duplicate: same engine, folder and session (resumed in the new tab).
    pub fn duplicate_tab(&mut self, index: usize) {
        let Some(s) = self.tabs.get(index).and_then(Tab::state) else { return };
        let resume = s.session_id.clone().map(ResumeMode::ResumeId).unwrap_or(ResumeMode::Fresh);
        let idx = self.open_agent(s.backend, s.cwd.clone(), resume, self.demo.clone(), None);
        let tab = self.tabs.remove(idx);
        self.tabs.insert(index + 1, tab);
        self.active = index + 1;
        self.save_tabs();
    }

    /// Check the entire selection before removing any tabs.
    pub(crate) fn block_close(&mut self, selected: impl Fn(usize, &Tab) -> bool) -> bool {
        let reason = self.tabs.iter().enumerate()
            .filter(|(i, tab)| selected(*i, tab))
            .filter_map(|(_, tab)| tab.editor())
            .find_map(editor::EditorState::close_blocker);
        if let Some(reason) = reason {
            self.set_toast(reason);
            return true;
        }
        false
    }

    pub fn close_tab(&mut self, index: usize) {
        if self.block_close(|i, _| i == index) {
            return;
        }
        if index >= self.tabs.len() {
            return;
        }
        // With windows for tabs, a window goes with its tab.
        if self.prefs.tabs_as_windows && self.tabs.len() == 1 && self.parked_sessions.is_empty() && self.demo.is_none() {
            windows::close_empty(self);
            return;
        }
        self.drop_tab(index);
    }

    /// Closes a tab without asking.
    fn drop_tab(&mut self, index: usize) {
        let tab = self.tabs.remove(index);
        tab.shutdown(&self.ctx);
        if self.split == Some(tab.id) {
            self.split = None;
        }
        if self.tabs.is_empty() {
            self.new_default_tab();
        }
        if self.active > index || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.pane = 0;
        self.save_tabs();
    }

    pub fn close_others(&mut self, keep: usize) {
        if self.block_close(|i, tab| i != keep && !tab.pinned) {
            return;
        }
        let keep_id = self.tabs[keep].id;
        for tab in &self.tabs {
            if tab.id != keep_id && !tab.pinned {
                tab.shutdown(&self.ctx);
            }
        }
        self.tabs.retain(|t| t.id == keep_id || t.pinned);
        self.active = self.tabs.iter().position(|t| t.id == keep_id).unwrap_or(0);
        self.split = None;
        self.save_tabs();
    }

    pub fn close_to_right(&mut self, index: usize) {
        if self.block_close(|i, tab| i > index && !tab.pinned) {
            return;
        }
        // Pinned tabs survive; they are all at the front anyway.
        let mut position = 0;
        self.tabs.retain(|tab| {
            let keep = position <= index || tab.pinned;
            position += 1;
            if !keep {
                tab.shutdown(&self.ctx);
            }
            keep
        });
        if self.split.is_some_and(|id| !self.tabs.iter().any(|t| t.id == id)) {
            self.split = None;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        self.save_tabs();
    }

    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let active_id = self.tabs[self.active].id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = self.tabs.iter().position(|t| t.id == active_id).unwrap_or(0);
        self.save_tabs();
    }

    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.read_conversation = false;
            self.active = index;
            self.pane = 0;
            if self.split == Some(self.tabs[index].id) {
                self.split = None;
            }
            if let Some(term) = self.tabs[index].terminal_mut() {
                term.focus_requested = true;
                self.focus_composer = false;
            } else {
                self.focus_composer = self.tabs[index].files().is_none() && self.tabs[index].editor().is_none();
            }
            self.save_tabs();
        }
    }

    /// Split view: show the next tab on the right, or close the split.
    pub fn toggle_split(&mut self) {
        if self.split.take().is_some() {
            self.pane = 0;
            return;
        }
        if self.tabs.len() < 2 {
            self.new_tab(None);
            let right = self.tabs[self.active].id;
            self.active -= 1;
            self.split = Some(right);
        } else {
            let next = (self.active + 1) % self.tabs.len();
            self.split = Some(self.tabs[next].id);
        }
    }

    pub fn split_index(&self) -> Option<usize> {
        self.split.and_then(|id| self.tabs.iter().position(|t| t.id == id))
    }

    /// The tab that has keyboard focus (left/active or the right split pane).
    pub fn focused_index(&self) -> usize {
        if self.pane == 1 {
            self.split_index().unwrap_or(self.active)
        } else {
            self.active
        }
    }

    pub fn focused(&self) -> Option<&Tab> {
        self.tabs.get(self.focused_index())
    }

    pub fn focused_mut(&mut self) -> Option<&mut Tab> {
        let i = self.focused_index();
        self.tabs.get_mut(i)
    }

    pub fn active_state(&self) -> Option<Arc<AppState>> {
        self.focused().and_then(Tab::state)
    }

    pub fn send(&self, cmd: Cmd) {
        if let Some(t) = self.focused() {
            t.send(cmd);
        }
    }

    /// Pins or unpins tab `index`; returns where it went.
    pub fn toggle_pin(&mut self, index: usize) -> usize {
        let Some(tab) = self.tabs.get_mut(index) else { return index };
        tab.pinned = !tab.pinned;
        let id = tab.id;
        self.save_tabs();
        self.tabs.iter().position(|t| t.id == id).unwrap_or(index)
    }

    /// Pinned tabs go first, keeping their order and the active tab.
    fn order_pinned(&mut self) {
        let Some(active) = self.tabs.get(self.active).map(|t| t.id) else { return };
        self.tabs.sort_by_key(|t| !t.pinned);
        self.active = self.tabs.iter().position(|t| t.id == active).unwrap_or(0);
    }

    pub fn save_tabs(&mut self) {
        self.order_pinned();
        if self.demo.is_some() {
            return;
        }
        self.prefs.tabs = self.tabs.iter().filter(|t| Self::kept(t)).map(|t| self.saved_tab(t)).collect();
        self.prefs.parked_sessions = self.parked_sessions.iter()
            .filter_map(|tab| tab.state().filter(|s| !s.should_quit).map(|s| Self::save_agent_tab(tab, &s, self.prefs.restarting)))
            .collect();
        self.prefs.active = self.tabs.iter().take(self.active).filter(|t| Self::kept(t)).count();
        self.prefs.save();
    }

    /// Whether the tab can be opened again from what is saved of it.
    fn kept(t: &Tab) -> bool {
        // Taken-over windows can't come back after a restart, so they aren't saved.
        t.app().is_none_or(|app| app.command_line().is_some())
            && t.terminal().is_none_or(|term| term.editor.is_none() && term.remote.is_none())
            // A restored tab would read the other computer's paths from this disk.
            && t.files().is_none_or(|fm| fm.remote.is_none())
            && t.editor().is_none_or(|ed| ed.linked().is_none())
    }

    fn saved_tab(&self, t: &Tab) -> SavedTab {
        let saved = match &t.kind {
            TabKind::Usage => SavedTab { kind: "usage".into(), title: t.title.clone(), ..Default::default() },
            TabKind::Editor(ed) => SavedTab {
                kind: if ed.hex_tab { "hex" } else { "editor" }.into(),
                path: ed.open_path().map(str::to_owned),
                title: t.title.clone(),
                ..Default::default()
            },
            TabKind::Terminal(term) => SavedTab {
                kind: "terminal".into(),
                backend: term.shell.id().to_owned(),
                cwd: term.cwd().to_owned(),
                title: t.title.clone(),
                ..Default::default()
            },
            TabKind::Files(fm) => SavedTab {
                kind: "files".into(),
                cwd: fm.cwd.to_string_lossy().into_owned(),
                title: t.title.clone(),
                ..Default::default()
            },
            TabKind::Git(g) => SavedTab {
                kind: "git".into(),
                cwd: g.cwd.to_string_lossy().into_owned(),
                title: t.title.clone(),
                ..Default::default()
            },
            TabKind::App(app) => SavedTab {
                kind: "app".into(),
                path: app.command_line(),
                cwd: app.cwd().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
                title: t.title.clone(),
                ..Default::default()
            },
            TabKind::Agent(h) => Self::save_agent_tab(t, &h.state(), self.prefs.restarting),
        };
        SavedTab { pinned: t.pinned, ..saved }
    }

    fn save_agent_tab(tab: &Tab, state: &AppState, restarting: bool) -> SavedTab {
        let session_id = state.selected_session_id()
            .filter(|id| !crate::orbit::session_journal::is_placeholder_id(id))
            .map(str::to_owned);
        SavedTab {
            kind: "agent".into(),
            backend: state.backend.short_label().to_ascii_lowercase(),
            cwd: state.cwd.clone(),
            queued: if session_id.is_none() {
                state.queued_prompts.iter().map(|q| q.text.clone()).collect()
            } else {
                Vec::new()
            },
            session_id,
            title: tab.title.clone(),
            draft: tab.draft_message(),
            stash: tab.stash.clone(),
            peer_url: state.remote_peer.then(|| state.peer_url.clone()).filter(|url| !url.is_empty()),
            interrupted: state.is_working()
                || matches!(state.restored_work, core::RestoredWork::Continue(..) | core::RestoredWork::Interrupted),
            waiting_for_input: state.paused || state.pending_permission.is_some()
                || !state.permission_queue.is_empty() || matches!(state.restored_work, core::RestoredWork::Waiting),
            cut_off: restarting && state.is_working(),
            ..Default::default()
        }
    }

    pub fn set_toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), self.now));
    }

    /// Active mode-guide adjustment policy: live session override if set, else the saved default.
    pub fn guide_fit(&self) -> fx::GuideFit {
        self.guide_fit_override.unwrap_or(self.prefs.guide_fit)
    }

    /// Flips between [`fx::GuideFit::Morph`] and [`fx::GuideFit::Shrink`] for this session without
    /// changing the saved Settings default.
    pub fn toggle_guide_fit(&mut self) -> fx::GuideFit {
        let next = self.guide_fit().toggled();
        self.guide_fit_override = Some(next);
        mode::set_guide_fit(&self.ctx, next);
        next
    }

    /// Triggers an immediate forced usage/limits refresh (bypassing the 5-minute external throttle).
    pub fn refresh_usage(&mut self) {
        if self.active_state().is_some_and(|s| s.remote_peer) {
            self.send(Cmd::RefreshPeerUsage);
        } else {
            let _ = self.globals.usage_cmd.send(crate::orbit::usage::UsageCommand::Refresh { force: true });
        }
        self.set_toast("Refreshing usage…");
    }

    /// Installs Acrux's active font set (portable built-in, OS system font, or PC-only set).
    pub fn install_fonts(&mut self, ctx: &egui::Context) {
        let mode = self.prefs.font_mode();
        let sys = (mode == font_sets::FontMode::System).then(system::font).flatten();
        let report = font_sets::load_mode(mode, self.prefs.current_font_set(), sys);
        if !report.missing.is_empty() {
            self.set_toast(format!("Font fallback ({})", report.missing.join(", ")));
        }
        style::install_fonts_custom(ctx, report.loaded);
    }

    /// Reload every role, even when only a text or semantic colour changed.
    pub(crate) fn reload_theme(&mut self) {
        self.theme = if let Some(custom) = self.active_custom_theme().cloned() {
            self.config.theme_mode = custom.base;
            custom.theme()
        } else {
            Theme::load(self.config.theme_mode)
        };
        self.tokens_cache = None;
    }

    /// Select a stock theme; Custom is a palette base for user themes, not a stock choice.
    pub fn set_theme(&mut self, mode: ThemeMode) {
        if mode == ThemeMode::Custom {
            self.create_custom_theme("New theme");
        } else {
            self.select_stock_theme(mode);
        }
    }

    /// Whether the colours follow the active agent right now (the theme allows it and the
    /// user hasn't turned it off).
    pub fn agent_colors(&self) -> bool {
        self.prefs.per_agent_colors && self.theme.mode.agent_colors()
    }

    /// Per-frame bookkeeping, run first in every frame (from the sky pass): time, busy ease,
    /// sky clock, linked-mode hue, tokens, visuals, background toasts, closed tabs, unread.
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        fonts::watch(ctx);
        if !self.fonts_installed {
            self.install_fonts(ctx);
            install_copy_on_select(ctx);
            crate::terminal_log::set_enabled(self.prefs.terminal_log);
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("acrux.copy_on_select"), self.prefs.copy_on_select));
            self.fonts_installed = true;
        }
        let effects = self.prefs.effects();
        fx::Fx::install(ctx, effects, None);
        let base_zoom = *self.base_zoom.get_or_insert_with(|| ctx.zoom_factor());
        if self.applied_scale != Some(self.prefs.look.ui_scale) {
            ctx.set_zoom_factor(base_zoom * self.prefs.look.ui_scale.factor());
            self.applied_scale = Some(self.prefs.look.ui_scale);
        }
        mode::set_guide_fit(ctx, self.guide_fit());
        let now = ctx.input(|i| i.time);
        let dt = self.last_time.map(|t| (now - t).clamp(0.0, 0.1)).unwrap_or(0.0);
        self.last_time = Some(now);
        self.now = now;
        self.poll_background_editors();
        tasks::poll(self);
        voice::poll(self, ctx);
        if ctx.input(|i| i.viewport().close_requested()) && self.block_close(|_, _| true) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }

        while let Ok(t) = self.toast_rx.try_recv() {
            self.set_toast(t);
        }
        cloud::poll(self);
        restart::poll(self, ctx);
        windows::poll(self, ctx);
        if crate::orbit::config_host::take_pulled() {
            if self.demo.is_none() {
                self.config = AppConfig::load();
                self.prefs = Prefs::load();
                custom_themes::repair_custom_themes(&mut self.prefs, self.config.theme_mode);
            }
            crate::orbit::notify::set_system_enabled(self.prefs.notify_system);
            self.reload_theme();
            dotfiles::set(&self.prefs.dotfiles);
            self.install_fonts(ctx);
            self.apply_config();
        }
        // Tabs whose agent asked to quit (/exit) close themselves.
        if let Some(i) = self.tabs.iter().position(|t| t.state().is_some_and(|s| s.should_quit)) {
            self.close_tab(i);
        }
        self.parked_sessions.retain(|tab| {
            if tab.state().is_some_and(|s| s.should_quit) {
                tab.shutdown(&self.ctx);
                false
            } else {
                true
            }
        });
        for tab in &mut self.parked_sessions {
            if tab.state().is_some_and(|s| s.items.len() > tab.seen_items) {
                tab.unread = true;
            }
        }
        notices::watch(self, ctx);
        let focused = self.focused_index();
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if let Some(s) = tab.state() {
                if i == focused || Some(tab.id) == self.split {
                    tab.seen_items = s.items.len();
                    tab.unread = false;
                } else if s.items.len() > tab.seen_items {
                    tab.unread = true;
                }
            }
        }

        // Drain all terminal tabs (including background ones) so scrollback stays bounded and
        // `OSC 7777;acrux-edit;<path>` from any shell opens the file in the visual editor.
        let (term_bg, term_fg) = (self.tokens.work.background, self.tokens.work.terminal_text);
        let mut acrux_edit_req: Option<(String, terminal::Shell, String)> = None;
        for tab in &mut self.tabs {
            if let Some(term) = tab.terminal_mut() {
                term.poll(term_bg, term_fg);
                if let Some(raw) = term.take_open_file() {
                    acrux_edit_req = Some((term.cwd().to_owned(), term.shell, raw));
                }
            }
        }
        if let Some((cwd, shell, raw)) = acrux_edit_req {
            self.open_from_acrux_edit(&cwd, shell, &raw);
            ctx.request_repaint();
        }

        let state = self.active_state();
        if let Some(s) = &state
            && let Some((_, at)) = &s.toast
            && self.last_engine_toast.is_none_or(|last| last < *at)
            && let Some(message) = s.active_toast()
        {
            self.last_engine_toast = Some(*at);
            self.set_toast(message);
        }
        if let (Some(tab), Some(state)) = (self.focused(), &state)
            && let Some(message) = self.usage_notice.popup(tab.id, state.usage_view().notice)
        {
            self.set_toast(message);
        }
        let busy_target = state
            .as_ref()
            .map(|s| s.turn_active || s.local_status.is_some())
            .unwrap_or(false)
            || self
                .focused()
                .and_then(Tab::terminal)
                .is_some_and(terminal::TerminalState::command_running);
        // Ease in ~0.6 s, out ~1.2 s, so the sky settles gently into its still frame.
        let rate = if busy_target { 1.7 } else { 0.85 };
        // Not `(target - busy).signum()`: `0.0.signum()` is 1, so an idle app bounced just above 0,
        // advanced the sky clock on every uneven frame (resizing) and made the panels' ribbons jump.
        let step = rate * dt as f32;
        self.busy = if busy_target { (self.busy + step).min(1.0) } else { (self.busy - step).max(0.0) };
        if effects == fx::Effects::Full {
            self.sky_clock += dt * self.busy as f64;
        }

        // Linked mode (mobile parity): rotate every hue while a phone is connected.
        let hue_target = self.link_hue_target(state.as_deref());
        if (hue_target - self.hue_to).abs() > 0.01 {
            self.hue_from = self.hue;
            self.hue_to = hue_target;
            self.hue_started = now;
        }
        let t = ((now - self.hue_started) / 4.0).clamp(0.0, 1.0) as f32;
        let eased = t * t * (3.0 - 2.0 * t);
        self.hue = self.hue_from + (self.hue_to - self.hue_from) * eased;
        self.sat = 1.0 + 0.14 * (self.hue.abs() / 36.0).min(1.0);

        // Editor, terminal, files and app tabs have no agent: they keep the last one's colours.
        if let Some(s) = &state {
            self.last_agent = Some(s.backend);
            self.last_agent_tab = self.focused().map(|t| t.id);
        }
        if let Some(tab) = self.focused().filter(|t| self.folder_of(t).is_some()) {
            self.last_folder_tab = Some(tab.id);
        }
        let tool = self.focused().is_some_and(|t| t.agent().is_none() && !matches!(t.kind, TabKind::Usage));
        let agent = state.as_ref().map(|s| s.backend).or_else(|| tool.then(|| self.terminal_agent()));
        let world = if self.prefs.per_agent_colors { agent } else { None };
        let custom_key = [self.theme.surface.egui(), self.theme.bg.egui(), self.theme.accent.egui()];
        let look_hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.prefs.look.hash(&mut h);
            h.finish()
        };
        let cache_key = (self.theme.mode, world, self.hue.to_bits(), self.sat.to_bits(), custom_key, look_hash, self.theme.schemes_hash());
        let (target, agents) = match &self.tokens_cache {
            Some((k, t, a)) if *k == cache_key => (t.clone(), a.clone()),
            _ => {
                let target = Tokens::build_with_look(&self.theme, world, self.hue, self.sat, &self.prefs.look);
                let agents: Vec<Tokens> = sidebar::AGENTS
                    .iter()
                    .map(|k| Tokens::build_with_look(&self.theme, Some(*k), self.hue, self.sat, &self.prefs.look))
                    .collect();
                self.tokens_cache = Some((cache_key, target.clone(), agents.clone()));
                (target, agents)
            }
        };
        self.agent_tokens.resize(sidebar::AGENTS.len(), target.clone());
        let key = (self.theme.mode, target.world);
        let fading = self.fade.step(now, key, (&mut self.tokens, &mut self.agent_tokens), (target, agents));
        if self.visuals_for.as_ref() != Some(&self.tokens) {
            let mut v = self.tokens.visuals();
            // Each blink redraws the window: too dear when the processor draws it.
            v.text_cursor.blink &= !pace::software();
            ctx.all_styles_mut(|s| s.visuals = v.clone());
            self.visuals_for = Some(self.tokens.clone());
        }
        style::Current::install(ctx, &self.tokens, self.frost);
        if (effects == fx::Effects::Full && self.busy > 0.0) || t < 1.0 || fading {
            if t < 1.0 || fading {
                ctx.request_repaint();
            } else {
                pace::next_frame(ctx);
            }
        }
        if let Some((_, at)) = &self.toast {
            if now - at > 4.0 {
                self.toast = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
    }

    /// One agent's own tokens (with the same linked-mode shift), for its tiles and tags. In a
    /// theme without agent colours (Paper) every agent gets the theme's own.
    pub fn agent_tokens(&self, kind: BackendKind) -> Tokens {
        let i = sidebar::AGENTS.iter().position(|k| *k == kind).unwrap_or(0);
        self.agent_tokens
            .get(i)
            .cloned()
            .unwrap_or_else(|| Tokens::build_with_look(&self.theme, Some(kind), self.hue, self.sat, &self.prefs.look))
    }

    fn link_hue_target(&self, active: Option<&AppState>) -> f32 {
        let Some(active) = active else { return 0.0 };
        // Screenshots: `ACRUX_DEMO_LINKED=0` shows a demo's normal (unlinked) colours.
        if self.demo.is_some() && std::env::var("ACRUX_DEMO_LINKED").is_ok_and(|v| v == "0") {
            return 0.0;
        }
        if active.backend == BackendKind::Local {
            return 0.0;
        }
        if active.link_hue_target.abs() > 0.01 {
            return active.link_hue_target;
        }
        // The bridge is hosted by one tab, but the whole window shows the linked colours.
        let phone = self.tabs.iter().any(|t| t.state().is_some_and(|s| s.remote_url.is_some() && s.remote_clients > 0));
        if phone { 36.0 } else { 0.0 }
    }

    /// Settings changed: save and hand the new config to every tab.
    pub fn apply_config(&mut self) {
        if let Err(error) = self.try_apply_config() { self.set_toast(error); }
    }

    fn try_apply_config(&mut self) -> Result<(), String> {
        if self.demo.is_none() {
            self.config.try_save()?;
            self.prefs.save_checked()?;
        }
        self.config_changed();
        for tab in self.session_tabs() {
            tab.send(Cmd::Config(Box::new(self.config.clone())));
            if let Some(state) = tab.state().filter(|state| state.remote_peer) {
                let mut matching = self.prefs.peers.iter().filter(|peer| peer.url.trim() == state.peer_url);
                let workspace = matching.next().map_or("", |peer| peer.default_workspace.trim());
                if matching.next().is_none() && workspace != state.peer_workspace {
                    tab.send(Cmd::PeerWorkspace(workspace.to_owned()));
                }
            }
        }
        Ok(())
    }

    /// Hands new usage budgets to the tracker.
    fn config_changed(&self) {
        let caps = core::caps_of(&self.config);
        self.globals.caps.send_if_modified(|old| std::mem::replace(old, caps) != caps);
    }

    pub fn shutdown(&mut self) {
        if !self.prefs.restarting {
            crate::windows::set_closing();
        }
        self.save_tabs();
        if let Err(error) = Prefs::flush() { eprintln!("{error}"); }
        for tab in self.session_tabs() {
            tab.shutdown(&self.ctx);
        }
        self.windows.finish();
        // Give agents a moment to exit cleanly (Orbit Deck's shutdown path).
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1500);
        while std::time::Instant::now() < deadline
            && self.session_tabs().any(|t| t.agent().is_some_and(|h| h.alive.load(std::sync::atomic::Ordering::SeqCst)))
        {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let rt = self.globals.bins.local_rt.clone();
        let pool = self.globals.bins.acp_pool.clone();
        self.rt.block_on(async move {
            pool.shutdown_all().await;
            rt.shutdown_all_local().await;
        });
    }
}

#[test]
fn closing_tabs_forgets_only_their_focus_targets() {
    let ctx = egui::Context::default();
    let mut app = Acrux::new(&ctx, Some("empty".into()));
    let kept = composer::field_id(&app.tabs[0]);
    for generated in [true, false] {
        app.new_tab(None);
        let tab = app.tabs.last().unwrap();
        let chip = tab_chip_id(tab.id);
        let widget = egui::Id::unique(("session-row", tab.id));
        remember_focus(&ctx, tab.id, widget);
        let focus = if generated { widget } else { composer::field_id(tab) };
        ctx.memory_mut(|mem| mem.request_focus(focus));
        app.close_tab(app.tabs.len() - 1);
        assert!(!ctx.memory(|mem| mem.has_focus(focus)));
        assert!(ctx.data(|data| data.get_temp::<TabFocus>(chip).is_none()));
    }
    app.new_tab(None);
    ctx.memory_mut(|mem| mem.request_focus(kept));
    app.close_tab(app.tabs.len() - 1);
    assert!(ctx.memory(|mem| mem.has_focus(kept)));
}

#[test]
fn closing_a_rendered_agent_forgets_scrollbar_animations() {
    let ctx = egui::Context::default();
    let mut app = Acrux::new(&ctx, Some("empty".into()));
    let scroll = egui::Id::unique("closing-scroll");
    let bar = scroll.with("h");
    let owner = composer::field_id(&app.tabs[0]);
    remember_scroll(&ctx, owner, scroll);
    assert_eq!(ctx.animate_bool_with_time(bar, false, 60.0), 0.0);
    assert!(ctx.animate_bool_with_time(bar, true, 60.0) < 1.0);
    app.close_tab(0);
    // A fresh animation starts at its target instead of resuming the old fade.
    assert_eq!(ctx.animate_bool_with_time(bar, true, 60.0), 1.0);
}

impl Drop for Acrux {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Copy on select: when a text selection settles, put it on the clipboard (terminal style).
struct CopyOnSelect;

impl egui::Plugin for CopyOnSelect {
    fn debug_name(&self) -> &'static str {
        "acrux copy on select"
    }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        let enabled = ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("acrux.copy_on_select"))).unwrap_or(true);
        if !enabled {
            return;
        }
        let settled: Vec<String> = output
            .platform_output
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::OutputCommand::TextSelectionSettled(s) if !s.trim().is_empty() => Some(s.clone()),
                _ => None,
            })
            .collect();
        for text in settled {
            output.platform_output.commands.push(egui::OutputCommand::CopyText(text));
            // Read the time first: `input` inside `data_mut` locks the context twice (deadlock).
            let now = ctx.input(|i| i.time);
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("acrux.copied_at"), now));
        }
    }
}

fn install_copy_on_select(ctx: &egui::Context) {
    ctx.add_plugin(CopyOnSelect);
}
