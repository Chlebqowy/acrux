//! The animated background ("sky") painted behind every panel.
//!
//! Pure function of its arguments (no timers, no randomness except hashed fixed seeds). Layers,
//! back to front: mesh gradient with drifting glows, nebula ribbons, parallax starfield (dust in
//! light themes), tilted orbits with bodies and a comet, the planet (aura, back rings and moons,
//! lit sphere with atmosphere, front rings and moons), shooting stars, vignette and grain.
//! Every colour derives from the palette; `World` only changes shapes and patterns.

use egui::epaint::Mesh;
use egui::{Color32, Painter, Pos2, Rect, Shape, TextureHandle, TextureOptions, pos2, vec2};
use std::f32::consts::{PI, TAU};

/// Which agent world is shown (each engine has its own planet style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum World {
    #[default]
    Agy,
    Claude,
    Codex,
    Local,
}

/// Colours for one engine in one theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyPalette {
    /// Dark theme (stars, glow) or light theme (pastel dust, soft shadows).
    pub dark: bool,
    /// Three-hue background mesh: left / centre / right hue.
    pub mesh: [Color32; 3],
    /// Hand-authored engine ramp, four close-hue stops (planet, rings, ribbons, glow).
    pub ramp: [Color32; 4],
    /// Star / dust colour.
    pub ink: Color32,
}

type V3 = [f32; 3];

fn v3(c: Color32) -> V3 {
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0]
}
fn mixv(a: V3, b: V3, t: f32) -> V3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn addv(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn q(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}
/// Normal alpha-blended colour.
fn col(v: V3, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(q(v[0]), q(v[1]), q(v[2]), q(a))
}
/// Additive colour (premultiplied with zero alpha): glows on dark backgrounds.
fn add(v: V3, a: f32) -> Color32 {
    Color32::from_rgba_premultiplied(q(v[0] * a), q(v[1] * a), q(v[2] * a), 0)
}
fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B1);
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x = x.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.0
}
fn rot(p: (f32, f32), a: f32) -> (f32, f32) {
    let (s, c) = a.sin_cos();
    (p.0 * c - p.1 * s, p.0 * s + p.1 * c)
}
fn polar(a: f32) -> egui::Vec2 {
    vec2(a.cos(), a.sin())
}

/// Light direction (upper left, towards the viewer).
const LIGHT: (f32, f32, f32) = (-0.62, -0.50, 0.60);
fn lambert(n: (f32, f32, f32)) -> f32 {
    let l = (LIGHT.0 * LIGHT.0 + LIGHT.1 * LIGHT.1 + LIGHT.2 * LIGHT.2).sqrt();
    (n.0 * LIGHT.0 + n.1 * LIGHT.1 + n.2 * LIGHT.2) / l
}
fn light2d() -> (f32, f32) {
    let l = (LIGHT.0 * LIGHT.0 + LIGHT.1 * LIGHT.1).sqrt();
    (LIGHT.0 / l, LIGHT.1 / l)
}

struct Ctx {
    dark: bool,
    ramp: [V3; 4],
    mesh: [V3; 3],
    ink: V3,
    clock: f32,
    busy: f32,
}

impl Ctx {
    /// Glow colour: additive on dark, alpha-blended on light.
    fn glow(&self, v: V3, a: f32) -> Color32 {
        if self.dark { add(v, a) } else { col(v, a * 0.9) }
    }
    /// Blend towards ink on dark themes only (keeps light-theme colours saturated).
    fn lite(&self, v: V3, t: f32) -> V3 {
        if self.dark { mixv(v, self.ink, t) } else { v }
    }
    fn ramp_at(&self, x: f32) -> V3 {
        let x = x.clamp(0.0, 1.0) * 3.0;
        let i = (x as usize).min(2);
        mixv(self.ramp[i], self.ramp[i + 1], x - i as f32)
    }
    /// Smooth ~4.4 s breathing, 0 when idle.
    fn breath(&self, phase: f32) -> f32 {
        self.busy * (self.clock * TAU / 4.4 + phase).sin()
    }
}

