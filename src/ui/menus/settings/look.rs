//! Look (mobile's tab): theme, agent colours, font and effects apply at once; the custom
//! colours are written on "Save settings". Mobile's Termux appearance has no desktop
//! equivalent.

use egui::Ui;

use super::form::Form;
use super::kit::{checkbox, colour_field, field, hint, pill, row, section, switch, wip_row};
use crate::orbit::config::ThemeMode;
use crate::ui::Acrux;
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;

pub fn show(ui: &mut Ui, acrux: &mut Acrux, form: &mut Form, t: &Tokens) {
    let mut theme = None;
    let mut colours = false;
    let (mut system_font, mut fast) = (acrux.prefs.system_font, acrux.prefs.fast_effects);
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
            switch(ui, ["Full", "Fast"], &mut fast, t);
            let text = if fast {
                "Still sky and decoration and no blur, for slower machines."
            } else {
                "Moving sky, flowing edges and glass blur."
            };
            hint(ui, text, t);
        });
        let why = "Orbit styles its Termux shell on a phone. Acrux has no terminal of its own.";
        wip_row(ui, "Terminal appearance", why, t);
    });
    if let Some(mode) = theme {
        acrux.set_theme(mode);
    }
    let font_changed = system_font != acrux.prefs.system_font;
    if font_changed || fast != acrux.prefs.fast_effects {
        acrux.prefs.system_font = system_font;
        acrux.prefs.fast_effects = fast;
        colours = true;
    }
    if font_changed {
        acrux.install_fonts(&ui.ctx().clone());
    }
    if colours {
        acrux.apply_config();
    }
}
