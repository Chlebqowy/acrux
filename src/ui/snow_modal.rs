//! Snow overlay and seasonal popup for Acrux. Uses the shared 1:1 `ui/snow.rs` module copied
//! from Naron's `android-egui/src/snow.rs`; modal layout mirrors `menus/tos_modal.rs`.

use egui::{Context, Id, Rect, Sense, UiBuilder, vec2};

use crate::ui::Acrux;
use crate::ui::fx::{self, Env, Floating, Fx};
use crate::ui::icons::Icon;
use crate::ui::menus::settings::kit;
use crate::ui::snow::{self, SnowPrompt};
use crate::ui::tool::{Category, tone};
use crate::ui::widgets::Btn;

const MODAL_W: f32 = 380.0;
const MODAL_PAD: f32 = 16.0;

pub fn overlay(ctx: &Context, acrux: &mut Acrux) {
    if acrux.prefs.snow {
        let rect = ctx.content_rect();
        let layer = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("acrux-snow")));
        snow::paint(&layer, rect, ctx.input(|i| i.time) as f32, true);
        ctx.request_repaint();
    }
    if acrux.demo.is_some() {
        return;
    }
    let in_season = snow::in_season(snow::today_ymd());
    let Some(prompt) = snow::due_prompt(
        in_season,
        acrux.prefs.snow,
        acrux.prefs.snow_season_offered,
        acrux.prefs.snow_offseason_offered,
    ) else {
        return;
    };

    let t = acrux.tokens.clone();
    let env = Env { t: &t.fx, frost: acrux.frost, busy: false, launching: false, fx: Fx::of(ctx) };
    let screen = ctx.content_rect();
    let width = (screen.width() - 28.0).min(MODAL_W);
    let h_mem = Id::unique("acrux-snow-modal-height");
    let prev_h: Option<f32> = ctx.data(|d| d.get_temp(h_mem));
    let mut primary = false;
    let mut secondary = false;

    let (title, sub, body, secondary_label, primary_label) = match prompt {
        SnowPrompt::Enable => (
            "A little Christmas snow?",
            "Seasonal touch until 6 January",
            "Want gentle snowflakes drifting over Acrux while the Christmas decorations are up? You can change this anytime in Settings → Look.",
            "Not now",
            "Let it snow",
        ),
        SnowPrompt::Disable => (
            "Time to pack away the snow?",
            "Decorations usually come down by 6 January",
            "The Christmas season is over. Turn off the falling snow, or keep it going a little longer?",
            "Keep snow",
            "Turn off snow",
        ),
    };

    let modal = egui::Modal::new(Id::unique("acrux-snow-season-modal"))
        .backdrop_color(t.fx.scrim)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            ui.set_width(width);
            let top_left = ui.cursor().min;
            if let Some(h) = prev_h {
                let rect = Rect::from_min_size(top_left, vec2(width, h));
                fx::floating(ui.painter(), rect, Floating::WorkspacePopover, &env);
            }
            let inner = Rect::from_min_size(
                top_left + vec2(MODAL_PAD, MODAL_PAD),
                vec2(width - MODAL_PAD * 2.0, 10_000.0),
            );
            let body_ui = ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                ui.set_width(inner.width());
                ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                kit::section_head(ui, tone(Category::Web, &t).0, Icon::Spark, title, sub, &t);
                kit::hint(ui, body, &t);
                kit::row(ui, |ui| {
                    if kit::button(ui, Btn::Ghost, None, secondary_label, true, &t) {
                        secondary = true;
                    }
                    if kit::button(ui, Btn::Primary, None, primary_label, true, &t) {
                        primary = true;
                    }
                });
            });
            let total_h = body_ui.response.rect.height() + MODAL_PAD * 2.0;
            ctx.data_mut(|d| d.insert_temp(h_mem, total_h));
            ui.allocate_exact_size(vec2(width, total_h), Sense::hover());
        });

    if !(primary || secondary || modal.should_close()) {
        return;
    }
    match (prompt, primary) {
        (SnowPrompt::Enable, true) => {
            acrux.prefs.snow = true;
            acrux.prefs.snow_season_offered = true;
            acrux.prefs.snow_offseason_offered = false;
        }
        (SnowPrompt::Enable, false) => {
            acrux.prefs.snow_season_offered = true;
        }
        (SnowPrompt::Disable, true) => {
            acrux.prefs.snow = false;
            acrux.prefs.snow_offseason_offered = true;
        }
        (SnowPrompt::Disable, false) => {
            acrux.prefs.snow_offseason_offered = true;
        }
    }
    if acrux.demo.is_none() {
        acrux.prefs.save();
    }
}
