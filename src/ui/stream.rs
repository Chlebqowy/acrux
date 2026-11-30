//! The conversation of one agent tab (Orbit Deck's `ui/stream.rs`, drawn with egui): user and
//! agent messages, collapsible thinking, inline tool cards (`ui::tool`, Orbit mobile's look),
//! notes, banners, the usage notice and the permission prompt. All text is selectable (copy on
//! select). Text uses the roles in `ui::typography`.

use egui::{Color32, CornerRadius, Rect, RichText, Sense, Stroke, Ui, vec2};

use super::markdown::{self, Block};
use super::fonts::TextStyle;
use super::fx::{self, Effects, Env, Floating, Fx};
use super::icons::{Icon, paint_icon};
use super::style::{self, R_SM, S1, S2, S3, S4, Tokens};
use super::tool;
use super::typography::{BODY, BODY_STRONG, CODE, HERO, Ink, KICKER, META, TEXT, TEXT_BOLD};
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, StreamItem, truncate_ellipsis};

/// Max text column width (Orbit mobile's 720 px chat column).
pub fn column_width(ui: &Ui) -> f32 {
    720.0f32.min(ui.available_width())
}

fn rich(role: TextStyle, s: impl Into<String>, color: Color32) -> RichText {
    role.rich(s).color(color)
}

/// Conversation text ([`BODY`]).
fn text(s: impl Into<String>, color: Color32) -> RichText {
    rich(BODY, s, color)
}

/// Emphasised conversation text ([`BODY_STRONG`]).
fn strong(s: impl Into<String>, color: Color32) -> RichText {
    rich(BODY_STRONG, s, color)
}

/// Meta text ([`META`]).
fn small(s: impl Into<String>, color: Color32) -> RichText {
    rich(META, s, color)
}

/// A left-accented card (banners, permission prompt, user messages).
fn card<R>(ui: &mut Ui, fill: Color32, edge: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let inner = egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(R_SM))
        .inner_margin(egui::Margin { left: (S3 + 2.0) as i8, right: S3 as i8, top: S2 as i8, bottom: S2 as i8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
    let r = inner.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_size(r.min, vec2(3.0, r.height())),
        CornerRadius { nw: R_SM, sw: R_SM, ne: 0, se: 0 },
        edge,
    );
    inner.inner
}

/// Text painted with a per-character gradient along the ramp (wordmarks, engine names).
pub fn gradient_label(ui: &mut Ui, label: &str, role: TextStyle, ramp: &[Color32; 4]) -> egui::Response {
    let mut job = egui::text::LayoutJob::default();
    let n = label.chars().count().max(2) - 1;
    for (i, ch) in label.chars().enumerate() {
        let c = style::ramp_sample(ramp, i as f32 / n as f32);
        job.append(&ch.to_string(), 0.0, role.format(c));
    }
    ui.label(job)
}

/// Banners above the conversation: errors, token limits, pause.
pub fn banners(ui: &mut Ui, s: &AppState, t: &Tokens) {
    if s.paused {
        card(ui, t.warn_bg, t.warning, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(strong("⏸ Paused and saved", t.warning));
                ui.label(text("Alt+Z resumes", t.text));
            });
        });
        ui.add_space(S2);
    }
    if let Some((title, detail)) = s.out_of_tokens_notice() {
        usage_notice(ui, &title, &detail, true, t);
        ui.add_space(S2);
    }
    if let Some(err) = &s.error_banner {
        card(ui, t.danger_bg, t.danger, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(strong("× Error", t.danger));
                ui.label(text(err.clone(), t.text));
            });
        });
        ui.add_space(S2);
    }
}

