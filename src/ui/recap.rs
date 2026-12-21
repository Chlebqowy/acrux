//! The yearly Codex Recap, drawn by the app over its whole window. The cards, their words and
//! timing, and the sea behind them (`recap/ocean.rs`) are Codex's (codex-rs/tui/src/recap, tag
//! rust-v0.179.0, Apache-2.0, Copyright 2025 OpenAI), changed to be drawn at the screen's own
//! resolution with real type, and to be stepped through. The same file serves Naron and Acrux.

mod ocean;

use super::fonts::{self, Weight};
use super::icons::{Icon, paint_icon};
use egui::{Align2, Color32, ColorImage, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use ocean::{Scene, Shot, View};
use serde::Deserialize;
use std::sync::mpsc::{Receiver, Sender, channel};

/// A year of Codex, in totals.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Stats {
    pub year: i32,
    pub prompts: u64,
    pub conversations: u64,
    pub days: u64,
    /// The most days in a row.
    pub streak: u64,
    /// Prompts by weekday, from Monday.
    pub weekdays: [u64; 7],
    /// The conversation that went on for the most days.
    pub longest_days: u64,
    pub longest_prompts: u64,
    /// The two most used, by prompts.
    pub models: Vec<Model>,
    pub goals: u64,
    /// Seconds.
    pub longest_goal: u64,
    pub images: u64,
    pub tools: u64,
    pub agents: u64,
    pub tokens: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Model {
    pub name: String,
    pub prompts: u64,
}

impl Stats {
    /// Made-up numbers for demos.
    pub fn sample() -> Self {
        let model = |name: &str, prompts| Model { name: name.into(), prompts };
        Self {
            year: 2026,
            prompts: 1284,
            conversations: 163,
            days: 97,
            streak: 12,
            weekdays: [150, 212, 268, 240, 201, 90, 123],
            longest_days: 6,
            longest_prompts: 88,
            models: vec![model("gpt-6.3-astra", 902), model("gpt-5.5", 311)],
            goals: 14,
            longest_goal: 11_520,
            images: 37,
            tools: 9_460,
            agents: 58,
            tokens: 412_000_000,
        }
    }
}

// ---- the film ----

struct Card {
    scene: Scene,
    title: String,
    lines: Vec<String>,
    start: f32,
    seconds: f32,
}

impl Card {
    fn shot(&self, local: f32) -> Shot {
        Shot { scene: self.scene, t: local, progress: (local / self.seconds).clamp(0.0, 1.0) }
    }

    /// Two models, each with a heading, a name and a count.
    fn pair(&self) -> bool {
        self.scene == Scene::Model && self.lines.len() > 2
    }
}

struct Film {
    year: i32,
    cards: Vec<Card>,
    seconds: f32,
}

fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn quantity(count: u64, unit: &str) -> String {
    format!("{} {unit}{}", grouped(count), if count == 1 { "" } else { "s" })
}

fn goal_time(seconds: u64) -> String {
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let (a, b) = if hours >= 24 {
        (quantity(hours / 24, "day"), (hours % 24, "hour"))
    } else if hours > 0 {
        (quantity(hours, "hour"), (minutes % 60, "minute"))
    } else if minutes > 0 {
        return quantity(minutes, "minute");
    } else {
        return "under a minute".into();
    };
    if b.0 == 0 { a } else { format!("{a} and {}", quantity(b.0, b.1)) }
}

fn tokens(count: u64) -> String {
    let value = count as f64;
    let (scaled, unit) = match count {
        // Values that would round to 1000 move up a unit.
        999_500_000_000.. => (value / 1e12, " trillion"),
        999_500_000.. => (value / 1e9, " billion"),
        999_500.. => (value / 1e6, " million"),
        1_000.. => (value / 1e3, "K"),
        _ => return quantity(count, "token"),
    };
    let decimals = if scaled < 10.0 { 2 } else { usize::from(scaled < 100.0) };
    let mut text = format!("{scaled:.decimals$}");
    if text.contains('.') {
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    format!("{text}{unit} tokens")
}

impl Film {
    fn add(&mut self, scene: Scene, seconds: f32, title: &str, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        // A left out card can bring two colonies or the two jellyfish shots together.
        let scene = match (self.cards.last().map(|card| card.scene), scene) {
            (Some(Scene::Colony), Scene::Colony) | (Some(Scene::Model), Scene::Bells) => Scene::Rays,
            _ => scene,
        };
        self.cards.push(Card { scene, title: title.into(), lines, start: self.seconds, seconds });
        self.seconds += seconds;
    }

    fn new(stats: &Stats) -> Self {
        const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
        let mut film = Self { year: stats.year, cards: Vec::new(), seconds: 0.0 };
        film.add(
            Scene::Curl,
            7.0,
            "Your year",
            vec![quantity(stats.prompts, "prompt"), quantity(stats.conversations, "conversation"), quantity(stats.days, "active day")],
        );
        let mut rhythm = Vec::new();
        if stats.streak > 1 {
            rhythm.push(format!("{} in a row", quantity(stats.streak, "day")));
        }
        let most = stats.weekdays.iter().max().copied().unwrap_or(0);
        let mut busiest = stats.weekdays.iter().zip(DAYS).filter(|(n, _)| **n == most);
        if let (Some((_, day)), None) = (busiest.next(), busiest.next()) {
            rhythm.push(format!("Busiest on {day}s"));
        }
        film.add(Scene::Colony, 6.0, "Your rhythm", rhythm);
        let mut models = Vec::new();
        for model in stats.models.iter().take(2) {
            if !models.is_empty() {
                models.push("Runner-up".to_owned());
            }
            models.push(model.name.chars().filter(char::is_ascii_graphic).take(60).collect());
            models.push(quantity(model.prompts, "prompt"));
        }
        film.add(Scene::Model, 6.0, "Your favorite model", models);
        let mut work = Vec::new();
        if stats.tokens > 0 {
            work.push(tokens(stats.tokens));
        }
        if stats.tools > 0 {
            work.push(quantity(stats.tools, "tool call"));
        }
        if stats.agents > 0 {
            work.push(quantity(stats.agents, "subagent"));
        }
        film.add(Scene::Rays, 8.0, "Your work", work);
        if stats.images > 0 {
            film.add(Scene::Bells, 6.0, "Your creativity", vec![format!("{} generated", quantity(stats.images, "image"))]);
        }
        let mut persistence = Vec::new();
        if stats.longest_days > 1 {
            let (days, prompts) = (quantity(stats.longest_days, "active day"), quantity(stats.longest_prompts, "prompt"));
            persistence.push(format!("One conversation spanned {days} and {prompts}"));
        }
        if stats.goals > 0 {
            persistence.push(format!("{} completed", quantity(stats.goals, "goal")));
        }
        if stats.longest_goal > 0 {
            persistence.push(format!("Longest completed goal: {}", goal_time(stats.longest_goal)));
        }
        film.add(Scene::Colony, 9.0, "Your persistence", persistence);
        film.add(Scene::Farewell, 6.0, "Thanks for building with me.", vec!["Here’s to what you make next.".into()]);
        film
    }

    fn at(&self, t: f32) -> usize {
        self.cards.partition_point(|card| card.start <= t).max(1) - 1
    }
}

// ---- painting the sea off the UI thread ----

struct Job {
    shot: Shot,
    fade: Option<(Shot, f32)>,
    view: View,
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6))
}