/// Paint the sky into `rect`.
///
/// * `stage`: the main content area (the stream); the planet sits in its upper right.
/// * `clock`: animation time in seconds. The caller only advances it while the agent works,
///   so an idle sky is a still frame.
/// * `busy`: 0.0 = idle, 1.0 = working (eased by the caller).
pub fn paint(painter: &Painter, rect: Rect, stage: Rect, pal: &SkyPalette, world: World, clock: f64, busy: f32) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    // Keep the clock small for f32 precision; 4400 is a multiple of the 4.4 s and 8 s periods.
    let clock = (clock % 4400.0) as f32;
    let cx = Ctx {
        dark: pal.dark,
        ramp: pal.ramp.map(v3),
        mesh: pal.mesh.map(v3),
        ink: v3(pal.ink),
        clock,
        busy: busy.clamp(0.0, 1.0),
    };
    let r = (0.19 * stage.width().min(stage.height())).clamp(70.0, 230.0);
    let c = pos2((stage.right() - 1.95 * r - 0.02 * stage.width()).max(rect.left() + r), stage.top() + 1.5 * r + 16.0);

    base(&painter, rect, &cx, c);
    ribbons(&painter, rect, &cx);
    stars(&painter, rect, &cx);
    let mut orbit = Mesh::default();
    let (mut back, mut body, mut front) = (Mesh::default(), Mesh::default(), Mesh::default());
    orbits(&mut orbit, &cx, c, r);
    scene(&mut back, &mut body, &mut front, &cx, world, c, r);
    for m in [orbit, back, body, front] {
        painter.add(Shape::mesh(m));
    }
    meteors(&painter, rect, &cx);
    finish(&painter, rect, &cx);
}

// ---------------------------------------------------------------- base mesh

fn base(painter: &Painter, rect: Rect, cx: &Ctx, planet: Pos2) {
    const NX: usize = 32;
    const NY: usize = 20;
    let (w, h) = (rect.width(), rect.height());
    let span = w.max(h);
    // (x, y, radius, ramp index, strength, phase)
    let glows: [(f32, f32, f32, usize, f32, f32); 6] = [
        ((planet.x - rect.left()) / w, (planet.y - rect.top()) / h, 0.42, 1, 0.36, 0.0),
        (0.12, 0.22, 0.40, 2, 0.26, 0.9),
        (0.5, 0.98, 0.50, 3, 0.24, 1.7),
        (0.92, 0.88, 0.34, 0, 0.18, 2.4),
        (0.2, 0.78, 0.30, 1, 0.14, 3.1),
        (0.55, 0.05, 0.30, 3, 0.12, 4.0),
    ];
    let mut gl = Vec::new();
    for (i, g) in glows.iter().enumerate() {
        let f = i as f32;
        let gx = g.0 + cx.busy * 0.05 * (cx.clock * 0.21 * (1.0 + 0.3 * f) + f * 2.1).sin();
        let gy = g.1 + cx.busy * 0.05 * (cx.clock * 0.17 * (1.0 + 0.2 * f) + f * 1.3).cos();
        let a = g.4 * (1.0 + 0.22 * cx.breath(g.5 * 0.15));
        gl.push((rect.left() + gx * w, rect.top() + gy * h, g.2 * span, cx.ramp[g.3], a));
    }
    let mut m = Mesh::default();
    for j in 0..=NY {
        for i in 0..=NX {
            let (u, v) = (i as f32 / NX as f32, j as f32 / NY as f32);
            let p = pos2(rect.left() + u * w, rect.top() + v * h);
            let t = smooth(0.0, 1.0, (u + 0.18 * (v - 0.5)).clamp(0.0, 1.0));
            let mut c = if t < 0.5 { mixv(cx.mesh[0], cx.mesh[1], t * 2.0) } else { mixv(cx.mesh[1], cx.mesh[2], t * 2.0 - 1.0) };
            for g in &gl {
                let d = ((p.x - g.0).powi(2) + (p.y - g.1).powi(2)).sqrt() / g.2;
                let k = (1.0 - d).max(0.0);
                let k = k * k * (3.0 - 2.0 * k) * g.4;
                c = if cx.dark { addv(c, scale(g.3, k)) } else { mixv(c, g.3, (k * 1.3).min(0.85)) };
            }
            m.colored_vertex(p, col(c, 1.0));
        }
    }
    for j in 0..NY as u32 {
        for i in 0..NX as u32 {
            let a = j * (NX as u32 + 1) + i;
            let b = a + NX as u32 + 1;
            m.add_triangle(a, a + 1, b);
            m.add_triangle(a + 1, b + 1, b);
        }
    }
    painter.add(Shape::mesh(m));
}

// ---------------------------------------------------------------- mesh helpers

/// Strip along `pts` (pos, half width, colour); both edges fade to transparent.
fn strip(m: &mut Mesh, pts: &[(Pos2, f32, Color32)]) {
    if pts.len() < 2 {
        return;
    }
    let base = m.vertices.len() as u32;
    for (i, &(p, hw, c)) in pts.iter().enumerate() {
        let a = pts[i.saturating_sub(1)].0;
        let b = pts[(i + 1).min(pts.len() - 1)].0;
        let d = (b - a).normalized();
        let n = vec2(-d.y, d.x) * hw;
        m.colored_vertex(p - n, Color32::TRANSPARENT);
        m.colored_vertex(p, c);
        m.colored_vertex(p + n, Color32::TRANSPARENT);
        if i > 0 {
            let k = base + 3 * (i as u32 - 1);
            for s in 0..2 {
                m.add_triangle(k + s, k + s + 1, k + 3 + s);
                m.add_triangle(k + s + 1, k + 4 + s, k + 3 + s);
            }
        }
    }
}

