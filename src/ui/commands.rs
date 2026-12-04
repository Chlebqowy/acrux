//! Every app command and key binding, in one table: the keymap is built from it, the sidebar's
//! "Commands & keys" menu lists it, and the composer's `/commands` are looked up in it.
//!
//! Keys stay clear of text editing (egui takes Ctrl+A/C/V/X/Z/Y/H/K/U/W and the Ctrl/Alt
//! arrows) and of Ctrl+Alt (AltGr). So Deck's Ctrl+Y (phone bridge) is Ctrl+Shift+L here.

use super::terminal;
use egui::{Id, vec2};

use super::inspector::{self, Section as Card};
use super::sidebar::{self, Section};
use super::menus::SettingsTab;
use super::tabs::{self, TabCmd};
use super::{Acrux, Overlay, Shell, cloud, home, menus};
use crate::orbit::acp::SlashCommandInfo;
use crate::orbit::backend::BackendKind;
use crate::orbit::config::ThemeMode;
use crate::orbit::core::Cmd;
use crate::orbit::state::StreamItem;
use crate::prelude::*;

/// `Action::custom(RUN)` runs the command in its `cmd` param.
pub const RUN: &str = "run-command";

/// What a command does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Run {
    /// Open or close the "Commands & keys" menu.
    Keys,
    Sidebar,
    Inspector,
    FocusComposer,
    FocusSidebar,
    FocusInspector,
    /// The sidebar's quick commands list, by keyboard.
    QuickCommands,
    Theme(i32),
    /// Grows the sidebar's session list by this share (negative: the command list).
    Split(f32),
    Usage,
    Editor,
    Terminal,
    Files,
    /// A menu of `ui::menus` (which binds its own key).
    Menu(&'static str),
    Agent(BackendKind),
    Workspace,
    OpenFolder,
    NewSession,
    Sessions,
    Pause,
    Remote,
    CopyUrl,
    /// Scroll the conversation by pages.
    Scroll(f32),
    /// Scroll the inspector by pages.
    ScrollInspector(f32),
    Thought,
    /// Move the selected tool.
    Tool(isize),
    ToggleTool,
    CopyReply,
    /// Answer the approval prompt (option kinds, in order of preference).
    Permission([&'static str; 2]),
    Card(Card),
    /// A tab command, read from the line by `tabs::parse`.
    Tab,
    LastTab,
    /// Send a home screen suggestion.
    Suggest(usize),
    CheckAgents,
    Skills,
    CloudSave,
    CloudSync,
    CloudJob(cloud::Job),
    CloudNext,
    /// Listed only: the key is handled where it is used.
    Info,
}

/// The menu's headings, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    App,
    Panels,
    Tabs,
    Agent,
    Session,
    Conversation,
    Inspector,
    Composer,
}

impl Group {
    pub const ALL: [Group; 8] =
        [Group::App, Group::Panels, Group::Tabs, Group::Agent, Group::Session, Group::Conversation, Group::Inspector, Group::Composer];

    pub fn label(self) -> &'static str {
        match self {
            Group::App => "App",
            Group::Panels => "Panels",
            Group::Tabs => "Tabs",
            Group::Agent => "Agent",
            Group::Session => "Session",
            Group::Conversation => "Conversation",
            Group::Inspector => "Inspector",
            Group::Composer => "Composer & lists",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Command {
    pub group: Group,
    pub title: &'static str,
    /// The `/command` (empty: a key only).
    pub slash: &'static str,
    /// Key spec for `Keymap` (empty: none). For [`Run::Info`], the text shown.
    pub key: &'static str,
    pub run: Run,
}

const fn cmd(group: Group, title: &'static str, slash: &'static str, key: &'static str, run: Run) -> Command {
    Command { group, title, slash, key, run }
}

const fn info(group: Group, title: &'static str, key: &'static str) -> Command {
    cmd(group, title, "", key, Run::Info)
}

use Group as G;

pub const COMMANDS: &[Command] = &[
    cmd(G::App, "Commands & keys", "/keys", "f1", Run::Keys),
    cmd(G::App, "Settings", "/settings", "ctrl+,", Run::Menu(menus::SETTINGS)),
    cmd(G::App, "Next theme", "/theme", "ctrl+t", Run::Theme(1)),
    cmd(G::App, "Previous theme", "/theme prev", "ctrl+shift+t", Run::Theme(-1)),
    cmd(G::App, "Usage", "/usage", "f3", Run::Usage),
    info(G::App, "Open a Settings tab", "/settings <tab>"),
    info(G::App, "Next / previous Settings tab", "Ctrl+Tab / Ctrl+Shift+Tab"),
    info(G::App, "Move between controls, use one", "Tab / Space"),
    info(G::App, "Layout debug overlay", "F12"),
    info(G::App, "Quit Acrux", "Ctrl+Q"),
    cmd(G::Panels, "Show or hide the sidebar", "/sidebar", "ctrl+b", Run::Sidebar),
    cmd(G::Panels, "Show or hide the inspector", "/inspector", "ctrl+i", Run::Inspector),
    cmd(G::Panels, "Type in the composer", "/compose", "ctrl+l", Run::FocusComposer),
    cmd(G::Panels, "Move to the sidebar", "/focus-sidebar", "ctrl+shift+b", Run::FocusSidebar),
    cmd(G::Panels, "Move to the inspector", "/focus-inspector", "ctrl+shift+i", Run::FocusInspector),
    cmd(G::Panels, "Browse quick commands", "/commands", "ctrl+shift+p", Run::QuickCommands),
    cmd(G::Panels, "Taller session list", "/more-sessions", "alt+equals", Run::Split(0.08)),
    cmd(G::Panels, "Taller command list", "/more-commands", "alt+minus", Run::Split(-0.08)),
    info(G::Panels, "Next / previous panel", "F6 / Shift+F6"),
    cmd(G::Tabs, "New tab", "/new-tab", "ctrl+shift+n", Run::Tab),
    cmd(G::Tabs, "New editor tab", "/editor", "f4", Run::Editor),
    cmd(G::Tabs, "New terminal tab", "/terminal", "f5", Run::Terminal),
    cmd(G::Tabs, "New files tab", "/files", "alt+f", Run::Files),
    cmd(G::Tabs, "New Antigravity tab", "/new-tab agy", "f7", Run::Tab),
    cmd(G::Tabs, "New Claude Code tab", "/new-tab claude", "f8", Run::Tab),
    cmd(G::Tabs, "New Codex tab", "/new-tab codex", "f9", Run::Tab),
    cmd(G::Tabs, "New Local LLM tab", "/new-tab local", "f10", Run::Tab),
    cmd(G::Tabs, "Tab mode (move, pin, close, new)", "/tab-mode", "ctrl+space", Run::Tab),
    cmd(G::Tabs, "Pin or unpin tab", "/pin-tab", "", Run::Tab),
    info(G::Tabs, "In tab mode: choose / move", "← → / Shift+← →"),
    info(G::Tabs, "In tab mode: go, pin, close", "Enter, P, X"),
    info(G::Tabs, "In tab mode: new agent, bash, files, menu", "A, B, F, N"),
    cmd(G::Tabs, "Close tab", "/close-tab", "ctrl+f4", Run::Tab),
    cmd(G::Tabs, "Next tab", "/next-tab", "ctrl+tab", Run::Tab),
    cmd(G::Tabs, "Previous tab", "/prev-tab", "ctrl+shift+tab", Run::Tab),
    info(G::Tabs, "Go to tab 1–8, pinned first (/tab <number>)", "Ctrl+1…8"),
    cmd(G::Tabs, "Last tab", "/last-tab", "ctrl+9", Run::LastTab),
    cmd(G::Tabs, "Move tab left", "/move-tab left", "ctrl+shift+pageup", Run::Tab),
    cmd(G::Tabs, "Move tab right", "/move-tab right", "ctrl+shift+pagedown", Run::Tab),
    cmd(G::Tabs, "Rename tab", "/rename-tab", "f2", Run::Tab),
    cmd(G::Tabs, "Duplicate tab", "/duplicate-tab", "ctrl+shift+j", Run::Tab),
    cmd(G::Tabs, "Close other tabs", "/close-other-tabs", "ctrl+shift+o", Run::Tab),
    cmd(G::Tabs, "Close tabs to the right", "/close-tabs-right", "ctrl+shift+e", Run::Tab),
    cmd(G::Agent, "Check for agents again", "/check-agents", "shift+f5", Run::CheckAgents),
    cmd(G::Agent, "Choose agent", "/backend", "ctrl+g", Run::Menu(menus::BACKEND)),
    cmd(G::Agent, "Antigravity", "/backend agy", "alt+1", Run::Agent(BackendKind::Agy)),
    cmd(G::Agent, "Claude Code", "/backend claude", "alt+2", Run::Agent(BackendKind::Claude)),
    cmd(G::Agent, "Codex", "/backend codex", "alt+3", Run::Agent(BackendKind::Codex)),
    cmd(G::Agent, "Local LLM", "/backend local", "alt+4", Run::Agent(BackendKind::Local)),
    cmd(G::Agent, "Skills", "/skills", "ctrl+shift+s", Run::Skills),
    cmd(G::Agent, "Model", "/model", "ctrl+m", Run::Menu(menus::MODEL)),
    cmd(G::Agent, "Mode", "/mode", "ctrl+o", Run::Menu(menus::MODE)),
    cmd(G::Agent, "Reasoning effort", "/effort", "ctrl+e", Run::Menu(menus::EFFORT)),
    cmd(G::Session, "Suggestion: map this repo", "/suggest-1", "shift+f1", Run::Suggest(0)),
    cmd(G::Session, "Suggestion: run the tests", "/suggest-2", "shift+f2", Run::Suggest(1)),
    cmd(G::Session, "Suggestion: review my diff", "/suggest-3", "shift+f3", Run::Suggest(2)),
    cmd(G::Session, "Suggestion: plan a feature", "/suggest-4", "shift+f4", Run::Suggest(3)),
    cmd(G::Session, "New session", "/new", "ctrl+n", Run::NewSession),
    cmd(G::Session, "Resume a session", "/resume", "ctrl+s", Run::Sessions),
    cmd(G::Session, "Switch workspace", "/workspace", "ctrl+d", Run::Workspace),
    cmd(G::Session, "Open a folder", "/open-folder", "ctrl+shift+d", Run::OpenFolder),
    cmd(G::Session, "Pause or resume all work", "/pause", "alt+z", Run::Pause),
    cmd(G::Session, "Link or unlink phone", "/remote", "ctrl+shift+l", Run::Remote),
    cmd(G::Session, "Copy the phone link URL", "/copy-url", "ctrl+shift+r", Run::CopyUrl),
    cmd(G::Session, "Save to the cloud", "/cloud save", "alt+s", Run::CloudSave),
    cmd(G::Session, "Sync cloud conversations", "/cloud sync", "ctrl+shift+g", Run::CloudSync),
    cmd(G::Session, "Cloud repository status", "/cloud status", "alt+t", Run::CloudJob(cloud::Job::Status)),
    cmd(G::Session, "Initialize the cloud repository", "/cloud init", "alt+i", Run::CloudJob(cloud::Job::Init)),
    cmd(G::Session, "Next cloud location", "/cloud next", "alt+l", Run::CloudNext),
    cmd(G::Conversation, "Scroll up", "/page-up", "pageup", Run::Scroll(-1.0)),
    cmd(G::Conversation, "Scroll down", "/page-down", "pagedown", Run::Scroll(1.0)),
    cmd(G::Conversation, "Jump to the top", "/top", "alt+pageup", Run::Scroll(-1e6)),
    cmd(G::Conversation, "Jump to the latest", "/bottom", "alt+pagedown", Run::Scroll(1e6)),
    cmd(G::Conversation, "Show or hide latest thinking", "/thought", "ctrl+r", Run::Thought),
    cmd(G::Conversation, "Previous tool", "/prev-tool", "alt+k", Run::Tool(-1)),
    cmd(G::Conversation, "Next tool", "/next-tool", "alt+j", Run::Tool(1)),
    cmd(G::Conversation, "Open or close the tool", "/tool", "alt+o", Run::ToggleTool),
    cmd(G::Conversation, "Copy the last reply", "/copy", "ctrl+shift+m", Run::CopyReply),
    cmd(G::Conversation, "Allow once", "/allow", "alt+y", Run::Permission(["allow_once", "allow_always"])),
    cmd(G::Conversation, "Always allow", "/always", "alt+a", Run::Permission(["allow_always", "allow_once"])),
    cmd(G::Conversation, "Deny", "/deny", "alt+n", Run::Permission(["reject_once", "reject_always"])),
    cmd(G::Inspector, "Steps card", "/card steps", "alt+5", Run::Card(Card::Steps)),
    cmd(G::Inspector, "Tools card", "/card tools", "alt+6", Run::Card(Card::Tools)),
    cmd(G::Inspector, "Subagents card", "/card subagents", "alt+7", Run::Card(Card::Subagents)),
    cmd(G::Inspector, "Usage card", "/card usage", "alt+8", Run::Card(Card::Usage)),
    cmd(G::Inspector, "Limits card", "/card limits", "alt+9", Run::Card(Card::Limits)),
    cmd(G::Inspector, "Remote card", "/card remote", "alt+0", Run::Card(Card::Remote)),
    cmd(G::Inspector, "Scroll inspector up", "/inspector-up", "shift+pageup", Run::ScrollInspector(-1.0)),
    cmd(G::Inspector, "Scroll inspector down", "/inspector-down", "shift+pagedown", Run::ScrollInspector(1.0)),
    info(G::Inspector, "Copy the selected tool / open its file (inspector focused)", "C / O"),
    info(G::Composer, "Send, or queue while working", "Enter"),
    info(G::Composer, "New line", "Shift+Enter"),
    info(G::Composer, "Earlier / later prompts", "↑ / ↓"),
    info(G::Composer, "Stop the turn", "Esc / Alt+X"),
    info(G::Composer, "Resend unseen messages", "Alt+Enter"),
    info(G::Panels, "In the sidebar: jump to a part / resize", "1…8 / Shift+↑↓"),
    info(G::Panels, "In Settings: scroll / choose / use", "↑↓ / Tab, Shift+Tab / Space"),
    info(G::Composer, "Move in a list or menu", "↑ / ↓ or K / J"),
    info(G::Composer, "Previous / next sidebar section", "← / → or H / L"),
    info(G::Composer, "Choose the row", "Enter"),
    info(G::Composer, "Close a list, or back to the composer", "Esc"),
];

/// The table's entry for an exact `/command` (with its argument).
pub fn find(line: &str) -> Option<&'static Command> {
    let line = match line.trim() {
        "/help" | "/keybinds" => "/keys",
        "/config" => "/settings",
        "/cd" => "/workspace",
        "/edit" => "/editor",
        "/shell" | "/term" => "/terminal",
        "/fm" => "/files",
        other => other,
    };
    COMMANDS.iter().find(|c| !c.slash.is_empty() && c.slash == line)
}

/// The action that runs `line`.
pub fn action(line: &str) -> Action {
    Action::custom(RUN).param("cmd", line.trim())
}

/// A submitted composer line the app runs itself. `None` goes to the engine: prompts, agent
/// commands, and the ones the engine or `ui::menus` already handle.
pub fn intercept(line: &str) -> Option<Action> {
    let line = line.trim();
    if has_argument(line) || tabs::parse(line).is_some() {
        return Some(action(line));
    }
    let run = find(line)?.run;
    let elsewhere = matches!(run, Run::Agent(_) | Run::NewSession | Run::Pause | Run::Remote);
    (!elsewhere).then(|| action(line))
}

/// Commands with a free argument, which the table can't list one by one.
fn has_argument(line: &str) -> bool {
    line.strip_prefix("/theme ").and_then(ThemeMode::parse).is_some()
        || settings_tab(line).is_some()
        || editor_arg(line).is_some()
        || files_arg(line).is_some()
        || shell_arg(line).is_some()
}

/// `/terminal cmd|bash|wsl|ps1`.
fn shell_arg(line: &str) -> Option<terminal::Shell> {
    line.strip_prefix("/terminal ").and_then(terminal::Shell::parse)
}

fn editor_arg(line: &str) -> Option<&str> {
    line.strip_prefix("/editor ")
        .or_else(|| line.strip_prefix("/edit "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn files_arg(line: &str) -> Option<&str> {
    line.strip_prefix("/files ")
        .or_else(|| line.strip_prefix("/fm "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// `/settings <tab>`, plus `/setup` and `/auth` (the Accounts tab).
fn settings_tab(line: &str) -> Option<SettingsTab> {
    if matches!(line, "/setup" | "/auth") {
        return Some(SettingsTab::Accounts);
    }
    let name = line.strip_prefix("/settings ")?.trim();
    SettingsTab::ALL.into_iter().find(|tab| tab.label().eq_ignore_ascii_case(name))
}

/// Puts the app's one-word commands in front of a tab's command list, so the slash menu and the
/// sidebar offer them (in front: an exact name must be the first match).
pub fn advertise(list: &mut Vec<SlashCommandInfo>) {
    let new: Vec<SlashCommandInfo> = COMMANDS
        .iter()
        .filter_map(|c| {
            let name = c.slash.strip_prefix('/')?;
            let known = name.contains(' ') || list.iter().any(|x| x.name == name);
            (!known).then(|| SlashCommandInfo { name: name.to_owned(), description: c.title.to_owned() })
        })
        .collect();
    list.splice(0..0, new);
}

/// The bindings of every command that has a key (the menus bind their own).
pub fn bind(mut keymap: Keymap) -> Keymap {
    for c in COMMANDS.iter().filter(|c| !matches!(c.run, Run::Info | Run::Menu(_)) && !c.key.is_empty()) {
        keymap = keymap.bind(c.key, action(c.slash));
        if let Some(binding) = keymap.bindings.last_mut() {
            binding.while_typing = Some(true);
        }
    }
    // Listed as one row.
    for n in 1..=8 {
        keymap = keymap.bind(&format!("ctrl+{n}"), action(&format!("/tab {n}")));
    }
    keymap
}

/// The key as shown in the menu and in hints.
pub fn key_label(c: &Command) -> String {
    if c.run == Run::Info {
        return c.key.to_owned();
    }
    KeySpec::parse(c.key).map_or_else(
        |_| String::new(),
        |k| k.to_string().replace("Equals", "=").replace("Minus", "-").replace("Comma", ","),
    )
}

/// Applies [`RUN`] actions (an app action hook): moves the app's focus, then runs the command.
pub fn hook(shell: Shell) -> impl FnMut(&mut App, &Action) -> Result<()> {
    move |app, action| {
        let Action::Custom { name, params, .. } = action else { return Ok(()) };
        if name.as_str() != RUN {
            return Ok(());
        }
        let Some(line) = params.0.get(&Name::from_static("cmd")).and_then(|v| v.as_text()) else { return Ok(()) };
        if let Some(mode) = line.strip_prefix("/theme ").and_then(ThemeMode::parse) {
            shell.with_loaded(|acrux| acrux.set_theme(mode));
        } else if let Some(which) = shell_arg(line) {
            shell.with_loaded(|acrux| acrux.open_terminal(None, which));
        } else if let Some(loc) = editor_arg(line) {
            shell.with_loaded(|acrux| {
                let cwd = acrux.active_state().map(|s| s.cwd.clone()).unwrap_or_default();
                let (_, ln) = super::files::split_location(loc);
                let path = super::files::resolve(&cwd, loc);
                acrux.open_editor(Some(path), ln.map(|n| n as usize));
            });
        } else if let Some(dir) = files_arg(line) {
            app.set_focus(Some(Name::from_static("body")));
            shell.with_loaded(|acrux| {
                leave_text(acrux);
                let cwd = acrux.active_state().map(|s| s.cwd.clone()).unwrap_or_default();
                let path = super::files::resolve(&cwd, dir);
                acrux.open_files(Some(path));
            });
        } else if let Some(tab) = settings_tab(line) {
            shell.with_loaded(|acrux| {
                acrux.menus.tab = tab;
                acrux.overlay = Overlay::Settings;
                if matches!(line, "/setup" | "/auth") {
                    acrux.send(Cmd::DetectAgents);
                }
            });
        } else if let Some(parsed) = tabs::parse(line) {
            let mut focus_body = false;
            shell.with_loaded(|acrux| match parsed {
                Ok(cmd) => {
                    run_tab(acrux, cmd);
                    if acrux.focused().is_some_and(|t| t.files().is_some()) {
                        leave_text(acrux);
                        focus_body = true;
                    }
                }
                Err(usage) => acrux.set_toast(usage),
            });
            if focus_body {
                app.set_focus(Some(Name::from_static("body")));
            }
        } else if let Some(c) = find(line) {
            let focus = match c.run {
                Run::Keys | Run::FocusSidebar | Run::QuickCommands | Run::Sessions | Run::Workspace => Some("sidebar"),
                Run::FocusInspector => Some("inspector"),
                Run::FocusComposer | Run::Files => Some("body"),
                _ => None,
            };
            if let Some(focus) = focus {
                app.set_focus(Some(Name::from_static(focus)));
            }
            shell.with_loaded(|acrux| run(acrux, c.run));
        }
        app.request_repaint();
        Ok(())
    }
}

/// Takes egui's keyboard focus away from a text field, so list keys reach the panel.
fn leave_text(acrux: &mut Acrux) {
    acrux.focus_composer = false;
    acrux.ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
}

/// A tab command; with Settings open, next and previous walk its tabs instead.
fn run_tab(acrux: &mut Acrux, cmd: TabCmd) {
    let step = match cmd {
        TabCmd::Next => 1,
        TabCmd::Prev => SettingsTab::ALL.len() - 1,
        _ => 0,
    };
    if step > 0 && acrux.overlay == Overlay::Settings {
        let i = SettingsTab::ALL.iter().position(|t| *t == acrux.menus.tab).unwrap_or(0);
        acrux.menus.tab = SettingsTab::ALL[(i + step) % SettingsTab::ALL.len()];
    } else {
        tabs::run(acrux, cmd);
    }
}

fn run(acrux: &mut Acrux, run: Run) {
    let ctx = acrux.ctx.clone();
    let state = acrux.active_state();
    match run {
        Run::Keys => {
            if acrux.sidebar.menu.take().is_some() {
                acrux.focus_composer = true;
            } else {
                acrux.overlay = Overlay::None;
                leave_text(acrux);
                acrux.sidebar.open = None;
                acrux.sidebar.menu = Some(sidebar::menu::Menu::default());
            }
        }
        Run::Sidebar => sidebar::apply(acrux, sidebar::Act::Collapse, &ctx),
        Run::Inspector => inspector::toggle(acrux),
        Run::FocusComposer => {
            acrux.overlay = Overlay::None;
            acrux.sidebar.menu = None;
            acrux.sidebar.open = None;
            acrux.focus_composer = true;
        }
        Run::FocusSidebar => {
            acrux.overlay = Overlay::None;
            leave_text(acrux);
            sidebar::focus_section(acrux, acrux.sidebar.section, false);
        }
        Run::QuickCommands => {
            acrux.overlay = Overlay::None;
            leave_text(acrux);
            sidebar::focus_section(acrux, Section::Commands, false);
        }
        Run::Sessions => {
            acrux.overlay = Overlay::None;
            leave_text(acrux);
            sidebar::focus_section(acrux, Section::Sessions, false);
        }
        Run::Workspace => {
            acrux.overlay = Overlay::None;
            leave_text(acrux);
            sidebar::focus_section(acrux, Section::Workspace, true);
        }
        Run::FocusInspector => {
            acrux.overlay = Overlay::None;
            leave_text(acrux);
            if !acrux.prefs.show_inspector {
                inspector::toggle(acrux);
            }
            acrux.inspector.keyboard = true;
            acrux.inspector.reveal = true;
        }
        Run::Theme(step) => acrux.cycle_theme(step),
        Run::Split(by) => {
            let split = (acrux.prefs.sidebar_split + by).clamp(0.15, 0.85);
            sidebar::apply(acrux, sidebar::Act::SetSplit(split), &ctx);
        }
        Run::Usage => acrux.open_usage(&ctx),
        Run::Editor => acrux.open_editor(None, None),
        Run::Terminal => acrux.open_terminal(None, terminal::Shell::Default),
        Run::Files => {
            acrux.overlay = Overlay::None;
            acrux.sidebar.menu = None;
            acrux.sidebar.open = None;
            leave_text(acrux);
            acrux.open_files(None);
        }
        Run::Menu(name) => menus::toggle(acrux, name),
        Run::Agent(kind) => {
            if state.as_ref().is_none_or(|s| s.backend != kind) {
                sidebar::apply(acrux, sidebar::Act::Agent(kind), &ctx);
            }
        }
        Run::OpenFolder => sidebar::apply(acrux, sidebar::Act::ChooseFolder, &ctx),
        Run::NewSession => sidebar::apply(acrux, sidebar::Act::NewSession, &ctx),
        Run::Pause => acrux.send(Cmd::Palette("toggle_pause".to_owned())),
        Run::Remote => acrux.send(Cmd::ToggleRemote),
        Run::CopyUrl => match state.as_ref().and_then(|s| s.remote_url.clone()) {
            Some(url) => {
                ctx.copy_text(url);
                acrux.set_toast("Copied the phone link URL");
            }
            None => acrux.set_toast("The phone link is off"),
        },
        Run::Scroll(pages) => {
            ctx.data_mut(|d| d.insert_temp(scroll_id(CONVERSATION), pages));
        }
        Run::ScrollInspector(pages) => {
            ctx.data_mut(|d| d.insert_temp(scroll_id(INSPECTOR), pages));
        }
        Run::Thought => acrux.send(Cmd::Palette("toggle_thought".to_owned())),
        Run::Tool(step) => {
            let n = state.as_ref().map_or(0, |s| s.tools.len());
            if n > 0 {
                let current = acrux.inspector.tool.map_or(n - 1, |i| i.min(n - 1));
                acrux.inspector.tool = Some(current.saturating_add_signed(step).min(n - 1));
                acrux.inspector.reveal = true;
            }
        }
        Run::ToggleTool => {
            if let Some(s) = &state {
                let last = s.tools.len().saturating_sub(1);
                let i = acrux.inspector.tool.map_or(last, |i| i.min(last));
                if let Some(tool) = s.tools.get(i) {
                    acrux.send(Cmd::ToggleTool(tool.id.clone()));
                }
            }
        }
        Run::CopyReply => {
            let reply = state.as_ref().and_then(|s| {
                s.items.iter().rev().find_map(|item| match item {
                    StreamItem::Assistant { markdown, .. } if !markdown.is_empty() => Some(markdown.clone()),
                    _ => None,
                })
            });
            match reply {
                Some(text) => {
                    ctx.copy_text(text);
                    acrux.set_toast("Copied the last reply");
                }
                None => acrux.set_toast("No reply to copy yet"),
            }
        }
        Run::Permission(kinds) => {
            if let Some(req) = state.as_ref().and_then(|s| s.pending_permission.as_ref()) {
                // On a question, "Allow" sends the picks.
                let allows = kinds[0].starts_with("allow");
                match acrux.menus.picks.answers(req) {
                    Some(answers) if allows && !answers.is_empty() => acrux.send(Cmd::Answer(answers)),
                    _ => acrux.send(Cmd::Permission(kinds.to_vec())),
                }
            }
        }
        Run::Card(card) => {
            if !acrux.prefs.show_inspector {
                inspector::toggle(acrux);
            }
            inspector::toggle_card(acrux, card);
        }
        Run::LastTab => tabs::run(acrux, TabCmd::Last),
        Run::Suggest(i) => {
            if state.as_ref().is_some_and(|s| s.items.is_empty())
                && let Some(prompt) = home::suggestion(i)
            {
                acrux.send(Cmd::Submit(prompt.to_owned()));
            }
        }
        Run::CheckAgents => acrux.send(Cmd::DetectAgents),
        Run::Skills => menus::toggle_skills(acrux),
        Run::CloudSave => cloud::save(acrux),
        Run::CloudSync => cloud::sync(acrux),
        Run::CloudJob(job) => {
            let location = acrux.config.active_location();
            cloud::job(acrux, job, location, None);
        }
        Run::CloudNext => cloud::next_location(acrux),
        // `Tab` lines are handled by `tabs::parse` in the hook.
        Run::Tab | Run::Info => {}
    }
    ctx.request_repaint();
}

const CONVERSATION: &str = "conversation";
const INSPECTOR: &str = "inspector";

fn scroll_id(which: &str) -> Id {
    Id::unique(("acrux-scroll", which))
}

fn scroll(ui: &mut egui::Ui, which: &str) {
    if let Some(pages) = ui.data_mut(|d| d.remove_temp::<f32>(scroll_id(which))) {
        let page = ui.clip_rect().height() * 0.85;
        ui.scroll_with_delta(vec2(0.0, -pages * page));
    }
}

/// Applies a pending keyboard scroll; call inside the conversation's scroll area.
pub fn scroll_conversation(ui: &mut egui::Ui) {
    scroll(ui, CONVERSATION);
}

/// Applies a pending keyboard scroll; call inside the inspector's scroll area.
pub fn scroll_inspector(ui: &mut egui::Ui) {
    scroll(ui, INSPECTOR);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers};

    #[test]
    fn keys_and_commands_are_unique_and_leave_text_editing_alone() {
        let mut keys = Vec::new();
        let mut slashes = Vec::new();
        for c in COMMANDS.iter().filter(|c| c.run != Run::Info) {
            assert!(!c.slash.is_empty() && !slashes.contains(&c.slash), "{}", c.title);
            slashes.push(c.slash);
            if c.key.is_empty() {
                continue;
            }
            let k = KeySpec::parse(c.key).unwrap();
            assert!(!keys.contains(&k), "{} is bound twice", c.key);
            keys.push(k);
            let editing = [Key::A, Key::C, Key::V, Key::X, Key::Z, Key::Y, Key::H, Key::K, Key::U, Key::W];
            assert!(!(k.mods.ctrl && editing.contains(&k.key)), "{} edits text", c.key);
            assert!(!(k.mods.ctrl && k.mods.alt), "{} is AltGr", c.key);
            let moving = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown, Key::Home, Key::End];
            assert!(!moving.contains(&k.key), "{} moves the cursor", c.key);
        }
    }

    #[test]
    fn the_keymap_runs_commands_while_typing() {
        let keymap = bind(Keymap::empty());
        let found = keymap.lookup(Key::PageUp, Modifiers::NONE, None, true);
        assert_eq!(found, Some(&action("/page-up")));
    }

    #[test]
    fn app_commands_are_taken_from_the_composer() {
        assert_eq!(intercept("/help"), Some(action("/help")));
        assert!(intercept("/card tools").is_some());
        assert!(intercept("/theme slate").is_some());
        assert!(intercept("/model opus").is_none());
        assert!(intercept("/tab 2").is_some() && intercept("/settings keys").is_some());
        assert!(intercept("/settings").is_some() && intercept("/setup").is_some() && intercept("/auth").is_some());
        assert!(intercept("/workspace").is_some() && intercept("/cd").is_some() && intercept("/cd /tmp").is_none());
        assert!(intercept("/model").is_some() && intercept("/resume").is_some() && intercept("/resume abc").is_none());
        assert!(intercept("/new").is_none());
        assert!(intercept("hello").is_none());
        let mut list = vec![SlashCommandInfo { name: "theme".to_owned(), description: String::new() }];
        advertise(&mut list);
        assert_eq!(list[0].name, "keys");
        // Every listed tab command is one `tabs` understands.
        for c in COMMANDS.iter().filter(|c| c.run == Run::Tab) {
            assert!(matches!(tabs::parse(c.slash), Some(Ok(_))), "{}", c.slash);
        }
        assert_eq!(list.iter().filter(|c| c.name == "theme").count(), 1);
    }
}
