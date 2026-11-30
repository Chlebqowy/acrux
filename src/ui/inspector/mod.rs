//! Acrux's right sidebar: Orbit Deck's inspector (`agytui/src/ui/inspector.rs`) in Orbit
//! mobile's look. Deck's structure and order: Steps, Tools, Subagents, Usage, Limits, Remote,
//! each a mobile `.steps-card`-style card (glass, 44 px header with a gradient badge, title,
//! meta, chevron). Deck's keys while it has focus: ↑/↓ (j/k) pick a tool, Enter opens it;
//! Ctrl+I hides it, Ctrl+Y shares to the phone. Spec: `docs/design/renderers.md`.
//!
//! The panel itself is the left sidebar's surface, mirrored (`glass::panel`). It reads the
//! focused tab's `AppState` and sends Deck's commands; there is no backend of its own.

mod agents;
mod card;
mod remote;
mod steps;
mod tools;
mod usage;

use std::sync::Arc;

use egui::{Key, Modifiers, Rect, Ui, pos2, vec2};

use super::Shell;
use super::fx::{Effects, Fx};
use super::glass::{self, Edge};
use super::style::Tokens;
use super::typography::{HEADING, Ink, META};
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

/// `Action::custom(TOGGLE)` shows or hides the inspector (Ctrl+I, as in Deck).
pub const TOGGLE: &str = "toggle-inspector";
/// `Action::custom(REMOTE)` starts or stops sharing to the phone (Ctrl+Y, as in Deck).
pub const REMOTE: &str = "toggle-remote";

/// The cards, in Deck's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Steps,
    Tools,
    Subagents,
    Usage,
    Limits,
    Remote,
}

impl Section {
    const ALL: [Section; 6] = [Section::Steps, Section::Tools, Section::Subagents, Section::Usage, Section::Limits, Section::Remote];
}

/// What the inspector remembers between frames (UI only, not saved).
#[derive(Debug, Clone, Default)]
pub struct InspectorState {
    /// Collapsed cards.
    pub closed: Vec<Section>,
    /// The selected tool (Deck's `inspector_tool_index`); follows the newest tool until the
    /// keyboard moves it.
    pub tool: Option<usize>,
    /// The keyboard was used since the last click: show the focus ring.
    pub keyboard: bool,
    /// Scroll the selected tool into view on the next frame.
    pub reveal: bool,
}

/// What the inspector asks for; applied after drawing.
#[derive(Debug, Clone)]
pub enum Act {
    Send(Cmd),
    Toggle(Section),
    SelectTool(usize),
    Copy(String),
}

/// One frame's inputs for the cards.
pub struct View<'a> {
    pub t: &'a Tokens,
    pub state: Option<Arc<AppState>>,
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

    /// The selected tool: the keyboard's, else the newest.
    pub fn selected_tool(&self) -> Option<usize> {
        let n = self.state.as_ref().map_or(0, |s| s.tools.len());
        (n > 0).then(|| self.nav.tool.map_or(n - 1, |i| i.min(n - 1)))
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
            if !cx.focused {
                acrux.inspector.keyboard = false;
            }
            let mut acts = if cx.focused { keys(ui, &mut acrux.inspector, state.as_deref()) } else { Vec::new() };
            if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(rect) {
                acrux.inspector.keyboard = false;
            }
            glass::panel(ui, rect, &acrux.tokens, Edge::Left, acrux.sky_clock, acrux.busy > 0.01);
            let view = View {
                t: &acrux.tokens,
                state,
                nav: &acrux.inspector,
                ring: cx.focused && acrux.inspector.keyboard,
                fx: Fx::at(ui.input(|i| i.time), Effects::Full),
                agent_ink: super::sidebar::AGENTS.map(|k| acrux.agent_tokens(k).accent),
            };
            acts.extend(draw(ui, rect, &view));
            acrux.inspector.reveal = false;
            for act in acts {
                apply(acrux, act, &ctx);
            }
        });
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

    fn on_action(&mut self, action: &Action, cx: &mut ComponentCx<'_>) -> Result<()> {
        if action.is_custom(TOGGLE) {
            self.shell.with_loaded(|acrux| {
                acrux.prefs.show_inspector = !acrux.prefs.show_inspector;
                if acrux.demo.is_none() {
                    acrux.prefs.save();
                }
            });
            cx.emit(Action::Redraw);
        }
        if action.is_custom(REMOTE) {
            self.shell.with_loaded(|acrux| acrux.send(Cmd::ToggleRemote));
            cx.emit(Action::Redraw);
        }
        Ok(())
    }
}

/// Deck's inspector keys: ↑/↓ (k/j) pick a tool, Enter/Space opens or closes it.
fn keys(ui: &Ui, nav: &mut InspectorState, s: Option<&AppState>) -> Vec<Act> {
    if ui.ctx().egui_wants_keyboard_input() {
        return Vec::new();
    }
    let Some(s) = s.filter(|s| !s.tools.is_empty()) else { return Vec::new() };
    let pressed = |keys: &[Key]| ui.input_mut(|i| keys.iter().any(|k| i.consume_key(Modifiers::NONE, *k)));
    let n = s.tools.len();
    let current = nav.tool.map_or(n - 1, |i| i.min(n - 1));
    let mut acts = Vec::new();
    if pressed(&[Key::ArrowUp, Key::K]) {
        acts.push(Act::SelectTool(current.saturating_sub(1)));
    } else if pressed(&[Key::ArrowDown, Key::J]) {
        acts.push(Act::SelectTool((current + 1).min(n - 1)));
    } else if pressed(&[Key::Enter, Key::Space]) {
        acts.push(Act::Send(Cmd::ToggleTool(s.tools[current].id.clone())));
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
    let hint = META.galley(ui, "Ctrl+I", t.ink(Ink::Muted));
    p.galley(pos2(head.right() - PAD - hint.size().x, head.center().y - hint.size().y / 2.0), hint, t.muted);
    super::widgets::hairline(ui, inner.left()..=inner.right(), head.bottom(), t);
    let body = Rect::from_min_max(pos2(inner.left(), head.bottom() + 1.0), inner.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("inspector-body"));
    egui::ScrollArea::vertical().id_salt("inspector-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(PAD as i8, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(0.0, 10.0);
            for section in Section::ALL {
                match section {
                    Section::Steps => steps::card(ui, v, &mut acts),
                    Section::Tools => tools::card(ui, v, &mut acts),
                    Section::Subagents => agents::card(ui, v, &mut acts),
                    Section::Usage => usage::usage_card(ui, v, &mut acts),
                    Section::Limits => usage::limits_card(ui, v, &mut acts),
                    Section::Remote => remote::card(ui, v, &mut acts),
                }
            }
        });
    });
    acts
}

/// Runs one inspector action against Acrux and the focused tab.
fn apply(acrux: &mut super::Acrux, act: Act, ctx: &egui::Context) {
    match act {
        Act::Send(cmd) => acrux.send(cmd),
        Act::Toggle(section) => {
            let closed = &mut acrux.inspector.closed;
            if let Some(i) = closed.iter().position(|s| *s == section) {
                closed.remove(i);
            } else {
                closed.push(section);
            }
        }
        Act::SelectTool(i) => acrux.inspector.tool = Some(i),
        Act::Copy(text) => ctx.copy_text(text),
    }
    ctx.request_repaint();
}
