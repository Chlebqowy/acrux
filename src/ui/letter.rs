//! The letter from the Claude Code team as a drawn animation: the envelope drops in, its flap
//! opens, the folded sheet slides out, unfolds and writes itself, and it turns over like paper.
//! The words are Claude Code's own (`bridge/news.mjs`); claiming anything stays in Claude Code.
//!
//! Everything is vector shapes and text meshes mapped through [`Sheet`], so it is sharp at any
//! size. The file knows nothing about its app, and Naron and Acrux keep identical copies.

use egui::epaint::{Mesh, PathStroke, Shadow, Vertex};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Color32, FontFamily, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

/// The handwriting face, installed by the app's fonts.
pub const HAND: &str = "letter-hand";

/// What the letter says. Lines as in Claude Code: a blank line starts a paragraph, `---` is the
/// ornament, `[label](https://…)` a link; the front's last paragraph is the signature.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LetterText {
    pub front: String,
    pub back: String,
    /// Label of the button for what is attached; empty without one.
    pub claim: String,
}

/// How much moves: everything, no sparkles, or only the finished letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Full,
    Calm,
    Still,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LetterAct {
    Close,
    /// Claim what is attached (in Claude Code).
    Claim,
    Link(String),
}

/// Paints the row of buttons (label, is the main one); returns the clicked index.
pub type Buttons<'a> = &'a mut dyn FnMut(&mut Ui, &[(&str, bool)]) -> Option<usize>;

// Seconds of the opening.
const LANDED: f32 = 0.70;
const FLAP: (f32, f32) = (0.95, 1.50);
const SLIDE: (f32, f32) = (1.42, 2.10);
const GROW: (f32, f32) = (2.10, 2.85);
const WRITE: f32 = 2.75;
const GLYPHS_PER_SEC: f32 = 42.0;
/// A new paragraph pauses the pen for this many letters.
const PARAGRAPH_PAUSE: f32 = 9.0;
const TURN: f32 = 0.70;

const PAPER: Color32 = Color32::from_rgb(253, 248, 238);
const PAPER_SHADE: Color32 = Color32::from_rgb(243, 233, 215);
const INK: Color32 = Color32::from_rgb(62, 44, 38);
const CLAY: Color32 = Color32::from_rgb(217, 119, 87);
const CLAY_LIGHT: Color32 = Color32::from_rgb(230, 141, 110);
const CLAY_DARK: Color32 = Color32::from_rgb(190, 95, 66);
const CLAY_INSIDE: Color32 = Color32::from_rgb(128, 58, 42);
const LINK: Color32 = Color32::from_rgb(176, 78, 48);
const WAX: Color32 = Color32::from_rgb(150, 47, 40);
const GOLD: Color32 = Color32::from_rgb(244, 200, 120);

/// An open letter.
pub struct LetterView {
    text: LetterText,
    /// When it was opened (egui time); set by the first frame.
    opened: Option<f64>,
    /// The opening was skipped or is over.
    ready: bool,
    back: bool,
    turned_at: Option<f64>,
    buttons_w: f32,
    /// Fixed seconds since opening, for screenshots.
    pub frozen: Option<f32>,
}

impl LetterView {
    pub fn new(text: LetterText) -> Self {
        Self { text, opened: None, ready: false, back: false, turned_at: None, buttons_w: 0.0, frozen: None }
    }

    fn turn(&mut self, now: f64) {
        if !self.text.back.is_empty() {
            self.back = !self.back;
            self.turned_at = Some(now);
        }
    }

    /// Fills `screen` with the letter over a scrim, inside `safe`. Escape is the app's own.
    pub fn show(&mut self, ctx: &egui::Context, screen: Rect, safe: Rect, motion: Motion, buttons: Buttons<'_>) -> Option<LetterAct> {
        let now = ctx.input(|i| i.time);
        let opened = *self.opened.get_or_insert(now);
        let t = self.frozen.unwrap_or((now - opened) as f32);
        self.ready |= motion == Motion::Still;
        let mut act = None;
        egui::Area::new(egui::Id::unique("team-letter"))
            .order(egui::Order::Foreground)
            .kind(egui::UiKind::Modal)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(screen);
                let (_, scrim) = ui.allocate_exact_size(screen.size(), Sense::click());
                let shown = if motion == Motion::Still { 1.0 } else { (t / 0.3).clamp(0.0, 1.0) };
                ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha((218.0 * shown) as u8));

