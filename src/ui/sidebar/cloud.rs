//! The Cloud section under the sessions (Orbit mobile's `.drawer-cloud`): heading with Save and
//! Sync, location pills, and the saved conversations.

use egui::{Align, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::lists::{self, HEAD_H, Row};
use super::{Act, Section, View};
use crate::ui::paint::{galley, gradient_rect, text_left};
use crate::ui::typography::CONTROL;
use crate::ui::icons::Icon;
use crate::ui::widgets::{Btn, focus_ring, section_label, xs_button, xs_width};

const PILL_H: f32 = 24.0;

pub fn show(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let rows = v.cloud.visible(v.locations, v.location);
    let active = v.locations.iter().find(|l| l.id == v.location);
    let ready = active.is_some_and(|l| l.enabled && !l.repo_url.is_empty());

    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_H), Sense::hover());
    let label = format!("CLOUD ({})", rows.len());
    section_label(ui, head.left(), head.center().y + 2.0, Some(Icon::Globe), &label, v.kb(Section::Cloud).is_some(), t);

    let (text, icon) = match (ready, v.cloud.busy) {
        (_, true) => ("…", None),
        (true, false) => ("Sync", Some((Icon::Refresh, 11.0))),
        (false, false) => ("Set up", None),
    };
    let w = xs_width(ui, icon.map(|i| i.1), text, Btn::Secondary);
    let second = Rect::from_min_max(pos2(head.right() - w, head.top()), head.max);
    let hint = if ready { "Sync cloud conversations (/cloud sync)" } else { "Link a private Git repository" };
    if xs_button(ui, second, Btn::Secondary, icon, text, !v.cloud.busy, t).tip(hint).clicked() {
        acts.push(if ready { Act::CloudSync } else { Act::CloudSetUp });
    }
    let w = xs_width(ui, None, "Save", Btn::Ghost);
    let save = Rect::from_min_max(pos2(second.left() - 4.0 - w, head.top()), pos2(second.left() - 4.0, head.bottom()));
    if xs_button(ui, save, Btn::Ghost, None, "Save", !v.cloud.busy, t)
        .tip("Save this conversation to the cloud (/cloud save)")
        .clicked()
    {
        acts.push(Act::CloudSave);
    }

    if v.locations.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for location in v.locations {
                let selected = location.id == v.location;
                let fg = if selected { t.on_fill } else { t.text };
                let g = galley(ui, &location.name, CONTROL, fg);
                let size = vec2((g.size().x + 18.0).min(ui.max_rect().width()), PILL_H);
                let (r, resp) = ui.allocate_exact_size(size, Sense::click());
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, &location.name)
                });
                if selected {
                    gradient_rect(ui.painter(), r, t.surface.pill_radius(PILL_H), &t.fill_grad());
                } else {
                    if resp.hovered() {
                        ui.painter().rect_filled(r, t.surface.pill_radius(PILL_H), t.hover);
                    }
                    ui.painter().rect_stroke(r, t.surface.pill_radius(PILL_H), Stroke::new(1.0, t.border), StrokeKind::Inside);
                }
                text_left(ui.painter(), g, r.left() + 9.0, r.center().y, fg);
                if resp.clicked() && !selected {
                    acts.push(Act::CloudLocation(location.id.clone()));
                }
            }
        });
    }

    if rows.is_empty() {
        let text = if ready {
            "Save to upload this chat, or Sync to pull."
        } else {
            "Set up a private Git repository, or Save on this computer."
        };
        lists::note(ui, text, t);
        ui.add_space(6.0);
        return;
    }
    let kb = v.kb(Section::Cloud);
    for (i, entry) in rows.into_iter().enumerate() {
        let world = v.world(entry.backend);
        let row = Row {
            id: &entry.id,
            title: &entry.title,
            sub: &entry.sub,
            folder: false,
            agent: super::agent_short(entry.backend),
            tag: (world.soft_grad(), world.accent_strong),
            age: &entry.age,
        };
        let r = lists::row(ui, row, false, v);
        if kb == Some(i) {
            focus_ring(ui, r.rect, t.surface.row_radius(), t);
            if v.nav.reveal {
                r.scroll_to_me(Some(Align::Center));
            }
        }
        let r = r.tip(format!("Open cloud conversation {}\n{}", entry.title, entry.sub));
        if r.clicked() {
            acts.push(Act::Select(Section::Cloud, i));
            acts.push(Act::CloudOpen(entry.id.clone(), entry.location_id.clone()));
        }
    }
    ui.add_space(6.0);
}
