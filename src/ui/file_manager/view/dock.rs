//! The file manager as a sidebar (`ui::file_sidebar`): the tab's own toolbar, path bar, rows and
//! keys in the AI sidebar's frame (`ui::sidebar`: brand head, footer, rail). Rows are lower and
//! keep their actions in the right-click menu.

use egui::{Id, Key, Modifiers, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use super::{META, Request, TEXT, action_bar, entry_row, fields, keyboard};
use crate::orbit::config::ThemeMode;
use crate::ui::editor::is_previewable;
use crate::ui::file_drag;
use crate::ui::file_manager::{FileAction, FileManagerState};
use crate::ui::file_sidebar::square;
use crate::ui::fx::Fx;
use crate::ui::fx::selected_line::paint_selected_line;
use crate::ui::icons::{Icon, paint_acrux_mark};
use crate::ui::menus::context::{self, Entry};
use crate::ui::sidebar::{foot, top};
use crate::ui::style::Tokens;
use crate::ui::typography::{HEADING, Ink};
use crate::ui::widgets::{Btn, focus_ring, hairline, icon_button, sm_button};

const PAD: f32 = 14.0;
const ROW: f32 = 30.0;
/// The plain header's height (the inspector's).
const HEAD: f32 = 56.0;

/// What the sidebar asks for; applied after drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    File(FileAction),
    Hide,
    /// Esc with nothing open: back to the tab.
    Leave,
    CycleTheme(i32),
    Settings,
    /// Back to AI mode.
    AiMode,
}

pub struct View {
    pub manual: bool,
    pub theme: ThemeMode,
    /// The sidebar has the keyboard.
    pub keyboard: bool,
}

pub fn show(ui: &mut Ui, rect: Rect, fm: &mut FileManagerState, t: &Tokens, v: &View) -> Vec<Act> {
    let base_id = Id::unique("acrux-file-sidebar");
    let (path_id, new_item_id) = (base_id.with("files-path"), base_id.with("files-new-item"));
    let mut acts = Vec::new();
    let mut pending = Request::default();
    if v.keyboard {
        keyboard(ui, fm, path_id, new_item_id, &mut pending);
    }
    let inner = Rect::from_min_max(pos2(rect.left() + PAD, rect.top()), pos2(rect.right() - 1.0 - PAD, rect.bottom()));
    let top = if v.manual {
        let head = Rect::from_min_size(pos2(inner.left(), inner.top() + 10.0), vec2(inner.width(), top::HEAD_H));
        if top::brand(ui, head, "Hide files (Alt+Shift+B)", t) {
            acts.push(Act::Hide);
        }
        head.bottom() + 10.0
    } else {
        let cy = rect.top() + HEAD / 2.0;
        let title = HEADING.galley(ui, "Files", t.ink(Ink::Primary));
        ui.painter().galley(pos2(inner.left(), cy - title.size().y / 2.0), title, t.text);
        if icon_button(ui, square(pos2(inner.right() - 10.0, cy), 28.0), "Hide files (Alt+Shift+B)", Icon::Close, 15.0, true, t).clicked() {
            acts.push(Act::Hide);
        }
        hairline(ui, rect.left()..=rect.right() - 1.0, rect.top() + HEAD, t);
        rect.top() + HEAD + 10.0
    };
    let bottom = if v.manual { foot::top(rect) } else { rect.bottom() - 10.0 };
    let mut body = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), bottom))));
    body.spacing_mut().item_spacing = vec2(8.0, 8.0);
    action_bar(&mut body, base_id, fm, &[], t, &mut pending);
    let escaped = fields(&mut body, fm, path_id, new_item_id, t, &mut pending);
    if !fm.dir_error.is_empty() {
        body.label(TEXT.rich(&fm.dir_error).color(t.danger));
    }
    rows(&mut body, base_id, fm, t, v, &mut pending);

    if v.manual {
        hairline(ui, rect.left()..=rect.right() - 1.0, bottom, t);
        footer(ui, inner, bottom, t, v.theme, &mut acts);
    }
    let escape = v.keyboard && !escaped && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if escape && fm.confirm_trash.take().is_none() && fm.creating.take().is_none() {
        acts.push(Act::Leave);
    }
    acts.extend(pending.apply(fm).map(Act::File));
    acts
}

