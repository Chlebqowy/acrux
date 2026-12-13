//! The Commands pane's other face (F1, `/keys`, B in sidebar mode): `ui::commands`' table with
//! its keys, in the table's sections (mode switching, globals, one per mode). A row with a
//! command runs it; the others only inform.

use egui::{Align, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::{Act, Section, View};
use crate::ui::commands::{self, COMMANDS, Command, Run};
use crate::ui::paint::{gradient_rect, one_line, text_left};
use crate::ui::typography::{META, TAG};
use crate::ui::widgets::{focus_ring, section_label};

const ROW_H: f32 = 28.0;
const GROUP_H: f32 = 24.0;

/// What Enter or a click on the row of `c` does.
pub(super) fn act(c: &Command) -> Option<Act> {
    (c.run != Run::Info && c.run != Run::Keys).then(|| Act::RunApp(c.slash.to_owned()))
}

/// The rows, inside the pane's scroll area. The keyboard index counts the table's entries.
pub(super) fn show(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    ui.spacing_mut().item_spacing.y = 1.0;
    let kb = v.kb(Section::Commands);
    let mut group = None;
    for (i, c) in COMMANDS.iter().enumerate() {
        if group != Some(c.group) {
            group = Some(c.group);
            let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), GROUP_H), Sense::hover());
            section_label(ui, head.left() + 8.0, head.center().y + 3.0, None, c.group.label(), false, t);
        }
        let runs = act(c);
        let sense = if runs.is_some() { Sense::click() } else { Sense::hover() };
        let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), sense);
        let lit = kb == Some(i);
        if lit && v.nav.reveal {
            r.scroll_to_me(Some(Align::Center));
        }
        if ui.is_rect_visible(row) {
            paint(ui, row, c, lit, runs.is_some() && r.hovered(), v);
        }
        let key = commands::key_label(c);
        let r = r.tip(format!("{}\n{} {key}", c.title, c.slash).trim().to_owned());
        if r.clicked()
            && let Some(act) = runs
        {
            acts.push(Act::Select(Section::Commands, i));
            acts.push(act);
        }
    }
}

/// The title, with its key in a cap on the right.
fn paint(ui: &Ui, row: Rect, c: &Command, lit: bool, hovered: bool, v: &View<'_>) {
    let t = v.t;
    let p = ui.painter();
    if lit {
        gradient_rect(p, row, t.surface.ctrl_radius, &t.soft_grad());
    } else if hovered {
        p.rect_filled(row, t.surface.ctrl_radius, t.hover);
    }
    let cy = row.center().y;
    let left = row.left() + 8.0;
    let mut right = row.right() - 4.0;
    let key = commands::key_label(c);
    if !key.is_empty() {
        let g = one_line(ui, &key, TAG, t.text2, row.width() * 0.55);
        let cap = Rect::from_min_max(pos2(right - g.size().x - 10.0, cy - 10.0), pos2(right, cy + 10.0));
        p.rect(cap, 5.0, t.raised, Stroke::new(1.0, t.border_strong), StrokeKind::Inside);
        text_left(p, g, cap.left() + 5.0, cy, t.text2);
        right = cap.left() - 6.0;
    }
    let title = one_line(ui, c.title, META, t.text, (right - left).max(1.0));
    text_left(p, title, left, cy, t.text);
    if lit {
        focus_ring(ui, row, t.surface.ctrl_radius, t);
    }
}
