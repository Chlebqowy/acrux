//! Document: a Markdown file kept in view beside the work (a plan, notes, a spec). Dropped here
//! from the file sidebar, picked from the project's usual ones, or sent with a file row's `I`.
//! It is read again when it changes on disk, so a plan an editor or agent rewrites stays current.

use egui::{Sense, Ui, pos2, vec2};

use super::card::{self, Head};
use super::{Act, Row, Section, View};
use crate::ui::editor::highlight::leaf_name;
use crate::ui::file_sidebar::square;
use crate::ui::icons::Icon;
use crate::ui::typography::{Ink, META};
use crate::ui::widgets::{self, Btn};
use crate::ui::{Acrux, images, markdown};

/// Largest file shown.
const MAX: u64 = 1024 * 1024;
/// What an empty card offers when the project has them.
const USUAL: [&str; 5] = ["PLAN.md", "TODO.md", "README.md", "ARCHITECTURE.md", "AGENTS.md"];

#[derive(Debug, Clone, Default)]
pub struct Document {
    path: Option<String>,
    text: String,
    error: Option<String>,
    stamp: Option<std::time::SystemTime>,
    checked: f64,
    /// Files to pick from while none is pinned.
    pub(super) offers: Vec<String>,
}

impl Document {
    pub(super) fn pinned(&self) -> bool {
        self.path.is_some()
    }
}

/// Follows the pinned path and reads the file again when it changed, at most once a second.
pub(super) fn refresh(acrux: &mut Acrux) {
    let moved = acrux.document.path != acrux.prefs.inspector_doc;
    if !moved && acrux.now - acrux.document.checked < 1.0 && acrux.document.checked > 0.0 {
        return;
    }
    let path = acrux.prefs.inspector_doc.clone();
    if acrux.demo.is_some() {
        demo(&mut acrux.document, path);
        return;
    }
    acrux.document.checked = acrux.now;
    let Some(path) = path else {
        let dir = acrux.tasks.project.as_ref().map_or_else(|| acrux.sidebar_dir(), |p| p.dir.clone());
        let offers = USUAL.iter().map(|name| dir.join(name)).filter(|p| p.is_file());
        let offers = offers.map(|p| p.to_string_lossy().into_owned()).collect();
        acrux.document = Document { checked: acrux.now, offers, ..Default::default() };
        return;
    };
    let file = std::path::Path::new(&path);
    let stamp = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    if !moved && stamp.is_some() && stamp == acrux.document.stamp {
        return;
    }
    let read = crate::file_io::read(file, MAX).map_err(|e| e.to_string());
    let text = read.and_then(|(bytes, _)| String::from_utf8(bytes).map_err(|_| "It isn't UTF-8 text".to_owned()));
    let (text, error) = match text {
        Ok(text) => (text, None),
        Err(error) => (String::new(), Some(error)),
    };
    let checked = acrux.now;
    acrux.document = Document { path: Some(path), text, error, stamp, checked, offers: Vec::new() };
}

fn demo(doc: &mut Document, path: Option<String>) {
    let text = "# Plan\n\n1. Read the **layout** code\n2. Add the `files` panel\n3. Test it at 720 × 480\n\n- [x] Keys\n- [ ] Screenshots\n\n> Keep the AI part optional.\n";
    doc.offers = ["PLAN.md", "README.md", "ARCHITECTURE.md"].map(|n| format!("~/projects/acrux/{n}")).to_vec();
    doc.text = if path.is_some() { text.to_owned() } else { String::new() };
    doc.path = path;
}

pub fn card(ui: &mut Ui, v: &View<'_>, max_height: f32, acts: &mut Vec<Act>) {
    let doc = v.document;
    let name = doc.path.as_deref().map(leaf_name);
    let head = Head {
        section: Section::Document,
        icon: Icon::File,
        title: "Document",
        meta: if doc.pinned() { String::new() } else { "None".into() },
        meta_ink: Ink::Muted,
        progress: None,
    };
    card::card(ui, v, acts, head, |ui, acts| {
        let t = v.t;
        let (Some(path), Some(name)) = (&doc.path, name) else {
            card::empty(ui, "Drop a Markdown file here to keep it in view.", t);
            for (i, offer) in doc.offers.iter().enumerate() {
                let (rect, _) = card::row(ui, 32.0, Sense::hover());
                v.ring(ui, Row::OfferedDocument(i), rect, t.surface.ctrl_radius);
                if widgets::button(ui, rect, Btn::Secondary, t.surface.ctrl_radius, Some((Icon::File, 13.0)), leaf_name(offer), true, t).clicked() {
                    acts.push(Act::Select(Section::Document, i + 1));
                    acts.push(Act::Pin(Some(offer.clone())));
                }
            }
            return;
        };
        let (line, resp) = card::row(ui, 28.0, Sense::hover());
        let close = square(pos2(line.right() - 14.0, line.center().y), 28.0);
        let edit = close.translate(vec2(-30.0, 0.0));
        let label = META.galley_ellipsized(ui, name, t.ink(Ink::Secondary), edit.left() - line.left() - 8.0);
        card::put(ui.painter(), label, line.left(), line.center().y);
        crate::ui::tip::Tip::tip(resp, path);
        v.ring(ui, Row::EditDocument, edit, t.surface.ctrl_radius);
        if widgets::icon_button(ui, edit, "Edit in a tab", Icon::Pencil, 14.0, true, t).clicked() {
            acts.push(Act::EditDocument);
        }
        if widgets::icon_button(ui, close, "Take it down", Icon::Close, 13.0, true, t).clicked() {
            acts.push(Act::Pin(None));
        }
        if let Some(error) = &doc.error {
            card::empty(ui, &format!("Can't show it: {error}"), t);
            return;
        }
        if doc.text.trim().is_empty() {
            card::empty(ui, "Empty document", t);
            return;
        }
        // Images are relative to the file.
        let folder = std::path::Path::new(path).parent().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default();
        images::set_source(ui.ctx(), images::Source::local(folder));
        egui::ScrollArea::vertical()
            .id_salt(("inspector-document", path))
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                markdown::show(ui, &doc.text, true, t);
            });
    });
}
