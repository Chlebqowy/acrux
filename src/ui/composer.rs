//! The composer under a conversation: Orbit mobile's terminal input
//! (`android-egui/src/composer.rs` `terminal_input`, `input_surface`, `send_button`, copied):
//! the composer glass with its flowing edge (`fx::composer`), the field surface with a focus
//! ring, and the round send button (stop while a turn runs and nothing is typed).
//!
//! Keys are Orbit Deck's: Enter sends a prompt or `/command`, Shift+Enter breaks the line,
//! ↑/↓ on the first/last line walk the sent prompts, Alt+Enter resends what the agent never
//! saw, Esc or Alt+X stops the turn. Unlike mobile's one-line field it grows to `MAX_ROWS`.

use egui::emath::TSTransform;
use egui::text::{CCursor, CCursorRange, CharIndex};
use egui::{Color32, Event, Id, Key, Modifiers, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};

use super::fx::{self, Ease, Effects, Env, Fx};
use super::icons::{Icon, paint_icon};
use super::style::{S2, S3, Tokens, alpha};
use super::typography::INPUT;
use super::widgets::DISABLED;
use super::Tab;
use crate::orbit::core::Cmd;
use crate::orbit::state::AppState;

/// Mobile's `CONTROL_H`: the send button and the one-line field.
const CONTROL_H: f32 = 44.0;
/// Mobile's `TEXTAREA_R`.
const TEXTAREA_R: f32 = 14.0;
/// The field scrolls past this many lines.
const MAX_ROWS: f32 = 6.0;
const MAX_W: f32 = 820.0;
/// Space under the composer.
const PAD_B: f32 = 4.0;

fn field_id(tab: &Tab) -> Id {
    Id::unique(("acrux-composer", tab.id))
}

/// The composer's width inside an area `width` wide.
fn width(area: f32) -> f32 {
    (area - 4.0).clamp(120.0, MAX_W)
}

/// Height of the text field for `draft`.
fn field_height(ui: &Ui, draft: &str, composer_w: f32) -> f32 {
    // Composer padding, send button and its gap, then the surface's own inset.
    let text_w = composer_w - 2.0 * S2 - CONTROL_H - S2 - 2.0 * (1.0 + S3);
    // A trailing newline still takes its (empty) line.
    let probe = if draft.is_empty() || draft.ends_with('\n') { format!("{draft} ") } else { draft.to_owned() };
    let row = INPUT.galley(ui, " ", Color32::WHITE).size().y;
    let text = INPUT.galley_wrapped(ui, &probe, Color32::WHITE, text_w.max(40.0)).size().y;
    CONTROL_H + text.min(row * MAX_ROWS) - row
}

/// What the composer takes from the bottom of `area` (the conversation gets the rest).
pub fn space(ui: &Ui, draft: &str, area: Rect) -> f32 {
    field_height(ui, draft, width(area.width())) + 2.0 * S2 + S2 + PAD_B
}

/// Takes `key` from the input if it is pressed with modifiers `want` accepts.
fn take_key(ui: &Ui, key: Key, want: impl Fn(Modifiers) -> bool) -> bool {
    if !ui.is_enabled() {
        return false;
    }
    ui.input_mut(|input| {
        let before = input.events.len();
        input.events.retain(|e| {
            !matches!(e, Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && want(*modifiers))
        });
        input.events.len() != before
    })
}

fn plain(m: Modifiers) -> bool {
    !m.shift && !m.alt && !m.command && !m.ctrl
}

fn alt(m: Modifiers) -> bool {
    m.alt && !m.command && !m.ctrl
}

/// Deck's ↑/↓ through the sent prompts; the unsent draft comes back past the newest one.
fn history(tab: &mut Tab, sent: &[String], older: bool) -> bool {
    let next = match (tab.history_pos, older) {
        (None, true) if !sent.is_empty() => {
            tab.stash = tab.draft.clone();
            Some(sent.len() - 1)
        }
        (None, _) => return false,
        (Some(i), true) => Some(i.saturating_sub(1)),
        (Some(i), false) => (i + 1 < sent.len()).then_some(i + 1),
    };
    tab.history_pos = next;
    tab.draft = match next {
        Some(i) => sent.get(i).cloned().unwrap_or_default(),
        None => std::mem::take(&mut tab.stash),
    };
    true
}

