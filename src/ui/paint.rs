//! Painting helpers copied from Orbit's egui app (`agy-pocket/android-egui/src/theme.rs` and
//! `drawer.rs`): colour mixing, multi-stop gradients filled exactly through egui's tessellator,
//! gradient text, and one-line text with an ellipsis.

use super::fonts::{self, TextStyle};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use egui::epaint::{Mesh, PathStroke, RectShape, Tessellator, TextShape};
use egui::{Color32, CornerRadius, Galley, Painter, Pos2, Rect, Shape, Ui, Vec2, pos2, vec2};

const T: Color32 = Color32::TRANSPARENT;
const WHITE: Color32 = Color32::WHITE;


fn unpremul(c: Color32) -> [f32; 4] {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0]
}

/// `color-mix(in srgb, a p, b)` with `p` in 0..=1 (the second colour gets `1 - p`). Exact per CSS
/// Color 5: premultiplied interpolation in sRGB, so mixing with `transparent` only lowers alpha.
pub fn mix(a: Color32, p: f32, b: Color32) -> Color32 {
    let (a, b, p) = (unpremul(a), unpremul(b), p.clamp(0.0, 1.0));
    let alpha = a[3] * p + b[3] * (1.0 - p);
    if alpha <= 0.0 {
        return T;
    }
    let ch = |i: usize| ((a[i] * a[3] * p + b[i] * b[3] * (1.0 - p)) / alpha * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(ch(0), ch(1), ch(2), (alpha * 255.0).round() as u8)
}

/// `color-mix(in srgb, c p, transparent)`: `c` at `p` opacity.
pub fn fade(c: Color32, p: f32) -> Color32 {
    mix(c, p, T)
}

/// Premultiplied linear interpolation (how CSS gradients interpolate).
pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

// ---------------------------------------------------------------------------------------------
// Gradients

/// One colour stop; `pos` 0..=1 along the gradient line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub pos: f32,
    pub color: Color32,
}

const MAX_STOPS: usize = 5; // The busy terminal row uses a five-stop shimmer.

/// A CSS `linear-gradient(<angle>, stops..)` as data.
/// Angle in CSS degrees: 0 = to top, 90 = to right, clockwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gradient {
    pub angle: f32,
    len: u8,
    stops: [Stop; MAX_STOPS],
}

impl Gradient {
    /// Stops with explicit positions (0..=1, ascending), like `linear-gradient(120deg, a, b 55%, c)`.
    pub fn new(angle: f32, stops: &[(f32, Color32)]) -> Self {
        assert!((1..=MAX_STOPS).contains(&stops.len()), "1..={MAX_STOPS} stops");
        let mut out = [Stop { pos: 0.0, color: T }; MAX_STOPS];
        for (o, (p, c)) in out.iter_mut().zip(stops) {
            *o = Stop { pos: *p, color: *c };
        }
        Self { angle, len: stops.len() as u8, stops: out }
    }
    /// Evenly spaced stops (CSS default positions).
    pub fn even(angle: f32, colors: &[Color32]) -> Self {
        let n = colors.len().max(2) - 1;
        let stops: Vec<(f32, Color32)> = colors.iter().enumerate().map(|(i, c)| (i as f32 / n as f32, *c)).collect();
        Self::new(angle, &stops)
    }
    /// A one-colour "gradient" (`linear-gradient(c, c)`, e.g. Slate's `--glass-grad`).
    pub fn solid(c: Color32) -> Self {
        Self::new(180.0, &[(0.0, c), (1.0, c)])
    }
    pub fn stops(&self) -> &[Stop] {
        &self.stops[..self.len as usize]
    }
    pub fn first(&self) -> Color32 {
        self.stops[0].color
    }
    pub fn last(&self) -> Color32 {
        self.stops[self.len as usize - 1].color
    }
    /// Colour at position `t` on the gradient line.
    pub fn at(&self, t: f32) -> Color32 {
        let s = self.stops();
        if t <= s[0].pos {
            return s[0].color;
        }
        for w in s.windows(2) {
            if t <= w[1].pos {
                let span = (w[1].pos - w[0].pos).max(1e-6);
                return lerp(w[0].color, w[1].color, (t - w[0].pos) / span);
            }
        }
        s[s.len() - 1].color
    }
    /// Plain average (a flat stand-in, e.g. for a 1 px line).
    pub fn average(&self) -> Color32 {
        self.at(0.5)
    }
    /// Unit direction of the gradient line in screen space (y down).
    pub fn direction(&self) -> Vec2 {
        let a = self.angle.to_radians();
        vec2(a.sin(), -a.cos())
    }
    /// Position `t` of point `p` for a gradient box `rect` (CSS gradient-line length rule).
    pub fn t_at(&self, rect: Rect, p: Pos2) -> f32 {
        let d = self.direction();
        let len = (rect.width() * d.x).abs() + (rect.height() * d.y).abs();
        (p - rect.center()).dot(d) / len.max(1e-6) + 0.5
    }
    /// Colour at point `p` for a gradient box `rect`.
    pub fn color_at(&self, rect: Rect, p: Pos2) -> Color32 {
        self.at(self.t_at(rect, p))
    }
    /// The same gradient with every stop's alpha scaled by `f` (for fades / disabled states).
    pub fn gamma_multiply(mut self, f: f32) -> Self {
        for s in &mut self.stops {
            s.color = s.color.gamma_multiply(f);
        }
        self
    }
}