                let page = Page::layout(ui, &self.text, safe);
                let writing = page.front.write_seconds();
                self.ready |= t >= WRITE + writing;
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)) {
                    if self.ready { self.turn(now) } else { self.ready = true }
                }

                let mut hover_link = None;
                if self.ready {
                    let turn = self.turned_at.map_or(1.0, |at| ((now - at) as f32 / TURN).clamp(0.0, 1.0));
                    let turn = if motion == Motion::Still { 1.0 } else { turn };
                    let eased = ease_in_out(turn);
                    let angle = if self.back { eased * PI } else { (1.0 - eased) * PI };
                    let angle = if self.turned_at.is_none() { 0.0 } else { angle };
                    if turn < 1.0 {
                        ctx.request_repaint();
                    }
                    // The sheet rises a little while it turns.
                    let sheet = Sheet { center: page.rect.center() - vec2(0.0, 14.0 * (eased * PI).sin()), size: page.rect.size(), scale: 1.0, turn: angle };
                    page.paint(ui.painter(), &sheet, None);
                    if turn >= 1.0 {
                        let side = if self.back { &page.back } else { &page.front };
                        for (i, (rect, url)) in side.links.iter().enumerate() {
                            let rect = rect.translate(page.rect.min.to_vec2()).expand(6.0);
                            let link = ui.interact(rect, ui.scope_id().with(("letter-link", i)), Sense::click());
                            link.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, url));
                            if link.hovered() {
                                hover_link = Some(());
                            }
                            if link.clicked() {
                                act = Some(LetterAct::Link(url.clone()));
                            }
                        }
                    }
                } else {
                    self.opening(ui.painter(), &page, screen, t, motion);
                    ctx.request_repaint();
                }
                if hover_link.is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                // For screen readers: the whole side at once, whatever is on screen yet.
                let words = if self.back { &self.text.back } else { &self.text.front };
                scrim.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words));

                let row: &[(&str, bool)] = match (self.ready, self.back) {
                    (false, _) => &[("Skip", false)],
                    (true, false) if self.text.back.is_empty() => &[("Close", true)],
                    (true, false) => &[("Turn over", true), ("Close", false)],
                    (true, true) if self.text.claim.is_empty() => &[("Turn back", true), ("Close", false)],
                    (true, true) => &[(self.text.claim.as_str(), true), ("Turn back", false), ("Close", false)],
                };
                let left = safe.center().x - self.buttons_w * 0.5;
                let at = Rect::from_min_size(pos2(left.max(safe.left()), page.rect.bottom() + GAP), vec2(safe.width(), BUTTONS_H));
                let mut clicked = None;
                let drawn = ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::left_to_right(Align::Min)), |ui| {
                    if self.buttons_w <= 0.0 {
                        ui.set_invisible();
                    }
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    clicked = buttons(ui, row);
                });
                let width = drawn.response.rect.width();
                if (width - self.buttons_w).abs() > 0.5 {
                    self.buttons_w = width;
                    ctx.request_discard("Letter buttons changed");
                    ctx.request_repaint();
                }
                match clicked.map(|i| row[i].0) {
                    Some("Skip") => self.ready = true,
                    Some("Close") => act = Some(LetterAct::Close),
                    Some("Turn over" | "Turn back") => self.turn(now),
                    Some(_) => act = Some(LetterAct::Claim),
                    None => {}
                }
                if scrim.clicked() && act.is_none() {
                    if self.ready { self.turn(now) } else { self.ready = true }
                }
            });
        act
    }

    /// The opening at `t` seconds: envelope, sheet, then the writing.
    fn opening(&self, p: &Painter, page: &Page, screen: Rect, t: f32, motion: Motion) {
        let env_w = (page.rect.width() * 0.94).min(400.0).min(page.rect.height() * 1.25);
        let env = vec2(env_w, env_w * 0.64);
        let home = page.rect.center() + vec2(0.0, env.y * 0.18);

        // It falls in, tips over a little and settles.
        let fall = back_out((t / LANDED).clamp(0.0, 1.0));
        let grow = ease_in_out(span(t, GROW));
        let center = home + vec2(0.0, (1.0 - fall) * -(home.y - screen.top() + env.y)) + vec2(0.0, grow * grow * (screen.bottom() - home.y + env.y));
        let tilt = (1.0 - fall) * -0.16 + (t * 9.0).sin() * 0.03 * (1.0 - (t / 1.2).min(1.0));
        let place = Place { center, tilt };
        let open = ease_in_out(span(t, FLAP));
        let slide = ease_out(span(t, SLIDE));

        if grow < 1.0 {
            envelope_back(p, &place, env, open);
        }

        // The sheet, folded in thirds inside the envelope, then growing to the page.
        let folded = env.x * 0.88 / page.rect.width();
        let from = place.at(vec2(0.0, env.y * 0.06 - slide * env.y * 0.72));
        let sheet = Sheet {
            center: from.lerp(page.rect.center(), grow),
            size: page.rect.size(),
            scale: folded + (1.0 - folded) * grow,
            turn: 0.0,
        };
        let unfold = ease_in_out(((grow - 0.4) / 0.6).clamp(0.0, 1.0));
        if open > 0.5 || grow > 0.0 {
            if unfold < 1.0 {
                paint_folded(p, &sheet, tilt * (1.0 - grow), unfold);
            } else {
                page.paint(p, &sheet, Some((t - WRITE).max(0.0) * GLYPHS_PER_SEC));
            }
        }

        if grow < 1.0 {
            envelope_front(p, &place, env, open);
        }
        if motion == Motion::Full {
            sparkles(p, place.at(vec2(0.0, -env.y * 0.1)), env.x, t - FLAP.0);
        }
    }
}

