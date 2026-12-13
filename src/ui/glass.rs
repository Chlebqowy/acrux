//! The docked panels' surface: Orbit mobile's drawer (`fx::drawer`, copied in `ui::fx`) painted
//! with mobile's own effect functions in the drawer's order: `--glass-strong-grad` glass, the
//! 1 px border, the 115° agent ribbons, the `::before` sheen and corner glow, and the 2 px
//! flowing edge on the side facing the body. Left out: the open shadow and frost (nothing
//! slides over content here) and the decor blobs (Orbit backdrop, see AGENTS.md).
//!
//! Motion follows the sky's clock (it only runs while an agent works): the ribbons sway and the
//! edge flows while busy; idle, nothing repaints. The right sidebar (`Edge::Left`) paints the
//! same layers and mirrors them.

use egui::{Rect, Shape, Ui, pos2};

use super::fx::{self, Corners, Fill, Fx, Glass};
use super::style::Tokens;

/// The side of a docked panel that faces the body (where its border and edge go).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

/// Paints a docked panel's surface in `rect` (before its content). `clock` is the sky's clock
/// (advances only while busy); `busy` lets the ribbons sway and the edge flow.
pub fn panel(ui: &Ui, rect: Rect, t: &Tokens, edge: Edge, clock: f64, busy: bool) {
    let painter = ui.painter_at(rect);
    let start = painter.ctx().graphics(|g| g.get(painter.layer_id()).map_or(0, |l| l.next_idx().0));
    let fx = Fx::at(clock, Fx::mode(ui.ctx()));
    let ft = &t.fx;
    let shape = t.surface;
    let stops = [(0.0, ft.glass_strong_grad[0]), (1.0, ft.glass_strong_grad[1])];
    let radius = shape.card_radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let corners = Corners { ne: radius, se: radius, nw: 0.0, sw: 0.0 };
    fx::glass(&painter, rect, corners, &Glass::new(Fill::Linear(150.0, &stops)), fx);
    let bw = shape.border_width;
    let border_col = if shape.paper_trim { ft.border_strong } else { ft.border };
    fx::ring(&painter, rect.shrink(bw * 0.5), corners.grow(-bw * 0.5), bw, |point| {
        if point.x > rect.right() - radius.max(bw) { border_col } else { egui::Color32::TRANSPARENT }
    });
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
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|s| flip_shape(s, flip)),
        _ => {}
    }
}
