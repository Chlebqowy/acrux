//! The composer under a conversation: Orbit mobile's terminal input
//! (`android-egui/src/composer.rs` `terminal_input`, `input_surface`, copied): the frosted
//! composer glass with its flowing edge (`fx::composer`), the field surface with a focus ring,
//! and the round buttons. Send, queue and stop behave as in mobile's chat composer: Stop shows
//! while a turn runs, and a typed draft puts Send beside it.
//!
//! Keys are Orbit Deck's: Enter sends a prompt or `/command`, Shift+Enter breaks the line,
//! ↑/↓ on the first/last line walk the sent prompts, Alt+Enter resends what the agent never
//! saw, Esc or Alt+X stops the turn. The field grows to `MAX_ROWS`.
//!
//! Unlike mobile, the decorations only move while an agent works (like the rest of Acrux).

use egui::emath::TSTransform;
use egui::text::{CCursor, CCursorRange, CharIndex, LayoutJob};
use egui::{Color32, Event, Id, Key, Modifiers, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};

use super::tip::Tip;
use super::fx::{self, Ease, Env, Fx};
use super::icons::{Icon, paint_icon};
use super::style::{S2, S3, Tokens, alpha};
use super::typography::INPUT;
use super::widgets::DISABLED;
use super::attachments::{self, Attachments};
use super::tui_key::{KEY_H, KeyLook, TuiKey};
use super::voice::{self, panel as voice_panel};
use super::Tab;
use crate::voice::{hear, speak};
use crate::orbit::backend::BackendKind;
use crate::orbit::config::ThemeMode;
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, ConnectionState};

/// Mobile's `CONTROL_H`: the send button and the one-line field.
const CONTROL_H: f32 = 44.0;
/// The field scrolls past this many lines.
const MAX_ROWS: usize = 8;
/// Mobile's field padding around its text, above and below together.
const FIELD_PAD: f32 = 22.0;
/// Mobile's `.tui-main` gap, between the conversation and the composer.
const GAP: f32 = 12.0;
/// Space under the composer (above the AI accuracy disclaimer).
const PAD_B: f32 = 3.0;
const DISCLAIMER_PAD_B: f32 = 2.0;
const FIELD_INSET: f32 = 1.0 + S3;

fn disclaimer_galley(ui: &Ui, width: f32, colour: Color32, compact: bool) -> std::sync::Arc<egui::Galley> {
    let font = crate::ui::fonts::sans(crate::ui::fonts::Weight::W400, 10.5);
    let text = if compact { "AI can make mistakes. Verify." } else { crate::ui::tos::AI_CHAT_DISCLAIMER };
    let job = LayoutJob::simple(text.to_owned(), font, colour, width);
    ui.fonts_mut(|f| f.layout_job(job))
}

pub fn field_id(tab: &Tab) -> Id {
    Id::unique(("acrux-composer", tab.id))
}

/// The composer's width inside an area `width` wide: all of it, at any window size.
pub fn width(area: f32) -> f32 {
    (area - 4.0).max(120.0)
}

/// The image button left of the field: mobile's icon pill, as wide as [`TuiKey`] draws it.
const ATTACH_W: f32 = 24.0 + ATTACH_ICON;
const ATTACH_ICON: f32 = 13.0;

/// The microphone in the field's end while a turn runs.
const MIC_W: f32 = 30.0;

/// What the voice controls add to the focus order (`Tab::shutdown`).
pub(super) fn voice_ids(field: Id) -> impl Iterator<Item = Id> {
    ["mic", "cancel", "keep", "language"].into_iter().map(move |key| field.with(key))
}

/// Whether there is something to send, and it is ready.
fn has_message(draft: &str, images: &Attachments) -> bool {
    (!draft.trim().is_empty() || !images.is_empty()) && images.ready()
}

