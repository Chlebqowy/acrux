//! Every app command and key binding, in one table: the keymap is built from it, the sidebar's
//! keys pane lists it, and the composer's `/commands` are looked up in it.
//!
//! Keys stay clear of text editing (egui takes Ctrl+A/C/V/X/Z/Y/H/K/U/W and the Ctrl/Alt
//! arrows) and of Ctrl+Alt (AltGr). So Deck's Ctrl+Y (phone bridge) is Ctrl+Shift+L here.

use super::restart::Request;
use super::terminal;
use egui::{Id, vec2};

use super::inspector::{self, Section as Card};
use super::sidebar::{self, Section};
use super::menus::SettingsTab;
use super::mode::Mode;
use super::tabs::{self, TabCmd};
use super::notices::Do;
use super::tasks::Slot;
use super::{Acrux, Overlay, Shell, Tab, cloud, conversation, file_sidebar, home, manual, menus, voice, windows};
use crate::orbit::acp::SlashCommandInfo;
use crate::orbit::backend::BackendKind;
use crate::orbit::config::ThemeMode;
use crate::orbit::core::Cmd;
use crate::orbit::state::StreamItem;
use super::forge::View;
use crate::prelude::*;

/// `Action::custom(RUN)` runs the command in its `cmd` param.
pub const RUN: &str = "run-command";

const NO_SESSION: &str = "Start or select a session first";

