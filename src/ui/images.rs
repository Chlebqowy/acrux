//! Images in the conversation and the Markdown preview, copied from Orbit mobile
//! (`agy-pocket/android-egui/src/images.rs`): `![alt](path)` with a path on the computer the agent
//! runs on. The views call [`show`]; what is on screen is read (from this disk, or over the link
//! with `image:read`), decoded on its own thread and kept as a texture until it falls out of the
//! memory budget. Images on the web are never fetched by themselves (a reply could leak data
//! through the address): they stay links.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

use egui::epaint::RectShape;
use egui::{Color32, ColorImage, Context, Id, Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

use super::fx::{self, Fx};
use super::icons::{Icon, paint_icon};
use super::pace;
use super::style::Tokens;
use super::tip::Tip;
use super::typography::{CONTROL, Ink, META};
use crate::orbit::images;
use crate::orbit::remote::link::{PeerLink, Reply};

/// Longest side of a texture in pixels.
const MAX_SIDE: u32 = 1600;
const MAX_SHOWN: Vec2 = Vec2::new(420.0, 320.0);
const LOADING: Vec2 = Vec2::new(200.0, 120.0);
const NOTE_H: f32 = 46.0;
/// Textures beyond this are dropped, least recently seen first, and read again when needed.
const TEXTURE_BUDGET: usize = 96 * 1024 * 1024;
const MAX_JOBS: usize = 2;

/// Where the paths of the views drawn next are.
pub struct Source {
    /// The folder relative paths start from.
    pub base: String,
    /// The linked computer they are on; `None`: this one.
    pub link: Option<PeerLink>,
    /// The link is up. Always true here.
    pub online: bool,
    /// The linked computer answers `image:read`.
    pub able: bool,
    pub turn_active: bool,
    pub demo: bool,
}

impl Source {
    pub fn local(base: String) -> Self {
        Self { base, link: None, online: true, able: true, turn_active: false, demo: false }
    }
}

/// (the linked computer's address or "", base folder)
type Place = (String, String);
type Key = (Place, String);

/// What a job found: the file's absolute path and time, and the picture unless it is unchanged.
struct Loaded {
    path: Option<String>,
    mtime: f64,
    image: Option<Result<ColorImage, String>>,
}

#[derive(Default)]
enum State {
    /// Not loaded; `true` once it was on screen.
    Idle(bool),
    #[default]
    Loading,
    Ready(TextureHandle),
    Failed(String),
}

#[derive(Default)]
struct Entry {
    state: State,
    /// Kept when the texture is dropped, so the layout doesn't jump.
    size: Option<Vec2>,
    /// Absolute path and file time, once read.
    path: Option<String>,
    mtime: f64,
    /// The file may have changed: look while the current texture stays up.
    stale: bool,
    busy: bool,
    reply: Option<Reply>,
    seen: u64,
}

/// How a place was when it was last on screen.
#[derive(Clone, Copy, PartialEq)]
struct Status {
    online: bool,
    able: bool,
    turn: bool,
    frame: u64,
}

struct Store {
    place: Place,
    places: HashMap<Place, Status>,
    links: HashMap<String, PeerLink>,
    entries: HashMap<Key, Entry>,
    /// The image the user clicked.
    open: Option<String>,
    /// Counts the changes that can move the layout.
    revision: u64,
    tx: Sender<(Key, Loaded)>,
    rx: Receiver<(Key, Loaded)>,
}

impl Default for Store {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            place: Place::default(),
            places: HashMap::new(),
            links: HashMap::new(),
            entries: HashMap::new(),
            open: None,
            revision: 0,
            tx,
            rx,
        }
    }
}

type Shared = Arc<Mutex<Store>>;

fn store(ctx: &Context) -> Shared {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Shared>(Id::unique("chat-images")).clone())
}

fn lock(shared: &Shared) -> MutexGuard<'_, Store> {
    shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Says where the images of the views drawn next are, takes what was read since the last frame and
