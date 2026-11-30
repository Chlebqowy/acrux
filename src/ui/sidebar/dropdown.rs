//! The list a sidebar control opens under itself (workspaces, models, modes, effort): the same
//! rows for the mouse and the keyboard (Deck's pickers, drawn as an egui area in the window).

use crate::ui::fonts::{Weight::*, mono, sans};
use egui::{Align, Id, Order, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{Act, Section, View, options};
use crate::orbit::state::PickerOption;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{gradient_rect, one_line, path_tail, text_left};
use crate::ui::style::{R_LG, T_SMALL};
use crate::ui::widgets::R_CTRL;

const ROW_H: f32 = 30.0;
const MAX_ROWS: f32 = 8.0;
/// The row that picks another folder.
const OPEN_FOLDER: &str = "Open folder…";

/// Shows the list of `section` under its control; `inner` is the sidebar's padded area.
pub fn show(ui: &Ui, inner: Rect, section: Section, v: &View<'_>, acts: &mut Vec<Act>) {
    let Some(s) = v.state.as_deref() else { return };
    let Some(kind) = section.picker() else { return };
    let Some(anchor) = super::top::layout(inner).anchor(section) else { return };
    let mut rows = options(section, s);
    let folder = section == Section::Workspace;
    if folder {
        rows.push(PickerOption { id: String::new(), label: OPEN_FOLDER.to_owned(), description: String::new(), active: false });
    }
    let t = v.t;
    // Keyboard highlight: shown whenever this list is the keyboard section.
    let highlight = (v.nav.section == section).then_some(v.nav.index);
    let width = inner.width();
    let area = egui::Area::new(Id::unique("acrux-sidebar-list").with(section as u8))
        .order(Order::Foreground)
        .fixed_pos(pos2(inner.left(), anchor.bottom() + 4.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(t.overlay)
                .stroke(Stroke::new(1.0, t.border_strong))
                .corner_radius(R_LG)
                .inner_margin(4)
                .show(ui, |ui| {
                    ui.set_width(width - 8.0);
                    egui::ScrollArea::vertical()
                        .max_height(ROW_H * MAX_ROWS)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                            if rows.is_empty() {
                                ui.label(egui::RichText::new("Nothing to choose yet").color(t.muted).size(T_SMALL));
                            }
                            for (i, row) in rows.iter().enumerate() {
                                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                                let lit = highlight == Some(i);
                                if lit && v.nav.reveal {
                                    r.scroll_to_me(Some(Align::Center));
                                }
                                paint_row(ui, rect, row, lit, r.hovered(), folder, v);
                                let r = if row.description.is_empty() || folder { r } else { r.on_hover_text(&row.description) };
                                if r.clicked() {
                                    acts.push(Act::Select(section, i));
                                    acts.push(if folder && row.id.is_empty() {
                                        Act::ChooseFolder
                                    } else {
                                        Act::Pick(kind, row.clone())
                                    });
                                }
                            }
                        });
                });
        });
    // A click anywhere else closes the list (the control's own click toggles it).
    let outside = ui.input(|i| {
        i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
    });
    if outside {
        acts.push(Act::Open(None));
    }
}

fn paint_row(ui: &Ui, rect: Rect, row: &PickerOption, lit: bool, hovered: bool, folder: bool, v: &View<'_>) {
    let t = v.t;
    let p = ui.painter();
    if lit {
        gradient_rect(p, rect, R_CTRL, &t.soft_grad());
        p.rect_stroke(rect, R_CTRL, Stroke::new(1.0, t.line), StrokeKind::Inside);
    } else if hovered {
        p.rect_filled(rect, R_CTRL, t.hover);
    }
    let cy = rect.center().y;
    let mut x = rect.left() + 10.0;
    if folder {
        let icon = if row.id.is_empty() { Icon::Plus } else { Icon::Folder };
        paint_icon(p, icon, pos2(x + 6.0, cy), 12.0, if row.active { t.accent_strong } else { t.text2 });
        x += 20.0;
    }
    let right = rect.right() - if row.active { 26.0 } else { 10.0 };
    if row.active {
        paint_icon(p, Icon::Check, pos2(rect.right() - 14.0, cy), 13.0, t.accent_strong);
    }
    let colour = if row.active { t.accent_strong } else { t.text };
    let name = one_line(ui, &row.label, sans(W500, 13.0), colour, right - x);
    let name_w = name.size().x;
    text_left(p, name, x, cy, colour);
    // The detail (a path or a description) fills what's left, muted.
    let detail_x = x + name_w + 10.0;
    if !row.description.is_empty() && right - detail_x > 40.0 {
        let g = if folder {
            path_tail(ui, &row.description, mono(W400, 10.5), t.muted, right - detail_x)
        } else {
            one_line(ui, &row.description, sans(W400, 11.0), t.muted, right - detail_x)
        };
        text_left(p, g, detail_x, cy, t.muted);
    }
}
