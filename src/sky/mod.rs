//! The animated background ("sky") painted behind every panel.
//!
//! Pure function of its arguments (no timers, no randomness except hashed fixed seeds). Layers,
//! back to front: mesh gradient with drifting glows, nebula ribbons, parallax starfield (dust in
//! light themes), shooting stars, vignette and grain. No planets or orbiting bodies: the sky is
//! open space. Every colour derives from the palette.
//!
//! When `eframe` provides a `wgpu` [`eframe::egui_wgpu::RenderState`], [`gpu`] evaluates the
//! continuous layers (mesh, glows, ribbons, vignette, grain) and the 96x64 frost backdrop in a
//! WGSL fragment shader, overlaying only the crisp stars and shooting stars as egui meshes.
//! Headless tests without `wgpu` fall back to the CPU meshes here.

pub mod gpu;

use std::sync::Arc;

use egui::epaint::Mesh;
use egui::{Color32, Painter, Pos2, Rect, Shape, TextureHandle, TextureOptions, pos2, vec2};
use std::f32::consts::{PI, TAU};

/// Which agent world is shown (each engine has its own sky colours).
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
    /// Hand-authored engine ramp, four close-hue stops (ribbons, glow, stars).
    pub ramp: [Color32; 4],
    /// Star / dust colour.
    pub ink: Color32,
    /// Strength of the glows and ribbons (Orbit's `--glow-*`): 1 = Orbit, 0 = Black Hole.
    pub nebula: f32,
    /// Strength of the stars, dust, vignette and grain: 1, except mid-fade (see [`Self::lerp`]).
    pub detail: f32,
}

impl SkyPalette {
    /// `self` faded towards `to` by `t` (0..1). Across a dark/light switch the glows and the
    /// detail fade out to the midpoint, where their style swaps, and back in, so nothing pops.
    pub fn lerp(&self, to: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let (dark, nebula, detail) = if self.dark == to.dark {
            (to.dark, mix(self.nebula, to.nebula), mix(self.detail, to.detail))
        } else if t < 0.5 {
            let k = 1.0 - 2.0 * t;
            (self.dark, self.nebula * k, self.detail * k)
        } else {
            let k = 2.0 * t - 1.0;
            (to.dark, to.nebula * k, to.detail * k)
        };
        SkyPalette {
            dark,
            mesh: mix_colors(&self.mesh, &to.mesh, t),
            ramp: mix_colors(&self.ramp, &to.ramp, t),
            ink: self.ink.lerp_to_gamma(to.ink, t),
            nebula,
            detail,
        }
    }
}

/// Each colour of `a` faded towards the same one of `b` by `t` (0..1).
pub fn mix_colors<const N: usize>(a: &[Color32; N], b: &[Color32; N], t: f32) -> [Color32; N] {
    std::array::from_fn(|i| a[i].lerp_to_gamma(b[i], t))
}

pub(super) type V3 = [f32; 3];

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
fn polar(a: f32) -> egui::Vec2 {
    vec2(a.cos(), a.sin())
}

// Precomputed unit-circle directions for stars so we skip trig calls per star vertex.
const UNIT_5: [(f32, f32); 5] = [
    (1.0, 0.0),
    (0.309_017, 0.951_056_5),
    (-0.809_017, 0.587_785_24),
    (-0.809_017, -0.587_785_24),
    (0.309_017, -0.951_056_5),
];
const UNIT_6: [(f32, f32); 6] = [
    (1.0, 0.0),
    (0.5, 0.866_025_4),
    (-0.5, 0.866_025_4),
    (-1.0, 0.0),
    (-0.5, -0.866_025_4),
    (0.5, -0.866_025_4),
];
const INV_SQRT_2: f32 = std::f32::consts::FRAC_1_SQRT_2;
const UNIT_8: [(f32, f32); 8] = [
    (1.0, 0.0),
    (INV_SQRT_2, INV_SQRT_2),
    (0.0, 1.0),
    (-INV_SQRT_2, INV_SQRT_2),
    (-1.0, 0.0),
    (-INV_SQRT_2, -INV_SQRT_2),
    (0.0, -1.0),
    (INV_SQRT_2, -INV_SQRT_2),
];

