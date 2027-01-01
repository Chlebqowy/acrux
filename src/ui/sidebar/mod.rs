//! Acrux's left sidebar.
//!
//! * **UX from Orbit Deck** (`agytui/src/ui/sidebar.rs` and its keys in `main.rs`): the agent,
//!   workspace, model / mode / effort, sessions and quick commands of the focused tab; Ctrl+Shift+B
//!   hides it; with the keyboard, ←/→ change section, ↑/↓ move (or h j k l, `ui::mode`), Enter uses the row,
//!   Esc closes a list. Every action goes to the tab's engine as the same `Cmd` Deck used.
//! * **UI from Orbit's egui drawer** (`agy-pocket/android-egui/src/drawer.rs`): the head with
//!   the mark, agent tiles, the address row, session rows with avatars, the split handle and
//!   the footer; docked instead of sliding, glass over Acrux's own sky (no Orbit backdrop).
//!
//! Hidden, it folds to a rail with the mark and the agents (`measure` reports the width).

mod cloud;
mod dropdown;
pub(super) mod foot;
mod keylist;
pub(crate) mod lists;
mod pill;
mod session_row;
pub(super) mod top;

use std::sync::Arc;

use egui::{Key, Modifiers, Rect, Ui, pos2};

use super::Shell;
use super::panel_width::Panel;
use super::cloud::CloudState;
use super::commands;
use super::style::Tokens;
use super::glass::{self, Edge};
use crate::orbit::backend::{BackendKind, ResumeMode};
use crate::orbit::cloud::CloudLocation;
use crate::orbit::config::{AppConfig, ThemeMode};
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, PickerKind, PickerOption, SidebarSection};
use crate::prelude::*;

/// Expanded width (Orbit's drawer is 304) and the folded rail.
pub const WIDTH: f32 = 300.0;
pub const RAIL: f32 = 52.0;
/// Side padding inside the panel.
const PAD: f32 = 14.0;
/// The agents in tile order (Orbit's grid order).
pub const AGENTS: [BackendKind; 5] = [BackendKind::Agy, BackendKind::Claude, BackendKind::Codex, BackendKind::Kimi, BackendKind::Local];

/// The agent's name on tags (Orbit's `agentShort`).
pub fn agent_short(kind: BackendKind) -> &'static str {
    match kind {
        BackendKind::Agy => "agy",
        BackendKind::Claude => "Claude",
        BackendKind::Codex => "Codex",
        BackendKind::Kimi => "Kimi",
        BackendKind::Local => "Local",
    }
}

/// Keyboard sections, in the order they appear (←/→ walks this list, like Deck's sections).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Agents,
    Workspace,
    Model,
    Mode,
    Effort,
    Sessions,
    Cloud,
    Commands,
}

impl Section {
    const ORDER: [Section; 8] = [
        Section::Agents,
        Section::Workspace,
        Section::Model,
        Section::Mode,
        Section::Effort,
        Section::Sessions,
        Section::Cloud,
        Section::Commands,
    ];

    fn step(self, by: isize) -> Section {
        let i = Self::ORDER.iter().position(|s| *s == self).unwrap_or(0) as isize;
        Self::ORDER[(i + by).rem_euclid(Self::ORDER.len() as isize) as usize]
    }

    fn is_selector(self) -> bool {
        matches!(self, Self::Workspace | Self::Model | Self::Mode | Self::Effort)
    }

    fn step_visible(self, by: isize, s: Option<&AppState>) -> Section {
        let next = self.step(by);
        if next == Self::Effort && !s.is_some_and(|s| !options(Self::Effort, s).is_empty()) {
            next.step(by)
        } else {
            next
        }
    }

    /// Sections whose rows open as a list under their control.
    fn picker(self) -> Option<PickerKind> {
        match self {
            Section::Model => Some(PickerKind::Model),
            Section::Mode => Some(PickerKind::Mode),
            Section::Effort => Some(PickerKind::Effort),
            _ => None,
        }
    }
}

/// What the sidebar remembers between frames (not saved, except the split in `Prefs`).
#[derive(Debug, Clone, Default)]
pub struct SidebarState {
    /// A narrow window opens the drawer over the body without changing the saved dock.
    pub(crate) drawer: bool,
    pub section: Section,
    pub index: usize,
    /// Tab and row identity, so keyboard focus follows a session as its list reorders.
    session_focus: Option<(u64, String)>,
    /// The list open under a control (mouse or keyboard).
    pub open: Option<Section>,
    /// The keyboard was used since the last click: show the focus ring.
    pub keyboard: bool,
    /// Scroll the keyboard row into view on the next frame.
    pub reveal: bool,
    /// The Commands pane lists the keys instead.
    pub show_keys: bool,
    /// The session whose title is being edited (Orbit mobile's rename form).
    pub rename: Option<session_row::SessionRename>,
    /// The session whose delete was clicked once, and when (a second click deletes it).
    pub armed_delete: Option<(String, std::time::Instant)>,
}

