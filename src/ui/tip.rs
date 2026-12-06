//! Hover messages: egui's tooltip behaviour (delay, placement, one per layer) on Orbit mobile's
//! toast surface (`menus::toast::pill`: glass, the agent gradient edge and two drifting blobs).
//!
//! Use [`Tip::tip`] instead of egui's `on_hover_text`, whose plain box doesn't match the other
//! floating surfaces (`clippy.toml` disallows it).

use egui::{Color32, Context, Frame, Id, Response, Tooltip};

use super::fx::{self, Env, Frost, Fx, Motion};
use super::menus::toast;
use super::style::Tokens;

/// What the bubbles are painted with. Controls deep in a panel have no [`Env`] at hand, so the
/// app installs this once per frame.
#[derive(Debug, Clone, Copy)]
struct Look {
    t: fx::Tokens,
    text: Color32,
    frost: Option<Frost>,
}

fn look_id() -> Id {
    Id::unique("acrux-tip-look")
}

/// Called by the app once per frame, after the tokens are settled.
pub(super) fn install(ctx: &Context, t: &Tokens, frost: Option<Frost>) {
    ctx.data_mut(|d| d.insert_temp(look_id(), Look { t: t.fx, text: t.text, frost }));
}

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
        show(Tooltip::for_disabled(&self), &text.into());
        self
    }
}

fn show(mut tooltip: Tooltip<'_>, text: &str) {
    if !tooltip.popup.is_open() || text.is_empty() {
        return;
    }
    let ctx = tooltip.popup.ctx().clone();
    let Some(look) = ctx.data(|d| d.get_temp::<Look>(look_id())) else { return };
    tooltip.popup = tooltip.popup.frame(Frame::NONE);
    tooltip.show(|ui| {
        let id = ui.layer_id().id;
        let shown = fx::entry_at(Motion::FloatToast, opened_for(&ctx, id));
        let p = if fx::flat(&ctx) { fx::Presence::SHOWN } else { shown };
        if p.animating {
            ctx.request_repaint();
        }
        let env = Env { t: &look.t, frost: look.frost, busy: false, launching: false, fx: Fx::of(&ctx) };
        let max = ui.spacing().tooltip_width.min(ctx.content_rect().width() - 64.0);
        let pill = toast::pill(ui, text, look.text, max, &p, &env);
        pill.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    });
}

/// Seconds since the tooltip `id` opened. One that wasn't drawn in the last pass opens anew.
fn opened_for(ctx: &Context, id: Id) -> f32 {
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let (since, last) = d.get_temp_mut_or(id.with("acrux-tip-opened"), (now, pass));
        if pass > *last + 1 {
            *since = now;
        }
        *last = pass;
        (now - *since) as f32
    })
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
