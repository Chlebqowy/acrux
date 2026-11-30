//! The conversation of one agent tab (Orbit Deck's `ui/stream.rs`, drawn with egui): user and
//! agent messages, collapsible thinking, inline tool rows, notes, banners and the permission
//! prompt. All text is selectable (copy on select).

use egui::{Align, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, Ui, vec2};

use super::markdown::{self, Block};
use super::style::{self, R_SM, S1, S2, S3, S4, Tokens};
use crate::orbit::acp::ToolCallStatus;
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, StreamItem, ToolCallRecord, truncate_ellipsis, truncate_middle_path};

/// Max text column width (≈78 monospace characters, as in Orbit Deck).
pub fn column_width(ui: &Ui) -> f32 {
    let w = ui.fonts_mut(|f| f.glyph_width(&FontId::monospace(style::T_BODY), 'M'));
    (w * 80.0).min(ui.available_width())
}

pub fn tool_glyph(kind: crate::orbit::acp::ToolCallKind, t: &Tokens) -> (&'static str, Color32) {
    use crate::orbit::acp::ToolCallKind as K;
    match kind {
        K::Read => ("◇", t.info),
        K::Edit | K::Delete | K::Move => ("Δ", t.warning),
        K::Execute => ("❯", t.success),
        K::Search => ("◈", t.purple),
        K::Fetch => ("↗", t.blue),
        K::Think | K::Other => ("•", t.muted),
    }
}

pub fn status_glyph(status: ToolCallStatus, s: &AppState, t: &Tokens) -> (&'static str, Color32) {
    match status {
        ToolCallStatus::Completed => ("✓", t.success),
        ToolCallStatus::Failed => ("×", t.danger),
        ToolCallStatus::InProgress => (s.spinner_glyph(), t.info),
        ToolCallStatus::Pending => ("○", t.muted),
    }
}

fn text(s: impl Into<String>, color: Color32) -> RichText {
    RichText::new(s.into()).color(color).font(FontId::monospace(style::T_BODY))
}

fn small(s: impl Into<String>, color: Color32) -> RichText {
    RichText::new(s.into()).color(color).font(FontId::monospace(style::T_SMALL))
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
pub fn gradient_label(ui: &mut Ui, label: &str, size: f32, ramp: &[Color32; 4]) -> egui::Response {
    let mut job = egui::text::LayoutJob::default();
    let n = label.chars().count().max(2) - 1;
    for (i, ch) in label.chars().enumerate() {
        let c = style::ramp_sample(ramp, i as f32 / n as f32);
        job.append(&ch.to_string(), 0.0, egui::TextFormat { font_id: FontId::monospace(size), color: c, ..Default::default() });
    }
    ui.label(job)
}

/// Banners above the conversation: errors, token limits, pause.
pub fn banners(ui: &mut Ui, s: &AppState, t: &Tokens) {
    if s.paused {
        card(ui, t.warn_bg, t.warning, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(text("⏸ Paused and saved", t.warning).strong());
                ui.label(text("Alt+Z resumes", t.text));
            });
        });
        ui.add_space(S2);
    }
    if let Some((title, detail)) = s.out_of_tokens_notice() {
        card(ui, t.warn_bg, t.warning, |ui| {
            ui.label(text(title, t.warning).strong());
            ui.label(text(detail, t.text));
        });
        ui.add_space(S2);
    }
    if let Some(err) = &s.error_banner {
        card(ui, t.danger_bg, t.danger, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(text("× Error", t.danger).strong());
                ui.label(text(err.clone(), t.text));
            });
        });
        ui.add_space(S2);
    }
}