/// Height of the text field for `draft`.
fn field_height(ui: &Ui, draft: &str, text_w: f32) -> f32 {
    let font = INPUT.font_id();
    let mut job = LayoutJob::simple(draft.to_owned(), font.clone(), Color32::WHITE, text_w);
    // Match multiline TextEdit, including the spaces before a wrap.
    job.keep_trailing_whitespace = true;
    job.wrap.max_rows = MAX_ROWS;
    ui.fonts_mut(|fonts| {
        let row_height = fonts.row_height(&font);
        let rows = fonts.layout_job(job).rows.len().max(1);
        (rows as f32 * row_height + FIELD_PAD).max(CONTROL_H)
    })
}

pub struct Layout {
    pub rect: Rect,
    disclaimer_top: f32,
    compact: bool,
    queueing: bool,
    attach: bool,
}

impl Layout {
    pub fn conversation_bottom(&self) -> f32 {
        self.rect.top() - if self.compact { super::style::S1 } else { GAP }
    }
}

pub fn layout(ui: &Ui, area: Rect, draft: &str, images: &Attachments, state: &AppState) -> Layout {
    let connected = matches!(state.connection, ConnectionState::Connected | ConnectionState::Demo);
    let visible_draft = if connected || state.turn_active { draft } else { "" };
    let queueing = state.turn_active && has_message(visible_draft, images);
    let attach = attachments::unsupported(state).is_none();
    let width = width(area.width());
    let buttons_width = if queueing { 2.0 } else { 1.0 } * (CONTROL_H + S2);
    let keys = usize::from(attach) + usize::from(speak::supported());
    let attach_width = keys as f32 * (ATTACH_W + S2) + if state.turn_active && hear::supported() { MIC_W } else { 0.0 };
    let text_width = width - 2.0 * (S2 + FIELD_INSET) - buttons_width - attach_width;
    let images_height = images.height(S2);
    let height = field_height(ui, visible_draft, text_width) + 2.0 * S2 + images_height;
    let mut disc_h = disclaimer_galley(ui, width, Color32::WHITE, false).size().y + DISCLAIMER_PAD_B;
    let compact = area.height() - disc_h < CONTROL_H * 2.0 + 2.0 * S2 + PAD_B + GAP;
    if compact {
        disc_h = disclaimer_galley(ui, width, Color32::WHITE, true).size().y + DISCLAIMER_PAD_B;
    }
    let disclaimer_top = area.bottom() - disc_h;
    // Keep at least one row of conversation above even a long draft.
    let budget = disclaimer_top - area.top() - PAD_B - GAP - CONTROL_H;
    let height = height.min(budget.max(CONTROL_H + 2.0 * S2 + images_height));
    let rect = Rect::from_min_size(
        pos2(area.center().x - width / 2.0, disclaimer_top - PAD_B - height),
        vec2(width, height),
    );
    Layout { rect, disclaimer_top, compact, queueing, attach }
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
            tab.stash = tab.draft_message();
            Some(sent.len() - 1)
        }
        (None, _) => return false,
        (Some(i), true) => Some(i.saturating_sub(1)),
        (Some(i), false) => (i + 1 < sent.len()).then_some(i + 1),
    };
    tab.history_pos = next;
    let message = match next {
        Some(i) => sent.get(i).cloned().unwrap_or_default(),
        None => std::mem::take(&mut tab.stash),
    };
    tab.set_draft_message(&message);
    true
}