const GAP: f32 = 16.0;
const BUTTONS_H: f32 = 40.0;

// ---- easing ----

fn span(t: f32, (from, to): (f32, f32)) -> f32 {
    ((t - from) / (to - from)).clamp(0.0, 1.0)
}

fn ease_in_out(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// Overshoots a little before it settles.
fn back_out(x: f32) -> f32 {
    let y = x - 1.0;
    1.0 + 2.2 * y * y * y + 1.2 * y * y
}

fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    let f = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * k.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_premultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

// ---- the sheet ----

/// Where the sheet is: page coordinates (from its centre) to the screen, turned about its upright
/// axis with a little perspective.
struct Sheet {
    center: Pos2,
    size: Vec2,
    scale: f32,
    /// 0 = front, π = back.
    turn: f32,
}

impl Sheet {
    fn map(&self, at: Vec2) -> Pos2 {
        let (sin, cos) = self.turn.sin_cos();
        let depth = self.size.x * 2.6;
        let near = depth / (depth - at.x * sin);
        self.center + vec2(at.x * cos * near, at.y * near) * self.scale
    }

    /// The outline of the rectangle `min..max` with corners of radius `r`.
    fn outline(&self, min: Vec2, max: Vec2, r: f32) -> Vec<Pos2> {
        let mut points = Vec::with_capacity(28);
        for (corner, start) in [(vec2(max.x - r, min.y + r), -FRAC_PI_2), (max - vec2(r, r), 0.0), (vec2(min.x + r, max.y - r), FRAC_PI_2), (min + vec2(r, r), PI)] {
            for i in 0..=6 {
                let a = start + FRAC_PI_2 * i as f32 / 6.0;
                points.push(self.map(corner + vec2(a.cos(), a.sin()) * r));
            }
        }
        points
    }
}

fn shadow(p: &Painter, rect: Rect, strength: f32) {
    let shadow = Shadow { offset: [0, 14], blur: 34, spread: 0, color: Color32::from_black_alpha((120.0 * strength) as u8) };
    p.add(shadow.as_shape(rect, 6.0));
}

fn paper(p: &Painter, points: Vec<Pos2>, fill: Color32) {
    p.add(Shape::convex_polygon(points, fill, PathStroke::new(1.0, mix(fill, Color32::from_rgb(150, 120, 90), 0.28))));
}

/// The sheet folded in thirds (`open` 0) up to flat (1): the outer thirds swing up towards the eye.
fn paint_folded(p: &Painter, sheet: &Sheet, tilt: f32, open: f32) {
    let half = sheet.size * 0.5;
    let third = sheet.size.y / 3.0;
    let (sin, cos) = (open * PI).sin_cos();
    let rot = egui::emath::Rot2::from_angle(tilt);
    let at = |v: Vec2| sheet.center + rot * (sheet.map(v) - sheet.center);
    // Swinging from folded over the middle (cos 1) to flat outside (cos -1).
    let reach = third * cos;
    let wide = 1.0 + 0.08 * sin;
    if open > 0.0 {
        shadow(p, Rect::from_two_pos(at(vec2(-half.x, -third * 0.5 + reach.min(0.0))), at(vec2(half.x, third * 0.5 - reach.min(0.0)))), 0.7);
    }
    let middle = [vec2(-half.x, -third * 0.5), vec2(half.x, -third * 0.5), vec2(half.x, third * 0.5), vec2(-half.x, third * 0.5)];
    paper(p, middle.map(at).to_vec(), PAPER);
    for side in [1.0f32, -1.0] {
        let hinge = side * third * 0.5;
        let edge = hinge - side * reach;
        let quad = [vec2(-half.x, hinge), vec2(half.x, hinge), vec2(half.x * wide, edge), vec2(-half.x * wide, edge)];
        let fill = mix(mix(PAPER, PAPER_SHADE, 1.0 - open), Color32::from_rgb(205, 188, 163), sin * 0.55);
        paper(p, quad.map(at).to_vec(), fill);
        // Lines of writing showing through the outer fold, until it opens.
        if side < 0.0 && open < 0.5 {
            for (i, len) in [0.52f32, 0.78, 0.64].into_iter().enumerate() {
                let y = hinge - side * reach * (0.28 + 0.22 * i as f32);
                let line = [at(vec2(-half.x * 0.78, y)), at(vec2(half.x * (-0.78 + 1.56 * len), y))];
                p.line_segment(line, Stroke::new(1.6, INK.gamma_multiply(0.16 * (1.0 - open * 2.0))));
            }
        }
    }
}

// ---- the page ----

struct Block {
    galley: Arc<egui::Galley>,
    /// From the page's top left corner.
    at: Vec2,
}

#[derive(Default)]
struct Side {
    blocks: Vec<Block>,
    /// Centres of ornaments.
    ornaments: Vec<Vec2>,
    /// Where the star after the signature goes.
    star: Option<Vec2>,
    links: Vec<(Rect, String)>,
    height: f32,
}

impl Side {
    fn write_seconds(&self) -> f32 {
        let letters: usize = self.blocks.iter().map(|b| b.galley.job.text.chars().filter(|c| !c.is_whitespace()).count()).sum();
        (letters as f32 + self.blocks.len() as f32 * PARAGRAPH_PAUSE + 6.0) / GLYPHS_PER_SEC
    }
}

struct Page {
    rect: Rect,
    front: Side,
    back: Side,
    font_px: f32,
}

impl Page {
    /// The largest writing with which both sides fit into `safe`, above the buttons.
    fn layout(ui: &Ui, text: &LetterText, safe: Rect) -> Self {
        let room = vec2(safe.width() - 32.0, safe.height() - GAP - BUTTONS_H - 32.0).max(vec2(160.0, 120.0));
        let mut font_px = 27.0f32;
        loop {
            // Low windows get a wide card instead of tiny writing.
            let width = room.x.min(if room.y < 420.0 { font_px * 24.0 } else { font_px * 16.0 }).min(620.0);
            let pad = vec2((width * 0.085).clamp(18.0, 40.0), (room.y * 0.06).clamp(14.0, 38.0));
            let inner = width - pad.x * 2.0;
            let front = side(ui, &text.front, inner, font_px, false);
            let back = side(ui, &text.back, inner, font_px, true);
            let tallest = front.height.max(back.height);
            let height = tallest + pad.y * 2.0;
            if height <= room.y || font_px <= 11.0 {
                let size = vec2(width, height.max((width * 1.12).min(room.y)));
                let area = Rect::from_min_size(safe.min, vec2(safe.width(), safe.height() - GAP - BUTTONS_H));
                let rect = Rect::from_center_size(area.center(), size);
                let place = |mut s: Side| {
                    let by = vec2(pad.x, (size.y - s.height) * 0.5);
                    s.blocks.iter_mut().for_each(|b| b.at += by);
                    s.ornaments.iter_mut().for_each(|o| *o += by);
                    s.links.iter_mut().for_each(|(r, _)| *r = r.translate(by));
                    s.star = s.star.map(|star| star + by);
                    s
                };
                return Self { rect, front: place(front), back: place(back), font_px };
            }
            font_px -= 1.0;
        }
    }

    /// The turned sheet with its writing; `pen`: how many letters are on the paper so far.
    fn paint(&self, p: &Painter, sheet: &Sheet, pen: Option<f32>) {
        let half = sheet.size * 0.5;
        let facing_back = sheet.turn > FRAC_PI_2;
        let edge_on = sheet.turn.sin().abs();
        let outline = sheet.outline(-half, half, 5.0);
        let bounds = Rect::from_points(&outline);
        shadow(p, bounds, 1.0 - 0.45 * edge_on);
        paper(p, outline, mix(PAPER, Color32::from_rgb(214, 198, 174), edge_on * 0.6));
        // The two creases.
        for y in [-half.y / 3.0, half.y / 3.0] {
            let line = |dy: f32| [sheet.map(vec2(-half.x + 1.0, y + dy)), sheet.map(vec2(half.x - 1.0, y + dy))];
            p.line_segment(line(0.0), Stroke::new(1.0, Color32::from_rgba_unmultiplied(150, 120, 90, 34)));
            p.line_segment(line(1.0), Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 150)));
        }
        // The back is seen through the turn: its own left is on the front's right.
        let flip = if facing_back { -1.0 } else { 1.0 };
        let map = |v: Vec2| sheet.map(vec2((v.x - half.x) * flip, v.y - half.y));
        let side = if facing_back { &self.back } else { &self.front };
        let mut written = 0.0;
        for block in &side.blocks {
            written = write(p, block, &map, pen, written) + PARAGRAPH_PAUSE;
        }
        for at in &side.ornaments {
            let w = half.x * 0.62;
            for dir in [-1.0f32, 1.0] {
                let line = [map(*at + vec2(dir * 16.0, 0.0)), map(*at + vec2(dir * w, 0.0))];
                p.extend(Shape::dashed_line(&line, Stroke::new(1.2, CLAY.gamma_multiply(0.7)), 5.0, 4.0));
            }
            star(p, map(*at), 7.0, 0.0, CLAY);
        }
        for (rect, _) in &side.links {
            let y = rect.bottom() - self.font_px * 0.16;
            p.line_segment([map(vec2(rect.left(), y)), map(vec2(rect.right(), y))], Stroke::new(1.0, LINK.gamma_multiply(0.75)));
        }
        if let Some(at) = side.star {
            let shown = pen.map_or(1.0, |pen| ((pen - written + PARAGRAPH_PAUSE) / 6.0).clamp(0.0, 1.0));
            if shown > 0.0 {
                star(p, map(at), self.font_px * 0.30 * back_out(shown), (1.0 - shown) * 1.4, CLAY);
            }
        }
    }
}

