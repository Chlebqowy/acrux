//! Notched work-surface polygon, frost/wash fill, anti-aliased border ring, and per-band shape
//! clipping so the editor's border and surface route cleanly around floating mode-guide popups.

use std::collections::VecDeque;
use std::f32::consts::FRAC_PI_2;

use egui::layers::{LayerId, ShapeIdx};
use egui::{Color32, Context, Mesh, Painter, Pos2, Rect, Shape, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::{Frost, Fx, feather, strip, work_surface_in};
use crate::ui::style::Tokens;
use crate::ui::style::alpha;

#[cfg(test)]
const RADIUS: f32 = 14.0;
/// Segments per 90° rounded corner arc (convex or concave).
const ARC_SEG: usize = 10;
/// Minimum unobstructed strip width/height before snapping a cutout to the outer edge.
const MIN_STRIP: f32 = 24.0;
/// Snap nearby cutout edges within this many points to avoid micro-steps.
const STEP_SNAP: f32 = 6.0;
/// Preferred minimum dimensions when picking a shrunk rectangle over thin slivers.
const MIN_SHRUNK_W: f32 = 180.0;
const MIN_SHRUNK_H: f32 = 64.0;

/// How panes adjust around floating mode-guide cards.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GuideFit {
    /// Morph the pane's border and wrap content around the floating guide cards.
    #[default]
    Morph,
    /// Shrink the pane into the largest clean rectangle clear of the floating guide cards.
    Shrink,
}

impl GuideFit {
    pub const fn toggled(self) -> Self {
        match self {
            Self::Morph => Self::Shrink,
            Self::Shrink => Self::Morph,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Morph => "Morph",
            Self::Shrink => "Shrink",
        }
    }
}

/// Result of laying out a notched work surface.
#[derive(Debug, Clone)]
pub struct NotchedSurface {
    /// Clockwise minimal rectilinear outer boundary vertices (empty when unnotched).
    verts: Vec<Pos2>,
    /// Axis-aligned interior rectangles (inset 1 px from every outer edge, flush on shared seams)
    /// that partition the interior for GPU scissor-rect clipping.
    pub bands: Vec<Rect>,
    /// Bounding box of [`Self::bands`], where pane content should be laid out.
    pub inner: Rect,
}

struct CutoutGrid {
    xs: Vec<f32>,
    ys: Vec<f32>,
    inside: Vec<Vec<bool>>,
}

fn build_cutout_grid(surface: Rect, cutouts: &[Rect], margin: f32) -> Option<CutoutGrid> {
    if !surface.is_positive() || cutouts.is_empty() {
        return None;
    }

    // 1. Expand cutouts by `margin`, clip to `surface`, snap edges near `surface` bounds.
    let mut rects: Vec<Rect> = cutouts
        .iter()
        .filter_map(|c| {
            let mut r = c.expand(margin).intersect(surface);
            if r.width() <= 0.5 || r.height() <= 0.5 {
                return None;
            }
            if r.min.x - surface.left() < MIN_STRIP {
                r.min.x = surface.left();
            }
            if surface.right() - r.max.x < MIN_STRIP {
                r.max.x = surface.right();
            }
            if r.min.y - surface.top() < MIN_STRIP {
                r.min.y = surface.top();
            }
            if surface.bottom() - r.max.y < MIN_STRIP {
                r.max.y = surface.bottom();
            }
            Some(r)
        })
        .collect();
    if rects.is_empty() {
        return None;
    }

    // Snap close edges between cutouts so adjacent cards of near-equal size don't make a tiny step.
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            if (rects[i].max.y - rects[j].max.y).abs() < STEP_SNAP {
                let y = rects[i].max.y.max(rects[j].max.y);
                rects[i].max.y = y;
                rects[j].max.y = y;
            }
            if (rects[i].min.y - rects[j].min.y).abs() < STEP_SNAP {
                let y = rects[i].min.y.min(rects[j].min.y);
                rects[i].min.y = y;
                rects[j].min.y = y;
            }
            if (rects[i].min.x - rects[j].min.x).abs() < STEP_SNAP {
                let x = rects[i].min.x.min(rects[j].min.x);
                rects[i].min.x = x;
                rects[j].min.x = x;
            }
            if (rects[i].max.x - rects[j].max.x).abs() < STEP_SNAP {
                let x = rects[i].max.x.max(rects[j].max.x);
                rects[i].max.x = x;
                rects[j].max.x = x;
            }
        }
    }

    // 2. Coordinate-compressed grid over critical X/Y coordinates.
    let mut xs = vec![surface.left(), surface.right()];
    let mut ys = vec![surface.top(), surface.bottom()];
    for r in &rects {
        xs.push(r.min.x);
        xs.push(r.max.x);
        ys.push(r.min.y);
        ys.push(r.max.y);
    }
    dedup_coords(&mut xs);
    dedup_coords(&mut ys);
    let nx = xs.len().saturating_sub(1);
    let ny = ys.len().saturating_sub(1);
    if nx == 0 || ny == 0 {
        return None;
    }

    let mut inside = vec![vec![false; ny]; nx];
    for (ix, col) in inside.iter_mut().enumerate() {
        let cx = 0.5 * (xs[ix] + xs[ix + 1]);
        for (iy, cell) in col.iter_mut().enumerate() {
            let cy = 0.5 * (ys[iy] + ys[iy + 1]);
            let p = pos2(cx, cy);
            *cell = !rects.iter().any(|r| r.contains(p));
        }
    }

    let any_in = inside.iter().flatten().any(|&v| v);
    let all_in = inside.iter().flatten().all(|&v| v);
    if !any_in || all_in {
        return None;
    }
    Some(CutoutGrid { xs, ys, inside })
}