pub(super) struct Ctx {
    pub(super) dark: bool,
    pub(super) ramp: [V3; 4],
    pub(super) mesh: [V3; 3],
    pub(super) ink: V3,
    pub(super) nebula: f32,
    pub(super) detail: f32,
    pub(super) clock: f32,
    pub(super) busy: f32,
}

impl Ctx {
    /// Glow colour: additive on dark, alpha-blended on light.
    fn glow(&self, v: V3, a: f32) -> Color32 {
        if self.dark { add(v, a) } else { col(v, a * 0.9) }
    }
    /// Smooth ~4.4 s breathing, 0 when idle.
    fn breath(&self, phase: f32) -> f32 {
        self.busy * (self.clock * TAU / 4.4 + phase).sin()
    }
}

#[derive(Clone, Copy, PartialEq)]
struct SkyCacheKey {
    rect: Rect,
    stage: Rect,
    pal: SkyPalette,
    clock: u32,
    busy: u32,
}

#[derive(Clone, Copy, PartialEq)]
struct StarCacheKey {
    rect: Rect,
    pal: SkyPalette,
    clock: u32,
    busy: u32,
    apply_vignette: bool,
}

#[derive(Clone)]
struct CachedCpuSky {
    key: SkyCacheKey,
    base: Arc<Mesh>,
    ribbons: Option<Arc<Mesh>>,
    vignette: Option<Arc<Mesh>>,
}

#[derive(Clone)]
struct CachedStars {
    key: StarCacheKey,
    mesh: Arc<Mesh>,
}

/// Paint the sky into `rect`.
///
/// * `stage`: the main content area (the stream); the main glow sits in its upper right.
/// * `clock`: animation time in seconds. The caller only advances it while the agent works,
///   so an idle sky is a still frame.
/// * `busy`: 0.0 = idle, 1.0 = working (eased by the caller).
pub fn paint(painter: &Painter, rect: Rect, stage: Rect, pal: &SkyPalette, clock: f64, busy: f32) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let cx = context(pal, clock, busy);
    let key = SkyCacheKey { rect, stage, pal: *pal, clock: cx.clock.to_bits(), busy: cx.busy.to_bits() };
    let id = egui::Id::unique("acrux-sky-cpu-cache");
    let cached = painter
        .ctx()
        .data(|d| d.get_temp::<CachedCpuSky>(id))
        .filter(|c| c.key == key)
        .unwrap_or_else(|| {
            let c = focus(rect, stage);
            let built = CachedCpuSky {
                key,
                base: Arc::new(build_base(rect, &cx, c)),
                ribbons: build_ribbons(rect, &cx).map(Arc::new),
                vignette: build_vignette(rect, &cx).map(Arc::new),
            };
            painter.ctx().data_mut(|d| d.insert_temp(id, built.clone()));
            built
        });

    painter.add(Shape::Mesh(cached.base));
    if let Some(r) = cached.ribbons {
        painter.add(Shape::Mesh(r));
    }
    stars(&painter, rect, pal, &cx, false);
    meteors(&painter, rect, &cx);
    if let Some(v) = cached.vignette {
        painter.add(Shape::Mesh(v));
    }
    paint_grain(&painter, rect, &cx);
}

/// Paint only the stars and shooting stars (used on top of the GPU shader pass, which already
/// rendered base + glows + ribbons + vignette + grain).
pub(super) fn paint_stars_and_meteors(
    painter: &Painter,
    rect: Rect,
    pal: &SkyPalette,
    clock: f64,
    busy: f32,
) {
    let cx = context(pal, clock, busy);
    stars(painter, rect, pal, &cx, true);
    meteors(painter, rect, &cx);
}

pub(super) fn context(pal: &SkyPalette, clock: f64, busy: f32) -> Ctx {
    Ctx {
        dark: pal.dark,
        ramp: pal.ramp.map(v3),
        mesh: pal.mesh.map(v3),
        ink: v3(pal.ink),
        nebula: pal.nebula.clamp(0.0, 1.5),
        detail: pal.detail.clamp(0.0, 1.0),
        // Keep the clock small for f32 precision; 4400 is a multiple of the 4.4 s and 8 s periods.
        clock: (clock % 4400.0) as f32,
        busy: busy.clamp(0.0, 1.0),
    }
}