/// Lays out one side: paragraphs, ornaments and links, from (0, 0).
fn side(ui: &Ui, text: &str, width: f32, font_px: f32, centered: bool) -> Side {
    let mut out = Side::default();
    let font = FontId::new(font_px, FontFamily::Name(HAND.into()));
    let paragraphs: Vec<&str> = text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()).collect();
    let mut y = 0.0;
    for (i, paragraph) in paragraphs.iter().enumerate() {
        if *paragraph == "---" {
            out.ornaments.push(vec2(width * 0.5, y + font_px * 0.45));
            y += font_px * 1.5;
            continue;
        }
        let lay = |text: &str| {
            let mut job = LayoutJob { wrap: TextWrapping { max_width: width, ..Default::default() }, halign: if centered { Align::Center } else { Align::Min }, ..Default::default() };
            let mut links = Vec::new();
            for (piece, url) in pieces(text) {
                let from = job.text.chars().count();
                let color = if url.is_some() { LINK } else { INK };
                job.append(piece, 0.0, TextFormat { font_id: font.clone(), color, line_height: Some(font_px * 1.12), ..Default::default() });
                if let Some(url) = url {
                    links.push((from..job.text.chars().count(), url.to_owned()));
                }
            }
            (ui.fonts_mut(|f| f.layout_job(job)), links)
        };
        // The team's own line breaks while they fit; on a narrow page the paragraph flows.
        let (mut galley, mut links) = lay(paragraph);
        if galley.rows.len() > paragraph.lines().count() {
            (galley, links) = lay(&paragraph.replace('\n', " "));
        }
        let signature = !centered && i > 0 && i + 1 == paragraphs.len();
        let x = if signature {
            width - galley.size().x - font_px
        } else if centered {
            // Each line is centred around x = 0 of its galley.
            width * 0.5
        } else {
            0.0
        };
        let at = vec2(x.max(0.0), y);
        if signature {
            out.star = Some(at + vec2(galley.size().x + font_px * 0.55, galley.size().y - font_px * 0.52));
        }
        for (range, url) in links {
            let mut rect = Rect::NOTHING;
            let mut index = 0;
            for row in &galley.rows {
                for glyph in &row.glyphs {
                    if range.contains(&index) {
                        rect |= Rect::from_min_max(row.pos + vec2(glyph.pos.x, 0.0), row.pos + vec2(glyph.max_x(), row.size.y));
                    }
                    index += 1;
                }
                index += usize::from(row.ends_with_newline);
            }
            out.links.push((rect.translate(at), url));
        }
        y += galley.size().y + font_px * 0.62;
        out.blocks.push(Block { galley, at });
    }
    out.height = (y - font_px * 0.62).max(0.0);
    out
}