/// Paints one picture at a time; ends with its [`Sea`].
struct Worker {
    jobs: Sender<Job>,
    done: Receiver<(ColorImage, f32)>,
    busy: bool,
}

impl Worker {
    fn start(ctx: &egui::Context) -> Option<Self> {
        let (jobs, inbox) = channel::<Job>();
        let (outbox, done) = channel();
        let ctx = ctx.clone();
        let run = move || {
            for job in inbox {
                let began = std::time::Instant::now();
                let image = ocean::render(job.shot, job.fade, job.view, threads());
                if outbox.send((image, began.elapsed().as_secs_f32())).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        };
        std::thread::Builder::new().name("recap-sea".into()).spawn(run).ok()?;
        Some(Self { jobs, done, busy: false })
    }
}

#[derive(Default)]
struct Sea {
    worker: Option<Worker>,
    texture: Option<TextureHandle>,
    sent_at: f64,
    /// Share of the most pixels, lowered while a picture takes too long.
    quality: Option<f32>,
}

impl Sea {
    fn show(&mut self, ctx: &egui::Context, painter: &egui::Painter, screen: Rect, scene: (Shot, Option<(Shot, f32)>), motion: Motion, wait: bool) {
        let now = ctx.input(|i| i.time);
        let (most, every) = match motion {
            Motion::Full => (900_000.0, 1.0 / 30.0),
            Motion::Calm => (300_000.0, 1.0 / 15.0),
            Motion::Still => (900_000.0, 0.5),
        };
        let quality = self.quality.get_or_insert(if cfg!(target_os = "android") { 0.4 } else { 1.0 });
        let full = screen.size() * ctx.pixels_per_point();
        let shrink = (most * *quality / (full.x * full.y).max(1.0)).sqrt().min(1.0);
        let view = View::new((full.x * shrink) as usize, (full.y * shrink) as usize);
        let mut fresh = None;
        if wait {
            fresh = Some(ocean::render(scene.0, scene.1, view, threads()));
        } else {
            if self.worker.is_none() {
                self.worker = Worker::start(ctx);
            }
            if let Some(worker) = &mut self.worker {
                if let Ok((image, took)) = worker.done.try_recv() {
                    worker.busy = false;
                    fresh = Some(image);
                    if took > every as f32 * 1.1 {
                        *quality = (*quality * 0.8).max(0.12);
                    } else if took < every as f32 * 0.45 {
                        *quality = (*quality * 1.1).min(1.0);
                    }
                }
                if !worker.busy && now - self.sent_at >= every * 0.9 {
                    worker.busy = worker.jobs.send(Job { shot: scene.0, fade: scene.1, view }).is_ok();
                    self.sent_at = now;
                }
            }
        }
        if let Some(image) = fresh {
            match &mut self.texture {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                none => *none = Some(ctx.load_texture("recap-sea", image, TextureOptions::LINEAR)),
            }
        }
        painter.rect_filled(screen, 0.0, Color32::from_rgb(3, 10, 24));
        if let Some(texture) = &self.texture {
            painter.image(texture.id(), screen, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
}

// ---- the player ----

/// How much moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Full,
    /// Fewer pictures a second.
    Calm,
    /// One picture per card.
    Still,
}

const FADE: f32 = 0.72;
/// The title stays at least this long.
const TITLE: f32 = 3.2;
/// The sea keeps moving this long after the end.
const SETTLE: f32 = 12.0;
const GOLD: Color32 = Color32::from_rgb(234, 176, 109);
const CREAM: Color32 = Color32::from_rgb(250, 239, 211);
const PALE: Color32 = Color32::from_rgb(202, 225, 218);

/// The open recap.
#[derive(Default)]
pub struct RecapView {
    film: Option<Result<Film, String>>,
    opened: Option<f64>,
    /// When the first card began (egui time); moved to step between cards.
    began: Option<f64>,
    sea: Sea,
    /// Fixed seconds into the film, for screenshots; negative is the title.
    frozen: Option<f32>,
    /// Paint every picture before showing it, for recordings.
    wait: bool,
}

impl RecapView {
    /// Made-up totals, playing or stopped at `frozen` seconds.
    pub fn demo(frozen: Option<f32>) -> Self {
        Self { film: Some(Ok(Film::new(&Stats::sample()))), frozen, wait: true, ..Default::default() }
    }

    /// The totals to play, or why there are none.
    pub fn set(&mut self, stats: Result<Stats, String>) {
        self.film = Some(stats.map(|stats| Film::new(&stats)));
    }

    pub fn is_waiting(&self) -> bool {
        self.film.is_none()
    }

    /// Fills `screen`, with words and buttons inside `safe`. `false` once it was closed. Escape is
    /// the app's own.
    pub fn show(&mut self, ctx: &egui::Context, screen: Rect, safe: Rect, motion: Motion) -> bool {
        let now = ctx.input(|i| i.time);
        let opened = *self.opened.get_or_insert(now);
        let mut open = true;
        egui::Area::new(egui::Id::unique("codex-recap"))
            .order(egui::Order::Foreground)
            .kind(egui::UiKind::Modal)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(screen);
                let (_, sea) = ui.allocate_exact_size(screen.size(), Sense::click());
                let since = (now - opened) as f32;
                if let Some(Ok(_)) = &self.film
                    && self.began.is_none()
                    && since >= TITLE
                {
                    self.began = Some(now);
                }
                let t = match self.frozen {
                    Some(t) => (t >= 0.0).then_some(t),
                    None => self.began.map(|at| (now - at) as f32),
                };
                let step = match (&self.film, t) {
                    (Some(Ok(film)), Some(t)) => play(ui, film, &mut self.sea, t, screen, safe, motion, self.wait, &sea),
                    (film, _) => {
                        let shot = Shot { scene: Scene::Opening, t: if motion == Motion::Still { 1.0 } else { since }, progress: 0.0 };
                        self.sea.show(ctx, ui.painter(), screen, (shot, None), motion, self.wait);
                        title(ui, film.as_ref(), screen, safe, since, motion);
                        ctx.request_repaint_after_secs(1.0 / 30.0);
                        sea.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "Codex Recap"));
                        None
                    }
                };
                if let Some(to) = step {
                    self.began = Some(now - f64::from(to));
                    self.sea.sent_at = 0.0;
                    ctx.request_repaint();
                }
                let failed = matches!(self.film, Some(Err(_)));
                let at = Rect::from_center_size(pos2(safe.right() - 34.0, safe.top() + 44.0), vec2(44.0, 44.0));
                if round(ui, at, Icon::Close, "Close recap").clicked() || (failed && sea.clicked()) {
                    open = false;
                }
                let over = t.zip(self.film.as_ref().and_then(|f| f.as_ref().ok())).is_some_and(|(t, film)| t >= film.seconds);
                if over {
                    let row = Rect::from_center_size(pos2(safe.center().x, safe.bottom() - 40.0), vec2(258.0, 44.0));
                    let (again, close) = row.split_left_right_at_fraction(0.56);
                    if pill(ui, again.shrink2(vec2(4.0, 0.0)), "Watch again", true).clicked() {
                        self.began = Some(now);
                    }
                    if pill(ui, close.shrink2(vec2(4.0, 0.0)), "Close", false).clicked() {
                        open = false;
                    }
                }
            });
        open
    }
}