/// Small soft disc: centre colour fading to transparent at `r`.
fn soft_disc(m: &mut Mesh, c: Pos2, r: f32, centre: Color32, n: u32) {
    let base = m.vertices.len() as u32;
    m.colored_vertex(c, centre);
    for i in 0..n {
        m.colored_vertex(c + polar(i as f32 / n as f32 * TAU) * r, Color32::TRANSPARENT);
    }
    for i in 0..n {
        m.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % n);
    }
}

/// Rings of `n` vertices around `c` at `radii` fractions of `r`, colours from `f(ring, u, angle)`.
#[allow(clippy::too_many_arguments)]
fn annulus(m: &mut Mesh, c: Pos2, r: f32, radii: &[f32], a0: f32, a1: f32, ns: u32, f: &dyn Fn(usize, f32, f32) -> Color32) {
    let base = m.vertices.len() as u32;
    let cols = ns + 1;
    for (k, &rr) in radii.iter().enumerate() {
        for i in 0..cols {
            let u = i as f32 / ns as f32;
            let a = a0 + (a1 - a0) * u;
            m.colored_vertex(c + polar(a) * r * rr, f(k, u, a));
        }
    }
    for k in 0..radii.len() as u32 - 1 {
        for i in 0..ns {
            let a = base + k * cols + i;
            let b = a + cols;
            m.add_triangle(a, a + 1, b);
            m.add_triangle(a + 1, b + 1, b);
        }
    }
}

// ---------------------------------------------------------------- ribbons

type RibbonDef = (f32, f32, f32, f32, f32, f32, usize, f32);

fn ribbons(painter: &Painter, rect: Rect, cx: &Ctx) {
    const N: usize = 56;
    // (y0, slope, amplitude, waves, speed, half thickness, ramp, alpha)
    let defs: [RibbonDef; 3] = [
        (0.30, -0.22, 0.07, 1.3, 0.16, 0.085, 1, 0.20),
        (0.58, 0.18, 0.06, 1.9, -0.12, 0.07, 3, 0.18),
        (0.82, -0.10, 0.05, 1.1, 0.10, 0.10, 2, 0.15),
    ];
    let (w, h) = (rect.width(), rect.height());
    let prof = [(-1.0f32, 0.0f32), (-0.65, 0.35), (-0.3, 0.8), (0.0, 1.0), (0.3, 0.8), (0.65, 0.35), (1.0, 0.0)];
    let mut m = Mesh::default();
    for (i, d) in defs.iter().enumerate() {
        let f = i as f32;
        let alpha = d.7 * (1.0 + 0.15 * cx.breath(f));
        let base = m.vertices.len() as u32;
        for s in 0..=N {
            let u = s as f32 / N as f32;
            let ph = f * 2.1 + cx.clock * d.4;
            let y = d.0 + d.1 * (u - 0.5) + d.2 * (u * d.3 * TAU + ph).sin() + 0.02 * (u * 7.0 + ph * 1.7).sin();
            let th = d.5 * (0.75 + 0.25 * (u * 4.0 + f * 1.7 + cx.clock * 0.1).sin());
            let end = smooth(0.0, 0.08, u) * smooth(1.0, 0.92, u);
            for (off, a) in prof {
                m.colored_vertex(pos2(rect.left() + u * w, rect.top() + (y + off * th) * h), cx.glow(cx.ramp[d.6], alpha * a * a * end));
            }
        }
        for s in 0..N as u32 {
            for k in 0..6u32 {
                let a = base + s * 7 + k;
                m.add_triangle(a, a + 1, a + 7);
                m.add_triangle(a + 1, a + 8, a + 7);
            }
        }
    }
    painter.add(Shape::mesh(m));
}

// ---------------------------------------------------------------- stars