/// Largest axis-aligned rectangle inside `surface` clear of `cutouts` (each expanded by `margin`).
/// Prefers rectangles that meet [`MIN_SHRUNK_W`] × [`MIN_SHRUNK_H`] over thin slivers, falling
/// back to `surface` when nothing overlaps (or everything is covered).
pub fn largest_clear_rect(surface: Rect, cutouts: &[Rect], margin: f32) -> Rect {
    let Some(grid) = build_cutout_grid(surface, cutouts, margin) else {
        return surface;
    };
    let nx = grid.xs.len() - 1;
    let ny = grid.ys.len() - 1;
    let mut best: Option<(u8, f32, Rect)> = None;
    for x0 in 0..nx {
        for x1 in x0..nx {
            let w = grid.xs[x1 + 1] - grid.xs[x0];
            if w < 1.0 {
                continue;
            }
            let mut y0 = 0;
            while y0 < ny {
                if (x0..=x1).all(|ix| grid.inside[ix][y0]) {
                    let mut y1 = y0;
                    while y1 + 1 < ny && (x0..=x1).all(|ix| grid.inside[ix][y1 + 1]) {
                        y1 += 1;
                    }
                    let h = grid.ys[y1 + 1] - grid.ys[y0];
                    // Prefer wide, comfortable rectangles over narrow columns and thin slivers.
                    let tier = if w >= 360.0 && h >= 140.0 {
                        2
                    } else if w >= MIN_SHRUNK_W && h >= MIN_SHRUNK_H {
                        1
                    } else {
                        0
                    };
                    let area = w * h;
                    let rect = Rect::from_min_max(pos2(grid.xs[x0], grid.ys[y0]), pos2(grid.xs[x1 + 1], grid.ys[y1 + 1]));
                    if best.is_none_or(|(bt, ba, _)| tier > bt || (tier == bt && area > ba)) {
                        best = Some((tier, area, rect));
                    }
                    y0 = y1 + 1;
                } else {
                    y0 += 1;
                }
            }
        }
    }
    best.map_or(surface, |(_, _, r)| r)
}

impl NotchedSurface {
    /// Computes the surface according to `fit` (`Morph` notches around cutouts; `Shrink` finds
    /// the largest clean rectangle clear of them).
    pub fn compute_fit(surface: Rect, cutouts: &[Rect], margin: f32, fit: GuideFit) -> Self {
        match fit {
            GuideFit::Morph => Self::compute(surface, cutouts, margin),
            GuideFit::Shrink => Self::compute_shrunk(surface, cutouts, margin),
        }
    }

