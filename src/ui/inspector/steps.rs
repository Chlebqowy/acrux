//! Steps: the plan (`update_steps` / `TodoWrite` / `update_plan`) checklist. Deck's ▤ Steps
//! (`done/total`, progress, one row per entry, "No active plan"); look from Orbit mobile's
//! `step_checklist` (timeline badges, the glowing current step, the "Now" pill, struck-through
//! done/skipped steps, failed cross badge).

use egui::{CornerRadius, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use super::card::{self, Head};
use super::{Act, Row, Section, View};
use crate::orbit::acp::{PlanEntry, PlanStatus};
use crate::ui::fx::{self, Fx};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{Gradient, gradient_circle, gradient_rect, gradient_rect_shape};
use crate::ui::style::Tokens;
use crate::ui::tip::Tip;
use crate::ui::typography::{Ink, KICKER, META, TAG, TEXT, TEXT_STRONG, TITLE};

pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let plan = v.state.as_ref().map(|s| s.plan.as_slice()).unwrap_or_default();
    let done = plan.iter().filter(|e| e.status == PlanStatus::Completed).count();
    let head = Head {
        section: Section::Steps,
        icon: Icon::Bolt,
        title: "Plan",
        meta: if plan.is_empty() { String::new() } else { format!("{done}/{} done", plan.len()) },
        meta_ink: Ink::Muted,
        progress: (!plan.is_empty()).then_some(done as f32 / plan.len() as f32),
    };
    card::card(ui, v, acts, head, |ui, _| {
        if plan.is_empty() {
            card::empty(ui, "No active plan", v.t);
            return;
        }
        draw_rows(ui, plan, v.t, v.fx, Some(v));
    });
}

/// Pinned collapsible `.steps-card` shown above the conversation when the right inspector is
/// hidden (narrow window or user-toggled), copied 1:1 from Orbit mobile's `step_checklist`.
pub fn inline_card(ui: &mut Ui, plan: &[PlanEntry], t: &Tokens, fx: Fx, tab_id: egui::Id) {
    if plan.is_empty() {
        return;
    }
    let open_id = tab_id.with("inline-steps-open");
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(open_id)).unwrap_or(true);
    let done = plan.iter().filter(|e| e.status == PlanStatus::Completed).count();
    let pct = done as f32 / plan.len() as f32;

    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin::same(1)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

        let (hrect, hresp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
        let hresp = hresp.tip(if open { "Collapse" } else { "Expand" });
        if hresp.clicked() {
            open = !open;
            ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
        }
        if hresp.hovered() {
            let radius = t.surface.card_radius as u8;
            let r = CornerRadius {
                nw: radius,
                ne: radius,
                sw: if open { 0 } else { radius },
                se: if open { 0 } else { radius },
            };
            ui.painter().rect_filled(hrect, r, t.hover);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let p = ui.painter();
        let cy = hrect.center().y;
        let mut x = hrect.left() + 12.0;
        let badge = Rect::from_min_size(pos2(x, cy - 12.0), vec2(24.0, 24.0));
        gradient_rect(p, badge, 7.0, &t.fill_grad());
        paint_icon(p, Icon::Bolt, badge.center(), 13.0, t.ink(Ink::OnFill));
        x = badge.right() + 8.0;

        let title = TITLE.galley(ui, "Plan", t.ink(Ink::Primary));
        p.galley(pos2(x, cy - title.size().y / 2.0), title.clone(), t.text);
        x += title.size().x + 12.0;

        let chev_x = hrect.right() - 12.0 - 7.5;
        paint_icon(
            p,
            if open { Icon::ChevronDown } else { Icon::ChevronRight },
            pos2(chev_x, cy),
            15.0,
            t.ink(Ink::Muted),
        );
        let meta_text = format!("{done}/{} done", plan.len());
        let meta = META.galley(ui, &meta_text, t.ink(Ink::Muted));
        let meta_x = chev_x - 7.5 - 8.0 - meta.size().x;
        p.galley(pos2(meta_x, cy - meta.size().y / 2.0), meta, t.text);

        let right = meta_x - 10.0;
        if right > x + 16.0 {
            card::meter(ui, Rect::from_min_max(pos2(x, cy - 3.0), pos2(right, cy + 3.0)), pct, t);
        }

        if open {
            egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 0, bottom: 12 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let scroll = egui::ScrollArea::vertical()
                    .id_salt(tab_id.with("inline-steps-scroll"))
                    .max_height(180.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        draw_rows(ui, plan, t, fx, None);
                    });
                crate::ui::remember_scroll(ui.ctx(), tab_id, scroll.id);
            });
        }
    });
    let rect = inner.response.rect;
    let glass = Gradient::new(150.0, &[(0.0, t.fx.glass_grad[0]), (1.0, t.fx.glass_grad[1])]);
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            gradient_rect_shape(ui.painter(), rect, t.surface.card_radius, &glass),
            Shape::rect_stroke(rect, t.surface.card_radius, Stroke::new(1.0, t.fx.border), StrokeKind::Inside),
        ]),
    );
}