/// Hands queued messages back to the composer on Stop instead of losing them
/// (copied from Orbit mobile `android-egui/src/lib.rs` `stop_turn`).
fn restore_queued_to_draft(tab: &mut Tab, s: &AppState) {
    if !s.queued_prompts.is_empty() && tab.draft.trim().is_empty() && tab.images.is_empty() {
        let queued = s
            .queued_prompts
            .iter()
            .map(|q| q.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        tab.set_draft_message(&queued);
    }
}

pub(crate) fn stop_keys(ui: &Ui, tab: &mut Tab, s: &AppState, cmds: &mut Vec<Cmd>) {
    // Stopping works wherever the focus is (Esc also leaves a text field on its own).
    if s.turn_active && (take_key(ui, Key::Escape, plain) || take_key(ui, Key::X, alt)) {
        restore_queued_to_draft(tab, s);
        cmds.push(Cmd::Halt);
    }
}

/// Reads the composer's keys before the field sees them.
fn keys(ui: &Ui, tab: &mut Tab, s: &AppState, cmds: &mut Vec<Cmd>, submit: &mut bool) {
    let id = field_id(tab);
    stop_keys(ui, tab, s, cmds);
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

/// What the composer's surface looks like this frame.
pub struct Look {
    pub theme: ThemeMode,
    /// The blurred sky behind the glass.
    pub frost: Option<fx::Frost>,
    /// The sky's clock: it only runs while an agent works.
    pub clock: f64,
}

/// Mobile's `agent_short`.
fn agent_short(backend: BackendKind) -> &'static str {
    match backend {
        BackendKind::Agy => "agy",
        BackendKind::Claude => "Claude",
        BackendKind::Codex => "Codex",
        BackendKind::Kimi => "Kimi",
        BackendKind::Local => "Local",
    }
}

/// Draws the composer at the bottom of `area` and returns what the user asked for. `focus`
/// takes the keyboard.
#[allow(clippy::too_many_arguments)]
pub fn composer(ui: &mut Ui, layout: &Layout, tab: &mut Tab, s: &AppState, t: &Tokens, look: &Look, voice: &voice::View, focus: bool) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    let mut submit = false;
    if voice.dictation.is_none() {
        keys(ui, tab, s, &mut cmds, &mut submit);
    }

    let connected = matches!(s.connection, ConnectionState::Connected | ConnectionState::Demo);
    // Typing stays possible while a turn runs, even if the connection dropped.
    let field_enabled = connected || s.turn_active;

    let rect = layout.rect;
    let id = field_id(tab);
    let focused = field_enabled && ui.memory(|m| m.has_focus(id));
    // Mobile's `agent_line`.
    let line = alpha(t.fx.agent[1], 0.45);
    let env = Env { t: &t.fx, frost: look.frost, busy: s.turn_active, launching: s.launching(), fx: Fx::at(look.clock, Fx::mode(ui.ctx())) };
    fx::composer(ui.painter(), rect, &env, focused.then_some(line));

    if let Some(dictation) = &voice.dictation {
        let mut run = voice_panel::show(ui, t, id, rect.shrink(S2), CONTROL_H, dictation);
        if take_key(ui, Key::Escape, plain) {
            run = Some("/dictate cancel");
        } else if take_key(ui, Key::Enter, plain) && !dictation.finishing() {
            run = Some("/dictate send");
        }
        cmds.extend(run.map(|line| Cmd::Submit(line.to_owned())));
        disclaimer(ui, layout, t, id);
        return cmds;
    }

    let inner = tab.images.show(ui, t, rect.shrink(S2), S2, s.remote_peer.then_some(s.peer_url.as_str()));
    let send_rect = Rect::from_min_size(pos2(inner.right() - CONTROL_H, inner.bottom() - CONTROL_H), Vec2::splat(CONTROL_H));
    // While a turn runs a draft can be queued: Stop moves left to make room for Send.
    let queueing = layout.queueing;
    let stop_rect = if queueing { send_rect.translate(vec2(-(CONTROL_H + S2), 0.0)) } else { send_rect };
    let mut left = inner.left();
    if layout.attach {
        let middle = inner.bottom() - CONTROL_H / 2.0;
        let button = Rect::from_min_size(pos2(left, middle - KEY_H / 2.0), vec2(ATTACH_W, KEY_H));
        let attach = attach_button(ui, t, button, id, connected);
        super::remember_focus(ui.ctx(), tab.id, attach.id);
        if attach.clicked() {
            cmds.push(Cmd::Submit("/image".to_owned()));
        }
        left = button.right() + S2;
    }
    if speak::supported() {
        let middle = inner.bottom() - CONTROL_H / 2.0;
        let button = Rect::from_min_size(pos2(left, middle - KEY_H / 2.0), vec2(ATTACH_W, KEY_H));
        if voice.speaking {
            voice_panel::speaking_glow(ui, t, button);
        }
        let speaker = speaker_button(ui, t, button, id, voice);
        super::remember_focus(ui.ctx(), tab.id, speaker.id);
        if speaker.clicked() {
            cmds.push(Cmd::Submit(if voice.speaking && !voice.read_aloud { "/tts off" } else { "/tts" }.to_owned()));
        }
        left = button.right() + S2;
    }
    let text_rect = Rect::from_min_max(pos2(left, inner.top()), pos2(stop_rect.left() - S2, inner.bottom()));
    let mut field = input_surface(ui, t, look.theme, text_rect, focused.then_some(line));
    let can_dictate = connected && hear::supported();
    if s.turn_active && hear::supported() {
        // Send's place is taken by Stop.
        field.max.x -= MIC_W;
        let button = Rect::from_center_size(pos2(field.right() + MIC_W / 2.0 + FIELD_INSET / 2.0, inner.bottom() - CONTROL_H / 2.0), Vec2::splat(MIC_W));
        let mic = ui.interact(button, id.with("mic"), if can_dictate { Sense::click() } else { Sense::hover() });
        mic.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can_dictate, "Dictate a message"));
        paint_icon(ui.painter(), Icon::Mic, button.center(), 16.0, if mic.hovered() { t.text } else { t.muted });
        if mic.tip("Dictate a message (Alt+D)").clicked() {
            cmds.push(Cmd::Submit("/dictate".to_owned()));
        }
    }
    if voice.speaking && tab.draft.is_empty() {
        voice_panel::speaking_wave(ui, t, field);
    }
    let placeholder = if connected {
        let hint = format!("Message {}", agent_short(s.backend));
        if INPUT.galley(ui, &hint, t.muted).size().x > field.width() { "Message".to_owned() } else { hint }
    } else {
        "Connect to send a prompt…".to_owned()
    };
    if field_enabled {
        if text_field(ui, field, id, &mut tab.draft, &placeholder, t, focus) {
            tab.history_pos = None;
        }
    } else {
        // Mobile shows the hint in place of a disabled field's text.
        let hint = INPUT.galley_ellipsized(ui, &placeholder, t.muted, field.width());
        ui.painter().galley(pos2(field.left(), field.center().y - hint.size().y / 2.0), hint, t.muted);
    }

    // A command runs on its own: the images stay for the next message.
    let command = tab.draft.trim_start().starts_with(['/', '!']);
    let mut send = false;
    if s.turn_active {
        let button = send_button(ui, t, stop_rect, id.with("stop"), "Stop generation", Icon::Stop, true);
        if button.tip("Cancel current turn").clicked() {
            restore_queued_to_draft(tab, s);
            cmds.push(Cmd::Halt);
        }
        if queueing {
            let button = send_button(ui, t, send_rect, id.with("send"), "Queue message", Icon::Send, connected);
            send = button.tip("Send when the agent can take it").clicked();
        }
    } else if can_dictate && tab.draft.trim().is_empty() && tab.images.is_empty() {
        if send_button(ui, t, send_rect, id.with("mic"), "Dictate a message", Icon::Mic, true).tip("Dictate a message (Alt+D)").clicked() {
            cmds.push(Cmd::Submit("/dictate".to_owned()));
        }
    } else {
        let enabled = connected && (command || has_message(&tab.draft, &tab.images));
        let tip = match (connected, tab.images.ready()) {
            (false, _) => "Not connected",
            (true, false) => "Waiting for the images",
            (true, true) => "Send prompt (Enter)",
        };
        send = send_button(ui, t, send_rect, id.with("send"), "Send prompt", Icon::Send, enabled).tip(tip).clicked();
    }

    if (send || submit) && connected && (command || has_message(&tab.draft, &tab.images)) {
        let text = std::mem::take(&mut tab.draft);
        cmds.push(Cmd::Submit(if command { text } else { tab.images.attach_to(&text) }));
        tab.history_pos = None;
        tab.stash.clear();
        take_focus(ui, id);
    }

    disclaimer(ui, layout, t, id);
    cmds
}

