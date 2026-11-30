//! The docked panels' surface, ported from Orbit mobile's drawer (`agy-pocket/android-egui`
//! `fx::drawer`): `--glass-strong-grad` glass (150°), a 1 px border, three soft 115° agent
//! ribbons, the `--sheen` glows plus the drawer's corner glow, and the 2 px agent edge on the
//! side facing the body. Strengths per theme are mobile's `FxTheme` ([`PanelFx`] in the tokens).
//! Orbit's decor blobs and backdrop stay out: the panels are glass over Acrux's own sky.
//!
//! Motion follows the sky's clock (it only runs while an agent works): the ribbons sway
//! (`fx-sway`, 7 s alternate) and the edge flows (`fx-slide-v`, 2.4 s); idle, both rest.
//! The right sidebar is the mirror image (`Edge::Left`).

use egui::epaint::Vertex;
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Ui, pos2, vec2};

use super::paint::{Gradient, fade, gradient_rect, lerp};
use super::style::Tokens;

/// The side of a docked panel that faces the body (where its border and edge go).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

/// Per-theme effect strengths (Orbit mobile's `FxTheme`), faded with the other tokens.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PanelFx {
    /// `--ribbon-a/b/c`: the bands in agent-1, agent-3, agent-2.
    pub ribbon: [f32; 3],
    /// `--sheen`: glows in agent-1 (top) and agent-3 (bottom); 0 = none.
    pub sheen: [f32; 2],
    /// The drawer's corner glow: agent-1 (every theme but Black Hole), agent-2 (Black Hole).
    pub glow: [f32; 2],
}

impl PanelFx {
    pub fn lerp(&self, to: &Self, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Self {
            ribbon: [0, 1, 2].map(|i| l(self.ribbon[i], to.ribbon[i])),
            sheen: [0, 1].map(|i| l(self.sheen[i], to.sheen[i])),
            glow: [0, 1].map(|i| l(self.glow[i], to.glow[i])),
        }
    }
}

/// Paints a docked panel's surface in `rect` (before its content). `clock` is the sky's
/// clock (advances only while busy).
pub fn panel(ui: &Ui, rect: Rect, t: &Tokens, edge: Edge, clock: f64) {
    let p = ui.painter_at(rect);
    let mirror = edge == Edge::Left;
    // `--glass-strong-grad`: 150° from the first stop; mirrored, it runs from the top right.
    let angle = if mirror { 210.0 } else { 150.0 };
    gradient_rect(&p, rect, 0.0, &Gradient::even(angle, &[t.glass_side, t.glass_alt]));
    let border_x = if mirror { rect.left() } else { rect.right() - 1.0 };
    p.rect_filled(Rect::from_min_max(pos2(border_x, rect.top()), pos2(border_x + 1.0, rect.bottom())), 0.0, t.border);
    // The padding box (inside the border).
    let pad = if mirror {
        Rect::from_min_max(pos2(rect.left() + 1.0, rect.top()), rect.max)
    } else {
        Rect::from_min_max(rect.min, pos2(rect.right() - 1.0, rect.bottom()))
    };
    let agent = [t.ramp[1], t.ramp[2], t.ramp[3]];
    ribbons(&p, pad, agent, t.fx.ribbon, mirror, clock);
    sheen(&p, pad, agent, &t.fx, mirror);
    let edge_x = if mirror { pad.left() } else { pad.right() - 2.0 };
    edge_v(&p, Rect::from_min_max(pos2(edge_x, pad.top()), pos2(edge_x + 2.0, pad.bottom())), agent, 0.8, clock);
}

/// `ease-in-out` (CSS `cubic-bezier(.42, 0, .58, 1)`, close enough as smoothstep) of an
/// alternating `period` cycle at `time`.
fn sway(time: f64, period: f64) -> f32 {
    let u = (time / period).rem_euclid(2.0) as f32;
    let x = if u < 1.0 { u } else { 2.0 - u };
    x * x * (3.0 - 2.0 * x)
}

