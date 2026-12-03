//! The top of the sidebar: head (mark, wordmark, hide), the agent tiles, and the workspace,
//! model, mode and effort controls (Orbit's drawer head, agent grid and address row; Deck's
//! "Agent" section).

use crate::ui::typography::{BADGE, BRAND, CAPTION, CONTROL, Ink, PATH_VALUE};
use egui::{Color32, Rect, Response, Ui, pos2, vec2};

use super::{Act, AGENTS, Section, View};
use crate::orbit::agents::AgentAvailability;
use crate::orbit::backend::BackendKind;
use crate::orbit::state::{AppState, ConnectionState};
use crate::ui::icons::{Icon, paint_icon, paint_acrux_mark};
use crate::ui::paint::{Gradient, fade, galley, gradient_rect, gradient_text, one_line, path_tail, text_left};
use crate::ui::style::Tokens;
use crate::ui::widgets::{DISABLED, R_CTRL, focus_ring, icon_button, interact, secondary_fill};

const HEAD_H: f32 = 44.0;
const TILE_H: f32 = 46.0;
const CHIP_H: f32 = 30.0;
const GAP: f32 = 6.0;

/// Where the parts of the top block go inside `inner` (already padded).
pub struct Layout {
    pub head: Rect,
    pub tiles: Rect,
    pub workspace: Rect,
    pub model: Rect,
    pub mode: Rect,
    pub effort: Rect,
    /// Where the top block ends.
    pub bottom: f32,
}

pub fn layout(inner: Rect) -> Layout {
    let head = Rect::from_min_size(pos2(inner.left(), inner.top() + 10.0), vec2(inner.width(), HEAD_H));
    let tiles = Rect::from_min_size(pos2(inner.left(), head.bottom() + 10.0), vec2(inner.width(), 2.0 * TILE_H + GAP));
    let row = |y: f32| Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), CHIP_H));
    let workspace = row(tiles.bottom() + 12.0);
    let model = row(workspace.bottom() + GAP);
    let full = row(model.bottom() + GAP);
    let mode_w = ((full.width() - GAP) * 0.6).round();
    let mode = Rect::from_min_size(full.min, vec2(mode_w, CHIP_H));
    let effort = Rect::from_min_max(pos2(mode.right() + GAP, full.top()), full.max);
    Layout { head, tiles, workspace, model, mode, effort, bottom: full.bottom() + 14.0 }
}

impl Layout {
    /// The control a list section opens under.
    pub fn anchor(&self, section: Section) -> Option<Rect> {
        match section {
            Section::Workspace => Some(self.workspace),
            Section::Model => Some(self.model),
            Section::Mode => Some(self.mode),
            Section::Effort => Some(self.effort),
            _ => None,
        }
    }
}