/// Splits `[label](https://…)` out of a line. Only https links are links.
fn pieces(text: &str) -> Vec<(&str, Option<&str>)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some((open, mid, end)) = rest.find('[').and_then(|open| {
        let mid = open + rest[open..].find("](")?;
        Some((open, mid, mid + rest[mid..].find(')')?))
    }) {
        let (label, url) = (&rest[open + 1..mid], &rest[mid + 2..end]);
        if url.starts_with("https://") && !label.is_empty() {
            if open > 0 {
                out.push((&rest[..open], None));
            }
            out.push((label, Some(url)));
        } else {
            out.push((&rest[..=end], None));
        }
        rest = &rest[end + 1..];
    }
    if !rest.is_empty() {
        out.push((rest, None));
    }
    out
}

/// Paints a paragraph's glyphs through `map`, each fading in as the pen passes it. Returns how
/// many letters came before the next paragraph.
fn write(p: &Painter, block: &Block, map: &dyn Fn(Vec2) -> Pos2, pen: Option<f32>, before: f32) -> f32 {
    let [tex_w, tex_h] = p.fonts(|f| f.font_image_size());
    let mut mesh = Mesh::default();
    let mut letter = before;
    for row in &block.galley.rows {
        let source = &row.visuals.mesh;
        for quad in row.visuals.glyph_vertex_range.clone().step_by(4) {
            let Some(corners) = source.vertices.get(quad..quad + 4) else { break };
            let ink = pen.map_or(1.0, |pen| ((pen - letter) / 3.0).clamp(0.0, 1.0));
            letter += 1.0;
            if ink <= 0.0 {
                continue;
            }
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend(corners.iter().map(|v| Vertex {
                pos: map(block.at + row.pos.to_vec2() + v.pos.to_vec2()),
                uv: pos2(v.uv.x / tex_w as f32, v.uv.y / tex_h as f32),
                color: v.color.gamma_multiply(ink),
            }));
            mesh.indices.extend([0, 1, 2, 2, 1, 3].map(|i| base + i));
        }
    }
    if !mesh.is_empty() {
        p.add(Shape::mesh(mesh));
    }
    letter
}

