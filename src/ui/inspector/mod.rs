//! Acrux's right sidebar: the Document and Build cards (`ui::manual`), then Steps, Active
//! sessions, Limits and Remote, each a mobile
//! `.steps-card`-style card (glass, 44 px header with a gradient badge, title, meta, chevron).
//! Keys while it has focus are the left sidebar's: the keyboard stands on a card and a row in
//! it (the card's header is row 0). 1…6 jump to a card (again: open or close it), ←/→, H/L and
//! Tab/Shift+Tab change card, Ctrl+↑/↓ (K/J) go to the card above or below, ↑/↓ (K/J) choose a row,
//! Enter/Space use it (switch to a session, copy the phone URL, share, open or close a card),
//! Esc goes back. Ctrl+Shift+I hides the panel (all keys: `ui::commands`). The header has
//! collapse-all and hide buttons. Spec: `docs/design/renderers.md`.
//!
//! The panel itself is the left sidebar's surface, mirrored (`glass::panel`). It reads the
//! focused tab's `AppState` and open agent tabs; there is no backend of its own.

mod build;
mod card;
mod document;
mod remote;
mod sessions;
mod steps;
mod usage;

pub use document::Document;
pub(crate) use steps::inline_card as inline_steps;

use std::sync::Arc;

use egui::{Key, Modifiers, Rect, Ui, pos2, vec2};

use super::Shell;
use super::panel_width::Panel;
use super::fx::Fx;
use super::glass::{self, Edge};
use super::file_drag;
use super::style::Tokens;
use super::tasks::{Slot, Tasks};
use super::typography::{HEADING, Ink};
use super::icons::Icon;
use super::widgets;
use crate::orbit::core::Cmd;
use crate::orbit::state::AppState;
use crate::prelude::*;

/// Width of the docked panel (the same as the expanded left sidebar).
pub const WIDTH: f32 = super::sidebar::WIDTH;
/// Narrower windows drop the inspector so the body keeps room (Deck hides it under 122 cells).
pub const MIN_WINDOW: f32 = 1100.0;
/// Side padding inside the panel.
const PAD: f32 = 14.0;
/// Header height.
const HEAD: f32 = 56.0;

/// The inspector cards, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    Steps,
    #[default]
    Sessions,
    Limits,
    Remote,
    /// The pinned Markdown file.
    Document,
    /// The project's build, run, test, profile and debug buttons.
    Build,
}

impl Section {
    /// The cards about agents: AI mode's, and the lower ones in Manual mode.
    pub const AI: [Section; 4] = [Section::Steps, Section::Sessions, Section::Limits, Section::Remote];
    const ALL: [Section; 6] =
        [Section::Document, Section::Build, Section::Steps, Section::Sessions, Section::Limits, Section::Remote];
    /// The cards of the keys 1 … 6.
    const KEYS: [(Key, Section); 6] = [
        (Key::Num1, Section::Steps),
        (Key::Num2, Section::Sessions),
        (Key::Num3, Section::Limits),
        (Key::Num4, Section::Remote),
        (Key::Num5, Section::Document),
        (Key::Num6, Section::Build),
    ];

    /// The card `by` places on in `shown`, wrapping (←/→, Tab).
    fn step(self, by: isize, shown: &[Section]) -> Section {
        let at = shown.iter().position(|s| *s == self).unwrap_or(0) as isize;
        shown[(at + by).rem_euclid(shown.len() as isize) as usize]
    }

    /// The card above (-1) or below (1), if any (Ctrl+↑/↓ or K/J, like the sidebar's Ctrl+arrows).
    fn neighbor(self, by: isize, shown: &[Section]) -> Option<Section> {
        shown.get(shown.iter().position(|s| *s == self)?.checked_add_signed(by)?).copied()
    }
}

/// The cards on show, in order: Manual mode leads with the document and the project; AI mode has
/// the agents' cards, after a pinned document.
fn shown(acrux: &super::Acrux) -> Vec<Section> {
    let manual = acrux.prefs.manual_mode;
    Section::ALL
        .into_iter()
        .filter(|section| match section {
            Section::Document => manual || acrux.prefs.inspector_doc.is_some(),
            Section::Build => manual,
            _ => true,
        })
        .collect()
}

