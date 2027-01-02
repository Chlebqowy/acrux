//! A session row with Orbit mobile's rename and delete buttons, and its rename form
//! (`agy-pocket/android-egui/src/drawer.rs`: `session_row`, `rename_row`, `row_icon_button`).
//! Delete is armed by the first click and done by the second, within [`DELETE_WINDOW`].

use std::time::{Duration, Instant};

use egui::{Color32, Key, Modifiers, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::lists::{Row, row_back, row_content};
use super::{Act, View};
use crate::orbit::session_meta::clean_title;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{gradient_rect, text_left};
use crate::ui::style::Tokens;
use crate::ui::typography::{TEXT, TEXT_BOLD};
use crate::ui::widgets::{DISABLED, focus_ring, interact};

/// Mobile's armed-delete window.
pub const DELETE_WINDOW: Duration = Duration::from_millis(3500);
/// Mobile's `ROW_H` (`.session-item-wrap`).
pub const ROW_H: f32 = 54.0;
/// Mobile's `RENAME_H` (`.session-rename-form`).
pub const RENAME_H: f32 = 50.0;

/// The session being renamed and the title typed so far.
#[derive(Debug, Clone, Default)]
pub struct SessionRename {
    pub id: String,
    pub title: String,
    /// Take the keyboard on the next frame.
    pub focus: bool,
}

/// Whether `id`'s delete is armed (and not yet run out).
pub fn armed(armed: &Option<(String, Instant)>, id: &str) -> bool {
    armed.as_ref().is_some_and(|(at, when)| at == id && when.elapsed() < DELETE_WINDOW)
}

#[derive(Clone, Copy)]
enum RowBtnTone {
    Normal,
    Accent,
    Danger,
}

/// Mobile's `.session-item-wrap`: the row + pin (when pinned) + rename + delete (armed: "Delete" in danger).
/// Returns the row's own response (open the session on click).
#[allow(clippy::too_many_arguments)]
pub fn session_row(ui: &mut Ui, id: &str, x: Row<'_>, selected: bool, pinned: bool, armed: bool, kb: bool, v: &View<'_>, acts: &mut Vec<Act>) -> Response {
    let t = v.t;
    let (wrap, wrap_resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    if !ui.is_rect_visible(wrap) && !kb && !selected && !armed {
        return wrap_resp;
    }
    let hovered = ui.rect_contains_pointer(wrap);
    let inner = wrap.shrink(1.0);
    let cy = inner.center().y;
    let btn_o = if hovered || selected { 1.0 } else { 0.72 };
    // .session-delete-btn (margin-right 4); armed: width auto, padding 0 8, 11px 700.
    let del_w = if armed { TEXT_BOLD.galley(ui, "Delete", t.danger).size().x + 16.0 + 2.0 } else { 28.0 };
    let delete = Rect::from_min_max(pos2(inner.right() - 4.0 - del_w, cy - 14.0), pos2(inner.right() - 4.0, cy + 14.0));
    let mut right = delete.left();
    let rename = (!armed).then(|| {
        let rect = Rect::from_min_max(pos2(right - 4.0 - 28.0, cy - 14.0), pos2(right - 4.0, cy + 14.0));
        right = rect.left();
        rect
    });
    let pin = (!armed && pinned).then(|| {
        let rect = Rect::from_min_max(pos2(right - 2.0 - 24.0, cy - 14.0), pos2(right - 2.0, cy + 14.0));
        right = rect.left();
        rect
    });
    let title = x.title;
    let row = Rect::from_min_max(inner.min, pos2(right, inner.max.y));
    let r = interact(ui, row, ("row", id), &format!("Open session {title}"), true, Some(selected));
    if ui.is_rect_visible(wrap) {
        row_back(ui, wrap, selected, hovered, t);
        // .session-row: padding-right 4.
        row_content(ui, row, row.right() - 4.0, x, t);
        if kb {
            focus_ring(ui, wrap, t.surface.row_radius(), t);
        }
        if let Some(rect) = pin
            && row_icon_button(ui, rect, &format!("Unpin {title}"), Icon::Pin, 1.0, RowBtnTone::Accent, t)
                .tip("Unpin session")
                .clicked()
        {
            acts.push(Act::Pin(id.to_owned(), false));
        }
        if let Some(rect) = rename
            && row_icon_button(ui, rect, &format!("Rename {title}"), Icon::Pencil, btn_o, RowBtnTone::Normal, t).clicked()
        {
            acts.push(Act::RenameStart(id.to_owned(), title.to_owned()));
        }
        if armed {
            let r = interact(ui, delete, ("delete", id), &format!("Confirm deleting {title}"), true, None);
            let p = ui.painter();
            p.rect(delete, t.surface.ctrl_radius, t.danger_tint, Stroke::new(1.0, if r.hovered() { t.border } else { Color32::TRANSPARENT }), StrokeKind::Inside);
            text_left(p, TEXT_BOLD.galley(ui, "Delete", t.danger), delete.left() + 9.0, cy, t.danger);
            if r.tip("Click again to delete").clicked() {
                acts.push(Act::Delete(id.to_owned()));
            }
        } else if row_icon_button(ui, delete, &format!("Delete {title}"), Icon::Trash, btn_o, RowBtnTone::Danger, t).tip("Delete session").clicked() {
            acts.push(Act::ArmDelete(id.to_owned()));
        }
    }
    r
}

/// Mobile's `.session-rename-form`: input (32 high, agent-line border, code background) + Save +
/// Cancel. Enter saves, Esc cancels.
pub fn rename_row(ui: &mut Ui, rename: &SessionRename, selected: bool, kb: bool, v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), RENAME_H), Sense::hover());
    let p = ui.painter().clone();
    if selected {
        gradient_rect(&p, rect, t.surface.row_radius(), &t.soft_grad());
        p.rect_stroke(rect, t.surface.row_radius(), Stroke::new(1.0, t.line), StrokeKind::Inside);
    }
    let inner = rect.shrink(9.0);
    let cy = inner.center().y;
    let cancel = Rect::from_min_max(pos2(inner.right() - 28.0, cy - 14.0), pos2(inner.right(), cy + 14.0));
    let save = cancel.translate(vec2(-32.0, 0.0));
    let input = Rect::from_min_max(pos2(inner.left(), cy - 16.0), pos2(save.left() - 4.0, cy + 16.0));
    let id = ui.make_persistent_id(("acrux-session-rename", &rename.id));
    let focused = ui.memory(|m| m.has_focus(id));
    if focused {
        p.rect_stroke(input.expand(2.0), crate::ui::fx::grow_radius(t.surface.ctrl_radius, 2.0), Stroke::new(2.0, t.soft[0]), StrokeKind::Inside);
    }
    p.rect(input, t.surface.ctrl_radius, t.code, Stroke::new(1.0, if focused { t.fx.agent[0] } else { t.line }), StrokeKind::Inside);
    if rename.focus || kb {
        response.scroll_to_me(None);
    }
    // Read before the field (and before anything else that wants them).
    let (enter, escape) = if focused {
        ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)))
    } else {
        (false, false)
    };
    let field_h = TEXT.galley(ui, " ", t.text).size().y;
    let text_rect = Rect::from_min_max(pos2(input.left() + 8.0, cy - field_h / 2.0), pos2(input.right() - 8.0, cy + field_h / 2.0));
    let mut draft = rename.title.clone();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text_rect).id_salt(id.with("field")));
    let visuals = child.visuals_mut();
    visuals.text_cursor.stroke.color = t.fx.agent[1];
    visuals.selection.bg_fill = t.fx.agent[1].gamma_multiply(0.35);
    let edited = child.add(
        egui::TextEdit::singleline(&mut draft)
            .id(id)
            .font(TEXT.font_id())
            .text_color(t.text)
            .hint_text(egui::RichText::new("New session title").font(TEXT.font_id()).color(t.muted))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_width(text_rect.width()),
    );
    if rename.focus {
        edited.request_focus();
        acts.push(Act::RenameFocused);
    }
    if draft != rename.title {
        acts.push(Act::RenameDraft(draft.clone()));
    }
    let title = clean_title(&draft);
    let can_save = !title.is_empty();
    // .session-rename-action.is-save: fill-grad, on-fill.
    let r = interact(ui, save, "rename-save", "Save session name", can_save, None);
    let o = if can_save { 1.0 } else { DISABLED };
    gradient_rect(&p, save, t.surface.ctrl_radius, &t.fill_grad().gamma_multiply(o));
    paint_icon(&p, Icon::Check, save.center(), 13.0, t.on_fill.gamma_multiply(o));
    let save_clicked = r.tip("Save").clicked();
    let r = interact(ui, cancel, "rename-cancel", "Cancel rename", true, None);
    let (bg, fg) = if r.hovered() { (t.fx.surface_hover, t.text) } else { (t.fx.surface_raised, t.text2) };
    p.rect(cancel, t.surface.ctrl_radius, bg, Stroke::new(1.0, t.border), StrokeKind::Inside);
    paint_icon(&p, Icon::Close, cancel.center(), 13.0, fg);
    if r.tip("Cancel").clicked() || escape {
        acts.push(Act::RenameCancel);
    } else if can_save && (save_clicked || enter) {
        acts.push(Act::RenameSave(rename.id.clone(), title));
    }
}

/// Mobile's `row_icon_button`: muted until hovered, then a raised square (danger: red icon, accent: agent ink).
fn row_icon_button(ui: &Ui, rect: Rect, label: &str, icon: Icon, o: f32, tone: RowBtnTone, t: &Tokens) -> Response {
    let r = interact(ui, rect, label, label, true, None);
    let fg = if r.hovered() {
        ui.painter().rect(rect, t.surface.ctrl_radius, t.fx.surface_hover, Stroke::new(1.0, t.border), StrokeKind::Inside);
        match tone {
            RowBtnTone::Danger => t.danger,
            RowBtnTone::Accent => t.accent_strong,
            RowBtnTone::Normal => t.text,
        }
    } else {
        match tone {
            RowBtnTone::Accent => t.accent_strong,
            RowBtnTone::Normal | RowBtnTone::Danger => t.muted,
        }
    };
    paint_icon(ui.painter(), icon, rect.center(), 14.0, fg.gamma_multiply(o));
    r
}