/// An eight-armed star like the one Claude Code signs with.
fn star(p: &Painter, center: Pos2, r: f32, turn: f32, color: Color32) {
    for i in 0..4 {
        let a = turn + PI * i as f32 / 4.0;
        let arm = vec2(a.cos(), a.sin()) * r;
        p.line_segment([center - arm, center + arm], Stroke::new((r * 0.26).max(1.0), color));
    }
}

// ---- the envelope ----

struct Place {
    center: Pos2,
    tilt: f32,
}

impl Place {
    fn at(&self, v: Vec2) -> Pos2 {
        self.center + egui::emath::Rot2::from_angle(self.tilt) * v
    }

    fn polygon(&self, p: &Painter, points: &[Vec2], fill: Color32, edge: Color32) {
        p.add(Shape::convex_polygon(points.iter().map(|v| self.at(*v)).collect(), fill, PathStroke::new(1.0, edge)));
    }
}

/// A triangle on the edge `a`–`b` whose tip is rounded.
fn flap(a: Vec2, b: Vec2, tip: Vec2) -> Vec<Vec2> {
    let (near_a, near_b) = (tip + (a - tip) * 0.13, tip + (b - tip) * 0.13);
    let mut points = vec![a];
    for i in 0..=8 {
        let k = i as f32 / 8.0;
        points.push(near_a * (1.0 - k) * (1.0 - k) + tip * 2.0 * k * (1.0 - k) + near_b * k * k);
    }
    points.push(b);
    points
}