/// starts reading what that frame showed.
pub fn set_source(ctx: &Context, source: Source) {
    let shared = store(ctx);
    let mut s = lock(&shared);
    let url = source.link.as_ref().map_or_else(String::new, |link| link.url().to_owned());
    if let Some(link) = source.link {
        s.links.insert(url.clone(), link);
    }
    s.place = (url, source.base);
    let place = s.place.clone();
    let now = Status { online: source.online, able: source.able, turn: source.turn_active, frame: ctx.cumulative_frame_nr() };
    if let Some(old) = s.places.insert(place.clone(), now) {
        let back = now.frame > old.frame + 2;
        if old.online != now.online || old.able != now.able {
            s.revision += 1;
        }
        if back || (old.turn && !now.turn) || (old.online, old.able) != (now.online, now.able) {
            s.recheck(&place);
        }
    }
    s.take_replies(ctx);
    while let Ok((key, loaded)) = s.rx.try_recv() {
        s.finish(ctx, &key, loaded);
    }
    if source.demo { s.fill_demo(ctx) } else { s.start_wanted(ctx) }
    s.drop_unseen(now.frame);
}

/// Changes whenever an image may have another height than before.
pub fn revision(ctx: &Context) -> u64 {
    lock(&store(ctx)).revision
}

/// The image clicked since the last call.
pub fn take_open(ctx: &Context) -> Option<String> {
    lock(&store(ctx)).open.take()
}

/// Opens image `src` of the current place, as a click on it does.
pub fn open(ctx: &Context, src: &str) {
    let shared = store(ctx);
    let mut s = lock(&shared);
    let key = (s.place.clone(), src.to_owned());
    s.open = Some(s.entries.get(&key).map_or_else(|| absolute(&key), |entry| entry.absolute(&key)));
    ctx.request_repaint();
}

/// The absolute path of `key` on this computer; a linked one resolves its own.
fn absolute(key: &Key) -> String {
    let ((url, base), src) = key;
    let path = url.is_empty().then(|| images::resolve(src, Path::new(base))).flatten();
    path.map_or_else(|| src.clone(), |path| path.to_string_lossy().into_owned())
}

fn fit(size: Vec2, width: f32) -> Vec2 {
    let scale = (MAX_SHOWN.x.min(width) / size.x).min(MAX_SHOWN.y / size.y).min(1.0);
    (size * scale).max(Vec2::splat(1.0))
}