/// Three soft bands (agent-1 @ 20 %, agent-3 @ 54 %, agent-2 @ 84 % of a 220 %-wide strip,
/// ±14 %), sliding along the strip as they sway.
fn ribbons(p: &Painter, rect: Rect, agent: [Color32; 3], strength: [f32; 3], mirror: bool, clock: f64) {
    if strength.iter().all(|s| *s <= 0.0) {
        return;
    }
    let shift = sway(clock, 7.0) * 0.545_45;
    let w = rect.width() * 2.2;
    let left = if mirror { rect.right() - w + shift * w } else { rect.left() - shift * w };
    let canvas = Rect::from_min_size(pos2(left, rect.top()), vec2(w, rect.height()));
    let angle = if mirror { 245.0 } else { 115.0 };
    // The bands don't overlap, so each is its own three-stop gradient.
    for (c, col, s) in [(0.20, agent[0], strength[0]), (0.54, agent[2], strength[1]), (0.84, agent[1], strength[2])] {
        let g = Gradient::new(angle, &[(c - 0.14, Color32::TRANSPARENT), (c, fade(col, s)), (c + 0.14, Color32::TRANSPARENT)]);
        let shape = Shape::rect_filled(rect, 0.0, Color32::WHITE);
        super::paint::fill_gradient(p, shape, canvas, &g);
    }
}

/// CSS `radial-gradient(size.x% size.y% at at.x% at.y%, colour, transparent stop%)` over
/// `image`, as a fan (linear falloff is exact with vertex colours). Clipped by the painter.
fn radial(p: &Painter, image: Rect, size: egui::Vec2, at: egui::Vec2, colour: Color32, stop: f32) {
    if colour.a() == 0 {
        return;
    }
    let centre = image.min + vec2(at.x * image.width(), at.y * image.height());
    let radii = vec2(size.x * image.width(), size.y * image.height()) * stop;
    const N: u32 = 64;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex { pos: centre, uv: egui::epaint::WHITE_UV, color: colour });
    for i in 0..N {
        let a = i as f32 / N as f32 * std::f32::consts::TAU;
        let pos = centre + vec2(a.cos() * radii.x, a.sin() * radii.y);
        mesh.vertices.push(Vertex { pos, uv: egui::epaint::WHITE_UV, color: Color32::TRANSPARENT });
        mesh.indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % N]);
    }
    p.add(Shape::mesh(mesh));
}

/// `--sheen` (two glows on a 160 % × 100 % image) under the drawer's corner glow.
fn sheen(p: &Painter, rect: Rect, agent: [Color32; 3], fx: &PanelFx, mirror: bool) {
    // Mirrored panels flip every x position.
    let x = |v: f32| if mirror { 1.0 - v } else { v };
    let image = if mirror {
        Rect::from_min_max(pos2(rect.right() - rect.width() * 1.6, rect.top()), rect.max)
    } else {
        Rect::from_min_size(rect.min, vec2(rect.width() * 1.6, rect.height()))
    };
    radial(p, rect, vec2(0.90, 0.40), vec2(x(0.0), 0.0), fade(agent[0], fx.glow[0]), 0.80);
    radial(p, rect, vec2(0.85, 0.28), vec2(x(0.0), 0.0), fade(agent[1], fx.glow[1]), 0.72);
    radial(p, image, vec2(0.55, 1.2), vec2(x(0.88), 1.0), fade(agent[2], fx.sheen[1]), 0.70);
    radial(p, image, vec2(0.60, 1.2), vec2(x(0.12), 0.0), fade(agent[0], fx.sheen[0]), 0.70);
}

/// The 2 px edge: agent-1 → 2 → 3 → 2 → 1, one period per panel height, flowing down while busy.
fn edge_v(p: &Painter, strip: Rect, agent: [Color32; 3], opacity: f32, clock: f64) {
    let ramp = [agent[0], agent[1], agent[2], agent[1]].map(|c| c.gamma_multiply(opacity));
    let phase = (clock / 2.4).rem_euclid(1.0) as f32;
    let h = strip.height();
    let y = |pos: f32| strip.top() + pos * h;
    let mut mesh = Mesh::default();
    // Stops every quarter period, shifted by the phase; clip each segment to the strip.
    for k in -4i32..4 {
        let (p0, p1) = (k as f32 / 4.0 + phase, (k + 1) as f32 / 4.0 + phase);
        let (c0, c1) = (ramp[k.rem_euclid(4) as usize], ramp[(k + 1).rem_euclid(4) as usize]);
        let (a, b) = (p0.max(0.0), p1.min(1.0));
        if b <= a {
            continue;
        }
        let at = |pos: f32| lerp(c0, c1, (pos - p0) / (p1 - p0));
        let (top, bottom) = (at(a), at(b));
        let base = mesh.vertices.len() as u32;
        for (pos, color) in [(pos2(strip.left(), y(a)), top), (pos2(strip.right(), y(a)), top), (pos2(strip.right(), y(b)), bottom), (pos2(strip.left(), y(b)), bottom)] {
            mesh.vertices.push(Vertex { pos: Pos2::new(pos.x, pos.y), uv: egui::epaint::WHITE_UV, color });
        }
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    p.add(Shape::mesh(mesh));
}