fn stars(painter: &Painter, rect: Rect, cx: &Ctx) {
    let (w, h) = (rect.width(), rect.height());
    let density = if cx.dark { 1.0 / 7500.0 } else { 1.0 / 14000.0 };
    let n = (w * h * density) as u32;
    let speeds = [1.5f32, 3.5, 7.0];
    let mut m = Mesh::default();
    for i in 0..n {
        let hx = hash(i * 5 + 1);
        let hy = hash(i * 5 + 2);
        let depth = (hash(i * 5 + 3) * 2.999) as usize;
        let hp = hash(i * 5 + 4);
        let hs = hash(i * 5 + 5);
        let p = pos2(rect.left() + (hx * w + cx.clock * speeds[depth]).rem_euclid(w), rect.top() + hy * h);
        let tw = 1.0 - 0.55 * cx.busy * (0.5 + 0.5 * (cx.clock * (1.0 + 2.2 * hs) + hp * TAU).sin());
        if cx.dark {
            let size = [0.7, 1.0, 1.5][depth] * (0.8 + 0.5 * hs);
            let a = [0.45, 0.7, 0.95][depth] * (0.6 + 0.4 * hp) * tw;
            let tint = mixv(cx.ink, cx.ramp[(hs * 4.0) as usize % 4], 0.25);
            soft_disc(&mut m, p, 0.9 + size, add(tint, a), 5);
            if depth == 2 && hs > 0.8 {
                // four-point flare
                let l = 7.0 + 8.0 * hp;
                let base = m.vertices.len() as u32;
                m.colored_vertex(p, add(tint, 0.9 * tw));
                for k in 0..8 {
                    let rr = if k % 2 == 0 { l } else { l * 0.14 };
                    m.colored_vertex(p + polar(k as f32 * PI / 4.0) * rr, Color32::TRANSPARENT);
                }
                for k in 0..8u32 {
                    m.add_triangle(base, base + 1 + k, base + 1 + (k + 1) % 8);
                }
            }
        } else {
            let size = 1.5 + 2.0 * hs * (depth as f32 + 1.0) / 3.0;
            soft_disc(&mut m, p, size, col(cx.ink, (0.10 + 0.14 * hp) * tw), 6);
        }
    }
    painter.add(Shape::mesh(m));
}

// ---------------------------------------------------------------- orbits

fn ell(c: Pos2, rx: f32, ry: f32, tilt: f32, a: f32) -> Pos2 {
    let p = rot((rx * a.cos(), ry * a.sin()), tilt);
    c + vec2(p.0, p.1)
}

fn orbits(m: &mut Mesh, cx: &Ctx, c: Pos2, r: f32) {
    // (rx, ry, tilt, speed, phase, comet) in units of the planet radius
    let defs = [(3.6, 1.05, -0.34, 0.11, 0.8, false), (5.9, 1.9, 0.22, 0.07, 3.6, true), (8.6, 3.0, -0.12, -0.045, 5.5, false)];
    let lc = if cx.dark { cx.lite(cx.ramp[0], 0.3) } else { cx.ink };
    let a0 = if cx.dark { 0.22 } else { 0.16 };
    let bodyc = mixv(cx.ink, cx.ramp[0], 0.2);
    for (rx, ry, tilt, sp, ph, comet) in defs {
        let (rx, ry) = (rx * r, ry * r);
        let ba = ph + cx.clock * sp;
        let pts: Vec<_> = (0..=140)
            .map(|k| {
                let a = k as f32 / 140.0 * TAU;
                let glow = 0.5 + 0.5 * (a - ba).cos();
                (ell(c, rx, ry, tilt, a), 1.3, col(lc, a0 * (0.35 + 0.65 * glow)))
            })
            .collect();
        strip(m, &pts);
        if comet {
            let trail: Vec<_> = (0..=44)
                .map(|k| {
                    let t = k as f32 / 44.0;
                    let a = ba - sp.signum() * t * 0.5;
                    (ell(c, rx, ry, tilt, a), 0.3 + 3.2 * (1.0 - t), cx.glow(mixv(cx.ink, cx.ramp[0], 0.5), 0.85 * (1.0 - t).powi(2) * cx.busy))
                })
                .collect();
            strip(m, &trail);
        }
        let bp = ell(c, rx, ry, tilt, ba);
        soft_disc(m, bp, 9.0, cx.glow(cx.ramp[0], 0.45), 14);
        soft_disc(m, bp, 3.2, col(bodyc, 0.95), 10);
    }
}

// ---------------------------------------------------------------- planet

struct Shade {
    rim: V3,
    rim_k: f32,
    shadow: V3,
    ambient: f32,
    warm: V3,
}

fn polar_indices(m: &mut Mesh, base: u32, rings: u32, n: u32) {
    for i in 0..n {
        m.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % n);
    }
    for k in 0..rings - 1 {
        let o = base + 1 + k * n;
        for i in 0..n {
            let (a, b) = (o + i, o + (i + 1) % n);
            m.add_triangle(a, a + n, b);
            m.add_triangle(b, a + n, b + n);
        }
    }
}

