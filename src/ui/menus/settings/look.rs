//! Look (mobile's tab): theme, agent colours, font and effects apply at once; the custom
//! colours are written on "Save settings".

use egui::Ui;

use super::form::Form;
use super::kit::{checkbox, colour_field, colour_field_or, field, hint, pill, row, section, segmented, switch};
use crate::orbit::backend::BackendKind;
use crate::orbit::config::ThemeMode;
use crate::orbit::theme::{SCHEME_AGENTS, SCHEME_LABELS, Theme, scheme_index};
use crate::ui::Acrux;
use crate::ui::chat_fold::FilesFoldMode;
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
            field(ui, "Agent colour schemes", t, |ui| scheme(ui, form, &acrux.theme, t));
        }
        field(ui, "Agent colours", t, |ui| {
            colours = checkbox(ui, &mut acrux.prefs.per_agent_colors, "Colours follow the active agent", t);
            hint(ui, "When off, every agent uses Acrux gold. Paper always keeps one accent; Custom does unless an agent has colours of its own.", t);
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
    let mut chat_changed = false;
    section(
        ui,
        Category::Other,
        Icon::Chat,
        "Chat messages",
        "Choose how collapsible message sections start by default",
        t,
        |ui| {
            field(ui, "Skills & tools used", t, |ui| {
                let mut cur = usize::from(acrux.prefs.expand_tools_by_default);
                if segmented(ui, &["Collapsed", "Expanded"], &mut cur, t) {
                    acrux.prefs.expand_tools_by_default = cur == 1;
                    chat_changed = true;
                }
            });
            field(ui, "Finished sub-agents", t, |ui| {
                let mut cur = usize::from(acrux.prefs.expand_subagents_by_default);
                if segmented(ui, &["Collapsed", "Expanded"], &mut cur, t) {
                    acrux.prefs.expand_subagents_by_default = cur == 1;
                    chat_changed = true;
                }
                hint(ui, "Active sub-agents always stay visible.", t);
            });
            field(ui, "File list", t, |ui| {
                let mut cur = match acrux.prefs.files_fold_default {
                    FilesFoldMode::Collapsed => 0,
                    FilesFoldMode::ChangedOnly => 1,
                    FilesFoldMode::Expanded => 2,
                };
                if segmented(ui, &["Collapsed", "Changed", "Expanded"], &mut cur, t) {
                    acrux.prefs.files_fold_default = match cur {
                        0 => FilesFoldMode::Collapsed,
                        1 => FilesFoldMode::ChangedOnly,
                        _ => FilesFoldMode::Expanded,
                    };
                    chat_changed = true;
                }
                let text = match acrux.prefs.files_fold_default {
                    FilesFoldMode::Collapsed => "Hide all files until you tap the pill.",
                    FilesFoldMode::ChangedOnly => {
                        "Partially collapse to show only written, edited, or changed files."
                    }
                    FilesFoldMode::Expanded => {
                        "Show every touched file, including read-only references."
                    }
                };
                hint(ui, text, t);
            });
            hint(
                ui,
                "You can still tap any section pill in chat to expand, filter, or collapse it individually.",
                t,
            );
        },
    );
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
    } else if chat_changed && acrux.demo.is_none() {
        acrux.prefs.save();
    }
}

/// Orbit's "Agent colour schemes": one agent's ten colours at a time. An empty field keeps the
/// colour the Custom theme gives that agent (shown as the placeholder).
fn scheme(ui: &mut Ui, form: &mut Form, theme: &Theme, t: &Tokens) {
    let names = SCHEME_AGENTS.map(|(kind, _)| kind.label());
    segmented(ui, &names, &mut form.scheme_agent, t);
    let kind: BackendKind = SCHEME_AGENTS[form.scheme_agent.min(3)].0;
    // What each empty field falls back to: the tokens without this agent's own colours.
    let mut unset = theme.clone();
    unset.schemes[scheme_index(kind)] = Default::default();
    let shown = Tokens::build(&unset, Some(kind), 0.0, 1.0);
    let defaults = [
        shown.ramp[1], shown.ramp[2], shown.ramp[3], shown.ramp[0], shown.fill[0], shown.fill[1], shown.fill[1],
        shown.sky.mesh[0], shown.sky.mesh[1], shown.sky.mesh[2],
    ];
    for ((label, value), default) in SCHEME_LABELS.iter().zip(&mut form.schemes[scheme_index(kind)]).zip(defaults) {
        let placeholder = format!("#{:02x}{:02x}{:02x}", default.r(), default.g(), default.b());
        colour_field_or(ui, label, value, Some(&placeholder), t);
    }
    hint(
        ui,
        "Accent: highlights and gradients. Ink: coloured text and links. Fill: buttons (Fill 3 isn't used on the desktop). Sky: backdrop. Empty fields keep the default.",
        t,
    );
}
