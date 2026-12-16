//! The animated planet scene of the home screen (`OrbitScene` in `web/src/components/
//! ChatView.tsx`, `.orbit-scene*` / `.orbit-planet-<backend>` in `web/src/styles.css`).
//!
//! The web builds it from CSS 3D: `perspective: 460px` on the scene, every layer centred and
//! `preserve-3d`, the browser depth-sorting them. Here the same transforms are computed and
//! projected, and the pieces are painted far-to-near:
//! - aura (`translateZ(-28px)`), planetary rings (`rotateZ() rotateX()`), the two moon tracks
//!   (`rotateZ(--t1/2-tilt) rotateX(70/68deg)`), each split at the planet plane (z = 0) so their
//!   near halves pass in front of the planet and their far halves behind it;
//! - the planet (flat at z = 0): body + surface + sheen gradients and inset shadows, fixed hex
//!   colours per agent, rasterised once per agent and pixel size into a texture;
//! - two billboarded moons on carriers spinning `orbit-spin 11s linear infinite -2.3s` and
//!   `orbit-spin-rev 7.5s ... -4.8s`, scaled by perspective, in front of or behind the planet.
//!
//! Per frame: a few thousand vertices (rings, tracks, moons, aura in live palette colours) and
//! one cached texture; no CPU rasterising after the first frame. Fast effects (and the web's
//! `prefers-reduced-motion`) use the still pose: carriers at 38deg / 214deg, no repaint loop.
//!
//! Copied from `agy-pocket/android-egui/src/planet.rs`; the agent colours are a plain array and
//! the spin only asks for frames while the window has focus.

use std::sync::Arc;

use crate::orbit::backend::BackendKind;
use crate::ui::fx::{self, Fx};
use crate::ui::style::alpha;
use egui::{Color32, ColorImage, Context, Id, Mesh, Painter, Pos2, Rect, Shape, TextureHandle, TextureOptions, pos2, vec2};

/// `.orbit-scene` (`--size: 168px`, the home hero).
pub const LARGE: f32 = 168.0;
const PERSPECTIVE: f32 = 460.0;

/// A `rotateZ(rz) rotateX(rx)` plane through the scene centre.
#[derive(Debug, Clone, Copy)]
struct Plane {
    zs: f32,
    zc: f32,
    xs: f32,
    xc: f32,
}

impl Plane {
    fn new(rz: f32, rx: f32) -> Self {
        let (zs, zc) = rz.to_radians().sin_cos();
        let (xs, xc) = rx.to_radians().sin_cos();
        Self { zs, zc, xs, xc }
    }
    /// The 3D point (x right, y down, z towards the viewer) of local `(x, y)`.
    fn point(&self, x: f32, y: f32) -> [f32; 3] {
        let (y1, z) = (y * self.xc, y * self.xs);
        [x * self.zc - y1 * self.zs, x * self.zs + y1 * self.zc, z]
    }
    fn at(&self, r: f32, a: f32) -> [f32; 3] {
        self.point(r * a.cos(), r * a.sin())
    }
}

fn project(c: Pos2, p: [f32; 3]) -> (Pos2, f32) {
    let k = PERSPECTIVE / (PERSPECTIVE - p[2]);
    (c + vec2(p[0], p[1]) * k, k)
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}

/// One planetary ring (`.orbit-planetary-ring-a/-b`).
#[derive(Debug, Clone, Copy)]
enum Ring {
    /// A border: inset (fraction of the scene), width, colour, dashed, glow (blur, colour),
    /// rotateZ, rotateX.
    Border { inset: f32, width: f32, colour: Color32, dashed: bool, glow: Option<(f32, Color32)>, rz: f32, rx: f32 },
    /// Antigravity's banded ring: a `radial-gradient(circle, ...)` in a 6 px-bordered box.
    AgyBand,
}

struct Look {
    /// `--t1-tilt`, `--t2-tilt`.
    tilt: [f32; 2],
    rings: [Option<Ring>; 2],
    /// Claude's own aura stops (else agent-2 / agent-3).
    warm_aura: bool,
}

fn look(b: BackendKind) -> Look {
    match b {
        BackendKind::Agy => Look { tilt: [-18.0, 22.0], rings: [Some(Ring::AgyBand), None], warm_aura: false },
        BackendKind::Claude => Look {
            tilt: [16.0, -26.0],
            rings: [
                Some(Ring::Border { inset: 0.14, width: 2.0, colour: rgba(255, 198, 124, 0.55), dashed: false, glow: Some((10.0, rgba(240, 163, 94, 0.35))), rz: -22.0, rx: 74.0 }),
                Some(Ring::Border { inset: 0.19, width: 1.5, colour: rgba(226, 138, 218, 0.55), dashed: true, glow: None, rz: 18.0, rx: 72.0 }),
            ],
            warm_aura: true,
        },
        BackendKind::Codex => Look {
            tilt: [-28.0, 30.0],
            rings: [
                Some(Ring::Border { inset: 0.11, width: 2.0, colour: rgba(216, 180, 254, 0.68), dashed: false, glow: Some((12.0, rgba(192, 132, 252, 0.42))), rz: 28.0, rx: 71.0 }),
                Some(Ring::Border { inset: 0.11, width: 2.0, colour: rgba(244, 114, 182, 0.62), dashed: false, glow: Some((12.0, rgba(244, 63, 94, 0.38))), rz: -28.0, rx: 71.0 }),
            ],
            warm_aura: false,
        },
        BackendKind::Kimi => Look {
            tilt: [-20.0, 24.0],
            rings: [
                Some(Ring::Border { inset: 0.12, width: 2.0, colour: rgba(255, 237, 154, 0.68), dashed: false, glow: Some((12.0, rgba(245, 208, 74, 0.42))), rz: 20.0, rx: 74.0 }),
                None,
            ],
            warm_aura: true,
        },
        BackendKind::Local => Look {
            tilt: [-8.0, 32.0],
            rings: [Some(Ring::Border { inset: 0.12, width: 2.5, colour: rgba(94, 234, 212, 0.62), dashed: false, glow: Some((12.0, rgba(16, 185, 129, 0.4))), rz: -8.0, rx: 76.0 }), None],
            warm_aura: false,
        },
    }
}