/// Subtle AI accuracy reminder under the composer (1:1 from Orbit mobile `composer.rs`).
fn disclaimer(ui: &mut Ui, layout: &Layout, t: &Tokens, id: Id) {
    let rect = layout.rect;
    let disc = disclaimer_galley(ui, rect.width(), t.muted, layout.compact);
    if layout.compact {
        let notice = Rect::from_min_size(pos2(rect.left(), layout.disclaimer_top), vec2(rect.width(), disc.size().y));
        ui.interact(notice, id.with("accuracy"), Sense::hover()).tip(crate::ui::tos::AI_CHAT_DISCLAIMER);
    }
    ui.painter().galley(
        pos2(rect.center().x - disc.size().x / 2.0, layout.disclaimer_top),
        disc,
        t.muted,
    );
}

/// Naron's loudspeaker beside the image button: lit while replies are read aloud.
fn speaker_button(ui: &mut Ui, t: &Tokens, rect: Rect, id: Id, voice: &voice::View) -> egui::Response {
    let on = voice.read_aloud || voice.speaking;
    let label = if voice.speaking { "Stop reading aloud" } else if voice.read_aloud { "Replies are read aloud" } else { "Replies stay silent" };
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(id.with("speaker")));
    let tone = if on { t.fx.agent[1] } else { t.muted };
    let key = TuiKey::new("", KeyLook::Tone(tone)).icon(if on { Icon::Speaker } else { Icon::SpeakerOff }, ATTACH_ICON);
    let resp = key.show(&mut child, t);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    resp.tip(format!("{label} (Alt+R)"))
}