/// Orbit mobile's usage notice (`composer.rs` `usage_notice`): floating glass with a warning
/// (danger at the limit) border, the alert icon, a bold title and the detail; Deck's
/// out-of-tokens banner content.
pub fn usage_notice(ui: &mut Ui, title: &str, detail: &str, limit: bool, t: &Tokens) {
    let tone = t.ink(if limit { Ink::Danger } else { Ink::Warning });
    let w = ui.available_width();
    let text_w = w - 12.0 - 15.0 - 10.0 - 12.0;
    let tg = TEXT_BOLD.galley_wrapped(ui, title, t.ink(Ink::Primary), text_w);
    let bg = TEXT.galley_wrapped(ui, detail, t.ink(Ink::Secondary), text_w);
    let h = 10.0 + tg.size().y + 2.0 + bg.size().y + 10.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let env = Env { t: &t.fx, frost: None, busy: false, launching: false, fx: Fx::at(ui.input(|i| i.time), Effects::Full) };
    fx::floating(ui.painter(), rect, Floating::UsageNotice { limit }, &env);
    let p = ui.painter();
    paint_icon(p, Icon::Alert, egui::pos2(rect.left() + 12.0 + 7.5, rect.top() + 10.0 + tg.size().y / 2.0), 15.0, tone);
    let x = rect.left() + 12.0 + 15.0 + 10.0;
    let y2 = rect.top() + 10.0 + tg.size().y + 2.0;
    p.galley(egui::pos2(x, rect.top() + 10.0), tg, t.text);
    p.galley(egui::pos2(x, y2), bg, t.text2);
}

/// The permission prompt; returns the command for the clicked answer.
pub fn permission(ui: &mut Ui, s: &AppState, t: &Tokens) -> Option<Cmd> {
    let req = s.pending_permission.as_ref()?;
    let mut out = None;
    card(ui, t.warn_bg, t.warning, |ui| {
        let (c, _) = tool::tone(tool::kind_category(req.kind, &req.title), t);
        ui.horizontal_wrapped(|ui| {
            ui.label(strong("Permission", t.warning));
            ui.label(rich(super::typography::CODE_LINE, req.title.clone(), c));
            if !s.permission_queue.is_empty() {
                ui.label(small(format!("+{} queued", s.permission_queue.len()), t.muted));
            }
        });
        if !req.summary.is_empty() {
            ui.label(text(truncate_ellipsis(&req.summary, 400), t.text2));
        }
        ui.add_space(S1);
        ui.horizontal(|ui| {
            let allow = egui::Button::new(rich(super::typography::CONTROL, "Allow once  y", t.ink(Ink::OnAccent))).fill(t.accent);
            if ui.add(allow).clicked() {
                out = Some(Cmd::Permission(vec!["allow_once", "allow_always"]));
            }
            if ui.button(text("Always  a", t.text)).clicked() {
                out = Some(Cmd::Permission(vec!["allow_always", "allow_once"]));
            }
            if ui.button(text("Deny  n", t.danger)).clicked() {
                out = Some(Cmd::Permission(vec!["reject_once", "reject_always"]));
            }
        });
    });
    ui.add_space(S2);
    out
}

/// Empty conversation: the engine's name in its ramp, the model and folder.
pub fn empty(ui: &mut Ui, s: &AppState, t: &Tokens) {
    ui.add_space((ui.available_height() * 0.34).max(S5()));
    ui.vertical_centered(|ui| {
        gradient_label(ui, s.backend.label(), HERO, &t.ramp_ink);
        ui.add_space(S2);
        ui.label(text(format!("{} · {}", s.current_model_name(), s.workspace_short_name()), t.text2));
        ui.add_space(S1);
        ui.label(small(format!("{} {}", s.connection.symbol(), s.connection.label()), conn_color(s, t)));
    });
}

#[allow(non_snake_case)]
fn S5() -> f32 {
    style::S5
}

pub fn conn_color(s: &AppState, t: &Tokens) -> Color32 {
    use crate::orbit::state::ConnectionState as C;
    match s.connection {
        C::Connected => t.success,
        C::Connecting | C::Reconnecting => t.warning,
        C::Error => t.danger,
        C::Demo => t.info,
    }
}