/// Draws the top block; returns where it ends.
pub fn draw(ui: &mut Ui, inner: Rect, v: &View<'_>, acts: &mut Vec<Act>) -> f32 {
    let t = v.t;
    let l = layout(inner);
    let head = l.head;
    paint_acrux_mark(ui.painter(), pos2(head.left() + 15.0, head.center().y), 30.0, t);
    let g = galley(ui, "Acrux", BRAND, Color32::WHITE);
    let at = pos2(head.left() + 30.0 + 12.0, head.center().y - g.size().y / 2.0);
    gradient_text(ui.painter(), at, g, &Gradient::even(120.0, &[t.ramp_ink[0], t.ramp_ink[2]]));
    let hide = Rect::from_center_size(pos2(head.right() - 15.0, head.center().y), vec2(32.0, 32.0));
    if icon_button(ui, hide, "Hide sidebar (Ctrl+B)", Icon::Menu, 17.0, true, t).clicked() {
        acts.push(Act::Collapse);
    }
    let keys = hide.translate(vec2(-34.0, 0.0));
    if icon_button(ui, keys, "Commands & keys (F1)", Icon::Slash, 16.0, true, t).clicked() {
        acts.push(Act::OpenMenu);
    }

    // Agent tiles: 2 x 2.
    let s = v.state.as_deref();
    let tile_w = (l.tiles.width() - GAP) / 2.0;
    for (i, kind) in AGENTS.into_iter().enumerate() {
        let min = l.tiles.min + vec2((i % 2) as f32 * (tile_w + GAP), (i / 2) as f32 * (TILE_H + GAP));
        let rect = Rect::from_min_size(min, vec2(tile_w, TILE_H));
        let selected = s.is_some_and(|s| s.backend == kind);
        let kb = v.kb(Section::Agents) == Some(i);
        if agent_tile(ui, rect, kind, selected, kb, v).clicked() {
            acts.push(Act::Select(Section::Agents, i));
            if !selected {
                acts.push(Act::Agent(kind));
            }
        }
    }

    // Workspace, then model / mode / effort.
    let cwd = s.map(|s| s.cwd.as_str()).unwrap_or("");
    let ws = Chip { icon: Icon::Folder, label: cwd, path: true, hint: "Workspace: switch folder" };
    chip(ui, l.workspace, Section::Workspace, ws, s.is_some(), v, acts);
    let model = s.map(model_label).unwrap_or_default();
    let has_models = s.is_some_and(|s| !s.models.is_empty());
    let hint = if has_models { "Model" } else { "Models appear once the agent connects" };
    chip(ui, l.model, Section::Model, Chip { icon: Icon::Bolt, label: &model, path: false, hint }, has_models, v, acts);
    let mode = s.map(|s| s.current_mode_name().to_owned()).unwrap_or_default();
    let has_modes = s.is_some_and(|s| !s.modes.is_empty());
    let hint = if has_modes { "Mode" } else { "This agent has no modes" };
    chip(ui, l.mode, Section::Mode, Chip { icon: Icon::Shield, label: &mode, path: false, hint }, has_modes, v, acts);
    let effort = s.map(|s| s.current_effort()).unwrap_or("");
    let effort_chip = Chip { icon: Icon::Clock, label: effort, path: false, hint: "Reasoning effort" };
    chip(ui, l.effort, Section::Effort, effort_chip, s.is_some(), v, acts);
    l.bottom
}

/// The selected tile's caption: the short model name, or the connection while it isn't up.
fn model_label(s: &AppState) -> String {
    shorten_model_label(s.current_model_name(), &s.current_model)
}

/// An agent tile: its own ramp, filled when selected; caption = model or availability.
fn agent_tile(ui: &Ui, rect: Rect, kind: BackendKind, selected: bool, kb: bool, v: &View<'_>) -> Response {
    let wt = v.world(kind);
    let s = v.state.as_deref();
    let availability = s.and_then(|s| s.agent_registry.get(kind)).map(|a| a.availability);
    let missing = availability == Some(AgentAvailability::NotInstalled);
    let caption = match (selected, s) {
        (true, Some(s)) if !matches!(s.connection, ConnectionState::Connected | ConnectionState::Demo) => {
            s.connection.label().to_owned()
        }
        (true, Some(s)) => model_label(s),
        _ => match availability {
            Some(AgentAvailability::Ready) => "Ready".to_owned(),
            Some(AgentAvailability::NeedsAuth) => "Needs sign-in".to_owned(),
            Some(AgentAvailability::NotInstalled) => "Not installed".to_owned(),
            None => "New tab".to_owned(),
        },
    };
    let r = interact(ui, rect, ("agent", kind.short_label()), kind.label(), !missing, Some(selected));
    let p = ui.painter();
    let o = if missing { 0.62 } else { 1.0 };
    let hot = r.hovered() && !missing;
    if selected {
        gradient_rect(p, rect, R_CTRL, &wt.fill_grad());
    } else {
        let a = if hot { 0.18 } else { 0.10 };
        gradient_rect(p, rect, R_CTRL, &Gradient::even(120.0, &[fade(wt.ramp[0], a), fade(wt.ramp[1], a * 0.6)]).gamma_multiply(o));
        let border = if hot { wt.line } else { v.t.border };
        p.rect_stroke(rect, R_CTRL, egui::Stroke::new(1.0, border.gamma_multiply(o)), egui::StrokeKind::Inside);
    }
    let inner = rect.shrink2(vec2(10.0, 7.0));
    let fg = if selected { wt.on_fill } else { wt.accent_strong.gamma_multiply(o) };
    let top_c = inner.top() + 8.0;
    let cap_c = inner.bottom() - 7.0;
    paint_icon(p, Icon::agent(kind), pos2(inner.left() + 7.0, top_c), 14.0, fg);
    let mut name_right = inner.right();
    if availability == Some(AgentAvailability::NeedsAuth) {
        name_right = badge(ui, inner.right(), top_c, "Setup", selected, v.t) - 4.0;
    }
    let name = one_line(ui, kind.label(), CONTROL, fg, name_right - inner.left() - 19.0);
    text_left(p, name, inner.left() + 19.0, top_c, fg);
    let cap_fg = if selected { wt.on_fill.gamma_multiply(0.86) } else { v.t.muted.gamma_multiply(o) };
    let cap = one_line(ui, &caption, CAPTION, cap_fg, inner.width());
    text_left(p, cap, inner.left(), cap_c, cap_fg);
    if kb {
        focus_ring(ui, rect, R_CTRL, v.t);
    }
    let hover = match availability {
        Some(AgentAvailability::NotInstalled) => format!("{} isn't installed on this PC", kind.label()),
        Some(AgentAvailability::NeedsAuth) => format!("{}: sign in first", kind.label()),
        _ if selected => format!("{} · {caption}", kind.label()),
        _ if s.is_none() => format!("Open a {} tab", kind.label()),
        _ => format!("Switch this tab to {}", kind.label()),
    };
    r.on_hover_text(hover)
}