/// Mobile's "Attach images" pill.
fn attach_button(ui: &mut Ui, t: &Tokens, rect: Rect, id: Id, enabled: bool) -> egui::Response {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(id.with("attach")));
    let key = TuiKey::new("", KeyLook::Tone(t.muted)).icon(Icon::Image, ATTACH_ICON).enabled(enabled);
    let resp = key.show(&mut child, t);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Attach images"));
    resp.tip("Attach images (Alt+P), or paste or drop them")
}

/// The field: no frame of its own (the surface is behind it), one line centred, then growing
/// and finally scrolling. Returns whether the user edited it.
fn text_field(ui: &mut Ui, rect: Rect, id: Id, draft: &mut String, hint: &str, t: &Tokens, focus: bool) -> bool {
    let row = INPUT.galley(ui, " ", t.text).size().y;
    // One line is centred; more fill the field between mobile's paddings (the text's own 1 px
    // margin included).
    let pad = ((rect.height() - row).min(FIELD_PAD) / 2.0).max(1.0);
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
    super::remember_scroll(ui.ctx(), id, out.id);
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
fn input_surface(ui: &Ui, t: &Tokens, theme: ThemeMode, area: Rect, focus_line: Option<Color32>) -> Rect {
    let rgba = |r, g, b, a: f32| Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8);
    let surface = match theme {
        ThemeMode::Dark => rgba(150, 165, 255, 0.055),
        ThemeMode::BlackHole => rgba(255, 255, 255, 0.045),
        ThemeMode::Slate => rgba(153, 158, 171, 0.08),
        ThemeMode::Custom => alpha(t.text, 0.08),
        ThemeMode::Light => rgba(255, 255, 255, 0.62),
        ThemeMode::Laptop => t.fx.surface_raised,
        ThemeMode::LightColor => rgba(255, 255, 255, 0.56),
    };
    let r = if t.surface.composer_radius <= 8.0 {
        t.surface.ctrl_radius
    } else {
        t.surface.composer_radius - 6.0
    };
    fx::fill_rrect(ui.painter(), area, r, fx::Fill::Solid(surface));
    if let Some(line) = focus_line {
        let bw = if t.surface.paper_trim { t.surface.border_subtle } else { 1.0 };
        let col = if t.surface.paper_trim { t.fx.border_strong } else { line };
        ui.painter().rect_stroke(area, r, egui::Stroke::new(bw, col), egui::StrokeKind::Inside);
    } else if t.surface.paper_trim {
        ui.painter().rect_stroke(area, r, egui::Stroke::new(1.0, t.fx.border), egui::StrokeKind::Inside);
    }
    area.shrink2(vec2(FIELD_INSET, 1.0))
}