/// What the sidebar asks for; applied after drawing.
#[derive(Debug, Clone)]
pub enum Act {
    Agent(BackendKind),
    Pick(PickerKind, PickerOption),
    Cycle(Section, isize),
    ChooseFolder,
    NewSession,
    OpenSession(crate::orbit::acp::SessionSummary),
    Continue(crate::orbit::acp::SessionSummary, BackendKind),
    OpenSessionInTab { session: crate::orbit::acp::SessionSummary, background: bool },
    OpenSessionInWindow(crate::orbit::acp::SessionSummary),
    Command(usize),
    Open(Option<Section>),
    /// Mouse picked a row: keyboard selection follows it.
    Select(Section, usize),
    SetSplit(f32),
    SetCloudSplit(f32),
    /// Next (1) or previous (-1) colour theme.
    CycleTheme(i32),
    ToggleRemote,
    Usage,
    Settings,
    Collapse,
    CloudSave,
    CloudSync,
    CloudSetUp,
    CloudLocation(String),
    /// Conversation id, location id.
    CloudOpen(String, String),
    /// Swap the Commands pane between commands and keys.
    ToggleKeys,
    /// Run an app command (`ui::commands`).
    RunApp(String),
    /// Esc with nothing open: back to the composer.
    Leave,
    /// Session id, its current title: open the rename form.
    RenameStart(String, String),
    /// The rename form took the keyboard.
    RenameFocused,
    RenameDraft(String),
    RenameCancel,
    /// Session id, the new title.
    RenameSave(String, String),
    /// First delete click: arm it.
    ArmDelete(String),
    /// Second delete click.
    Delete(String),
}

/// One frame's inputs for the parts.
pub struct View<'a> {
    pub t: &'a Tokens,
    pub config: &'a AppConfig,
    /// Manual mode: the file sidebar has the app's name, theme and settings.
    pub manual: bool,
    pub state: Option<Arc<AppState>>,
    /// Whose sessions are listed: `state`, or another tab's when the focused one has no agent.
    pub listed: Option<Arc<AppState>>,
    pub hide_host_address: bool,
    pub hide_peer_address: bool,
    /// Each agent's own tokens (tiles keep their colour whichever agent is active).
    pub worlds: [Tokens; 5],
    pub nav: &'a SidebarState,
    /// The sidebar has keyboard focus and the keyboard is in use.
    pub ring: bool,
    pub split: f32,
    pub cloud_split: f32,
    pub theme: ThemeMode,
    pub cloud: &'a CloudState,
    pub locations: &'a [CloudLocation],
    /// The active location's id.
    pub location: &'a str,
}


impl View<'_> {
    pub fn world(&self, kind: BackendKind) -> &Tokens {
        &self.worlds[AGENTS.iter().position(|k| *k == kind).unwrap_or(0)]
    }

    /// The keyboard row of `section`, when the ring shows.
    pub fn kb(&self, section: Section) -> Option<usize> {
        (self.ring && self.nav.section == section).then_some(self.nav.index)
    }
}

/// The rows of a list section.
pub fn options(section: Section, s: &AppState) -> Vec<PickerOption> {
    let opt = |id: &str, label: &str, description: &str, active: bool| PickerOption {
        id: id.to_owned(),
        label: label.to_owned(),
        description: description.to_owned(),
        active,
        restricted: false,
    };
    match section {
        Section::Workspace => s
            .folders()
            .iter()
            .map(|w| {
                let name = std::path::Path::new(w).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| w.clone());
                opt(w, &name, w, w.eq_ignore_ascii_case(&s.cwd))
            })
            .collect(),
        Section::Model => super::models::model_options(s),
        Section::Mode => super::models::mode_options(s),
        Section::Effort => super::models::effort_options(s),
        Section::Agents | Section::Sessions | Section::Cloud | Section::Commands => Vec::new(),
    }
}

/// Rows of `section` for keyboard movement.
fn section_len(section: Section, s: Option<&AppState>, cloud: &[(String, String)], show_keys: bool) -> usize {
    match (section, s) {
        (Section::Commands, _) if show_keys => commands::COMMANDS.len(),
        (Section::Cloud, _) => cloud.len(),
        (Section::Agents, _) => AGENTS.len(),
        (_, None) => 0,
        (Section::Sessions, Some(s)) => s.sessions.len(),
        (Section::Commands, Some(s)) => s.slash_commands.len(),
        (other, Some(s)) => options(other, s).len(),
    }
}

/// Where the keyboard lands when entering `section`: the active row of a list, else the top.
fn entry_index(section: Section, s: Option<&AppState>) -> usize {
    match (section, s) {
        (Section::Agents, Some(s)) => AGENTS.iter().position(|k| *k == s.backend).unwrap_or(0),
        (Section::Sessions, Some(s)) => {
            s.sessions.iter().position(|x| x.matches(s.backend, s.selected_session_id())).unwrap_or(0)
        }
        (other, Some(s)) if other.picker().is_some() => options(other, s).iter().position(|o| o.active).unwrap_or(0),
        _ => 0,
    }
}

