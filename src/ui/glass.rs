//! The docked panels' surface: Orbit mobile's drawer (`fx::drawer`, copied in `ui::fx`) painted
//! with mobile's own effect functions in the drawer's order: `--glass-strong-grad` glass, the
//! 1 px border, the 115° agent ribbons, the `::before` sheen and corner glow, and the 2 px
//! flowing edge on the side facing the body. Left out: the open shadow and frost (nothing
//! slides over content here) and the decor blobs (Orbit backdrop, see AGENTS.md).
//!
//! Motion follows the sky's clock (it only runs while an agent works): the ribbons sway and the
//! edge flows while busy; idle, nothing repaints. The right sidebar (`Edge::Left`) paints the
//! same layers and mirrors them.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use egui::{Rect, Shape, Ui, pos2};

use super::fx::{self, Corners, Fill, Fx, Glass};
use super::style::Tokens;

/// The side of a docked panel that faces the body (where its border and edge go).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edge {
    Left,
    Right,
    /// The body on one side and the window's margin on the other: rounded all round.
    Both,
}

#[derive(Clone)]
struct CachedPanel {
    key: u64,
    shapes: Arc<Vec<Shape>>,
}

/// Paints a docked panel's surface in `rect` (before its content). `clock` is the sky's clock
/// (advances only while busy); `busy` lets the ribbons sway and the edge flow.
pub fn panel(ui: &Ui, rect: Rect, t: &Tokens, edge: Edge, clock: f64, busy: bool) {
    panel_at(ui, rect, t, edge, clock, busy, "");
}

/// [`panel`] for a second panel with the same edge; `name` keeps their caches apart.
pub fn panel_at(ui: &Ui, rect: Rect, t: &Tokens, edge: Edge, clock: f64, busy: bool, name: &'static str) {
    let painter = ui.painter_at(rect);
    let mode = Fx::mode(ui.ctx());
    let fx = Fx::at(clock, mode);
    let ft = &t.fx;
    let shape = t.surface;
    let animating = busy && fx.full() && shape.glass_strength > 0.05;

    let cache_id = egui::Id::unique(("acrux-glass-panel", edge, name));
    // An area's first pass only measures: its shapes are blank and must not be kept.
    let cache_key = if !animating && ui.is_visible() && !ui.is_sizing_pass() {
        let mut h = DefaultHasher::new();
        (
            rect.min.x.to_bits(),
            rect.min.y.to_bits(),
            rect.max.x.to_bits(),
            rect.max.y.to_bits(),
            edge,
            mode as u8,
            busy,
            shape.card_radius.to_bits(),
            shape.border_width.to_bits(),
            shape.glass_strength.to_bits(),
            shape.paper_trim,
            ui.ctx().pixels_per_point().to_bits(),
        )
            .hash(&mut h);
        (
            ft.glass_strong_grad,
            ft.border,
            ft.border_strong,
            ft.agent,
            ft.fx.ribbon.map(f32::to_bits),
            ft.fx.sheen.map(|s| s.map(f32::to_bits)),
            ft.fx.black_hole,
        )
            .hash(&mut h);
        let key = h.finish();
        if let Some(hit) = ui.ctx().data(|d| d.get_temp::<CachedPanel>(cache_id))
            && hit.key == key
        {
            for s in hit.shapes.iter() {
                painter.add(s.clone());
            }
            return;
        }
        Some(key)
    } else {
        None
    };

    let start = painter.ctx().graphics(|g| g.get(painter.layer_id()).map_or(0, |l| l.next_idx().0));
    let stops = [(0.0, ft.glass_strong_grad[0]), (1.0, ft.glass_strong_grad[1])];
    let radius = shape.card_radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let left = if edge == Edge::Both { radius } else { 0.0 };
    let corners = Corners { ne: radius, se: radius, nw: left, sw: left };
    fx::glass(&painter, rect, corners, &Glass::new(Fill::Linear(150.0, &stops)), fx);
    let bw = shape.border_width;
    let border_col = if shape.paper_trim { ft.border_strong } else { ft.border };
    if edge == Edge::Both {
        painter.rect_stroke(rect, radius, egui::Stroke::new(bw, border_col), egui::StrokeKind::Inside);
    } else {
        paint_right_border(&painter, rect, radius, bw, border_col);
    }
    let pad = Rect::from_min_max(rect.min, pos2(rect.right() - bw, rect.bottom()));
    let inner_corners = corners.grow(-bw);
    let edge_top = pad.top() + radius;
    let edge_bottom = pad.bottom() - radius;
    if shape.glass_strength > 0.05 {
        fx::ribbons(&painter, pad, inner_corners, ft.agent, ft.fx.ribbon, busy, fx);
        fx::sheen(&painter, pad, inner_corners, ft.agent, &ft.fx, true);
        let line = Rect::from_min_max(pos2(pad.right() - 2.0, edge_top), pos2(pad.right(), edge_bottom));
        if line.is_positive() {
            fx::edge_v(&painter, line, ft.agent, 0.8, busy, fx);
        }
    } else if shape.paper_trim {
        // Dotfiles Laptop: subtle warm accent stripe along the inner edge when working.
        if busy {
            let line = Rect::from_min_max(pos2(pad.right() - 2.5, edge_top), pos2(pad.right(), edge_bottom));
            painter.rect_filled(line, 0.0, ft.agent[0]);
        }
    }
    if edge == Edge::Left {
        mirror(&painter, start, rect.center().x);
    }
    if let Some(key) = cache_key {
        let mut shapes = Vec::new();
        painter.ctx().graphics_mut(|g| {
            let list = g.entry(painter.layer_id());
            let end = list.next_idx().0;
            shapes.reserve(end.saturating_sub(start));
            for idx in start..end {
                list.mutate_shape(egui::layers::ShapeIdx(idx), |clipped| {
                    shapes.push(clipped.shape.clone());
                });
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(cache_id, CachedPanel { key, shapes: Arc::new(shapes) }));
    }
}

/// Flips every shape painted since `start` around the vertical line `x = cx`.
fn mirror(painter: &egui::Painter, start: usize, cx: f32) {
    let flip = |p: egui::Pos2| pos2(2.0 * cx - p.x, p.y);
    painter.ctx().graphics_mut(|g| {
        let list = g.entry(painter.layer_id());
        for idx in start..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(idx), |clipped| {
                let r = clipped.clip_rect;
                clipped.clip_rect = Rect::from_min_max(flip(pos2(r.right(), r.top())), flip(pos2(r.left(), r.bottom())));
                flip_shape(&mut clipped.shape, &flip);
            });
        }
    });
}

