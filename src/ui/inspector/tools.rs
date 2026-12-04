//! Tools: every tool call of the session. Deck's ◈ Tools (count, one row per call: status,
//! kind, title, duration; the selected row opens a short diff / output preview; ↑/↓ + Enter);
//! look from Orbit mobile (tone icons, mono titles, the pulsing status dot, the selected-line
//! shimmer, `.tool-pre` blocks). An open row ends in Acrux's actions: Copy and Open (the file);
//! C / O on the selected row.

use egui::{Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::card::{self, Head, put, put_right};
use super::{Act, Section, ToolAction, View};
use crate::orbit::acp::ToolCallStatus;
use crate::orbit::core::Cmd;
use crate::ui::fx::{self, selected_line};
use crate::ui::icons::Icon;
use crate::ui::paint::fade;
use crate::ui::tool;
use crate::ui::typography::{CODE, CODE_LINE, Ink, META};
use crate::ui::widgets::{self, Btn, R_CTRL};

const ROW: f32 = 32.0;

pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let tools = v.state.as_ref().map(|s| s.tools.as_slice()).unwrap_or_default();
    let running = tools.iter().filter(|x| x.status == ToolCallStatus::InProgress).count();
    let head = Head {
        section: Section::Tools,
        icon: Icon::Wrench,
        title: "Tools",
        meta: match (tools.len(), running) {
            (0, _) => String::new(),
            (n, 0) => n.to_string(),
            (n, r) => format!("{r} running · {n}"),
        },
        meta_ink: if running > 0 { Ink::Info } else { Ink::Muted },
        progress: None,
    };
    let selected = v.selected_tool();
    card::card(ui, v, acts, head, |ui, acts| {
        if tools.is_empty() {
            card::empty(ui, "No tool calls yet", v.t);
            return;
        }
        let t = v.t;
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, tc) in tools.iter().enumerate() {
            let (rect, resp) = card::row(ui, ROW, Sense::click());
            let is_sel = selected == Some(i);
            if resp.clicked() {
                acts.push(Act::SelectTool(i));
                acts.push(Act::Send(Cmd::ToggleTool(tc.id.clone())));
            }
            if is_sel && v.nav.reveal {
                ui.scroll_to_rect(rect, None);
            }
            let p = ui.painter();
            if is_sel {
                selected_line::paint_selected_line(p, rect, t.fx.agent, v.fx, None);
            } else if resp.hovered() {
                p.rect_filled(rect, 8.0, t.hover);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if is_sel && v.ring {
                p.rect_stroke(rect, 8.0, Stroke::new(1.5, t.accent_strong), StrokeKind::Inside);
            }
            let cy = rect.center().y;
            let (tone, icon) = tool::tone(tool::category(tc), t);
            tool::tone_icon(p, egui::Rect::from_min_size(pos2(rect.left() + 6.0, cy - 11.0), vec2(22.0, 22.0)), icon, tone);
            // status dot on the right (mobile chip colours, as a dot to fit the row)
            let dot = pos2(rect.right() - 10.0, cy);
            let sc = t.ink(tool::status_ink(tc.status));
            match tc.status {
                ToolCallStatus::InProgress => fx::dot_pulse(p, dot, sc, v.fx),
                ToolCallStatus::Pending => {
                    p.circle_stroke(dot, 3.5, Stroke::new(1.2, t.muted));
                }
                _ => {
                    p.circle_filled(dot, 3.5, sc);
                }
            }
            let dur_x = put_right(p, META.galley(ui, &tc.duration_label(), t.ink(Ink::Muted)), dot.x - 10.0, cy);
            let left = rect.left() + 6.0 + 22.0 + 8.0;
            let title = if tc.title.is_empty() { "Tool call" } else { &tc.title };
            let ink = if is_sel { Ink::Primary } else { Ink::Secondary };
            put(p, CODE_LINE.galley_ellipsized(ui, title, t.ink(ink), (dur_x - 8.0 - left).max(10.0)), left, cy);
            if tc.expanded {
                preview(ui, tc, tone, v);
                actions(ui, tc, v, acts);
            }
        }
    });
}

/// Ghost buttons under an open row, indented like the preview; ones with nothing to do are
/// disabled (no output to copy, no file to open).
fn actions(ui: &mut Ui, tc: &crate::orbit::state::ToolCallRecord, v: &View<'_>, acts: &mut Vec<Act>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let mut x = rect.left() + 30.0;
    for action in ToolAction::ALL {
        let (label, icon, hint) = action.label();
        let act = action.act(tc);
        let w = widgets::button_width(ui, Some(12.0), label) - 8.0;
        let btn = egui::Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height()));
        let resp = widgets::button(ui, btn, Btn::Ghost, R_CTRL, Some((icon, 12.0)), label, act.is_some(), v.t);
        if resp.on_hover_text(hint).clicked() {
            acts.extend(act);
        }
        x = btn.right() + 4.0;
    }
}

/// Deck's short preview under an open row: 4 diff lines, else 2 output lines.
fn preview(ui: &mut Ui, tc: &crate::orbit::state::ToolCallRecord, tone: egui::Color32, v: &View<'_>) {
    let t = v.t;
    let w = ui.available_width() - 30.0 - 16.0;
    let job = match &tc.diff_preview {
        Some(diff) => tool::diff_job(diff, 4, CODE, w, t, t.ink(Ink::Secondary)),
        None if !tc.raw_output.trim().is_empty() => {
            let two: String = tc.raw_output.lines().take(2).collect::<Vec<_>>().join("\n");
            CODE.job(&two, t.ink(Ink::Secondary), w)
        }
        None => return,
    };
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 12.0 + 4.0), Sense::hover());
    let boxr = egui::Rect::from_min_max(pos2(rect.left() + 30.0, rect.top()), pos2(rect.right(), rect.bottom() - 4.0));
    let p = ui.painter();
    p.rect(boxr, 8.0, t.code, Stroke::new(1.0, t.fx.border), StrokeKind::Inside);
    p.rect_filled(egui::Rect::from_min_size(boxr.min, vec2(2.0, boxr.height())), 1.0, fade(tone, 0.7));
    p.galley(boxr.min + vec2(8.0, 6.0), g, t.text2);
}
