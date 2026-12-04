//! Acrux's right sidebar: Orbit Deck's inspector (`agytui/src/ui/inspector.rs`) in Orbit
//! mobile's look. Deck's structure and order: Steps, Tools, Subagents, Usage, Limits, Remote,
//! each a mobile `.steps-card`-style card (glass, 44 px header with a gradient badge, title,
//! meta, chevron). Deck's keys while it has focus: ↑/↓ (j/k) pick a tool, Enter opens it; Acrux
//! adds C (copy) and O (open the file). Ctrl+I hides the panel (all keys: `ui::commands`). The
//! header has collapse-all and hide buttons. Spec: `docs/design/renderers.md`.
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
use super::mode::{Mode, card};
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
    /// Collapse or expand one card.
    Toggle(Section),
    /// Collapse (false) or expand (true) every card.
    SetAllOpen(bool),
    SelectTool(usize),
    Copy(String),
    /// Open a tool location (`path[:line]`) in the default app.
    OpenFile(String),
    /// Hide the inspector (Ctrl+I brings it back).
    Hide,
    /// Esc: back to the tab.
    Leave,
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
                fx: Fx::at(ui.input(|i| i.time), Fx::mode(ui.ctx())),
                agent_ink: super::sidebar::AGENTS.map(|k| acrux.agent_tokens(k).accent),
            };
            acts.extend(draw(ui, rect, &view));
            acrux.inspector.reveal = false;
            if acts.iter().any(|act| matches!(act, Act::Leave)) {
                cx.emit(Action::Focus(Name::from_static("body")));
            }
            // The guide card beside the panel while the keyboard drives it.
            if cx.focused && acrux.inspector.keyboard && acrux.overlay == super::Overlay::None {
                egui::Area::new(egui::Id::unique("acrux-inspector-guide"))
                    .order(egui::Order::Foreground)
                    .pivot(egui::Align2::RIGHT_BOTTOM)
                    .fixed_pos(pos2(rect.left() - 8.0, rect.bottom() - 8.0))
                    .show(ui.ctx(), |ui| card(ui, Mode::Inspector, "Inspector mode", &acrux.tokens));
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

/// The global fold key in inspector mode: the selected tool while the Tools card is open, else
/// every card.
pub fn fold(acrux: &mut super::Acrux) {
    let state = acrux.active_state().filter(|_| !acrux.inspector.closed.contains(&Section::Tools));
    let tool = state.as_ref().and_then(|s| {
        let last = s.tools.len().checked_sub(1)?;
        s.tools.get(acrux.inspector.tool.map_or(last, |i| i.min(last)))
    });
    match tool {
        Some(tool) => {
            acrux.send(Cmd::ToggleTool(tool.id.clone()));
            acrux.inspector.reveal = true;
        }
        None => fold_cards(acrux),
    }
}

/// Collapses every card, or expands them all when none is open.
pub fn fold_cards(acrux: &mut super::Acrux) {
    let any_open = Section::ALL.iter().any(|s| !acrux.inspector.closed.contains(s));
    acrux.inspector.closed = if any_open { Section::ALL.to_vec() } else { Vec::new() };
}

/// Deck's inspector keys: ↑/↓ (k/j) pick a tool, Enter/Space opens or closes it; Acrux's C
/// copies it, O opens its file.
fn keys(ui: &Ui, nav: &mut InspectorState, s: Option<&AppState>) -> Vec<Act> {
    if ui.ctx().egui_wants_keyboard_input() {
        return Vec::new();
    }
    let pressed = |keys: &[Key]| ui.input_mut(|i| keys.iter().any(|k| i.consume_key(Modifiers::NONE, *k)));
    if pressed(&[Key::Escape]) {
        return vec![Act::Leave];
    }
    // 1…6 open or close a card.
    let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6];
    if let Some((_, card)) = digits.into_iter().zip(Section::ALL).find(|(key, _)| pressed(&[*key])) {
        nav.keyboard = true;
        return vec![Act::Toggle(card)];
    }
    let Some(s) = s.filter(|s| !s.tools.is_empty()) else { return Vec::new() };
    let n = s.tools.len();
    let current = nav.tool.map_or(n - 1, |i| i.min(n - 1));
    let mut acts = Vec::new();
    if pressed(&[Key::ArrowUp]) {
        acts.push(Act::SelectTool(current.saturating_sub(1)));
    } else if pressed(&[Key::ArrowDown]) {
        acts.push(Act::SelectTool((current + 1).min(n - 1)));
    } else if pressed(&[Key::Enter, Key::Space]) {
        acts.push(Act::Send(Cmd::ToggleTool(s.tools[current].id.clone())));
    } else if let Some((_, action)) = [(Key::C, ToolAction::Copy), (Key::O, ToolAction::Open)]
        .into_iter()
        .find(|(k, _)| pressed(&[*k]))
    {
        acts.extend(action.act(&s.tools[current]));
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
    if widgets::icon_button(ui, btn(0.0), "Hide inspector (Ctrl+I)", Icon::Close, 15.0, true, t).clicked() {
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

/// The actions a selected tool offers (buttons under an open row, and the C/O keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolAction {
    Copy,
    Open,
}

impl ToolAction {
    pub const ALL: [ToolAction; 2] = [ToolAction::Copy, ToolAction::Open];

    /// Button label, icon and tooltip.
    pub fn label(self) -> (&'static str, Icon, &'static str) {
        match self {
            ToolAction::Copy => ("Copy", Icon::Copy, "Copy the diff or output (C)"),
            ToolAction::Open => ("Open", Icon::File, "Open the file in its default app (O)"),
        }
    }

    /// What it does for `tc`; `None` when the call has nothing for it (no output, no file).
    pub fn act(self, tc: &crate::orbit::state::ToolCallRecord) -> Option<Act> {
        match self {
            ToolAction::Copy => super::tool::copy_text(tc).map(Act::Copy),
            ToolAction::Open => tc.locations.first().cloned().map(Act::OpenFile),
        }
    }
}

/// Runs one inspector action against Acrux and the focused tab; `Err` is a message for the
/// error popup (a file that won't open).
fn apply(acrux: &mut super::Acrux, act: Act, ctx: &egui::Context) -> std::result::Result<(), String> {
    ctx.request_repaint();
    match act {
        Act::Send(cmd) => acrux.send(cmd),
        Act::Toggle(section) => toggle_card(acrux, section),
        Act::SetAllOpen(open) => acrux.inspector.closed = if open { Vec::new() } else { Section::ALL.to_vec() },
        Act::SelectTool(i) => acrux.inspector.tool = Some(i),
        Act::Copy(text) => ctx.copy_text(text),
        Act::OpenFile(location) => {
            let cwd = acrux.active_state().map(|s| s.cwd.clone()).unwrap_or_default();
            if acrux.demo.is_some() {
                acrux.set_toast(format!("Open {}", super::files::resolve(&cwd, &location).display()));
            } else {
                super::files::open(&cwd, &location)?;
            }
        }
        Act::Hide => toggle(acrux),
        Act::Leave => {
            acrux.inspector.keyboard = false;
            acrux.focus_composer = true;
            acrux.tool_focused = None;
        }
    }
    Ok(())
}
