//! Images attached to a tab's draft, copied from Orbit mobile
//! (`agy-pocket/android-egui/src/attachments.rs`): chosen, pasted, dropped, or named with
//! `/image <path>`. Sending appends them to the message as `![name](path)`, which the engine turns
//! into the agent's image input. On a linked computer's tab, images of this one are uploaded first
//! (`image:upload`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{ColorImage, Context, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use serde_json::json;

use super::icons::{Icon, paint_icon};
use super::style::Tokens;
use super::tip::Tip;
use super::typography::{CONTROL, Ink};
use super::{Acrux, Tab, composer, pace};
use crate::orbit::images;
use crate::orbit::remote::link::{PeerLink, Reply};
use crate::orbit::state::{AppState, ConnectionState};

const MAX_IMAGES: usize = 8;
const CHIP_H: f32 = 24.0;
const CHIP_W: f32 = 220.0;

enum Step {
    Path(String),
    Sent(Reply),
}

enum State {
    /// Being read, or stored, on a thread.
    Reading(Receiver<Result<Step, String>>),
    Uploading(Reply),
    Ready(String),
}

struct Attachment {
    name: String,
    state: State,
}

/// An image of this computer.
pub enum Picked {
    File(PathBuf),
    Pixels(Arc<ColorImage>),
}

#[derive(Default)]
pub struct Attachments {
    items: Vec<Attachment>,
    /// The linked computer the paths are on (`Some(None)`: this one); `None` until it is known.
    place: Option<Option<String>>,
}

impl Attachments {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Every image is where the agent can read it.
    pub fn ready(&self) -> bool {
        self.items.iter().all(|a| matches!(a.state, State::Ready(_)))
    }

    /// The height the row adds to the composer, `gap` included.
    pub fn height(&self, gap: f32) -> f32 {
        if self.items.is_empty() { 0.0 } else { CHIP_H + gap }
    }

    /// `text` and the images that are ready, as one message.
    pub fn message(&self, text: &str) -> String {
        let images: Vec<String> = self
            .items
            .iter()
            .filter_map(|a| match &a.state {
                State::Ready(path) => Some(images::markdown(&a.name, path)),
                State::Reading(_) | State::Uploading(_) => None,
            })
            .collect();
        match (text.trim().is_empty(), images.is_empty()) {
            (_, true) => text.to_owned(),
            (true, false) => images.join("\n"),
            (false, false) => format!("{}\n\n{}", text.trim_end(), images.join("\n")),
        }
    }

    /// [`Self::message`], whose images leave the draft.
    pub fn attach_to(&mut self, text: &str) -> String {
        let message = self.message(text);
        self.items.clear();
        message
    }

    /// Takes the images out of `message`, in place of those that were ready, and returns its text.
    pub fn restore(&mut self, message: &str) -> String {
        let (text, images) = images::split(message);
        self.items.retain(|a| !matches!(a.state, State::Ready(_)));
        self.items.extend(images.into_iter().map(|(alt, path)| {
            let name = if alt.is_empty() { file_name(&path).to_owned() } else { alt };
            Attachment { name, state: State::Ready(path) }
        }));
        text
    }

    pub fn remove_last(&mut self) -> bool {
        self.items.pop().is_some()
    }

    fn add(&mut self, name: String, state: State) {
        self.items.push(Attachment { name, state });
    }

    /// Takes what was read and uploaded. Returns what went wrong.
    fn poll(&mut self) -> Option<String> {
        let mut failed = None;
        self.items.retain_mut(|a| {
            let step = match &a.state {
                State::Ready(_) => return true,
                State::Reading(rx) => match rx.try_recv() {
                    Ok(step) => step,
                    Err(TryRecvError::Empty) => return true,
                    Err(TryRecvError::Disconnected) => Err("it couldn’t be read".to_owned()),
                },
                State::Uploading(reply) => match reply.take() {
                    Some(reply) => reply.and_then(|r| match r["path"].as_str() {
                        Some(path) => Ok(Step::Path(path.to_owned())),
                        None => Err(r["error"].as_str().unwrap_or("the other computer refused").to_owned()),
                    }),
                    None => return true,
                },
            };
            match step {
                Ok(Step::Path(path)) => a.state = State::Ready(path),
                Ok(Step::Sent(reply)) => a.state = State::Uploading(reply),
                Err(why) => {
                    failed = Some(format!("Couldn’t attach {}: {why}", a.name));
                    return false;
                }
            }
            true
        });
        failed
    }