/// The action Enter takes on the keyboard row.
fn activate(nav: &SidebarState, s: Option<&AppState>, cloud: &[(String, String)]) -> Option<Act> {
    let i = nav.index;
    match nav.section {
        Section::Commands if nav.show_keys => commands::COMMANDS.get(i).and_then(keylist::act),
        Section::Cloud => cloud.get(i).map(|(id, location)| Act::CloudOpen(id.clone(), location.clone())),
        Section::Agents => AGENTS.get(i).map(|k| Act::Agent(*k)),
        Section::Sessions => s?.sessions.get(i).cloned().map(Act::OpenSession),
        Section::Commands => (i < s?.slash_commands.len()).then_some(Act::Command(i)),
        Section::Workspace => s.map(|_| Act::RunApp("/workspace".to_owned())),
        section @ (Section::Mode | Section::Effort) => Some(Act::Cycle(section, 1)),
        section => {
            let kind = section.picker()?;
            if nav.open != Some(section) {
                return Some(Act::Open(Some(section)));
            }
            let opts = options(section, s?);
            opts.get(i).map(|o| Act::Pick(kind, o.clone()))
        }
    }
}

/// Deck's sidebar keys, read while the sidebar has focus and no text field does.
fn keys(
    ui: &Ui,
    rect: Rect,
    nav: &mut SidebarState,
    s: Option<&AppState>,
    listed: Option<&AppState>,
    cloud: &[(String, String)],
    split: (f32, f32),
) -> Vec<Act> {
    // The state `section`'s rows come from.
    let of = |section| if section == Section::Sessions { listed } else { s };
    if ui.ctx().egui_wants_keyboard_input() {
        return Vec::new();
    }
    let pressed = |keys: &[Key]| ui.input_mut(|i| keys.iter().any(|k| i.consume_key(Modifiers::NONE, *k)));
    let mut acts = Vec::new();
    let mut moved = false;
    // N: new session; S: sync the cloud; C: save the conversation to it.
    for (key, act) in [(Key::N, Act::NewSession), (Key::S, Act::CloudSync), (Key::C, Act::CloudSave)] {
        if pressed(&[key]) {
            acts.push(act);
            moved = true;
        }
    }
    // On a session row: F2 renames it, Delete arms its delete (a second Delete deletes it).
    if nav.section == Section::Sessions
        && let Some(x) = listed.and_then(|s| s.sessions.get(nav.index))
    {
        if pressed(&[Key::F2]) {
            acts.push(Act::RenameStart(x.key(), x.title.clone()));
            moved = true;
        }
        if pressed(&[Key::Delete]) {
            let key = x.key();
            let armed = session_row::armed(&nav.armed_delete, &key);
            acts.push(if armed { Act::Delete(key) } else { Act::ArmDelete(key) });
            moved = true;
        }
    }
    // B swaps the Commands pane between commands and keys.
    if pressed(&[Key::B]) {
        acts.push(Act::ToggleKeys);
        moved = true;
    }
    // 1…8 jump to a part.
    let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8];
    for (key, section) in digits.into_iter().zip(Section::ORDER) {
        if pressed(&[key]) {
            nav.section = section;
            nav.index = entry_index(section, of(section));
            nav.open = None;
            moved = true;
        }
    }
    // Read modified arrows before the plain commands.
    let direction = [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight]
        .into_iter()
        .find(|key| ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, *key) || i.consume_key(Modifiers::CTRL, *key)));
    let direction = direction.and_then(|key| neighbor(ui, rect, nav, s, split, key, false));
    let tabbed = ui.input_mut(|i| {
        let reverse = i.modifiers.shift;
        if i.consume_key(if reverse { Modifiers::SHIFT } else { Modifiers::NONE }, Key::Tab) {
            Some(nav.section.step_visible(if reverse { -1 } else { 1 }, s))
        } else {
            None
        }
    });
    if let Some(section) = direction.or(tabbed) {
        nav.section = section;
        nav.index = entry_index(nav.section, of(nav.section));
        nav.open = None;
        moved = true;
    }
    if nav.section.is_selector() && nav.open.is_none() {
        let within = [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight]
            .into_iter()
            .find(|key| {
                ui.input_mut(|input| !input.modifiers.shift && input.consume_key(Modifiers::NONE, *key))
            })
            .and_then(|key| neighbor(ui, rect, nav, s, split, key, true));
        if let Some(section) = within {
            nav.section = section;
            nav.index = entry_index(section, of(section));
            moved = true;
        }
    }
    // Shift+↑/↓ moves the border of the chosen pane (read first: plain arrows accept Shift).
    let resize = |key| ui.input_mut(|i| i.modifiers.shift && i.consume_key(Modifiers::SHIFT, key));
    let grow = if resize(Key::ArrowDown) { 0.08 } else if resize(Key::ArrowUp) { -0.08 } else { 0.0 };
    if grow != 0.0 {
        let share = |v: f32| (v + grow).clamp(0.1, 0.9);
        match nav.section {
            Section::Cloud => acts.push(Act::SetCloudSplit(share(split.1))),
            Section::Commands => acts.push(Act::SetCloudSplit((split.1 - grow).clamp(0.1, 0.9))),
            _ => acts.push(Act::SetSplit(share(split.0))),
        }
        moved = true;
    }
    let across = if pressed(&[Key::ArrowLeft]) {
        -1
    } else if pressed(&[Key::ArrowRight]) {
        1
    } else {
        0
    };
    if across != 0 {
        nav.section = nav.section.step_visible(across, s);
        nav.index = entry_index(nav.section, of(nav.section));
        nav.open = None;
        moved = true;
    }
    let down = if pressed(&[Key::ArrowUp]) {
        -1
    } else if pressed(&[Key::ArrowDown]) {
        1
    } else {
        0
    };
    if down != 0 {
        let len = section_len(nav.section, of(nav.section), cloud, nav.show_keys);
        // The first ↑/↓ on a closed list opens it at the current row.
        if matches!(nav.section, Section::Mode | Section::Effort) {
            acts.push(Act::Cycle(nav.section, down));
        } else if nav.section.picker().is_some() && nav.open != Some(nav.section) {
            nav.open = Some(nav.section);
        } else {
            nav.index = nav.index.saturating_add_signed(down).min(len.saturating_sub(1));
        }
        moved = true;
    }
    if pressed(&[Key::Escape]) {
        if nav.open.take().is_none() {
            acts.push(Act::Leave);
        }
        moved = true;
    }
    if nav.section == Section::Sessions
        && let Some(s) = listed.filter(|s| !s.remote_peer)
        && let Some(session) = s.sessions.get(nav.index)
    {
        let background = ui.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Enter));
        if background || ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter)) {
            acts.push(Act::OpenSessionInTab { session: session.clone(), background });
            moved = true;
        }
    }
    if pressed(&[Key::Enter, Key::Space]) {
        acts.extend(activate(nav, of(nav.section), cloud));
        moved = true;
    }
    if moved {
        nav.keyboard = true;
        nav.reveal = true;
    }
    acts
}