fn rows(ui: &mut Ui, base_id: Id, fm: &mut FileManagerState, t: &Tokens, v: &View, pending: &mut Request) {
    const COUNT_H: f32 = 22.0;
    let fx_now = Fx::of(ui.ctx());
    let agent = [t.ramp[0], t.ramp[1], t.ramp[2]];
    let reveal = std::mem::take(&mut fm.reveal);
    let height = (ui.available_height() - COUNT_H).max(ROW);
    let entries: Vec<_> = fm.dirs.iter().map(|e| (e, true)).chain(fm.files.iter().map(|e| (e, false))).collect();
    let mut selected_idx = fm.selected_idx;
    let mut confirm_trash = fm.confirm_trash.clone();
    egui::ScrollArea::vertical().id_salt((base_id, "entries")).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        if entries.is_empty() {
            ui.label(TEXT.rich("Empty folder.").color(t.muted));
        }
        for (index, (entry, is_dir)) in entries.iter().copied().enumerate() {
            let selected = index == fm.selected_idx;
            let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ROW));
            if !ui.is_rect_visible(row) && !(selected && reveal) {
                ui.allocate_space(row.size());
                continue;
            }
            if selected {
                paint_selected_line(ui.painter(), row, agent, fx_now, None);
                if v.keyboard {
                    fx_now.animate(ui.ctx());
                    focus_ring(ui, row.shrink(1.5), t.surface.ctrl_radius, t);
                }
                if reveal {
                    ui.scroll_to_rect(row, None);
                }
            }
            let armed = confirm_trash.as_deref() == Some(entry.path.as_str());
            let name = if armed { format!("{} · Del again to trash", entry.name) } else { entry.name.clone() };
            let resp = entry_row(ui, t, &entry.path, &name, is_dir, selected, entry.ls_style, ROW);
            file_drag::source(&resp, &entry.path, is_dir, None);
            if resp.secondary_clicked() {
                selected_idx = index;
            }
            if resp.clicked() {
                selected_idx = index;
                pending.queue(if is_dir { Request::Browse(entry.path.clone()) } else { Request::open(&entry.path) });
            }
            if let Some(choice) = menu(&resp, &entry.path, is_dir) {
                selected_idx = index;
                match choice {
                    Choice::Ask(request) => pending.queue(request),
                    Choice::CopyPath => ui.ctx().copy_text(entry.path.clone()),
                    Choice::Trash if armed => pending.queue(Request::Trash(entry.path.clone())),
                    Choice::Trash => confirm_trash = Some(entry.path.clone()),
                }
            }
        }
    });
    fm.selected_idx = selected_idx;
    fm.confirm_trash = confirm_trash;
    let count = format!("{} folders · {} files", fm.dirs.len(), fm.files.len());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
    let galley = META.galley_ellipsized(ui, &count, t.muted, rect.width());
    ui.painter().galley(pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0), galley, t.muted);
}

enum Choice {
    Ask(Request),
    CopyPath,
    /// Arms it: Del again (or clicking this twice) moves it to the trash folder.
    Trash,
}

/// A row's right-click menu.
fn menu(row: &egui::Response, path: &str, is_dir: bool) -> Option<Choice> {
    let p = || path.to_owned();
    let mut items = if is_dir {
        vec![
            ("Open", "Enter", Choice::Ask(Request::Browse(p()))),
            ("Open in terminal", "Shift+T", Choice::Ask(Request::Terminal(p()))),
            ("Open in default app", "O", Choice::Ask(Request::External(p()))),
        ]
    } else {
        vec![
            ("Open", "Enter", Choice::Ask(Request::open(path))),
            ("Edit", "E", Choice::Ask(Request::Editor(p()))),
            ("Open in default app", "O", Choice::Ask(Request::External(p()))),
            ("Link to chat", "C", Choice::Ask(Request::Link(p()))),
        ]
    };
    if !is_dir && is_previewable(path) {
        items.push(("Show in inspector", "I", Choice::Ask(Request::Pin(p()))));
    }
    items.push(("Copy path", "", Choice::CopyPath));
    if !is_dir {
        items.push(("Move to trash", "Del", Choice::Trash));
    }
    let entries: Vec<_> = items.iter().map(|(label, keys, _)| Entry::new(label).keys(keys)).collect();
    let chosen = context::show(row, &entries)?;
    items.into_iter().nth(chosen).map(|(_, _, choice)| choice)
}

/// Theme, back to AI mode, settings.
fn footer(ui: &Ui, inner: Rect, top: f32, t: &Tokens, theme: ThemeMode, acts: &mut Vec<Act>) {
    use crate::ui::tip::Tip;
    let cy = top + foot::FOOT_H / 2.0;
    let half = foot::BTN_H / 2.0;
    let left = square(pos2(inner.left() + half, cy), foot::BTN_H);
    let right = square(pos2(inner.right() - half, cy), foot::BTN_H);
    acts.extend(foot::theme_button(ui, left, t, theme).map(Act::CycleTheme));
    let middle = Rect::from_min_max(pos2(left.right() + 4.0, cy - 18.0), pos2(right.left() - 4.0, cy + 18.0));
    if sm_button(ui, middle, Btn::Secondary, Some((Icon::Spark, 14.0)), "AI mode", true, t).tip("Switch to AI mode (Alt+M)").clicked() {
        acts.push(Act::AiMode);
    }
    if foot::settings_button(ui, right, t) {
        acts.push(Act::Settings);
    }
}

/// Folded in Manual mode: the mark, the show button, AI mode, theme and settings.
pub fn rail(ui: &mut Ui, rect: Rect, t: &Tokens, theme: ThemeMode) -> Vec<Act> {
    let mut acts = Vec::new();
    let x = rect.center().x - 0.5;
    paint_acrux_mark(ui.painter(), pos2(x, rect.top() + 32.0), 28.0, t);
    if icon_button(ui, square(pos2(x, rect.top() + 72.0), 36.0), "Show files (Alt+Shift+B)", Icon::Folder, 17.0, true, t).clicked() {
        acts.push(Act::Hide);
    }
    let bottom = square(pos2(x, rect.bottom() - 30.0), 36.0);
    if foot::settings_button(ui, bottom, t) {
        acts.push(Act::Settings);
    }
    acts.extend(foot::theme_button(ui, bottom.translate(vec2(0.0, -42.0)), t, theme).map(Act::CycleTheme));
    if icon_button(ui, bottom.translate(vec2(0.0, -84.0)), "Switch to AI mode (Alt+M)", Icon::Spark, 17.0, true, t).clicked() {
        acts.push(Act::AiMode);
    }
    acts
}