/// The cards a mode starts with folded: the agents' ones in Manual mode.
pub fn closed_in(manual: bool) -> Vec<Section> {
    if manual { Section::AI.to_vec() } else { Vec::new() }
}

/// Shows a Markdown file in the Document card, and remembers it.
pub fn pin(acrux: &mut super::Acrux, path: &str) {
    if !super::editor::is_previewable(path) {
        acrux.set_toast("The inspector shows Markdown files");
        return;
    }
    acrux.prefs.inspector_doc = Some(path.to_owned());
    acrux.prefs.show_inspector = true;
    if acrux.demo.is_none() {
        acrux.prefs.save();
    }
    acrux.inspector.closed.retain(|s| *s != Section::Document);
    if acrux.ctx.content_rect().width() < MIN_WINDOW {
        acrux.set_toast("Pinned. The inspector shows in windows from 1100 points wide");
    }
}

/// What the keyboard can stand on: a card's header, then the rows of its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Head(Section),
    /// A plan entry.
    Step(usize),
    /// An active session (index into the card's list).
    Session(usize),
    /// The Limits card's refresh button.
    RefreshLimits,
    /// The phone link's copy button.
    CopyUrl,
    /// Share to phone / Stop sharing.
    Share,
    /// The document's edit button, and a file offered while none is pinned.
    EditDocument,
    OfferedDocument(usize),
    Task(Slot),
    /// Debug or release builds.
    Release,
}

/// What decides the rows, besides the open cards.
struct Facts<'a> {
    s: Option<&'a AppState>,
    sessions: &'a [sessions::ActiveSession],
    shown: &'a [Section],
    document: &'a Document,
    tasks: &'a Tasks,
}

/// The keyboard rows of `section`, in display order (the header first; a closed card has only it).
fn rows(section: Section, open: bool, f: &Facts<'_>) -> Vec<Row> {
    let (s, sessions) = (f.s, f.sessions);
    let mut rows = vec![Row::Head(section)];
    if !open {
        return rows;
    }
    match section {
        Section::Steps => rows.extend((0..s.map_or(0, |s| s.plan.len())).map(Row::Step)),
        Section::Sessions => rows.extend((0..sessions.len()).map(Row::Session)),
        Section::Limits => rows.push(Row::RefreshLimits),
        Section::Document if f.document.pinned() => rows.push(Row::EditDocument),
        Section::Document => rows.extend((0..f.document.offers.len()).map(Row::OfferedDocument)),
        Section::Build => {
            if let Some(project) = &f.tasks.project {
                rows.extend(project.slots().into_iter().filter(|slot| project.ready(*slot)).map(Row::Task));
                if project.has_release {
                    rows.push(Row::Release);
                }
            }
        }
        Section::Remote => {
            if s.is_some_and(|s| s.remote_url.is_some()) {
                rows.push(Row::CopyUrl);
            }
            if s.is_some() {
                rows.push(Row::Share);
            }
        }
    }
    rows
}

/// Where the keyboard lands when entering `section`: the focused tab's session or the current
/// plan step, else the header.
fn entry_index(section: Section, rows: &[Row], f: &Facts<'_>) -> usize {
    let (s, sessions) = (f.s, f.sessions);
    rows.iter()
        .position(|row| match *row {
            Row::Session(i) => section == Section::Sessions && sessions.get(i).is_some_and(|x| x.active),
            Row::Step(i) => s.and_then(|s| s.plan.get(i)).is_some_and(|e| e.status == crate::orbit::acp::PlanStatus::InProgress),
            _ => false,
        })
        .unwrap_or(0)
}

/// What the inspector remembers between frames (UI only, not saved).
#[derive(Debug, Clone, Default)]
pub struct InspectorState {
    /// Collapsed cards.
    pub closed: Vec<Section>,
    /// The card the keyboard is on.
    pub section: Section,
    /// The keyboard row in that card (0: its header; see [`rows`]).
    pub index: usize,
    /// Selected tool index for Conversation mode's Alt+J/K/O tool shortcuts.
    pub tool: Option<usize>,
    /// The keyboard was used since the last click: show the focus ring.
    pub keyboard: bool,
    /// Scroll the selected row into view on the next frame.
    pub reveal: bool,
}

