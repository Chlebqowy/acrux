//! The composer while the microphone is open, copied from Naron's
//! `android-egui/src/voice/panel.rs`. It keeps the composer's own place and height, so nothing on
//! screen moves: the voice as glowing silk (`wave.rs`), the words as they are recognised, the
//! language, and Cancel, Insert and Send.

use std::sync::Arc;

use egui::{Color32, Galley, Id, Rect, Sense, Ui, Vec2, pos2, vec2};

use super::Dictation;
use super::wave::{self, Look, Wave};
use crate::ui::composer::send_button;
use crate::ui::fx::{self, Ease, Fx};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::style::{Tokens, alpha};
use crate::ui::tip::Tip;
use crate::ui::typography::{CONTROL, INPUT};

const GAP: f32 = 8.0;
const LANGUAGE: Vec2 = vec2(42.0, 28.0);
/// Seconds of the entrance: the voice opens from the middle to the edges.
const OPEN: f32 = 0.35;

/// The last words of `text` that fit `size`.
fn tail(ui: &Ui, text: &str, colour: Color32, size: Vec2) -> Arc<Galley> {
    let start = text.char_indices().rev().nth(400).map_or(0, |(i, _)| i);
    let mut shown = &text[start..];
    let mut cut = start > 0;
    loop {
        let line = if cut { format!("…{}", shown.trim_start()) } else { shown.to_owned() };
        let galley = ui.fonts_mut(|f| f.layout_job(INPUT.job(&line, colour, size.x)));
        match shown.trim_start().split_once(' ') {
            Some((_, rest)) if galley.size().y > size.y => (shown, cut) = (rest, true),
            _ => return galley,
        }
    }
}

/// Paints the panel into the composer's `content`; `control` is the height of its buttons.
/// Returns the command to run.
pub fn show(ui: &mut Ui, t: &Tokens, id: Id, content: Rect, control: f32, d: &Dictation) -> Option<&'static str> {
    let fxc = Fx::of(ui.ctx());
    let parked = !fxc.full();
    let open = if parked { 1.0 } else { Ease::STANDARD.y((((fxc.time - d.since) as f32) / OPEN).clamp(0.0, 1.0)) };
    let row = Rect::from_min_max(pos2(content.left(), content.bottom() - control), content.max);
    let tall = content.height() >= control + 24.0;

    let square = |x: f32| Rect::from_min_size(pos2(x, row.top()), Vec2::splat(control));
    let (cancel, send) = (square(row.left()), square(row.right() - control));
    let keep = square(send.left() - GAP - control);
    let language = Rect::from_min_size(pos2(cancel.right() + GAP, row.center().y - LANGUAGE.y / 2.0), LANGUAGE);
    let middle = Rect::from_min_max(pos2(language.right() + GAP, content.top()), pos2(keep.left() - GAP, content.bottom()));
    // Tall: the words above, the voice below them. One row: the words over a dimmer voice.
    let centre = pos2(middle.center().x, if tall { row.center().y } else { middle.center().y });
    let spoken = !d.heard.trim().is_empty();
    // Between the buttons, which cover it in some themes.
    let opened = Rect::from_min_max(
        pos2(centre.x + (middle.left() - centre.x) * open, content.top()),
        pos2(centre.x + (middle.right() - centre.x) * open, content.bottom()),
    );
    let look = Look {
        colours: t.fx.agent,
        light: t.fx.fx.light,
        strength: open * if d.finishing() { 0.35 } else if tall { 1.0 } else if spoken { 0.4 } else { 0.5 },
        drift: if parked { 0.0 } else { fxc.time },
    };
    let voice = if tall { Rect::from_min_max(pos2(opened.left(), row.top() - GAP), opened.max) } else { opened };
    wave::paint(ui.painter(), voice, pos2(centre.x, voice.center().y), &d.wave, fxc.time, &look);

    let words = if tall { Rect::from_min_max(content.min, pos2(content.right(), row.top() - 2.0)) } else { middle };
    let (text, colour) = match (d.finishing(), d.heard.trim()) {
        (_, heard) if !heard.is_empty() => (heard, t.text),
        (true, _) => ("One moment…", t.text2),
        _ if !d.notice.is_empty() => (d.notice.as_str(), t.text2),
        _ if d.ready => ("Listening…", t.text2),
        _ => ("Opening the microphone…", t.text2),
    };
    let galley = tail(ui, text, colour, words.size());
    let at = words.center() - galley.size() / 2.0;
    ui.painter().with_clip_rect(words.intersect(ui.clip_rect())).galley(at, galley, colour);
    let live = ui.interact(words, id.with("words"), Sense::hover());
    live.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));

    let mut run = None;
    let quiet = |ui: &mut Ui, rect: Rect, icon: Icon, label: &str, key: &str| {
        let resp = ui.interact(rect, id.with(key), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        surface(ui, t, rect, resp.hovered());
        paint_icon(ui.painter(), icon, rect.center(), 18.0, if resp.hovered() { t.text } else { t.text2 });
        resp.tip(label).clicked()
    };
    if quiet(ui, cancel, Icon::Close, "Cancel (Esc)", "cancel") {
        run = Some("/dictate cancel");
    }
    if quiet(ui, keep, Icon::Check, "Put the text in the message (Alt+D)", "keep") && !d.finishing() {
        run = Some("/dictate");
    }
    let resp = ui.interact(language, id.with("language"), Sense::click());
    let name = format!("Language: {}", d.language.1);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    surface(ui, t, language, resp.hovered());
    let code = CONTROL.galley(ui, &d.language.0, t.text2);
    ui.painter().galley(language.center() - code.size() / 2.0, code, t.text2);
    if resp.tip(name).clicked() {
        run = Some("/speech");
    }
    if send_button(ui, t, send, id.with("send"), "Send what you said", Icon::Send, !d.finishing()).tip("Send (Enter)").clicked() {
        run = Some("/dictate send");
    }
    if parked { ui.ctx().request_repaint_after(std::time::Duration::from_millis(66)) } else { fxc.animate(ui.ctx()) }
    run
}

fn surface(ui: &Ui, t: &Tokens, rect: Rect, hovered: bool) {
    let colour = if hovered { t.fx.surface_hover } else { t.fx.surface };
    fx::fill_rrect(ui.painter(), rect, t.surface.pill_radius(rect.height()), fx::Fill::Solid(colour));
}

/// Beats behind the loudspeaker button while a reply is read.
pub fn speaking_glow(ui: &Ui, t: &Tokens, button: Rect) {
    let fxc = Fx::of(ui.ctx());
    let beat = if fxc.full() { 0.5 + 0.5 * (fxc.time * 5.0).sin() as f32 } else { 0.4 };
    let glow = fx::BoxShadow::new(0.0, 0.0, 6.0 + 8.0 * beat, 0.0, alpha(t.fx.agent[1], 0.3 + 0.4 * beat));
    fx::box_shadows(ui.painter(), button, t.surface.pill_radius(button.height()), &[glow]);
    fxc.animate(ui.ctx());
}

/// A reply being read: the wave runs quietly behind the empty field.
pub fn speaking_wave(ui: &Ui, t: &Tokens, field: Rect) {
    let fxc = Fx::of(ui.ctx());
    if !fxc.full() {
        return;
    }
    let look = Look { colours: t.fx.agent, light: t.fx.fx.light, strength: 0.4, drift: fxc.time };
    wave::paint(ui.painter(), field, field.center(), &Wave::speaking(fxc.time), fxc.time, &look);
    fxc.animate(ui.ctx());
}
