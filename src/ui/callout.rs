//! Mobile's "unavailable" callout (Orbit's `empty_chat` setup card): an icon, a title, a line
//! of text, an optional selectable command, and a row of buttons, on the floating callout
//! surface. The home screen's "needs setup" card and the app tab's states use it.

use egui::{Align, Color32, Layout, Rect, Sense, Stroke, StrokeKind, Ui, vec2};

use crate::ui::fx::{self, Env, Floating, Fx};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::fade;
use crate::ui::style::{R_SM, Tokens};
use crate::ui::typography::{CODE_LINE, TEXT, TITLE};
use crate::ui::widgets;

const GAP: f32 = 8.0;

/// What the card says.
pub struct Callout<'a> {
    pub icon: Icon,
    /// The icon's colour (the border is tinted by it too).
    pub tone: Color32,
    pub title: &'a str,
    pub body: &'a str,
    /// A command line shown in code type, selectable (copy-on-select).
    pub code: Option<&'a str>,
    /// Buttons, left to right: icon and label. The first one is the main one.
    pub buttons: &'a [(Icon, &'a str)],
}

/// Draws the card at the cursor; returns the index of a clicked button.
pub fn show(ui: &mut Ui, card: &Callout<'_>, t: &Tokens, clock: Fx) -> Option<usize> {
    let width = (ui.available_width() - 32.0).clamp(160.0, 360.0);
    let env = Env { t: &t.fx, frost: None, busy: false, launching: false, fx: clock };
    let mut clicked = None;
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::LEFT), |ui| {
        // The surface goes under the content, whose height is only known afterwards.
        let slot = ui.painter().add(egui::Shape::Noop);
        let height_id = ui.scope_id().with("callout-height");
        let known: f32 = ui.data(|d| d.get_temp(height_id)).unwrap_or(0.0);
        if known > 0.0 {
            let rect = Rect::from_min_size(ui.cursor().min, vec2(width, known));
            fx::floating(ui.painter(), rect, Floating::UnavailableCallout, &env);
        }
        let inner = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.set_width((width - 32.0).max(80.0));
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            ui.horizontal(|ui| {
                let (icon, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                ui.painter().rect_filled(icon, R_SM, fade(card.tone, 0.16));
                paint_icon(ui.painter(), card.icon, icon.center(), 15.0, card.tone);
                ui.add(egui::Label::new(TITLE.rich(card.title).color(t.text)).wrap());
            });
            ui.add(egui::Label::new(TEXT.rich(card.body).color(t.text2)).wrap());
            if let Some(code) = card.code {
                // Selectable, so copy-on-select takes it to the terminal.
                ui.add(egui::Label::new(CODE_LINE.rich(code).color(t.text)).wrap().selectable(true));
            }
            if !card.buttons.is_empty() {
                ui.horizontal(|ui| {
                    for (at, &(icon, label)) in card.buttons.iter().enumerate() {
                        let size = vec2(widgets::button_width(ui, Some(14.0), label), 30.0);
                        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                        let kind = if at == 0 { widgets::Btn::Secondary } else { widgets::Btn::Ghost };
                        let icon = Some((icon, 14.0));
                        if widgets::button(ui, rect, kind, t.surface.ctrl_radius, icon, label, true, t).clicked() {
                            clicked = Some(at);
                        }
                    }
                });
            }
        });
        let rect = inner.response.rect;
        if (rect.height() - known).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(height_id, rect.height()));
            ui.ctx().request_discard("callout height");
        }
        if known <= 0.0 {
            let border = Stroke::new(1.0, fx::color_mix(card.tone, 0.36, t.border));
            let corner = egui::CornerRadius::same(t.surface.card_radius as u8);
            let surface = egui::epaint::RectShape::new(rect, corner, t.fx.glass, border, StrokeKind::Inside);
            ui.painter().set(slot, egui::Shape::Rect(surface));
        }
    });
    clicked
}