/// CSS `box-shadow: 0 <y> <blur> <spread> <color>` (`--shadow-card` etc.).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color32,
}

impl BoxShadow {
    pub fn to_egui(self) -> egui::Shadow {
        let c = |v: f32| v.round().clamp(-128.0, 127.0) as i8;
        egui::Shadow { offset: [c(self.x), c(self.y)], blur: self.blur.round().clamp(0.0, 255.0) as u8, spread: self.spread.round().clamp(0.0, 255.0) as u8, color: self.color }
    }
    /// Paints the shadow of a rounded rect (paint it before the rect).
    pub fn paint(self, painter: &Painter, rect: Rect, radius: impl Into<CornerRadius>) {
        if !super::fx::flat(painter.ctx()) {
            painter.add(self.to_egui().as_shape(rect, radius));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Gradient painting

fn tessellator(painter: &Painter) -> Tessellator {
    let opts = painter.ctx().tessellation_options(|o| *o);
    Tessellator::new(painter.pixels_per_point(), opts, [1, 1], Vec::new())
}

/// Splits every triangle of `mesh` crossed by the line `f(p) = 0` (`f` affine), so colours that
/// are linear on each side interpolate exactly.
fn split_mesh(mesh: &mut Mesh, f: &dyn Fn(Pos2) -> f32) {
    let mut indices = Vec::with_capacity(mesh.indices.len() * 2);
    let old = std::mem::take(&mut mesh.indices);
    for tri in old.as_chunks::<3>().0 {
        let v = [tri[0], tri[1], tri[2]];
        let d = v.map(|i| f(mesh.vertices[i as usize].pos));
        let pos = d.iter().filter(|x| **x > 0.0).count();
        let neg = d.iter().filter(|x| **x < 0.0).count();
        if pos == 0 || neg == 0 {
            indices.extend_from_slice(&v);
            continue;
        }
        // the vertex alone on its side
        let lone = (0..3).find(|&k| if pos == 1 { d[k] > 0.0 } else { d[k] < 0.0 }).unwrap_or(0);
        let (a, b, c) = (v[lone], v[(lone + 1) % 3], v[(lone + 2) % 3]);
        let (da, db, dc) = (d[lone], d[(lone + 1) % 3], d[(lone + 2) % 3]);
        let cut = |mesh: &mut Mesh, i: u32, j: u32, di: f32, dj: f32| -> u32 {
            let s = di / (di - dj);
            let (p, q) = (mesh.vertices[i as usize], mesh.vertices[j as usize]);
            mesh.vertices.push(egui::epaint::Vertex { pos: p.pos + (q.pos - p.pos) * s, uv: p.uv + (q.uv - p.uv) * s, color: lerp(p.color, q.color, s) });
            mesh.vertices.len() as u32 - 1
        };
        let ab = if db == 0.0 { b } else { cut(mesh, a, b, da, db) };
        let ac = if dc == 0.0 { c } else { cut(mesh, a, c, da, dc) };
        indices.extend_from_slice(&[a, ab, ac, ab, b, c, ab, c, ac]);
    }
    mesh.indices = indices;
}

/// Fills `shape` (which must be filled with [`Color32::WHITE`] and have no stroke) with
/// gradient `g` laid over the box `gradient_box` (CSS: the element's border box). Uses egui's
/// tessellator (so edges are anti-aliased like every other shape), splits the mesh at every
/// stop and recolours each vertex: exact for any angle and stop count.
pub fn fill_gradient(painter: &Painter, shape: Shape, gradient_box: Rect, g: &Gradient) {
    if !gradient_box.expand(2.0).intersects(painter.clip_rect()) {
        return;
    }
    painter.add(gradient_shape(painter, shape, gradient_box, g));
}

/// [`fill_gradient`] as a `Shape` (a mesh), for `painter.set(slot, ..)` / `Shape::Vec` layering.
/// `painter` only supplies pixels-per-point and tessellation options.
pub fn gradient_shape(painter: &Painter, shape: Shape, gradient_box: Rect, g: &Gradient) -> Shape {
    let stops = g.stops();
    let is_solid = stops.len() == 1 || stops.iter().all(|s| s.color == stops[0].color);
    let flat_mode = super::fx::flat(painter.ctx());
    if is_solid || flat_mode {
        let color = if is_solid { stops[0].color } else { g.at(0.5) };
        if let Shape::Rect(mut r) = shape {
            r.fill = color;
            return Shape::Rect(r);
        }
        let mut mesh = Mesh::default();
        tessellator(painter).tessellate_shape(shape, &mut mesh);
        for vertex in &mut mesh.vertices {
            vertex.color = color.gamma_multiply(vertex.color.a() as f32 / 255.0);
        }
        return Shape::mesh(mesh);
    }
    let mut mesh = Mesh::default();
    tessellator(painter).tessellate_shape(shape, &mut mesh);
    let d = g.direction();
    let len = ((gradient_box.width() * d.x).abs() + (gradient_box.height() * d.y).abs()).max(1e-6);
    let inv_len = 1.0 / len;
    let c = gradient_box.center();
    for s in stops {
        if s.pos > 0.0 && s.pos < 1.0 {
            let k = s.pos;
            split_mesh(&mut mesh, &|p: Pos2| (p - c).dot(d) * inv_len + 0.5 - k);
        }
    }
    for v in &mut mesh.vertices {
        let coverage = v.color.a() as f32 / 255.0;
        let t = (v.pos - c).dot(d) * inv_len + 0.5;
        v.color = g.at(t).gamma_multiply(coverage);
    }
    Shape::mesh(mesh)
}

/// A rounded rectangle filled with `g` (`background: var(--fill-grad)` + `border-radius`).
pub fn gradient_rect(painter: &Painter, rect: Rect, radius: impl Into<CornerRadius>, g: &Gradient) {
    painter.add(gradient_rect_shape(painter, rect, radius, g));
}

/// [`gradient_rect`] as a `Shape`.
pub fn gradient_rect_shape(painter: &Painter, rect: Rect, radius: impl Into<CornerRadius>, g: &Gradient) -> Shape {
    let radius = radius.into();
    let stops = g.stops();
    let is_solid = stops.len() == 1 || stops.iter().all(|s| s.color == stops[0].color);
    let flat_mode = super::fx::flat(painter.ctx());
    if is_solid || flat_mode {
        let color = if is_solid { stops[0].color } else { g.at(0.5) };
        return Shape::Rect(RectShape::filled(rect, radius, color));
    }
    // Fast zero-Tessellator path for 2-stop 0..1 rounded-rect gradients (~98% of UI calls).
    if stops.len() == 2 && stops[0].pos <= 0.0 && stops[1].pos >= 1.0 && rect.is_positive() {
        return fast_two_stop_rrect(painter, rect, radius, g, stops[0].color, stops[1].color);
    }
    gradient_shape(painter, Shape::Rect(RectShape::filled(rect, radius, WHITE)), rect, g)
}

/// Direct feathered rounded-rect mesh for a 2-stop linear gradient (no `Tessellator` or scratch
/// buffers, sharing the interior vertices between the fan and the 1 px AA feather strip).
fn fast_two_stop_rrect(
    painter: &Painter,
    rect: Rect,
    cr: CornerRadius,
    g: &Gradient,
    c0: Color32,
    c1: Color32,
) -> Shape {
    let f = 1.0 / painter.pixels_per_point().max(0.5);
    let half_f = f * 0.5;
    let in_rect = rect.shrink(half_f);
    let out_rect = rect.expand(half_f);
    let max_in = (in_rect.width().min(in_rect.height()) * 0.5).max(0.0);
    let max_out = (out_rect.width().min(out_rect.height()) * 0.5).max(0.0);
    let raw = [f32::from(cr.nw), f32::from(cr.ne), f32::from(cr.se), f32::from(cr.sw)];
    let max_r = raw[0].max(raw[1]).max(raw[2]).max(raw[3]).min(max_out);
    let seg = if max_r <= 0.5 { 1 } else { ((max_r.sqrt() * 1.4).ceil() as usize).clamp(3, 7) };

    let d = g.direction();
    let inv_len = 1.0 / ((rect.width() * d.x).abs() + (rect.height() * d.y).abs()).max(1e-6);
    let center = rect.center();

    let in_r = raw.map(|r| if r > 0.0 { (r - half_f).clamp(0.0, max_in) } else { 0.0 });
    let out_r = raw.map(|r| if r > 0.0 { (r + half_f).clamp(0.0, max_out) } else { 0.0 });
    let corners_in = [
        (pos2(in_rect.left() + in_r[0], in_rect.top() + in_r[0]), in_r[0], 180.0f32),
        (pos2(in_rect.right() - in_r[1], in_rect.top() + in_r[1]), in_r[1], 270.0),
        (pos2(in_rect.right() - in_r[2], in_rect.bottom() - in_r[2]), in_r[2], 0.0),
        (pos2(in_rect.left() + in_r[3], in_rect.bottom() - in_r[3]), in_r[3], 90.0),
    ];
    let corners_out = [
        (pos2(out_rect.left() + out_r[0], out_rect.top() + out_r[0]), out_r[0]),
        (pos2(out_rect.right() - out_r[1], out_rect.top() + out_r[1]), out_r[1]),
        (pos2(out_rect.right() - out_r[2], out_rect.bottom() - out_r[2]), out_r[2]),
        (pos2(out_rect.left() + out_r[3], out_rect.bottom() - out_r[3]), out_r[3]),
    ];

    let est_n: usize = raw.iter().map(|&r| if r > 0.5 { seg + 1 } else { 1 }).sum();
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(est_n * 2);
    mesh.indices.reserve(est_n * 9);

    let mut push_pair = |p_in: Pos2, p_out: Pos2| {
        let t = (p_in - center).dot(d) * inv_len + 0.5;
        mesh.colored_vertex(p_in, lerp(c0, c1, t));
        mesh.colored_vertex(p_out, T);
    };

    for i in 0..4 {
        let (ci, ri, start_deg) = corners_in[i];
        let (co, ro) = corners_out[i];
        if raw[i] > 0.5 {
            for k in 0..=seg {
                let a = (start_deg + 90.0 * k as f32 / seg as f32).to_radians();
                let dir = vec2(a.cos(), a.sin());
                push_pair(ci + dir * ri, co + dir * ro);
            }
        } else {
            push_pair(ci, co);
        }
    }

    let n = (mesh.vertices.len() / 2) as u32;
    if n >= 3 {
        for i in 1..(n - 1) {
            mesh.add_triangle(0, 2 * i, 2 * (i + 1));
        }
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b, c, d_idx) = (2 * i, 2 * i + 1, 2 * j, 2 * j + 1);
        mesh.add_triangle(a, b, d_idx);
        mesh.add_triangle(a, d_idx, c);
    }
    Shape::mesh(mesh)
}

/// A circle filled with `g` (gradient box = the circle's bounding square).
pub fn gradient_circle(painter: &Painter, center: Pos2, radius: f32, g: &Gradient) {
    let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    fill_gradient(painter, Shape::circle_filled(center, radius, WHITE), rect, g);
}

/// A stroke coloured by `g` over `gradient_box` (gradient borders, rings): use with
/// `Shape::Path`/`PathShape::line` etc. Colours are sampled per tessellated vertex, so give
/// curved paths enough points.
pub fn gradient_stroke(width: f32, gradient_box: Rect, g: Gradient) -> PathStroke {
    PathStroke::new_uv(width, move |_bbox, p| g.color_at(gradient_box, p))
}

/// Points of a rounded rect outline (clockwise from the top-right corner), for gradient
/// borders: `painter.add(PathShape::closed_line(rounded_rect_points(r, 14.0), gradient_stroke(..)))`.
pub fn rounded_rect_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let mut pts = Vec::with_capacity(4 * 13);
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -90.0f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    for (c, start) in corners {
        for k in 0..=12 {
            let a = (start + k as f32 * 90.0 / 12.0).to_radians();
            pts.push(c + vec2(a.cos(), a.sin()) * r);
        }
    }
    pts
}

// ---------------------------------------------------------------------------------------------
// The token set

// ---------------------------------------------------------------------------------------------
// Text

/// One line of text in a typography role (`ui::typography`).
pub fn galley(ui: &Ui, text: &str, style: TextStyle, colour: Color32) -> Arc<Galley> {
    style.galley(ui, text, colour)
}

/// One line of text, cut with an ellipsis at `max_w`.
pub fn one_line(ui: &Ui, text: &str, style: TextStyle, colour: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = style.job(text, colour, f32::INFINITY);
    job.wrap.max_width = max_w.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.fonts_mut(|f| f.layout_job(job))
}

#[derive(Clone, Default)]
struct PathTailCache(Arc<Mutex<HashMap<u64, Arc<Galley>>>>);

/// Keeps the end of a path when it runs out of room (`…\Projects\acrux-ai`).
pub fn path_tail(ui: &Ui, path: &str, style: TextStyle, colour: Color32, width: f32) -> Arc<Galley> {
    let width_q = (width * 2.0).round() as i32;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (
        path,
        style.family,
        style.weight,
        style.size.to_bits(),
        style.tracking_em.to_bits(),
        style.line_height.map(f32::to_bits),
        colour,
        width_q,
        ui.ctx().pixels_per_point().to_bits(),
        fonts::generation(),
    )
        .hash(&mut hasher);
    let key = hasher.finish();
    let cache = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<PathTailCache>(egui::Id::unique("acrux-path-tail-cache"))
            .clone()
    });
    if let Some(hit) = cache.0.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned() {
        return hit;
    }

    let result = {
        let full = galley(ui, path, style, colour);
        if full.size().x <= width {
            full
        } else {
            let starts: Vec<_> = path.char_indices().map(|(index, _)| index).collect();
            let suffix = |start| format!("…{}", &path[start..]);
            let first = starts.partition_point(|&start| galley(ui, &suffix(start), style, colour).size().x > width);
            one_line(ui, &suffix(starts.get(first).copied().unwrap_or(path.len())), style, colour, width)
        }
    };
    let mut map = cache.0.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= 256 {
        map.clear();
    }
    map.insert(key, result.clone());
    result
}