/// Reads the composer's keys before the field sees them.
fn keys(ui: &Ui, tab: &mut Tab, s: &AppState, cmds: &mut Vec<Cmd>, submit: &mut bool) {
    let id = field_id(tab);
    // Stopping works wherever the focus is (Esc also leaves a text field on its own).
    if s.turn_active && (take_key(ui, Key::Escape, plain) || take_key(ui, Key::X, alt)) {
        cmds.push(Cmd::Halt);
    }
    if !ui.memory(|m| m.has_focus(id)) {
        return;
    }
    if take_key(ui, Key::Enter, alt) {
        cmds.push(Cmd::ResendUnseen);
    }
    *submit |= take_key(ui, Key::Enter, plain);

    let cursor = egui::TextEdit::load_state(ui.ctx(), id)
        .and_then(|state| state.cursor.char_range())
        .map_or(tab.draft.chars().count(), |range| range.primary.index.0);
    let browsing = tab.history_pos.is_some();
    let first_line = !tab.draft.chars().take(cursor).any(|c| c == '\n');
    let last_line = !tab.draft.chars().skip(cursor).any(|c| c == '\n');
    let up = first_line && (browsing || !s.prompt_history.is_empty()) && take_key(ui, Key::ArrowUp, plain);
    let down = !up && last_line && browsing && take_key(ui, Key::ArrowDown, plain);
    if (up || down) && history(tab, &s.prompt_history, up) {
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let end = CCursor { index: CharIndex(tab.draft.chars().count()), prefer_next_row: false };
        state.cursor.set_char_range(Some(CCursorRange::one(end)));
        egui::TextEdit::store_state(ui.ctx(), id, state);
    }
}

/// Focuses the field, unless it is already: asking again would drop egui's lock on the arrow
/// keys for a frame, and ↑ would move the focus away.
fn take_focus(ui: &Ui, id: Id) {
    ui.memory_mut(|m| {
        if !m.has_focus(id) {
            m.request_focus(id);
        }
    });
}

/// Draws the composer at the bottom of `area` and returns what the user asked for. `clock` is
/// the sky's (it only runs while an agent works); `focus` takes the keyboard.
pub fn composer(ui: &mut Ui, area: Rect, tab: &mut Tab, s: &AppState, t: &Tokens, clock: f64, focus: bool) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    let mut submit = false;
    keys(ui, tab, s, &mut cmds, &mut submit);

    let w = width(area.width());
    let field_h = field_height(ui, &tab.draft, w);
    let rect = Rect::from_min_size(
        pos2(area.center().x - w / 2.0, area.bottom() - PAD_B - field_h - 2.0 * S2),
        vec2(w, field_h + 2.0 * S2),
    );
    let id = field_id(tab);
    let focused = ui.memory(|m| m.has_focus(id));
    let busy = s.turn_active || s.local_status.is_some();
    let line = alpha(t.fx.agent[2], 0.45);
    let env = Env { t: &t.fx, frost: None, busy, launching: false, fx: Fx::at(clock, Effects::Full) };
    fx::composer(ui.painter(), rect, &env, focused.then_some(line));

    let inner = rect.shrink(S2);
    let send_rect = Rect::from_min_size(pos2(inner.right() - CONTROL_H, inner.bottom() - CONTROL_H), Vec2::splat(CONTROL_H));
    let text_rect = Rect::from_min_max(inner.min, pos2(send_rect.left() - S2, inner.bottom()));
    let field = input_surface(ui, t, text_rect, focused.then_some(line));
    let placeholder = format!("Message {} or type a /command…", s.backend.short_label());
    let edited = text_field(ui, field, id, &mut tab.draft, &placeholder, t, focus);
    if edited {
        tab.history_pos = None;
    }

    let stop = s.turn_active && tab.draft.trim().is_empty();
    let label = if stop { "Stop the turn" } else { "Send" };
    let enabled = stop || !tab.draft.trim().is_empty();
    let clicked = send_button(ui, t, send_rect, id.with("send"), label, stop, enabled).clicked();
    if clicked && stop {
        cmds.push(Cmd::Halt);
    } else if (clicked || submit) && !tab.draft.trim().is_empty() {
        cmds.push(Cmd::Submit(std::mem::take(&mut tab.draft)));
        tab.history_pos = None;
        tab.stash.clear();
        take_focus(ui, id);
    }
    cmds
}