/// One image, or its loading or error state. A click opens the file in the system's viewer.
pub fn show(ui: &mut Ui, t: &Tokens, alt: &str, src: &str) {
    let shared = store(ui.ctx());
    let mut s = lock(&shared);
    let status = s.places.get(&s.place).copied();
    let key = (s.place.clone(), src.to_owned());
    let entry = s.entries.entry(key.clone()).or_insert_with(|| Entry { state: State::Idle(false), ..Default::default() });
    let width = ui.available_width().max(48.0);
    let note = match (&entry.state, status) {
        (State::Failed(message), _) => Some(message.as_str()),
        (State::Idle(_), Some(p)) if !p.online => Some("Not connected to the other computer"),
        (State::Idle(_), Some(p)) if !p.able => Some("Update the other computer to show images"),
        _ => None,
    };
    let size = match entry.size {
        _ if note.is_some() => vec2(width.min(MAX_SHOWN.x), NOTE_H),
        Some(size) => fit(size, width),
        None => fit(LOADING, width),
    };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let label = if alt.is_empty() { src.rsplit(['/', '\\']).next().unwrap_or(src) } else { alt };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if !ui.is_rect_visible(rect) {
        return;
    }
    entry.seen = ui.ctx().cumulative_frame_nr();
    let radius = t.surface.ctrl_radius;
    let border = Stroke::new(1.0, if resp.hovered() { t.border_strong } else { t.border });
    let p = ui.painter();
    if let (State::Ready(texture), None) = (&entry.state, note) {
        // The surface shows through transparent images.
        p.rect_filled(rect, radius, t.fx.surface);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.add(Shape::Rect(RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture.id(), uv)));
        p.rect_stroke(rect, radius, border, StrokeKind::Inside);
    } else {
        p.rect(rect, radius, t.fx.surface, border, StrokeKind::Inside);
        if let Some(message) = note {
            let muted = t.ink(Ink::Muted);
            paint_icon(p, Icon::Image, pos2(rect.left() + 20.0, rect.center().y), 16.0, muted);
            let room = (rect.width() - 48.0).max(1.0);
            let name = CONTROL.galley_ellipsized(ui, label, t.text, room);
            let text = META.galley_ellipsized(ui, message, muted, room);
            let top = rect.center().y - (name.size().y + text.size().y + 1.0) / 2.0;
            let below = top + name.size().y + 1.0;
            p.galley(pos2(rect.left() + 38.0, top), name, t.text);
            p.galley(pos2(rect.left() + 38.0, below), text, muted);
        } else {
            let spin = Fx::of(ui.ctx());
            fx::spinner(p, rect.center(), 18.0, t.border_strong, t.fx.agent[0], spin);
            spin.animate(ui.ctx());
            if matches!(entry.state, State::Idle(false)) {
                entry.state = State::Idle(true);
                ui.ctx().request_repaint();
            }
        }
    }
    if resp.clicked() {
        s.open = Some(entry.absolute(&key));
        ui.ctx().request_repaint();
    }
    drop(s);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(label);
}

/// A picture for egui from the bytes of a file.
fn picture(bytes: &[u8]) -> Result<ColorImage, String> {
    let rgba = images::decode(bytes, MAX_SIDE)?.into_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

/// Reads an image on this computer; `known` is the time of the version already shown.
fn read_local(src: &str, base: &str, known: Option<f64>) -> Loaded {
    let Some(path) = images::resolve(src, Path::new(base)) else {
        return Loaded { path: None, mtime: 0.0, image: Some(Err("Not an image file".to_owned())) };
    };
    let mtime = images::modified_ms(&path).unwrap_or_default();
    let unchanged = known.is_some_and(|known| known == mtime);
    let image = (!unchanged).then(|| images::read(&path, usize::MAX).and_then(|image| picture(&image.bytes)));
    Loaded { path: Some(path.to_string_lossy().into_owned()), mtime, image }
}

/// The linked computer's `image:content`.
fn read_reply(reply: &Value) -> Loaded {
    use base64::Engine as _;
    let image = match reply["contentBase64"].as_str() {
        _ if reply["unchanged"] == true => None,
        Some(data) => Some(
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|_| "This image couldn’t be decoded".to_owned())
                .and_then(|bytes| picture(&bytes)),
        ),
        None => Some(Err(reply["error"].as_str().unwrap_or("The other computer couldn’t read this image").to_owned())),
    };
    Loaded {
        path: reply["path"].as_str().filter(|path| !path.is_empty()).map(str::to_owned),
        mtime: reply["mtimeMs"].as_f64().unwrap_or_default(),
        image,
    }
}

impl Entry {
    fn absolute(&self, key: &Key) -> String {
        self.path.clone().unwrap_or_else(|| absolute(key))
    }
}

impl Store {
    fn finish(&mut self, ctx: &Context, key: &Key, loaded: Loaded) {
        let Some(entry) = self.entries.get_mut(key) else { return };
        entry.busy = false;
        let Some(image) = loaded.image else { return };
        entry.path = loaded.path;
        entry.mtime = loaded.mtime;
        match image {
            Ok(image) => {
                let size = vec2(image.width() as f32, image.height() as f32);
                if entry.size != Some(size) || !matches!(entry.state, State::Ready(_)) {
                    self.revision += 1;
                }
                entry.size = Some(size);
                entry.state = State::Ready(ctx.load_texture(&key.1, image, TextureOptions::LINEAR));
            }
            Err(message) => {
                entry.state = State::Failed(message);
                self.revision += 1;
            }
        }
    }

