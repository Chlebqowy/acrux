//! Orbit mobile's toast (`android-egui/src/lib.rs` `paint_toast`): a floating pill just above
//! the composer. Acrux's `set_toast` messages show here.

use egui::emath::TSTransform;
use egui::{Color32, Context, Id, Response, Sense, Ui, pos2, vec2};

use super::super::Acrux;
use super::super::fx::{self, Env, Floating, Motion, Presence};
use super::super::typography::CONTROL;

pub fn show(ctx: &Context, acrux: &mut Acrux, env: &Env<'_>, (center_x, bottom): (f32, f32)) {
    let open = acrux.toast.is_some();
    if let Some((text, _)) = &acrux.toast {
        acrux.menus.last_toast.clone_from(text);
    }
    let p = fx::presence(ctx, Id::unique("acrux-toast-presence"), open, Motion::FloatToast);
    let text = &acrux.menus.last_toast;
    if !p.mounted || text.is_empty() {
        return;
    }
    let t = &acrux.tokens;
    let area_id = Id::unique("acrux-toast");
    egui::Area::new(area_id)
        .order(egui::Order::Tooltip)
        .fade_in(false)
        .interactable(false)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(pos2(center_x, bottom - 4.0))
        .show(ctx, |ui| {
            let max = (ctx.content_rect().width() - 64.0).max(120.0);
            pill(ui, text, t.text, max, &p, env);
        });
    if !p.animating {
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Tooltip, area_id), TSTransform::IDENTITY);
    }
}

/// Paints a message on the toast surface at the top left of `ui`, which needs a layer of its own
/// (the entry motion `p` transforms it). Hover messages (`ui::tip`) are this pill too.
pub fn pill(ui: &mut Ui, text: &str, ink: Color32, max_w: f32, p: &Presence, env: &Env<'_>) -> Response {
    let g = CONTROL.galley_wrapped(ui, text, ink, max_w);
    let size = vec2(g.size().x + 28.0, (g.size().y + 18.0).max(34.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.ctx().set_transform_layer(ui.layer_id(), p.transform(rect));
    ui.set_opacity(p.opacity);
    ui.set_clip_rect(rect.expand(40.0));
    fx::floating(ui.painter(), rect, Floating::Toast, env);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, ink);
    response
}
