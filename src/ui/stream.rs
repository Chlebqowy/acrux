//! The conversation of one agent tab, for now as plain text over the whole section above the
//! composer: prompts (accent), replies (as they arrive, unformatted) and the lines needed to
//! tell what happened (waiting, notes, errors). Thinking and tool calls aren't shown here yet
//! (the inspector lists the tools). All text is selectable (copy on select).

use egui::{Color32, Ui};

use super::home;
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

fn item(ui: &mut Ui, item: &StreamItem, t: &Tokens) {
    match item {
        StreamItem::User { text, delivered: true, .. } => line(ui, text.clone(), t.ink(Ink::Accent)),
        StreamItem::User { text, .. } => {
            line(ui, format!("{text}\n(not seen by the agent; Alt+Enter resends)"), t.ink(Ink::Muted));
        }
        StreamItem::Assistant { markdown, .. } => {
            let reply = markdown.trim_matches('\n');
            if !reply.is_empty() {
                line(ui, reply, t.ink(Ink::Primary));
            }
        }
        StreamItem::SystemNote { text, is_error } => {
            line(ui, text.clone(), if *is_error { t.danger } else { t.ink(Ink::Muted) });
        }
        StreamItem::ToolInline { .. } => {}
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
                for entry in &s.items {
                    item(ui, entry, t);
                }
                if waiting(s) {
                    line(ui, s.thinking_label(), t.ink(Ink::Muted));
                }
                ui.add_space(S2);
            });
        });
    cmds
}
