//! Skills: the skills this session used (`orbit::skills::used`), one row each with how often.
//! The same card and row pieces as the other sections.

use egui::{Sense, Ui, pos2, vec2};

use super::card::{self, Head, put, put_right};
use super::{Act, Section, View};
use crate::orbit::skills::used;
use crate::ui::icons::Icon;
use crate::ui::tool;
use crate::ui::typography::{CONTROL, Ink, META};

const ROW: f32 = 32.0;

pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let skills = v.state.as_ref().map(|s| used(&s.tools)).unwrap_or_default();
    let head = Head {
        section: Section::Skills,
        icon: Icon::Slash,
        title: "Skills used",
        meta: if skills.is_empty() { String::new() } else { skills.len().to_string() },
        meta_ink: Ink::Muted,
        progress: None,
    };
    card::card(ui, v, acts, head, |ui, _| {
        if skills.is_empty() {
            card::empty(ui, "No skills used yet", v.t);
            return;
        }
        let t = v.t;
        let (tone, icon) = tool::tone(tool::Category::Other, t);
        ui.spacing_mut().item_spacing.y = 2.0;
        for (name, count) in &skills {
            let (rect, _) = card::row(ui, ROW, Sense::hover());
            let p = ui.painter();
            let cy = rect.center().y;
            tool::tone_icon(p, egui::Rect::from_min_size(pos2(rect.left() + 6.0, cy - 11.0), vec2(22.0, 22.0)), icon, tone);
            let times = put_right(p, META.galley(ui, &format!("×{count}"), t.ink(Ink::Muted)), rect.right() - 6.0, cy);
            let left = rect.left() + 6.0 + 22.0 + 8.0;
            put(p, CONTROL.galley_ellipsized(ui, name, t.ink(Ink::Primary), (times - 8.0 - left).max(10.0)), left, cy);
        }
    });
}