/// Draw the conversation. Returns commands for clicks (thought toggles, tools, permission).
pub fn conversation(ui: &mut Ui, s: &AppState, t: &Tokens, follow_id: egui::Id) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    let width = column_width(ui);
    let side = ((ui.available_width() - width) / 2.0).max(0.0);
    egui::ScrollArea::vertical()
        .id_salt(follow_id)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(S4);
                    banners(ui, s, t);
                    if s.items.is_empty() {
                        empty(ui, s, t);
                    }
                    let mut prev_tool = false;
                    for (index, item) in s.items.iter().enumerate() {
                        let is_tool = matches!(item, StreamItem::ToolInline { .. });
                        if prev_tool && !is_tool {
                            ui.add_space(S2);
                        }
                        prev_tool = is_tool;
                        match item {
                            StreamItem::User { text: body, timestamp, delivered } => {
                                let edge = if *delivered { t.violet } else { t.border_strong };
                                card(ui, style::alpha(t.violet, 0.10), edge, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(strong("You", edge));
                                        if !timestamp.is_empty() {
                                            ui.label(small(timestamp.clone(), t.muted));
                                        }
                                        if !*delivered {
                                            ui.label(small("not seen by agent · Alt+Enter resends", t.warning));
                                        }
                                    });
                                    ui.label(text(body.clone(), if *delivered { t.text } else { t.muted }));
                                });
                                ui.add_space(S3);
                            }
                            StreamItem::Assistant { thought, thought_expanded, thought_seconds, markdown: md, streaming, elapsed_secs } => {
                                let live = *streaming && s.turn_active;
                                ui.horizontal(|ui| {
                                    ui.label(strong(format!("◆ {}", s.agent_name), t.ink(Ink::Accent)));
                                    if live {
                                        let detail = truncate_ellipsis(&s.live_activity_detail(), 60);
                                        ui.label(small(format!("{} {detail}", s.spinner_glyph()), t.info));
                                    } else if let Some(secs) = elapsed_secs {
                                        ui.label(small(format!("{} {} for {secs:.1}s", s.completed_glyph(), s.thinking_past_label()), t.muted));
                                    }
                                });
                                if !thought.is_empty() {
                                    let thinking = live && md.is_empty();
                                    let chevron = if *thought_expanded { "▾" } else { "▸" };
                                    let dur = thought_seconds.map(|v| format!(" ({v:.1}s)")).unwrap_or_default();
                                    let (glyph, verb) = if thinking {
                                        (s.spinner_glyph(), s.thinking_label())
                                    } else {
                                        (s.completed_glyph(), s.thinking_past_label())
                                    };
                                    let r = ui.add(egui::Label::new(small(format!("{chevron} {glyph} {verb}{dur}"), t.muted)).sense(Sense::click()));
                                    if r.clicked() {
                                        cmds.push(Cmd::ToggleThought(index));
                                    }
                                    if r.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if *thought_expanded {
                                        let resp = ui.indent(("thought", index), |ui| ui.label(rich(TEXT, thought.clone(), t.ink(Ink::Muted))));
                                        let rr = resp.response.rect;
                                        ui.painter().vline(rr.left() - S2, rr.y_range(), Stroke::new(1.0, t.border_strong));
                                    }
                                    ui.add_space(S1);
                                }
                                if !md.is_empty() {
                                    for block in markdown::render(md, t, width) {
                                        match block {
                                            Block::Text(job) => {
                                                ui.label(job);
                                            }
                                            Block::Rule => {
                                                ui.separator();
                                            }
                                            Block::Code { lang, text: code } => {
                                                egui::Frame::new()
                                                    .fill(t.code)
                                                    .corner_radius(R_SM)
                                                    .inner_margin(egui::Margin::symmetric(S3 as i8, S2 as i8))
                                                    .show(ui, |ui| {
                                                        ui.set_width(ui.available_width());
                                                        if !lang.is_empty() {
                                                            ui.label(rich(KICKER, lang.to_uppercase(), t.ink(Ink::Muted)));
                                                        }
                                                        ui.label(rich(CODE, code, t.ink(Ink::Secondary)));
                                                    });
                                            }
                                        }
                                    }
                                    if live {
                                        ui.label(text("▍", t.accent));
                                    }
                                } else if live {
                                    ui.label(text(format!("{} {}", s.spinner_glyph(), truncate_ellipsis(&s.live_activity_detail(), 70)), t.accent_strong));
                                }
                                ui.add_space(S3);
                            }
                            StreamItem::ToolInline { tool_call_id } => {
                                if let Some(tc) = s.tools.iter().find(|x| x.id == *tool_call_id) {
                                    let clock = Fx::at(ui.input(|i| i.time), Effects::Full);
                                    cmds.extend(tool::card(ui, tc, t, clock));
                                    ui.add_space(6.0);
                                }
                            }
                            StreamItem::SystemNote { text: note, is_error } => {
                                let (c, icon) = if *is_error { (t.danger, "×") } else { (t.muted, "•") };
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(text(icon, c));
                                    ui.label(text(note.clone(), if *is_error { t.danger } else { t.text2 }));
                                });
                                ui.add_space(S2);
                            }
                        }
                    }
                    if let Some(cmd) = permission(ui, s, t) {
                        cmds.push(cmd);
                    }
                    ui.add_space(S4);
                });
            });
        });
    cmds
}
