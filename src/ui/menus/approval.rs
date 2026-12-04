//! Orbit mobile's `.permission-card` (`android-egui/src/permissions.rs`, copied): the pending
//! approval, floating directly above the composer. Its buttons send the same commands the
//! earlier inline prompt did. Agent questions use the same card ([`super::question`]).

use egui::emath::TSTransform;
use egui::{Context, CornerRadius, Id, Response, Sense, Stroke, Ui, pos2, vec2};

use super::{MenuState, question};
use super::super::fx::{self, Env, Floating, Motion};
use super::super::fonts::TextStyle;
use super::super::icons::{Icon, paint_icon};
use super::super::style::{S2, S3, S4, Tokens, alpha};
use super::super::typography::{CODE, CONTROL, ITEM, LABEL, META};
use super::super::widgets::{Btn, R_CTRL, button};
use crate::orbit::acp::PermissionRequest;
use crate::orbit::core::Cmd;
use crate::orbit::question::{is_choice, questions};
use crate::orbit::state::AppState;

pub fn show(
    ctx: &Context,
    menus: &mut MenuState,
    s: &AppState,
    t: &Tokens,
    env: &Env<'_>,
    (center_x, w, bottom): (f32, f32, f32),
) -> Vec<Cmd> {
    let open = s.pending_permission.is_some();
    if let Some(req) = &s.pending_permission {
        menus.last_permission = Some(req.clone());
    }
    let p = fx::presence(ctx, Id::unique("acrux-permission-presence"), open, Motion::Float);
    if !p.mounted {
        menus.last_permission = None;
        return Vec::new();
    }
    let Some(req) = menus.last_permission.clone() else { return Vec::new() };
    let mut cmds = Vec::new();
    let height = menus.card_h.max(80.0);
    let rect = egui::Rect::from_min_size(pos2(center_x - w / 2.0, bottom - height), vec2(w, height));
    let area_id = Id::unique("acrux-permission");
    egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .fade_in(false)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ctx.set_transform_layer(ui.layer_id(), p.transform(rect));
            ui.set_opacity(p.opacity);
            if p.exiting {
                ui.disable();
            }
            ui.set_clip_rect(rect.expand(60.0));
            ui.interact(rect, area_id.with("swallow"), Sense::click());
            fx::floating(ui.painter(), rect, Floating::PermissionCard, env);
            let inner = egui::Rect::from_min_size(rect.min + vec2(S4, S4), vec2(w - 2.0 * S4, 2000.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            ui.set_width(inner.width());
            ui.spacing_mut().item_spacing = vec2(S2, S3);

            let asked = questions(&req);
            let choice = is_choice(&req);
            head(&mut ui, s, !asked.is_empty() || choice, t, env);
            if !asked.is_empty() {
                // Room above the composer, less the head and the buttons.
                let room = bottom - ctx.content_rect().top() - 32.0 - 32.0 - 2.0 * S4 - 3.0 * S3;
                cmds.extend(question::show(&mut ui, &mut menus.picks, &req, &asked, room, t));
                measure(&ui, ctx, menus);
                return;
            }
            let title = if req.title.trim().is_empty() { "Run tool action" } else { &req.title };
            paragraph(&mut ui, ITEM, title, t.text);
            if !req.summary.is_empty() && req.summary != req.raw_input {
                paragraph(&mut ui, META, &req.summary, t.text2);
            }
            if !choice && !req.raw_input.trim().is_empty() {
                egui::Frame::new()
                    .fill(t.code)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(CornerRadius::same(R_CTRL as u8))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(&mut ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical()
                            .id_salt(("acrux-permission-input", &req.tool_call_id))
                            .max_height(120.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| paragraph(ui, CODE, &req.raw_input, t.text2));
                    });
            }
            if choice {
                cmds.extend(choice_buttons(&mut ui, &req, t));
            } else {
                cmds.extend(buttons(&mut ui, t));
            }
            measure(&ui, ctx, menus);
        });
    if !p.animating {
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Middle, area_id), TSTransform::IDENTITY);
    }
    cmds
}

/// The surface is painted before its content: remember the height for the next frame.
fn measure(ui: &Ui, ctx: &Context, menus: &mut MenuState) {
    let used = ui.min_rect().height() + 2.0 * S4;
    if (used - menus.card_h).abs() > 0.5 {
        menus.card_h = used;
        ctx.request_repaint();
    }
}

/// `.permission-head`: a warning-tinted icon box and the uppercase title (plus the queue).
fn head(ui: &mut Ui, s: &AppState, question: bool, t: &Tokens, env: &Env<'_>) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let icon = egui::Rect::from_min_size(row.min, vec2(32.0, 32.0));
    fx::glow_warn(ui.painter(), icon, fx::RADIUS_SM, t.warning, env.fx);
    ui.painter().rect_filled(icon, fx::RADIUS_SM, alpha(t.warning, 0.16));
    let (shape, title) = if question { (Icon::Spark, "QUESTION") } else { (Icon::Shield, "APPROVAL REQUIRED") };
    paint_icon(ui.painter(), shape, icon.center(), 18.0, t.warning);
    let g = LABEL.galley(ui, title, t.warning);
    let x = icon.right() + S2;
    ui.painter().galley(pos2(x, row.center().y - g.size().y / 2.0), g, t.warning);
    if !s.permission_queue.is_empty() {
        let g = META.galley(ui, &format!("+{} queued", s.permission_queue.len()), t.muted);
        ui.painter().galley(pos2(row.right() - g.size().x, row.center().y - g.size().y / 2.0), g, t.muted);
    }
}

pub(super) fn paragraph(ui: &mut Ui, role: TextStyle, text: &str, colour: egui::Color32) {
    let g = role.galley_wrapped(ui, text, colour, ui.available_width());
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, colour);
}

fn buttons(ui: &mut Ui, t: &Tokens) -> Option<Cmd> {
    let choices: [(&str, Btn, &[&'static str]); 3] = [
        ("Allow once", Btn::Primary, &["allow_once", "allow_always"]),
        ("Always allow", Btn::Secondary, &["allow_always", "allow_once"]),
        ("Deny", Btn::Secondary, &["reject_once", "reject_always"]),
    ];
    let mut out = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(S2, S2);
        for (label, kind, options) in choices {
            let resp = action_button(ui, kind, label, true, t);
            if label == "Deny" {
                fx::ring(ui.painter(), resp.rect, 16.0, 1.0, |_| alpha(t.danger, 0.6));
            }
            if resp.clicked() {
                out = Some(Cmd::Permission(options.to_vec()));
            }
        }
    });
    out
}

/// Antigravity's `ask_question`: its options are the answers.
fn choice_buttons(ui: &mut Ui, req: &PermissionRequest, t: &Tokens) -> Option<Cmd> {
    let mut out = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(S2, S2);
        for option in &req.options {
            if action_button(ui, Btn::Secondary, &option.name, true, t).clicked() {
                out = Some(Cmd::Choose(option.option_id.clone()));
            }
        }
    });
    out
}

/// One of the card's buttons, as wide as its label.
pub(super) fn action_button(ui: &mut Ui, kind: Btn, label: &str, enabled: bool, t: &Tokens) -> Response {
    let w = CONTROL.galley(ui, label, t.text).size().x + 2.0 * S4;
    let (r, _) = ui.allocate_exact_size(vec2(w.min(ui.max_rect().width()), 32.0), Sense::hover());
    button(ui, r, kind, 16.0, None, label, enabled, t)
}