/// The flap, hinged at the top edge: `open` 0 = closed, 1 = standing open behind the sheet.
fn paint_flap(p: &Painter, place: &Place, env: Vec2, open: f32) {
    let half = env * 0.5;
    let (sin, cos) = (open * PI).sin_cos();
    let tip = vec2(0.0, -half.y + env.y * 0.60 * cos);
    // Towards the eye the free end looks wider, so the sides bulge a little.
    let bulge = 1.0 + 0.05 * sin;
    let outside = cos > 0.0;
    let fill = if outside { mix(CLAY_LIGHT, CLAY_DARK, sin * 0.8) } else { mix(CLAY_DARK, CLAY_INSIDE, 0.55 + 0.35 * -cos) };
    place.polygon(p, &flap(vec2(-half.x * bulge, -half.y), vec2(half.x * bulge, -half.y), tip), fill, mix(fill, Color32::BLACK, 0.16));
    if outside && cos > 0.12 {
        // The wax seal, on the tip and foreshortened with it.
        let r = env.y * 0.115;
        let at = tip - vec2(0.0, r * 0.35 * cos);
        let blob = |r: f32| -> Vec<Vec2> {
            (0..28)
                .map(|i| {
                    let a = i as f32 / 28.0 * 2.0 * PI;
                    let wobble = 1.0 + 0.045 * (a * 5.0 + 0.7).sin() + 0.03 * (a * 3.0).cos();
                    at + vec2(a.cos(), a.sin() * cos) * r * wobble
                })
                .collect()
        };
        place.polygon(p, &blob(r * 1.02).iter().map(|v| *v + vec2(0.0, 2.0)).collect::<Vec<_>>(), Color32::from_black_alpha(50), Color32::TRANSPARENT);
        place.polygon(p, &blob(r), WAX, mix(WAX, Color32::BLACK, 0.25));
        place.polygon(p, &blob(r * 0.76), mix(WAX, Color32::WHITE, 0.10), mix(WAX, Color32::BLACK, 0.18));
        if cos > 0.75 {
            star(p, place.at(at), r * 0.42, place.tilt, mix(WAX, Color32::WHITE, 0.72));
        }
    }
}