/// A film at `t` seconds. Returns where to jump to.
#[allow(clippy::too_many_arguments)]
fn play(ui: &mut Ui, film: &Film, sea: &mut Sea, t: f32, screen: Rect, safe: Rect, motion: Motion, wait: bool, area: &egui::Response) -> Option<f32> {
    let ctx = ui.ctx().clone();
    let index = film.at(t);
    let card = &film.cards[index];
    let over = t >= film.seconds;
    let local = t - card.start;
    let still = motion == Motion::Still;
    // The water comes to rest after the end.
    let rest = (t - film.seconds).clamp(0.0, SETTLE);
    let clock = if over { card.seconds + rest * (1.0 - 0.5 * rest / SETTLE) } else { local };
    let clock = if still { card.seconds / 2.0 } else { clock };
    let fade = (!still && local < FADE).then(|| {
        let before = match index.checked_sub(1).map(|i| &film.cards[i]) {
            Some(before) => Shot { t: before.seconds + local, ..before.shot(before.seconds) },
            None => Shot { scene: Scene::Opening, t: TITLE + local, progress: 0.0 },
        };
        (before, local / FADE)
    });
    if t < film.seconds + SETTLE {
        sea.show(&ctx, ui.painter(), screen, (Shot { t: clock, ..card.shot(clock) }, fade), motion, wait);
    } else {
        // Nothing moves any more; keep the last picture.
        sea.show(&ctx, ui.painter(), screen, (Shot { t: clock, ..card.shot(clock) }, None), Motion::Still, wait);
    }
    match motion {
        _ if over && rest >= SETTLE => {}
        Motion::Full => ctx.request_repaint(),
        Motion::Calm => ctx.request_repaint_after_secs(1.0 / 30.0),
        Motion::Still if !over => ctx.request_repaint_after_secs((card.start + card.seconds - t).clamp(0.05, 0.5)),
        Motion::Still => {}
    }

    caption(ui, card, local, screen, safe, motion);
    if card.scene == Scene::Farewell {
        let shown = if still { 1.0 } else { ease((local - 0.3) / 1.4) };
        let tall = View::new(screen.width() as usize, screen.height() as usize).tall;
        let at = if tall { screen.lerp_inside(vec2(0.5, 0.37)) } else { screen.lerp_inside(vec2(0.74, 0.47)) };
        let size = screen.size().min_elem() * if tall { 0.42 } else { 0.38 };
        let drift = if still { 0.0 } else { (clock * 0.8).sin() * size * 0.02 };
        paint_icon(ui.painter(), Icon::Codex, at + vec2(0.0, drift + (1.0 - shown) * size * 0.08), size, CREAM.gamma_multiply(shown));
    }

    // One bar per card.
    let bars = Rect::from_min_max(pos2(safe.left() + 14.0, safe.top() + 10.0), pos2(safe.right() - 14.0, safe.top() + 13.0));
    let wide = (bars.width() + 5.0) / film.cards.len() as f32;
    for (i, c) in film.cards.iter().enumerate() {
        let bar = Rect::from_min_size(bars.min + vec2(i as f32 * wide, 0.0), vec2(wide - 5.0, 3.0));
        ui.painter().rect_filled(bar, 1.5, Color32::from_white_alpha(56));
        let done = ((t - c.start) / c.seconds).clamp(0.0, 1.0);
        if done > 0.0 {
            ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * done), 1.5, CREAM.gamma_multiply(0.92));
        }
    }

    let words = std::iter::once(&card.title).chain(&card.lines).map(String::as_str).collect::<Vec<_>>().join(". ");
    area.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
    let tapped = area.clicked().then(|| area.interact_pointer_pos()).flatten();
    let (mut back, mut next) = ui.input_mut(|i| {
        let mut key = |key| i.consume_key(egui::Modifiers::NONE, key);
        (key(egui::Key::ArrowLeft), key(egui::Key::ArrowRight) | key(egui::Key::Space) | key(egui::Key::Enter))
    });
    if let Some(at) = tapped {
        let left = at.x < screen.left() + screen.width() / 3.0;
        back |= left;
        next |= !left && !over;
    }
    if back {
        // Early in a card: the one before; later: its start again.
        let to = if local < 1.5 { index.saturating_sub(1) } else { index };
        return Some(film.cards[to].start);
    }
    if next {
        return Some(if over { 0.0 } else { film.cards.get(index + 1).map_or(film.seconds, |c| c.start) });
    }
    None
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