/// What a command does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Run {
    /// The keys in the sidebar's lower pane, with the keyboard on them.
    Keys,
    /// `Keys` again while they have the keyboard: back to the commands and the tab.
    HideKeys,
    /// The keys in Settings, where no sidebar can list them.
    KeysPage,
    /// Expand or collapse whatever is current (`fold`).
    Fold,
    Sidebar,
    Inspector,
    /// Shows or hides the file sidebar.
    FileSidebar,
    /// AI or Manual mode (`ui::manual`); `None`: the other one.
    ManualMode(Option<bool>),
    /// Build, run, test, profile or debug the project (`ui::tasks`).
    Task(super::tasks::Slot),
    FocusComposer,
    FocusConversation,
    FocusSidebar,
    FocusFileSidebar,
    FocusInspector,
    /// Go to the nearest files, terminal or editor tab, or open one.
    ModeFiles,
    ModeTerminal,
    ModeEditor,
    ModeGit,
    /// The sidebar's quick commands list, by keyboard.
    QuickCommands,
    Theme(i32),
    Pet,
    /// Grows the sidebar's session list by this share (negative: the command list).
    Split(f32),
    Usage,
    Letter,
    Recap,
    Editor,
    Hex,
    Restart(super::restart::Request),
    /// Toasts the focused tab's folder.
    Pwd,
    Terminal,
    /// The focused terminal tab's next shell or agent TUI.
    TerminalKind,
    Files,
    Git,
    /// A mode of the Git tab of the current folder.
    Forge(super::forge::View),
    /// A menu of `ui::menus` (which binds its own key).
    Menu(&'static str),
    Agent(BackendKind),
    /// `/auto`, `/manual` or `/accept-edits`: the engine switches to that mode if the agent offers it.
    Mode(&'static str),
    Workspace,
    OpenFolder,
    NewSession,
    /// The current session's rename form in the sidebar.
    RenameSession,
    /// Sign in to the active agent.
    Login,
    /// Claude Remote Control, in Settings.
    RemoteControl,
    Sessions,
    Pause,
    Remote,
    CopyUrl,
    PairDecision(bool),
    ForgetDevices,
    /// Scroll the conversation by pages.
    Scroll(f32),
    /// Scroll the inspector by pages.
    ScrollInspector(f32),
    Thought,
    /// Move the selected tool.
    Tool(isize),
    ToggleTool,
    CopyReply,
    /// Conversation mode's card of skills used and files changed.
    Touched,
    /// Answer the approval prompt (option kinds, in order of preference).
    Permission([&'static str; 2]),
    Card(Card),
    /// A tab command, read from the line by `tabs::parse`.
    Tab,
    LastTab,
    /// Send a home screen suggestion.
    Suggest(usize),
    /// Dictation and reading aloud.
    Voice(super::voice::Do),
    /// Images for the composer's draft.
    AttachImage,
    RemoveImage,
    /// The conversation's latest image, in the system's viewer.
    OpenImage,
    CheckAgents,
    Skills,
    CloudSave,
    CloudSync,
    CloudJob(cloud::Job),
    CloudNext,
    /// Zoom the active panel's text (0.0 resets), matching the toolbar's A+/A− buttons.
    PanelZoom(f32),
    /// Toggle between morphing around the mode guide and shrinking the pane rectangle clear of it.
    ToggleGuideFit,
    /// Back from the sidebar or inspector to the tab.
    Leave,
    /// The bottom notification card (`ui::notices`).
    Notice(super::notices::Do),
    /// Listed only: the key is handled where it is used.
    Info,
}

/// A section of the keys pane, and where the keys listed in it work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// The keys that enter a mode: they work everywhere, a terminal included.
    Switch,
    /// Everywhere but a terminal.
    Global,
    /// The bottom notification card's keys: everywhere, a terminal included.
    Notices,
    In(Mode),
}

impl Group {
    pub const ALL: [Group; 15] = [
        Group::Switch,
        Group::Global,
        Group::Notices,
        Group::In(Mode::Composer),
        Group::In(Mode::Conversation),
        Group::In(Mode::Tabs),
        Group::In(Mode::Sidebar),
        Group::In(Mode::FileSidebar),
        Group::In(Mode::Inspector),
        Group::In(Mode::Files),
        Group::In(Mode::Git),
        Group::In(Mode::Terminal),
        Group::In(Mode::Editor),
        Group::In(Mode::App),
        Group::In(Mode::Settings),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Switch => "Mode switching",
            Group::Global => "Globals",
            Group::Notices => "Notifications",
            Group::In(Mode::Composer) => "Composer mode",
            Group::In(Mode::Conversation) => "Conversation mode",
            Group::In(Mode::Tabs) => "Tab mode",
            Group::In(Mode::Sidebar) => "Sidebar mode",
            Group::In(Mode::FileSidebar) => "File sidebar mode",
            Group::In(Mode::Inspector) => "Inspector mode",
            Group::In(Mode::Files) => "Files mode",
            Group::In(Mode::Git) => "Git mode",
            Group::In(Mode::Terminal) => "Terminal mode",
            Group::In(Mode::Editor) => "Editor mode",
            Group::In(Mode::App) => "App mode",
            Group::In(Mode::Settings) => "Settings mode",
            Group::In(Mode::Usage) => "Usage",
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

const SWITCH: Group = Group::Switch;
const GLOBAL: Group = Group::Global;
const CHAT: Group = Group::In(Mode::Composer);
const READ: Group = Group::In(Mode::Conversation);
const TABS: Group = Group::In(Mode::Tabs);
const SIDE: Group = Group::In(Mode::Sidebar);
const DOCK: Group = Group::In(Mode::FileSidebar);
const LOOK: Group = Group::In(Mode::Inspector);
const FILES: Group = Group::In(Mode::Files);
const GIT: Group = Group::In(Mode::Git);
const TERM: Group = Group::In(Mode::Terminal);
const EDIT: Group = Group::In(Mode::Editor);
const PREFS: Group = Group::In(Mode::Settings);

pub const ALLOW_KINDS: [&str; 2] = ["allow_once", "allow_always"];
pub const DENY_KINDS: [&str; 2] = ["reject_once", "reject_always"];
pub const ALLOW: Run = Run::Permission(ALLOW_KINDS);
pub const ALWAYS: Run = Run::Permission(["allow_always", "allow_once"]);
pub const DENY: Run = Run::Permission(DENY_KINDS);
const NOTICES: Group = Group::Notices;

pub const COMMANDS: &[Command] = &[
    cmd(SWITCH, "Composer mode (also Ctrl+L)", "/composer-mode", "ctrl+shift+space", Run::FocusComposer),
    cmd(SWITCH, "Conversation mode", "/conversation-mode", "ctrl+shift+m", Run::FocusConversation),
    cmd(SWITCH, "Tab mode", "/tab-mode", "ctrl+space", Run::Tab),
    cmd(SWITCH, "Sidebar mode", "/sidebar-mode", "ctrl+b", Run::FocusSidebar),
    cmd(SWITCH, "File sidebar mode", "/file-sidebar-mode", "alt+shift+f", Run::FocusFileSidebar),
    cmd(SWITCH, "Inspector mode", "/inspector-mode", "ctrl+i", Run::FocusInspector),
    cmd(SWITCH, "Files mode (cycles tabs)", "/files-mode", "ctrl+shift+f", Run::ModeFiles),
    cmd(SWITCH, "Terminal mode (cycles tabs)", "/terminal-mode", "ctrl+shift+j", Run::ModeTerminal),
    cmd(SWITCH, "Editor mode (cycles tabs)", "/editor-mode", "ctrl+shift+e", Run::ModeEditor),
    cmd(SWITCH, "Git mode (cycles tabs)", "/git-mode", "alt+h", Run::ModeGit),
    cmd(SWITCH, "Settings mode", "/settings", "ctrl+,", Run::Menu(menus::SETTINGS)),
    cmd(SWITCH, "Workspace picker (also Ctrl+D in a chat)", "/workspace", "ctrl+shift+o", Run::Workspace),
    cmd(GLOBAL, "Keys in the sidebar", "/keys", "f1", Run::Keys),
    cmd(GLOBAL, "Expand or collapse the current item", "/fold", "ctrl+period", Run::Fold),
    cmd(GLOBAL, "Browse quick commands", "/commands", "ctrl+shift+p", Run::QuickCommands),
    cmd(GLOBAL, "Show or hide the sidebar", "/sidebar", "ctrl+shift+b", Run::Sidebar),
    cmd(GLOBAL, "Show or hide the file sidebar", "/file-sidebar", "alt+shift+b", Run::FileSidebar),
    cmd(GLOBAL, "Show or hide the inspector", "/inspector", "ctrl+shift+i", Run::Inspector),
    cmd(GLOBAL, "Switch between AI and Manual mode", "/layout", "alt+m", Run::ManualMode(None)),
    cmd(GLOBAL, "AI mode: agents first", "/layout ai", "", Run::ManualMode(Some(false))),
    cmd(GLOBAL, "Manual mode: files first", "/layout manual", "", Run::ManualMode(Some(true))),
    cmd(GLOBAL, "Build the project", "/task build", "alt+shift+c", Run::Task(Slot::Build)),
    cmd(GLOBAL, "Run the project", "/task run", "alt+shift+r", Run::Task(Slot::Run)),
    cmd(GLOBAL, "Test the project", "/task test", "alt+shift+t", Run::Task(Slot::Test)),
    cmd(GLOBAL, "Profile the project", "/task profile", "", Run::Task(Slot::Profile)),
    cmd(GLOBAL, "Debug the project", "/task debug", "", Run::Task(Slot::Debug)),
    cmd(GLOBAL, "Star spirit", "/pet", "", Run::Pet),
    cmd(GLOBAL, "Next theme", "/theme", "ctrl+t", Run::Theme(1)),
    cmd(GLOBAL, "Previous theme", "/theme prev", "ctrl+shift+t", Run::Theme(-1)),
    cmd(GLOBAL, "Usage", "/usage", "f3", Run::Usage),
    cmd(GLOBAL, "Open the letter from the Claude Code team", "/letter", "", Run::Letter),
    cmd(GLOBAL, "Watch your Codex Recap", "/recap", "", Run::Recap),
    cmd(GLOBAL, "New tab", "/new-tab", "ctrl+shift+n", Run::Tab),
    cmd(GLOBAL, "New window", "/new-window", "alt+shift+w", Run::Tab),
    cmd(GLOBAL, "New editor tab", "/editor", "f4", Run::Editor),
    cmd(GLOBAL, "New hex editor tab", "/hex", "", Run::Hex),
    cmd(GLOBAL, "New terminal tab", "/terminal", "f5", Run::Terminal),
    cmd(GLOBAL, "New files tab", "/files", "alt+f", Run::Files),
    cmd(GLOBAL, "New git graph tab", "/git", "alt+g", Run::Git),
    cmd(GLOBAL, "Issues of this repository (/issues <number>)", "/issues", "alt+shift+i", Run::Forge(View::Issues)),
    cmd(GLOBAL, "Pull requests of this repository (/prs <number>)", "/prs", "alt+shift+u", Run::Forge(View::Pulls)),
    cmd(GLOBAL, "Show the current folder", "/pwd", "", Run::Pwd),
    cmd(GLOBAL, "Restart Acrux when idle", "/restart", "", Run::Restart(Request::WhenIdle)),
    cmd(GLOBAL, "Restart Acrux now", "/restart now", "", Run::Restart(Request::Now)),
    cmd(GLOBAL, "Cancel the restart", "/restart cancel", "", Run::Restart(Request::Cancel)),
    cmd(GLOBAL, "New Antigravity tab", "/new-tab agy", "f7", Run::Tab),
    cmd(GLOBAL, "New Claude Code tab", "/new-tab claude", "f8", Run::Tab),
    cmd(GLOBAL, "New Codex tab", "/new-tab codex", "f9", Run::Tab),
    cmd(GLOBAL, "New Local LLM tab", "/new-tab local", "f10", Run::Tab),
    cmd(GLOBAL, "Close tab", "/close-tab", "ctrl+f4", Run::Tab),
    cmd(GLOBAL, "Next tab", "/next-tab", "ctrl+tab", Run::Tab),
    cmd(GLOBAL, "Previous tab", "/prev-tab", "ctrl+shift+tab", Run::Tab),
    info(GLOBAL, "Go to tab 1–8, pinned first (/tab <number>)", "Ctrl+1…8"),
    cmd(GLOBAL, "Last tab", "/last-tab", "ctrl+9", Run::LastTab),
    cmd(GLOBAL, "Zoom panel in", "/zoom-in", "alt+shift+equals", Run::PanelZoom(1.0)),
    cmd(GLOBAL, "Zoom panel out", "/zoom-out", "alt+shift+minus", Run::PanelZoom(-1.0)),
    cmd(GLOBAL, "Reset panel zoom", "/zoom-reset", "alt+shift+0", Run::PanelZoom(0.0)),
    cmd(GLOBAL, "Morph or shrink around mode guide", "/guide-fit", "alt+shift+m", Run::ToggleGuideFit),
    info(GLOBAL, "Next / previous panel", "F6 / Shift+F6"),
    info(GLOBAL, "Layout debug overlay", "F12"),
    info(GLOBAL, "Quit Acrux", "Ctrl+Q"),
    cmd(NOTICES, "Go to the newest notification's conversation", "/notice open", "alt+shift+g", Run::Notice(Do::Open)),
    cmd(NOTICES, "Dismiss the newest notification", "/notice dismiss", "alt+shift+d", Run::Notice(Do::Dismiss)),
    cmd(NOTICES, "Allow the newest notification's approval", "/notice allow", "alt+shift+y", Run::Notice(Do::Allow)),
    cmd(NOTICES, "Deny the newest notification's approval", "/notice deny", "alt+shift+n", Run::Notice(Do::Deny)),
    info(CHAT, "Send, or queue while working", "Enter"),
    info(CHAT, "New line", "Shift+Enter"),
    info(CHAT, "Earlier / later prompts", "↑ / ↓"),
    info(CHAT, "Stop the turn, or leave to the conversation", "Esc"),
    info(CHAT, "Stop the turn / resend unseen messages", "Alt+X / Alt+Enter"),
    cmd(CHAT, "Choose agent", "/backend", "ctrl+g", Run::Menu(menus::BACKEND)),
    cmd(CHAT, "Antigravity", "/backend agy", "alt+1", Run::Agent(BackendKind::Agy)),
    cmd(CHAT, "Claude Code", "/backend claude", "alt+2", Run::Agent(BackendKind::Claude)),
    cmd(CHAT, "Codex", "/backend codex", "alt+3", Run::Agent(BackendKind::Codex)),
    cmd(CHAT, "Local LLM", "/backend local", "alt+4", Run::Agent(BackendKind::Local)),
    cmd(CHAT, "Kimi", "/backend kimi", "alt+9", Run::Agent(BackendKind::Kimi)),
    cmd(CHAT, "Attach images (or /image <path>)", "/image", "alt+p", Run::AttachImage),
    cmd(CHAT, "Remove the last attached image", "/image remove", "alt+shift+p", Run::RemoveImage),
    cmd(CHAT, "Dictate a message, or stop and keep the text", "/dictate", "alt+d", Run::Voice(voice::Do::Dictate)),
    cmd(CHAT, "Send what was dictated", "/dictate send", "", Run::Voice(voice::Do::Send)),
    cmd(CHAT, "Drop what was dictated", "/dictate cancel", "", Run::Voice(voice::Do::Cancel)),
    cmd(CHAT, "Read replies aloud, or stop", "/tts", "alt+r", Run::Voice(voice::Do::ReadAloud)),
    cmd(CHAT, "Keep replies silent", "/tts off", "", Run::Voice(voice::Do::Quiet)),
    cmd(CHAT, "Read the last reply aloud", "/speak", "", Run::Voice(voice::Do::SpeakLast)),
    cmd(CHAT, "Speech model and language", "/speech", "", Run::Voice(voice::Do::Settings)),
    cmd(CHAT, "Check for agents again", "/check-agents", "shift+f5", Run::CheckAgents),
    cmd(CHAT, "Skills", "/skills", "ctrl+shift+s", Run::Skills),
    cmd(CHAT, "Model", "/model", "ctrl+m", Run::Menu(menus::MODEL)),
    cmd(CHAT, "Mode", "/mode", "ctrl+o", Run::Menu(menus::MODE)),
    cmd(CHAT, "Auto-approve mode", "/auto", "", Run::Mode("/auto")),
    cmd(CHAT, "Manual approval mode", "/manual", "", Run::Mode("/manual")),
    cmd(CHAT, "Accept-edits mode", "/accept-edits", "", Run::Mode("/accept-edits")),
    cmd(CHAT, "Reasoning effort", "/effort", "ctrl+e", Run::Menu(menus::EFFORT)),
    cmd(CHAT, "Suggestion: map this repo", "/suggest-1", "shift+f1", Run::Suggest(0)),
    cmd(CHAT, "Suggestion: run the tests", "/suggest-2", "shift+f2", Run::Suggest(1)),
    cmd(CHAT, "Suggestion: review my diff", "/suggest-3", "shift+f3", Run::Suggest(2)),
    cmd(CHAT, "Suggestion: plan a feature", "/suggest-4", "shift+f4", Run::Suggest(3)),
    cmd(CHAT, "New session", "/new", "ctrl+n", Run::NewSession),
    cmd(CHAT, "Resume a session", "/resume", "ctrl+s", Run::Sessions),
    cmd(CHAT, "Rename the session", "/rename", "", Run::RenameSession),
    cmd(CHAT, "Sign in to the active agent", "/login", "", Run::Login),
    cmd(CHAT, "Join a Claude Remote Control session", "/rc", "", Run::RemoteControl),
    cmd(CHAT, "Open a folder", "/open-folder", "ctrl+shift+d", Run::OpenFolder),
    cmd(CHAT, "Pause or resume all work", "/pause", "alt+z", Run::Pause),
    cmd(CHAT, "Link or unlink phone", "/remote", "ctrl+shift+l", Run::Remote),
    cmd(CHAT, "Copy the phone link URL", "/copy-url", "ctrl+shift+r", Run::CopyUrl),
    cmd(CHAT, "Pairing: the codes match", "/remote accept", "", Run::PairDecision(true)),
    cmd(CHAT, "Pairing: reject the device", "/remote reject", "", Run::PairDecision(false)),
    cmd(CHAT, "Forget linked devices", "/remote forget", "", Run::ForgetDevices),
    cmd(CHAT, "Save to the cloud", "/cloud save", "alt+s", Run::CloudSave),
    cmd(CHAT, "Sync cloud conversations", "/cloud sync", "ctrl+shift+g", Run::CloudSync),
    cmd(CHAT, "Cloud repository status", "/cloud status", "alt+t", Run::CloudJob(cloud::Job::Status)),
    cmd(CHAT, "Initialize the cloud repository", "/cloud init", "alt+i", Run::CloudJob(cloud::Job::Init)),
    cmd(CHAT, "Next cloud location", "/cloud next", "alt+l", Run::CloudNext),
    info(CHAT, "Move in a model or skills list", "↑ ↓, K J, Tab / Shift+Tab"),
    info(READ, "Choose a part", "↑ ↓, K J, Tab / Shift+Tab"),
    info(READ, "First or latest part", "Home / End"),
    info(READ, "Fold / unfold / toggle the part", "← → or H L / Enter, Space, O"),
    info(READ, "Previous / next tool or subagent", "[ / ]"),
    info(READ, "Copy the part / the last reply", "C / Shift+C"),
    info(READ, "Select its text (Shift+arrows, Ctrl+C, Esc)", "V"),
    info(READ, "Skills and files changed: here / all", "F / Shift+F"),
    info(READ, "Show or hide latest thinking", "T"),
    info(READ, "Back to the composer", "I or Esc"),
    info(READ, "Allow once / always / deny", "Y / A / N"),
    cmd(READ, "Scroll up", "/page-up", "pageup", Run::Scroll(-1.0)),
    cmd(READ, "Scroll down", "/page-down", "pagedown", Run::Scroll(1.0)),
    cmd(READ, "Jump to the top", "/top", "alt+pageup", Run::Scroll(-1e6)),
    cmd(READ, "Jump to the latest", "/bottom", "alt+pagedown", Run::Scroll(1e6)),
    cmd(READ, "Show or hide latest thinking", "/thought", "ctrl+r", Run::Thought),
    cmd(READ, "Previous tool", "/prev-tool", "alt+k", Run::Tool(-1)),
    cmd(READ, "Next tool", "/next-tool", "alt+j", Run::Tool(1)),
    cmd(READ, "Open or close the tool", "/tool", "alt+o", Run::ToggleTool),
    cmd(READ, "Copy the last reply", "/copy", "", Run::CopyReply),
    cmd(READ, "Open the latest image", "/open-image", "alt+v", Run::OpenImage),
    cmd(READ, "Skills used and files changed", "/changes", "", Run::Touched),
    cmd(READ, "Allow once", "/allow", "alt+y", ALLOW),
    cmd(READ, "Always allow", "/always", "alt+a", ALWAYS),
    cmd(READ, "Deny", "/deny", "alt+n", DENY),
    info(TABS, "Choose a tab", "← →, H L, Tab / Shift+Tab"),
    info(TABS, "Go to it", "Enter"),
    info(TABS, "Move it", "Shift + ← → or H L"),
    info(TABS, "Pin or unpin / close", "P / X"),
    info(TABS, "Rename the focused tab", "R"),
    info(TABS, "Duplicate the focused tab", "D"),
    info(TABS, "Close the others / those to the right", "O / E"),
    info(TABS, "Move it to a new window", "W"),
    info(TABS, "Choose a new tab type", "N"),
    info(TABS, "New: current agent, bash, files", "A B F"),
    info(TABS, "Leave tab mode", "Esc"),
    cmd(TABS, "Pin or unpin tab", "/pin-tab", "", Run::Tab),
    cmd(TABS, "Move tab left", "/move-tab left", "", Run::Tab),
    cmd(TABS, "Move tab right", "/move-tab right", "", Run::Tab),
    cmd(TABS, "Rename tab", "/rename-tab", "", Run::Tab),
    cmd(TABS, "Duplicate tab", "/duplicate-tab", "", Run::Tab),
    cmd(TABS, "Move tab to a new window", "/move-to-window", "", Run::Tab),
    cmd(TABS, "Close other tabs", "/close-other-tabs", "", Run::Tab),
    cmd(TABS, "Close tabs to the right", "/close-tabs-right", "", Run::Tab),
    info(SIDE, "Agents, folder, model, mode, effort, sessions, cloud, commands", "1 … 8"),
    info(SIDE, "Previous / next part", "← →, H L, Tab / Shift+Tab"),
    info(SIDE, "Move to the part in that direction", "Ctrl + arrows or H J K L"),
    info(SIDE, "Move within the selector block", "Arrows / H J K L"),
    info(SIDE, "Choose a row", "↑ ↓ or K J"),
    info(SIDE, "Use it (open a conversation)", "Enter"),
    info(SIDE, "Open session in a new tab", "Ctrl+Enter"),
    info(SIDE, "Open session in a background tab", "Ctrl+Shift+Enter"),
    info(SIDE, "New session", "N"),
    info(SIDE, "Rename the session", "F2"),
    info(SIDE, "Delete the session (press twice)", "Delete"),
    info(SIDE, "Sync cloud conversations", "S"),
    info(SIDE, "Save to the cloud", "C"),
    info(SIDE, "Lower pane: commands or keys", "B"),
    info(SIDE, "Resize the pane", "Shift + ↑ ↓ or K J"),
    info(SIDE, "Narrow / widen panel", "Shift+- / Shift+="),
    info(SIDE, "Back to the tab", "Esc"),
    cmd(SIDE, "Taller session list", "/more-sessions", "alt+equals", Run::Split(0.08)),
    cmd(SIDE, "Taller command list", "/more-commands", "alt+minus", Run::Split(-0.08)),
    info(DOCK, "Choose a file", "↑ ↓, K J, Tab / Shift+Tab"),
    info(DOCK, "Folder up / open", "← → or H L, Enter"),
    info(DOCK, "Edit / default app / link to chat", "E / O / C"),
    info(DOCK, "Show Markdown in the inspector", "I"),
    info(DOCK, "Terminal: current / selected folder", "T, Alt+T / Shift+T"),
    info(DOCK, "New file / folder", "N / M"),
    info(DOCK, "Focus path bar", "P, /, Ctrl+L, Alt+D"),
    info(DOCK, "Trash / refresh", "Del / R"),
    info(DOCK, "Narrow / widen panel", "Shift+- / Shift+="),
    info(DOCK, "Back to the tab", "Esc"),
    info(LOOK, "Plan, sessions, limits, remote (again: open or close)", "1 … 4"),
    info(LOOK, "Document, build (Manual mode)", "5 / 6"),
    info(LOOK, "Previous / next card", "← →, H L, Tab / Shift+Tab"),
    info(LOOK, "Card above / below", "Ctrl + ↑ ↓ or K J"),
    info(LOOK, "Choose a row (the header is the first)", "↑ ↓ or K J"),
    info(LOOK, "Use it (switch, copy, share, open or close)", "Enter / Space"),
    info(LOOK, "Narrow / widen panel", "Shift+- / Shift+="),
    info(LOOK, "Back to the tab", "Esc"),
    cmd(LOOK, "Steps card", "/card steps", "alt+5", Run::Card(Card::Steps)),
    cmd(LOOK, "Active sessions card", "/card sessions", "alt+6", Run::Card(Card::Sessions)),
    cmd(LOOK, "Limits card", "/card limits", "alt+7", Run::Card(Card::Limits)),
    cmd(LOOK, "Remote card", "/card remote", "alt+8", Run::Card(Card::Remote)),
    cmd(LOOK, "Document card", "/card document", "", Run::Card(Card::Document)),
    cmd(LOOK, "Build card", "/card build", "", Run::Card(Card::Build)),
    cmd(LOOK, "Scroll inspector up", "/inspector-up", "shift+pageup", Run::ScrollInspector(-1.0)),
    cmd(LOOK, "Scroll inspector down", "/inspector-down", "shift+pagedown", Run::ScrollInspector(1.0)),
    info(FILES, "Choose a file", "↑ ↓, K J, Tab / Shift+Tab"),
    info(FILES, "Folder up / open", "← → or H L, Enter"),
    info(FILES, "Edit / default app / link to chat", "E / O / C"),
    info(FILES, "Terminal: current / selected folder", "T, Alt+T, F5 / Shift+T"),
    info(FILES, "New file / folder", "N / M"),
    info(FILES, "Focus path bar", "P, /, Ctrl+L, Alt+D"),
    info(FILES, "Trash / refresh", "Del / R"),
    info(FILES, "Show Markdown in the inspector", "I"),
    info(GIT, "Choose the tab's folder", "Ctrl+Shift+O"),
    info(GIT, "Chart, issues, pull requests / next mode", "1 2 3 / V"),
    info(GIT, "Switch between changed files and graph", "Tab / Shift+Tab"),
    info(GIT, "Choose a commit or file", "↑ ↓ or K J"),
    info(GIT, "Open file diff / jump to files", "Enter"),
    info(GIT, "Sync current branch with origin", "S"),
    info(GIT, "Checkout selected commit or branch", "C"),
    info(GIT, "Copy selected commit hash", "Y"),
    info(GIT, "Refresh commit graph", "R"),
    info(GIT, "Issue or PR: open, filter / back to the list", "Enter, F / Esc"),
    info(GIT, "Ask the agent: insight or review / debug", "I / D"),
    info(GIT, "Fix in chat / open its chat / browser", "X / G / O"),
    info(GIT, "PR: ask about the file / next, previous finding", "A / N, P"),
    cmd(TERM, "Next shell or agent TUI", "/terminal-next", "alt+shift+j", Run::TerminalKind),
    info(TERM, "Copy selection (or Ctrl+C) / paste", "Ctrl+Shift+C / V"),
    info(TERM, "Scroll back / forward", "Shift+PageUp / Down"),
    info(TERM, "Zoom text in / out / reset", "Alt+Shift+= - 0"),
    info(TERM, "Morph / shrink window around guide", "Alt+Shift+M"),
    info(TERM, "Interrupt / exit shell (EOF)", "Ctrl+C / Ctrl+D"),
    info(TERM, "Clear screen", "Ctrl+L"),
    info(TERM, "Previous / next history", "↑ ↓, Ctrl+P / N"),
    info(TERM, "Search history (reverse / forward)", "Ctrl+R / Ctrl+S"),
    info(TERM, "Complete / previous completion", "Tab / Shift+Tab"),
    info(TERM, "Line start / end (Ctrl+A selects all in PS)", "Home/End, Ctrl+A/E"),
    info(TERM, "Word left / right", "Ctrl+← / →"),
    info(TERM, "Delete word left (Alt+Bksp in bash)", "Ctrl+Bksp, Ctrl+W"),
    info(TERM, "Delete word right", "Ctrl+Del"),
    info(TERM, "Delete to start / end (Esc clears line in PS)", "Ctrl+U / K, Esc"),
    info(TERM, "Suspend (bash) or undo (PS) / yank or redo", "Ctrl+Z / Ctrl+Y"),
    info(TERM, "Select on prompt line (PSReadLine)", "Shift+← →, Home, End"),
    info(TERM, "Every other key goes to the shell (F1–F12 too)", "Any key"),
    info(EDIT, "Save / open / close", "Ctrl+S / O / Q"),
    info(EDIT, "Find / go to line", "Ctrl+F / L"),
    info(EDIT, "Next / previous match", "Ctrl+N / P"),
    info(EDIT, "Undo / redo", "Ctrl+Z / Y"),
    info(EDIT, "Move line / comment", "Alt+↑ ↓ / Ctrl+/"),
    info(EDIT, "Command (>) / shell ($)", "Ctrl+E / Alt+E"),
    info(EDIT, "Multi-cursor / wrap", "Alt+S W C / Alt+Z"),
    info(EDIT, "Splits / all micro keys", "Ctrl+A D / Ctrl+G"),
    info(PREFS, "Scroll / choose / use", "↑ ↓ or K J / Tab / Space"),
    info(PREFS, "Next / previous Settings tab", "Ctrl+Tab / Ctrl+Shift+Tab"),
    info(PREFS, "Search / open a tab by command", "/ / /settings <tab>"),
    info(PREFS, "Close", "Esc"),
];

/// Second keys of listed commands (their titles mention them), with where they work.
const ALIASES: &[(&str, &str, Group)] = &[
    // The older composer key; terminal (clear), editor (go to line), files (path bar) and sidebar/inspector (Ctrl+→) keep it.
    ("ctrl+l", "/composer-mode", GLOBAL),
    // The chat's workspace key; an editor (duplicate line) or a terminal (EOF) keeps it.
    ("ctrl+d", "/workspace", CHAT),
];

/// Whether a key of `group` that does `run` works in `mode`.
fn active_in(group: Group, run: Run, mode: Mode) -> bool {
    if mode == Mode::Terminal {
        return matches!(group, Group::Switch | Group::Notices) || matches!(run, Run::PanelZoom(_) | Run::ToggleGuideFit);
    }
    match group {
        Group::Switch | Group::Global | Group::Notices => true,
        // The agent tab's commands, from anywhere that shows or drives it.
        CHAT => matches!(mode, Mode::Composer | Mode::Conversation | Mode::Sidebar),
        READ => matches!(mode, Mode::Composer | Mode::Conversation),
        Group::In(own) => own == mode,
    }
}

/// Whether the app's keymap may take this key press in `mode`. Keys the table doesn't list
/// (F6, Ctrl+Q, a config file's own) work everywhere but in a terminal.
pub fn key_active(key: egui::Key, mods: egui::Modifiers, mode: Mode) -> bool {
    let pressed = |spec: &str| KeySpec::parse(spec).is_ok_and(|k| k.matches(key, mods));
    let listed = COMMANDS
        .iter()
        .filter(|c| c.run != Run::Info && !c.key.is_empty())
        .find(|c| pressed(c.key))
        .map(|c| (c.group, c.run));
    let alias = || {
        let &(_, slash, group) = ALIASES.iter().find(|(k, ..)| pressed(k))?;
        Some((group, find(slash)?.run))
    };
    listed.or_else(alias).map_or(mode != Mode::Terminal, |(group, run)| active_in(group, run, mode))
}

/// The guide of `mode`: (keys, what they do).
pub fn guide(mode: Mode) -> Vec<(&'static str, &'static str)> {
    COMMANDS.iter().filter(|c| c.group == Group::In(mode) && c.run == Run::Info).map(|c| (c.key, c.title)).collect()
}

/// The mode switching keys: (keys, the mode).
pub fn switch_guide() -> Vec<(String, &'static str)> {
    COMMANDS.iter().filter(|c| c.group == Group::Switch).map(|c| (key_label(c), c.title)).collect()
}

/// The action that runs the table's first command doing `run`.
pub fn action_of(run: Run) -> Option<Action> {
    COMMANDS.iter().find(|c| c.run == run).map(|c| action(c.slash))
}

/// Scrolls the conversation by `pages` on its next draw.
pub fn scroll_by(ctx: &egui::Context, pages: f32) {
    ctx.data_mut(|d| d.insert_temp(scroll_id(CONVERSATION), pages));
}

/// The table's entry for an exact `/command` (with its argument).
pub fn find(line: &str) -> Option<&'static Command> {
    let line = match line.trim() {
        "/help" | "/keybinds" => "/keys",
        "/config" | "/settings-mode" => "/settings",
        "/compose" => "/composer-mode",
        "/focus-sidebar" => "/sidebar-mode",
        "/focus-inspector" => "/inspector-mode",
        "/cd" => "/workspace",
        "/edit" | "/open" => "/editor",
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
    let elsewhere = matches!(run, Run::Agent(_) | Run::Mode(_) | Run::NewSession | Run::Pause | Run::Remote);
    (!elsewhere).then(|| action(line))
}

/// Commands with a free argument, which the table can't list one by one.
fn has_argument(line: &str) -> bool {
    line.strip_prefix("/theme ").and_then(ThemeMode::parse).is_some()
        || settings_tab(line).is_some()
        || editor_arg(line).is_some()
        || hex_arg(line).is_some()
        || rename_arg(line).is_some()
        || line.starts_with("/continue ")
        || rc_arg(line).is_some()
        || task_arg(line).is_some()
        || image_arg(line).is_some()
        || files_arg(line).is_some()
        || forge_arg(line).is_some()
        || shell_arg(line).is_some()
}

/// `/terminal cmd|bash|wsl|ps1`.
fn shell_arg(line: &str) -> Option<terminal::Shell> {
    line.strip_prefix("/terminal ").and_then(terminal::Shell::parse)
}

fn editor_arg(line: &str) -> Option<&str> {
    line.strip_prefix("/editor ")
        .or_else(|| line.strip_prefix("/edit "))
        .or_else(|| line.strip_prefix("/open "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn hex_arg(line: &str) -> Option<&str> {
    line.strip_prefix("/hex ").map(str::trim).filter(|s| !s.is_empty())
}

/// `/rename <title>`.
fn rename_arg(line: &str) -> Option<&str> {
    line.strip_prefix("/rename ").map(str::trim).filter(|s| !s.is_empty())
}

/// `/rc <link>`.
fn rc_arg(line: &str) -> Option<&str> {
    line.strip_prefix("/rc ").map(str::trim).filter(|s| !s.is_empty())
}

/// `/task <name>`: a command of the project's own list.
fn task_arg(line: &str) -> Option<&str> {
    line.strip_prefix("/task ").map(str::trim).filter(|s| !s.is_empty())
}

/// `/image <path>`.
fn image_arg(line: &str) -> Option<&str> {
    line.strip_prefix("/image ").map(str::trim).filter(|s| !s.is_empty() && *s != "remove")
}

/// `/issues <number>` and `/prs <number>`.
fn forge_arg(line: &str) -> Option<(View, &str)> {
    let (command, number) = line.split_once(' ')?;
    let view = match command {
        "/issues" | "/issue" => View::Issues,
        "/prs" | "/pr" | "/mrs" => View::Pulls,
        _ => return None,
    };
    let number = number.trim();
    number.trim_start_matches(['#', '!']).parse::<u64>().is_ok().then_some((view, number))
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
    let listed = COMMANDS.iter().filter(|c| !matches!(c.run, Run::Info | Run::Menu(_)) && !c.key.is_empty());
    let aliases = ALIASES.iter().map(|&(key, slash, _)| (key, slash));
    for (key, slash) in listed.map(|c| (c.key, c.slash)).chain(aliases) {
        keymap = keymap.bind(key, action(slash));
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
    key_text(c.key)
}

/// A key spec (`"alt+shift+g"`) as shown to the user (`Alt+Shift+G`).
pub fn key_text(spec: &str) -> String {
    KeySpec::parse(spec).map_or_else(
        |_| String::new(),
        |k| k.to_string().replace("Equals", "=").replace("Minus", "-").replace("Comma", ",").replace("Period", ".").replace("Backtick", "`"),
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
        if let Some(rest) = line.strip_prefix("/theme ").filter(|r| !r.trim().eq_ignore_ascii_case("prev")) {
            shell.with_loaded(|acrux| {
                if let Some(mode) = ThemeMode::parse(rest) {
                    acrux.set_theme(mode);
                } else if let Some(id) = acrux.prefs.custom_themes.iter()
                    .find(|t| t.name.eq_ignore_ascii_case(rest.trim()))
                    .map(|t| t.id.clone())
                {
                    acrux.select_custom_theme(&id);
                } else {
                    acrux.set_toast(format!("Unknown theme: {rest}"));
                }
            });
        } else if let Some(which) = shell_arg(line) {
            shell.with_loaded(|acrux| {
                if !windows::instead(acrux, &TabCmd::NewTerminal(which)) {
                    acrux.open_terminal(None, which);
                }
            });
        } else if let Some(loc) = hex_arg(line) {
            shell.with_loaded(|acrux| {
                let path = acrux.locate(loc);
                acrux.open_editor_as(Some(path), None, true);
            });
        } else if let Some(loc) = editor_arg(line) {
            shell.with_loaded(|acrux| {
                let (_, ln) = super::files::split_location(loc);
                let path = acrux.locate(loc);
                acrux.open_editor(Some(path), ln.map(|n| n as usize));
            });
        } else if let Some(name) = line.strip_prefix("/continue ") {
            shell.with_loaded(|acrux| match (acrux.active_state(), BackendKind::parse(name)) {
                (Some(state), Some(target)) if target != state.backend => acrux.continue_chat(&state, target),
                (None, _) => acrux.set_toast(NO_SESSION),
                _ => acrux.set_toast("Choose a different available agent"),
            });
        } else if let Some(title) = rename_arg(line) {
            shell.with_loaded(|acrux| match sidebar::current_session(acrux) {
                Some(s) => acrux.send(Cmd::RenameSession { backend: s.backend, id: s.id, title: title.to_owned() }),
                None => acrux.set_toast(NO_SESSION),
            });
        } else if let Some(link) = rc_arg(line) {
            shell.with_loaded(|acrux| {
                if let Err(problem) = menus::join_remote_control(&acrux.ctx, link) {
                    acrux.set_toast(problem);
                }
            });
        } else if let Some(name) = task_arg(line) {
            shell.with_loaded(|acrux| super::tasks::start_named(acrux, name));
        } else if let Some(path) = image_arg(line) {
            shell.with_loaded(|acrux| acrux.attach_image(Some(path)));
        } else if let Some(dir) = files_arg(line) {
            app.set_focus(Some(Name::from_static("body")));
            shell.with_loaded(|acrux| {
                leave_text(acrux);
                let path = acrux.locate(dir);
                acrux.open_files(Some(path));
            });
        } else if let Some((view, number)) = forge_arg(line) {
            app.set_focus(Some(Name::from_static("body")));
            shell.with_loaded(|acrux| {
                leave_text(acrux);
                acrux.open_forge(view, number);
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
            // Tab mode takes over from whichever panel had the keyboard.
            if line == "/tab-mode" {
                app.set_focus(Some(Name::from_static("body")));
            }
            let mut focus_body = false;
            shell.with_loaded(|acrux| match parsed {
                Ok(cmd) => {
                    if acrux.mode == Mode::App && matches!(cmd, TabCmd::Select(_)) {
                        focus_body = true;
                    }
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
            let mut chosen = c.run;
            shell.with_loaded(|acrux| {
                let nav = &acrux.sidebar;
                let on_keys = acrux.mode == Mode::Sidebar && nav.show_keys && nav.section == Section::Commands;
                let can_cycle = match (acrux.mode, c.run) {
                    (Mode::Files, Run::ModeFiles) => acrux.tabs.iter().filter(|t| t.files().is_some()).count() > 1,
                    (Mode::Editor, Run::ModeEditor) => acrux.tabs.iter().filter(|t| t.editor().is_some()).count() > 1,
                    (Mode::Terminal, Run::ModeTerminal) => acrux.tabs.iter().filter(|t| t.terminal().is_some()).count() > 1,
                    (Mode::Git, Run::ModeGit) => acrux.tabs.iter().filter(|t| t.git().is_some()).count() > 1,
                    _ => false,
                };
                chosen = if on_keys && c.run == Run::Keys {
                    Run::HideKeys
                } else if c.run == Run::Keys && !acrux.has_sidebar() {
                    // Manual mode's other tabs have no AI sidebar to list them in.
                    Run::KeysPage
                } else {
                    toggled(acrux.mode, c.run, can_cycle)
                };
            });
            let focus = match chosen {
                Run::Keys | Run::FocusSidebar | Run::QuickCommands | Run::Sessions => Some("sidebar"),
                Run::FocusFileSidebar => Some("files"),
                Run::FocusInspector => Some("inspector"),
                Run::FocusComposer
                | Run::FocusConversation
                | Run::Touched
                | Run::Workspace
                | Run::ModeFiles
                | Run::ModeTerminal
                | Run::ModeEditor
                | Run::ModeGit
                | Run::Leave
                | Run::HideKeys
                | Run::Editor
                | Run::Hex
                | Run::Terminal
                | Run::Files
                | Run::Git
                | Run::Forge(_) => Some("body"),
                _ => None,
            };
            if let Some(focus) = focus {
                app.set_focus(Some(Name::from_static(focus)));
            }
            shell.with_loaded(|acrux| run(acrux, chosen));
        }
        app.request_repaint();
        Ok(())
    }
}

/// Selecting the mode already in use leaves it, except Files, Editor, Terminal and Git modes
/// cycle open tabs of their kind when more than one is open.
fn toggled(mode: Mode, run: Run, can_cycle: bool) -> Run {
    match (mode, run) {
        (Mode::Composer, Run::FocusComposer) => Run::FocusConversation,
        (Mode::Conversation, Run::FocusConversation) => Run::FocusComposer,
        (Mode::Files, Run::ModeFiles)
        | (Mode::Terminal, Run::ModeTerminal)
        | (Mode::Editor, Run::ModeEditor)
        | (Mode::Git, Run::ModeGit)
            if !can_cycle =>
        {
            Run::FocusComposer
        }
        (Mode::Sidebar, Run::FocusSidebar) | (Mode::FileSidebar, Run::FocusFileSidebar) | (Mode::Inspector, Run::FocusInspector) => Run::Leave,
        _ => run,
    }
}

/// Closes whatever holds the keyboard, before another mode takes it.
pub fn close_all(acrux: &mut Acrux) {
    acrux.sidebar.drawer = false;
    acrux.file_sidebar.drawer = false;
    acrux.overlay = Overlay::None;
    acrux.read_conversation = false;
    acrux.sidebar.open = None;
    acrux.inspector.keyboard = false;
}

/// Brings the nearest tab that `is` the kind to the front (the active one first unless
/// `skip_active` is set), or opens one, with any menu closed.
fn go_tab(acrux: &mut Acrux, is: fn(&Tab) -> bool, open: fn(&mut Acrux), skip_active: bool) {
    close_all(acrux);
    let (len, at) = (acrux.tabs.len(), acrux.active);
    let start = usize::from(skip_active && len > 1);
    match (start..len).map(|i| (at + i) % len).find(|&i| is(&acrux.tabs[i])) {
        Some(i) => acrux.select(i),
        None => open(acrux),
    }
    // A tool tab takes the keyboard again, even one that was already in front.
    acrux.tool_focused = None;
}

fn agent_tab(acrux: &mut Acrux) {
    go_tab(acrux, |t| t.agent().is_some(), |a| a.new_tab(None), false);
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

/// Expands or collapses what is current: the inspector's selected tool (or its cards), the
/// sidebar's list, else the conversation's part (the cursor's in conversation mode, otherwise the
/// latest tool call or thinking), else the inspector's cards.
fn fold(acrux: &mut Acrux) {
    let mode = acrux.mode;
    match mode {
        Mode::Inspector => inspector::fold(acrux),
        Mode::Sidebar if sidebar::fold(acrux) => {}
        _ => {
            if !conversation::fold_current(acrux) {
                inspector::fold_cards(acrux);
            }
        }
    }
}

mod actions;

fn run(acrux: &mut Acrux, run: Run) {
    let ctx = acrux.ctx.clone();
    match run {
        Run::Keys => actions::show_keys(acrux),
        Run::HideKeys => {
            acrux.sidebar.show_keys = false;
            actions::leave(acrux);
        }
        Run::KeysPage => {
            acrux.menus.tab = SettingsTab::Keys;
            acrux.overlay = Overlay::Settings;
        }
        Run::Fold => fold(acrux),
        Run::FileSidebar => file_sidebar::toggle(acrux),
        Run::ManualMode(to) => manual::set(acrux, to.unwrap_or(!acrux.prefs.manual_mode)),
        Run::Task(slot) => super::tasks::start(acrux, slot),
        Run::FocusFileSidebar => {
            close_all(acrux);
            leave_text(acrux);
            file_sidebar::focus(acrux);
        }
        Run::Sidebar => sidebar::apply(acrux, sidebar::Act::Collapse, &ctx),
        Run::Inspector => inspector::toggle(acrux),
        Run::FocusComposer => {
            agent_tab(acrux);
            acrux.focus_composer = true;
        }
        Run::FocusConversation => actions::focus_conversation(acrux),
        Run::Touched => {
            actions::focus_conversation(acrux);
            if let Some(s) = acrux.active_state() {
                conversation::panel::open(acrux, &s, true);
            }
        }
        Run::ModeFiles => actions::focus_files(acrux),
        Run::ModeTerminal => actions::focus_terminal(acrux),
        Run::ModeEditor => actions::focus_editor(acrux),
        Run::ModeGit => actions::focus_git(acrux),
        Run::Leave => actions::leave(acrux),
        Run::FocusSidebar => {
            close_all(acrux);
            actions::agent_for_sidebar(acrux);
            leave_text(acrux);
            sidebar::focus_section(acrux, acrux.sidebar.section, false);
        }
        Run::QuickCommands => {
            acrux.overlay = Overlay::None;
            acrux.sidebar.show_keys = false;
            actions::agent_for_sidebar(acrux);
            leave_text(acrux);
            sidebar::focus_section(acrux, Section::Commands, false);
        }
        Run::Sessions => {
            acrux.overlay = Overlay::None;
            leave_text(acrux);
            sidebar::focus_section(acrux, Section::Sessions, false);
        }
        Run::RenameSession => actions::rename_session(acrux),
        Run::Login => match acrux.active_state() {
            Some(s) if s.remote_peer => acrux.set_toast("Sign in on the linked computer"),
            Some(s) => {
                let agent = s.backend;
                acrux.menus.tab = SettingsTab::Accounts;
                acrux.overlay = Overlay::Settings;
                menus::sign_in(acrux, agent);
            }
            None => {}
        },
        Run::RemoteControl => {
            leave_text(acrux);
            menus::open_remote_control(acrux);
        }
        Run::Workspace => actions::workspace(acrux),
        Run::FocusInspector => {
            close_all(acrux);
            leave_text(acrux);
            inspector::focus(acrux);
        }
        Run::Pet => super::pet::open(acrux),
        Run::Theme(step) => acrux.cycle_theme(step),
        Run::Split(by) => {
            let split = (acrux.prefs.sidebar_split + by).clamp(0.15, 0.85);
            sidebar::apply(acrux, sidebar::Act::SetSplit(split), &ctx);
        }
        Run::Usage if windows::instead(acrux, &TabCmd::NewUsage) => {}
        Run::Usage => acrux.open_usage(&ctx),
        Run::Letter => super::news::open_letter(acrux),
        Run::Recap => super::news::open_recap(acrux),
        Run::Editor if windows::instead(acrux, &TabCmd::NewEditor) => {}
        Run::Editor => acrux.open_editor(None, None),
        Run::Hex => acrux.open_editor_as(None, None, true),
        Run::Pwd => {
            let cwd = acrux.focused_cwd();
            acrux.set_toast(if cwd.is_empty() { "(default workspace)".to_owned() } else { cwd });
        }
        Run::Terminal if windows::instead(acrux, &TabCmd::NewTerminal(terminal::Shell::Default)) => {}
        Run::Terminal => acrux.open_terminal(None, terminal::Shell::Default),
        Run::TerminalKind => acrux.cycle_terminal(),
        Run::Files if windows::instead(acrux, &TabCmd::NewFiles) => {}
        Run::Files => {
            acrux.overlay = Overlay::None;
            acrux.sidebar.open = None;
            leave_text(acrux);
            acrux.open_files(None);
        }
        Run::Git if windows::instead(acrux, &TabCmd::NewGit) => {}
        Run::Git => {
            acrux.overlay = Overlay::None;
            acrux.sidebar.open = None;
            leave_text(acrux);
            acrux.open_git();
        }
        Run::Forge(view) => {
            acrux.overlay = Overlay::None;
            acrux.sidebar.open = None;
            leave_text(acrux);
            acrux.open_forge(view, "");
        }
        Run::Menu(name) => menus::toggle(acrux, name),
        Run::Restart(request) => super::restart::request(acrux, request),
        Run::Agent(kind) => {
            if acrux.active_state().as_ref().is_none_or(|s| s.backend != kind) {
                sidebar::apply(acrux, sidebar::Act::Agent(kind), &ctx);
            }
        }
        Run::OpenFolder => sidebar::apply(acrux, sidebar::Act::ChooseFolder, &ctx),
        Run::NewSession => sidebar::apply(acrux, sidebar::Act::NewSession, &ctx),
        Run::Mode(command) => acrux.send(Cmd::Submit((*command).to_owned())),
        Run::Pause => acrux.send(Cmd::Palette("toggle_pause".to_owned())),
        Run::Remote => acrux.send(Cmd::ToggleRemote),
        Run::PairDecision(accept) => acrux.send(Cmd::PairDecision(accept)),
        Run::ForgetDevices => acrux.send(Cmd::ForgetDevices),
        Run::CopyUrl => match acrux.active_state().as_ref().and_then(|s| s.remote_url.clone()) {
            Some(url) => {
                ctx.copy_text(url);
                acrux.set_toast("Copied the phone link URL");
            }
            None => acrux.set_toast("The phone link is off"),
        },
        Run::Scroll(pages) => scroll_by(&ctx, pages),
        Run::ScrollInspector(pages) => {
            ctx.data_mut(|d| d.insert_temp(scroll_id(INSPECTOR), pages));
        }
        Run::Thought => acrux.send(Cmd::Palette("toggle_thought".to_owned())),
        Run::Tool(step) => actions::step_tool(acrux, step),
        Run::ToggleTool => actions::toggle_tool(acrux),
        Run::CopyReply => actions::copy_reply(acrux),
        Run::Permission(kinds) => actions::permission(acrux, kinds),
        Run::Card(card) => {
            if !acrux.prefs.show_inspector {
                inspector::toggle(acrux);
            }
            inspector::toggle_card(acrux, card);
        }
        Run::LastTab => tabs::run(acrux, TabCmd::Last),
        Run::Notice(what) => super::notices::apply(acrux, None, what),
        Run::Suggest(i) => {
            if acrux.active_state().as_ref().is_some_and(|s| s.items.is_empty())
                && let Some(prompt) = home::suggestion(i)
            {
                acrux.send(Cmd::Submit(prompt.to_owned()));
            }
        }
        Run::Voice(what) => acrux.voice(what),
        Run::AttachImage => acrux.attach_image(None),
        Run::RemoveImage => {
            if !acrux.focused_mut().is_some_and(|tab| tab.images.remove_last()) {
                acrux.set_toast("No image is attached");
            }
        }
        Run::OpenImage => actions::open_image(acrux),
        Run::CheckAgents => acrux.send(Cmd::DetectAgents),
        Run::Skills => menus::toggle_skills(acrux),
        Run::CloudSave => cloud::save(acrux),
        Run::CloudSync => cloud::sync(acrux),
        Run::CloudJob(job) => {
            let location = acrux.config.active_location();
            cloud::job(acrux, job, location, None);
        }
        Run::CloudNext => cloud::next_location(acrux),
        Run::ToggleGuideFit => actions::toggle_guide_fit(acrux),
        Run::PanelZoom(delta) => actions::panel_zoom(acrux, delta),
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
    fn the_table_is_in_section_order_with_mode_switching_first() {
        let at = |c: &Command| Group::ALL.iter().position(|g| *g == c.group).unwrap();
        assert!(COMMANDS.windows(2).all(|w| at(&w[0]) <= at(&w[1])));
        assert_eq!(COMMANDS[0].group, Group::Switch);
    }

    #[test]
    fn keys_depend_on_the_mode() {
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let on = key_active;
        // A terminal gives up only the mode switches.
        assert!(on(Key::Space, ctrl, Mode::Terminal));
        assert!(on(Key::H, Modifiers::ALT, Mode::Terminal));
        assert!(on(Key::Comma, ctrl, Mode::Terminal));
        assert!(on(Key::B, ctrl, Mode::Terminal));
        for (key, mods) in [(Key::L, ctrl), (Key::B, ctrl | Modifiers::SHIFT), (Key::Tab, ctrl), (Key::Q, ctrl), (Key::F5, Modifiers::NONE)] {
            assert!(!on(key, mods, Mode::Terminal), "{key:?}");
        }
        // Chat commands belong to the agent's modes, cards to the inspector.
        assert!(on(Key::M, ctrl, Mode::Composer) && !on(Key::M, ctrl, Mode::Files));
        assert!(on(Key::Num5, Modifiers::ALT, Mode::Inspector) && !on(Key::Num5, Modifiers::ALT, Mode::Composer));
        assert!(on(Key::PageUp, Modifiers::NONE, Mode::Conversation) && !on(Key::PageUp, Modifiers::NONE, Mode::Sidebar));
        // Globals and keys the table doesn't know work in every other mode.
        assert!(on(Key::B, ctrl | Modifiers::SHIFT, Mode::Files) && on(Key::Q, ctrl, Mode::Composer));
        for key in [Key::Num1, Key::Num8, Key::Space, Key::I, Key::B, Key::Comma] {
            assert!(on(key, ctrl, Mode::App));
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
        assert!(intercept("/card sessions").is_some());
        assert!(intercept("/theme slate").is_some());
        assert!(intercept("/model opus").is_none());
        assert!(intercept("/tab 2").is_some() && intercept("/settings keys").is_some());
        assert!(intercept("/settings").is_some() && intercept("/setup").is_some() && intercept("/auth").is_some());
        assert!(intercept("/workspace").is_some() && intercept("/cd").is_some() && intercept("/cd /tmp").is_none());
        assert!(intercept("/model").is_some() && intercept("/resume").is_some() && intercept("/resume abc").is_none());
        assert!(intercept("/image").is_some() && intercept("/image remove").is_some() && intercept("/image a b.png").is_some());
        assert_eq!((image_arg("/image a b.png"), image_arg("/image remove")), (Some("a b.png"), None));
        assert!(intercept("/new").is_none());
        assert!(intercept("/continue codex").is_some());
        assert!(intercept("/continue").is_none());
        assert!(intercept("hello").is_none());
        let mut list = vec![SlashCommandInfo { name: "theme".to_owned(), description: String::new() }];
        advertise(&mut list);
        // App commands come first, in `COMMANDS` order.
        let first = COMMANDS.iter().find_map(|c| c.slash.strip_prefix('/').filter(|n| !n.contains(' ') && *n != "theme"));
        assert_eq!(Some(list[0].name.as_str()), first);
        // Every listed tab command is one `tabs` understands.
        for c in COMMANDS.iter().filter(|c| c.run == Run::Tab) {
            assert!(matches!(tabs::parse(c.slash), Some(Ok(_))), "{}", c.slash);
        }
        assert_eq!(list.iter().filter(|c| c.name == "theme").count(), 1);
    }
}
