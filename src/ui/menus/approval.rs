//! Orbit mobile's approval and question card, copied 1:1 from `android-egui/src/permissions.rs`
//! (`PermissionState::show`, `plan_layout`, `build_buttons`, `paint_header`, `paint_tool_body`):
//! the pending request floating directly above the composer. Its layout budget, compact modes,
//! header, tool body and buttons are mobile's; the questions' body is [`super::question`].
//!
//! Desktop deviations: the card is an `egui::Area` hung over the composer (mobile paints it in
//! the composer's panel), the queue count sits at the end of the header, and the buttons answer
//! through Acrux's engine commands (Alt+Y / Alt+N do the same).

use egui::emath::TSTransform;
use egui::{Context, CornerRadius, Id, Sense, Shape, Stroke, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::super::fonts::{Family, TextStyle, Weight};
use super::super::fx::{self, Env, Floating, Motion};
use super::super::icons::{Icon, paint_icon};
use super::super::style::{Tokens, alpha};
use super::super::typography::{CODE, LABEL, META};
use super::super::widgets::{Btn, button, button_width};
use super::{MenuState, question};
use crate::orbit::acp::PermissionRequest;
use crate::orbit::core::Cmd;
use crate::orbit::question::{is_choice, questions};
use crate::orbit::state::AppState;

pub(super) const BUTTON_HEIGHT: f32 = 36.0;
pub(super) const BUTTON_GAP: f32 = 8.0;
/// Minimum height needed to show any usable card above the composer without crushing it.
const MIN_VISIBLE_HEIGHT: f32 = 44.0;
/// Body budget threshold above which tool approvals use separate scrolling title + input panes.
const SPLIT_BODY_MIN: f32 = 112.0;
/// Mobile's `TEXT_MD` 600: the tool title and each question.
pub(super) const TITLE_MD: TextStyle = TextStyle::new(Family::Sans, Weight::W600, 16.0);

/// What a button does.
enum Payload {
    Cmd(Cmd),
    Answers,
}

/// Button descriptor used both to measure chrome height up front and to paint actions.
struct ActionButton {
    kind: Btn,
    label: String,
    enabled: bool,
    hover: Option<&'static str>,
    payload: Payload,
}

/// Precomputed vertical/horizontal layout budget for the card.
struct CardLayout {
    compact: bool,
    pad_h: i8,
    pad_v: i8,
    gap_y: f32,
    inner_w: f32,
    inner_max_h: f32,
    inline_actions: bool,
    buttons_row_w: f32,
    body_budget: f32,
    scroll_whole_card: bool,
}

pub fn show(
    ctx: &Context,
    menus: &mut MenuState,
    s: &AppState,
    t: &Tokens,
    env: &Env<'_>,
    (center_x, w, top, bottom): (f32, f32, f32, f32),
) -> Vec<Cmd> {
    let open = s.pending_permission.is_some();
    if let Some(req) = &s.pending_permission {
        if menus.last_permission.as_ref().is_none_or(|last| last.card_id != req.card_id) {
            menus.card_h = 0.0;
        }
        menus.last_permission = Some(req.clone());
    }
    let p = fx::presence(ctx, Id::unique("acrux-permission-presence"), open, Motion::Float);
    if !p.mounted {
        menus.last_permission = None;
        menus.card_h = 0.0;
        return Vec::new();
    }
    // The room between the top of the conversation and the composer (mobile: above its composer).
    let max_height = bottom - top - 16.0;
    if max_height < MIN_VISIBLE_HEIGHT {
        menus.card_h = 0.0;
        return Vec::new();
    }
    let Some(active) = menus.last_permission.clone() else { return Vec::new() };
    let asked = questions(&active);
    let is_question = !asked.is_empty();

    let mut cmds = Vec::new();
    let height = if menus.card_h > 0.5 { menus.card_h.min(max_height) } else { max_height };
    let card = egui::Rect::from_min_size(pos2(center_x - w / 2.0, bottom - height), vec2(w, max_height));
    let shown = egui::Rect::from_min_size(card.min, vec2(w, height));
    let area_id = Id::unique("acrux-permission");
    egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .fade_in(false)
        .fixed_pos(card.min)
        .constrain(false)
        .show(ctx, |ui| {
            ctx.set_transform_layer(ui.layer_id(), p.transform(shown));
            ui.set_opacity(p.opacity);
            if p.exiting {
                ui.disable();
            }
            ui.set_clip_rect(shown.expand(60.0));
            ui.interact(shown, area_id.with("swallow"), Sense::click());
            let head_text = if is_question || is_choice(&active) { "QUESTION" } else { "APPROVAL REQUIRED" };
            let head_g = LABEL.galley(ui, head_text, t.warning);
            let buttons = build_buttons(menus, &active, is_question, open);
            let plan = plan_layout(ui, w, max_height, head_g.size(), &buttons);

            let slot = ui.painter().add(Shape::Noop);
            let pre_painted = menus.card_h > 0.5;
            if pre_painted {
                fx::floating(ui.painter(), shown, Floating::PermissionCard, env);
            }
            let inner_clip = card.shrink(1.5);
            let inner = ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(inner_clip));
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(plan.pad_h, plan.pad_v))
                    .show(ui, |ui| {
                        ui.set_width(plan.inner_w);
                        ui.spacing_mut().item_spacing = vec2(8.0, plan.gap_y);
                        let header = |ui: &mut Ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            paint_header(ui, is_question || is_choice(&active), plan.compact, t, env, head_g.clone());
                        };
                        if plan.scroll_whole_card || (is_question && plan.body_budget < 50.0) {
                            egui::ScrollArea::vertical()
                                .id_salt(("perm-card-scroll", active.card_id.to_string()))
                                .min_scrolled_height(0.0)
                                .max_height(plan.inner_max_h)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width().max(1.0));
                                    ui.spacing_mut().item_spacing = vec2(8.0, plan.gap_y);
                                    ui.horizontal(|ui| {
                                        header(ui);
                                        queued(ui, s, t);
                                    });
                                    if is_question {
                                        question::show(ui, &mut menus.picks, &active, &asked, open, t);
                                    } else {
                                        paint_tool_content_inline(ui, &active, plan.compact, t);
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(BUTTON_GAP, BUTTON_GAP);
                                        paint_buttons_into(ui, menus, &buttons, &active, &mut cmds, t);
                                    });
                                });
                        } else {
                            // Header row (optionally sharing the row with actions in compact layouts).
                            ui.horizontal(|ui| {
                                header(ui);
                                if plan.inline_actions {
                                    let slack = (ui.available_width() - plan.buttons_row_w).max(0.0);
                                    if slack > 0.0 {
                                        ui.add_space(slack);
                                    }
                                    paint_buttons_into(ui, menus, &buttons, &active, &mut cmds, t);
                                } else {
                                    queued(ui, s, t);
                                }
                            });
                            if is_question {
                                egui::ScrollArea::vertical()
                                    .id_salt(("perm-questions", active.card_id.to_string()))
                                    .min_scrolled_height(0.0)
                                    .max_height(plan.body_budget.min(320.0))
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| question::show(ui, &mut menus.picks, &active, &asked, open, t));
                            } else {
                                paint_tool_body(ui, &active, &plan, t);
                            }
                            if !plan.inline_actions {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(BUTTON_GAP, BUTTON_GAP);
                                    paint_buttons_into(ui, menus, &buttons, &active, &mut cmds, t);
                                });
                            }
                        }
                    })
                    .response
                    .rect
            });

            // Sync the measured height for `fx::floating` behind the content; discard the pass
            // so the background matches from the first frame.
            let rect = inner.inner.intersect(card);
            let measured_h = rect.height().min(max_height);
            if (measured_h - menus.card_h).abs() > 0.5 {
                menus.card_h = measured_h;
                ctx.request_discard("permission card height changed");
                ctx.request_repaint();
            }
            if !pre_painted {
                ui.painter().set(
                    slot,
                    Shape::Vec(vec![
                        Shape::rect_filled(rect, CornerRadius::same(t.surface.card_radius as u8), t.fx.glass_strong),
                        Shape::rect_stroke(rect, CornerRadius::same(t.surface.card_radius as u8), Stroke::new(1.5, t.warning), egui::StrokeKind::Inside),
                    ]),
                );
            }
        });
    if !p.animating {
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Middle, area_id), TSTransform::IDENTITY);
    }
    cmds
}