    /// Answers of linked computers: decoded on a thread, like this computer's files.
    fn take_replies(&mut self, ctx: &Context) {
        for (key, entry) in &mut self.entries {
            let Some(result) = entry.reply.as_ref().and_then(Reply::take) else { continue };
            entry.reply = None;
            let (key, tx, ctx) = (key.clone(), self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let loaded = match result {
                    Ok(reply) => read_reply(&reply),
                    Err(message) => Loaded { path: None, mtime: 0.0, image: Some(Err(message)) },
                };
                let _ = tx.send((key, loaded));
                pace::news(&ctx);
            });
        }
    }

    /// Files a finished turn may have written: try the missing ones again and look for changes.
    fn recheck(&mut self, place: &Place) {
        for (_, entry) in self.entries.iter_mut().filter(|((at, _), _)| at == place) {
            match entry.state {
                State::Failed(_) if !entry.busy => {
                    entry.state = State::Idle(false);
                    self.revision += 1;
                }
                State::Ready(_) => entry.stale = true,
                _ => {}
            }
        }
    }

    fn start_wanted(&mut self, ctx: &Context) {
        let mut busy = self.entries.values().filter(|e| e.busy).count();
        for (key, entry) in &mut self.entries {
            let shown = matches!(entry.state, State::Ready(_));
            let wanted = matches!(entry.state, State::Idle(true)) || (entry.stale && shown);
            if !wanted || entry.busy || busy >= MAX_JOBS {
                continue;
            }
            let (place, src) = key;
            let known = shown.then_some(entry.mtime);
            if place.0.is_empty() {
                let (key, tx, ctx) = (key.clone(), self.tx.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let loaded = read_local(&key.1, &key.0.1, known);
                    let _ = tx.send((key, loaded));
                    pace::news(&ctx);
                });
            } else {
                let up = self.places.get(place).is_some_and(|p| p.online && p.able);
                let Some(link) = self.links.get(&place.0).filter(|_| up) else { continue };
                let request = json!({ "type": "image:read", "path": src, "cwd": place.1, "mtimeMs": known.unwrap_or_default() });
                entry.reply = Some(link.request(request));
            }
            entry.stale = false;
            entry.busy = true;
            if !shown {
                entry.state = State::Loading;
            }
            busy += 1;
        }
    }

    fn drop_unseen(&mut self, frame: u64) {
        let bytes = |e: &Entry| if let State::Ready(t) = &e.state { t.byte_size() } else { 0 };
        let mut total: usize = self.entries.values().map(bytes).sum();
        while total > TEXTURE_BUDGET {
            let oldest = self.entries.values_mut().filter(|e| e.seen + 2 < frame && !e.busy && bytes(e) > 0).min_by_key(|e| e.seen);
            let Some(entry) = oldest else { break };
            total -= bytes(entry);
            entry.state = State::Idle(false);
        }
    }

    /// demo: a drawn picture for every path, except "missing" and "loading" ones.
    fn fill_demo(&mut self, ctx: &Context) {
        let wanted: Vec<Key> = self.entries.iter().filter(|(_, e)| matches!(e.state, State::Idle(true))).map(|(k, _)| k.clone()).collect();
        for key in wanted.iter().filter(|k| !k.1.contains("loading")) {
            let image = if key.1.contains("missing") { Err("Image not found".to_owned()) } else { Ok(demo_picture(key.1.contains("tall"))) };
            self.finish(ctx, key, Loaded { path: None, mtime: 0.0, image: Some(image) });
        }
    }
}