/// The number a line begins with, counting up to it; the rest of the line stays.
fn counted(line: &str, k: f32) -> String {
    let end = line.find(|c: char| !(c.is_ascii_digit() || matches!(c, ',' | '.'))).unwrap_or(line.len());
    let (number, rest) = line.split_at(end);
    let Ok(value) = number.replace(',', "").parse::<f64>() else { return line.to_owned() };
    // Counting to a handful looks like a wrong number ("1 days").
    if k >= 1.0 || (value < 20.0 && !number.contains('.')) {
        return line.to_owned();
    }
    let value = value * f64::from(k);
    match number.split_once('.') {
        Some((_, decimals)) => format!("{value:.*}{rest}", decimals.len()),
        None => format!("{}{rest}", grouped(value.round() as u64)),
    }
}

/// The words of a card: beside the animals, or under them in a tall window.
fn caption(ui: &Ui, card: &Card, local: f32, screen: Rect, safe: Rect, motion: Motion) {
    let tall = View::new(screen.width() as usize, screen.height() as usize).tall;
    let big = if tall { (screen.width() * 0.088).min(screen.height() * 0.062) } else { (screen.height() * 0.078).min(screen.width() * 0.05) };
    let big = big.clamp(20.0, 72.0);
    let margin = (screen.width() * 0.065).max(20.0);
    let left = safe.left() + margin;
    let width = if tall { safe.width() - 2.0 * margin } else { safe.width() * 0.5 };
    let leaving = if card.scene == Scene::Farewell { 1.0 } else { ((card.seconds - local) / 0.35).clamp(0.0, 1.0) };
    let pair = card.pair();
    let rows: Vec<_> = std::iter::once(&card.title)
        .chain(&card.lines)
        .enumerate()
        .map(|(i, full)| {
            let kind = if pair { i % 3 } else { i.min(2) };
            // A sentence is set smaller than a number.
            let main = if full.chars().count() > 26 { big * 0.6 } else { big };
            let (font, color) = match kind {
                0 => (fonts::sans(Weight::W700, (big * 0.46).max(14.0)), GOLD),
                1 => (fonts::display(Weight::W700, main), CREAM),
                _ => (fonts::sans(Weight::W400, (big * 0.58).max(15.0)), PALE),
            };
            let shown = if motion == Motion::Still { 1.0 } else { ease((local - 0.3 - 0.13 * i as f32) / 0.55) * leaving };
            let k = if motion == Motion::Full { ease((local - 0.3) / 1.6) } else { 1.0 };
            let text = if kind == 0 { full.clone() } else { counted(full, k) };
            let gap = match (i, kind) {
                (0, _) => 0.0,
                (_, 0) => big * 0.7,
                (_, 1) => big * 0.3,
                _ => big * 0.22,
            };
            (ui.painter().layout(text, font, color, width), shown, gap, color)
        })
        .collect();
    let height: f32 = rows.iter().map(|(galley, _, gap, _)| galley.size().y + gap).sum();
    let bottom = safe.bottom() - 78.0;
    let middle = if tall { screen.top() + screen.height() * 0.755 } else { screen.center().y };
    let mut y = (middle - height / 2.0).min(bottom - height).max(safe.top() + 24.0);
    for (galley, shown, gap, color) in rows {
        y += gap;
        let tall = galley.size().y;
        let at = pos2(left, y + (1.0 - shown) * 16.0);
        ui.painter().galley_with_override_text_color(at, galley, color.gamma_multiply(shown));
        y += tall;
    }
}