/// The engine command for one of the request's own options: approvals go by their kind (the
/// engine's toast names the choice), anything else by its id.
fn option_cmd(req: &PermissionRequest, option_id: &str, kind: &str) -> Cmd {
    const KINDS: [&str; 4] = ["allow_once", "allow_always", "reject_once", "reject_always"];
    match KINDS.iter().find(|k| **k == kind) {
        Some(&k) if !is_choice(req) => Cmd::Permission(req.card_id, vec![k]),
        _ => Cmd::Choose(req.card_id, option_id.to_owned()),
    }
}

fn build_buttons(menus: &mut MenuState, active: &PermissionRequest, is_question: bool, open: bool) -> Vec<ActionButton> {
    if is_question {
        let ready = menus.picks.answers(active).is_some();
        return vec![
            ActionButton {
                kind: Btn::Primary,
                label: "Send answers".into(),
                enabled: ready && open,
                hover: Some(if ready { "Send your answers (Alt+Y)" } else { "Pick an answer for every question" }),
                payload: Payload::Answers,
            },
            ActionButton {
                kind: Btn::Ghost,
                label: "Skip".into(),
                enabled: open,
                hover: Some("Alt+N"),
                payload: Payload::Cmd(Cmd::Permission(active.card_id, vec!["reject_once"])),
            },
        ];
    }
    if !active.options.is_empty() {
        active
            .options
            .iter()
            .map(|opt| {
                let kind = if opt.kind.starts_with("reject") {
                    Btn::Danger
                } else if opt.kind == "allow_once" {
                    Btn::Primary
                } else {
                    Btn::Secondary
                };
                let label = if opt.name.trim().is_empty() { opt.option_id.clone() } else { opt.name.clone() };
                ActionButton {
                    kind,
                    label,
                    enabled: open,
                    hover: None,
                    payload: Payload::Cmd(option_cmd(active, &opt.option_id, &opt.kind)),
                }
            })
            .collect()
    } else {
        vec![
            ActionButton {
                kind: Btn::Primary,
                label: "Approve".into(),
                enabled: open,
                hover: Some("Alt+Y"),
                payload: Payload::Cmd(Cmd::Permission(active.card_id, vec!["allow_once"])),
            },
            ActionButton {
                kind: Btn::Danger,
                label: "Disapprove".into(),
                enabled: open,
                hover: Some("Alt+N"),
                payload: Payload::Cmd(Cmd::Permission(active.card_id, vec!["reject_once"])),
            },
        ]
    }
}

