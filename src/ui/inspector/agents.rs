//! Subagents: agents the main agent spawned. Deck's ◇ Subagents (count, rows of status, name,
//! role and elapsed time, "None running"); look from Orbit mobile's sub-agent tool (Spark in
//! agent-2, the 2 px agent rail beside running work, the status chip).

use egui::{Sense, Ui, pos2, vec2};

use super::card::{self, Head, put};
use super::{Act, Section, View};
use crate::orbit::acp::ToolCallStatus;
use crate::ui::icons::Icon;
use crate::ui::paint::fade;
use crate::ui::tool;
use crate::ui::typography::{CONTROL, Ink, META};

const ROW: f32 = 44.0;

pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let agents = v.state.as_ref().map(|s| s.subagents.as_slice()).unwrap_or_default();
    let running = agents.iter().filter(|a| a.status == ToolCallStatus::InProgress).count();
    let head = Head {
        section: Section::Subagents,
        icon: Icon::Spark,
        title: "Subagents",
        meta: match (agents.len(), running) {
            (0, _) => String::new(),
            (n, 0) => n.to_string(),
            (_, r) => format!("{r} running"),
        },
        meta_ink: if running > 0 { Ink::Info } else { Ink::Muted },
        progress: None,
    };
    card::card(ui, v, acts, head, |ui, _| {
        if agents.is_empty() {
            card::empty(ui, "None running", v.t);
            return;
        }
        let t = v.t;
        let (tone, icon) = tool::tone(tool::Category::Agent, t);
        for a in agents {
            let (rect, _) = card::row(ui, ROW, Sense::hover());
            let p = ui.painter();
            let cy = rect.center().y;
            if a.status == ToolCallStatus::InProgress {
                p.rect_filled(egui::Rect::from_min_max(pos2(rect.left(), rect.top() + 4.0), pos2(rect.left() + 2.0, rect.bottom() - 4.0)), 1.0, fade(t.ramp[2], 0.45));
            }
            tool::tone_icon(p, egui::Rect::from_min_size(pos2(rect.left() + 8.0, cy - 11.0), vec2(22.0, 22.0)), icon, tone);
            let chip = tool::status_chip(ui, rect.right(), cy, a.status, t, v.fx);
            let left = rect.left() + 8.0 + 22.0 + 8.0;
            let right = chip.left() - 8.0;
            let name = CONTROL.galley_ellipsized(ui, &a.name, t.ink(Ink::Primary), right - left);
            let sub = if a.elapsed_label.is_empty() { a.role.clone() } else { format!("{} · {}", a.role, a.elapsed_label) };
            let role = META.galley_ellipsized(ui, &sub, t.ink(Ink::Muted), right - left);
            let p = ui.painter();
            put(p, name, left, cy - 8.0);
            put(p, role, left, cy + 8.0);
        }
    });
}