/// The title, up while the year is counted, or why it can't be.
fn title(ui: &Ui, film: Option<&Result<Film, String>>, screen: Rect, safe: Rect, since: f32, motion: Motion) {
    let shown = |after: f32| if motion == Motion::Still { 1.0 } else { ease((since - after) / 0.9) };
    let size = (screen.width() * 0.26).min(screen.height() * 0.3).clamp(56.0, 220.0);
    let year = match film {
        Some(Ok(film)) => film.year,
        _ => 2026,
    };
    let center = screen.center() - vec2(0.0, screen.height() * 0.04);
    let p = ui.painter();
    p.text(center - vec2(0.0, size * 0.62), Align2::CENTER_CENTER, "Codex Recap", fonts::sans(Weight::W700, (size * 0.15).max(16.0)), GOLD.gamma_multiply(shown(0.2)));
    p.text(center + vec2(0.0, (1.0 - shown(0.4)) * 20.0), Align2::CENTER_CENTER, year.to_string(), fonts::display(Weight::W700, size), CREAM.gamma_multiply(shown(0.4)));
    let below = match film {
        Some(Err(why)) => why.as_str(),
        None if since > TITLE => "Counting up your year…",
        _ => "Your year in Codex",
    };
    let galley = p.layout(below.to_owned(), fonts::sans(Weight::W400, (size * 0.12).clamp(16.0, 24.0)), PALE, safe.width() - 48.0);
    p.galley_with_override_text_color(pos2(center.x - galley.size().x / 2.0, center.y + size * 0.6), galley, PALE.gamma_multiply(shown(0.7)));
}