/// A small warning pill ending at `right`; returns its left edge.
fn badge(ui: &Ui, right: f32, cy: f32, label: &str, on_fill: bool, t: &Tokens) -> f32 {
    let (bg, ink) = if on_fill { (Color32::from_black_alpha(66), t.on_fill) } else { (t.warn_bg, t.warning) };
    let g = galley(ui, label, BADGE, ink);
    let rect = Rect::from_center_size(pos2(right - (g.size().x + 10.0) / 2.0, cy), vec2(g.size().x + 10.0, g.size().y + 2.0));
    ui.painter().rect_filled(rect, rect.height() / 2.0, bg);
    text_left(ui.painter(), g, rect.left() + 5.0, cy, ink);
    rect.left()
}

struct Chip<'a> {
    icon: Icon,
    label: &'a str,
    /// Show the end of the text (a path) when it doesn't fit.
    path: bool,
    hint: &'a str,
}

/// A control that opens its list under it: icon, value, chevron (Orbit's address row and
/// secondary buttons).
fn chip(ui: &Ui, rect: Rect, section: Section, c: Chip<'_>, enabled: bool, v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let open = v.nav.open == Some(section);
    let r = interact(ui, rect, ("chip", section as u8), c.hint, enabled, Some(open));
    let o = if enabled { 1.0 } else { DISABLED };
    secondary_fill(ui.painter(), rect, R_CTRL, (r.hovered() && enabled) || open, o, t);
    let cy = rect.center().y;
    let icon_c = if open { t.accent_strong } else { t.text2 };
    paint_icon(ui.painter(), c.icon, pos2(rect.left() + 15.0, cy), 13.0, icon_c.gamma_multiply(o));
    let chevron = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    paint_icon(ui.painter(), chevron, pos2(rect.right() - 13.0, cy), 12.0, t.muted.gamma_multiply(o));
    let x = rect.left() + 28.0;
    let width = rect.right() - 24.0 - x;
    let colour = if c.path { t.ink(Ink::Secondary) } else { t.ink(Ink::Primary) };
    let label = if c.label.is_empty() { "—" } else { c.label };
    let g = if c.path { path_tail(ui, label, PATH_VALUE, colour, width) } else { one_line(ui, label, CONTROL, colour, width) };
    text_left(ui.painter(), g, x, cy, colour.gamma_multiply(o));
    if v.kb(section).is_some() && !open {
        focus_ring(ui, rect, R_CTRL, t);
    }
    let hint = if c.path && !c.label.is_empty() { c.label } else { c.hint };
    let r = if enabled { r.on_hover_text(hint) } else { r.on_disabled_hover_text(c.hint) };
    if r.clicked() {
        acts.push(Act::Open(if open { None } else { Some(section) }));
    }
}

/// `shortenModelLabel` (Orbit): drop "(latest)", keep at most 20 characters.
pub fn shorten_model_label(label: &str, id: &str) -> String {
    let lower = label.to_ascii_lowercase();
    let clean = match lower.find("(latest)") {
        Some(i) => format!("{}{}", label[..i].trim_end(), label[i + 8..].trim_start()),
        None => label.to_owned(),
    };
    let clean = clean.trim();
    if clean.chars().count() <= 20 {
        clean.to_owned()
    } else if id.chars().count() <= 20 {
        id.to_owned()
    } else {
        clean.chars().take(19).chain(std::iter::once('…')).collect()
    }
}