/// Where the main glow sits: the upper right of the `stage`.
pub(super) fn focus(rect: Rect, stage: Rect) -> Pos2 {
    let r = (0.19 * stage.width().min(stage.height())).clamp(70.0, 230.0);
    pos2(
        (stage.right() - 1.95 * r - 0.02 * stage.width()).max(rect.left() + r),
        stage.top() + 1.5 * r + 16.0,
    )
}

// ---------------------------------------------------------------- base mesh

/// The soft background: the three-hue mesh and its six glows over one window.
pub(super) struct Base {
    rect: Rect,
    /// Centre, radius, colour, strength.
    pub(super) glows: [(Pos2, f32, V3, f32); 6],
}

impl Base {
    pub(super) fn new(rect: Rect, cx: &Ctx, focus: Pos2) -> Self {
        let (w, h) = (rect.width(), rect.height());
        let span = w.max(h);
        // (x, y, radius, ramp index, strength, phase)
        let glows: [(f32, f32, f32, usize, f32, f32); 6] = [
            ((focus.x - rect.left()) / w, (focus.y - rect.top()) / h, 0.42, 1, 0.36, 0.0),
            (0.12, 0.22, 0.40, 2, 0.26, 0.9),
            (0.5, 0.98, 0.50, 3, 0.24, 1.7),
            (0.92, 0.88, 0.34, 0, 0.18, 2.4),
            (0.2, 0.78, 0.30, 1, 0.14, 3.1),
            (0.55, 0.05, 0.30, 3, 0.12, 4.0),
        ];
        let glows = std::array::from_fn(|i| {
            let g = glows[i];
            let f = i as f32;
            let gx = g.0 + cx.busy * 0.05 * (cx.clock * 0.21 * (1.0 + 0.3 * f) + f * 2.1).sin();
            let gy = g.1 + cx.busy * 0.05 * (cx.clock * 0.17 * (1.0 + 0.2 * f) + f * 1.3).cos();
            let a = g.4 * cx.nebula * (1.0 + 0.22 * cx.breath(g.5 * 0.15));
            (pos2(rect.left() + gx * w, rect.top() + gy * h), g.2 * span, cx.ramp[g.3], a)
        });
        Self { rect, glows }
    }

    /// The colour at `(u, v)` (0..1 across the window).
    fn at(&self, cx: &Ctx, u: f32, v: f32) -> V3 {
        let p =
            pos2(self.rect.left() + u * self.rect.width(), self.rect.top() + v * self.rect.height());
        let t = smooth(0.0, 1.0, (u + 0.18 * (v - 0.5)).clamp(0.0, 1.0));
        let mut c = if t < 0.5 {
            mixv(cx.mesh[0], cx.mesh[1], t * 2.0)
        } else {
            mixv(cx.mesh[1], cx.mesh[2], t * 2.0 - 1.0)
        };
        for &(centre, radius, colour, strength) in &self.glows {
            let k = (1.0 - p.distance(centre) / radius).max(0.0);
            let k = k * k * (3.0 - 2.0 * k) * strength;
            c = if cx.dark {
                addv(c, scale(colour, k))
            } else {
                mixv(c, colour, (k * 1.3).min(0.85))
            };
        }
        c
    }
}

