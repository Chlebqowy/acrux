//! AI and Manual mode: which panel the window is built around (`prefs.manual_mode`).
//!
//! * **AI**: the AI sidebar on the left; the file sidebar (`ui::file_sidebar`) is an extra beside
//!   it, hidden until its key asks for it.
//! * **Manual**: the file sidebar on the left. Agents are one kind of tab, and only those tabs
//!   bring the AI sidebar, beside their conversation. The inspector leads with the project
//!   (Document, Build); its AI cards start folded below.
//!
//! Each mode is a layout of `setup::layouts`; [`layout`] names the one the preference asks for.

use super::panel_width::Room;
use super::{Acrux, Tab, inspector};

pub const AI_LAYOUT: &str = "main";
pub const MANUAL_LAYOUT: &str = "manual";
/// Space between the AI sidebar and the body in Manual mode (the tabs' gap above them).
pub const GAP: f32 = 8.0;

pub fn layout(manual: bool) -> &'static str {
    if manual { MANUAL_LAYOUT } else { AI_LAYOUT }
}

/// Switches the mode and remembers it.
pub fn set(acrux: &mut Acrux, manual: bool) {
    if acrux.prefs.manual_mode == manual {
        return;
    }
    acrux.prefs.manual_mode = manual;
    acrux.sidebar.drawer = false;
    acrux.sidebar.open = None;
    acrux.file_sidebar.drawer = false;
    acrux.inspector.closed = inspector::closed_in(manual);
    if acrux.demo.is_none() {
        acrux.prefs.save();
    }
    acrux.set_toast(if manual { "Manual mode: files first, agents in tabs (Alt+M)" } else { "AI mode (Alt+M)" });
}

impl Acrux {
    /// What the docks share the window with.
    pub(super) fn room(&self) -> Room {
        self.room_in(self.ctx.content_rect().width())
    }

    pub(super) fn room_in(&self, window: f32) -> Room {
        Room { window, agent: self.focused().is_some_and(|tab| tab.agent().is_some()) }
    }

    /// The AI sidebar is docked (Manual mode keeps it to agent tabs).
    pub(super) fn has_sidebar(&self) -> bool {
        self.room().has_sidebar(&self.prefs)
    }

    /// The AI sidebar only fits as a rail here.
    pub(super) fn sidebar_narrow(&self) -> bool {
        self.room().narrow(&self.prefs)
    }

    /// A new tab of the kind the mode is about: an editor in Manual mode, unless an agent is in
    /// front; else an agent.
    pub(super) fn new_default_tab(&mut self) {
        if self.prefs.manual_mode && self.focused().is_none_or(|tab| tab.agent().is_none()) {
            self.open_editor_in(None, None, None, false);
        } else {
            self.new_tab(None);
        }
    }

    /// The folder the focused tab's work is in: its file's, shell's, listing's or agent's, on
    /// this computer; else the file sidebar's.
    pub(crate) fn work_dir(&self) -> std::path::PathBuf {
        let tab = self.focused();
        let file_dir = tab
            .and_then(Tab::editor)
            .filter(|ed| ed.linked().is_none())
            .and_then(|ed| ed.open_path())
            .and_then(|path| std::path::Path::new(path).parent())
            .map(std::path::Path::to_path_buf);
        let shell = tab.and_then(Tab::terminal).filter(|t| t.remote.is_none()).map(|t| t.cwd().into());
        let listing = tab.and_then(Tab::files).filter(|f| f.remote.is_none()).map(|f| f.cwd.clone());
        let agent = self.active_state().filter(|s| !s.remote_peer).map(|s| s.cwd.clone().into());
        file_dir.or(shell).or(listing).or(agent).unwrap_or_else(|| self.sidebar_dir())
    }

    /// The file sidebar's folder (the saved one before it was first drawn).
    pub(crate) fn sidebar_dir(&self) -> std::path::PathBuf {
        match &self.file_sidebar.files {
            Some(files) => files.cwd.clone(),
            None if !self.prefs.files_dir.is_empty() => self.prefs.files_dir.clone().into(),
            None => std::env::current_dir().unwrap_or_default(),
        }
    }
}