/// What the inspector asks for; applied after drawing.
#[derive(Debug, Clone)]
pub enum Act {
    Send(Cmd),
    /// Collapse or expand one card.
    Toggle(Section),
    /// Collapse (false) or expand (true) every card.
    SetAllOpen(bool),
    /// The mouse picked a row: the keyboard follows it.
    Select(Section, usize),
    /// Switch to the open agent tab with this id.
    SwitchTab(u64),
    /// Force-refresh usage limits now.
    RefreshUsage,
    Copy(String),
    /// Hide the inspector (Ctrl+Shift+I brings it back).
    Hide,
    /// Esc: back to the tab.
    Leave,
    /// Show this Markdown file in the Document card; `None` takes it down.
    Pin(Option<String>),
    EditDocument,
    Task(Slot),
    /// Go to the tab a task runs in.
    ShowTask(Slot),
    /// Write the request for the project's own task list.
    AskTasks,
    SetRelease(bool),
}

/// One frame's inputs for the cards.
pub struct View<'a> {
    pub t: &'a Tokens,
    pub state: Option<Arc<AppState>>,
    pub sessions: Vec<sessions::ActiveSession>,
    pub nav: &'a InspectorState,
    pub shown: &'a [Section],
    pub document: &'a Document,
    pub tasks: &'a Tasks,
    pub now: f64,
    /// The inspector has keyboard focus and the keyboard is in use.
    pub ring: bool,
    /// The keyboard's row, while the ring shows.
    pub kb: Option<Row>,
    /// The effects clock (pulses, glows, the selected-row shimmer).
    pub fx: Fx,
    /// Each agent's own colour (limits rows).
    pub agent_ink: [egui::Color32; 5],
    /// Live limits snapshot (from the active agent tab or process-wide scanner).
    pub limits: crate::orbit::usage::LimitsSnapshot,
}

impl View<'_> {
    pub fn open(&self, section: Section) -> bool {
        !self.nav.closed.contains(&section)
    }

    /// Rings `rect` when the keyboard is on `row` (and scrolls it into view after a key).
    pub fn ring(&self, ui: &Ui, row: Row, rect: Rect, radius: f32) {
        if self.kb == Some(row) {
            widgets::focus_ring(ui, rect, radius, self.t);
            if self.nav.reveal {
                ui.scroll_to_rect(rect, Some(egui::Align::Center));
            }
        }
    }
}

/// The inspector component: owns nothing but a handle to Acrux's shared state.
pub struct Inspector {
    pub shell: Shell,
}

impl Component for Inspector {
    fn ui(&mut self, ui: &mut Ui, cx: &mut ComponentCx<'_>) -> Result<()> {
        let rect = ui.max_rect();
        if rect.width() < 1.0 {
            return Ok(());
        }
        let ctx = ui.ctx().clone();
        self.shell.with(&ctx, |acrux| {
            let state = acrux.active_state();
            let active_sessions = sessions::ActiveSession::collect(acrux);
            if !cx.focused {
                acrux.inspector.keyboard = false;
            }
            let shown = shown(acrux);
            if shown.contains(&Section::Document) {
                document::refresh(acrux);
            }
            if shown.contains(&Section::Build) {
                super::tasks::refresh(acrux, false);
            }
            if !shown.contains(&acrux.inspector.section) {
                acrux.inspector.section = shown[0];
                acrux.inspector.index = 0;
            }
            let facts = Facts {
                s: state.as_deref(),
                sessions: &active_sessions,
                shown: &shown,
                document: &acrux.document,
                tasks: &acrux.tasks,
            };
            let mut acts = if cx.focused { keys(ui, &mut acrux.inspector, &facts) } else { Vec::new() };
            if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(rect) {
                acrux.inspector.keyboard = false;
            }
            glass::panel(ui, rect, &acrux.tokens, Edge::Left, acrux.sky_clock, acrux.busy > 0.01);
            let ring = cx.focused && acrux.inspector.keyboard;
            let nav = &acrux.inspector;
            let kb = ring.then(|| current(nav, &facts)).flatten();
            let limits = state
                .as_deref()
                .map(|s| s.limits.clone())
                .unwrap_or_else(|| acrux.globals.limits.borrow().clone());
            let view = View {
                t: &acrux.tokens,
                state: state.clone(),
                sessions: active_sessions.clone(),
                nav,
                shown: &shown,
                document: &acrux.document,
                tasks: &acrux.tasks,
                now: acrux.now,
                ring,
                kb,
                fx: Fx::at(ui.input(|i| i.time), Fx::mode(ui.ctx())),
                agent_ink: super::sidebar::AGENTS.map(|k| acrux.agent_tokens(k).accent),
                limits,
            };
            acts.extend(draw(ui, rect, &view));
            Panel::Inspector.resize(ui, acrux, cx.focused);
            if let Some((drop, file)) = file_drag::target(ui, rect, file_drag::Drop::on_inspector) {
                acrux.dropped(drop, &file);
            }
            acrux.inspector.reveal = false;
            if acts.iter().any(|act| matches!(act, Act::Leave | Act::SwitchTab(_) | Act::EditDocument | Act::Task(_) | Act::ShowTask(_))) {
                cx.emit(Action::Focus(Name::from_static("body")));
            }
            acts.into_iter().filter_map(|act| apply(acrux, act, &ctx).err()).collect::<Vec<_>>()
        })
        .into_iter()
        .for_each(|e| cx.report(AppError::msg(e).warning().origin("inspector")));
        Ok(())
    }

