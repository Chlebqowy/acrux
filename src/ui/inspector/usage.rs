//! Limits: agy and Claude 5 h and 7 d windows, warning at 70 %, danger at 90 %, reset times.

use egui::{Sense, Ui, pos2};

use super::card::{self, Head, Level, meter, put, put_right};
use super::{Act, Section, View};
use crate::orbit::usage::WindowLimitStats;
use crate::ui::icons::Icon;
use crate::ui::typography::{CONTROL, Ink, KICKER, META, TAG};

pub fn limits_card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let s = v.state.as_deref();
    let head = Head { section: Section::Limits, icon: Icon::Clock, title: "Limits", meta: "5h · 7d".into(), meta_ink: Ink::Muted, progress: None };
    card::card(ui, v, acts, head, |ui, _| {
        let Some(s) = s else {
            card::empty(ui, "No session", v.t);
            return;
        };
        agent_limits(ui, v, "Antigravity", v.agent_ink[0], &s.limits.agy);
        ui.add_space(4.0);
        agent_limits(ui, v, "Claude", v.agent_ink[1], &s.limits.claude);
    });
}

/// One agent: its name in its colour, then the 5 h and 7 d windows.
fn agent_limits(ui: &mut Ui, v: &View<'_>, name: &str, ink: egui::Color32, w: &WindowLimitStats) {
    let (rect, _) = card::row(ui, 20.0, Sense::hover());
    let p = ui.painter();
    p.circle_filled(pos2(rect.left() + 3.0, rect.center().y), 3.0, ink);
    put(p, CONTROL.galley(ui, name, ink), rect.left() + 12.0, rect.center().y);
    window(ui, v, "5H", w.pct_5h() as f32, w.resets_5h.as_deref());
    window(ui, v, "7D", w.pct_7d() as f32, w.resets_7d.as_deref());
}

/// `5H [meter] 85%` and, when known, "resets 19:30" under it.
fn window(ui: &mut Ui, v: &View<'_>, span: &str, pct: f32, reset: Option<&str>) {
    let t = v.t;
    let level = Level::of(pct, 0.70, 0.90);
    let (rect, _) = card::row(ui, 18.0, Sense::hover());
    let cy = rect.center().y;
    let p = ui.painter();
    put(p, KICKER.galley(ui, span, t.ink(Ink::Muted)), rect.left() + 12.0, cy);
    let pct_x = put_right(p, TAG.galley(ui, &format!("{:.0}%", pct * 100.0), t.ink(level.ink().unwrap_or(Ink::Secondary))), rect.right(), cy);
    let bar = egui::Rect::from_min_max(pos2(rect.left() + 40.0, cy - 3.0), pos2(pct_x - 8.0, cy + 3.0));
    meter(ui, bar, pct, level, t, v.fx);
    if let Some(r) = reset.filter(|r| !r.is_empty()) {
        let (rect, _) = card::row(ui, 14.0, Sense::hover());
        put(ui.painter(), META.galley(ui, &format!("resets {r}"), t.ink(Ink::Muted)), rect.left() + 40.0, rect.center().y);
    }
}