/// Carrier angles (degrees) at time `t`: `orbit-spin 11s -2.3s` and `orbit-spin-rev 7.5s -4.8s`.
pub fn carrier_angles(t: f64) -> [f32; 2] {
    [360.0 * fx::cycle(t, 11.0, -2.3, false), 360.0 * (1.0 - fx::cycle(t, 7.5, -4.8, false))]
}

/// Something to paint, at a depth (far = more negative).
struct Item {
    z: f32,
    mesh: Mesh,
}

/// Paints the scene centred on `centre`, `size` wide (up to `LARGE`; `small` picks the small
/// moons). Colours follow the frame's agent colours (`--agent-*`); the planet keeps its fixed per-agent
/// hex colours like the web. Full mode spins while focused; Fast mode parks on the reduced-motion
/// pose (`38°` / `214°`) with zero repaint loop.
pub fn paint(painter: &Painter, centre: Pos2, size: f32, small: bool, backend: BackendKind, agent: [Color32; 3], fx: Fx) {
    if fx.effects == crate::ui::fx::Effects::None {
        painter.circle_filled(centre, size * 0.24, agent[0]);
        return;
    }
    if !fx.full() {
        paint_at(painter, centre, size, small, backend, agent, [38.0, 214.0]);
        return;
    }
    paint_at(painter, centre, size, small, backend, agent, carrier_angles(fx.time));
    let ctx = painter.ctx();
    let (focused, minimized) = ctx.input(|i| (i.focused, i.viewport().minimized == Some(true)));
    if focused && !minimized {
        crate::ui::pace::next_frame(ctx);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct StaticKey {
    cx: u32,
    cy: u32,
    size: u32,
    backend: BackendKind,
    agent: [Color32; 3],
    feather: u32,
}

#[derive(Clone)]
struct CachedStaticLayers {
    key: StaticKey,
    layers: Arc<Vec<(f32, Arc<Mesh>)>>,
}

/// Builds and caches the static layers of the planet scene (aura, planetary rings, moon tracks,
/// and the central planet quad) sorted by depth `z` so animated frames only rebuild the two moons.
fn static_layers(ctx: &Context, centre: Pos2, size: f32, backend: BackendKind, agent: [Color32; 3], feather: f32) -> Arc<Vec<(f32, Arc<Mesh>)>> {
    let key = StaticKey {
        cx: centre.x.to_bits(),
        cy: centre.y.to_bits(),
        size: size.to_bits(),
        backend,
        agent,
        feather: feather.to_bits(),
    };
    let cache_id = Id::unique(("acrux-planet-static", backend));
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedStaticLayers>(cache_id))
        && cached.key == key
    {
        return cached.layers;
    }

    let s = size;
    let lk = look(backend);
    let [a1, a2, a3] = agent;
    let mut items: Vec<Item> = Vec::new();

    // aura: inset 18%, translateZ(-28px); radial-gradient(circle) to the farthest corner
    {
        let h = 0.32 * s;
        let g = h * std::f32::consts::SQRT_2;
        let stops: Vec<(f32, Color32)> = if lk.warm_aura {
            vec![(0.0, rgba(246, 158, 92, 0.56)), (0.48, rgba(237, 118, 101, 0.28)), (0.68, rgba(209, 121, 202, 0.12)), (0.80, Color32::TRANSPARENT)]
        } else {
            vec![(0.0, alpha(a2, 0.52)), (0.48, alpha(a3, 0.26)), (0.74, Color32::TRANSPARENT)]
        };
        let at = |r: f32| stop_at(&stops, r / g);
        let k = PERSPECTIVE / (PERSPECTIVE + 28.0);
        let mut radii: Vec<(f32, Color32)> = stops.iter().map(|st| st.0 * g).filter(|r| *r < h).map(|r| (r, at(r))).collect();
        radii.push((h, at(h)));
        radii.push((h + feather / k, Color32::TRANSPARENT));
        let mut mesh = Mesh::default();
        flat_disc(&mut mesh, centre, k, &radii, 40);
        items.push(Item { z: -28.0, mesh });
    }

    // planetary rings
    for ring in lk.rings.iter().flatten() {
        match *ring {
            Ring::AgyBand => {
                let r = 0.4 * s;
                let g = (r - 6.0) * std::f32::consts::SQRT_2;
                let tex = agy_ring_texture(ctx, s);
                let plane = Plane::new(-18.0, 75.0);
                let radii: Vec<f32> = (0..=6).map(|k| 0.5 * g + (r - 0.5 * g) * k as f32 / 6.0).collect();
                for (a, b) in halves(12) {
                    let mut mesh = Mesh::with_texture(tex.id());
                    textured_band(&mut mesh, centre, plane, r, &radii, a, b, 8);
                    items.push(Item { z: plane.at(0.62 * g, (a + b) / 2.0)[2], mesh });
                }
            }
            Ring::Border { inset, width, colour, dashed, glow, rz, rx } => {
                let r = (0.5 - inset) * s;
                let plane = Plane::new(rz, rx);
                border(&mut items, centre, plane, r, width, colour, dashed, glow, feather);
            }
        }
    }

    // moon tracks: inset 2% / 13%, 1px solid agent-1 36% / dashed agent-3 40%
    let tracks = [(0.48 * s, Plane::new(lk.tilt[0], 70.0), alpha(a1, 0.36), false), (0.37 * s, Plane::new(lk.tilt[1], 68.0), alpha(a3, 0.40), true)];
    for &(r, plane, colour, dashed) in &tracks {
        border(&mut items, centre, plane, r, 1.0, colour, dashed, None, feather);
    }

    // the planet at z = 0
    let planet_r = 0.2 * s;
    let tex = planet_texture(ctx, backend, planet_r * 2.0);
    let mut mesh = Mesh::with_texture(tex.id());
    mesh.add_rect_with_uv(Rect::from_center_size(centre, egui::Vec2::splat(planet_r * 2.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    items.push(Item { z: 0.0, mesh });

    items.sort_by(|a, b| a.z.total_cmp(&b.z));

    // Coalesce static items that share the same texture and sit on the same side of z = 0
    // (preserving depth order relative to moving moons, which orbit between -r and +r).
    let layers: Vec<(f32, Arc<Mesh>)> = items.into_iter().map(|item| (item.z, Arc::new(item.mesh))).collect();
    let layers = Arc::new(layers);
    ctx.data_mut(|d| d.insert_temp(cache_id, CachedStaticLayers { key, layers: layers.clone() }));
    layers
}

/// [`paint`] with explicit carrier angles (degrees).
pub fn paint_at(painter: &Painter, centre: Pos2, size: f32, small: bool, backend: BackendKind, agent: [Color32; 3], angles: [f32; 2]) {
    let s = size;
    let lk = look(backend);
    let feather = 1.0 / painter.ctx().pixels_per_point().max(0.5);
    let static_items = static_layers(painter.ctx(), centre, size, backend, agent, feather);

    // Only the two moons move each frame.
    let tracks = [(0.48 * s, Plane::new(lk.tilt[0], 70.0)), (0.37 * s, Plane::new(lk.tilt[1], 68.0))];
    let sizes = if small { [11.0, 8.0] } else { [14.0, 10.0] };
    let mut moons: [(f32, Option<Mesh>); 2] = std::array::from_fn(|i| {
        let (r, plane) = tracks[i];
        let p3 = plane.at(r - 1.0, angles[i].to_radians());
        let (p, k) = project(centre, p3);
        let mut mesh = Mesh::default();
        moon(&mut mesh, p, sizes[i] / 2.0 * k, k, i == 0, agent, feather);
        (p3[2], Some(mesh))
    });
    if moons[1].0 < moons[0].0 {
        moons.swap(0, 1);
    }

    // Emit depth-sorted static meshes (zero-copy via Arc) interleaved with the two moons.
    let mut next_moon = 0usize;
    for (z, mesh) in static_items.iter() {
        while next_moon < moons.len() && moons[next_moon].0 <= *z {
            if let Some(m) = moons[next_moon].1.take() {
                painter.add(Shape::mesh(m));
            }
            next_moon += 1;
        }
        painter.add(Shape::Mesh(mesh.clone()));
    }
    while next_moon < moons.len() {
        if let Some(m) = moons[next_moon].1.take() {
            painter.add(Shape::mesh(m));
        }
        next_moon += 1;
    }
}

/// A projected textured annulus: the element square (half size `half`) in `plane`, texture UV
/// from the local position.
#[allow(clippy::too_many_arguments)]
fn textured_band(mesh: &mut Mesh, c: Pos2, plane: Plane, half: f32, radii: &[f32], a0: f32, a1: f32, n: usize) {
    let base = mesh.vertices.len() as u32;
    let m = radii.len() as u32;
    for j in 0..=n {
        let a = a0 + (a1 - a0) * j as f32 / n as f32;
        for &r in radii {
            let (x, y) = (r * a.cos(), r * a.sin());
            let pos = project(c, plane.point(x, y)).0;
            mesh.vertices.push(egui::epaint::Vertex { pos, uv: pos2(0.5 + x / (2.0 * half), 0.5 + y / (2.0 * half)), color: Color32::WHITE });
        }
    }
    for j in 0..n as u32 {
        for i in 0..m - 1 {
            let (p, q) = (base + j * m + i, base + (j + 1) * m + i);
            mesh.add_triangle(p, q, q + 1);
            mesh.add_triangle(p, q + 1, p + 1);
        }
    }
}

#[derive(Clone)]
struct RingTex(TextureHandle);

/// `.orbit-planet-agy .orbit-planetary-ring-a` (inset 10%, 6 px transparent border, repeating
/// `radial-gradient(circle, ...)` from the padding box, `border-radius: 50%`), rasterised at 2x.
fn agy_ring_texture(ctx: &Context, scene: f32) -> TextureHandle {
    let side = 0.8 * scene;
    let scale = 2.0 * ctx.pixels_per_point();
    let px = ((side * scale).ceil() as usize).clamp(8, 1024);
    let id = Id::unique(("orbit-agy-ring", px));
    if let Some(t) = ctx.data(|d| d.get_temp::<RingTex>(id)) {
        return t.0;
    }
    let scale = px as f32 / side;
    let pad = side - 12.0;
    let g = pad / 2.0 * std::f32::consts::SQRT_2;
    let stops = [
        (0.52, CLEAR),
        (0.56, c4(125, 234, 255, 0.18)),
        (0.60, c4(125, 234, 255, 0.52)),
        (0.64, c4(40, 135, 237, 0.14)),
        (0.68, c4(107, 92, 255, 0.44)),
        (0.73, CLEAR),
    ];
    let mut pixels = Vec::with_capacity(px * px);
    for j in 0..px {
        for i in 0..px {
            let (x, y) = ((i as f32 + 0.5) / scale, (j as f32 + 0.5) / scale);
            // background tiles start at the padding box and repeat into the border
            let (u, v) = ((x - 6.0).rem_euclid(pad) - pad / 2.0, (y - 6.0).rem_euclid(pad) - pad / 2.0);
            let col = stops4(&stops, (u * u + v * v).sqrt() / g);
            let (dx, dy) = (x - side / 2.0, y - side / 2.0);
            let edge = ((side / 2.0 - (dx * dx + dy * dy).sqrt()) * scale + 0.5).clamp(0.0, 1.0);
            let q = |c: f32| (c * edge * 255.0).round().clamp(0.0, 255.0) as u8;
            pixels.push(Color32::from_rgba_premultiplied(q(col[0]), q(col[1]), q(col[2]), q(col[3])));
        }
    }
    let tex = ctx.load_texture("orbit-agy-ring", ColorImage::new([px, px], pixels), TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, RingTex(tex.clone())));
    tex
}

/// The two half-circles (front: z > 0 for 0..pi, back: pi..2pi), each in `n` chunks.
fn halves(n: usize) -> impl Iterator<Item = (f32, f32)> {
    let pi = std::f32::consts::PI;
    (0..2 * n).map(move |i| {
        let step = pi / n as f32;
        (i as f32 * step, (i + 1) as f32 * step)
    })
}

fn stop_at(stops: &[(f32, Color32)], t: f32) -> Color32 {
    let Some(first) = stops.first() else { return Color32::TRANSPARENT };
    if t <= first.0 {
        return first.1;
    }
    for w in stops.windows(2) {
        if t <= w[1].0 {
            return fx::mix(w[0].1, w[1].1, (t - w[0].0) / (w[1].0 - w[0].0).max(1e-6));
        }
    }
    stops.last().map_or(Color32::TRANSPARENT, |l| l.1)
}

/// A camera-facing disc (z constant, scale `k`) with radial colour rings.
fn flat_disc(mesh: &mut Mesh, c: Pos2, k: f32, radii: &[(f32, Color32)], n: usize) {
    let base = mesh.vertices.len() as u32;
    let first = radii.first().map_or(Color32::TRANSPARENT, |r| r.1);
    mesh.colored_vertex(c, first);
    for &(r, col) in radii {
        for j in 0..n {
            let a = j as f32 / n as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(c + vec2(a.cos(), a.sin()) * r * k, col);
        }
    }
    let n32 = n as u32;
    for j in 0..n32 {
        let jn = (j + 1) % n32;
        mesh.add_triangle(base, base + 1 + j, base + 1 + jn);
        for ring in 1..radii.len() as u32 {
            let (o, i) = (base + 1 + ring * n32, base + 1 + (ring - 1) * n32);
            mesh.add_triangle(i + j, o + j, o + jn);
            mesh.add_triangle(i + j, o + jn, i + jn);
        }
    }
}

/// A projected annulus band in `plane` over angles `a0..a1` (n steps), colours per radius.
fn band(mesh: &mut Mesh, c: Pos2, plane: Plane, radii: &[(f32, Color32)], a0: f32, a1: f32, n: usize) {
    let base = mesh.vertices.len() as u32;
    let m = radii.len() as u32;
    for j in 0..=n {
        let a = a0 + (a1 - a0) * j as f32 / n as f32;
        for &(r, col) in radii {
            mesh.colored_vertex(project(c, plane.at(r, a)).0, col);
        }
    }
    for j in 0..n as u32 {
        for i in 0..m - 1 {
            let (p, q) = (base + j * m + i, base + (j + 1) * m + i);
            mesh.add_triangle(p, q, q + 1);
            mesh.add_triangle(p, q + 1, p + 1);
        }
    }
}

/// A ring element's border (outer radius `r`, `width`), solid or dashed (dash = gap = 3x
/// width), with an optional outer `box-shadow: 0 0 blur colour`, split into depth chunks.
#[allow(clippy::too_many_arguments)]
fn border(items: &mut Vec<Item>, c: Pos2, plane: Plane, r: f32, width: f32, colour: Color32, dashed: bool, glow: Option<(f32, Color32)>, feather: f32) {
    let chunks: Vec<(f32, f32)> = halves(8).collect();
    if let Some((blur, gc)) = glow {
        // outside the ring only: coverage of the blurred disc
        let sigma = blur / 2.0;
        let radii: Vec<(f32, Color32)> = [0.0, 0.25, 0.5, 0.8, 1.15, 1.5].iter().map(|&f| {
            let d = f * blur;
            (r + d, gc.gamma_multiply(fx::gauss_cdf(-d / sigma.max(0.01))))
        }).collect();
        for &(a, b) in &chunks {
            let mut mesh = Mesh::default();
            band(&mut mesh, c, plane, &radii, a, b, 6);
            items.push(Item { z: plane.at(r, (a + b) / 2.0)[2] - 0.01, mesh });
        }
    }
    let dashes: Vec<(f32, f32)> = if dashed {
        let rm = r - width / 2.0;
        let dash = 3.0 * width;
        let count = ((std::f32::consts::TAU * rm) / (2.0 * dash)).round().max(1.0);
        let period = std::f32::consts::TAU / count;
        (0..count as usize).map(|i| (i as f32 * period, i as f32 * period + period / 2.0)).collect()
    } else {
        Vec::new()
    };
    for &(a, b) in &chunks {
        let mut mesh = Mesh::default();
        if dashed {
            for &(d0, d1) in &dashes {
                let mid = (d0 + d1) / 2.0;
                if mid >= a && mid < b {
                    stroke_arc(&mut mesh, c, plane, r, width, colour, d0, d1, 2, feather);
                }
            }
        } else {
            stroke_arc(&mut mesh, c, plane, r, width, colour, a, b, 6, feather);
        }
        items.push(Item { z: plane.at(r, (a + b) / 2.0)[2], mesh });
    }
}

/// An anti-aliased projected border arc: core between the inner and outer radius, 1 physical
/// pixel feather each side in screen space; sub-pixel thickness fades instead of aliasing.
#[allow(clippy::too_many_arguments)]
fn stroke_arc(mesh: &mut Mesh, c: Pos2, plane: Plane, r: f32, width: f32, colour: Color32, a0: f32, a1: f32, n: usize, f: f32) {
    let base = mesh.vertices.len() as u32;
    for j in 0..=n {
        let a = a0 + (a1 - a0) * j as f32 / n as f32;
        let (po, _) = project(c, plane.at(r, a));
        let (pi, _) = project(c, plane.at(r - width, a));
        let d = po - pi;
        let thick = d.length();
        let dir = if thick > 1e-4 { d / thick } else { (po - c).normalized() };
        let mid = pi + d / 2.0;
        let half = (thick / 2.0).max(f / 2.0);
        let col = colour.gamma_multiply((thick / f).min(1.0));
        let core = (half - f / 2.0).max(0.0);
        mesh.colored_vertex(mid - dir * (half + f / 2.0), Color32::TRANSPARENT);
        mesh.colored_vertex(mid - dir * core, col);
        mesh.colored_vertex(mid + dir * core, col);
        mesh.colored_vertex(mid + dir * (half + f / 2.0), Color32::TRANSPARENT);
    }
    for j in 0..n as u32 {
        for i in 0..3 {
            let (p, q) = (base + j * 4 + i, base + (j + 1) * 4 + i);
            mesh.add_triangle(p, q, q + 1);
            mesh.add_triangle(p, q + 1, p + 1);
        }
    }
}

/// Premultiplied "over".
fn over(dst: Color32, src: Color32) -> Color32 {
    let k = 1.0 - src.a() as f32 / 255.0;
    let m = |d: u8, s: u8| (s as f32 + d as f32 * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(m(dst.r(), src.r()), m(dst.g(), src.g()), m(dst.b(), src.b()), m(dst.a(), src.a()))
}

/// Inset box-shadow of a circle (radius `r`): offset `o`, `blur`, at local point `q`.
fn inset_circle(q: egui::Vec2, r: f32, o: egui::Vec2, blur: f32) -> f32 {
    let d = (q - o).length();
    1.0 - fx::gauss_cdf((r - d) / (blur / 2.0).max(0.01))
}

/// A moon's gradient stops, inset shadows (x, y, blur, colour) and glow (blur, colour).
type MoonLook = (Vec<(f32, Color32)>, [(f32, f32, f32, Color32); 2], (f32, Color32));

/// One `.orbit-moon-primary/-secondary`: radial-gradient(circle at 30% 28%) + two inset shadows
/// + outer glow, all in its own (perspective-scaled) pixels.
fn moon(mesh: &mut Mesh, c: Pos2, r: f32, k: f32, primary: bool, agent: [Color32; 3], f: f32) {
    let [a1, a2, a3] = agent;
    let (stops, shadows, glow): MoonLook = if primary {
        (
            vec![(0.0, Color32::WHITE), (0.32, fx::color_mix(a1, 0.88, Color32::WHITE)), (0.66, a2), (1.0, fx::color_mix(a3, 0.45, Color32::from_rgb(7, 9, 20)))],
            [(-3.0, -3.0, 5.0, rgba(0, 0, 0, 0.58)), (1.5, 1.5, 3.0, rgba(255, 255, 255, 0.55))],
            (12.0, alpha(a1, 0.7)),
        )
    } else {
        (
            vec![(0.0, Color32::WHITE), (0.36, fx::color_mix(a3, 0.76, Color32::WHITE)), (0.72, a3), (1.0, Color32::from_rgb(9, 11, 24))],
            [(-2.0, -2.5, 4.0, rgba(0, 0, 0, 0.62)), (1.0, 1.0, 2.0, rgba(255, 255, 255, 0.5))],
            (9.0, alpha(a3, 0.65)),
        )
    };
    fx::glow_circle_mesh(mesh, c, r, glow.0 * k, glow.1, f);
    // gradient centre at 30% 28% of the box, radius to the farthest corner
    let gc = vec2(-0.4 * r, -0.44 * r);
    let gr = (vec2(r, r) - gc).length();
    let colour = |q: egui::Vec2| {
        let mut col = stop_at(&stops, (q - gc).length() / gr);
        for &(ox, oy, blur, sc) in &shadows {
            let a = inset_circle(q, r, vec2(ox, oy) * k, blur * k);
            col = over(col, sc.gamma_multiply(a));
        }
        col
    };
    let (rings, n) = (6usize, 28usize);
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(c, colour(egui::Vec2::ZERO));
    for ring in 1..=rings {
        let rr = r * ring as f32 / rings as f32 - if ring == rings { f / 2.0 } else { 0.0 };
        for j in 0..n {
            let a = j as f32 / n as f32 * std::f32::consts::TAU;
            let q = vec2(a.cos(), a.sin()) * rr;
            mesh.colored_vertex(c + q, colour(q));
        }
    }
    // feather ring
    for j in 0..n {
        let a = j as f32 / n as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(c + vec2(a.cos(), a.sin()) * (r + f / 2.0), Color32::TRANSPARENT);
    }
    let n32 = n as u32;
    for j in 0..n32 {
        let jn = (j + 1) % n32;
        mesh.add_triangle(base, base + 1 + j, base + 1 + jn);
        for ring in 1..=rings as u32 {
            let (i, o) = (base + 1 + (ring - 1) * n32, base + 1 + ring * n32);
            mesh.add_triangle(i + j, o + j, o + jn);
            mesh.add_triangle(i + j, o + jn, i + jn);
        }
    }
}

// ------------------------------------------------------------------------------------------
// The planet texture (fixed colours: rasterised once per agent and pixel size)
// ------------------------------------------------------------------------------------------

#[derive(Clone)]
struct PlanetTex(TextureHandle);

fn planet_texture(ctx: &Context, backend: BackendKind, diameter: f32) -> TextureHandle {
    let ppp = ctx.pixels_per_point();
    let px = ((diameter * ppp).ceil() as usize).clamp(8, 1024);
    let id = Id::unique(("orbit-planet", backend as u8, px));
    if let Some(t) = ctx.data(|d| d.get_temp::<PlanetTex>(id)) {
        return t.0;
    }
    let image = rasterise(backend, px, px as f32 / diameter);
    let tex = ctx.load_texture(format!("orbit-planet-{}", backend as u8), image, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, PlanetTex(tex.clone())));
    tex
}

/// Premultiplied float colour.
type C4 = [f32; 4];

fn c4(r: u8, g: u8, b: u8, a: f32) -> C4 {
    let f = |v: u8| v as f32 / 255.0 * a;
    [f(r), f(g), f(b), a]
}
const CLEAR: C4 = [0.0; 4];

fn hex(v: u32) -> C4 {
    c4((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0)
}

fn lerp4(a: C4, b: C4, t: f32) -> C4 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn over4(dst: C4, src: C4) -> C4 {
    std::array::from_fn(|i| src[i] + dst[i] * (1.0 - src[3]))
}

fn stops4(stops: &[(f32, C4)], t: f32) -> C4 {
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        if t <= w[1].0 {
            let span = w[1].0 - w[0].0;
            return if span <= 1e-6 { w[1].1 } else { lerp4(w[0].1, w[1].1, (t - w[0].0) / span) };
        }
    }
    stops[stops.len() - 1].1
}

/// A CSS gradient layer on the planet box (`d` px wide, coordinates in css px from top-left).
enum Layer {
    /// `radial-gradient(circle at x y, ...)` to the farthest corner.
    Circle(f32, f32, Vec<(f32, C4)>),
    /// `radial-gradient(ellipse w h at x y, ...)` (fractions of the box).
    Ellipse(f32, f32, f32, f32, Vec<(f32, C4)>),
    /// `repeating-linear-gradient(angle, stops in px)`.
    Repeating(f32, Vec<(f32, C4)>),
    /// `linear-gradient(angle, ...)`.
    Linear(f32, Vec<(f32, C4)>),
    /// `conic-gradient(from a at x y, stops in degrees)`.
    Conic(f32, f32, f32, Vec<(f32, C4)>),
}

fn eval(layer: &Layer, x: f32, y: f32, d: f32) -> C4 {
    match layer {
        Layer::Circle(cx, cy, stops) => {
            let (cx, cy) = (*cx * d, *cy * d);
            let far = [(0.0, 0.0), (d, 0.0), (0.0, d), (d, d)].iter().map(|&(a, b): &(f32, f32)| ((a - cx).powi(2) + (b - cy).powi(2)).sqrt()).fold(0.0, f32::max);
            stops4(stops, ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / far)
        }
        Layer::Ellipse(w, h, cx, cy, stops) => {
            let (ex, ey) = ((x - *cx * d) / (*w * d), (y - *cy * d) / (*h * d));
            stops4(stops, (ex * ex + ey * ey).sqrt())
        }
        Layer::Repeating(angle, stops) => {
            let a = angle.to_radians();
            let dir = (a.sin(), -a.cos());
            let len = d * (dir.0.abs() + dir.1.abs());
            let start = (d / 2.0 - dir.0 * len / 2.0, d / 2.0 - dir.1 * len / 2.0);
            let s = (x - start.0) * dir.0 + (y - start.1) * dir.1;
            let (first, last) = (stops[0].0, stops[stops.len() - 1].0);
            let period = last - first;
            stops4(stops, first + (s - first).rem_euclid(period))
        }
        Layer::Linear(angle, stops) => {
            let a = angle.to_radians();
            let dir = (a.sin(), -a.cos());
            let len = d * (dir.0.abs() + dir.1.abs());
            let t = ((x - d / 2.0) * dir.0 + (y - d / 2.0) * dir.1) / len + 0.5;
            stops4(stops, t)
        }
        Layer::Conic(from, cx, cy, stops) => {
            let (dx, dy) = (x - *cx * d, y - *cy * d);
            let ang = dx.atan2(-dy).to_degrees();
            stops4(stops, (ang - *from).rem_euclid(360.0))
        }
    }
}

const T: C4 = CLEAR;

struct PlanetSpec {
    body: Layer,
    /// Surface layers, top first, and the surface element's opacity.
    surface: Vec<Layer>,
    surface_opacity: f32,
}

fn spec(b: BackendKind) -> PlanetSpec {
    // stop tables, built once per rasterisation (once per agent and size)
    macro_rules! st {
        ($($p:expr => $c:expr),* $(,)?) => {
            vec![$(($p, $c)),*]
        };
    }
    match b {
        BackendKind::Agy => PlanetSpec {
            body: Layer::Circle(0.30, 0.28, st![0.0 => hex(0x8cf0ff), 0.42 => hex(0x27a7e8), 0.74 => hex(0x2b4fd6), 1.0 => hex(0x1a1b5c)]),
            surface: vec![
                Layer::Ellipse(0.30, 0.18, 0.62, 0.58, st![0.0 => c4(165, 243, 255, 0.42), 0.72 => T]),
                Layer::Repeating(-15.0, st![0.0 => c4(255, 255, 255, 0.18), 3.0 => c4(255, 255, 255, 0.18), 4.0 => c4(20, 44, 120, 0.18), 8.0 => c4(20, 44, 120, 0.18), 9.0 => c4(110, 232, 255, 0.22), 12.0 => c4(110, 232, 255, 0.22)]),
            ],
            surface_opacity: 0.9,
        },
        BackendKind::Claude => PlanetSpec {
            body: Layer::Circle(0.34, 0.26, st![0.0 => hex(0xffe09a), 0.34 => hex(0xf09552), 0.68 => hex(0xd9525c), 1.0 => hex(0x5e1d52)]),
            surface: vec![
                Layer::Ellipse(0.46, 0.24, 0.38, 0.64, st![0.0 => c4(255, 212, 130, 0.42), 0.72 => T]),
                Layer::Repeating(26.0, st![0.0 => c4(255, 218, 145, 0.22), 2.0 => c4(255, 218, 145, 0.22), 3.0 => c4(130, 26, 62, 0.22), 9.0 => c4(130, 26, 62, 0.22), 10.0 => c4(237, 118, 101, 0.2), 14.0 => c4(237, 118, 101, 0.2)]),
            ],
            surface_opacity: 1.0,
        },
        BackendKind::Codex => PlanetSpec {
            body: Layer::Circle(0.28, 0.24, st![0.0 => hex(0xf5d0fe), 0.30 => hex(0xc084fc), 0.64 => hex(0xc026d3), 1.0 => hex(0x3b0764)]),
            surface: vec![
                Layer::Conic(35.0, 0.42, 0.38, st![0.0 => c4(255, 255, 255, 0.24), 48.0 => T, 110.0 => c4(244, 63, 94, 0.28), 175.0 => T, 245.0 => c4(192, 132, 252, 0.3), 310.0 => T, 360.0 => c4(255, 255, 255, 0.24)]),
                Layer::Linear(135.0, st![0.0 => c4(255, 255, 255, 0.2), 0.45 => T, 1.0 => c4(244, 63, 94, 0.24)]),
            ],
            surface_opacity: 1.0,
        },
        BackendKind::Kimi => PlanetSpec {
            body: Layer::Circle(0.30, 0.26, st![0.0 => hex(0xfff3b0), 0.36 => hex(0xf5d04a), 0.70 => hex(0xd99a24), 1.0 => hex(0x5a3608)]),
            surface: vec![
                Layer::Ellipse(0.34, 0.22, 0.60, 0.60, st![0.0 => c4(255, 244, 180, 0.44), 0.72 => T]),
                Layer::Conic(20.0, 0.42, 0.38, st![0.0 => c4(255, 255, 255, 0.20), 100.0 => T, 220.0 => c4(232, 168, 46, 0.28), 360.0 => c4(255, 255, 255, 0.20)]),
            ],
            surface_opacity: 1.0,
        },
        BackendKind::Local => PlanetSpec {
            body: Layer::Circle(0.30, 0.26, st![0.0 => hex(0xa7f3d0), 0.38 => hex(0x14b8a6), 0.70 => hex(0x047857), 1.0 => hex(0x062834)]),
            surface: vec![
                Layer::Ellipse(0.72, 0.24, 0.50, 0.08, st![0.0 => c4(134, 255, 220, 0.72), 0.72 => T]),
                Layer::Ellipse(0.68, 0.22, 0.50, 0.94, st![0.0 => c4(56, 220, 248, 0.58), 0.72 => T]),
                Layer::Ellipse(0.44, 0.26, 0.32, 0.52, st![0.0 => c4(94, 234, 212, 0.28), 0.70 => T]),
                Layer::Ellipse(0.38, 0.20, 0.68, 0.44, st![0.0 => c4(16, 185, 129, 0.34), 0.70 => T]),
            ],
            surface_opacity: 1.0,
        },
    }
}

/// Rasterises `.orbit-planet` (+ surface + sheen) into `px` x `px` texels, `scale` texels per css
/// px, 2x2 supersampled, clipped to the circle (anti-aliased).
fn rasterise(backend: BackendKind, px: usize, scale: f32) -> ColorImage {
    let sp = spec(backend);
    let d = px as f32 / scale;
    let r = d / 2.0;
    let sheen_a = Layer::Circle(0.28, 0.24, vec![(0.0, c4(255, 255, 255, 0.62)), (0.24, c4(255, 255, 255, 0.14)), (0.46, CLEAR)]);
    let sheen_b = Layer::Circle(0.76, 0.78, vec![(0.0, c4(3, 5, 16, 0.72)), (0.42, c4(3, 5, 16, 0.25)), (0.66, CLEAR)]);
    let sample = |x: f32, y: f32| -> C4 {
        let mut c = eval(&sp.body, x, y, d);
        let mut surf = CLEAR;
        for layer in sp.surface.iter().rev() {
            surf = over4(surf, eval(layer, x, y, d));
        }
        c = over4(c, surf.map(|v| v * sp.surface_opacity));
        c = over4(c, eval(&sheen_b, x, y, d));
        c = over4(c, eval(&sheen_a, x, y, d));
        // sheen insets: `inset 2px 2px 6px white .28` over `inset -7px -9px 16px black .52`
        let q = vec2(x - r, y - r);
        let dark = inset_circle(q, r, vec2(-7.0, -9.0), 16.0) * 0.52;
        c = over4(c, [0.0, 0.0, 0.0, dark]);
        let light = inset_circle(q, r, vec2(2.0, 2.0), 6.0) * 0.28;
        c = over4(c, [light, light, light, light]);
        c
    };
    let mut pixels = Vec::with_capacity(px * px);
    for j in 0..px {
        for i in 0..px {
            let mut acc = CLEAR;
            for (sx, sy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let (x, y) = ((i as f32 + sx) / scale, (j as f32 + sy) / scale);
                let s = sample(x, y);
                acc = std::array::from_fn(|k| acc[k] + s[k] * 0.25);
            }
            // clip-path: circle(50%), anti-aliased over one texel
            let (x, y) = ((i as f32 + 0.5) / scale - r, (j as f32 + 0.5) / scale - r);
            let edge = ((r - (x * x + y * y).sqrt()) * scale + 0.5).clamp(0.0, 1.0);
            let q = |v: f32| (v * edge * 255.0).round().clamp(0.0, 255.0) as u8;
            pixels.push(Color32::from_rgba_premultiplied(q(acc[0]), q(acc[1]), q(acc[2]), q(acc[3])));
        }
    }
    ColorImage::new([px, px], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carriers_spin_with_css_timing() {
        let [a, b] = carrier_angles(0.0);
        assert!((a - 360.0 * 2.3 / 11.0).abs() < 1e-3, "{a}");
        assert!((b - 360.0 * (1.0 - 4.8 / 7.5)).abs() < 1e-3, "{b}");
        // a full period later it is back
        assert!((carrier_angles(11.0)[0] - a).abs() < 1e-2);
        // the second carrier turns the other way
        assert!(carrier_angles(0.5)[1] < b);
    }

    #[test]
    fn moons_pass_in_front_and_behind() {
        let plane = Plane::new(-18.0, 70.0);
        let r = 0.48 * LARGE - 1.0;
        let zs: Vec<f32> = (0..36).map(|i| plane.at(r, (i as f32 * 10.0).to_radians())[2]).collect();
        assert!(zs.iter().any(|z| *z > 30.0) && zs.iter().any(|z| *z < -30.0));
        // the near half (local y > 0) is in front
        assert!(plane.at(r, std::f32::consts::FRAC_PI_2)[2] > 0.0);
    }

    #[test]
    fn planet_texture_is_round_and_lit_top_left() {
        let img = rasterise(BackendKind::Agy, 64, 64.0 / 67.2);
        let at = |x: usize, y: usize| img.pixels[y * 64 + x];
        assert_eq!(at(0, 0).a(), 0, "corner outside the circle");
        assert_eq!(at(32, 32).a(), 255);
        let lum = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        assert!(lum(at(20, 18)) > lum(at(46, 48)), "lit from the top left");
    }

    #[test]
    fn paints_every_agent() {
        let ctx = Context::default();
        let colours = [Color32::from_rgb(0x36, 0xbd, 0xd8), Color32::from_rgb(0x28, 0x87, 0xed), Color32::from_rgb(0x6b, 0x5c, 0xff)];
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = ui.painter().clone();
            for b in [BackendKind::Agy, BackendKind::Claude, BackendKind::Codex, BackendKind::Local] {
                paint(&p, pos2(100.0, 100.0), LARGE, false, b, colours, Fx::at(1.0, fx::Effects::Full));
                paint(&p, pos2(100.0, 300.0), 80.0, true, b, colours, Fx::at(1.0, fx::Effects::Fast));
            }
        });
        out.textures_delta.clear();
        assert!(!out.shapes.is_empty());
    }
}