/// Lit sphere as a polar mesh with per-vertex shading. `f(lat, lon)` gives the surface colour.
#[allow(clippy::too_many_arguments)]
fn sphere(m: &mut Mesh, cx: &Ctx, c: Pos2, r: f32, tilt: f32, spin: f32, nr: u32, ns: u32, sh: &Shade, f: &dyn Fn(f32, f32) -> V3) {
    let shade = |rr: f32, a: f32| -> V3 {
        let (x, y) = (rr * a.cos(), rr * a.sin());
        let z = (1.0 - rr.min(1.0).powi(2)).sqrt();
        let lam = lambert((x, y, z));
        let (xt, yt) = rot((x, y), -tilt);
        let lat = (-yt).clamp(-1.0, 1.0).asin();
        let surf = f(lat, xt.atan2(z) + spin);
        let lit = smooth(-0.04, 0.62, lam);
        let day = scale(surf, (0.5 + 0.7 * lam.max(0.0)) * (0.72 + 0.28 * z));
        let night = if cx.dark { addv(scale(surf, sh.ambient), scale(sh.shadow, 0.10)) } else { mixv(scale(surf, 0.8), sh.shadow, 0.3) };
        let mut c = mixv(night, day, lit);
        let band = (1.0 - ((lam - 0.08) / 0.22).powi(2)).max(0.0);
        c = addv(c, scale(sh.warm, 0.14 * band));
        addv(c, scale(sh.rim, (1.0 - z).powi(4) * smooth(-0.2, 0.6, lam) * sh.rim_k))
    };
    let base = m.vertices.len() as u32;
    m.colored_vertex(c, col(shade(0.0, 0.0), 1.0));
    for k in 1..=nr {
        let rr = (k as f32 / nr as f32 * PI / 2.0).sin();
        for i in 0..ns {
            let a = i as f32 / ns as f32 * TAU;
            m.colored_vertex(c + polar(a) * rr * r, col(shade(rr, a), 1.0));
        }
    }
    // one-pixel anti-aliasing skirt
    for i in 0..ns {
        let a = i as f32 / ns as f32 * TAU;
        m.colored_vertex(c + polar(a) * (r + 1.3), col(shade(1.0, a), 0.0));
    }
    polar_indices(m, base, nr + 1, ns);
}

fn surface(cx: &Ctx, world: World, lat: f32, lon: f32) -> V3 {
    let t = 0.5 + lat / PI; // 0 south .. 1 north
    let detail = 1.0 + 0.07 * (lon * 9.0 + lat * 17.0).sin();
    let c = match world {
        World::Agy => {
            let band = 0.5 + 0.5 * (lat * 11.0 + 0.55 * (lon * 2.0 + lat * 4.0).sin()).sin();
            cx.ramp_at(0.55 * band + 0.45 * (1.0 - t))
        }
        World::Claude => {
            let band = 0.5 + 0.5 * (lat * 7.0 + 0.5 * (lon * 2.0 + lat * 3.0).sin()).sin();
            cx.ramp_at((1.0 - t) * 0.8 + 0.2 * band)
        }
        World::Codex => {
            let sw = 0.5 + 0.5 * (lat * 6.0 + 1.3 * (lon * 2.0 + lat * 3.0).sin() + 0.4 * (lon * 5.0 - lat * 2.0).sin()).sin();
            cx.ramp_at(0.15 + 0.7 * sw)
        }
        World::Local => {
            let n = 0.5 * (lon * 2.0 + 1.0).sin() + 0.35 * (lat * 5.0 + lon * 3.0).sin() + 0.25 * (lon * 5.0 - lat * 7.0).sin() + 0.15 * (lat * 11.0 + lon).sin();
            let land = smooth(0.28, 0.4, n);
            let sea = cx.ramp_at(0.7 + 0.3 * (0.5 + 0.5 * n));
            let ground = cx.ramp_at(0.28 + 0.1 * n);
            let c = mixv(sea, ground, land);
            mixv(c, cx.lite(cx.ramp[0], 0.45), smooth(1.15, 1.45, lat.abs()))
        }
    };
    scale(c, detail)
}

type Ring = (f32, f32, f32, f32, V3, f32); // tilt, e, r_in, r_out, colour, alpha

fn ring_half(m: &mut Mesh, c: Pos2, r: f32, ring: &Ring, front: bool) {
    let (tilt, e, rin, rout, colv, alpha) = *ring;
    let prof = [(rin - 0.025, 0.0), (rin + 0.01, 1.0), (rout - 0.01, 1.0), (rout + 0.025, 0.0)];
    let l2 = light2d();
    let n = 56u32;
    let base = m.vertices.len() as u32;
    let start = if front { 0.0 } else { PI };
    for s in 0..=n {
        let phi = start + s as f32 / n as f32 * PI;
        let (cp, sp) = (phi.cos(), phi.sin());
        let lit = 0.6 + 0.4 * (cp * l2.0 + sp * e * l2.1).clamp(-1.0, 1.0);
        for (rr, a) in prof {
            let p = rot((r * rr * cp, r * rr * e * sp), tilt);
            // edges of the arc fade so the join with the other half is seamless
            m.colored_vertex(c + vec2(p.0, p.1), col(scale(colv, lit), alpha * a));
        }
    }
    for s in 0..n {
        for k in 0..3u32 {
            let a = base + s * 4 + k;
            m.add_triangle(a, a + 1, a + 4);
            m.add_triangle(a + 1, a + 5, a + 4);
        }
    }
}