/// The sidebar component: owns nothing but a handle to Acrux's shared state.
pub struct Sidebar {
    pub shell: Shell,
}

impl Component for Sidebar {
    fn ui(&mut self, ui: &mut Ui, cx: &mut ComponentCx<'_>) -> Result<()> {
        let mut rect = ui.max_rect();
        if rect.width() < 1.0 {
            return Ok(());
        }
        let ctx = ui.ctx().clone();
        self.shell.with(&ctx, |acrux| {
            if acrux.prefs.manual_mode {
                rect.max.x -= super::manual::GAP;
            }
            let mut docked = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            let ui = &mut docked;
            let screen = ctx.content_rect();
            let narrow = acrux.sidebar_narrow();
            if !narrow {
                acrux.sidebar.drawer = false;
            }
            let expanded = if narrow { acrux.sidebar.drawer } else { acrux.prefs.show_sidebar };
            let mut panel = rect;
            if narrow && expanded {
                panel.set_width(WIDTH.min(screen.width()));
            }
            let mut content = panel;
            // Keep the three lists, agent grid and footer at their normal sizes.
            let min_h = if expanded { 640.0 } else { 418.0 };
            content.set_height(panel.height().max(min_h));
            let state = acrux.active_state();
            let listed = acrux.listed_tab().and_then(super::Tab::state);
            let tab_id = acrux.focused().map(|tab| tab.id);
            if acrux.sidebar.section == Section::Sessions
                && let Some((focused_tab, key)) = &acrux.sidebar.session_focus
            {
                acrux.sidebar.index = listed.as_deref().filter(|_| tab_id == Some(*focused_tab))
                    .and_then(|state| state.sessions.iter().position(|row| row.key() == *key))
                    .unwrap_or_else(|| entry_index(Section::Sessions, listed.as_deref()));
            }
            if !cx.focused {
                acrux.sidebar.keyboard = false;
            }
            // An open sheet or menu owns the keys (it reads them after this panel draws).
            let mine = cx.focused && acrux.overlay == crate::ui::Overlay::None;
            let locations = acrux.config.locations();
            let location = acrux.config.active_location().id;
            let rows: Vec<(String, String)> = acrux
                .cloud
                .visible(&locations, &location)
                .iter()
                .map(|e| (e.id.clone(), e.location_id.clone()))
                .collect();
            let mut acts = if mine { keys(ui, content, &mut acrux.sidebar, state.as_deref(), listed.as_deref(), &rows, (acrux.prefs.sidebar_split, acrux.prefs.cloud_split)) } else { Vec::new() };
            if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(rect) {
                acrux.sidebar.keyboard = false;
            }
            let view = View {
                t: &acrux.tokens,
                config: &acrux.config,
                manual: acrux.prefs.manual_mode,
                state: state.clone(),
                listed: listed.clone(),
                hide_host_address: acrux.prefs.peers.iter().any(|peer| peer.builtin && peer.hide_url),
                hide_peer_address: acrux.prefs.peers.iter().any(|peer| {
                    peer.hide_url && state.as_ref().is_some_and(|s| peer.url.trim() == s.peer_url)
                }),
                worlds: AGENTS.map(|k| acrux.agent_tokens(k)),
                nav: &acrux.sidebar,
                ring: cx.focused && acrux.sidebar.keyboard,
                split: acrux.prefs.sidebar_split,
                cloud_split: acrux.prefs.cloud_split,
                theme: acrux.theme.mode,
                cloud: &acrux.cloud,
                locations: &locations,
                location: &location,
            };
            let paint = |ui: &mut Ui| {
                let edge = if acrux.prefs.manual_mode && !(narrow && expanded) { Edge::Both } else { Edge::Right };
                glass::panel(ui, panel, view.t, edge, acrux.sky_clock, acrux.busy > 0.01);
                let render = |ui: &mut Ui, area| {
                    if expanded { draw(ui, area, &view) } else { foot::rail(ui, area, &view) }
                };
                if content.height() <= panel.height() {
                    return render(ui, panel);
                }
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(panel));
                child.set_clip_rect(panel.intersect(ui.clip_rect()));
                egui::ScrollArea::vertical()
                    .id_salt(("sidebar-overflow", expanded))
                    .auto_shrink([false, false])
                    .show(&mut child, |ui| {
                        let area = Rect::from_min_size(ui.max_rect().min, content.size());
                        ui.expand_to_include_rect(area);
                        if expanded && view.nav.reveal {
                            let targets = section_rects(ui, area, view.nav, view.state.as_deref(), (view.split, view.cloud_split));
                            if let Some((_, Some(target))) = Section::ORDER.into_iter().zip(targets).find(|(s, _)| *s == view.nav.section) {
                                ui.scroll_to_rect(target, None);
                            }
                        }
                        render(ui, area)
                    }).inner
            };
            if narrow && expanded {
                let drawer = egui::Area::new(egui::Id::unique("acrux-sidebar-drawer"))
                    .order(egui::Order::Middle)
                    .fixed_pos(panel.min)
                    .default_size(panel.size())
                    .movable(false)
                    .show(&ctx, |ui| {
                        ui.expand_to_include_rect(panel);
                        paint(ui)
                    });
                acts.extend(drawer.inner);
                if drawer.response.clicked_elsewhere() && view.nav.open.is_none() && acrux.overlay == super::Overlay::None {
                    acts.push(Act::Collapse);
                }
            } else {
                acts.extend(paint(ui));
                if expanded {
                    Panel::Sidebar.resize(ui, acrux, mine);
                }
            }
            acrux.sidebar.reveal = false;
            for act in acts {
                match act {
                    Act::RunApp(line) => cx.emit(commands::action(&line)),
                    // The app's own commands among the agent's quick commands run here.
                    Act::Command(i) => {
                        let line = acrux.active_state().and_then(|s| s.slash_commands.get(i).map(|c| format!("/{}", c.name)));
                        match line.filter(|line| commands::intercept(line).is_some()) {
                            Some(line) => cx.emit(commands::action(&line)),
                            None => apply(acrux, Act::Command(i), &ctx),
                        }
                    }
                    act => {
                        // Esc hands the keyboard back to the tab, not just the composer.
                        if matches!(act, Act::Leave | Act::NewSession | Act::OpenSession(_) | Act::OpenSessionInTab { background: false, .. }) {
                            acrux.sidebar.drawer = false;
                            acrux.tool_focused = None;
                            cx.emit(Action::Focus(Name::from_static("body")));
                        }
                        apply(acrux, act, &ctx);
                    }
                }
            }
            acrux.sidebar.session_focus = match (acrux.sidebar.section, tab_id, listed.as_deref()) {
                (Section::Sessions, Some(tab_id), Some(state)) => state.sessions.get(acrux.sidebar.index)
                    .map(|row| (tab_id, row.key())),
                _ => None,
            };
        });
        Ok(())
    }

    fn focusable(&self) -> bool {
        true
    }

    fn measure(&self, request: Measure, cx: &MeasureCx<'_>) -> Option<f32> {
        match request {
            Measure::Width { .. } => Some(self.shell.panel_width(Panel::Sidebar, cx.painter.ctx().content_rect().width())),
            Measure::Height { .. } => None,
        }
    }
}