/// Width of a card button (mobile's `style::button`: padding 12 each side).
fn button_w(ui: &Ui, label: &str) -> f32 {
    button_width(ui, None, label)
}

fn plan_layout(ui: &Ui, width: f32, max_height: f32, head_size: egui::Vec2, buttons: &[ActionButton]) -> CardLayout {
    let compact = max_height < 240.0;
    let tight = max_height < 140.0;
    let pad_h: i8 = if compact { 12 } else { 16 };
    let pad_v: i8 = if tight { 6 } else if compact { 8 } else { 16 };
    let gap_y: f32 = if tight { 4.0 } else if compact { 6.0 } else { 12.0 };
    let inner_w = (width - 2.0 * pad_h as f32).max(80.0);
    let inner_max_h = (max_height - 2.0 * pad_v as f32).max(0.0);

    let icon_box: f32 = if compact { 22.0 } else { 32.0 };
    let head_h = icon_box.max(head_size.y);
    let head_w = icon_box + 8.0 + head_size.x;

    let widths: Vec<f32> = buttons.iter().map(|b| button_w(ui, &b.label)).collect();
    let buttons_row_w = if widths.is_empty() {
        0.0
    } else {
        widths.iter().sum::<f32>() + BUTTON_GAP * (widths.len() - 1) as f32
    };

    // Predict wrapped button height conservatively (`inner_w - 2.0`) so chrome is never underestimated.
    let wrap_w = (inner_w - 2.0).max(1.0);
    let mut rows: usize = usize::from(!widths.is_empty());
    let mut line_x = 0.0_f32;
    for &w in &widths {
        if line_x > 0.0 && line_x + BUTTON_GAP + w > wrap_w {
            rows += 1;
            line_x = w;
        } else {
            line_x = if line_x > 0.0 { line_x + BUTTON_GAP + w } else { w };
        }
    }
    let buttons_wrapped_h = if rows == 0 {
        0.0
    } else {
        rows as f32 * BUTTON_HEIGHT + (rows - 1) as f32 * BUTTON_GAP
    };

    // In compact wide layouts, place header and actions on one row so the body gets
    // substantially more vertical space.
    let inline_actions = compact && !widths.is_empty() && head_w + 16.0 + buttons_row_w <= inner_w;
    let chrome_h = if inline_actions {
        2.0 * pad_v as f32 + head_h.max(BUTTON_HEIGHT) + gap_y
    } else {
        2.0 * pad_v as f32 + head_h + 2.0 * gap_y + buttons_wrapped_h
    };
    // Reserve 2 pt for subpixel / scroll-container rounding so the card never exceeds `max_height`.
    let body_budget = (max_height - chrome_h - 2.0).max(0.0);
    let scroll_whole_card = body_budget < 24.0;

    CardLayout {
        compact,
        pad_h,
        pad_v,
        gap_y,
        inner_w,
        inner_max_h,
        inline_actions,
        buttons_row_w,
        body_budget,
        scroll_whole_card,
    }
}