    fn focusable(&self) -> bool {
        true
    }

    fn measure(&self, request: Measure, cx: &MeasureCx<'_>) -> Option<f32> {
        match request {
            Measure::Width { .. } => Some(self.shell.panel_width(Panel::Inspector, cx.painter.ctx().content_rect().width())),
            Measure::Height { .. } => None,
        }
    }
}

/// Shows or hides the inspector.
pub fn toggle(acrux: &mut super::Acrux) {
    acrux.prefs.show_inspector = !acrux.prefs.show_inspector;
    if acrux.demo.is_none() {
        acrux.prefs.save();
    }
}

/// Shows the inspector and puts the keyboard on its card's entry row (Inspector mode).
pub fn focus(acrux: &mut super::Acrux) {
    if !acrux.prefs.show_inspector {
        toggle(acrux);
    }
    let sessions = sessions::ActiveSession::collect(acrux);
    let state = acrux.active_state();
    let shown = shown(acrux);
    let section = Some(acrux.inspector.section).filter(|s| shown.contains(s)).unwrap_or(shown[0]);
    let facts = Facts { s: state.as_deref(), sessions: &sessions, shown: &shown, document: &acrux.document, tasks: &acrux.tasks };
    enter(&mut acrux.inspector, section, &facts);
    acrux.inspector.keyboard = true;
    acrux.inspector.reveal = true;
}

/// Collapses or expands a card.
pub fn toggle_card(acrux: &mut super::Acrux, section: Section) {
    let closed = &mut acrux.inspector.closed;
    if let Some(i) = closed.iter().position(|s| *s == section) {
        closed.remove(i);
    } else {
        closed.push(section);
    }
}

/// The global fold key in inspector mode: collapses or expands every card.
pub fn fold(acrux: &mut super::Acrux) {
    fold_cards(acrux);
}

/// Collapses every card, or expands them all when none is open.
pub fn fold_cards(acrux: &mut super::Acrux) {
    let any_open = Section::ALL.iter().any(|s| !acrux.inspector.closed.contains(s));
    acrux.inspector.closed = if any_open { Section::ALL.to_vec() } else { Vec::new() };
}

/// The keyboard's row (its index clamped to the card's rows).
fn current(nav: &InspectorState, f: &Facts<'_>) -> Option<Row> {
    let rows = rows(nav.section, !nav.closed.contains(&nav.section), f);
    rows.get(nav.index.min(rows.len() - 1)).copied()
}

/// Puts the keyboard on `section`, at its entry row.
fn enter(nav: &mut InspectorState, section: Section, f: &Facts<'_>) {
    let rows = rows(section, !nav.closed.contains(&section), f);
    nav.section = section;
    nav.index = entry_index(section, &rows, f);
}

