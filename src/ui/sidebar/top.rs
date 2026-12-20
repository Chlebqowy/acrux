//! The top of the sidebar: head (mark, wordmark, hide), the agent tiles, and the workspace,
//! model, mode and effort controls (Orbit's drawer head, agent grid and address row; Deck's
//! "Agent" section).

use crate::ui::typography::{BADGE, BRAND, CAPTION, CONTROL, HEADING, Ink};
use egui::{Color32, Rect, Response, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::pill::{self, Kind, Lead, Pill, Tone};
use super::{Act, AGENTS, Section, View, options};
use crate::orbit::agents::AgentAvailability;
use crate::orbit::backend::BackendKind;
use crate::orbit::state::AppState;
use crate::ui::fx;
use crate::ui::icons::{Icon, paint_icon, paint_acrux_mark};
use crate::ui::paint::{Gradient, fade, galley, gradient_rect, gradient_text, one_line, text_left};
use crate::ui::style::{S1, Tokens};
use crate::ui::widgets::{focus_ring, icon_button, interact};

pub const HEAD_H: f32 = 44.0;
const TILE_H: f32 = 48.0;
const CHIP_H: f32 = pill::HEIGHT;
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
    let rows = AGENTS.len().div_ceil(2) as f32;
    let tiles = Rect::from_min_size(pos2(inner.left(), head.bottom() + 10.0), vec2(inner.width(), rows * TILE_H + (rows - 1.0) * GAP));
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
    /// The selectors narrowed to their pills (mobile's pills are as wide as their content).
    pub fn fit(mut self, ui: &Ui, s: Option<&AppState>) -> Self {
        let width = |section, max| selector(section, s).width(ui, max);
        self.workspace.set_width(width(Section::Workspace, self.workspace.width()));
        self.model.set_width(width(Section::Model, self.model.width()));
        let row = self.effort.right() - self.mode.left();
        let effort = if s.is_some_and(|s| !options(Section::Effort, s).is_empty()) {
            width(Section::Effort, row / 2.0)
        } else {
            0.0
        };
        self.mode.set_width(width(Section::Mode, row - S1 - effort));
        self.effort = Rect::from_min_size(pos2(self.mode.right() + S1, self.mode.top()), vec2(effort, CHIP_H));
        self
    }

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

/// The mark, the wordmark and the hide button; true when that was clicked.
pub fn brand(ui: &Ui, head: Rect, hide_label: &str, t: &Tokens) -> bool {
    paint_acrux_mark(ui.painter(), pos2(head.left() + 15.0, head.center().y), 30.0, t);
    let g = galley(ui, "Acrux", BRAND, Color32::WHITE);
    let at = pos2(head.left() + 30.0 + 12.0, head.center().y - g.size().y / 2.0);
    gradient_text(ui.painter(), at, g, &Gradient::even(120.0, &[t.ramp_ink[0], t.ramp_ink[2]]));
    hide_button(ui, head, hide_label, t)
}

fn hide_button(ui: &Ui, head: Rect, label: &str, t: &Tokens) -> bool {
    let rect = Rect::from_center_size(pos2(head.right() - 15.0, head.center().y), vec2(32.0, 32.0));
    icon_button(ui, rect, label, Icon::Menu, 17.0, true, t).clicked()
}

/// Draws the top block; returns where it ends.
pub fn draw(ui: &mut Ui, inner: Rect, v: &View<'_>, acts: &mut Vec<Act>) -> f32 {
    let t = v.t;
    let l = layout(inner);
    let hide = "Hide sidebar (Ctrl+Shift+B)";
    let hidden = if v.manual {
        let title = HEADING.galley(ui, "Agent", t.ink(Ink::Primary));
        ui.painter().galley(pos2(l.head.left(), l.head.center().y - title.size().y / 2.0), title, t.text);
        hide_button(ui, l.head, hide, t)
    } else {
        brand(ui, l.head, hide, t)
    };
    if hidden {
        acts.push(Act::Collapse);
    }

    // Agent tiles: two columns, with an extra row when needed.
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

    // Workspace, then model / mode / effort (inline pills, still one keyboard selector block).
    let l = l.fit(ui, s);
    let cwd = s.map(|s| s.cwd.as_str()).unwrap_or("");
    let hint = if cwd.is_empty() { "Workspace: switch folder" } else { cwd };
    chip(ui, l.workspace, Section::Workspace, s.is_some(), hint, v, acts);
    let has_models = s.is_some_and(|s| !options(Section::Model, s).is_empty());
    let hint = if has_models { "Model" } else { "Models appear once the agent connects" };
    chip(ui, l.model, Section::Model, has_models, hint, v, acts);
    let has_modes = s.is_some_and(|s| !s.modes.is_empty());
    let mode_hint = s.map(|s| cycle_hint("Mode", Section::Mode, s)).unwrap_or_default();
    chip(ui, l.mode, Section::Mode, has_modes, &mode_hint, v, acts);
    if l.effort.is_positive() && let Some(s) = s {
        let hint = cycle_hint("Effort", Section::Effort, s);
        chip(ui, l.effort, Section::Effort, true, &hint, v, acts);
    }
    l.bottom
}

/// The selected tile's caption: the short model name, or the connection while it isn't up.
fn model_label(s: &AppState) -> String {
    options(Section::Model, s).into_iter().find(|model| model.active)
        .map_or_else(|| s.current_model_name().to_owned(), |model| model.label)
}

fn cycle_hint(name: &str, section: Section, s: &AppState) -> String {
    let choices = options(section, s).into_iter().map(|row| row.label).collect::<Vec<_>>().join(" → ");
    format!("{name}: {choices}")
}

/// An agent tile (copied from Orbit mobile's `drawer.rs` `agent_tile`): its own ramp, filled
/// with shadow when selected; caption = model or availability.
fn agent_tile(ui: &Ui, rect: Rect, kind: BackendKind, selected: bool, kb: bool, v: &View<'_>) -> Response {
    let wt = v.world(kind);
    let s = v.state.as_deref();
    let availability = s.and_then(|s| s.availability(kind));
    let missing = availability == Some(AgentAvailability::NotInstalled);
    let needs_setup = availability == Some(AgentAvailability::NeedsAuth);
    let caption = crate::ui::models::agent_caption(v.config, s, kind);
    let label = super::agent_short(kind);
    let r = interact(ui, rect, ("agent", kind.short_label()), label, !missing, Some(selected));
    let p = ui.painter();
    let o = if missing { 0.68 } else if needs_setup && !selected { 0.78 } else { 1.0 };
    let hot = r.hovered() && !missing;
    let r_tile = v.t.surface.ctrl_radius;
    if selected {
        let shadow = if let Some(tint) = v.t.surface.shadow_tint {
            let [ox, oy] = v.t.surface.shadow_offset;
            fx::BoxShadow::new(ox, oy, 10.0, 0.0, tint.gamma_multiply(o))
        } else {
            fx::BoxShadow::new(0.0, 2.0, 10.0, 0.0, fade(wt.fx.agent[1], 0.35 * o))
        };
        fx::box_shadows(p, rect, r_tile, &[shadow]);
        gradient_rect(p, rect, r_tile, &wt.fill_grad().gamma_multiply(o));
        if v.t.surface.paper_trim {
            p.rect_stroke(rect, r_tile, egui::Stroke::new(v.t.surface.border_width, wt.fx.agent[0].gamma_multiply(o)), egui::StrokeKind::Inside);
        }
    } else {
        let (a0, a1) = if hot { (0.16, 0.10) } else { (0.10, 0.06) };
        gradient_rect(
            p,
            rect,
            r_tile,
            &Gradient::even(120.0, &[fade(wt.fx.agent[0], a0), fade(wt.fx.agent[1], a1)]).gamma_multiply(o),
        );
        let border = if hot { wt.line } else { v.t.fx.border };
        p.rect_stroke(rect, r_tile, egui::Stroke::new(v.t.surface.border_subtle, border.gamma_multiply(o)), egui::StrokeKind::Inside);
    }
    // Use the same two line boxes across tile states. Scale the text metrics independently of the tile.
    let inner = rect.shrink2(vec2(10.0, 7.0));
    let name_style = CONTROL.line_height(1.5);
    let caption_style = CAPTION.line_height(1.25);
    let top_h = (1.5 * name_style.size).max(14.0);
    let caption_h = 1.25 * caption_style.size;
    let top_c = rect.center().y - (2.0 + caption_h) / 2.0;
    let fg = (if selected { wt.on_fill } else { wt.accent_strong }).gamma_multiply(o);
    let mut name_right = inner.right();
    if needs_setup {
        let st = BADGE.line_height(1.4);
        let (bg, ink, border) = if selected {
            (Color32::from_black_alpha(66), wt.on_fill, Color32::from_white_alpha(71))
        } else {
            (v.t.warn_bg, v.t.warning, fade(v.t.warning, 0.32))
        };
        let g = st.galley(ui, "Setup", ink.gamma_multiply(o));
        let name_width = name_style.galley(ui, label, fg).size().x;
        let minimum_width = 18.0 + name_width + 4.0 + 12.0 + g.size().x;
        let icon = (minimum_width + 12.0 <= inner.width()).then_some(Icon::Alert);
        let icon_width = icon.map_or(0.0, |_| 12.0);
        let width = 12.0 + icon_width + g.size().x;
        let height = g.size().y.max(10.0) + 4.0;
        let badge = Rect::from_center_size(pos2(inner.right() - width / 2.0, top_c), vec2(width, height));
        p.rect(badge, v.t.surface.pill_radius(height), bg.gamma_multiply(o), egui::Stroke::new(1.0, border.gamma_multiply(o)), egui::StrokeKind::Inside);
        if let Some(icon) = icon {
            paint_icon(p, icon, pos2(badge.left() + 11.0, top_c), 10.0, ink.gamma_multiply(o));
        }
        text_left(p, g, badge.left() + 6.0 + icon_width, top_c, ink.gamma_multiply(o));
        name_right = badge.left() - 4.0;
    }
    paint_icon(p, Icon::agent(kind), pos2(inner.left() + 6.5, top_c), 13.0, fg);
    let name = one_line(ui, label, name_style, fg, name_right - inner.left() - 18.0);
    text_left(p, name, inner.left() + 18.0, top_c, fg);
    let cap_c = top_c + top_h / 2.0 + 2.0 + caption_h / 2.0;
    let cap_fg = if selected {
        wt.on_fill.gamma_multiply(0.86 * o)
    } else {
        v.t.muted.gamma_multiply(o)
    };
    let cap = one_line(ui, &caption, caption_style, cap_fg, inner.width());
    text_left(p, cap, inner.left(), cap_c, cap_fg);
    if kb {
        focus_ring(ui, rect, r_tile, v.t);
    }
    let hover = match availability {
        Some(AgentAvailability::NotInstalled) => {
            let place = if s.is_some_and(|s| s.remote_peer) { "the linked computer" } else { "this PC" };
            format!("{} isn't installed on {place}", kind.label())
        }
        Some(AgentAvailability::NeedsAuth) => format!("{}: sign in first", kind.label()),
        _ if selected => format!("{} · {caption}", kind.label()),
        _ if s.is_none() => format!("Open a {} tab", kind.label()),
        _ => format!("Switch this tab to {}", kind.label()),
    };
    r.tip(hover)
}

/// What the pill of `section` shows.
fn selector(section: Section, s: Option<&AppState>) -> Pill {
    let (kind, lead, text) = match section {
        Section::Workspace => {
            let cwd = s.map(|s| s.cwd.clone()).unwrap_or_default();
            (Kind::Neutral, Lead::Icon(Icon::Folder, 12.0), cwd)
        }
        Section::Model => (Kind::Model, Lead::Icon(Icon::Bolt, 11.0), s.map(model_label).unwrap_or_default()),
        Section::Mode => {
            let tone = Tone::of_mode(s.map_or("", |s| &s.current_mode));
            (Kind::Mode(tone), Lead::Dot, s.map(|s| s.current_mode_name().to_owned()).unwrap_or_default())
        }
        _ => {
            let levels = s.map(|s| options(Section::Effort, s)).unwrap_or_default();
            let on = levels.iter().position(|o| o.active).unwrap_or(0);
            let text = levels.get(on).map(|row| row.label.clone()).unwrap_or_default();
            (Kind::Neutral, Lead::Bars { n: levels.len(), on }, text)
        }
    };
    let path = section == Section::Workspace && !text.is_empty();
    let text = if text.is_empty() { "—".to_owned() } else { text };
    Pill { kind, lead, text, path }
}

/// A pill that opens its list under it.
fn chip(ui: &mut Ui, rect: Rect, section: Section, enabled: bool, hint: &str, v: &View<'_>, acts: &mut Vec<Act>) {
    let open = v.nav.open == Some(section);
    let r = interact(ui, rect, ("chip", section as u8), hint, enabled, Some(open));
    selector(section, v.state.as_deref()).paint(ui, v.t, rect, &r, enabled, open);
    if v.kb(section).is_some() && !open {
        focus_ring(ui, rect, v.t.surface.pill_radius(pill::HEIGHT), v.t);
    }
    let r = if enabled { r.tip(hint) } else { r.disabled_tip(hint) };
    if r.clicked() {
        acts.push(match section {
            Section::Workspace => Act::RunApp("/workspace".to_owned()),
            Section::Mode | Section::Effort => Act::Cycle(section, 1),
            _ => Act::Open(if open { None } else { Some(section) }),
        });
    }
}
