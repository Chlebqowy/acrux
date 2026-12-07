//! Hover messages: egui's tooltip behaviour on the same glass and blob surface as popovers.
//!
//! Use [`Tip::tip`] instead of egui's `on_hover_text`, whose plain box doesn't match the other
//! floating surfaces (`clippy.toml` disallows it).

use egui::{Frame, Response, Tooltip};

use super::fx::{self, Floating, Motion};
use super::menus::toast;
use super::style::Current;
use super::typography::TEXT;

/// Hover messages on any control.
pub trait Tip: Sized {
    /// Shows `text` while the (enabled) control is hovered.
    fn tip(self, text: impl Into<String>) -> Self;
    /// Shows `text` while the disabled control is hovered.
    fn disabled_tip(self, text: impl Into<String>) -> Self;
}

impl Tip for Response {
    fn tip(self, text: impl Into<String>) -> Self {
        let text = text.into();
        describe(&self, &text);
        show(Tooltip::for_enabled(&self), &text);
        self
    }

    fn disabled_tip(self, text: impl Into<String>) -> Self {
        // Acrux's disabled custom buttons keep a hover-only response on an enabled UI.
        let tooltip = if self.enabled() {
            Tooltip::for_enabled(&self)
        } else {
            Tooltip::for_disabled(&self)
        };
        show(tooltip, &text.into());
        self
    }
}

fn show(mut tooltip: Tooltip<'_>, text: &str) {
    if !tooltip.popup.is_open() || text.is_empty() {
        return;
    }
    let ctx = tooltip.popup.ctx().clone();
    let Some(look) = Current::of(&ctx) else { return };
    let available = (ctx.content_rect().width() - 64.0).max(1.0);
    let max = ctx.global_style().spacing.tooltip_width.min(available);
    // The popup is only as wide as its pill: egui places it by this width, and a full
    // `tooltip_width` would push a short message away from a control near the window's edge.
    let text_width = ctx.fonts_mut(|fonts| fonts.layout_job(TEXT.job(text, look.t.text, max)).size().x);
    tooltip.popup = tooltip.popup.frame(Frame::NONE).width((text_width + 28.0).min(max));
    tooltip.show(|ui| {
        let p = fx::entry(&ctx, ui.layer_id().id, Motion::FloatToast);
        let galley = TEXT.galley_wrapped(ui, text, look.t.text, max);
        let pill = toast::pill(ui, galley, &p, Floating::WorkspacePopover, &look.env(&ctx));
        pill.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    });
}

/// The message also describes the control to screen readers, and names one that has no name
/// (what egui's `on_hover_text` does).
fn describe(response: &Response, text: &str) {
    let ctx = &response.ctx;
    if !ctx.has_accesskit_node(response.id) {
        return;
    }
    ctx.accesskit_node_builder(response.id, |node| {
        if node.description().is_none() {
            node.set_description(text);
        }
        let named = !node.labelled_by().is_empty() || node.label().is_some_and(|l| !l.is_empty());
        if node.role() != egui::Role::Label && !named {
            node.set_label(text);
        }
    });
}
