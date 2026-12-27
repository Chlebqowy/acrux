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
const RADIUS_PILL: f32 = 999.0;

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

/// Mobile's segmented pill (`Vis | Diff | Hex`): returns the newly picked segment.
pub(crate) fn segmented(ui: &mut Ui, t: &Tokens, labels: &[&str], active: usize) -> Option<usize> {
    // Placeholder: the label takes its colour when it is drawn, white or not.
    let galleys: Vec<_> = labels.iter().map(|label| CONTROL.galley(ui, label, Color32::PLACEHOLDER)).collect();
    let btn_w = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max).ceil() + 14.0;
    let n = labels.len() as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(2.0 + 6.0 + n * btn_w + (n - 1.0) * 2.0, KEY_H), Sense::hover());
    let p = ui.painter().clone();
    let track = Gradient::new(120.0, &[(0.0, t.raised), (1.0, mix(t.ramp[1], 0.10, t.bg))]);
    gradient_rect(&p, rect, RADIUS_PILL, &track);
    p.rect_stroke(rect, RADIUS_PILL, Stroke::new(1.0, t.border), StrokeKind::Inside);

    let mut picked = None;
    for (i, (label, g)) in labels.iter().zip(galleys).enumerate() {
        let b = Rect::from_min_size(pos2(rect.left() + 4.0 + i as f32 * (btn_w + 2.0), rect.top() + 4.0), vec2(btn_w, KEY_H - 8.0));
        let selected = active == i;
        let resp = ui.interact(b, ui.scope_id().with(("ed-seg", label)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, *label));
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let fg = if selected {
            fx::box_shadows(&p, b, RADIUS_PILL, &[BoxShadow::new(0.0, 2.0, 10.0, 0.0, fade(t.ramp[1], 0.35))]);
            gradient_rect(&p, b, RADIUS_PILL, &t.fill_grad());
            t.on_fill
        } else {
            let h = fx::tween(ui.ctx(), resp.id.with("h"), if resp.hovered() { 1.0 } else { 0.0 }, 0.16, Ease::STANDARD);
            mix(t.text, h, t.muted)
        };
        p.galley(b.center() - g.size() / 2.0, g, fg);
        if resp.clicked() && !selected {
            picked = Some(i);
        }
    }
    picked
}

/// Mobile's `.tui-toolbar`: one row of keys that scrolls sideways when it doesn't fit.
pub(crate) fn toolbar(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), KEY_H), Sense::hover());
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    row.set_clip_rect(rect.intersect(ui.clip_rect()));
    row.style_mut().always_scroll_the_only_direction = true;
    egui::ScrollArea::horizontal()
        .id_salt(egui::Id::unique(id))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut row, |ui| {
            ui.set_min_height(KEY_H);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                add(ui);
            });
        });
}