    /// The row of chips at the top of `content`; a click removes one. Returns the rest of `content`.
    pub fn show(&mut self, ui: &mut Ui, t: &Tokens, content: Rect, gap: f32, peer: Option<&str>) -> Rect {
        if self.items.is_empty() {
            return content;
        }
        let row = Rect::from_min_max(content.min, pos2(content.right(), content.top() + CHIP_H));
        let mut row_ui = ui.new_child(UiBuilder::new().max_rect(row).id_salt("composer-attachments"));
        row_ui.set_clip_rect(ui.clip_rect().intersect(row.expand(1.0)));
        let mut removed = None;
        egui::ScrollArea::horizontal()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .scroll_source(egui::scroll_area::ScrollSource::ALL)
            .show(&mut row_ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (i, a) in self.items.iter().enumerate() {
                        let text = match a.state {
                            State::Ready(_) => a.name.clone(),
                            State::Reading(_) => format!("Reading · {}", a.name),
                            State::Uploading(_) => format!("Uploading · {}", a.name),
                        };
                        let ink = if matches!(a.state, State::Ready(_)) { Ink::Accent } else { Ink::Muted };
                        let label = format!("Remove {}", a.name);
                        let fg = crate::ui::file_manager::filename(&a.name, peer, t).unwrap_or(t.ink(ink));
                        if chip(ui, t, &text, fg, &label).tip("Remove image").clicked() {
                            removed = Some(i);
                        }
                    }
                });
            });
        if let Some(i) = removed {
            self.items.remove(i);
        }
        content.with_min_y(row.bottom() + gap)
    }

    /// demo: one image there already, one on its way.
    pub fn demo() -> Self {
        let mut images = Self::default();
        images.add("sunset.png".to_owned(), State::Ready("/demo/sunset.png".to_owned()));
        // Nothing ever answers.
        let (tx, rx) = channel();
        std::mem::forget(tx);
        images.add("phone screenshot.png".to_owned(), State::Reading(rx));
        images
    }
}

