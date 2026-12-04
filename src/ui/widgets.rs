//! Painted controls shared by Acrux's panels, copied from Orbit's egui drawer
//! (`agy-pocket/android-egui/src/drawer.rs`, "Controls") and adapted to Acrux's [`Tokens`] and to
//! the desktop: every control has a hover state, a tooltip and a visible keyboard focus.
//!
//! Each takes the rect it fills: panels lay themselves out with explicit rects like Orbit does.

use super::typography::{CODE_LINE, CONTROL, LABEL, META, TAG, TEXT_BOLD};
use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::fx::{self, Env, Floating, Fx};
use super::icons::{Icon, paint_icon};
use super::paint::{Gradient, galley, gradient_rect, one_line, text_left};
use super::style::Tokens;

/// Corner radius of small controls (Orbit: 8).
pub const R_CTRL: f32 = 8.0;
/// Opacity of disabled controls.
pub const DISABLED: f32 = 0.42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    /// Agent-tinted sweep with a border; hover brighter.
    Secondary,
    /// Transparent; hover raised.
    Ghost,
    /// The ramp fill with `on_fill` text (one per view).
    Primary,
    /// Removes something: danger tint, border and text.
    Danger,
}

/// A click target with its accessibility label (`selected` for radio-like buttons).
pub fn interact(
    ui: &Ui,
    rect: Rect,
    salt: impl egui::AsIdSalt,
    label: &str,
    enabled: bool,
    selected: Option<bool>,
) -> Response {
    let id = ui.scope_id().with(("acrux-ctrl", salt));
    let r = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let label = label.to_owned();
    r.widget_info(move || match selected {
        Some(s) => egui::WidgetInfo::selected(egui::Role::Button, enabled, s, &label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label),
    });
    r
}

/// Keyboard focus ring around `rect` (drawn when the control or row is the keyboard target).
pub fn focus_ring(ui: &Ui, rect: Rect, radius: f32, t: &Tokens) {
    ui.painter().rect_stroke(rect.expand(1.5), radius + 1.5, Stroke::new(1.5, t.accent_strong), StrokeKind::Outside);
}

/// A ghost icon button: hover raised, `text2` until hovered.
pub fn icon_button(ui: &Ui, rect: Rect, label: &str, icon: Icon, size: f32, enabled: bool, t: &Tokens) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
    let o = if enabled { 1.0 } else { DISABLED };
    let fg = if r.hovered() && enabled {
        ui.painter().rect_filled(rect, R_CTRL, t.hover);
        t.text
    } else {
        t.text2
    };
    paint_icon(ui.painter(), icon, rect.center(), size, fg.gamma_multiply(o));
    r.on_hover_text(label)
}

/// A labelled button of `kind` with an optional icon, content centred; pressed shrinks to 96 %.
#[allow(clippy::too_many_arguments)]
pub fn button(
    ui: &Ui,
    rect: Rect,
    kind: Btn,
    radius: f32,
    icon: Option<(Icon, f32)>,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
    paint_button(ui, &r, rect, kind, radius, icon, label, enabled, t);
    r
}

/// The look of a [`button`] over a response the caller made (flowing layouts allocate theirs).
#[allow(clippy::too_many_arguments)]
pub fn paint_button(
    ui: &Ui,
    r: &Response,
    rect: Rect,
    kind: Btn,
    radius: f32,
    icon: Option<(Icon, f32)>,
    label: &str,
    enabled: bool,
    t: &Tokens,
) {
    let o = if enabled { 1.0 } else { DISABLED };
    let hovered = r.hovered() && enabled;
    let pressed = r.is_pointer_button_down_on() && enabled && kind != Btn::Ghost;
    let s = ui.ctx().animate_value_with_time(r.id.with("press"), if pressed { 0.96 } else { 1.0 }, 0.12);
    let rect = Rect::from_center_size(rect.center(), rect.size() * s);
    let p = ui.painter();
    let fg = match kind {
        Btn::Secondary => {
            secondary_fill(p, rect, radius, hovered, o, t);
            t.text
        }
        Btn::Ghost => {
            if hovered {
                p.rect_filled(rect, radius, t.hover);
                t.text
            } else {
                t.text2
            }
        }
        Btn::Primary => {
            let g = if hovered { Gradient::even(120.0, &[t.fill[1], t.fill[0]]) } else { t.fill_grad() };
            gradient_rect(p, rect, radius, &g.gamma_multiply(o));
            t.on_fill
        }
        Btn::Danger => {
            let tint = t.danger.gamma_multiply(if hovered { 0.26 } else { 0.16 });
            p.rect(rect, radius, tint.gamma_multiply(o), Stroke::new(1.0, t.danger.gamma_multiply(0.4 * o)), StrokeKind::Inside);
            t.danger
        }
    };
    icon_label(ui, rect, icon, label, 6.0, fg.gamma_multiply(o));
}

/// The secondary control surface: raised glass swept towards the ramp, with a border
/// (`hot` = hovered or open: brighter, stronger border). `o` is the opacity.
pub fn secondary_fill(p: &egui::Painter, rect: Rect, radius: f32, hot: bool, o: f32, t: &Tokens) {
    let (a, b, border) = if hot {
        (t.hover, super::paint::mix(t.ramp[1], 0.16, t.raised), t.border_strong)
    } else {
        (t.raised, super::paint::mix(t.ramp[1], 0.08, t.raised), t.border)
    };
    gradient_rect(p, rect, radius, &Gradient::even(120.0, &[a, b]).gamma_multiply(o));
    p.rect_stroke(rect, radius, Stroke::new(1.0, border.gamma_multiply(o)), StrokeKind::Inside);
}