struct Moon {
    rx: f32,
    ry: f32,
    tilt: f32,
    speed: f32,
    phase: f32,
    size: f32,
    tint: f32,
}

fn orbit_half(m: &mut Mesh, cx: &Ctx, c: Pos2, mo: &Moon, r: f32, front: bool) {
    let start = if front { 0.0 } else { PI };
    let pts: Vec<_> = (0..=48)
        .map(|k| {
            let a = start + k as f32 / 48.0 * PI;
            (ell(c, mo.rx * r, mo.ry * r, mo.tilt, a), 1.1, col(if cx.dark { cx.ramp[0] } else { cx.ink }, 0.15 * smooth(0.0, 0.12, k as f32 / 48.0) * smooth(1.0, 0.88, k as f32 / 48.0)))
        })
        .collect();
    strip(m, &pts);
}

fn scene(back: &mut Mesh, body: &mut Mesh, front: &mut Mesh, cx: &Ctx, world: World, c: Pos2, r: f32) {
    let (spin_rate, tilt, atmo_ext, aura_r, aura_a) = match world {
        World::Agy => (0.22, -0.30, 0.26, 3.4, 0.26),
        World::Claude => (0.14, 0.22, 0.38, 4.4, 0.36),
        World::Codex => (0.18, -0.38, 0.28, 3.4, 0.28),
        World::Local => (0.12, 0.26, 0.30, 3.4, 0.26),
    };
    let rings: Vec<Ring> = match world {
        World::Agy => vec![
            (-0.32, 0.26, 1.45, 1.78, cx.lite(cx.ramp[0], 0.25), 0.55),
            (-0.32, 0.26, 1.84, 2.05, cx.ramp[1], 0.38),
            (-0.32, 0.26, 2.10, 2.38, mixv(cx.ramp[2], cx.ramp[3], 0.3), 0.5),
        ],
        World::Claude => vec![
            (0.30, 0.30, 1.55, 1.62, cx.lite(cx.ramp[0], 0.3), 0.8),
            (0.30, 0.30, 1.80, 1.87, cx.ramp[1], 0.65),
        ],
        World::Codex => vec![
            (-0.50, 0.28, 1.50, 1.88, cx.lite(cx.ramp[0], 0.2), 0.6),
            (0.48, 0.30, 1.72, 2.02, cx.ramp[2], 0.55),
        ],
        World::Local => vec![(0.18, 0.22, 1.55, 1.70, cx.lite(cx.ramp[0], 0.12), 0.9)],
    };
    let moons: Vec<Moon> = match world {
        World::Agy => vec![
            Moon { rx: 2.9, ry: 0.62, tilt: -0.30, speed: 0.30, phase: 0.6, size: 0.14, tint: 0.2 },
            Moon { rx: 2.5, ry: 0.9, tilt: 0.5, speed: -0.2, phase: 3.9, size: 0.08, tint: 0.7 },
        ],
        World::Claude => vec![Moon { rx: 2.7, ry: 0.7, tilt: 0.3, speed: 0.26, phase: 1.2, size: 0.13, tint: 0.5 }],
        World::Codex => vec![
            Moon { rx: 2.8, ry: 0.8, tilt: -0.45, speed: 0.28, phase: 2.0, size: 0.13, tint: 0.3 },
            Moon { rx: 2.3, ry: 0.55, tilt: 0.45, speed: -0.34, phase: 5.0, size: 0.075, tint: 0.8 },
        ],
        World::Local => vec![Moon { rx: 2.7, ry: 0.75, tilt: 0.22, speed: 0.24, phase: 3.2, size: 0.12, tint: 0.4 }],
    };
    let breath = 1.0 + 0.25 * cx.breath(0.0);

    // aura and (light theme) soft drop shadow
    {
        let k = aura_a * breath;
        let aura = |t: f32| cx.glow(cx.ramp[1], k * (1.0 - t).powi(2) * 0.9);
        let base = back.vertices.len() as u32;
        let (rings_n, ns) = (8u32, 48u32);
        back.colored_vertex(c, aura(0.0));
        for kk in 1..=rings_n {
            let t = kk as f32 / rings_n as f32;
            for i in 0..ns {
                back.colored_vertex(c + polar(i as f32 / ns as f32 * TAU) * r * aura_r * t, aura(t));
            }
        }
        polar_indices(back, base, rings_n, ns);
        if !cx.dark {
            soft_disc(back, c + vec2(0.14, 0.2) * r, 1.45 * r, col(mixv(cx.ink, cx.mesh[2], 0.3), 0.22), 40);
        }
    }

    let moon_pos = |mo: &Moon| -> (Pos2, f32, bool) {
        let a = mo.phase + cx.clock * mo.speed;
        (ell(c, mo.rx * r, mo.ry * r, mo.tilt, a), 1.0 + 0.18 * a.sin(), a.sin().rem_euclid(1.0) >= 0.0 && a.sin() > 0.0)
    };
    for mo in &moons {
        orbit_half(back, cx, c, mo, r, false);
        orbit_half(front, cx, c, mo, r, true);
    }
    for ring in &rings {
        ring_half(back, c, r, ring, false);
        ring_half(front, c, r, ring, true);
    }
    let moon_shade = Shade { rim: cx.ramp[0], rim_k: 0.25, shadow: if cx.dark { cx.mesh[2] } else { scale(cx.ramp[3], 0.45) }, ambient: 0.12, warm: cx.ramp[1] };
    for mo in &moons {
        let (p, s, is_front) = moon_pos(mo);
        let tint = cx.ramp_at(mo.tint);
        let surf = |lat: f32, lon: f32| scale(mixv(tint, cx.ink, 0.25), 0.85 + 0.15 * (lat * 8.0 + lon * 6.0).sin());
        sphere(if is_front { front } else { back }, cx, p, mo.size * r * s, 0.0, mo.phase + cx.clock * 0.2, 7, 22, &moon_shade, &surf);
    }

    // planet
    let shadow = if cx.dark { cx.mesh[2] } else { scale(cx.ramp[3], 0.45) };
    let shade = Shade { rim: cx.lite(cx.ramp[0], 0.3), rim_k: if cx.dark { 0.5 } else { 0.12 }, shadow, ambient: 0.14, warm: cx.ramp[1] };
    let surf = |lat: f32, lon: f32| surface(cx, world, lat, lon);
    sphere(body, cx, c, r, tilt, cx.clock * spin_rate, 36, 84, &shade, &surf);

    // atmosphere glow around the limb, brighter on the lit side
    let atmo_c = mixv(cx.ramp[0], cx.ramp[2], 0.35);
    let l2 = light2d();
    let radii = [0.97, 1.0, 1.0 + atmo_ext * 0.25, 1.0 + atmo_ext * 0.55, 1.0 + atmo_ext];
    annulus(body, c, r, &radii, 0.0, TAU, 84, &|k, _, a| {
        let t = k as f32 / 4.0;
        let side = 0.25 + 0.75 * smooth(-0.7, 0.9, a.cos() * l2.0 + a.sin() * l2.1);
        let edge = if k == 0 { 0.5 } else { 1.0 };
        cx.glow(atmo_c, 0.8 * (1.0 - t).powi(2) * side * breath * edge)
    });

    if world == World::Local {
        // polar aurora curtain above the north pole
        let top = -PI / 2.0 + tilt;
        let radii = [0.96, 1.02, 1.10, 1.20, 1.34];
        let ac = mixv(cx.ramp[0], cx.ramp[1], 0.3);
        annulus(body, c, r, &radii, top - 1.1, top + 1.1, 72, &|k, u, a| {
            let curtain = 0.75 + 0.25 * (a * 5.0 + cx.clock * 0.7).sin();
            let rad = [0.0, 1.0, 0.8, 0.4, 0.0][k];
            let amp = 0.55 + 0.25 * cx.busy + 0.12 * cx.breath(0.5);
            cx.glow(ac, 1.1 * amp * curtain * rad * smooth(0.0, 0.2, u) * smooth(1.0, 0.8, u))
        });
    }
}

