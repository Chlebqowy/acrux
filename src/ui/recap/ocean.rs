//! The deep sea behind the Codex Recap: Codex's own scenes (codex-rs/tui/src/recap/ocean, tag
//! rust-v0.179.0, Apache-2.0, Copyright 2025 OpenAI). Changed for Naron and Acrux: Codex paints
//! 320 × 144 terminal pixels; here the same shapes are drawn with soft edges at any size, for any
//! window shape, in bands on several threads. The poses and colours are unchanged.
//!
//! Scene coordinates stay Codex's: x to 320, y to 144, a unit of y being 4/3 as tall as one of x.

mod colony;
mod jelly;
mod rays;

type Point = (f32, f32);
type Color = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Opening,
    Rays,
    Bells,
    Model,
    Colony,
    Curl,
    Farewell,
}

/// The part of the scene that is on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    width: usize,
    height: usize,
    /// The scene's point in the top left corner.
    origin: Point,
    /// Pixels per scene unit.
    scale: Point,
    /// Words go under the animals instead of left of them.
    pub tall: bool,
}

impl View {
    /// Wide windows keep Codex's framing, with more water on the left when there is room. Tall ones
    /// follow the animals, with water above and below.
    pub fn new(width: usize, height: usize) -> Self {
        let (width, height) = (width.max(8), height.max(8));
        let (w, h) = (width as f32, height as f32);
        let tall = w < h * 1.3;
        let (across, origin) = if tall {
            let across = 184_f32.max(200. * (4. / 3.) * w / h);
            let down = across * h / w * 0.75;
            (across, (232. - across / 2., 74. - 0.37 * down))
        } else {
            let across = 192. * w / h;
            (across, (320. - across, 0.))
        };
        let x = w / across;
        Self { width, height, origin, scale: (x, x * 4. / 3.), tall }
    }

    fn rows(&self) -> f32 {
        self.height as f32 / self.scale.1
    }

    fn columns(&self) -> f32 {
        self.width as f32 / self.scale.0
    }
}

/// One band of the picture, full width.
struct Canvas {
    view: View,
    /// First row of the band, and the row after its last.
    top: usize,
    bottom: usize,
    pixels: Vec<[f32; 3]>,
    /// Coverage of the shape being drawn.
    cover: Vec<f32>,
}

impl Canvas {
    /// The pixels between two scene coordinates.
    fn columns(&self, from: f32, to: f32) -> std::ops::Range<usize> {
        let at = |x: f32| (x - self.view.origin.0) * self.view.scale.0;
        // Saturating casts clip negatives.
        at(from).floor() as usize..(at(to).ceil() as usize).min(self.view.width)
    }

    fn rows(&self, from: f32, to: f32) -> std::ops::Range<usize> {
        let at = |y: f32| (y - self.view.origin.1) * self.view.scale.1;
        (at(from).floor() as usize).max(self.top)..(at(to).ceil() as usize).min(self.bottom)
    }

    fn x(&self, col: usize) -> f32 {
        self.view.origin.0 + (col as f32 + 0.5) / self.view.scale.0
    }

    fn y(&self, row: usize) -> f32 {
        self.view.origin.1 + (row as f32 + 0.5) / self.view.scale.1
    }

    /// The width of a soft edge, in scene units: a pixel, but never coarser than Codex's.
    fn edge(&self) -> f32 {
        (1.2 / self.view.scale.0).clamp(0.3, 1.)
    }

    fn blend(&mut self, col: usize, row: usize, color: Color, alpha: f32) {
        let i = (row - self.top) * self.view.width + col;
        for (dest, src) in self.pixels[i].iter_mut().zip(color) {
            *dest += (f32::from(src) - *dest) * alpha;
        }
    }

    fn glow(&mut self, (x, y): Point, r: f32, color: Color, alpha: f32) {
        let cols = self.columns(x - r, x + r);
        for row in self.rows(y - r, y + r) {
            let dy = (self.y(row) - y).powi(2);
            for col in cols.clone() {
                let d = ((self.x(col) - x).powi(2) + dy) / (r * r);
                if d < 1. {
                    self.blend(col, row, color, alpha * (1. - d).powi(2));
                }
            }
        }
    }