/// Paints only the body-facing right border (NE arc, right edge, SE arc) as one open path
/// instead of a 4-sided ring with three transparent edges (~8x fewer vertices per docked panel).
fn paint_right_border(painter: &egui::Painter, rect: Rect, radius: f32, bw: f32, color: egui::Color32) {
    if bw <= 0.0 || color.a() == 0 {
        return;
    }
    let inset = bw * 0.5;
    let r = (radius - inset).max(0.0);
    let right = rect.right() - inset;
    let top = rect.top() + inset;
    let bottom = rect.bottom() - inset;
    let mut pts = Vec::with_capacity(16);
    if r > 0.5 {
        let seg = ((r.sqrt() * 1.4).ceil() as usize).clamp(3, 8);
        let c_ne = pos2(right - r, top + r);
        for k in 0..=seg {
            let a = (270.0 + 90.0 * k as f32 / seg as f32).to_radians();
            pts.push(c_ne + egui::vec2(a.cos(), a.sin()) * r);
        }
        let c_se = pos2(right - r, bottom - r);
        for k in 0..=seg {
            let a = (90.0 * k as f32 / seg as f32).to_radians();
            pts.push(c_se + egui::vec2(a.cos(), a.sin()) * r);
        }
    } else {
        pts.push(pos2(right, top));
        pts.push(pos2(right, bottom));
    }
    painter.add(Shape::line(pts, egui::Stroke::new(bw, color)));
}

fn flip_shape(shape: &mut Shape, flip: &impl Fn(egui::Pos2) -> egui::Pos2) {
    match shape {
        Shape::Mesh(mesh) => {
            for v in &mut std::sync::Arc::make_mut(mesh).vertices {
                v.pos = flip(v.pos);
            }
        }
        Shape::Rect(r) => {
            let (a, b) = (flip(r.rect.min), flip(r.rect.max));
            r.rect = Rect::from_two_pos(a, b);
        }
        Shape::Path(p) => {
            for pt in &mut p.points {
                *pt = flip(*pt);
            }
        }
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|s| flip_shape(s, flip)),
        _ => {}
    }
}
