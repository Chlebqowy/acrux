//! Painted controls shared by Acrux's panels, copied from Orbit's egui drawer
//! (`agy-pocket/android-egui/src/drawer.rs`, "Controls") and adapted to Acrux's [`Tokens`] and to
//! the desktop: every control has a hover state, a tooltip and a visible keyboard focus.
//!
//! Each takes the rect it fills: panels lay themselves out with explicit rects like Orbit does.

use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::icons::{Icon, paint_icon};
use super::paint::{Gradient, fade, galley, gradient_rect, one_line, text_left};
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
    text_size: f32,
    enabled: bool,
    t: &Tokens,
) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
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
    };
    icon_label(ui, rect, icon, label, text_size, 6.0, fg.gamma_multiply(o));
    r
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
pub fn button_width(ui: &Ui, icon: Option<f32>, label: &str, text_size: f32) -> f32 {
    12.0 + icon.map_or(0.0, |s| s + 6.0) + galley(ui, label, text_size, Color32::WHITE).size().x + 12.0
}

/// Icon + label centred in `rect` (clipped to it).
pub fn icon_label(ui: &Ui, rect: Rect, icon: Option<(Icon, f32)>, label: &str, size: f32, gap: f32, fg: Color32) {
    let icon_w = icon.map_or(0.0, |(_, s)| s + if label.is_empty() { 0.0 } else { gap });
    let g = one_line(ui, label, size, fg, (rect.width() - 8.0 - icon_w).max(1.0));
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
    let g = galley(ui, &text.to_uppercase(), super::style::T_SMALL - 0.5, colour);
    text_left(ui.painter(), g, x, cy, colour);
}

/// The side of a docked panel that faces the body (where its ramp edge goes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

/// A docked panel's glass over the sky: a close-hue vertical sweep and a 1 px ramp edge on the
/// side facing the body (`strength` = the edge's top opacity; the sidebar's rail uses less).
pub fn glass_panel(ui: &Ui, rect: Rect, t: &Tokens, edge: Edge, strength: f32) {
    let p = ui.painter();
    gradient_rect(p, rect, 0.0, &Gradient::even(170.0, &[t.glass_side, t.glass_alt]));
    let x = match edge {
        Edge::Left => rect.left(),
        Edge::Right => rect.right() - 1.0,
    };
    let line = Rect::from_min_max(pos2(x, rect.top()), pos2(x + 1.0, rect.bottom()));
    gradient_rect(p, line, 0.0, &Gradient::even(180.0, &[fade(t.ramp[0], strength), fade(t.ramp[2], strength * 0.6), t.border]));
}

/// A thin horizontal rule across `x` at `y`.
pub fn hairline(ui: &Ui, x: std::ops::RangeInclusive<f32>, y: f32, t: &Tokens) {
    ui.painter().hline(x, y.round() + 0.5, Stroke::new(1.0, t.border));
}

/// A pill-shaped tag with soft agent tint (`tag_grad`) and `ink` text, centred on `cy`, right
/// edge at `right`. Returns its rect.
pub fn tag(ui: &Ui, right: f32, cy: f32, text: &str, grad: &Gradient, ink: Color32) -> Rect {
    let g = galley(ui, text, 10.5, ink);
    let size = vec2(g.size().x + 12.0, g.size().y + 2.0);
    let rect = Rect::from_min_size(pos2(right - size.x, cy - size.y / 2.0), size);
    gradient_rect(ui.painter(), rect, size.y / 2.0, grad);
    text_left(ui.painter(), g, rect.left() + 6.0, cy, ink);
    rect
}