    /// A line through `path`: `profile` turns the squared distance from it into coverage. Corners
    /// don't get brighter.
    fn stroke(&mut self, path: &[Point], reach: f32, color: Color, alpha: f32, profile: impl Fn(f32) -> f32) {
        let mut area = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for &(x, y) in path {
            area = [area[0].min(x), area[1].min(y), area[2].max(x), area[3].max(y)];
        }
        let cols = self.columns(area[0] - reach, area[2] + reach);
        let rows = self.rows(area[1] - reach, area[3] + reach);
        if cols.is_empty() || rows.is_empty() || alpha <= 0. {
            return;
        }
        let wide = cols.len();
        let mut cover = std::mem::take(&mut self.cover);
        cover.clear();
        cover.resize(wide * rows.len(), 0.);
        for pair in path.windows(2) {
            let ((x, y), (ex, ey)) = (pair[0], pair[1]);
            let (dx, dy) = (ex - x, ey - y);
            let square = dx * dx + dy * dy;
            let inv = if square == 0. { 0. } else { square.recip() };
            let xs = self.columns(x.min(ex) - reach, x.max(ex) + reach);
            for row in self.rows(y.min(ey) - reach, y.max(ey) + reach) {
                let py = self.y(row) - y;
                let line = &mut cover[(row - rows.start) * wide..][..wide];
                for col in xs.clone() {
                    let px = self.x(col) - x;
                    let at = ((px * dx + py * dy) * inv).clamp(0., 1.);
                    let d = (px - at * dx).powi(2) + (py - at * dy).powi(2);
                    if d < reach * reach {
                        let slot = &mut line[col - cols.start];
                        *slot = slot.max(profile(d));
                    }
                }
            }
        }
        self.paint_cover(&cover, cols, rows, color, alpha);
        self.cover = cover;
    }

    fn paint_cover(&mut self, cover: &[f32], cols: std::ops::Range<usize>, rows: std::ops::Range<usize>, color: Color, alpha: f32) {
        for (line, row) in cover.chunks_exact(cols.len()).zip(rows) {
            for (&c, col) in line.iter().zip(cols.clone()) {
                if c > 0. {
                    self.blend(col, row, color, (alpha * c).min(1.));
                }
            }
        }
    }

    fn line(&mut self, path: &[Point], color: Color, alpha: f32) {
        const R: f32 = 1.1;
        self.stroke(path, R, color, alpha, |d| (1. - d / (R * R)).powi(2));
    }

    /// An even-odd polygon.
    fn fill(&mut self, points: &[Point], color: Color, alpha: f32) {
        const LINES: usize = 3;
        let mut area = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for &(x, y) in points {
            area = [area[0].min(x), area[1].min(y), area[2].max(x), area[3].max(y)];
        }
        let cols = self.columns(area[0], area[2]);
        let rows = self.rows(area[1], area[3]);
        if cols.is_empty() || rows.is_empty() || alpha <= 0. {
            return;
        }
        let mut cover = std::mem::take(&mut self.cover);
        let mut hits: Vec<f32> = Vec::new();
        let (origin, scale) = (self.view.origin, self.view.scale);
        for row in rows {
            cover.clear();
            cover.resize(cols.len(), 0.);
            for part in 0..LINES {
                let scan = origin.1 + (row as f32 + (part as f32 + 0.5) / LINES as f32) / scale.1;
                hits.clear();
                for (&(x1, y1), &(x2, y2)) in points.iter().zip(points.iter().cycle().skip(1)) {
                    if (y1 > scan) != (y2 > scan) {
                        let x = x1 + (x2 - x1) * (scan - y1) / (y2 - y1);
                        hits.push((x - origin.0) * scale.0 - cols.start as f32);
                    }
                }
                hits.sort_unstable_by(f32::total_cmp);
                for &[from, to] in hits.as_chunks::<2>().0 {
                    let (a, b) = (from.max(0.), to.min(cols.len() as f32));
                    let (first, last) = (a.floor() as usize, b.ceil() as usize);
                    for (col, slot) in cover.iter_mut().enumerate().take(last).skip(first) {
                        *slot += (b.min(col as f32 + 1.) - a.max(col as f32)).max(0.) / LINES as f32;
                    }
                }
            }
            self.paint_cover(&cover, cols.clone(), row..row + 1, color, alpha);
        }
        self.cover = cover;
    }