fn round(ui: &Ui, rect: Rect, icon: Icon, name: &str) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(name), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let hot = resp.hovered() || resp.has_focus();
    ui.painter().circle_filled(rect.center(), 18.0, Color32::from_black_alpha(if hot { 150 } else { 80 }));
    paint_icon(ui.painter(), icon, rect.center(), 18.0, CREAM);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn pill(ui: &Ui, rect: Rect, text: &str, main: bool) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(text), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    let hot = resp.hovered() || resp.has_focus();
    let (fill, ink) = if main {
        (if hot { Color32::WHITE } else { CREAM }, Color32::from_rgb(6, 26, 40))
    } else {
        (Color32::from_white_alpha(if hot { 60 } else { 32 }), CREAM)
    };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, fonts::sans(Weight::W700, 15.0), ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_film_says_what_codex_says() {
        let model = |name: &str, prompts| Model { name: name.into(), prompts };
        let stats = Stats {
            year: 2026,
            prompts: 42,
            conversations: 12,
            days: 6,
            streak: 2,
            weekdays: [3, 7, 0, 13, 0, 11, 8],
            longest_days: 1,
            longest_prompts: 8,
            models: vec![model("gpt-6.3-astra", 35), model("gpt-5.5", 7)],
            images: 2,
            tools: 362,
            tokens: 5_717_844,
            ..Default::default()
        };
        let film = Film::new(&stats);
        let cards: Vec<_> = film.cards.iter().map(|c| (c.scene, c.title.as_str(), c.lines.join("|"))).collect();
        let is = |i: usize, scene, title: &str, lines: &str| assert_eq!(cards[i], (scene, title, lines.to_owned()));
        assert_eq!(cards.len(), 6, "no persistence card for one-day conversations");
        is(0, Scene::Curl, "Your year", "42 prompts|12 conversations|6 active days");
        is(1, Scene::Colony, "Your rhythm", "2 days in a row|Busiest on Thursdays");
        is(2, Scene::Model, "Your favorite model", "gpt-6.3-astra|35 prompts|Runner-up|gpt-5.5|7 prompts");
        is(3, Scene::Rays, "Your work", "5.72 million tokens|362 tool calls");
        is(4, Scene::Bells, "Your creativity", "2 images generated");
        assert_eq!((film.at(0.0), film.at(6.9), film.at(7.0), film.at(999.0)), (0, 0, 1, 5));

        let film = Film::new(&Stats { images: 0, streak: 1, weekdays: [1; 7], ..Stats::sample() });
        assert_eq!(film.cards.iter().map(|c| c.title.as_str()).collect::<Vec<_>>()[1], "Your favorite model", "an even week has no rhythm");
        let persistence = &film.cards[3].lines;
        assert_eq!(persistence[0], "One conversation spanned 6 active days and 88 prompts");
        assert_eq!(persistence[2], "Longest completed goal: 3 hours and 12 minutes");
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!((tokens(1), tokens(1_500), tokens(999_600)), ("1 token".into(), "1.5K tokens".into(), "1 million tokens".into()));
        assert_eq!(tokens(412_000_000), "412 million tokens");
        assert_eq!(quantity(1_234_567, "prompt"), "1,234,567 prompts");
        assert_eq!(counted("1,284 prompts", 0.5), "642 prompts");
        assert_eq!(counted("5.72 million tokens", 0.5), "2.86 million tokens");
        assert_eq!(counted("2 days in a row", 0.5), "2 days in a row");
        assert_eq!(counted("Busiest on Thursdays", 0.5), "Busiest on Thursdays");
        assert_eq!(counted("5.72 million tokens", 1.0), "5.72 million tokens");
    }

    #[test]
    fn every_scene_paints_the_same_on_any_number_of_threads() {
        for scene in [Scene::Opening, Scene::Rays, Scene::Bells, Scene::Model, Scene::Colony, Scene::Curl, Scene::Farewell] {
            for (w, h) in [(320, 180), (90, 200), (8, 8)] {
                let shot = Shot { scene, t: 3.0, progress: 0.5 };
                let before = Shot { scene: Scene::Rays, t: 8.0, progress: 1.0 };
                let one = ocean::render(shot, Some((before, 0.4)), View::new(w, h), 1);
                assert_eq!(one.size, [w, h]);
                assert_eq!(one.pixels, ocean::render(shot, Some((before, 0.4)), View::new(w, h), 5).pixels, "{scene:?} {w}x{h}");
            }
        }
    }
}
