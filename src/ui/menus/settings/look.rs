//! Look (mobile's tab): themes (colours + shapes + effects), visual customisation overrides,
//! speech bubble customisation with live preview, PC-only custom font sets (separate from
//! themes). All changes apply live; custom theme hex colours
//! are written on "Save settings".

use egui::{Sense, Ui, vec2};

use super::fonts_ui;
use super::form::Form;
use super::kit::{
    Input, boxed, button, checkbox, colour_field, colour_field_or, field, hint, input, pill, row, section, segmented,
};
use crate::orbit::backend::BackendKind;
use crate::orbit::config::{AppConfig, ThemeMode};
use crate::orbit::theme::{SCHEME_AGENTS, SCHEME_LABELS, Theme, scheme_index};
use crate::ui::Acrux;
use crate::ui::app_icon::AppIcon;
use crate::ui::fx::Effects;
use crate::ui::icons::Icon;
use crate::ui::look::{
    AccentPreset, BUBBLE_SWATCHES, BorderWeight, BubbleAlign, BubbleShape, BubbleStyle, CornerStyle, SkyStyle,
    SurfaceFinish, UiScale,
};
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::typography::CONTROL;
use crate::ui::widgets::Btn;

fn theme_summary(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Dark => "Rounded cosmic glass, deep indigo sky, flowing agent edges.",
        ThemeMode::BlackHole => "Pure OLED black, crisp compact corners, minimal hairline edges.",
        ThemeMode::Slate => "Smoked matte panels, balanced corners, understated motion.",
        ThemeMode::Light => "Soft frosted glass over a light pastel sky, rounded capsules.",
        ThemeMode::LightColor => "Luminous aurora glass, extra-soft corners, vivid sky glows.",
        ThemeMode::Laptop => "Warm parchment (#F3E6CA), 4 px corners, bold #b25435 borders & amber shadow (Chlebqowy/dotfiles Laptop).",
        ThemeMode::Custom => "Your custom palette colours and optional per-agent schemes.",
    }
}

/// Where the Custom theme lives (`~/.config/...` under the home folder), for hand editing.
fn custom_file_hint() -> String {
    let path = AppConfig::custom_theme_path().map_or_else(
        || "custom-theme.toml".to_owned(),
        |path| match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(ToOwned::to_owned)) {
            Some(rest) => format!("~/{}", rest.display()),
            None => path.display().to_string(),
        },
    );
    format!(
        "Saved for this custom theme with \"Save settings\". The legacy {path} file only seeds new custom themes."
    )
}