/// What is behind the sheet: the inside, and the open flap.
fn envelope_back(p: &Painter, place: &Place, env: Vec2, open: f32) {
    let half = env * 0.5;
    shadow(p, Rect::from_center_size(place.center, env), 0.85);
    place.polygon(p, &[-half, vec2(half.x, -half.y), half, vec2(-half.x, half.y)], CLAY_INSIDE, CLAY_INSIDE);
    if open > 0.5 {
        paint_flap(p, place, env, open);
    }
}

/// What is in front of the sheet: the pocket's three folds, and the closed flap.
fn envelope_front(p: &Painter, place: &Place, env: Vec2, open: f32) {
    let half = env * 0.5;
    let edge = mix(CLAY_DARK, Color32::BLACK, 0.10);
    let (tl, tr, bl, br) = (-half, vec2(half.x, -half.y), vec2(-half.x, half.y), half);
    let middle = vec2(0.0, env.y * 0.10);
    place.polygon(p, &[tl, middle, bl], mix(CLAY, CLAY_DARK, 0.35), edge);
    place.polygon(p, &[tr, br, middle], mix(CLAY, CLAY_DARK, 0.45), edge);
    place.polygon(p, &flap(bl, br, vec2(0.0, -env.y * 0.02)), CLAY, edge);
    if open <= 0.5 {
        paint_flap(p, place, env, open);
    }
}

/// Little lights that fly out as the seal opens.
fn sparkles(p: &Painter, from: Pos2, width: f32, t: f32) {
    const LIFE: f32 = 1.5;
    if !(0.0..LIFE).contains(&t) {
        return;
    }
    for i in 0..22 {
        // Fixed, well spread directions and speeds.
        let r = |k: f32| (((i as f32 + 1.0) * k * 12.9898).sin() * 43758.547).rem_euclid(1.0);
        let angle = -PI * (0.08 + 0.84 * r(0.618_034));
        let speed = width * (0.45 + 0.75 * r(0.754_878));
        let slow = 1.0 - (-2.4 * t).exp();
        let at = from + vec2(angle.cos(), angle.sin()) * speed * slow * 0.6 + vec2(0.0, 70.0 * t * t);
        let fade = (1.0 - t / LIFE) * (t * 10.0).min(1.0);
        let twinkle = 0.65 + 0.35 * (t * 14.0 + i as f32 * 1.7).sin();
        let color = if i % 3 == 0 { PAPER } else { GOLD };
        star(p, at, (1.8 + 3.0 * r(0.569_84)) * fade.sqrt(), t * 2.0 + i as f32, color.gamma_multiply(fade * twinkle));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_split_out_and_only_https_counts() {
        assert_eq!(
            pieces("by December 24: [clau.de/reset](https://clau.de/reset)!"),
            [("by December 24: ", None), ("clau.de/reset", Some("https://clau.de/reset")), ("!", None)]
        );
        assert_eq!(pieces("[x](javascript:alert)"), [("[x](javascript:alert)", None)]);
        assert_eq!(pieces("a [b c"), [("a [b c", None)]);
        assert!(pieces("").is_empty());
    }

    #[test]
    fn the_turned_sheet_shows_its_back_the_right_way_round() {
        let sheet = |turn| Sheet { center: pos2(100.0, 100.0), size: vec2(100.0, 140.0), scale: 1.0, turn };
        let front = sheet(0.0);
        assert_eq!(front.map(vec2(-50.0, 0.0)), pos2(50.0, 100.0));
        let back = sheet(PI);
        // The back's left edge is the front's right edge, and lands on the left.
        assert!((back.map(vec2(50.0, 0.0)).x - 50.0).abs() < 0.01);
        assert!((sheet(FRAC_PI_2).map(vec2(50.0, 0.0)).x - 100.0).abs() < 0.01);
    }
}