fn draw_rows(ui: &mut Ui, plan: &[PlanEntry], t: &Tokens, fx: Fx, v: Option<&View<'_>>) {
    ui.spacing_mut().item_spacing.y = 4.0;
    for (i, step) in plan.iter().enumerate() {
        let last = i + 1 == plan.len();
        let now = (step.status == PlanStatus::InProgress).then(|| TAG.galley(ui, "Now", t.ink(Ink::AccentStrong)));
        let now_w = now.as_ref().map_or(0.0, |g| g.size().x + 16.0 + 8.0);
        let (role, ink) = match step.status {
            PlanStatus::Completed | PlanStatus::Skipped => (TEXT, Ink::Muted),
            PlanStatus::InProgress => (TEXT_STRONG, Ink::Primary),
            PlanStatus::Failed => (TEXT, Ink::Danger),
            PlanStatus::Pending => (TEXT, Ink::Secondary),
        };
        let mut fmt = role.format(t.ink(ink));
        if matches!(step.status, PlanStatus::Completed | PlanStatus::Skipped) {
            fmt.strikethrough = Stroke::new(1.0, t.border_strong);
        }
        let mut job = egui::text::LayoutJob::single_section(step.content.clone(), fmt);
        job.wrap.max_width = (ui.available_width() - 22.0 - 12.0 - now_w).max(40.0);
        let label = ui.fonts_mut(|f| f.layout_job(job));
        let h = label.size().y.max(22.0) + 6.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        if let Some(view) = v {
            view.ring(ui, Row::Step(i), rect, t.surface.ctrl_radius);
        }
        let p = ui.painter();
        let badge = Rect::from_min_size(pos2(rect.left(), rect.center().y - 11.0), vec2(22.0, 22.0));
        let c = badge.center();
        if !last {
            let line = if step.status == PlanStatus::Completed { t.line } else { t.border_strong };
            p.rect_filled(Rect::from_min_max(pos2(c.x - 1.0, badge.bottom()), pos2(c.x + 1.0, rect.bottom() + 4.0)), 0.0, line);
        }
        let number = |ink: Ink| KICKER.galley(ui, &(i + 1).to_string(), t.ink(ink));
        match step.status {
            PlanStatus::Completed => {
                p.circle_filled(c, 11.0, t.soft[0]);
                p.circle_stroke(c, 11.0, Stroke::new(1.0, t.line));
                paint_icon(p, Icon::Check, c, 11.0, t.ink(Ink::AccentStrong));
            }
            PlanStatus::InProgress => {
                fx::step_glow(p, badge, 11.0, t.soft[0], t.ramp[2], fx);
                gradient_circle(p, c, 11.0, &t.fill_grad());
                let g = number(Ink::OnFill);
                p.galley(c - g.size() / 2.0, g, t.on_fill);
            }
            PlanStatus::Failed => {
                p.circle_filled(c, 11.0, t.danger_tint);
                p.circle_stroke(c, 11.0, Stroke::new(1.0, t.danger));
                let g = KICKER.galley(ui, "✕", t.ink(Ink::Danger));
                p.galley(c - g.size() / 2.0, g, t.danger);
            }
            PlanStatus::Skipped => {
                p.circle_filled(c, 11.0, t.raised);
                p.circle_stroke(c, 11.0, Stroke::new(1.0, t.border_strong));
                let g = KICKER.galley(ui, "–", t.ink(Ink::Muted));
                p.galley(c - g.size() / 2.0, g, t.muted);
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
            let pill = Rect::from_min_size(pos2(rect.right() - size.x, rect.center().y - size.y / 2.0), size);
            p.rect_filled(pill, t.surface.pill_radius(size.y), t.soft[0]);
            p.galley(pill.center() - g.size() / 2.0, g, t.accent_strong);
        }
    }
}