    /// Shrinks `surface` to the largest clean rectangle clear of `cutouts` (padded by `margin`).
    pub fn compute_shrunk(surface: Rect, cutouts: &[Rect], margin: f32) -> Self {
        let plain = || {
            let inner = surface.shrink(1.0);
            Self { verts: Vec::new(), bands: vec![inner], inner }
        };
        if !surface.is_positive() || cutouts.is_empty() {
            return plain();
        }
        let rect = largest_clear_rect(surface, cutouts, margin);
        if (rect.min - surface.min).length_sq() < 0.25 && (rect.max - surface.max).length_sq() < 0.25 {
            return plain();
        }
        let inner = rect.shrink(1.0);
        if !inner.is_positive() {
            return plain();
        }
        let verts = vec![rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
        Self { verts, bands: vec![inner], inner }
    }

    /// Computes `surface \ ⋃ padded(cutouts)` with `margin` around each cutout.
    /// Falls back to the plain `surface` rectangle when nothing notches it (or everything is covered).
    pub fn compute(surface: Rect, cutouts: &[Rect], margin: f32) -> Self {
        let plain = || {
            let inner = surface.shrink(1.0);
            Self { verts: Vec::new(), bands: vec![inner], inner }
        };
        let Some(CutoutGrid { xs, ys, mut inside }) = build_cutout_grid(surface, cutouts, margin) else {
            return plain();
        };
        let nx = xs.len() - 1;
        let ny = ys.len() - 1;

        // Keep only the largest 4-connected component (by area) so we get one simple polygon.
        keep_largest_component(&mut inside, &xs, &ys);

        // 3. Extract the single clockwise outer boundary polygon.
        let Some(verts) = extract_cw_polygon(&inside, &xs, &ys) else {
            return plain();
        };

        // 4. Build interior clip bands (1 px inset on outer boundary edges, flush on internal seams).
        let mut bands = Vec::new();
        for iy in 0..ny {
            let mut ix = 0;
            while ix < nx {
                if !inside[ix][iy] {
                    ix += 1;
                    continue;
                }
                let above = iy > 0 && inside[ix][iy - 1];
                let below = iy + 1 < ny && inside[ix][iy + 1];
                let start_x = ix;
                while ix + 1 < nx
                    && inside[ix + 1][iy]
                    && (iy > 0 && inside[ix + 1][iy - 1]) == above
                    && (iy + 1 < ny && inside[ix + 1][iy + 1]) == below
                {
                    ix += 1;
                }
                let end_x = ix;
                let left_open = start_x > 0 && inside[start_x - 1][iy];
                let right_open = end_x + 1 < nx && inside[end_x + 1][iy];
                let r = Rect::from_min_max(
                    pos2(
                        xs[start_x] + if left_open { 0.0 } else { 1.0 },
                        ys[iy] + if above { 0.0 } else { 1.0 },
                    ),
                    pos2(
                        xs[end_x + 1] - if right_open { 0.0 } else { 1.0 },
                        ys[iy + 1] - if below { 0.0 } else { 1.0 },
                    ),
                );
                if r.is_positive() {
                    bands.push(r);
                }
                ix += 1;
            }
        }
        if bands.is_empty() {
            return plain();
        }
        let inner = bands.iter().copied().reduce(Rect::union).unwrap_or_else(|| surface.shrink(1.0));
        Self { verts, bands, inner }
    }

    /// True when the surface actually has a custom notched shape (more than a plain rectangle).
    pub fn is_notched(&self) -> bool {
        self.verts.len() > 4
    }

    /// Outer bounding rectangle of the painted surface (equal to the shrunk rectangle in
    /// [`GuideFit::Shrink`] mode, or `fallback` when unnotched).
    pub fn outer(&self, fallback: Rect) -> Rect {
        if self.verts.is_empty() { fallback } else { Rect::from_points(&self.verts) }
    }

    /// Paints the frosted work surface and 1 px custom border following the notched polygon
    /// (or delegates to [`super::work_surface`]'s when unnotched).
    fn paint(&self, painter: &Painter, surface: Rect, colour: Color32, border: Color32, frost: Option<Frost>, fx: Fx) {
        if self.verts.is_empty() {
            work_surface_in(painter, surface, colour, border, frost, fx);
            return;
        }
        if self.verts.len() == 4 {
            let rect = Rect::from_points(&self.verts);
            work_surface_in(painter, rect, colour, border, frost, fx);
            return;
        }

        let radius = super::surface_style(painter).card_radius;
        let f = feather(painter);
        let fill_col = alpha(colour, if frost.is_some() && fx.full() { 0.74 } else { 0.77 });

        // 1. Optional frosted backdrop clipped to the notched polygon.
        if let Some(frost) = frost.filter(|_| fx.full()) {
            let poly = dedup_poly(&rounded_outline(&self.verts, radius, 0.0));
            let tris = ear_clip(&poly);
            if !tris.is_empty() {
                let mut mesh = Mesh::with_texture(frost.texture);
                for &p in &poly {
                    let uv = (p - frost.screen.min) / frost.screen.size();
                    mesh.vertices.push(egui::epaint::Vertex { pos: p, uv: pos2(uv.x, uv.y), color: Color32::WHITE });
                }
                for [a, b, c] in tris {
                    mesh.add_triangle(a, b, c);
                }
                painter.add(Shape::mesh(mesh));
            }
        }

        // 2. Translucent surface wash + outer anti-aliased feather strip.
        let inner_fill = rounded_outline(&self.verts, radius, -f * 0.5);
        let outer_fill = rounded_outline(&self.verts, radius, f * 0.5);
        let mut fill_mesh = Mesh::default();
        let fill_poly = dedup_poly(&inner_fill);
        let tris = ear_clip(&fill_poly);
        for &p in &fill_poly {
            fill_mesh.colored_vertex(p, fill_col);
        }
        for [a, b, c] in tris {
            fill_mesh.add_triangle(a, b, c);
        }
        strip(&mut fill_mesh, &inner_fill, &outer_fill, |_, outside| {
            if outside { Color32::TRANSPARENT } else { fill_col }
        });
        painter.add(Shape::mesh(fill_mesh));

        // 3. Anti-aliased 1 px border ring around the entire notched perimeter.
        if border.a() > 0 {
            let w = 1.0;
            let o2 = rounded_outline(&self.verts, radius, f * 0.5);
            let o1 = rounded_outline(&self.verts, radius, -f * 0.5);
            let i1 = rounded_outline(&self.verts, radius, -w + f * 0.5);
            let i2 = rounded_outline(&self.verts, radius, -w - f * 0.5);
            let mut ring_mesh = Mesh::default();
            strip(&mut ring_mesh, &o1, &o2, |_, out| if out { Color32::TRANSPARENT } else { border });
            strip(&mut ring_mesh, &i1, &o1, |_, _| border);
            strip(&mut ring_mesh, &i2, &i1, |_, inner| if inner { border } else { Color32::TRANSPARENT });
            painter.add(Shape::mesh(ring_mesh));
        }
    }
}

/// Available width for a top toolbar row (`top..top + height`) clear of any overlapping floating
/// `guide_cards` (with `gap` margin), falling back to `area.width()` when narrower than `min_w`.
pub fn toolbar_width(area: Rect, top: f32, height: f32, min_w: f32, guide_cards: &[Rect], gap: f32) -> f32 {
    let right = guide_cards
        .iter()
        .filter(|g| g.top() < top + height && g.bottom() > top)
        .map(|g| g.left() - gap)
        .fold(area.right(), f32::min);
    let clear = right - area.left();
    if clear >= min_w { clear } else { area.width() }
}

/// Paints a work surface adjusted around `cutouts` (each padded by `margin`) according to `fit`,
/// returning the computed [`NotchedSurface`] so the caller can lay out and clip its content.
/// `active` marks the pane in use among several with the accent border.
#[allow(clippy::too_many_arguments)]
pub fn work_surface_fit(
    painter: &Painter,
    surface: Rect,
    t: &Tokens,
    active: bool,
    frost: Option<Frost>,
    fx: Fx,
    cutouts: &[Rect],
    margin: f32,
    fit: GuideFit,
) -> NotchedSurface {
    let notched = NotchedSurface::compute_fit(surface, cutouts, margin, fit);
    let border = if active { t.line } else { t.fx.border };
    notched.paint(painter, surface, t.work.background, border, frost, fx);
    notched
}

/// Paints a work surface notched around `cutouts` (each padded by `margin`), returning the
/// computed [`NotchedSurface`] so the caller can lay out and clip its content inside the border.
#[allow(clippy::too_many_arguments)]
pub fn work_surface_notched(
    painter: &Painter,
    surface: Rect,
    t: &Tokens,
    active: bool,
    frost: Option<Frost>,
    fx: Fx,
    cutouts: &[Rect],
    margin: f32,
) -> NotchedSurface {
    work_surface_fit(painter, surface, t, active, frost, fx, cutouts, margin, GuideFit::Morph)
}

/// Clips all shapes painted in `layer_id` from `start_idx` onwards to the disjoint union of
/// `bands`, preserving exact draw order. No-op when `bands` has <= 1 rect covering everything.
pub fn clip_shapes_to_bands(ctx: &Context, layer_id: LayerId, start_idx: usize, bands: &[Rect]) {
    if bands.is_empty() {
        return;
    }
    ctx.graphics_mut(|g| {
        let list = g.entry(layer_id);
        let end_idx = list.next_idx().0;
        if start_idx >= end_idx {
            return;
        }
        if bands.len() == 1 {
            let band = bands[0];
            for idx in start_idx..end_idx {
                list.mutate_shape(ShapeIdx(idx), |clipped| {
                    let clip = clipped.clip_rect.intersect(band);
                    if clip.is_positive() {
                        clipped.clip_rect = clip;
                    } else {
                        clipped.shape = Shape::Noop;
                    }
                });
            }
            return;
        }

        // Take every shape in `start_idx..end_idx` and re-emit it clipped to each band it hits,
        // preserving exact painter order across all bands.
        let mut taken: Vec<(Rect, Shape)> = Vec::with_capacity(end_idx - start_idx);
        for idx in start_idx..end_idx {
            list.mutate_shape(ShapeIdx(idx), |clipped| {
                let shape = std::mem::replace(&mut clipped.shape, Shape::Noop);
                if !matches!(shape, Shape::Noop) {
                    taken.push((clipped.clip_rect, shape));
                }
            });
        }
        for (orig_clip, shape) in taken {
            let bbox = shape.visual_bounding_rect();
            let hits: Vec<Rect> = bands
                .iter()
                .filter_map(|&band| {
                    let clip = orig_clip.intersect(band);
                    (clip.is_positive() && (!bbox.is_positive() || clip.intersects(bbox))).then_some(clip)
                })
                .collect();
            let mut iter = hits.into_iter().peekable();
            while let Some(clip) = iter.next() {
                if iter.peek().is_some() {
                    list.add(clip, shape.clone());
                } else {
                    list.add(clip, shape);
                    break;
                }
            }
        }
    });
}

fn dedup_coords(coords: &mut Vec<f32>) {
    coords.sort_by(|a, b| a.total_cmp(b));
    let mut out: Vec<f32> = Vec::with_capacity(coords.len());
    for &c in coords.iter() {
        if out.last().is_none_or(|&prev| (c - prev).abs() > 0.5) {
            out.push(c);
        }
    }
    *coords = out;
}

fn keep_largest_component(inside: &mut [Vec<bool>], xs: &[f32], ys: &[f32]) {
    let nx = inside.len();
    let ny = inside[0].len();
    let mut comp = vec![vec![0usize; ny]; nx];
    let mut best_id = 0usize;
    let mut best_area = -1.0f32;
    let mut next_id = 0usize;

    for sx in 0..nx {
        for sy in 0..ny {
            if !inside[sx][sy] || comp[sx][sy] != 0 {
                continue;
            }
            next_id += 1;
            let id = next_id;
            let mut area = 0.0f32;
            let mut q = VecDeque::new();
            comp[sx][sy] = id;
            q.push_back((sx, sy));
            while let Some((x, y)) = q.pop_front() {
                area += (xs[x + 1] - xs[x]) * (ys[y + 1] - ys[y]);
                for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    let (nx2, ny2) = (x as isize + dx, y as isize + dy);
                    if nx2 >= 0 && (nx2 as usize) < nx && ny2 >= 0 && (ny2 as usize) < ny {
                        let (ux, uy) = (nx2 as usize, ny2 as usize);
                        if inside[ux][uy] && comp[ux][uy] == 0 {
                            comp[ux][uy] = id;
                            q.push_back((ux, uy));
                        }
                    }
                }
            }
            if area > best_area {
                best_area = area;
                best_id = id;
            }
        }
    }
    for x in 0..nx {
        for y in 0..ny {
            if comp[x][y] != best_id {
                inside[x][y] = false;
            }
        }
    }
}