/// The keyboard row's action (Enter / Space).
fn activate(row: Row, f: &Facts<'_>) -> Option<Act> {
    let (s, sessions) = (f.s, f.sessions);
    match row {
        Row::Head(section) => Some(Act::Toggle(section)),
        Row::Step(_) => None,
        Row::Session(i) => sessions.get(i).map(|x| Act::SwitchTab(x.tab_id)),
        Row::RefreshLimits => Some(Act::RefreshUsage),
        Row::CopyUrl => s?.remote_url.clone().map(Act::Copy),
        Row::Share => Some(Act::Send(Cmd::ToggleRemote)),
        Row::EditDocument => Some(Act::EditDocument),
        Row::OfferedDocument(i) => f.document.offers.get(i).map(|path| Act::Pin(Some(path.clone()))),
        Row::Task(slot) => Some(Act::Task(slot)),
        Row::Release => Some(Act::SetRelease(!f.tasks.release)),
    }
}

/// The sidebar's navigation keys, over the cards (read while no text field has the keyboard).
fn keys(ui: &Ui, nav: &mut InspectorState, f: &Facts<'_>) -> Vec<Act> {
    if ui.ctx().egui_wants_keyboard_input() {
        return Vec::new();
    }
    let pressed = |keys: &[Key]| ui.input_mut(|i| keys.iter().any(|k| i.consume_key(Modifiers::NONE, *k)));
    if pressed(&[Key::Escape]) {
        return vec![Act::Leave];
    }
    let mut acts = Vec::new();
    let mut moved = false;
    // 1…6 jump to a card (opening it); on that card already, they open or close it.
    let mut digits = Section::KEYS.into_iter().filter(|(_, card)| f.shown.contains(card));
    if let Some((_, card)) = digits.find(|(key, _)| pressed(&[*key])) {
        if nav.section == card {
            acts.push(Act::Toggle(card));
        } else {
            nav.closed.retain(|c| *c != card);
            enter(nav, card, f);
        }
        moved = true;
    }
    // Ctrl+↑/↓ (K/J): the card above or below (read before the plain arrows); ←/→ have none.
    let direction = [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight]
        .into_iter()
        .find(|key| ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, *key) || i.consume_key(Modifiers::CTRL, *key)));
    let vertical = match direction {
        Some(Key::ArrowUp) => nav.section.neighbor(-1, f.shown),
        Some(Key::ArrowDown) => nav.section.neighbor(1, f.shown),
        _ => None,
    };
    // ←/→ (H/L) and Tab/Shift+Tab: the previous / next card.
    let tabbed = ui.input_mut(|i| {
        if i.consume_key(Modifiers::SHIFT, Key::Tab) {
            Some(-1)
        } else {
            i.consume_key(Modifiers::NONE, Key::Tab).then_some(1)
        }
    });
    let across = if pressed(&[Key::ArrowLeft]) {
        Some(-1)
    } else if pressed(&[Key::ArrowRight]) {
        Some(1)
    } else {
        tabbed
    };
    if let Some(section) = vertical.or(across.map(|by| nav.section.step(by, f.shown))) {
        enter(nav, section, f);
        moved = true;
    }
    moved |= direction.is_some();
    // ↑/↓ (K/J): a row of the card.
    let down = if pressed(&[Key::ArrowUp]) {
        -1
    } else if pressed(&[Key::ArrowDown]) {
        1
    } else {
        0
    };
    if down != 0 {
        let len = rows(nav.section, !nav.closed.contains(&nav.section), f).len();
        nav.index = nav.index.min(len - 1).saturating_add_signed(down).min(len - 1);
        moved = true;
    }
    if pressed(&[Key::Enter, Key::Space]) {
        acts.extend(current(nav, f).and_then(|row| activate(row, f)));
        moved = true;
    }
    if moved {
        nav.keyboard = true;
        nav.reveal = true;
    }
    acts
}