/// Expands the sidebar and puts the keyboard on `section` (opening its list with `open`).
pub fn focus_section(acrux: &mut super::Acrux, section: Section, open: bool) {
    if acrux.sidebar_narrow() {
        acrux.sidebar.drawer = true;
        acrux.file_sidebar.drawer = false;
    } else if !acrux.prefs.show_sidebar {
        toggle(acrux);
    }
    let state = acrux.active_state();
    acrux.sidebar.section = section;
    let listed = acrux.listed_tab().and_then(super::Tab::state);
    let rows_of = if section == Section::Sessions { &listed } else { &state };
    acrux.sidebar.index = entry_index(section, rows_of.as_deref());
    acrux.sidebar.session_focus = None;
    acrux.sidebar.open = (open && state.is_some()).then_some(section);
    acrux.sidebar.keyboard = true;
    acrux.sidebar.reveal = true;
}

/// Closes the rename form; opened from the chat, the composer gets the keyboard back.
fn end_rename(acrux: &mut super::Acrux) {
    acrux.sidebar.rename = None;
    if acrux.mode != super::mode::Mode::Sidebar {
        acrux.focus_composer = true;
    }
}

/// Opens the rename form on the focused tab's session (`/rename`). False when it has none yet.
pub fn rename_current(acrux: &mut super::Acrux) -> bool {
    let Some(session) = current_session(acrux) else { return false };
    focus_section(acrux, Section::Sessions, false);
    let ctx = acrux.ctx.clone();
    apply(acrux, Act::RenameStart(session.key(), session.title), &ctx);
    true
}