/// Extracts the minimal clockwise rectilinear outer boundary from the `inside` grid.
/// Returns `None` if the boundary has multiple disconnected loops (e.g. an interior hole).
fn extract_cw_polygon(inside: &[Vec<bool>], xs: &[f32], ys: &[f32]) -> Option<Vec<Pos2>> {
    let nx = inside.len();
    let ny = inside[0].len();
    let mut edges: Vec<((usize, usize), (usize, usize))> = Vec::new();
    for (ix, col) in inside.iter().enumerate() {
        for (iy, &cell) in col.iter().enumerate() {
            if !cell {
                continue;
            }
            if iy == 0 || !inside[ix][iy - 1] {
                edges.push(((ix, iy), (ix + 1, iy)));
            }
            if ix + 1 == nx || !inside[ix + 1][iy] {
                edges.push(((ix + 1, iy), (ix + 1, iy + 1)));
            }
            if iy + 1 == ny || !inside[ix][iy + 1] {
                edges.push(((ix + 1, iy + 1), (ix, iy + 1)));
            }
            if ix == 0 || !inside[ix - 1][iy] {
                edges.push(((ix, iy + 1), (ix, iy)));
            }
        }
    }
    if edges.is_empty() {
        return None;
    }

    // Start at the top-most, left-most outgoing edge.
    let start_idx = edges
        .iter()
        .enumerate()
        .min_by_key(|&(_, &(a, _))| (a.1, a.0))?
        .0;
    let mut used = vec![false; edges.len()];
    let mut loop_pts: Vec<(usize, usize)> = Vec::with_capacity(edges.len());
    let (start, mut cur) = edges[start_idx];
    let mut prev = start;
    used[start_idx] = true;
    loop_pts.push(start);

    while cur != start {
        loop_pts.push(cur);
        let in_dir = (cur.0 as isize - prev.0 as isize, cur.1 as isize - prev.1 as isize);
        // Prefer right turn (CW outer boundary) if a vertex has 2 outgoing edges (checkerboard pinch).
        let next_idx = edges
            .iter()
            .enumerate()
            .filter(|&(i, &(a, _))| !used[i] && a == cur)
            .min_by_key(|&(_, &(_, b))| {
                let out_dir = (b.0 as isize - cur.0 as isize, b.1 as isize - cur.1 as isize);
                let cross = in_dir.0 * out_dir.1 - in_dir.1 * out_dir.0;
                if cross > 0 { 0u8 } else if cross == 0 { 1 } else { 2 }
            })?
            .0;
        used[next_idx] = true;
        prev = cur;
        cur = edges[next_idx].1;
    }

    // If any boundary edge was left unvisited, there is a hole or second loop -> fall back.
    if used.iter().any(|&u| !u) {
        return None;
    }

    // Merge collinear consecutive edges.
    let m = loop_pts.len();
    let mut minimal = Vec::with_capacity(m);
    for i in 0..m {
        let a = loop_pts[(i + m - 1) % m];
        let b = loop_pts[i];
        let c = loop_pts[(i + 1) % m];
        let collinear = (a.0 == b.0 && b.0 == c.0) || (a.1 == b.1 && b.1 == c.1);
        if !collinear {
            minimal.push(pos2(xs[b.0], ys[b.1]));
        }
    }
    (minimal.len() >= 4).then_some(minimal)
}