fn paint_buttons_into(
    ui: &mut Ui,
    menus: &mut MenuState,
    buttons: &[ActionButton],
    active: &PermissionRequest,
    cmds: &mut Vec<Cmd>,
    t: &Tokens,
) {
    for btn in buttons {
        let w = button_w(ui, &btn.label).min(ui.max_rect().width());
        let (rect, _) = ui.allocate_exact_size(vec2(w, BUTTON_HEIGHT), Sense::hover());
        let mut resp = button(ui, rect, btn.kind, t.surface.tile_radius(), None, &btn.label, btn.enabled, t);
        if resp.gained_focus() { resp.scroll_to_me(None); }
        if let Some(tip) = btn.hover {
            resp = if btn.enabled { resp.tip(tip) } else { resp.disabled_tip(tip) };
        }
        if resp.clicked() && btn.enabled {
            match &btn.payload {
                Payload::Cmd(cmd) => cmds.push(cmd.clone()),
                Payload::Answers => {
                    if let Some(answers) = menus.picks.answers(active) {
                        cmds.push(Cmd::Answer(active.card_id, answers));
                    }
                }
            }
        }
    }
}

/// `.permission-head`: a warning-tinted icon box and the uppercase title.
fn paint_header(ui: &mut Ui, is_question: bool, compact: bool, t: &Tokens, env: &Env<'_>, head_g: std::sync::Arc<egui::Galley>) {
    let icon_box = if compact { 22.0 } else { 32.0 };
    let icon_size = if compact { 13.0 } else { 18.0 };
    let (icon_rect, _) = ui.allocate_exact_size(vec2(icon_box, icon_box), Sense::hover());
    fx::glow_warn(ui.painter(), icon_rect, t.surface.ctrl_radius, t.warning, env.fx);
    ui.painter().rect_filled(icon_rect, t.surface.ctrl_radius, alpha(t.warning, 0.14));
    paint_icon(ui.painter(), if is_question { Icon::Spark } else { Icon::Shield }, icon_rect.center(), icon_size, t.warning);
    let (trect, header) = ui.allocate_exact_size(head_g.size(), Sense::hover());
    header.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, head_g.text()));
    ui.painter().galley(trect.min, head_g, t.warning);
}

/// Acrux's queue: how many more requests wait behind this one, at the end of the header.
fn queued(ui: &mut Ui, s: &AppState, t: &Tokens) {
    if s.permission_queue.is_empty() {
        return;
    }
    let g = META.galley(ui, &format!("+{} queued", s.permission_queue.len()), t.muted);
    ui.add_space((ui.available_width() - g.size().x).max(0.0));
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, t.muted);
}

fn tool_title(active: &PermissionRequest) -> &str {
    if active.title.trim().is_empty() { "Run tool action" } else { active.title.as_str() }
}

