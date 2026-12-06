//! Conversation mode's plain keys. ↑/↓ move the cursor over the parts, ←/→ and Enter/Space/O
//! fold, letters act on the part under it, I or Esc goes back to the composer.

use egui::{Key, Modifiers, Ui};

use super::{Kind, Part, copy_text, fold, panel, parts, select_id};
use crate::orbit::state::AppState;
use crate::prelude::*;
use crate::ui::commands::{self, Run};
use crate::ui::mode::Mode;
use crate::ui::{Acrux, Overlay};

/// Reads the keys; call before the conversation draws. Returns the app commands to run.
pub fn keys(ui: &Ui, acrux: &mut Acrux) -> Vec<Action> {
    let Some(tab) = acrux.focused().map(|t| t.id) else { return Vec::new() };
    let Some(s) = acrux.active_state() else { return Vec::new() };
    acrux.reading.sync(tab, s.session_id.as_deref());
    // A text selection owns the keyboard until its field loses it (Esc, or a click elsewhere).
    if let Some(grab) = acrux.reading.select {
        if !grab && !ui.memory(|m| m.has_focus(select_id())) {
            acrux.reading.select = None;
            // That Esc only ends the selection.
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
        return Vec::new();
    }
    // Not on the frame the mode was entered: that Esc was the composer's.
    let settled = acrux.mode == Mode::Conversation && acrux.last_mode == Mode::Conversation;
    if !settled || acrux.overlay != Overlay::None || ui.memory(|m| m.focused().is_some()) {
        return Vec::new();
    }
    if acrux.reading.panel.is_some() {
        panel::keys(ui, acrux, &s);
        return Vec::new();
    }
    let shift = ui.input(|i| i.modifiers.shift);
    let take = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    move_cursor(ui, acrux, &s);
    // While a turn runs, Esc stops it (the composer reads that).
    if take(Key::I) || (!s.turn_active && take(Key::Escape)) {
        // The `i` must not be typed.
        ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        acrux.focus_composer = true;
        acrux.read_conversation = false;
    }
    let list = parts(&s);
    if let Some(i) = acrux.reading.at(list.len()) {
        let part = list[i];
        let open = if take(Key::ArrowLeft) {
            Some(Some(false))
        } else if take(Key::ArrowRight) {
            Some(Some(true))
        } else if take(Key::Enter) || take(Key::Space) || take(Key::O) {
            Some(None)
        } else {
            None
        };
        if let Some(open) = open {
            acrux.reading.cursor = Some(i);
            fold(acrux, &s, part, open);
        }
        if take(Key::V) {
            // Nothing folded can be selected.
            fold(acrux, &s, part, Some(true));
            acrux.reading.cursor = Some(i);
            acrux.reading.select = Some(true);
            acrux.reading.reveal = true;
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        }
    }
    if take(Key::C) {
        let part = acrux.reading.at(list.len()).map(|i| list[i]).filter(|_| !shift);
        copy(ui, acrux, &s, part);
    }
    if take(Key::F) {
        panel::open(acrux, &s, shift);
    }
    const KEYS: [(Key, Run); 4] =
        [(Key::T, Run::Thought), (Key::Y, commands::ALLOW), (Key::A, commands::ALWAYS), (Key::N, commands::DENY)];
    KEYS.iter().filter(|(key, _)| take(*key)).filter_map(|(_, run)| commands::action_of(*run)).collect()
}

/// ↑/↓ by part, Home/End to the ends, [ and ] by tool call.
fn move_cursor(ui: &Ui, acrux: &mut Acrux, s: &AppState) {
    let take = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    let list = parts(s);
    let Some(at) = acrux.reading.at(list.len()) else { return };
    let last = list.len() - 1;
    let is_tool = |p: &Part| matches!(p.kind, Kind::Tool(_));
    let to = if take(Key::ArrowUp) {
        at.saturating_sub(1)
    } else if take(Key::ArrowDown) {
        (at + 1).min(last)
    } else if take(Key::Home) {
        0
    } else if take(Key::End) {
        last
    } else if take(Key::OpenBracket) {
        list[..at].iter().rposition(is_tool).unwrap_or(at)
    } else if take(Key::CloseBracket) {
        list[at + 1..].iter().position(is_tool).map_or(at, |i| at + 1 + i)
    } else {
        return;
    };
    acrux.reading.cursor = Some(to);
    acrux.reading.reveal = true;
    // The inspector's selected tool follows.
    if let Kind::Tool(i) = list[to].kind {
        acrux.inspector.tool = Some(i);
        acrux.inspector.reveal = true;
    }
}

/// Copies `part`, or the last reply without one.
fn copy(ui: &Ui, acrux: &mut Acrux, s: &AppState, part: Option<Part>) {
    let part = part.or_else(|| parts(s).into_iter().rev().find(|p| p.kind == Kind::Reply));
    let text = part.map(|p| copy_text(s, p)).unwrap_or_default();
    if text.is_empty() {
        acrux.set_toast("Nothing to copy");
    } else {
        ui.ctx().copy_text(text);
        acrux.set_toast("Copied");
    }
}