fn demo_picture(tall: bool) -> ColorImage {
    let [w, h] = if tall { [360, 640] } else { [960, 600] };
    let mut img = ColorImage::filled([w, h], Color32::BLACK);
    let (cx, cy, r) = (w as f32 * 0.5, h as f32 * 0.5, w.min(h) as f32 * 0.28);
    for y in 0..h {
        for x in 0..w {
            let t = y as f32 / h as f32;
            let sky = [40.0 + 190.0 * t, 60.0 + 70.0 * t, 130.0 - 20.0 * t];
            let inside = (x as f32 - cx).hypot(y as f32 - cy) < r;
            let c = if inside { [250.0, 205.0 - 60.0 * t, 120.0] } else { sky };
            img[(x, y)] = Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8);
        }
    }
    img
}

/// The system's dialog for choosing images; it only sees this computer.
#[cfg(not(target_os = "android"))]
pub fn pick_files() -> Vec<PathBuf> {
    rfd::FileDialog::new().set_title("Attach images").add_filter("Images", &images::EXTENSIONS).pick_files().unwrap_or_default()
}

#[cfg(target_os = "android")]
pub fn pick_files() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_size_keeps_the_shape_and_never_enlarges() {
        assert_eq!(fit(vec2(100.0, 50.0), 400.0), vec2(100.0, 50.0));
        assert_eq!(fit(vec2(1600.0, 800.0), 300.0), vec2(300.0, 150.0));
        assert_eq!(fit(vec2(500.0, 1000.0), 400.0), vec2(160.0, 320.0));
    }

    fn write(path: &Path, side: u32) {
        image::RgbaImage::from_pixel(side, side, image::Rgba([10, 20, 30, 255])).save(path).unwrap();
    }

    /// Runs frames until `done`, as the app does for an image on screen.
    fn run(ctx: &Context, t: &Tokens, turn_active: bool, base: &Path, done: impl Fn(&Store) -> bool) {
        for _ in 0..400 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                set_source(ui.ctx(), Source { turn_active, ..Source::local(base.to_string_lossy().into_owned()) });
                show(ui, t, "", "a.png");
            });
            output.textures_delta.clear();
            if done(&lock(&store(ctx))) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the image never got there");
    }

    #[test]
    fn a_file_is_shown_and_read_again_when_a_turn_wrote_it() {
        use crate::orbit::{config::ThemeMode, theme::Theme};
        let dir = tempfile::tempdir().unwrap();
        let (ctx, t) = (Context::default(), Tokens::build(&Theme::load(ThemeMode::Dark), None, 0.0, 1.0));
        let size = |s: &Store| s.entries.values().next().and_then(|e| e.size);
        let failed = |s: &Store| s.entries.values().any(|e| matches!(e.state, State::Failed(_)));
        run(&ctx, &t, true, dir.path(), failed);
        let before = revision(&ctx);
        write(&dir.path().join("a.png"), 8);
        // The turn that wrote it ends: the missing image is tried again.
        run(&ctx, &t, false, dir.path(), |s| size(s) == Some(Vec2::splat(8.0)));
        assert!(revision(&ctx) > before);
        open(&ctx, "a.png");
        assert_eq!(take_open(&ctx).map(PathBuf::from), Some(dir.path().join("a.png")));
        assert_eq!(take_open(&ctx), None);
        run(&ctx, &t, true, dir.path(), |_| true);
        std::thread::sleep(std::time::Duration::from_millis(20));
        write(&dir.path().join("a.png"), 16);
        run(&ctx, &t, false, dir.path(), |s| size(s) == Some(Vec2::splat(16.0)));
    }

    #[test]
    fn replies_of_a_linked_computer_are_read() {
        assert!(read_reply(&json!({ "unchanged": true })).image.is_none());
        assert_eq!(read_reply(&json!({ "error": "Image not found" })).image.unwrap().unwrap_err(), "Image not found");
        assert!(read_reply(&json!({ "path": "/a.png", "contentBase64": "AAAA" })).image.unwrap().is_err());
    }
}
