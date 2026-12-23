//! Dragging a file or folder out of the file sidebar or a Files tab. Where it lands decides what
//! happens: a chat gets a link (or the image attached), an editor or the tab strip opens it, a
//! terminal gets its quoted path, the inspector pins a Markdown file. Nothing on disk moves.

use egui::{Align2, CornerRadius, DragAndDrop, Id, LayerId, Order, Rect, Response, Stroke, StrokeKind, Ui, vec2};

use super::editor::{highlight::leaf_name, is_previewable};
use super::icons::{Icon, paint_icon};
use super::style::{Current, S2};
use super::typography::CONTROL;
use super::{Acrux, Tab, TabKind, terminal};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraggedFile {
    pub path: String,
    pub is_dir: bool,
    /// The linked computer it is on (its address); `None`: this one.
    pub link: Option<String>,
}

/// Makes a file row the start of a drag.
pub fn source(row: &Response, path: &str, is_dir: bool, link: Option<&str>) {
    if row.drag_started_by(egui::PointerButton::Primary) {
        row.dnd_set_drag_payload(DraggedFile { path: path.to_owned(), is_dir, link: link.map(str::to_owned) });
    }
}

/// What letting go over a part of the window would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drop {
    LinkToChat,
    AttachImage,
    OpenTab,
    InsertPath,
    Pin,
}

impl Drop {
    fn label(self) -> &'static str {
        match self {
            Drop::LinkToChat => "Link to this chat",
            Drop::AttachImage => "Attach this image",
            Drop::OpenTab => "Open in a tab",
            Drop::InsertPath => "Insert its path",
            Drop::Pin => "Show in the inspector",
        }
    }

    /// On tab `tab`'s body.
    fn on_tab(file: &DraggedFile, tab: &Tab) -> Option<Drop> {
        let there = match &tab.kind {
            TabKind::Agent(handle) => {
                let state = handle.state();
                state.remote_peer.then(|| state.peer_url.clone())
            }
            TabKind::Terminal(term) => term.remote.as_ref().map(|link| link.url().to_owned()),
            _ => file.link.clone(),
        };
        // A path means nothing on another computer.
        if there != file.link {
            return None;
        }
        match &tab.kind {
            TabKind::Agent(_) if !file.is_dir && crate::orbit::images::has_extension(std::path::Path::new(&file.path)) => {
                Some(Drop::AttachImage)
            }
            TabKind::Agent(_) => Some(Drop::LinkToChat),
            TabKind::Terminal(_) => Some(Drop::InsertPath),
            TabKind::Editor(_) => Self::on_strip(file),
            TabKind::Usage | TabKind::Files(_) | TabKind::Git(_) | TabKind::App(_) => None,
        }
    }

    pub fn on_strip(file: &DraggedFile) -> Option<Drop> {
        file.link.is_none().then_some(Drop::OpenTab)
    }

    pub fn on_inspector(file: &DraggedFile) -> Option<Drop> {
        (file.link.is_none() && !file.is_dir && is_previewable(&file.path)).then_some(Drop::Pin)
    }
}

/// `path` as one word of `shell`'s command line.
fn quoted(shell: terminal::Shell, path: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+:@%".contains(c);
    if !path.is_empty() && path.chars().all(plain) {
        return path.to_owned();
    }
    match shell {
        terminal::Shell::Cmd => format!("\"{path}\""),
        terminal::Shell::Default if cfg!(windows) => format!("'{}'", path.replace('\'', "''")),
        _ => format!("'{}'", path.replace('\'', r"'\''")),
    }
}

/// Offers `rect` as a landing place while a file is over it, and takes a file dropped there.
/// Call after the part is drawn.
pub fn target(ui: &Ui, rect: Rect, accepts: impl FnOnce(&DraggedFile) -> Option<Drop>) -> Option<(Drop, DraggedFile)> {
    let file = DragAndDrop::payload::<DraggedFile>(ui.ctx())?;
    let over = ui.input(|i| i.pointer.interact_pos()).is_some_and(|at| rect.contains(at));
    if !over {
        return None;
    }
    let drop = accepts(&file)?;
    if let Some(look) = Current::of(ui.ctx()) {
        let t = &*look.t;
        let layer = LayerId::new(Order::Foreground, Id::unique("acrux-file-drop"));
        let painter = ui.ctx().layer_painter(layer);
        painter.rect(rect, t.surface.card_radius, t.accent.gamma_multiply(0.08), Stroke::new(2.0, t.accent), StrokeKind::Inside);
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| d.insert_temp(hint_id(), (pass, drop.label())));
    if !ui.input(|i| i.pointer.any_released()) {
        return None;
    }
    DragAndDrop::take_payload::<DraggedFile>(ui.ctx()).map(|file| (drop, (*file).clone()))
}