// ---------------------------------------------------------------- meteors, finish

fn meteors(painter: &Painter, rect: Rect, cx: &Ctx) {
    if cx.busy < 0.01 {
        return;
    }
    let slot = (cx.clock / 8.0).floor();
    let hs = slot as u32;
    let t = (cx.clock - slot * 8.0 - (2.0 + 3.0 * hash(hs * 7 + 1))) / 1.2;
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let (w, h) = (rect.width(), rect.height());
    let start = pos2(rect.left() + (0.45 + 0.5 * hash(hs * 7 + 2)) * w, rect.top() + (0.04 + 0.2 * hash(hs * 7 + 3)) * h);
    let dir = vec2(-0.86, 0.5).normalized();
    let head = start + dir * 0.38 * w * t;
    let fade = (t * PI).sin() * cx.busy;
    let tc = mixv(cx.ink, cx.ramp[0], 0.35);
    let pts: Vec<_> = (0..=16)
        .map(|k| {
            let u = k as f32 / 16.0;
            (head - dir * 170.0 * u, 0.3 + 2.6 * (1.0 - u), cx.glow(tc, 0.95 * (1.0 - u).powi(2) * fade))
        })
        .collect();
    let mut m = Mesh::default();
    strip(&mut m, &pts);
    soft_disc(&mut m, head, 7.0, cx.glow(tc, 0.8 * fade), 12);
    painter.add(Shape::mesh(m));
}