/// Header, then the cards in a scrolling column.
fn draw(ui: &mut Ui, rect: Rect, v: &View<'_>) -> Vec<Act> {
    let mut acts = Vec::new();
    let t = v.t;
    // The panel's content box (the 1 px border and 2 px edge are on the left).
    let inner = Rect::from_min_max(pos2(rect.left() + 3.0, rect.top()), rect.max);
    let head = Rect::from_min_max(inner.min, pos2(inner.right(), inner.top() + HEAD));
    let p = ui.painter();
    let title = HEADING.galley(ui, "Inspector", t.ink(Ink::Primary));
    p.galley(pos2(head.left() + PAD, head.center().y - title.size().y / 2.0), title, t.text);
    // Collapse/expand all, then hide.
    let btn = |i: f32| Rect::from_center_size(pos2(head.right() - PAD + 4.0 - 14.0 - i * 32.0, head.center().y), vec2(28.0, 28.0));
    if widgets::icon_button(ui, btn(0.0), "Hide inspector (Ctrl+Shift+I)", Icon::Close, 15.0, true, t).clicked() {
        acts.push(Act::Hide);
    }
    let any_open = v.shown.iter().any(|s| v.open(*s));
    let (label, icon) = if any_open { ("Collapse all", Icon::ChevronRight) } else { ("Expand all", Icon::ChevronDown) };
    if widgets::icon_button(ui, btn(1.0), label, icon, 15.0, true, t).clicked() {
        acts.push(Act::SetAllOpen(!any_open));
    }
    super::widgets::hairline(ui, inner.left()..=inner.right(), head.bottom(), t);
    let body = Rect::from_min_max(pos2(inner.left(), head.bottom() + 1.0), inner.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("inspector-body"));
    egui::ScrollArea::vertical().id_salt("inspector-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        super::commands::scroll_inspector(ui);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(PAD as i8, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(0.0, 10.0);
            for section in v.shown {
                match section {
                    Section::Document => document::card(ui, v, rect.height() * 0.5, &mut acts),
                    Section::Build => build::card(ui, v, &mut acts),
                    Section::Steps => steps::card(ui, v, &mut acts),
                    Section::Sessions => sessions::card(ui, v, &mut acts),
                    Section::Limits => usage::limits_card(ui, v, &mut acts),
                    Section::Remote => remote::card(ui, v, &mut acts),
                }
            }
        });
    });
    acts
}

/// Runs one inspector action against Acrux and the focused tab.
fn apply(acrux: &mut super::Acrux, act: Act, ctx: &egui::Context) -> std::result::Result<(), String> {
    ctx.request_repaint();
    match act {
        Act::Send(cmd) => acrux.send(cmd),
        Act::Toggle(section) => toggle_card(acrux, section),
        Act::SetAllOpen(open) => acrux.inspector.closed = if open { Vec::new() } else { Section::ALL.to_vec() },
        Act::Select(section, index) => {
            acrux.inspector.section = section;
            acrux.inspector.index = index;
        }
        Act::SwitchTab(tab_id) => {
            if !acrux.select_session_tab(tab_id) {
                return Ok(());
            }
            acrux.inspector.keyboard = false;
            acrux.focus_composer = true;
            acrux.tool_focused = None;
        }
        Act::Pin(Some(path)) => pin(acrux, &path),
        Act::Pin(None) => {
            acrux.prefs.inspector_doc = None;
            if acrux.demo.is_none() {
                acrux.prefs.save();
            }
        }
        Act::EditDocument => {
            if let Some(path) = acrux.prefs.inspector_doc.clone() {
                acrux.tool_focused = None;
                acrux.open_editor_at(None, Some(path.into()), None);
            }
        }
        Act::Task(slot) => super::tasks::start(acrux, slot),
        Act::ShowTask(slot) => super::tasks::show(acrux, slot),
        Act::AskTasks => super::tasks::ask_agent(acrux),
        Act::SetRelease(release) => {
            acrux.tasks.release = release;
            super::tasks::refresh(acrux, true);
        }
        Act::RefreshUsage => acrux.refresh_usage(),
        Act::Copy(text) => ctx.copy_text(text),
        Act::Hide => toggle(acrux),
        Act::Leave => {
            acrux.inspector.keyboard = false;
            acrux.focus_composer = true;
            acrux.tool_focused = None;
        }
    }
    Ok(())
}
