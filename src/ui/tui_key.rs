//! Orbit mobile's toolbar key (`android-egui/src/terminal.rs` `TuiKey`, copied), shared by the
//! Files, Editor, Terminal and app tabs.

use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::fx::{self, BoxShadow, Ease};
use super::icons::{Icon, paint_icon};
use super::paint::{Gradient, fade, gradient_rect, mix};
use super::style::Tokens;
use super::typography::CONTROL;

/// `.tui-key` height.
pub(crate) const KEY_H: f32 = 30.0;

/// `.tui-key`'s two looks: the agent gradient, or glass tinted with a tone.
#[derive(Debug, Clone, Copy)]
pub(crate) enum KeyLook {
    Agent,
    Tone(Color32),
}

/// One `.tui-key`: a pill with a 12 pt label and an optional icon.
pub(crate) struct TuiKey<'a> {
    label: &'a str,
    look: KeyLook,
    icon: Option<(Icon, f32)>,
    enabled: bool,
    clickable: bool,
    max_width: f32,
}

impl<'a> TuiKey<'a> {
    pub(crate) fn new(label: &'a str, look: KeyLook) -> Self {
        Self { label, look, icon: None, enabled: true, clickable: true, max_width: f32::INFINITY }
    }

    pub(crate) fn icon(mut self, icon: Icon, size: f32) -> Self {
        self.icon = Some((icon, size));
        self
    }

    pub(crate) fn enabled(mut self, yes: bool) -> Self {
        self.enabled = yes;
        self
    }

    pub(crate) fn static_label(mut self) -> Self {
        self.clickable = false;
        self
    }

    /// Ellipsizes the label beyond this width.
    pub(crate) fn max_width(mut self, w: f32) -> Self {
        self.max_width = w;
        self
    }

    fn lead(&self) -> f32 {
        match self.icon {
            Some((_, s)) if !self.label.is_empty() => s + 4.0,
            Some((_, s)) => s,
            None => 0.0,
        }
    }

    pub(crate) fn width(&self, ui: &Ui) -> f32 {
        let g = CONTROL.galley(ui, self.label, Color32::WHITE);
        (24.0 + self.lead() + g.size().x).min(self.max_width).max(KEY_H).ceil()
    }

    pub(crate) fn show(self, ui: &mut Ui, t: &Tokens) -> Response {
        let w = self.width(ui);
        let sense = if self.enabled && self.clickable { Sense::click() } else { Sense::hover() };
        let (rect, resp) = ui.allocate_exact_size(vec2(w, KEY_H), sense);
        let role = if self.clickable { egui::Role::Button } else { egui::Role::Label };
        resp.widget_info(|| egui::WidgetInfo::labeled(role, self.enabled, self.label));
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let interactive = self.enabled && self.clickable;
        if resp.hovered() && interactive {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let ctx = ui.ctx().clone();
        let hover = fx::tween(&ctx, resp.id.with("hover"), if interactive && resp.hovered() { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
        let pressed = interactive && resp.is_pointer_button_down_on();
        let press = fx::tween(&ctx, resp.id.with("press"), if pressed { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
        // `:active { transform: scale(0.96) }`
        let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.04 * press));
        let radius = t.surface.pill_radius(r.height());
        let o = if self.enabled { 1.0 } else { 0.42 };
        let p = ui.painter();
        let fg = match self.look {
            KeyLook::Agent => {
                if self.enabled {
                    fx::box_shadows(p, r, radius, &[BoxShadow::new(0.0, 4.0, 14.0, 0.0, fade(t.fx.agent[1], 0.30))]);
                }
                let scale = 1.0 + 0.12 * hover;
                let brighten = |c: Color32| {
                    let f = |v: u8| ((v as f32 * scale).round() as u32).min(255) as u8;
                    Color32::from_rgba_unmultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
                };
                let fill = Gradient::even(120.0, &[brighten(t.fill[0]), brighten(t.fill[1])]).gamma_multiply(o);
                gradient_rect(p, r, radius, &fill);
                if self.enabled {
                    let (pr, pc) = fx::padding_box(r, radius, 1.0);
                    fx::inset_highlight(p, pr, pc, 1.0, Color32::from_white_alpha(51));
                }
                t.on_fill
            }
            KeyLook::Tone(tone) => {
                let glass = Gradient::even(150.0, &t.fx.glass_grad).gamma_multiply(o);
                gradient_rect(p, r, radius, &glass);
                let tint = Gradient::new(
                    135.0,
                    &[
                        (0.0, fade(tone, (0.16 + 0.10 * hover) * o)),
                        (1.0, fade(tone, (0.12 + 0.08 * hover) * o)),
                    ],
                );
                gradient_rect(p, r, radius, &tint);
                p.rect_stroke(
                    r,
                    radius,
                    Stroke::new(1.0, mix(tone, 0.34, t.fx.border).gamma_multiply(o)),
                    StrokeKind::Inside,
                );
                mix(tone, 0.70, t.text)
            }
        };
        let fg = fg.gamma_multiply(o);
        let max_text = (w - 24.0 - self.lead()).max(8.0);
        let g = CONTROL.galley_ellipsized(ui, self.label, fg, max_text);
        let content = self.lead() + g.size().x;
        let mut x = r.center().x - content / 2.0;
        if let Some((icon, size)) = self.icon {
            paint_icon(p, icon, pos2(x + size / 2.0, r.center().y), size, fg);
            x += size + 4.0;
        }
        if !self.label.is_empty() {
            p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, fg);
        }
        resp
    }
}