fn hint_id() -> Id {
    Id::unique("acrux-file-drop-hint")
}

/// The dragged file's name under the pointer, with what dropping it here does.
pub fn ghost(ctx: &egui::Context) {
    let Some(file) = DragAndDrop::payload::<DraggedFile>(ctx) else { return };
    let (Some(at), Some(look)) = (ctx.pointer_interact_pos(), Current::of(ctx)) else { return };
    let t = &*look.t;
    let hint = ctx.data(|d| d.get_temp::<(u64, &'static str)>(hint_id())).filter(|(pass, _)| *pass == ctx.cumulative_pass_nr());
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("acrux-file-ghost")));
    let text = match hint {
        Some((_, hint)) => format!("{}  ·  {hint}", leaf_name(&file.path)),
        None => leaf_name(&file.path).to_owned(),
    };
    let galley = ctx.fonts_mut(|f| f.layout_job(CONTROL.job(&text, t.text, 360.0)));
    let size = vec2(galley.size().x + 3.0 * S2 + 14.0, 30.0);
    let screen = ctx.content_rect().shrink(S2);
    let mut rect = Align2::LEFT_TOP.anchor_size(at + vec2(14.0, 12.0), size);
    rect = rect.translate(vec2((screen.right() - rect.right()).min(0.0), (screen.bottom() - rect.bottom()).min(0.0)));
    painter.rect(rect, CornerRadius::same(t.surface.ctrl_radius as u8), t.raised, Stroke::new(1.0, t.line), StrokeKind::Inside);
    let icon = if file.is_dir { Icon::Folder } else { Icon::File };
    paint_icon(&painter, icon, rect.left_center() + vec2(S2 + 7.0, 0.0), 13.0, t.accent_strong);
    painter.galley(rect.left_center() + vec2(2.0 * S2 + 14.0, -galley.size().y / 2.0), galley, t.text);
    ctx.set_cursor_icon(if hint.is_some() { egui::CursorIcon::Copy } else { egui::CursorIcon::Grabbing });
}

impl Acrux {
    /// The focused tab's body as a landing place.
    pub(crate) fn drop_on_body(&mut self, ui: &Ui, rect: Rect) {
        let Some(tab) = self.focused() else { return };
        if let Some((drop, file)) = target(ui, rect, |file| Drop::on_tab(file, tab)) {
            self.dropped(drop, &file);
        }
    }

    pub(crate) fn dropped(&mut self, drop: Drop, file: &DraggedFile) {
        match drop {
            Drop::LinkToChat => self.link_to_tab(self.focused_index(), &file.path),
            Drop::AttachImage => self.attach_image(Some(&file.path)),
            Drop::OpenTab if file.is_dir => self.open_files_in(None, Some(file.path.clone().into())),
            Drop::OpenTab => self.open_preview_at(None, file.path.clone().into()),
            Drop::InsertPath => {
                if let Some(term) = self.focused_mut().and_then(Tab::terminal_mut) {
                    let path = quoted(term.shell, &file.path);
                    term.send(&format!("{path} "));
                    term.focus_requested = true;
                }
            }
            Drop::Pin => super::inspector::pin(self, &file.path),
        }
        self.ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_stays_one_word_and_cannot_run_anything() {
        use terminal::Shell;
        assert_eq!(quoted(Shell::Bash, "/home/sam/a.rs"), "/home/sam/a.rs");
        assert_eq!(quoted(Shell::Bash, "/tmp/a b"), "'/tmp/a b'");
        assert_eq!(quoted(Shell::Bash, "/tmp/$(x);it's"), r"'/tmp/$(x);it'\''s'");
        assert_eq!(quoted(Shell::Cmd, r"C:\My Files\a.txt"), "\"C:\\My Files\\a.txt\"");
    }

    #[test]
    fn only_local_markdown_goes_to_the_inspector() {
        let file = |path: &str, is_dir, link: Option<&str>| DraggedFile { path: path.into(), is_dir, link: link.map(str::to_owned) };
        assert_eq!(Drop::on_inspector(&file("/a/PLAN.md", false, None)), Some(Drop::Pin));
        assert_eq!(Drop::on_inspector(&file("/a/main.rs", false, None)), None);
        assert_eq!(Drop::on_inspector(&file("/a/docs.md", true, None)), None);
        assert_eq!(Drop::on_inspector(&file("/a/PLAN.md", false, Some("ws://pc"))), None);
        assert_eq!(Drop::on_strip(&file("/a/PLAN.md", false, Some("ws://pc"))), None);
    }
}