/// The focused tab's session in the list, once the agent has given it an id.
pub fn current_session(acrux: &super::Acrux) -> Option<crate::orbit::acp::SessionSummary> {
    let state = acrux.active_state()?;
    let id = state.session_id.as_deref().filter(|id| !crate::orbit::session_journal::is_placeholder_id(id))?;
    state.sessions.iter().find(|x| x.matches(state.backend, Some(id))).cloned()
}

pub(super) fn compact(width: f32) -> bool {
    // At 48% of the window, the expanded dock would fall below its 220 pt minimum.
    width * 0.48 < 220.0
}

fn toggle(acrux: &mut super::Acrux) {
    if !acrux.has_sidebar() {
        acrux.set_toast("In Manual mode the AI sidebar belongs to agent tabs");
        return;
    }
    if acrux.sidebar_narrow() {
        acrux.sidebar.drawer = !acrux.sidebar.drawer;
        acrux.sidebar.open = None;
        acrux.file_sidebar.drawer = false;
        return;
    }
    acrux.prefs.show_sidebar = !acrux.prefs.show_sidebar;
    acrux.sidebar.open = None;
    if acrux.demo.is_none() {
        acrux.prefs.save();
    }
}

/// The global fold key in sidebar mode: opens or closes the chosen control's list. False when
/// the chosen part has none.
pub fn fold(acrux: &mut super::Acrux) -> bool {
    let section = acrux.sidebar.section;
    if acrux.sidebar.open.take().is_some() {
        return true;
    }
    if section == Section::Workspace && acrux.active_state().is_some() {
        crate::ui::menus::open_workspace(acrux);
        return true;
    }
    if section != Section::Model || acrux.active_state().is_none() {
        return false;
    }
    focus_section(acrux, section, true);
    true
}

/// The panel's area inside its side padding.
fn padded(rect: Rect) -> Rect {
    Rect::from_min_max(pos2(rect.left() + PAD, rect.top()), pos2(rect.right() - 1.0 - PAD, rect.bottom()))
}

fn list_area(rect: Rect, y: f32) -> Rect {
    let inner = padded(rect);
    Rect::from_min_max(pos2(inner.left(), y + 10.0), pos2(inner.right(), foot::top(rect)))
}

fn section_rects(ui: &Ui, rect: Rect, nav: &SidebarState, s: Option<&AppState>, split: (f32, f32)) -> [Option<Rect>; 8] {
    let top = top::layout(padded(rect)).fit(ui, s);
    let [sessions, cloud, commands] = lists::part_bounds(list_area(rect, top.bottom), split, nav.section == Section::Cloud);
    [
        Some(top.tiles), Some(top.workspace), Some(top.model), Some(top.mode),
        top.effort.is_positive().then_some(top.effort), sessions, cloud, commands,
    ]
}