/// Samples a rounded outline of clockwise rectilinear polygon `verts`, offset outward by `offset`
/// (negative = inward). Every offset of the same `verts` has identical vertex count and topology.
fn rounded_outline(verts: &[Pos2], radius: f32, offset: f32) -> Vec<Pos2> {
    let n = verts.len();
    let mut pts = Vec::with_capacity(n * (ARC_SEG + 1));
    for i in 0..n {
        let prev = verts[(i + n - 1) % n];
        let v = verts[i];
        let next = verts[(i + 1) % n];
        let d_in = v - prev;
        let d_out = next - v;
        let len_in = d_in.length().max(1e-4);
        let len_out = d_out.length().max(1e-4);
        let u_in = d_in / len_in;
        let u_out = d_out / len_out;
        let r_i = radius.min(len_in * 0.5).min(len_out * 0.5);
        let convex = u_in.x * u_out.y - u_in.y * u_out.x > 0.0;
        let center = (v - u_in * r_i) + u_out * r_i;
        let start_angle = (-u_out.y).atan2(-u_out.x);
        let sweep = if convex { FRAC_PI_2 } else { -FRAC_PI_2 };
        let r_off = if convex { (r_i + offset).max(0.0) } else { (r_i - offset).max(0.0) };
        for k in 0..=ARC_SEG {
            let a = start_angle + sweep * (k as f32 / ARC_SEG as f32);
            pts.push(center + vec2(a.cos(), a.sin()) * r_off);
        }
    }
    pts
}