/// The permission prompt; returns the command for the clicked answer.
pub fn permission(ui: &mut Ui, s: &AppState, t: &Tokens) -> Option<Cmd> {
    let req = s.pending_permission.as_ref()?;
    let mut out = None;
    card(ui, t.warn_bg, t.warning, |ui| {
        let (g, c) = tool_glyph(req.kind, t);
        ui.horizontal_wrapped(|ui| {
            ui.label(text("Permission", t.warning).strong());
            ui.label(text(format!("{g} {}", req.title), c));
            if !s.permission_queue.is_empty() {
                ui.label(small(format!("+{} queued", s.permission_queue.len()), t.muted));
            }
        });
        if !req.summary.is_empty() {
            ui.label(text(truncate_ellipsis(&req.summary, 400), t.text2));
        }
        ui.add_space(S1);
        ui.horizontal(|ui| {
            let allow = egui::Button::new(RichText::new("Allow once  y").color(t.on_accent).strong()).fill(t.accent);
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
        gradient_label(ui, s.backend.label(), 28.0, &t.ramp_ink);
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

fn tool_row(ui: &mut Ui, s: &AppState, tc: &ToolCallRecord, t: &Tokens, cmds: &mut Vec<Cmd>) {
    let (sym, sc) = status_glyph(tc.status, s, t);
    let (g, gc) = tool_glyph(tc.kind, t);
    let chars = (ui.available_width() / 8.2) as usize;
    let loc = tc
        .locations
        .first()
        .map(|p| truncate_middle_path(p, chars.saturating_sub(tc.title.len() + 20)))
        .unwrap_or_else(|| truncate_ellipsis(tc.raw_input.lines().next().unwrap_or(""), chars.saturating_sub(tc.title.len() + 20)));
    let row = ui.horizontal(|ui| {
        ui.label(text(format!("{sym} "), sc).strong());
        ui.label(text(format!("{g} {}", tc.title), gc).strong());
        if !loc.is_empty() {
            ui.label(text(format!("· {loc}"), t.text2));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(small(tc.duration_label(), t.muted));
            ui.label(small(if tc.expanded { "▾" } else { "▸" }, t.muted));
        });
    });
    let resp = ui.interact(row.response.rect, ui.scope_id().with(("tool", &tc.id)), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(row.response.rect.expand(2.0), R_SM, style::alpha(t.hover, 0.35));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.painter().rect_filled(
        Rect::from_min_size(row.response.rect.left_top() - vec2(S2, 0.0), vec2(2.0, row.response.rect.height())),
        1,
        sc,
    );
    if resp.clicked() {
        cmds.push(Cmd::ToggleTool(tc.id.clone()));
    }
    if tc.expanded {
        let body = |ui: &mut Ui, label: &str, content: &str| {
            if content.trim().is_empty() {
                return;
            }
            ui.label(small(label, t.muted));
            let shown: String = content.lines().take(40).collect::<Vec<_>>().join("\n");
            egui::Frame::new().fill(t.code).corner_radius(R_SM).inner_margin(S2 as i8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(small(shown, t.text2));
            });
        };
        ui.indent(("tool body", &tc.id), |ui| {
            if let Some(diff) = &tc.diff_preview {
                ui.label(small("Diff", t.muted));
                egui::Frame::new().fill(t.code).corner_radius(R_SM).inner_margin(S2 as i8).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for line in diff.lines().take(60) {
                        let c = if line.starts_with('+') {
                            t.success
                        } else if line.starts_with('-') {
                            t.danger
                        } else {
                            t.text2
                        };
                        ui.label(small(line, c));
                    }
                });
            }
            body(ui, "Input", &tc.raw_input);
            body(ui, "Output", &tc.raw_output);
        });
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
                                        ui.label(text("You", edge).strong());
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
                                    ui.label(text(format!("◆ {}", s.agent_name), t.accent).strong());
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
                                        let resp = ui.indent(("thought", index), |ui| ui.label(small(thought.clone(), t.muted)));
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
                                                            ui.label(small(lang, t.muted));
                                                        }
                                                        ui.label(text(code, t.text2));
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
                                    tool_row(ui, s, tc, t, &mut cmds);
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