/// Mobile's `style.rs` `Chip` with a close icon.
fn chip(ui: &mut Ui, t: &Tokens, text: &str, fg: egui::Color32, label: &str) -> egui::Response {
    let (pad, lead) = (8.0, 11.0 + 4.0);
    let g = CONTROL.galley_ellipsized(ui, text, fg, CHIP_W - 2.0 * pad - lead);
    let h = (g.size().y + 6.0).clamp(22.0, CHIP_H);
    let (rect, resp) = ui.allocate_exact_size(vec2(2.0 * pad + lead + g.size().x, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let tint = if resp.is_pointer_button_down_on() { 1.15 } else { 1.0 };
    let radius = t.surface.pill_radius(h);
    let p = ui.painter();
    p.rect(rect, radius, t.soft[0].gamma_multiply(tint), Stroke::new(1.0, t.line), StrokeKind::Inside);
    paint_icon(p, Icon::Close, pos2(rect.left() + pad + 5.5, rect.center().y), 11.0, fg);
    p.galley(pos2(rect.left() + pad + lead, rect.center().y - g.size().y / 2.0), g, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl Tab {
    /// The draft and its images, as one text to keep.
    pub fn draft_message(&self) -> String {
        self.images.message(&self.draft)
    }

    /// Puts a kept or sent message back into the composer.
    pub fn set_draft_message(&mut self, message: &str) {
        self.draft = self.images.restore(message);
    }

    /// Nothing written, attached or put aside.
    pub fn draft_is_empty(&self) -> bool {
        self.draft.is_empty() && self.stash.is_empty() && self.images.is_empty()
    }
}

/// Why the tab's agent can't take images, if so.
pub fn unsupported(s: &AppState) -> Option<&'static str> {
    if s.remote_peer && !s.peer.images {
        Some("Update the other computer to attach images")
    } else if s.runs_local_coder() {
        Some("The local coder can’t see images")
    } else if s.models.iter().any(|m| m.id == s.active_model_id() && m.images == Some(false)) {
        Some("This model can’t see images")
    } else {
        None
    }
}

/// Reads `picked` and puts it where the tab's agent can read it: this disk, or the computer
/// behind `link`.
fn prepare(picked: Picked, name: &str, link: Option<&PeerLink>) -> Result<Step, String> {
    let bytes = match picked {
        Picked::File(path) => {
            // Read in any case: what can't be read is said now, not by the agent.
            let limit = if link.is_some() { images::WIRE_MAX } else { usize::MAX };
            let image = images::read(&path, limit)?;
            if link.is_none() {
                return Ok(Step::Path(path.to_string_lossy().into_owned()));
            }
            image.bytes
        }
        Picked::Pixels(pixels) => {
            let [w, h] = pixels.size.map(|side| side as u32);
            let rgba = pixels.pixels.iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
            let image = image::RgbaImage::from_raw(w, h, rgba).ok_or("bad image data")?;
            let mut png = std::io::Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
            images::within(png.into_inner(), images::WIRE_MAX)?.1
        }
    };
    if let Some(link) = link {
        use base64::Engine as _;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        return Ok(Step::Sent(link.request(json!({ "type": "image:upload", "name": name, "contentBase64": data }))));
    }
    let folder = images::folder("uploads").ok_or("no folder to keep it in")?;
    images::save(&folder, &bytes, name).map(|path| Step::Path(path.to_string_lossy().into_owned()))
}

impl Acrux {
    /// Why an image can't be attached to the focused tab now, if so.
    fn attach_problem(&self) -> Option<&'static str> {
        let Some(state) = self.active_state() else { return Some("Open an agent tab to attach images") };
        if state.connection != ConnectionState::Connected && state.connection != ConnectionState::Demo {
            return Some("Connect to the agent to attach images");
        }
        let full = self.focused().is_some_and(|tab| tab.images.items.len() >= MAX_IMAGES);
        unsupported(&state).or_else(|| full.then_some("A message can have up to 8 images"))
    }

    /// The composer's image button, and `/image [path]`: without a path the system's dialog asks.
    /// A path is on the computer the agent runs on.
    pub(crate) fn attach_image(&mut self, path: Option<&str>) {
        if let Some(problem) = self.attach_problem() {
            self.set_toast(problem);
            return;
        }
        let Some(path) = path else {
            if self.demo.is_some() {
                self.set_toast("Choose images");
                return;
            }
            if cfg!(target_os = "android") {
                self.set_toast("Usage: /image <path>");
                return;
            }
            let files = super::images::pick_files();
            self.attach(files.into_iter().map(Picked::File));
            return;
        };
        let path = path.trim_matches(['"', '\'']);
        let Some(state) = self.active_state() else { return };
        if !state.remote_peer {
            match images::resolve(path, Path::new(&state.cwd)) {
                Some(file) => self.attach([Picked::File(file)]),
                None => self.set_toast("Usage: /image <path>"),
            }
            return;
        }
        let path = if path.starts_with(['/', '~']) || path.contains(':') {
            path.to_owned()
        } else {
            format!("{}/{path}", state.cwd.trim_end_matches('/'))
        };
        if let Some(tab) = self.focused_mut() {
            tab.images.place = Some(Some(state.peer_url.clone()));
            tab.images.add(file_name(&path).to_owned(), State::Ready(path));
        }
        self.focus_composer = true;
    }

    /// Attaches images of this computer to the focused tab's draft.
    pub(crate) fn attach(&mut self, picked: impl IntoIterator<Item = Picked>) {
        for picked in picked {
            if let Some(problem) = self.attach_problem() {
                self.set_toast(problem);
                return;
            }
            let Some(state) = self.active_state() else { return };
            let link = if state.remote_peer { self.tab_link(&state) } else { None };
            if state.remote_peer && link.is_none() {
                self.set_toast("The linked computer is disconnected");
                return;
            }
            let name = match &picked {
                Picked::File(path) => path.file_name().map_or_else(|| "image".to_owned(), |n| n.to_string_lossy().into_owned()),
                Picked::Pixels(_) => "pasted.png".to_owned(),
            };
            let (tx, rx) = channel();
            let (ctx, sent_name) = (self.ctx.clone(), name.clone());
            if self.demo.is_some() {
                let _ = tx.send(Ok(Step::Path(format!("/demo/{name}"))));
            } else {
                std::thread::spawn(move || {
                    let _ = tx.send(prepare(picked, &sent_name, link.as_ref()));
                    pace::news(&ctx);
                });
            }
            if let Some(tab) = self.focused_mut() {
                tab.images.place = Some(state.remote_peer.then(|| state.peer_url.clone()));
                tab.images.add(name, State::Reading(rx));
            }
            self.focus_composer = true;
        }
    }

    /// Once a frame while an agent tab shows: images pasted into its composer or dropped on the
    /// window, and those that were read or uploaded meanwhile.
    pub(crate) fn poll_attachments(&mut self, ctx: &Context, state: &AppState) {
        if self.overlay == super::Overlay::None {
            let typing = self.focused().is_some_and(|tab| ctx.memory(|m| m.has_focus(composer::field_id(tab))));
            let mut picked = Vec::new();
            ctx.input_mut(|input| {
                if typing {
                    input.events.retain(|event| {
                        if let egui::Event::PasteImage(pixels) = event {
                            picked.push(Picked::Pixels(Arc::clone(pixels)));
                        }
                        !matches!(event, egui::Event::PasteImage(_))
                    });
                }
                input.raw.dropped_files.retain(|file| {
                    let image = images::has_extension(file.path());
                    if image {
                        picked.push(Picked::File(file.path().to_owned()));
                    }
                    !image
                });
            });
            self.attach(picked);
        }
        let place = state.remote_peer.then(|| state.peer_url.clone());
        let connected = matches!(state.connection, ConnectionState::Connected | ConnectionState::Demo);
        let Some(tab) = self.focused_mut().filter(|tab| !tab.images.is_empty()) else { return };
        let mut problem = tab.images.poll();
        if connected && tab.images.place.get_or_insert_with(|| place.clone()) != &place {
            tab.images = Attachments::default();
            problem = Some("Attached images removed: they were on the other computer".to_owned());
        }
        if let Some(problem) = problem {
            self.set_toast(problem);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sending_moves_the_images_into_the_message_and_a_kept_one_brings_them_back() {
        let mut a = Attachments::default();
        a.add("cat.png".into(), State::Ready("/demo/cat.png".into()));
        a.add("my [old] cat.png".into(), State::Ready("/demo/my [old] cat.png".into()));
        assert!(a.ready());
        let sent = a.attach_to("Compare");
        assert_eq!(sent, "Compare\n\n![cat.png](/demo/cat.png)\n![my  old  cat.png](</demo/my [old] cat.png>)");
        assert!(a.is_empty());
        assert_eq!(a.restore(&sent), "Compare");
        assert_eq!(a.message("Compare"), sent);
        // Other text stays as it is, and what is still being read stays attached.
        a.items.clear();
        let (_tx, rx) = channel();
        a.add("late.png".into(), State::Reading(rx));
        assert_eq!(a.restore(" a ![x](rel.png) "), " a ![x](rel.png) ");
        assert!(!a.ready() && !a.is_empty());
        assert_eq!(a.message("hi "), "hi ");
        a.items.clear();
        a.add("cat.png".into(), State::Ready("/demo/cat.png".into()));
        assert_eq!(a.attach_to(" "), "![cat.png](/demo/cat.png)");
    }

    #[test]
    fn uploads_end_in_a_path_or_a_message() {
        let mut a = Attachments::default();
        a.add("cat.png".into(), State::Uploading(Reply::ready(json!({ "type": "image:uploaded", "path": "/home/sam/cat.png" }))));
        assert_eq!(a.poll(), None);
        assert_eq!(a.message(""), "![cat.png](/home/sam/cat.png)");
        a.add("dog.png".into(), State::Uploading(Reply::ready(json!({ "type": "image:uploaded", "error": "too large" }))));
        assert_eq!(a.poll().as_deref(), Some("Couldn’t attach dog.png: too large"));
        assert_eq!(a.items.len(), 1);
    }

    #[test]
    fn a_file_stays_where_it_is_and_a_bad_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        image::RgbaImage::new(4, 4).save(&path).unwrap();
        let Ok(Step::Path(found)) = prepare(Picked::File(path.clone()), "a.png", None) else { panic!("not attached") };
        assert_eq!(Path::new(&found), path);
        std::fs::write(&path, "text").unwrap();
        assert!(prepare(Picked::File(path), "a.png", None).is_err());
    }
}