/// A galley with its left edge at `x`, centred on `cy`.
pub fn text_left(painter: &Painter, g: Arc<Galley>, x: f32, cy: f32, colour: Color32) {
    let y = cy - g.size().y / 2.0;
    painter.galley(pos2(x, y).round(), g, colour);
}

/// Gradient-filled text: the galley's glyph mesh recoloured by `g` over the text box. Lay the
/// galley out in white.
pub fn gradient_text(painter: &Painter, pos: Pos2, galley: Arc<Galley>, g: &Gradient) {
    let size = galley.size();
    let area = Rect::from_min_size(pos, size);
    if super::fx::flat(painter.ctx()) {
        painter.galley_with_override_text_color(pos.round(), galley, g.at(0.5));
        return;
    }
    let font_tex = painter.fonts(|f| f.font_image_size());
    let opts = painter.ctx().tessellation_options(|o| *o);
    let mut tess = Tessellator::new(painter.pixels_per_point(), opts, font_tex, Vec::new());
    let mut mesh = Mesh::default();
    let pos = pos.round();
    tess.tessellate_text(&TextShape::new(pos, galley, Color32::WHITE), &mut mesh);
    let d = g.direction();
    let inv_len = 1.0 / ((area.width() * d.x).abs() + (area.height() * d.y).abs()).max(1e-6);
    let c = area.center();
    for v in &mut mesh.vertices {
        let coverage = v.color.a() as f32 / 255.0;
        let t = (v.pos - c).dot(d) * inv_len + 0.5;
        v.color = g.at(t).gamma_multiply(coverage);
    }
    painter.add(Shape::mesh(mesh));
}

/// `hsl(h s l)` (hue in degrees, wraps; s and l in 0..=1).
pub fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let h = h.rem_euclid(360.0) / 360.0;
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let ch = |mut t: f32| {
        t = t.rem_euclid(1.0);
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Color32::from_rgb(ch(h + 1.0 / 3.0), ch(h), ch(h - 1.0 / 3.0))
}

#[test]
fn busy_terminal_gradient_preserves_all_five_stops() {
    let stops = [(0.0, T), (0.35, Color32::RED), (0.5, WHITE), (0.65, Color32::BLUE), (1.0, T)];
    let gradient = Gradient::new(90.0, &stops);
    for (position, color) in stops {
        assert_eq!(gradient.at(position), color);
    }
}