fn dedup_poly(pts: &[Pos2]) -> Vec<Pos2> {
    let mut out: Vec<Pos2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last().is_none_or(|&prev| (p - prev).length_sq() > 1e-4) {
            out.push(p);
        }
    }
    while out.len() > 2 && (out[0] - *out.last().unwrap()).length_sq() <= 1e-4 {
        out.pop();
    }
    out
}

/// Ear-clipping triangulation of a simple clockwise (Y-down) polygon.
fn ear_clip(poly: &[Pos2]) -> Vec<[u32; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let mut indices: Vec<usize> = (0..n).collect();
    let mut tris = Vec::with_capacity(n - 2);
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let in_tri = |p: Pos2, a: Pos2, b: Pos2, c: Pos2| {
        cross(a, b, p) >= -1e-4 && cross(b, c, p) >= -1e-4 && cross(c, a, p) >= -1e-4
    };

    let mut guard = n * n;
    while indices.len() > 3 && guard > 0 {
        guard -= 1;
        let m = indices.len();
        let mut clipped = false;
        for i in 0..m {
            let ia = indices[(i + m - 1) % m];
            let ib = indices[i];
            let ic = indices[(i + 1) % m];
            let (a, b, c) = (poly[ia], poly[ib], poly[ic]);
            if cross(a, b, c) <= 1e-5 {
                continue;
            }
            let blocked = indices.iter().any(|&id| id != ia && id != ib && id != ic && in_tri(poly[id], a, b, c));
            if !blocked {
                tris.push([ia as u32, ib as u32, ic as u32]);
                indices.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if indices.len() == 3 {
        tris.push([indices[0] as u32, indices[1] as u32, indices[2] as u32]);
    }
    tris
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri_area(poly: &[Pos2], tris: &[[u32; 3]]) -> f32 {
        tris.iter()
            .map(|&[a, b, c]| {
                let (pa, pb, pc) = (poly[a as usize], poly[b as usize], poly[c as usize]);
                ((pb - pa).x * (pc - pa).y - (pb - pa).y * (pc - pa).x).abs() * 0.5
            })
            .sum()
    }

    #[test]
    fn single_top_right_popup_makes_six_vertex_notch() {
        let surface = Rect::from_min_max(pos2(312.0, 90.0), pos2(1128.0, 838.0));
        let switch = Rect::from_min_max(pos2(798.0, 52.0), pos2(1128.0, 308.0));
        let n = NotchedSurface::compute(surface, &[switch], 8.0);
        assert!(n.is_notched());
        assert_eq!(n.verts.len(), 6);
        assert_eq!(n.bands.len(), 3);
        // Top band stops 8 + 1 px left of the popup; bottom bands span the full width.
        assert!((n.bands[0].right() - 789.0).abs() < 0.5);
        assert!((n.bands.last().unwrap().right() - 1127.0).abs() < 0.5);

        let poly = dedup_poly(&rounded_outline(&n.verts, RADIUS, 0.0));
        let tris = ear_clip(&poly);
        let cutout_area = (1128.0 - 790.0) * (316.0 - 90.0);
        let raw_area = surface.width() * surface.height() - cutout_area;
        let corner_loss = (4.0 - std::f32::consts::PI) * RADIUS * RADIUS; // 5 convex - 1 concave = 4 corners
        let expected = raw_area - corner_loss;
        let actual = tri_area(&poly, &tris);
        assert!((actual - expected).abs() < expected * 0.01, "actual {actual} vs expected {expected}");
    }

    #[test]
    fn two_side_by_side_popups_with_different_heights_make_eight_vertex_staircase() {
        let surface = Rect::from_min_max(pos2(312.0, 90.0), pos2(1128.0, 838.0));
        let detail = Rect::from_min_max(pos2(480.0, 52.0), pos2(790.0, 240.0));
        let switch = Rect::from_min_max(pos2(798.0, 52.0), pos2(1128.0, 308.0));
        let n = NotchedSurface::compute(surface, &[detail, switch], 8.0);
        assert!(n.is_notched());
        assert_eq!(n.verts.len(), 8);
        assert!(n.bands.len() >= 3);
        let poly = dedup_poly(&rounded_outline(&n.verts, RADIUS, 0.0));
        let tris = ear_clip(&poly);
        assert!(!tris.is_empty());
        // No vertex lies inside either popup.
        for &p in &poly {
            assert!(!detail.contains(p), "vertex {p:?} inside detail");
            assert!(!switch.contains(p), "vertex {p:?} inside switch");
        }
    }

    #[test]
    fn taller_left_popup_still_produces_simple_polygon() {
        let surface = Rect::from_min_max(pos2(312.0, 90.0), pos2(1128.0, 838.0));
        let detail = Rect::from_min_max(pos2(480.0, 52.0), pos2(790.0, 350.0));
        let switch = Rect::from_min_max(pos2(798.0, 52.0), pos2(1128.0, 290.0));
        let n = NotchedSurface::compute(surface, &[detail, switch], 8.0);
        assert!(n.is_notched());
        let poly = dedup_poly(&rounded_outline(&n.verts, RADIUS, 0.0));
        let tris = ear_clip(&poly);
        assert!(!tris.is_empty());
        for &p in &poly {
            assert!(!detail.contains(p), "vertex {p:?} inside detail");
            assert!(!switch.contains(p), "vertex {p:?} inside switch");
        }
    }

    #[test]
    fn stacked_portrait_popups_produce_clean_notch() {
        let surface = Rect::from_min_max(pos2(12.0, 90.0), pos2(600.0, 838.0));
        let switch = Rect::from_min_max(pos2(280.0, 52.0), pos2(600.0, 308.0));
        let detail = Rect::from_min_max(pos2(320.0, 316.0), pos2(600.0, 500.0));
        let n = NotchedSurface::compute(surface, &[switch, detail], 8.0);
        assert!(n.is_notched());
        assert_eq!(n.verts.len(), 8);
        let poly = dedup_poly(&rounded_outline(&n.verts, RADIUS, 0.0));
        let tris = ear_clip(&poly);
        assert!(!tris.is_empty());
    }

    #[test]
    fn shrink_fit_returns_largest_clean_rectangle_without_notching() {
        let surface = Rect::from_min_max(pos2(312.0, 90.0), pos2(1128.0, 838.0));
        let switch = Rect::from_min_max(pos2(798.0, 52.0), pos2(1128.0, 308.0));
        let s = NotchedSurface::compute_fit(surface, &[switch], 8.0, GuideFit::Shrink);
        assert!(!s.is_notched());
        assert_eq!(s.bands.len(), 1);
        let outer = s.outer(surface);
        assert!(!outer.intersects(switch));
        // Below (816x522 = 425,952) beats left (478x748 = 357,544).
        assert!((outer.top() - 316.0).abs() < 0.5);
        assert!((outer.width() - surface.width()).abs() < 0.5);
    }

    #[test]
    fn shrink_fit_avoids_thin_slivers_in_favour_of_usable_region() {
        let surface = Rect::from_min_max(pos2(312.0, 90.0), pos2(708.0, 790.0));
        let stacked = Rect::from_min_max(pos2(378.0, 52.0), pos2(708.0, 690.0));
        let rect = largest_clear_rect(surface, &[stacked], 8.0);
        // Bottom (396x92) is usable; left sliver (58x700) is too narrow despite slightly larger raw area.
        assert!((rect.top() - 698.0).abs() < 0.5);
        assert!((rect.width() - surface.width()).abs() < 0.5);
    }
}
