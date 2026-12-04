//! Acrux's right sidebar: Steps, Active sessions, Limits, and Remote, each a mobile
//! `.steps-card`-style card (glass, 44 px header with a gradient badge, title, meta, chevron).
//! Keys while it has focus: ↑/↓ (j/k) pick an active session, Enter/Space switches to it, 1…4
//! open or close a card. Ctrl+Shift+I hides the panel (all keys: `ui::commands`). The header has
//! collapse-all and hide buttons. Spec: `docs/design/renderers.md`.
//!
//! The panel itself is the left sidebar's surface, mirrored (`glass::panel`). It reads the
//! focused tab's `AppState` and open agent tabs; there is no backend of its own.

mod card;
mod remote;
mod sessions;
mod steps;
mod usage;

use std::sync::Arc;

use egui::{Key, Modifiers, Rect, Ui, pos2, vec2};

use super::Shell;
use super::fx::Fx;
use super::glass::{self, Edge};
use super::style::Tokens;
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Steps,
    Sessions,
    Limits,
    Remote,
}

impl Section {
    const ALL: [Section; 4] = [Section::Steps, Section::Sessions, Section::Limits, Section::Remote];
}

/// What the inspector remembers between frames (UI only, not saved).
#[derive(Debug, Clone, Default)]
pub struct InspectorState {
    /// Collapsed cards.
    pub closed: Vec<Section>,
    /// The selected active session row in Inspector mode.
    pub session: Option<usize>,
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
    SelectSession(usize),
    /// Switch to the open agent tab at this index.
    SwitchTab(usize),
    Copy(String),
    /// Hide the inspector (Ctrl+Shift+I brings it back).
    Hide,
    /// Esc: back to the tab.
    Leave,
}

/// One frame's inputs for the cards.
pub struct View<'a> {
    pub t: &'a Tokens,
    pub state: Option<Arc<AppState>>,
    pub sessions: Vec<sessions::ActiveSession>,
    pub nav: &'a InspectorState,
    /// The inspector has keyboard focus and the keyboard is in use.
    pub ring: bool,
    /// The effects clock (pulses, glows, the selected-row shimmer).
    pub fx: Fx,
    /// Each agent's own colour (limits rows).
    pub agent_ink: [egui::Color32; 4],
}

impl View<'_> {
    pub fn open(&self, section: Section) -> bool {
        !self.nav.closed.contains(&section)
    }

    /// The selected active session: the keyboard's, else the currently focused tab.
    pub fn selected_session(&self) -> Option<usize> {
        let n = self.sessions.len();
        (n > 0).then(|| {
            self.nav
                .session
                .map(|i| i.min(n - 1))
                .or_else(|| self.sessions.iter().position(|s| s.active))
                .unwrap_or(0)
        })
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
            let mut acts = if cx.focused { keys(ui, &mut acrux.inspector, &active_sessions) } else { Vec::new() };
            if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(rect) {
                acrux.inspector.keyboard = false;
            }
            glass::panel(ui, rect, &acrux.tokens, Edge::Left, acrux.sky_clock, acrux.busy > 0.01);
            let view = View {
                t: &acrux.tokens,
                state,
                sessions: active_sessions,
                nav: &acrux.inspector,
                ring: cx.focused && acrux.inspector.keyboard,
                fx: Fx::at(ui.input(|i| i.time), Fx::mode(ui.ctx())),
                agent_ink: super::sidebar::AGENTS.map(|k| acrux.agent_tokens(k).accent),
            };
            acts.extend(draw(ui, rect, &view));
            acrux.inspector.reveal = false;
            if acts.iter().any(|act| matches!(act, Act::Leave | Act::SwitchTab(_))) {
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

    fn measure(&self, request: Measure, _cx: &MeasureCx<'_>) -> Option<f32> {
        match request {
            Measure::Width { .. } => Some(if self.shell.inspector_shown() { WIDTH } else { 0.0 }),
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

/// Inspector keys: ↑/↓ (k/j) pick an active session, Enter/Space switches to it, 1…4 toggle cards.
fn keys(ui: &Ui, nav: &mut InspectorState, active_sessions: &[sessions::ActiveSession]) -> Vec<Act> {
    if ui.ctx().egui_wants_keyboard_input() {
        return Vec::new();
    }
    let pressed = |keys: &[Key]| ui.input_mut(|i| keys.iter().any(|k| i.consume_key(Modifiers::NONE, *k)));
    if pressed(&[Key::Escape]) {
        return vec![Act::Leave];
    }
    // 1…4 open or close a card.
    let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4];
    if let Some((_, card)) = digits.into_iter().zip(Section::ALL).find(|(key, _)| pressed(&[*key])) {
        nav.keyboard = true;
        return vec![Act::Toggle(card)];
    }
    let n = active_sessions.len();
    if n == 0 {
        return Vec::new();
    }
    let current = nav
        .session
        .map(|i| i.min(n - 1))
        .or_else(|| active_sessions.iter().position(|s| s.active))
        .unwrap_or(0);
    let mut acts = Vec::new();
    if pressed(&[Key::ArrowUp]) {
        acts.push(Act::SelectSession(current.saturating_sub(1)));
    } else if pressed(&[Key::ArrowDown]) {
        acts.push(Act::SelectSession((current + 1).min(n - 1)));
    } else if pressed(&[Key::Enter, Key::Space]) {
        acts.push(Act::SwitchTab(active_sessions[current].tab_index));
    } else {
        return acts;
    }
    nav.keyboard = true;
    nav.reveal = true;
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
    let any_open = Section::ALL.iter().any(|s| v.open(*s));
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
            for section in Section::ALL {
                match section {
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
        Act::SelectSession(i) => acrux.inspector.session = Some(i),
        Act::SwitchTab(tab_index) => {
            acrux.select(tab_index);
            acrux.inspector.keyboard = false;
            acrux.focus_composer = true;
            acrux.tool_focused = None;
        }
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