/// Width a [`button`] needs for `label` (padding 12 each side).
pub fn button_width(ui: &Ui, icon: Option<f32>, label: &str) -> f32 {
    12.0 + icon.map_or(0.0, |s| s + 6.0) + galley(ui, label, CONTROL, Color32::WHITE).size().x + 12.0
}

/// Icon + label ([`CONTROL`]) centred in `rect` (clipped to it).
pub fn icon_label(ui: &Ui, rect: Rect, icon: Option<(Icon, f32)>, label: &str, gap: f32, fg: Color32) {
    let icon_w = icon.map_or(0.0, |(_, s)| s + if label.is_empty() { 0.0 } else { gap });
    let g = one_line(ui, label, CONTROL, fg, (rect.width() - 8.0 - icon_w).max(1.0));
    let total = icon_w + if label.is_empty() { 0.0 } else { g.size().x };
    let x = rect.center().x - total / 2.0;
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if let Some((icon, s)) = icon {
        paint_icon(&p, icon, pos2(x + s / 2.0, rect.center().y), s, fg);
    }
    if !label.is_empty() {
        text_left(&p, g, x + icon_w, rect.center().y, fg);
    }
}

/// Section heading: small caps-style muted label with an optional icon and count; the ramp
/// colours it while the section has keyboard focus.
pub fn section_label(ui: &Ui, left: f32, cy: f32, icon: Option<Icon>, text: &str, focused: bool, t: &Tokens) {
    let colour = if focused { t.accent_strong } else { t.muted };
    let mut x = left;
    if let Some(icon) = icon {
        paint_icon(ui.painter(), icon, pos2(x + 6.0, cy), 12.0, colour);
        x += 12.0 + 6.0;
    }
    let g = LABEL.galley(ui, &text.to_uppercase(), colour);
    text_left(ui.painter(), g, x, cy, colour);
}

/// A thin horizontal rule across `x` at `y`.
pub fn hairline(ui: &Ui, x: std::ops::RangeInclusive<f32>, y: f32, t: &Tokens) {
    ui.painter().hline(x, y.round() + 0.5, Stroke::new(1.0, t.border));
}

/// A pill-shaped tag with soft agent tint (`tag_grad`) and `ink` text, centred on `cy`, right
/// edge at `right`. Returns its rect.
pub fn tag(ui: &Ui, right: f32, cy: f32, text: &str, grad: &Gradient, ink: Color32) -> Rect {
    let g = galley(ui, text, TAG, ink);
    let size = vec2(g.size().x + 12.0, g.size().y + 2.0);
    let rect = Rect::from_min_size(pos2(right - size.x, cy - size.y / 2.0), size);
    gradient_rect(ui.painter(), rect, size.y / 2.0, grad);
    text_left(ui.painter(), g, rect.left() + 6.0, cy, ink);
    rect
}

/// Widest a [`key_card`] gets.
pub const KEY_CARD_W: f32 = 330.0;

/// A key guide: a titled card of (keys, what they do), shown while a keyboard mode is on. As
/// wide as its content (at most [`KEY_CARD_W`], the descriptions wrap), on mobile's popover
/// surface with its drifting menu blobs.
pub fn key_card(ui: &mut Ui, title: &str, rows: &[(&str, &str)], t: &Tokens) {
    const PAD: f32 = 12.0;
    const COL_GAP: f32 = 12.0;
    const ROW_GAP: f32 = 4.0;
    let keys: Vec<_> = rows.iter().map(|(key, _)| CODE_LINE.galley(ui, key, t.accent_strong)).collect();
    let key_w = keys.iter().fold(0.0f32, |w, g| w.max(g.size().x));
    let what_max = (KEY_CARD_W - 2.0 * PAD - key_w - COL_GAP).max(80.0);
    let whats: Vec<_> = rows.iter().map(|(_, what)| META.galley_wrapped(ui, what, t.text2, what_max)).collect();
    let title = TEXT_BOLD.galley_wrapped(ui, title, t.accent, KEY_CARD_W - 2.0 * PAD);
    let what_w = whats.iter().fold(0.0f32, |w, g| w.max(g.size().x));
    let heights: Vec<f32> = keys.iter().zip(&whats).map(|(k, w)| k.size().y.max(w.size().y)).collect();
    let width = (key_w + COL_GAP + what_w).max(title.size().x).ceil() + 2.0 * PAD;
    let rows_h: f32 = heights.iter().map(|h| h + ROW_GAP).sum();
    let height = (2.0 * PAD + title.size().y + 4.0 + rows_h).ceil();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let env = Env { t: &t.fx, frost: None, busy: false, launching: false, fx: Fx::of(ui.ctx()) };
    let p = ui.painter();
    fx::floating(p, rect, Floating::WorkspacePopover, &env);
    let left = rect.left() + PAD;
    let title_h = title.size().y;
    p.galley(pos2(left, rect.top() + PAD), title, t.accent);
    let mut y = rect.top() + PAD + title_h + 4.0 + ROW_GAP;
    for ((key, what), h) in keys.into_iter().zip(whats).zip(heights) {
        p.galley(pos2(left, y), key, t.accent_strong);
        p.galley(pos2(left + key_w + COL_GAP, y), what, t.text2);
        y += h + ROW_GAP;
    }
}