    /// The water: light from the surface in slow beams. Smooth, so it is worked out on a coarse grid.
    fn water(&mut self, scene: Scene, t: f32) {
        const STEP: usize = 4;
        let sun = match scene {
            Scene::Opening | Scene::Rays | Scene::Farewell => 1.,
            Scene::Colony | Scene::Curl => 0.27,
            Scene::Bells | Scene::Model => 0.13,
        };
        let view = self.view;
        // Tall windows show more rows than the scene has: the light reaches further down.
        let stretch = if view.tall { 144. * 1.25 / view.rows() } else { 1. };
        let light = |col: usize, row: usize| {
            let x = view.origin.0 + col as f32 / view.scale.0;
            let y = row as f32 / view.scale.1 * stretch;
            let ambient = (-y / 81.).exp();
            let u = (x - 188.) / (73. + 1.14 * y);
            let beam = (21. * u + 0.47 * t + (8. * u - t * 0.3).sin()).cos().max(0.).powi(5);
            let wave = (x * 0.09 + y * 0.68 + t * 0.77 + 1.4 * (x * 0.046 - y * 0.2 - t * 0.35).sin()).sin();
            let glow = (-u * u * 0.9).exp();
            let light = sun * ambient * (0.44 + 0.56 * glow + beam * 0.44 + wave.max(0.) * (-y / 12.).exp());
            [3. + 44. * light, 13. + 113. * light, 26. + 93. * light + ambient * 13.]
        };
        let across = view.width / STEP + 2;
        let line = |row: usize| (0..across).map(|c| light(c * STEP, row)).collect::<Vec<[f32; 3]>>();
        let mut at = self.top / STEP;
        let (mut above, mut below) = (line(at * STEP), line((at + 1) * STEP));
        for row in self.top..self.bottom {
            if row / STEP != at {
                at = row / STEP;
                above = std::mem::replace(&mut below, line((at + 1) * STEP));
            }
            let v = (row % STEP) as f32 / STEP as f32;
            let start = (row - self.top) * view.width;
            for (col, pixel) in self.pixels[start..start + view.width].iter_mut().enumerate() {
                let (c, u) = (col / STEP, (col % STEP) as f32 / STEP as f32);
                *pixel = std::array::from_fn(|i| {
                    let a = above[c][i] + (above[c + 1][i] - above[c][i]) * u;
                    let b = below[c][i] + (below[c + 1][i] - below[c][i]) * u;
                    a + (b - a) * v
                });
            }
        }
    }

    fn particles(&mut self, t: f32) {
        let (wide, high) = (self.view.columns().max(320.), self.view.rows().max(144.));
        let left = 320_f32.min(self.view.origin.0 + self.view.columns()) - wide;
        let mut seed = 61317u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed as f32 / u32::MAX as f32
        };
        // As dense as Codex's 138 on its picture.
        for _ in 0..(138. * wide * high / (320. * 144.)) as usize {
            let depth = rand();
            let pos = (
                left + (rand() * wide + t * (1. + depth * 5.)) % wide,
                self.view.origin.1 + (rand() * high + t * depth * 2.) % high,
            );
            self.glow(pos, 0.6 + depth * 0.8, [156, 207, 203], 0.18 + 0.5 * depth);
        }
    }

    /// Darker water behind the words.
    fn shade(&mut self) {
        let view = self.view;
        for row in self.top..self.bottom {
            let start = (row - self.top) * view.width;
            let down = ((row as f32 / view.height as f32 - 0.5) / 0.24).clamp(0., 1.);
            for (col, pixel) in self.pixels[start..start + view.width].iter_mut().enumerate() {
                let keep = if view.tall {
                    1. - 0.72 * down * down * (3. - 2. * down)
                } else {
                    0.2 + 0.8 * ((view.origin.0 + col as f32 / view.scale.0 - 80.) / 110.).clamp(0., 1.)
                };
                pixel.iter_mut().for_each(|c| *c *= keep);
            }
        }
    }
}

