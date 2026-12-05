//! Steps: the plan (TodoWrite) checklist. Deck's ▤ Steps (`done/total`, progress, one row per
//! entry, "No active plan"); look from Orbit mobile's `step_checklist` (timeline badges, the
//! glowing current step, the "Now" pill, struck-through done steps).

use egui::{Sense, Stroke, Ui, pos2, vec2};

use super::card::{self, Head};
use super::{Act, Row, Section, View};
use crate::orbit::acp::PlanStatus;
use crate::ui::fx;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::gradient_circle;
use crate::ui::typography::{Ink, KICKER, TAG, TEXT, TEXT_STRONG};

pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let plan = v.state.as_ref().map(|s| s.plan.as_slice()).unwrap_or_default();
    let done = plan.iter().filter(|e| e.status == PlanStatus::Completed).count();
    let head = Head {
        section: Section::Steps,
        icon: Icon::Bolt,
        title: "Plan",
        meta: if plan.is_empty() { String::new() } else { format!("{done}/{} done", plan.len()) },
        meta_ink: Ink::Muted,
        progress: (!plan.is_empty()).then(|| done as f32 / plan.len() as f32),
    };
    card::card(ui, v, acts, head, |ui, _| {
        if plan.is_empty() {
            card::empty(ui, "No active plan", v.t);
            return;
        }
        let t = v.t;
        ui.spacing_mut().item_spacing.y = 4.0;
        for (i, step) in plan.iter().enumerate() {
            let last = i + 1 == plan.len();
            let now = (step.status == PlanStatus::InProgress).then(|| TAG.galley(ui, "Now", t.ink(Ink::AccentStrong)));
            let now_w = now.as_ref().map_or(0.0, |g| g.size().x + 16.0 + 8.0);
            let (role, ink) = match step.status {
                PlanStatus::Completed => (TEXT, Ink::Muted),
                PlanStatus::InProgress => (TEXT_STRONG, Ink::Primary),
                PlanStatus::Pending => (TEXT, Ink::Secondary),
            };
            let mut fmt = role.format(t.ink(ink));
            if step.status == PlanStatus::Completed {
                fmt.strikethrough = Stroke::new(1.0, t.border_strong);
            }
            let mut job = egui::text::LayoutJob::single_section(step.content.clone(), fmt);
            job.wrap.max_width = (ui.available_width() - 22.0 - 12.0 - now_w).max(40.0);
            let label = ui.fonts_mut(|f| f.layout_job(job));
            let h = label.size().y.max(22.0) + 6.0;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            v.ring(ui, Row::Step(i), rect, 8.0);
            let p = ui.painter();
            let badge = egui::Rect::from_min_size(pos2(rect.left(), rect.center().y - 11.0), vec2(22.0, 22.0));
            let c = badge.center();
            if !last {
                let line = if step.status == PlanStatus::Completed { t.line } else { t.border_strong };
                p.rect_filled(egui::Rect::from_min_max(pos2(c.x - 1.0, badge.bottom()), pos2(c.x + 1.0, rect.bottom() + 4.0)), 0.0, line);
            }
            let number = |ink: Ink| KICKER.galley(ui, &(i + 1).to_string(), t.ink(ink));
            match step.status {
                PlanStatus::Completed => {
                    p.circle_filled(c, 11.0, t.soft[0]);
                    p.circle_stroke(c, 11.0, Stroke::new(1.0, t.line));
                    paint_icon(p, Icon::Check, c, 11.0, t.ink(Ink::AccentStrong));
                }
                PlanStatus::InProgress => {
                    fx::step_glow(p, badge, 11.0, t.soft[0], t.ramp[2], v.fx);
                    gradient_circle(p, c, 11.0, &t.fill_grad());
                    let g = number(Ink::OnFill);
                    p.galley(c - g.size() / 2.0, g, t.on_fill);
                }
                PlanStatus::Pending => {
                    p.circle_filled(c, 11.0, t.raised);
                    p.circle_stroke(c, 11.0, Stroke::new(1.0, t.border_strong));
                    let g = number(Ink::Muted);
                    p.galley(c - g.size() / 2.0, g, t.muted);
                }
            }
            p.galley(pos2(badge.right() + 12.0, rect.center().y - label.size().y / 2.0), label, t.text);
            if let Some(g) = now {
                let size = vec2(g.size().x + 16.0, g.size().y + 4.0);
                let pill = egui::Rect::from_min_size(pos2(rect.right() - size.x, rect.center().y - size.y / 2.0), size);
                p.rect_filled(pill, size.y / 2.0, t.soft[0]);
                p.galley(pill.center() - g.size() / 2.0, g, t.accent_strong);
            }
        }
    });
}
