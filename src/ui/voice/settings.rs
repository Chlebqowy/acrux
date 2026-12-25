//! `/speech`: the speech model, the spoken language and reading aloud. The same rows are in
//! Settings, General. What is chosen here also serves a linked phone.

use egui::{Context, Id, Rect, Sense, Ui, UiBuilder, vec2};

use crate::ui::Acrux;
use crate::ui::fx::{self, Env, Floating, Fx};
use crate::ui::icons::Icon;
use crate::ui::menus::settings::kit;
use crate::ui::style::Tokens;
use crate::ui::tool::{Category, tone};
use crate::ui::widgets::Btn;
use crate::voice::assets::{Model, Need};
use crate::voice::{self as engine, hear, speak};

const MODAL_W: f32 = 460.0;
const MODAL_PAD: f32 = 16.0;

pub fn form(ui: &mut Ui, acrux: &mut Acrux, t: &Tokens) {
    let mut changed = false;
    if hear::supported() {
        kit::field(ui, "Speech model", t, |ui| {
            let mut cur = Model::ALL.iter().position(|m| *m == acrux.prefs.speech.model).unwrap_or(1);
            if kit::segmented(ui, &Model::ALL.map(Model::label), &mut cur, t) {
                acrux.prefs.speech.model = Model::ALL[cur];
                acrux.install_model();
                changed = true;
            }
        });
        let model = acrux.prefs.speech.model;
        let need = Need::Hear(model);
        let state = if !acrux.voice.notice.is_empty() {
            acrux.voice.notice.clone()
        } else if need.installed() {
            "Installed.".to_owned()
        } else {
            format!("Installs when first used ({} MB).", need.megabytes())
        };
        kit::hint(ui, &format!("{}. {state}", model.detail()), t);
        kit::field(ui, "Language", t, |ui| {
            let chosen = acrux.prefs.speech.language.clone();
            kit::row(ui, |ui| {
                for (code, name) in std::iter::once(("", "Automatic")).chain(engine::LANGUAGES) {
                    if kit::pill(ui, None, name, chosen == code, t) {
                        code.clone_into(&mut acrux.prefs.speech.language);
                        changed = true;
                    }
                }
            });
        });
        kit::hint(ui, "Every model knows all of these. Choosing one is more reliable than Automatic for short messages.", t);
    }
    if hear::supported() {
        kit::field(ui, "When you stop talking", t, |ui| {
            let mut cur = usize::from(!acrux.prefs.speech_auto_send);
            if kit::segmented(ui, &["Send", "Let me check it"], &mut cur, t) {
                acrux.prefs.speech_auto_send = cur == 0;
                changed = true;
            }
        });
    }
    if speak::supported() {
        let mut on = acrux.prefs.read_aloud;
        if kit::checkbox(ui, &mut on, "Read replies aloud (Alt+R)", t) {
            acrux.set_read_aloud(on);
        }
        if cfg!(target_os = "linux") {
            kit::hint(ui, "There are voices for English, German, Spanish, French and Polish. Each installs when first needed.", t);
        }
    }
    if changed && acrux.demo.is_none() {
        acrux.prefs.save();
    }
}

/// Laid out like `snow_modal.rs`.
pub fn overlay(ctx: &Context, acrux: &mut Acrux) {
    if !acrux.voice.settings {
        return;
    }
    let t = acrux.tokens.clone();
    let env = Env { t: &t.fx, frost: acrux.frost, busy: false, launching: false, fx: Fx::of(ctx) };
    let width = (ctx.content_rect().width() - 28.0).min(MODAL_W);
    let height = Id::unique("acrux-speech-modal-height");
    let before: Option<f32> = ctx.data(|d| d.get_temp(height));
    let mut done = false;
    let modal = egui::Modal::new(Id::unique("acrux-speech-modal")).backdrop_color(t.fx.scrim).frame(egui::Frame::NONE).show(ctx, |ui| {
        ui.set_width(width);
        let top_left = ui.cursor().min;
        if let Some(h) = before {
            fx::floating(ui.painter(), Rect::from_min_size(top_left, vec2(width, h)), Floating::WorkspacePopover, &env);
        }
        let inner = Rect::from_min_size(top_left + vec2(MODAL_PAD, MODAL_PAD), vec2(width - MODAL_PAD * 2.0, 10_000.0));
        // A child that takes no room itself: the modal is centred by the size allocated below.
        let mut body = ui.new_child(UiBuilder::new().max_rect(inner));
        body.set_width(inner.width());
        body.spacing_mut().item_spacing = vec2(8.0, 10.0);
        kit::section_head(&mut body, tone(Category::Web, &t).0, Icon::Mic, "Speech", "Dictation and reading aloud, on this computer", &t);
        form(&mut body, acrux, &t);
        done = kit::row(&mut body, |ui| kit::button(ui, Btn::Primary, None, "Done", true, &t));
        let h = body.min_rect().height() + MODAL_PAD * 2.0;
        ctx.data_mut(|d| d.insert_temp(height, h));
        ui.allocate_exact_size(vec2(width, h), Sense::hover());
    });
    if done || modal.should_close() {
        acrux.voice.settings = false;
        acrux.focus_composer = true;
    }
}
