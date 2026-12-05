//! The inspector's card (Orbit mobile's `.steps-card`, `chat.rs` `step_checklist`): glass
//! (`--glass-grad`, 150°), 1 px border, radius 14, a 44 px header with a 24 px gradient badge,
//! the title, an optional progress bar, the meta and a chevron; click the header to collapse.
//! Plus the pieces several cards share: meters, empty texts, label/value rows.

use egui::{Color32, CornerRadius, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{Act, Row, Section, View};
use crate::ui::fx;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{Gradient, gradient_rect, gradient_rect_shape};
use crate::ui::style::Tokens;
use crate::ui::typography::{Ink, META, TEXT, TITLE};

/// Card corner radius (mobile `RADIUS_MD`).
pub const RADIUS: f32 = 14.0;
/// Header height.
const HEAD: f32 = 44.0;

/// A card's header.
pub struct Head<'a> {
    pub section: Section,
    pub icon: Icon,
    pub title: &'a str,
    pub meta: String,
    pub meta_ink: Ink,
    /// A progress bar between the title and the meta (Steps: done / total).
    pub progress: Option<f32>,
}

/// Draws one card; `body` fills it while it is open.
pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>, head: Head<'_>, body: impl FnOnce(&mut Ui, &mut Vec<Act>)) {
    let t = v.t;
    let open = v.open(head.section);
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin::same(1)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD), Sense::click());
        let resp = resp.on_hover_text(if open { "Collapse" } else { "Expand" });
        if resp.clicked() {
            acts.push(Act::Select(head.section, 0));
            acts.push(Act::Toggle(head.section));
        }
        if resp.hovered() {
            let r = CornerRadius { nw: RADIUS as u8, ne: RADIUS as u8, sw: if open { 0 } else { RADIUS as u8 }, se: if open { 0 } else { RADIUS as u8 } };
            ui.painter().rect_filled(rect, r, t.hover);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        header(ui, rect, &head, open, t);
        v.ring(ui, Row::Head(head.section), rect, RADIUS - 1.0);
        if open {
            egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 0, bottom: 12 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                body(ui, acts);
            });
        }
    });
    let rect = inner.response.rect;
    let glass = Gradient::new(150.0, &[(0.0, t.fx.glass_grad[0]), (1.0, t.fx.glass_grad[1])]);
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            gradient_rect_shape(ui.painter(), rect, RADIUS, &glass),
            Shape::rect_stroke(rect, RADIUS, Stroke::new(1.0, t.fx.border), StrokeKind::Inside),
        ]),
    );
}

fn header(ui: &Ui, rect: Rect, head: &Head<'_>, open: bool, t: &Tokens) {
    let p = ui.painter();
    let cy = rect.center().y;
    let mut x = rect.left() + 12.0;
    let badge = Rect::from_min_size(pos2(x, cy - 12.0), vec2(24.0, 24.0));
    gradient_rect(p, badge, 7.0, &t.fill_grad());
    paint_icon(p, head.icon, badge.center(), 13.0, t.ink(Ink::OnFill));
    x = badge.right() + 8.0;
    let title = TITLE.galley(ui, head.title, t.ink(Ink::Primary));
    p.galley(pos2(x, cy - title.size().y / 2.0), title.clone(), t.text);
    x += title.size().x + 12.0;
    let chev_x = rect.right() - 12.0 - 7.5;
    paint_icon(p, if open { Icon::ChevronDown } else { Icon::ChevronRight }, pos2(chev_x, cy), 15.0, t.ink(Ink::Muted));
    let meta = META.galley(ui, &head.meta, t.ink(head.meta_ink));
    let meta_x = chev_x - 7.5 - 8.0 - meta.size().x;
    p.galley(pos2(meta_x, cy - meta.size().y / 2.0), meta, t.text);
    if let Some(pct) = head.progress {
        let right = meta_x - 10.0;
        if right > x + 16.0 {
            meter(ui, Rect::from_min_max(pos2(x, cy - 3.0), pos2(right, cy + 3.0)), pct, Level::Normal, t, fx::Fx::at(0.0, fx::Effects::Fast));
        }
    }
}

/// How full a meter is, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Normal,
    Warn,
    Danger,
}

impl Level {
    /// Deck's thresholds: `warn` and `danger` as fractions.
    pub fn of(pct: f32, warn: f32, danger: f32) -> Self {
        if pct >= danger {
            Level::Danger
        } else if pct >= warn {
            Level::Warn
        } else {
            Level::Normal
        }
    }

    pub fn ink(self) -> Option<Ink> {
        match self {
            Level::Normal => None,
            Level::Warn => Some(Ink::Warning),
            Level::Danger => Some(Ink::Danger),
        }
    }
}

/// A 6 px pill meter (mobile `.steps-progress`): raised track, agent gradient fill (warning /
/// danger past Deck's thresholds; danger also breathes with `fx::glow_warn`).
pub fn meter(ui: &Ui, track: Rect, pct: f32, level: Level, t: &Tokens, clock: fx::Fx) {
    let p = ui.painter();
    let r = track.height() / 2.0;
    p.rect_filled(track, r, t.raised);
    if pct <= 0.0 {
        return;
    }
    let w = (track.width() * pct.clamp(0.0, 1.0)).max(track.height()).min(track.width());
    let fill = Rect::from_min_size(track.min, vec2(w, track.height()));
    let g = match level {
        Level::Normal => t.agent_grad(),
        Level::Warn => Gradient::even(90.0, &[t.warning, crate::ui::paint::mix(t.warning, 0.7, t.danger)]),
        Level::Danger => {
            fx::glow_warn(p, fill, r, t.danger, clock);
            Gradient::even(90.0, &[crate::ui::paint::mix(t.danger, 0.8, t.warning), t.danger])
        }
    };
    gradient_rect(p, fill, r, &g);
}

/// Deck's empty text for a card ("No active plan").
pub fn empty(ui: &mut Ui, text: &str, t: &Tokens) {
    let g = TEXT.galley_wrapped(ui, text, t.ink(Ink::Muted), ui.available_width());
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, t.muted);
}

/// A full-width row of `h` points; returns its rect and response.
pub fn row(ui: &mut Ui, h: f32, sense: Sense) -> (Rect, egui::Response) {
    ui.allocate_exact_size(vec2(ui.available_width(), h), sense)
}

/// A galley left-aligned at `x`, centred on `cy`.
pub fn put(p: &egui::Painter, g: std::sync::Arc<egui::Galley>, x: f32, cy: f32) {
    p.galley(pos2(x, cy - g.size().y / 2.0), g, Color32::PLACEHOLDER);
}

/// A galley right-aligned at `right`, centred on `cy`; returns its left edge.
pub fn put_right(p: &egui::Painter, g: std::sync::Arc<egui::Galley>, right: f32, cy: f32) -> f32 {
    let x = right - g.size().x;
    p.galley(pos2(x, cy - g.size().y / 2.0), g, Color32::PLACEHOLDER);
    x
}