pub fn show(ui: &mut Ui, acrux: &mut Acrux, form: &mut Form, t: &Tokens) {
    let mut theme = None;
    let mut switch_custom: Option<String> = None;
    let mut add_custom = false;
    let mut rename_custom = false;
    let mut prefs_changed = false;
    let mut effects = acrux.prefs.effects();
    let start_look = (
        acrux.prefs.look.clone(),
        acrux.prefs.per_agent_colors,
        acrux.prefs.effects,
    );

    // 1. Theme & Colours
    section(
        ui,
        Category::Web,
        Icon::Palette,
        "Theme & colours",
        "Themes define colours, corner shapes, borders and surface effects (fonts stay separate)",
        t,
        |ui| {
            field(ui, "Theme", t, |ui| {
                row(ui, |ui| {
                    for mode in ThemeMode::ALL {
                        let selected = acrux.prefs.active_custom_theme.is_none() && acrux.theme.mode == mode;
                        if pill(ui, None, mode.label(), selected, t) && !selected {
                            theme = Some(mode);
                        }
                    }
                });
                hint(ui, theme_summary(acrux.theme.mode), t);
            });
            field(ui, "Your themes", t, |ui| {
                row(ui, |ui| {
                    let entries: Vec<_> = acrux.prefs.custom_themes.iter()
                        .map(|c| (c.id.clone(), c.name.clone(), acrux.prefs.active_custom_theme.as_deref() == Some(c.id.as_str())))
                        .collect();
                    for (id, name, selected) in entries {
                        if pill(ui, None, &name, selected, t) && !selected {
                            switch_custom = Some(id);
                        }
                    }
                    if pill(ui, Some(Icon::Plus), "New theme", false, t) {
                        add_custom = true;
                    }
                });
                if acrux.prefs.active_custom_theme.is_some() {
                    let entered = input(ui, "Custom theme name", &mut form.theme_name, "Theme name", Input::Text, t).lost_focus();
                    if entered || button(ui, Btn::Secondary, None, "Rename theme", true, t) {
                        rename_custom = true;
                    }
                    hint(ui, "Custom themes store colours, shapes, surfaces, sky, scale, accent, bubble style and effects. Editing a stock theme creates a new theme instead of changing the stock one.", t);
                }
            });
            if acrux.theme.mode == ThemeMode::Custom {
                field(ui, "Custom colours", t, |ui| {
                    for (name, value) in ["Background", "Surface", "Accent", "Text"].into_iter().zip(&mut form.palette) {
                        colour_field(ui, name, value, t);
                    }
                    hint(ui, &custom_file_hint(), t);
                });
                field(ui, "Agent colour schemes", t, |ui| scheme(ui, form, &acrux.theme, t));
            }
            field(ui, "Agent colours", t, |ui| {
                prefs_changed |= checkbox(ui, &mut acrux.prefs.per_agent_colors, "Colours follow the active agent", t);
                hint(
                    ui,
                    "When off, every agent uses Acrux gold. Paper always keeps one accent; Custom does unless an agent has colours of its own.",
                    t,
                );
            });
            field(ui, "App icon", t, |ui| {
                row(ui, |ui| {
                    for icon in AppIcon::ALL {
                        let agent = icon.backend().map(Icon::agent);
                        if pill(ui, agent, icon.label(), acrux.prefs.app_icon == icon, t)
                            && acrux.prefs.app_icon != icon
                        {
                            acrux.prefs.app_icon = icon;
                            prefs_changed = true;
                            if acrux.demo.is_none() {
                                icon.apply(ui.ctx());
                            }
                        }
                    }
                });
                hint(ui, "The window and launcher icon in any agent's colours, or flat to match Nord icon themes (Acrux is the default).", t);
            });
            field(ui, "Quick accent override", t, |ui| {
                row(ui, |ui| {
                    for preset in AccentPreset::ALL {
                        if pill(ui, None, preset.label(), acrux.prefs.look.accent == preset, t)
                            && acrux.prefs.look.accent != preset
                        {
                            acrux.prefs.look.accent = preset;
                            prefs_changed = true;
                        }
                    }
                });
                hint(ui, "Pick one accent ramp across the whole app without editing custom hex colours.", t);
            });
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
                if acrux.prefs.effects.is_none() && crate::ui::pace::software() {
                    hint(ui, "No graphics card or driver was found, so Acrux starts with None.", t);
                }
            });
            field(ui, "Snow", t, |ui| {
                let mut snow = acrux.prefs.snow;
                if checkbox(ui, &mut snow, "Falling snow", t) {
                    acrux.prefs.snow = snow;
                    acrux.prefs.snow_season_offered = true;
                    acrux.prefs.snow_offseason_offered = true;
                    acrux.prefs.save();
                }
                hint(ui, "Gentle snowflakes drifting over the window. Acrux offers snow before Christmas and offers to turn it off after decorations come down (6 January).", t);
            });
        },
    );

    // 2. Easy Visual Customisation (Shapes, Surfaces, Sky, Scale)
    section(
        ui,
        Category::Agent,
        Icon::Spark,
        "Shapes, surfaces & backdrop",
        "Fine-tune geometry, panel finish, sky intensity and interface scale",
        t,
        |ui| {
            field(ui, "Corners", t, |ui| {
                row(ui, |ui| {
                    for choice in CornerStyle::ALL {
                        if pill(ui, None, choice.label(), acrux.prefs.look.corners == choice, t)
                            && acrux.prefs.look.corners != choice
                        {
                            acrux.prefs.look.corners = choice;
                            prefs_changed = true;
                        }
                    }
                });
            });
            field(ui, "Surface finish", t, |ui| {
                row(ui, |ui| {
                    for choice in SurfaceFinish::ALL {
                        if pill(ui, None, choice.label(), acrux.prefs.look.surface == choice, t)
                            && acrux.prefs.look.surface != choice
                        {
                            acrux.prefs.look.surface = choice;
                            prefs_changed = true;
                        }
                    }
                });
            });
            field(ui, "Borders", t, |ui| {
                row(ui, |ui| {
                    for choice in BorderWeight::ALL {
                        if pill(ui, None, choice.label(), acrux.prefs.look.border == choice, t)
                            && acrux.prefs.look.border != choice
                        {
                            acrux.prefs.look.border = choice;
                            prefs_changed = true;
                        }
                    }
                });
            });
            field(ui, "Sky backdrop", t, |ui| {
                row(ui, |ui| {
                    for choice in SkyStyle::ALL {
                        if pill(ui, None, choice.label(), acrux.prefs.look.sky == choice, t)
                            && acrux.prefs.look.sky != choice
                        {
                            acrux.prefs.look.sky = choice;
                            prefs_changed = true;
                        }
                    }
                });
            });
            field(ui, "Interface scale", t, |ui| {
                let scale = acrux.prefs.look.ui_scale;
                row(ui, |ui| {
                    if button(ui, Btn::Secondary, None, "-", scale.0 > UiScale::MIN, t) {
                        acrux.prefs.look.ui_scale = scale.stepped(-1);
                        prefs_changed = true;
                    }
                    let galley = CONTROL.galley(ui, &scale.label(), t.text);
                    let (rect, _) = ui.allocate_exact_size(vec2(56.0, galley.size().y), Sense::hover());
                    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, t.text);
                    if button(ui, Btn::Secondary, None, "+", scale.0 < UiScale::MAX, t) {
                        acrux.prefs.look.ui_scale = scale.stepped(1);
                        prefs_changed = true;
                    }
                    if button(ui, Btn::Ghost, None, "Reset", scale != UiScale::default(), t) {
                        acrux.prefs.look.ui_scale = UiScale::default();
                        prefs_changed = true;
                    }
                });
            });
            if acrux.prefs.look.has_overrides()
                && button(ui, Btn::Secondary, None, "Reset shape & backdrop overrides", true, t)
            {
                acrux.prefs.look.reset_overrides();
                prefs_changed = true;
            }
        },
    );

    // 3. Speech Bubble Customisation (with live preview)
    section(
        ui,
        Category::Edit,
        Icon::Chat,
        "Speech bubble",
        "Customise the shape, fill, alignment and colour of your messages",
        t,
        |ui| {
            boxed(ui, t, |ui| {
                crate::ui::stream::show_user_bubble(ui, "Can you refactor this module and add tests?", t, false);
            });
            field(ui, "Bubble shape", t, |ui| {
                row(ui, |ui| {
                    for choice in BubbleShape::ALL {
                        if pill(ui, None, choice.label(), acrux.prefs.look.bubble.shape == choice, t)
                            && acrux.prefs.look.bubble.shape != choice
                        {
                            acrux.prefs.look.bubble.shape = choice;
                            prefs_changed = true;
                        }
                    }
                });
            });
            field(ui, "Bubble style", t, |ui| {
                row(ui, |ui| {
                    for choice in BubbleStyle::ALL {
                        if pill(ui, None, choice.label(), acrux.prefs.look.bubble.style == choice, t)
                            && acrux.prefs.look.bubble.style != choice
                        {
                            acrux.prefs.look.bubble.style = choice;
                            prefs_changed = true;
                        }
                    }
                });
            });
            field(ui, "Alignment", t, |ui| {
                let labels = BubbleAlign::ALL.map(BubbleAlign::label);
                let mut cur = BubbleAlign::ALL
                    .iter()
                    .position(|a| *a == acrux.prefs.look.bubble.align)
                    .unwrap_or(0);
                if segmented(ui, &labels, &mut cur, t) {
                    acrux.prefs.look.bubble.align = BubbleAlign::ALL[cur];
                    prefs_changed = true;
                }
            });
            field(ui, "Bubble colour", t, |ui| {
                row(ui, |ui| {
                    for (label, hex) in BUBBLE_SWATCHES {
                        let sel = acrux.prefs.look.bubble.color.trim().eq_ignore_ascii_case(hex);
                        if pill(ui, None, label, sel, t) && !sel {
                            acrux.prefs.look.bubble.color = hex.to_owned();
                            prefs_changed = true;
                        }
                    }
                });
                let before = acrux.prefs.look.bubble.color.clone();
                let default_hex = {
                    let c = t.user_grad.first();
                    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
                };
                colour_field_or(ui, "Custom hex", &mut acrux.prefs.look.bubble.color, Some(&default_hex), t);
                if acrux.prefs.look.bubble.color != before {
                    prefs_changed = true;
                }
                hint(ui, "Leave empty for the theme's own bubble colour. Text contrast adjusts automatically.", t);
            });
            if !acrux.prefs.look.bubble.is_default()
                && button(ui, Btn::Secondary, None, "Reset speech bubble", true, t)
            {
                acrux.prefs.look.bubble = Default::default();
                prefs_changed = true;
            }
        },
    );

    // 4. Typography & PC-only Custom Font Sets (separate from themes)
    let (font_changed, font_prefs_changed) = fonts_ui::show(ui, acrux, t);
    prefs_changed |= font_prefs_changed;

    let mut switched = false;
    if theme.is_none() && switch_custom.is_none() && !add_custom && effects != acrux.prefs.effects() {
        acrux.prefs.effects = Some(effects);
        acrux.prefs.fast_effects = false;
        prefs_changed = true;
    }
    if let Some(mode) = theme {
        acrux.select_stock_theme(mode);
        form.theme_name.clear();
        switched = true;
        prefs_changed = true;
    }
    if add_custom {
        acrux.create_custom_theme("New theme");
        form.theme_name = acrux.theme_display_name();
        sync_palette_form(form, &acrux.theme);
        switched = true;
        prefs_changed = true;
    }
    if let Some(id) = switch_custom
        && acrux.select_custom_theme(&id)
    {
        form.theme_name = acrux.theme_display_name();
        sync_palette_form(form, &acrux.theme);
        switched = true;
        prefs_changed = true;
    }
    if rename_custom
        && !switched
        && let Some(id) = acrux.prefs.active_custom_theme.clone()
    {
        acrux.rename_custom_theme(&id, &form.theme_name);
        form.theme_name = acrux.theme_display_name();
        prefs_changed = true;
    }
    if !switched {
        let now_look = (
            acrux.prefs.look.clone(),
            acrux.prefs.per_agent_colors,
            acrux.prefs.effects,
        );
        if now_look != start_look {
            if acrux.prefs.active_custom_theme.is_some() {
                acrux.sync_active_custom_theme();
            } else {
                acrux.fork_current_as_custom();
            }
            form.theme_name = acrux.theme_display_name();
            prefs_changed = true;
        }
    }
    if font_changed {
        acrux.install_fonts(&ui.ctx().clone());
    }
    if prefs_changed {
        acrux.apply_config();
    }
}

fn sync_palette_form(form: &mut Form, theme: &Theme) {
    (form.palette, form.palette_was) = (theme.custom_colours(), theme.custom_colours());
    (form.schemes, form.schemes_was) = (theme.schemes.clone(), theme.schemes.clone());
}

/// Orbit's "Agent colour schemes": one agent's ten colours at a time. An empty field keeps the
/// colour the Custom theme gives that agent (shown as the placeholder).
fn scheme(ui: &mut Ui, form: &mut Form, theme: &Theme, t: &Tokens) {
    let names = SCHEME_AGENTS.map(|(kind, _)| kind.label());
    segmented(ui, &names, &mut form.scheme_agent, t);
    let kind: BackendKind = SCHEME_AGENTS[form.scheme_agent.min(SCHEME_AGENTS.len() - 1)].0;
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

#[cfg(test)]
mod tests;