fn neighbor(ui: &Ui, rect: Rect, nav: &SidebarState, s: Option<&AppState>, split: (f32, f32), direction: Key, within_selectors: bool) -> Option<Section> {
    let rects = section_rects(ui, rect, nav, s, split);
    let current = rects[Section::ORDER.iter().position(|section| *section == nav.section)?]?;
    let horizontal = matches!(direction, Key::ArrowLeft | Key::ArrowRight);
    let sign = if matches!(direction, Key::ArrowUp | Key::ArrowLeft) { -1.0 } else { 1.0 };
    Section::ORDER.into_iter().zip(rects)
        .filter(|(section, _)| {
            if within_selectors { section.is_selector() } else { !nav.section.is_selector() || !section.is_selector() }
        })
        .filter_map(|(section, target)| {
            let target = target?;
            let delta = target.center() - current.center();
            let (forward, cross) = if horizontal { (delta.x, delta.y) } else { (delta.y, delta.x) };
            (forward * sign > 0.5 && (!horizontal || current.y_range().intersection(target.y_range()).span() > 0.5))
                .then_some((section, forward.abs(), cross.abs()))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
        .map(|(section, _, _)| section)
}

/// The expanded sidebar: top block, lists, footer.
fn draw(ui: &mut Ui, rect: Rect, v: &View<'_>) -> Vec<Act> {
    let mut acts = Vec::new();
    let inner = padded(rect);
    let foot_top = foot::top(rect);
    let y = top::draw(ui, inner, v, &mut acts);
    super::widgets::hairline(ui, rect.left()..=rect.right() - 1.0, y, v.t);
    let lists = list_area(rect, y);
    lists::draw(ui, lists, v, &mut acts);
    super::widgets::hairline(ui, rect.left()..=rect.right() - 1.0, foot_top, v.t);
    foot::draw(ui, Rect::from_min_max(pos2(inner.left(), foot_top + 1.0), inner.max), v, &mut acts);
    // A list open under a control is drawn last, over everything.
    dropdown::show(ui, inner, v.nav.open, v, &mut acts);
    acts
}

/// The system's folder dialog.
#[cfg(not(target_os = "android"))]
fn pick_folder(start: &str) -> Option<std::path::PathBuf> {
    rfd::FileDialog::new().set_directory(start).pick_folder()
}

/// Android has no folder dialog.
#[cfg(target_os = "android")]
fn pick_folder(_start: &str) -> Option<std::path::PathBuf> {
    None
}

/// Runs one sidebar action against Acrux and the focused tab.
pub fn apply(acrux: &mut super::Acrux, act: Act, ctx: &egui::Context) {
    let has_agent = acrux.focused().and_then(super::Tab::agent).is_some();
    match act {
        Act::Agent(kind) => {
            acrux.sidebar.open = None;
            if has_agent {
                let opt = PickerOption { id: kind.short_label().to_owned(), label: kind.label().to_owned(), description: String::new(), active: false, restricted: false };
                acrux.send(Cmd::Pick(PickerKind::Backend, opt));
            } else {
                acrux.new_tab(Some(kind));
            }
        }
        Act::Pick(PickerKind::Workspace, opt) if !has_agent => {
            acrux.sidebar.open = None;
            open_in(acrux, opt.id);
        }
        Act::Pick(kind, opt) => {
            acrux.sidebar.open = None;
            acrux.focus_composer = true;
            select(acrux, kind, opt);
        }
        Act::Cycle(section, by) => {
            if let Some(state) = acrux.active_state() {
                let rows = options(section, &state);
                if let Some(kind) = section.picker().filter(|_| !rows.is_empty()) {
                    let at = rows.iter().position(|row| row.active).map_or(-1, |i| i as isize);
                    let next = if at < 0 { 0 } else { (at + by).rem_euclid(rows.len() as isize) as usize };
                    acrux.sidebar.section = section;
                    acrux.sidebar.open = None;
                    acrux.sidebar.index = next;
                    select(acrux, kind, rows[next].clone());
                }
            }
        }
        Act::ChooseFolder if acrux.active_state().is_some_and(|s| s.remote_peer) => {
            acrux.sidebar.open = None;
            crate::ui::menus::open_workspace(acrux);
        }
        Act::ChooseFolder => {
            acrux.sidebar.open = None;
            let start = acrux.active_state().map(|s| s.cwd.clone()).unwrap_or_default();
            if let Some(dir) = pick_folder(&start) {
                let path = dir.to_string_lossy().to_string();
                if has_agent {
                    let opt = PickerOption { id: path.clone(), label: path, description: String::new(), active: false, restricted: false };
                    acrux.send(Cmd::Pick(PickerKind::Workspace, opt));
                } else {
                    open_in(acrux, path);
                }
            }
        }
        Act::NewSession => acrux.new_session(),
        Act::OpenSession(session) => acrux.open_session(&session),
        Act::Continue(session, target) => acrux.continue_saved(&session, target),
        Act::OpenSessionInTab { session, background } => acrux.open_session_in_tab(&session, background),
        Act::OpenSessionInWindow(session) => crate::ui::windows::open_session(acrux, &session),
        Act::Command(index) => acrux.send(Cmd::Sidebar(SidebarSection::Commands, index)),
        Act::Open(section) => {
            acrux.sidebar.open = section;
            if let Some(section) = section {
                acrux.sidebar.section = section;
                acrux.sidebar.index = entry_index(section, acrux.active_state().as_deref());
                acrux.sidebar.reveal = true;
            }
        }
        Act::Select(section, index) => {
            acrux.sidebar.section = section;
            acrux.sidebar.index = index;
        }
        Act::SetCloudSplit(split) => {
            acrux.prefs.cloud_split = split;
            if acrux.demo.is_none() {
                acrux.prefs.save();
            }
        }
        Act::SetSplit(split) => {
            acrux.prefs.sidebar_split = split;
            if acrux.demo.is_none() {
                acrux.prefs.save();
            }
        }
        Act::CycleTheme(step) => acrux.cycle_theme(step),
        Act::ToggleRemote => acrux.send(Cmd::ToggleRemote),
        Act::Usage => acrux.open_usage(ctx),
        Act::Settings => crate::ui::menus::toggle(acrux, crate::ui::menus::SETTINGS),
        Act::Collapse => toggle(acrux),
        Act::ToggleKeys => {
            acrux.sidebar.show_keys = !acrux.sidebar.show_keys;
            acrux.sidebar.section = Section::Commands;
            acrux.sidebar.index = 0;
            acrux.sidebar.open = None;
            acrux.sidebar.reveal = true;
        }
        Act::Leave => acrux.focus_composer = true,
        Act::RenameStart(id, title) => {
            acrux.sidebar.armed_delete = None;
            acrux.sidebar.rename = Some(session_row::SessionRename { id, title, focus: true });
        }
        Act::RenameFocused => {
            if let Some(rename) = acrux.sidebar.rename.as_mut() {
                rename.focus = false;
            }
        }
        Act::RenameDraft(text) => {
            if let Some(rename) = acrux.sidebar.rename.as_mut() {
                rename.title = text;
            }
        }
        Act::RenameCancel => end_rename(acrux),
        Act::RenameSave(key, title) => {
            end_rename(acrux);
            send_listed(acrux, &key, |s| Cmd::RenameSession { backend: s.backend, id: s.id, title });
        }
        Act::ArmDelete(id) => {
            acrux.sidebar.rename = None;
            acrux.sidebar.armed_delete = Some((id, std::time::Instant::now()));
        }
        Act::Delete(key) => {
            acrux.sidebar.armed_delete = None;
            send_listed(acrux, &key, |s| Cmd::DeleteSession { backend: s.backend, id: s.id });
        }
        Act::CloudSave => super::cloud::save(acrux),
        Act::CloudSync => super::cloud::sync(acrux),
        Act::CloudSetUp => super::cloud::set_up(acrux),
        Act::CloudLocation(id) => super::cloud::select_location(acrux, &id),
        Act::CloudOpen(id, location) => super::cloud::open(acrux, &id, &location),
        // Handled by the component, which can emit actions.
        Act::RunApp(_) => {}
    }
    ctx.request_repaint();
}

/// Sends a command about the listed session `key` to the tab that lists it.
fn send_listed(acrux: &super::Acrux, key: &str, cmd: impl FnOnce(crate::orbit::acp::SessionSummary) -> Cmd) {
    let Some(tab) = acrux.listed_tab() else { return };
    if let Some(session) = tab.state().and_then(|s| s.sessions.iter().find(|x| x.key() == key).cloned()) {
        tab.send(cmd(session));
    }
}

pub(super) fn select(acrux: &mut super::Acrux, kind: PickerKind, choice: PickerOption) {
    let Some(state) = acrux.active_state() else { return };
    if kind == PickerKind::Mode
        && choice.id.eq_ignore_ascii_case("auto")
        && !super::menus::tos_modal::request_auto_mode(acrux, choice.clone())
    {
        return;
    }
    if kind == PickerKind::Effort {
        let (kind, choice) = super::models::effort_selection(&state, &choice);
        acrux.send(Cmd::Pick(kind, choice));
    } else {
        let model = if kind == PickerKind::Mode && state.backend == BackendKind::Local {
            let desired = if choice.id == "chat" { "gemma4:12b" } else { "coder" };
            // Not from the shown list, which leaves out the chat model in Code mode.
            (state.current_model != desired).then(|| PickerOption {
                id: desired.to_owned(),
                label: state.models.iter().find(|m| m.id == desired).map_or(desired, |m| &m.name).to_owned(),
                ..Default::default()
            })
        } else {
            None
        };
        acrux.send(Cmd::Pick(kind, choice));
        if let Some(model) = model {
            acrux.send(Cmd::Pick(PickerKind::Model, model));
        }
    }
}

/// A new agent tab in `cwd` (the focused tab has no agent to move there).
fn open_in(acrux: &mut super::Acrux, cwd: String) {
    let backend = acrux.config.backend;
    let demo = acrux.demo.clone();
    let index = acrux.open_agent(backend, cwd, ResumeMode::Fresh, demo, None);
    acrux.select(index);
}
