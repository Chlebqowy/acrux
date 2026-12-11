//! The two kinds of conversation entry, as Orbit mobile draws them (`android-egui/src/chat.rs`:
//! `message_view`): the user's message (`user`, right-aligned text), and the agent's reply (avatar and
//! name, a 2 px agent line, the markdown text between the Tools, Sub-agents and Files folds).

pub mod activity;
mod files;
mod fold;
pub mod live;
pub mod user;

use egui::{CornerRadius, Rect, Sense, Shape, Ui, pos2, vec2};

use super::fx::{self, Fx};
use super::icons::{Icon, paint_icon};
use super::markdown;
use super::paint::{fade, gradient_circle};
use super::style::{S1, S2, Tokens};
use super::typography::TITLE;
use crate::orbit::backend::BackendKind;

/// `.msg-meta` + `.msg-body`. `streaming`: the reply is still arriving.
pub fn agent(
    ui: &mut Ui,
    backend: BackendKind,
    reply: &str,
    streaming: bool,
    activity: &activity::Activity,
    cwd: &str,
    t: &Tokens,
) {
    let fx = Fx::of(ui.ctx());
    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = S2;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = S2;
            let (avatar, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            let p = ui.painter();
            fx::glow_circle(p, avatar.center(), 14.0, 12.0, fade(t.fx.agent[1], 0.45));
            gradient_circle(p, avatar.center(), 14.0, &t.fill_grad());
            paint_icon(p, Icon::agent(backend), avatar.center(), 15.0, t.on_fill);
            ui.label(TITLE.rich(backend.label()).color(t.text));
        });
        let slot = ui.painter().add(Shape::Noop);
        // 13 px to the line, its 2 px, then the padding.
        let body = egui::Frame::new()
            .inner_margin(egui::Margin { left: 25, right: 0, top: 0, bottom: 0 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(60.0));
                ui.spacing_mut().item_spacing.y = S2;
                activity::tools(ui, &activity.tools, t, fx);
                if !reply.is_empty() {
                    ui.scope(|ui| markdown::show(ui, reply, !streaming, t));
                    ui.add_space(S1);
                }
                activity::subagents(ui, &activity.subagents, t, fx);
                activity::files(ui, &activity.files, cwd, t, fx);
            });
        let r = body.response.rect;
        let line =
            Rect::from_min_max(pos2(r.left() + 13.0, r.top()), pos2(r.left() + 15.0, r.bottom()));
        ui.painter().set(slot, Shape::rect_filled(line, CornerRadius::same(1), t.line));
    });
}