fn bezier(handles: &[Point]) -> Vec<Point> {
    let mut path = vec![handles[0]];
    for p in handles.windows(4).step_by(3) {
        for i in 1..=10 {
            let t = i as f32 / 10.;
            let u = 1. - t;
            let weights = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
            let mut point = (0., 0.);
            for (&(x, y), w) in p.iter().zip(weights) {
                point.0 += x * w;
                point.1 += y * w;
            }
            path.push(point);
        }
    }
    path
}

fn band(scene: Scene, t: f32, progress: f32, view: View, top: usize, bottom: usize) -> Vec<[f32; 3]> {
    let mut canvas = Canvas { view, top, bottom, pixels: vec![[0.; 3]; view.width * (bottom - top)], cover: Vec::new() };
    let c = &mut canvas;
    c.water(scene, t);
    match scene {
        Scene::Rays => rays::paint(c, t),
        Scene::Bells => {
            let group = [(300., 24., 10.), (288., 43., 15.), (269., 55., 21.), (240., 74., 25.), (268., 99., 49.)];
            for (i, (x, y, r)) in group.into_iter().enumerate() {
                let clock = t + i as f32 * 1.44;
                let at = (x - 26. * progress, y - 26. * progress + 1.7 * clock.sin());
                jelly::paint(c, at, r, clock, 0.27 + 0.18 * i as f32);
            }
        }
        Scene::Model => jelly::paint(c, (237. + 4. * t.sin(), 67. - 9. * progress), /*r*/ 55., t, /*light*/ 1.),
        Scene::Colony => colony::paint(c, f64::from(t)),
        Scene::Curl => colony::curl::paint(c, f64::from(t)),
        Scene::Opening | Scene::Farewell => {}
    }
    c.particles(t);
    c.shade();
    canvas.pixels
}

/// A scene at `t` seconds, `progress` (0 to 1) through its card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub scene: Scene,
    pub t: f32,
    pub progress: f32,
}

/// Paints `shot`, mixed with the one before it: `(before, how much of `shot`)`.
pub fn render(shot: Shot, fade: Option<(Shot, f32)>, view: View, threads: usize) -> egui::ColorImage {
    // Small bands: the animals fill only some of them, and every thread takes the next free one.
    let rows = (view.height / (threads.max(1) * 4)).max(16);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut pixels = vec![egui::Color32::BLACK; view.width * view.height];
    let bands: Vec<_> = pixels.chunks_mut(rows * view.width).map(|b| std::sync::Mutex::new(Some(b))).collect();
    let work = || {
        loop {
            let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(slot) = bands.get(index) else { return };
            let Some(out) = slot.lock().ok().and_then(|mut band| band.take()) else { continue };
            let (top, bottom) = (index * rows, index * rows + out.len() / view.width);
            let new = band(shot.scene, shot.t, shot.progress, view, top, bottom);
            let old = fade.map(|(old, mix)| (band(old.scene, old.t, old.progress, view, top, bottom), mix));
            for (i, (to, from)) in out.iter_mut().zip(&new).enumerate() {
                let [r, g, b] = old.as_ref().map_or(*from, |(old, mix)| std::array::from_fn(|c| old[i][c] + (from[c] - old[i][c]) * mix));
                *to = egui::Color32::from_rgb(r.round() as u8, g.round() as u8, b.round() as u8);
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads.max(1) {
            // Without another thread, this one paints it all.
            let _ = std::thread::Builder::new().spawn_scoped(scope, work);
        }
        work();
    });
    drop(bands);
    egui::ColorImage::new([view.width, view.height], pixels)
}