/// Mobile's `send_button` (`.btn-primary.btn-icon.btn-send`, or `.btn-danger…` for [`Icon::Stop`]):
/// a 44 px circle; pressed scales to .96 over 180 ms, hover brightens, disabled .42.
pub(super) fn send_button(ui: &mut Ui, t: &Tokens, rect: Rect, id: Id, label: &str, icon: Icon, enabled: bool) -> egui::Response {
    let stop = icon == Icon::Stop;
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hovered = enabled && resp.hovered();
    let s = fx::tween(ui.ctx(), id.with("scale"), if pressed { 0.96 } else { 1.0 }, 0.18, Ease::STANDARD);
    let h = fx::tween(ui.ctx(), id.with("hover"), if hovered { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
    let transform = TSTransform::new(rect.center().to_vec2() * (1.0 - s), s);
    let r = t.surface.pill_radius(rect.height());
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
            painter.rect_stroke(rect, r, egui::Stroke::new(t.surface.border_subtle, alpha(d, 0.4)), egui::StrokeKind::Inside);
            paint_icon(&painter, Icon::Stop, rect.center(), 16.0, d);
        } else {
            if enabled {
                let shadow = if let Some(tint) = t.surface.shadow_tint {
                    let [ox, oy] = t.surface.shadow_offset;
                    fx::BoxShadow::new(ox, oy, 10.0, 0.0, tint)
                } else {
                    fx::BoxShadow::new(0.0, 4.0, 16.0, 0.0, alpha(t.fx.agent[1], 0.35))
                };
                fx::box_shadows(&painter, rect, r, &[shadow]);
            }
            let bright = 1.0 + 0.12 * h;
            let (a, b) = (fx::filter_colour(t.fill[0], 1.0, bright), fx::filter_colour(t.fill[1], 1.0, bright));
            fx::fill_rrect(&painter, rect, r, fx::Fill::Linear(120.0, &[(0.0, a), (1.0, b)]));
            if enabled && t.surface.glass_strength > 0.05 {
                fx::inset_highlight(&painter, rect, r, 1.0, Color32::from_white_alpha(51));
            }
            paint_icon(&painter, icon, rect.center(), 18.0, t.on_fill);
        }
    });
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composer_grows_only_for_rows_that_wrap_at_the_current_width() {
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let mut state = AppState::new(String::new(), Default::default());
            state.connection = ConnectionState::Connected;
            let draft = "Follow up after the agent has finished the current task.";
            let draft_width = INPUT.galley(ui, draft, Color32::WHITE).size().x;
            let images = Attachments::default();
            let layout = |ui: &Ui, area, draft: &str, state: &AppState| layout(ui, area, draft, &images, state);
            let keys = 1.0 + f32::from(u8::from(speak::supported()));
            let area = Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(draft_width + keys * (ATTACH_W + S2) + 4.0 + 2.0 * (S2 + FIELD_INSET) + 1.5 * (CONTROL_H + S2), 480.0),
            );
            let idle = layout(ui, area, draft, &state);
            assert!(!idle.queueing);
            assert_eq!(idle.rect.height(), CONTROL_H + 2.0 * S2);
            state.turn_active = true;
            let busy = layout(ui, area, draft, &state);
            assert!(busy.queueing);
            assert_eq!(busy.rect, layout(ui, area, "first\nsecond", &state).rect);
            assert!(busy.rect.height() > idle.rect.height());
            let empty = layout(ui, area, "", &state);
            assert_eq!(empty.rect.height(), CONTROL_H + 2.0 * S2);
            assert!(!empty.queueing);
            assert_eq!(
                layout(ui, area, "first\n", &state).rect,
                layout(ui, area, "first\nsecond", &state).rect,
            );
            assert_eq!(
                layout(ui, area, &"line\n".repeat(MAX_ROWS - 1), &state).rect,
                layout(ui, area, &"line\n".repeat(MAX_ROWS + 4), &state).rect,
            );
        });
        output.textures_delta.clear();
    }
}