fn grain_texture(ctx: &egui::Context) -> TextureHandle {
    #[allow(deprecated)]
    let id = egui::Id::new("acrux_sky_grain_texture");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let px: Vec<Color32> = (0..128 * 128u32).map(|i| Color32::from_white_alpha((hash(i + 99) * 20.0) as u8)).collect();
    let img = egui::ColorImage { size: [128, 128], source_size: vec2(128.0, 128.0), pixels: px };
    let t = ctx.load_texture("acrux_sky_grain", img, TextureOptions::NEAREST_REPEAT);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

fn finish(painter: &Painter, rect: Rect, cx: &Ctx) {
    if cx.dark {
        const NX: u32 = 16;
        const NY: u32 = 10;
        let mut m = Mesh::default();
        for j in 0..=NY {
            for i in 0..=NX {
                let (u, v) = (i as f32 / NX as f32 * 2.0 - 1.0, j as f32 / NY as f32 * 2.0 - 1.0);
                let d = (u * u + v * v).sqrt() / 1.414;
                let a = 0.55 * smooth(0.45, 1.0, d).powf(1.3);
                m.colored_vertex(pos2(rect.left() + (u + 1.0) * 0.5 * rect.width(), rect.top() + (v + 1.0) * 0.5 * rect.height()), col([0.0, 0.0, 0.02], a));
            }
        }
        for j in 0..NY {
            for i in 0..NX {
                let a = j * (NX + 1) + i;
                m.add_triangle(a, a + 1, a + NX + 1);
                m.add_triangle(a + 1, a + NX + 2, a + NX + 1);
            }
        }
        painter.add(Shape::mesh(m));
    }
    let tex = grain_texture(painter.ctx());
    let mut m = Mesh::with_texture(tex.id());
    let tint = if cx.dark { Color32::WHITE } else { Color32::from_rgb(40, 40, 70) };
    m.add_rect_with_uv(rect, Rect::from_min_size(Pos2::ZERO, vec2(rect.width() / 128.0, rect.height() / 128.0)), tint);
    painter.add(Shape::mesh(m));
}

/// Demo palettes used until the theme module provides real ones (and by screenshots).
pub fn demo_palette(world: World, dark: bool) -> SkyPalette {
    let h = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    let (mesh_d, mesh_l, ramp) = match world {
        World::Agy => ([0x0c1a3e, 0x07303f, 0x221358], [0xddf1fb, 0xe6e7ff, 0xf1e3fb], [0x7fe3ff, 0x36bdd8, 0x3f8cff, 0x6b6bff]),
        World::Claude => ([0x2c0f33, 0x3d1024, 0x1d1346], [0xffeedd, 0xffe3ea, 0xf1e4fb], [0xffd08a, 0xf0a35e, 0xef7a6b, 0xe0609a]),
        World::Codex => ([0x261044, 0x3e0f35, 0x1b1036], [0xf1e3ff, 0xffe3f2, 0xffe6e8], [0xf0b3ff, 0xc084fc, 0xe879c9, 0xff8fb1]),
        World::Local => ([0x062c2a, 0x08263f, 0x10204a], [0xdcf6ec, 0xdef0fb, 0xe8e9ff], [0xa7f3d0, 0x34d399, 0x22c1c3, 0x3aa0d8]),
    };
    let mesh = if dark { mesh_d } else { mesh_l };
    SkyPalette {
        dark,
        mesh: mesh.map(h),
        ramp: ramp.map(h),
        ink: if dark { Color32::from_rgb(0xf4, 0xf7, 0xff) } else { Color32::from_rgb(0x4a, 0x4f, 0x7a) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(f: impl FnMut(&egui::Context)) {
        let mut out = egui::Context::default().run_pass(egui::RawInput::default(), f);
        out.textures_delta.clear();
    }

    #[test]
    fn deterministic_and_safe() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(720.0, 480.0));
        for world in [World::Agy, World::Claude, World::Codex, World::Local] {
            for dark in [true, false] {
                let pal = demo_palette(world, dark);
                run(|ctx| {
                    let p = ctx.layer_painter(egui::LayerId::background());
                    paint(&p, rect, rect, &pal, world, 7.5, 1.0);
                    paint(&p, rect, rect, &pal, world, 0.0, 0.0);
                });
            }
        }
    }

    #[test]
    #[ignore]
    fn frame_time() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1000.0));
        let pal = demo_palette(World::Claude, true);
        run(|ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            let t = std::time::Instant::now();
            for i in 0..100 {
                paint(&p, rect, rect, &pal, World::Claude, i as f64 * 0.016, 1.0);
            }
            eprintln!("paint avg: {:?}", t.elapsed() / 100);
        });
    }
}