/// The field: no frame of its own (the surface is behind it), one line centred, then growing
/// and finally scrolling. Returns whether the user edited it.
fn text_field(ui: &mut Ui, rect: Rect, id: Id, draft: &mut String, hint: &str, t: &Tokens, focus: bool) -> bool {
    let row = INPUT.galley(ui, " ", t.text).size().y;
    let pad = ((CONTROL_H - row) / 2.0).max(0.0);
    let view = rect.shrink2(vec2(0.0, pad - 1.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(view).id_salt(id.with("view")));
    child.set_clip_rect(view.intersect(ui.clip_rect()));
    let visuals = child.visuals_mut();
    visuals.text_cursor.stroke.color = t.fx.agent[1];
    visuals.selection.bg_fill = alpha(t.fx.agent[1], 0.35);
    let out = egui::ScrollArea::vertical().id_salt(id.with("scroll")).max_height(view.height()).show(&mut child, |ui| {
        egui::TextEdit::multiline(draft)
            .id(id)
            .font(INPUT.font_id())
            .text_color(t.text)
            .hint_text(egui::RichText::new(hint).font(INPUT.font_id()).color(t.muted))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::symmetric(0, 1))
            .desired_rows(1)
            .desired_width(view.width())
            .show(ui)
            .response
    });
    let response = out.inner;
    // A click anywhere on the surface lands in the field.
    let surface = ui.interact(rect, id.with("surface"), Sense::hover());
    let pressed = surface.contains_pointer() && ui.input(|i| i.pointer.primary_pressed());
    if focus || pressed {
        take_focus(ui, id);
    }
    response.changed()
}

/// Mobile's `input_surface`: the field's rounded surface, ringed when focused.
fn input_surface(ui: &Ui, t: &Tokens, area: Rect, focus_line: Option<Color32>) -> Rect {
    let surface = if t.dark { alpha(t.text, 0.055) } else { Color32::from_white_alpha(158) };
    fx::fill_rrect(ui.painter(), area, TEXTAREA_R, fx::Fill::Solid(surface));
    if let Some(line) = focus_line {
        fx::ring(ui.painter(), area, TEXTAREA_R, 1.0, |_| line);
    }
    area.shrink2(vec2(1.0 + S3, 1.0))
}

/// Mobile's `send_button` (`.btn-primary.btn-icon.btn-send`, or `.btn-danger…` to stop):
/// a 44 px circle; pressed scales to .96 over 180 ms, hover brightens, disabled .42.
fn send_button(ui: &mut Ui, t: &Tokens, rect: Rect, id: Id, label: &str, stop: bool, enabled: bool) -> egui::Response {
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hovered = enabled && resp.hovered();
    let s = fx::tween(ui.ctx(), id.with("scale"), if pressed { 0.96 } else { 1.0 }, 0.18, Ease::STANDARD);
    let h = fx::tween(ui.ctx(), id.with("hover"), if hovered { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
    let transform = TSTransform::new(rect.center().to_vec2() * (1.0 - s), s);
    let r = rect.height() / 2.0;
    ui.with_visual_transform(transform, |ui| {
        let mut painter = ui.painter().clone();
        if !enabled {
            painter.multiply_opacity(DISABLED);
        }
        if stop {
            let (d, e2) = (t.danger, t.fx.tone_edit_2);
            let stops = [
                (0.0, fx::mix(alpha(d, 0.16), alpha(d, 0.26), h)),
                (1.0, fx::mix(alpha(e2, 0.12), alpha(e2, 0.20), h)),
            ];
            fx::fill_rrect(&painter, rect, r, fx::Fill::Linear(120.0, &stops));
            fx::ring(&painter, rect, r, 1.0, |_| alpha(d, 0.4));
            paint_icon(&painter, Icon::Stop, rect.center(), 16.0, d);
        } else {
            if enabled {
                fx::box_shadows(&painter, rect, r, &[fx::BoxShadow::new(0.0, 4.0, 16.0, 0.0, alpha(t.fx.agent[1], 0.35))]);
            }
            let bright = 1.0 + 0.12 * h;
            let (a, b) = (fx::filter_colour(t.fill[0], 1.0, bright), fx::filter_colour(t.fill[1], 1.0, bright));
            fx::fill_rrect(&painter, rect, r, fx::Fill::Linear(120.0, &[(0.0, a), (1.0, b)]));
            if enabled {
                fx::inset_highlight(&painter, rect, r, 1.0, Color32::from_white_alpha(51));
            }
            paint_icon(&painter, Icon::Send, rect.center(), 18.0, t.on_fill);
        }
    });
    resp.on_hover_text(label)
}
