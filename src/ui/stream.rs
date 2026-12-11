//! The conversation of one agent tab, over the whole section above the composer: the two
//! message kinds (`ui::chat`) and the lines needed to tell what happened (waiting, notes,
//! errors). Thinking isn't shown here. One turn's text and tool calls make one reply with its folds.
//! Message text is selectable (copy on select).

use egui::{Color32, Ui};

use super::chat::user::Part;
use super::{chat, home};
use super::style::{S2, S3, S4, Tokens};
use super::typography::{BODY, Ink};
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, StreamItem};

pub fn conn_color(s: &AppState, t: &Tokens) -> Color32 {
    use crate::orbit::state::ConnectionState as C;
    match s.connection {
        C::Connected => t.success,
        C::Connecting | C::Reconnecting => t.warning,
        C::Error => t.danger,
        C::Demo => t.info,
    }
}

/// One paragraph of the conversation.
fn line(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(BODY.rich(text).color(color)).wrap());
    ui.add_space(S3);
}

/// What is wrong with the session as a whole (paused, out of tokens, errors).
fn problems(ui: &mut Ui, s: &AppState, t: &Tokens) {
    if s.paused {
        line(ui, "Paused and saved. Alt+Z resumes.", t.warning);
    }
    if let Some((title, detail)) = s.out_of_tokens_notice() {
        line(ui, format!("{title}\n{detail}"), t.danger);
    }
    if let Some(err) = &s.error_banner {
        line(ui, err.clone(), t.danger);
    }
}

/// One entry that isn't part of the agent's reply.
fn item(ui: &mut Ui, item: &StreamItem, t: &Tokens) {
    match item {
        StreamItem::User { text, delivered, .. } => {
            let mut parts = vec![Part::Text(text)];
            if !delivered {
                parts.push(Part::Note("Not seen by the agent; Alt+Enter resends", Ink::Warning));
            }
            chat::user::show(ui, &parts, t);
            ui.add_space(S4);
        }
        StreamItem::SystemNote { text, is_error } => {
            line(ui, text.clone(), if *is_error { t.danger } else { t.ink(Ink::Muted) });
        }
        StreamItem::Assistant { .. } | StreamItem::ToolInline { .. } => {}
    }
}

fn in_reply(item: &StreamItem) -> bool {
    matches!(item, StreamItem::Assistant { .. } | StreamItem::ToolInline { .. })
}

/// The agent's reply made of `items`: its text and tool calls. Nothing if it has neither.
fn reply(ui: &mut Ui, s: &AppState, items: &[StreamItem], streaming: bool, t: &Tokens) {
    let mut text = Vec::new();
    let mut calls = Vec::new();
    for item in items {
        match item {
            StreamItem::Assistant { markdown, .. } => {
                text.extend(Some(markdown.trim_matches('\n')).filter(|m| !m.is_empty()));
            }
            StreamItem::ToolInline { tool_call_id } => {
                calls.extend(s.tools.iter().find(|c| c.id == *tool_call_id));
            }
            _ => {}
        }
    }
    if !text.is_empty() || !calls.is_empty() {
        let activity = chat::live::activity(calls);
        chat::agent(ui, s.backend, &text.join("\n\n"), streaming, &activity, &s.cwd, t);
        ui.add_space(S4);
    }
}

/// Whether the agent is working but hasn't started to answer.
fn waiting(s: &AppState) -> bool {
    s.turn_active
        && !matches!(s.items.last(), Some(StreamItem::Assistant { markdown, .. }) if !markdown.trim().is_empty())
}

/// Draw the conversation over all of `ui`. Returns commands for clicks (the home screen's).
pub fn conversation(ui: &mut Ui, s: &AppState, t: &Tokens, follow_id: egui::Id) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    egui::ScrollArea::vertical()
        .id_salt(follow_id)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(S3 as i8, 0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                super::commands::scroll_conversation(ui);
                ui.add_space(S4);
                problems(ui, s, t);
                if s.items.is_empty() {
                    cmds.extend(home::show(ui, s, t));
                }
                let mut index = 0;
                for group in s.items.chunk_by(|a, b| in_reply(a) && in_reply(b)) {
                    let streaming = s.turn_active && index + group.len() == s.items.len();
                    ui.push_id(index, |ui| match group {
                        [first, ..] if in_reply(first) => reply(ui, s, group, streaming, t),
                        _ => group.iter().for_each(|entry| item(ui, entry, t)),
                    });
                    index += group.len();
                }
                if waiting(s) {
                    line(ui, s.thinking_label(), t.ink(Ink::Muted));
                }
                ui.add_space(S2);
            });
        });
    cmds
}
