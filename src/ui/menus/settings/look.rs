//! Look (mobile's tab): theme, agent colours, font and effects apply at once; the custom
//! colours are written on "Save settings".

use egui::Ui;

use super::form::Form;
use super::kit::{checkbox, colour_field, field, hint, pill, row, section, switch};
use crate::orbit::config::ThemeMode;
use crate::ui::Acrux;
use crate::ui::fx::Effects;
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;

pub fn show(ui: &mut Ui, acrux: &mut Acrux, form: &mut Form, t: &Tokens) {
    let mut theme = None;
    let mut colours = false;
    let (mut system_font, mut effects) = (acrux.prefs.system_font, acrux.prefs.effects());
    section(ui, Category::Web, Icon::Palette, "Appearance & typography", "", t, |ui| {
        field(ui, "Color theme", t, |ui| {
            row(ui, |ui| {
                for mode in ThemeMode::ALL {
                    if pill(ui, None, mode.label(), acrux.theme.mode == mode, t) {
                        theme = Some(mode);
                    }
                }
            });
        });
        if acrux.theme.mode == ThemeMode::Custom {
            field(ui, "Custom colours", t, |ui| {
                for (name, value) in ["Background", "Surface", "Accent", "Text"].into_iter().zip(&mut form.palette) {
                    colour_field(ui, name, value, t);
                }
                hint(ui, "Saved to custom-theme.toml with \"Save settings\".", t);
            });
        }
        field(ui, "Agent colours", t, |ui| {
            colours = checkbox(ui, &mut acrux.prefs.per_agent_colors, "Colours follow the active agent", t);
            hint(ui, "When off, every agent uses Acrux gold. Paper and Custom always keep one accent.", t);
        });
        field(ui, "Font", t, |ui| switch(ui, ["Orbit (default)", "System font"], &mut system_font, t));
        field(ui, "Effects", t, |ui| {
            row(ui, |ui| {
                for (choice, label) in [(Effects::Full, "Full"), (Effects::Fast, "Fast"), (Effects::None, "None")] {
                    if pill(ui, None, label, choice == effects, t) {
                        effects = choice;
                    }
                }
            });
            let text = match effects {
                Effects::Full => "Moving sky, flowing edges and glass blur.",
                Effects::Fast => "Still sky and decoration. No blur.",
                Effects::None => "Flat colors with no gradients or decorative motion.",
            };
            hint(ui, text, t);
        });
    });
    if let Some(mode) = theme {
        acrux.set_theme(mode);
    }
    let font_changed = system_font != acrux.prefs.system_font;
    if font_changed || effects != acrux.prefs.effects() {
        acrux.prefs.system_font = system_font;
        acrux.prefs.effects = Some(effects);
        acrux.prefs.fast_effects = false;
        colours = true;
    }
    if font_changed {
        acrux.install_fonts(&ui.ctx().clone());
    }
    if colours {
        acrux.apply_config();
    }
}