/// The tool's input as mobile shows it (`display_value`): a string as is, JSON pretty-printed.
/// Agents' choice requests show only their title.
fn tool_formatted_input(active: &PermissionRequest) -> Option<String> {
    if is_choice(active) {
        return None;
    }
    let raw = active.raw_input.trim();
    let text = match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(serde_json::Value::String(s)) => s,
        Ok(serde_json::Value::Null) => String::new(),
        Ok(other) => serde_json::to_string_pretty(&other).unwrap_or_default(),
        Err(_) => raw.to_owned(),
    };
    Some(text).filter(|s| !s.is_empty())
}

pub(super) fn paint_title_text(ui: &mut Ui, title: &str, t: &Tokens) {
    let w = ui.available_width().max(1.0);
    let g = TITLE_MD.galley_wrapped(ui, title, t.text, w);
    let (r, response) = ui.allocate_exact_size(g.size(), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, title));
    ui.painter().galley(r.min, g, t.text);
}

fn paint_input_box(ui: &mut Ui, formatted: &str, pad_v: i8, scroll: Option<(&str, f32)>, t: &Tokens) {
    egui::Frame::new()
        .fill(t.code)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(t.surface.ctrl_radius as u8))
        .inner_margin(egui::Margin::symmetric(12, pad_v))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(1.0);
            ui.set_width(inner_w);
            let draw_pre = |ui: &mut Ui| {
                let g = CODE.galley_wrapped(ui, formatted, t.text2, inner_w);
                let (r, response) = ui.allocate_exact_size(g.size(), Sense::hover());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, formatted));
                ui.painter().galley(r.min, g, t.text2);
            };
            if let Some((id, max_h)) = scroll {
                egui::ScrollArea::vertical()
                    .id_salt(("perm-input", id))
                    .min_scrolled_height(0.0)
                    .max_height(max_h.max(0.0))
                    .auto_shrink([false, true])
                    .show(ui, draw_pre);
            } else {
                draw_pre(ui);
            }
        });
}

fn paint_tool_content_inline(ui: &mut Ui, active: &PermissionRequest, compact: bool, t: &Tokens) {
    paint_title_text(ui, tool_title(active), t);
    if let Some(formatted) = tool_formatted_input(active) {
        paint_input_box(ui, &formatted, if compact { 6 } else { 8 }, None, t);
    }
}

fn paint_tool_body(ui: &mut Ui, active: &PermissionRequest, plan: &CardLayout, t: &Tokens) {
    let title = tool_title(active);
    let formatted_input = tool_formatted_input(active);
    let id = active.card_id.to_string();

    // When vertical space is ample and there is formatted input, give title and input their own
    // scroll areas so the title stays readable while scrolling a long command/payload.
    if let Some(ref formatted) = formatted_input
        && plan.body_budget >= SPLIT_BODY_MIN
    {
        let input_pad_v: i8 = if plan.compact { 6 } else { 8 };
        let min_input_box = 2.0 * input_pad_v as f32 + 24.0;
        let title_cap = (plan.body_budget - plan.gap_y - min_input_box).max(24.0);
        let title_max_h = (plan.body_budget * 0.35).clamp(24.0, 96.0).min(title_cap);

        let title_top = ui.cursor().top();
        egui::ScrollArea::vertical()
            .id_salt(("perm-title", &id))
            .min_scrolled_height(0.0)
            .max_height(title_max_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(1.0));
                paint_title_text(ui, title, t);
            });
        let title_used = (ui.cursor().top() - title_top).max(0.0);
        let input_max_h = (plan.body_budget - title_used - 2.0 * input_pad_v as f32).max(16.0);
        paint_input_box(ui, formatted, input_pad_v, Some((&id, input_max_h)), t);
        return;
    }

    // Compact or title-only mode: a single scroll area strictly capped at `body_budget`.
    egui::ScrollArea::vertical()
        .id_salt(("perm-body", &id))
        .min_scrolled_height(0.0)
        .max_height(plan.body_budget)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(1.0));
            ui.spacing_mut().item_spacing.y = if plan.compact { 6.0 } else { 8.0 };
            paint_title_text(ui, title, t);
            if let Some(formatted) = formatted_input {
                paint_input_box(ui, &formatted, if plan.compact { 6 } else { 8 }, None, t);
            }
        });
}