fn build_base(rect: Rect, cx: &Ctx, focus: Pos2) -> Mesh {
    const NX: usize = 32;
    const NY: usize = 20;
    let base = Base::new(rect, cx, focus);
    let mut m = Mesh::default();
    m.vertices.reserve((NX + 1) * (NY + 1));
    m.indices.reserve(NX * NY * 6);
    for j in 0..=NY {
        for i in 0..=NX {
            let (u, v) = (i as f32 / NX as f32, j as f32 / NY as f32);
            let p = pos2(rect.left() + u * rect.width(), rect.top() + v * rect.height());
            m.colored_vertex(p, col(base.at(cx, u, v), 1.0));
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
    m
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

/// Small soft disc using precomputed unit-circle directions.
fn soft_disc_lut(m: &mut Mesh, c: Pos2, r: f32, centre: Color32, dirs: &[(f32, f32)]) {
    let n = dirs.len() as u32;
    let base = m.vertices.len() as u32;
    m.colored_vertex(c, centre);
    for &(dx, dy) in dirs {
        m.colored_vertex(pos2(c.x + dx * r, c.y + dy * r), Color32::TRANSPARENT);
    }
    for i in 0..n {
        m.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % n);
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

// ---------------------------------------------------------------- ribbons

type RibbonDef = (f32, f32, f32, f32, f32, f32, usize, f32);

/// (y0, slope, amplitude, waves, speed, half thickness, ramp, alpha)
const RIBBONS: [RibbonDef; 3] = [
    (0.30, -0.22, 0.07, 1.3, 0.16, 0.085, 1, 0.20),
    (0.58, 0.18, 0.06, 1.9, -0.12, 0.07, 3, 0.18),
    (0.82, -0.10, 0.05, 1.1, 0.10, 0.10, 2, 0.15),
];

/// Ribbon `i` at `u` across the window: centre and half thickness (0..1 of the height) and
/// how much of it shows (it fades out at both ends).
fn ribbon_at(i: usize, u: f32, cx: &Ctx) -> (f32, f32, f32) {
    let d = RIBBONS[i];
    let f = i as f32;
    let ph = f * 2.1 + cx.clock * d.4;
    let y = d.0
        + d.1 * (u - 0.5)
        + d.2 * (u * d.3 * TAU + ph).sin()
        + 0.02 * (u * 7.0 + ph * 1.7).sin();
    let th = d.5 * (0.75 + 0.25 * (u * 4.0 + f * 1.7 + cx.clock * 0.1).sin());
    (y, th, smooth(0.0, 0.08, u) * smooth(1.0, 0.92, u))
}

pub(super) fn ribbon_alpha(i: usize, cx: &Ctx) -> f32 {
    RIBBONS[i].7 * cx.nebula * (1.0 + 0.15 * cx.breath(i as f32))
}

/// A ribbon's cross-section: (offset in half thicknesses, strength; painted squared).
const PROFILE: [(f32, f32); 7] = [
    (-1.0, 0.0),
    (-0.65, 0.35),
    (-0.3, 0.8),
    (0.0, 1.0),
    (0.3, 0.8),
    (0.65, 0.35),
    (1.0, 0.0),
];

fn profile(off: f32) -> f32 {
    let a = off.abs();
    if a >= 1.0 {
        0.0
    } else if a <= 0.3 {
        1.0 + (0.64 - 1.0) * (a / 0.3)
    } else if a <= 0.65 {
        0.64 + (0.1225 - 0.64) * ((a - 0.3) / 0.35)
    } else {
        0.1225 * (1.0 - (a - 0.65) / 0.35)
    }
}

fn build_ribbons(rect: Rect, cx: &Ctx) -> Option<Mesh> {
    if cx.nebula <= 0.0 {
        return None;
    }
    const N: usize = 56;
    let (w, h) = (rect.width(), rect.height());
    let mut m = Mesh::default();
    m.vertices.reserve(RIBBONS.len() * (N + 1) * 7);
    m.indices.reserve(RIBBONS.len() * N * 6 * 6);
    for (i, d) in RIBBONS.iter().enumerate() {
        let alpha = ribbon_alpha(i, cx);
        let base = m.vertices.len() as u32;
        for s in 0..=N {
            let u = s as f32 / N as f32;
            let (y, th, end) = ribbon_at(i, u, cx);
            for (off, a) in PROFILE {
                m.colored_vertex(
                    pos2(rect.left() + u * w, rect.top() + (y + off * th) * h),
                    cx.glow(cx.ramp[d.6], alpha * a * a * end),
                );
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
    Some(m)
}

// ---------------------------------------------------------------- frost

/// The sky as a blurred backdrop sees it, as a small texture over the window: its soft layers
/// (mesh, glows, ribbons, vignette) without the stars, meteors and grain. Glass surfaces draw it
/// under their fill (`ui::fx::Frost`, Orbit mobile's `backdrop-filter` stand-in).
pub fn frost(
    ctx: &egui::Context,
    rect: Rect,
    stage: Rect,
    pal: &SkyPalette,
    clock: f64,
    busy: f32,
) -> egui::TextureId {
    const W: usize = 96;
    const H: usize = 64;
    type Key = (Rect, Rect, SkyPalette, f64, f32);
    let id = egui::Id::unique("acrux-sky-frost");
    let key: Key = (rect, stage, *pal, clock, busy);
    let cached = ctx.data(|d| d.get_temp::<(TextureHandle, Key)>(id));
    if let Some((texture, _)) = cached.as_ref().filter(|(_, k)| *k == key) {
        return texture.id();
    }
    let cx = context(pal, clock, busy);
    let base = Base::new(rect, &cx, focus(rect, stage));

    // Precompute column-invariant ribbon positions and alphas once per column instead of per pixel.
    let rib_alphas: [f32; 3] = std::array::from_fn(|r| ribbon_alpha(r, &cx));
    let rib_cols: [[(f32, f32, f32); 3]; W] = std::array::from_fn(|i| {
        let u = (i as f32 + 0.5) / W as f32;
        std::array::from_fn(|r| {
            let (y, th, end) = ribbon_at(r, u, &cx);
            (y, 1.0 / th, rib_alphas[r] * end)
        })
    });

    let mut pixels = Vec::with_capacity(W * H);
    for j in 0..H {
        let v = (j as f32 + 0.5) / H as f32;
        for (i, col_ribs) in rib_cols.iter().enumerate() {
            let u = (i as f32 + 0.5) / W as f32;
            pixels.push(soft_at(&cx, &base, u, v, col_ribs));
        }
    }
    let image = egui::ColorImage { size: [W, H], source_size: vec2(W as f32, H as f32), pixels };
    let texture = match cached {
        Some((mut texture, _)) => {
            texture.set(image, TextureOptions::LINEAR);
            texture
        }
        None => ctx.load_texture("acrux_sky_frost", image, TextureOptions::LINEAR),
    };
    let handle = texture.id();
    ctx.data_mut(|d| d.insert_temp(id, (texture, key)));
    handle
}

/// One pixel of the soft layers, composed the way the meshes blend.
fn soft_at(cx: &Ctx, base: &Base, u: f32, v: f32, col_ribs: &[(f32, f32, f32); 3]) -> Color32 {
    let mut c = base.at(cx, u, v).map(|x| x.min(1.0));
    if cx.nebula > 0.0 {
        for (i, d) in RIBBONS.iter().enumerate() {
            let (y, inv_th, alpha_end) = col_ribs[i];
            let a = alpha_end * profile((v - y) * inv_th);
            let colour = cx.ramp[d.6];
            c = if cx.dark { addv(c, scale(colour, a)) } else { mixv(c, colour, a * 0.9) };
        }
    }
    if cx.dark {
        c = mixv(c.map(|x| x.min(1.0)), VIGNETTE, vignette(cx, u, v));
    }
    col(c, 1.0)
}

const VIGNETTE: V3 = [0.0, 0.0, 0.02];

/// How dark the vignette makes `(u, v)`.
fn vignette(cx: &Ctx, u: f32, v: f32) -> f32 {
    let d = (u * 2.0 - 1.0).hypot(v * 2.0 - 1.0) / 1.414;
    0.55 * cx.detail * smooth(0.45, 1.0, d).powf(1.3)
}

// ---------------------------------------------------------------- stars

fn stars(painter: &Painter, rect: Rect, pal: &SkyPalette, cx: &Ctx, apply_vignette: bool) {
    let key = StarCacheKey {
        rect,
        pal: *pal,
        clock: cx.clock.to_bits(),
        busy: cx.busy.to_bits(),
        apply_vignette,
    };
    let id = egui::Id::unique("acrux-sky-stars-cache");
    if let Some(cached) = painter.ctx().data(|d| d.get_temp::<CachedStars>(id))
        && cached.key == key
    {
        painter.add(Shape::Mesh(cached.mesh));
        return;
    }
    let (w, h) = (rect.width(), rect.height());
    let density = if cx.dark { 1.0 / 7500.0 } else { 1.0 / 14000.0 };
    let n = (w * h * density) as u32;
    let speeds = [1.5f32, 3.5, 7.0];
    let mut m = Mesh::default();
    m.vertices.reserve(n as usize * 7);
    m.indices.reserve(n as usize * 18);
    let animate_twinkle = cx.busy > 0.0;
    for i in 0..n {
        let hx = hash(i * 5 + 1);
        let hy = hash(i * 5 + 2);
        let depth = (hash(i * 5 + 3) * 2.999) as usize;
        let hp = hash(i * 5 + 4);
        let hs = hash(i * 5 + 5);
        let x_rel = if cx.clock == 0.0 { hx * w } else { (hx * w + cx.clock * speeds[depth]).rem_euclid(w) };
        let p = pos2(rect.left() + x_rel, rect.top() + hy * h);
        let tw = if animate_twinkle {
            cx.detail
                * (1.0
                    - 0.55
                        * cx.busy
                        * (0.5 + 0.5 * (cx.clock * (1.0 + 2.2 * hs) + hp * TAU).sin()))
        } else {
            cx.detail
        };
        if cx.dark {
            let vig = if apply_vignette && w > 0.0 {
                1.0 - vignette(cx, x_rel / w, hy)
            } else {
                1.0
            };
            let tw = tw * vig;
            let size = [0.7, 1.0, 1.5][depth] * (0.8 + 0.5 * hs);
            let a = [0.45, 0.7, 0.95][depth] * (0.6 + 0.4 * hp) * tw;
            let tint = mixv(cx.ink, cx.ramp[(hs * 4.0) as usize % 4], 0.25);
            soft_disc_lut(&mut m, p, 0.9 + size, add(tint, a), &UNIT_5);
            if depth == 2 && hs > 0.8 {
                // four-point flare
                let l = 7.0 + 8.0 * hp;
                let base = m.vertices.len() as u32;
                m.colored_vertex(p, add(tint, 0.9 * tw));
                for (k, &(dx, dy)) in UNIT_8.iter().enumerate() {
                    let rr = if k % 2 == 0 { l } else { l * 0.14 };
                    m.colored_vertex(pos2(p.x + dx * rr, p.y + dy * rr), Color32::TRANSPARENT);
                }
                for k in 0..8u32 {
                    m.add_triangle(base, base + 1 + k, base + 1 + (k + 1) % 8);
                }
            }
        } else {
            let size = 1.5 + 2.0 * hs * (depth as f32 + 1.0) / 3.0;
            soft_disc_lut(&mut m, p, size, col(cx.ink, (0.10 + 0.14 * hp) * tw), &UNIT_6);
        }
    }
    let mesh = Arc::new(m);
    painter.ctx().data_mut(|d| d.insert_temp(id, CachedStars { key, mesh: mesh.clone() }));
    painter.add(Shape::Mesh(mesh));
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
    let start = pos2(
        rect.left() + (0.45 + 0.5 * hash(hs * 7 + 2)) * w,
        rect.top() + (0.04 + 0.2 * hash(hs * 7 + 3)) * h,
    );
    let dir = vec2(-0.86, 0.5).normalized();
    let head = start + dir * 0.38 * w * t;
    let fade = (t * PI).sin() * cx.busy * cx.detail;
    let tc = mixv(cx.ink, cx.ramp[0], 0.35);
    let pts: Vec<_> = (0..=16)
        .map(|k| {
            let u = k as f32 / 16.0;
            (
                head - dir * 170.0 * u,
                0.3 + 2.6 * (1.0 - u),
                cx.glow(tc, 0.95 * (1.0 - u).powi(2) * fade),
            )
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
    let px: Vec<Color32> = (0..128 * 128u32)
        .map(|i| Color32::from_white_alpha((hash(i + 99) * 20.0) as u8))
        .collect();
    let img = egui::ColorImage { size: [128, 128], source_size: vec2(128.0, 128.0), pixels: px };
    let t = ctx.load_texture("acrux_sky_grain", img, TextureOptions::NEAREST_REPEAT);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

fn build_vignette(rect: Rect, cx: &Ctx) -> Option<Mesh> {
    if !cx.dark {
        return None;
    }
    const NX: u32 = 16;
    const NY: u32 = 10;
    let mut m = Mesh::default();
    m.vertices.reserve(((NX + 1) * (NY + 1)) as usize);
    m.indices.reserve((NX * NY * 6) as usize);
    for j in 0..=NY {
        for i in 0..=NX {
            let (u, v) = (i as f32 / NX as f32, j as f32 / NY as f32);
            let p = pos2(rect.left() + u * rect.width(), rect.top() + v * rect.height());
            m.colored_vertex(p, col(VIGNETTE, vignette(cx, u, v)));
        }
    }
    for j in 0..NY {
        for i in 0..NX {
            let a = j * (NX + 1) + i;
            m.add_triangle(a, a + 1, a + NX + 1);
            m.add_triangle(a + 1, a + NX + 2, a + NX + 1);
        }
    }
    Some(m)
}

fn paint_grain(painter: &Painter, rect: Rect, cx: &Ctx) {
    if cx.detail <= 0.0 {
        return;
    }
    let tex = grain_texture(painter.ctx());
    let mut m = Mesh::with_texture(tex.id());
    let tint =
        if cx.dark { Color32::WHITE } else { Color32::from_rgb(40, 40, 70) }.gamma_multiply(cx.detail);
    m.add_rect_with_uv(
        rect,
        Rect::from_min_size(Pos2::ZERO, vec2(rect.width() / 128.0, rect.height() / 128.0)),
        tint,
    );
    painter.add(Shape::mesh(m));
}

/// Demo palettes used until the theme module provides real ones (and by screenshots).
pub fn demo_palette(world: World, dark: bool) -> SkyPalette {
    let h = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    let (mesh_d, mesh_l, ramp) = match world {
        World::Agy => (
            [0x0c1a3e, 0x07303f, 0x221358],
            [0xddf1fb, 0xe6e7ff, 0xf1e3fb],
            [0x7fe3ff, 0x36bdd8, 0x3f8cff, 0x6b6bff],
        ),
        World::Claude => (
            [0x2c0f33, 0x3d1024, 0x1d1346],
            [0xffeedd, 0xffe3ea, 0xf1e4fb],
            [0xffd08a, 0xf0a35e, 0xef7a6b, 0xe0609a],
        ),
        World::Codex => (
            [0x261044, 0x3e0f35, 0x1b1036],
            [0xf1e3ff, 0xffe3f2, 0xffe6e8],
            [0xf0b3ff, 0xc084fc, 0xe879c9, 0xff8fb1],
        ),
        World::Local => (
            [0x062c2a, 0x08263f, 0x10204a],
            [0xdcf6ec, 0xdef0fb, 0xe8e9ff],
            [0xa7f3d0, 0x34d399, 0x22c1c3, 0x3aa0d8],
        ),
    };
    let mesh = if dark { mesh_d } else { mesh_l };
    SkyPalette {
        dark,
        mesh: mesh.map(h),
        ramp: ramp.map(h),
        ink: if dark { Color32::from_rgb(0xf4, 0xf7, 0xff) } else { Color32::from_rgb(0x4a, 0x4f, 0x7a) },
        nebula: 1.0,
        detail: 1.0,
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
                    paint(&p, rect, rect, &pal, 7.5, 1.0);
                    paint(&p, rect, rect, &pal, 0.0, 0.0);
                });
            }
        }
    }

    #[test]
    fn frame_time() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1000.0));
        let pal = demo_palette(World::Claude, true);
        run(|ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            let t = std::time::Instant::now();
            for i in 0..100 {
                let before = ctx.graphics(|g| g.get(p.layer_id()).map_or(0, |l| l.next_idx().0));
                paint(&p, rect, rect, &pal, i as f64 * 0.016, 1.0);
                assert!(ctx.graphics(|g| g.get(p.layer_id()).unwrap().next_idx().0) > before);
            }
            eprintln!("paint avg: {:?}", t.elapsed() / 100);
        });
    }
}
