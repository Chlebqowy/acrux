//! Typography & font sets UI inside Settings > Look.
//!
//! Kept completely separate from colour themes so switching themes never changes fonts.
//! Portable font sets (`Orbit`, `Geometric`, `Mono`, `System`) work on every platform;
//! curated PC font sets (`Laptop (Iosevka)`, `Editorial`, `Classic Code`) and user-defined
//! custom font sets are explicitly marked **PC only** (desktop only; not synced to Android).

use egui::{Id, Ui, vec2};

use super::kit::{Input, boxed, button, field, hint, input, input_w, pill, row, section};
use crate::ui::Acrux;
use crate::ui::font_sets::{self, FontMode, FontSet};
use crate::ui::icons::Icon;
use crate::ui::style::{S2, Tokens};
use crate::ui::tool::Category;
use crate::ui::widgets::{Btn, button_width};

/// Which slot in the active custom font set receives clicks from the installed-fonts picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Sans,
    Display,
    Mono,
    Extended,
}

impl Slot {
    const ALL: [Self; 4] = [Self::Sans, Self::Display, Self::Mono, Self::Extended];

    fn label(self) -> &'static str {
        match self {
            Self::Sans => "Body",
            Self::Display => "Headings",
            Self::Mono => "Code",
            Self::Extended => "Extended characters",
        }
    }
}

/// Renders the Typography & Font sets section. Returns `(font_changed, prefs_changed)`.
pub fn show(ui: &mut Ui, acrux: &mut Acrux, t: &Tokens) -> (bool, bool) {
    let mut font_changed = false;
    let mut prefs_changed = false;

    section(
        ui,
        Category::Read,
        Icon::Code,
        "Typography & font sets",
        "Independent of colour themes — switching themes keeps your font set",
        t,
        |ui| {
            let current_mode = acrux.prefs.font_mode();
            let mut next_mode = None;

            // Portable built-in font sets (all platforms)
            field(ui, "Built-in font sets", t, |ui| {
                row(ui, |ui| {
                    for mode in FontMode::PORTABLE {
                        if pill(ui, None, mode.label(), current_mode == mode, t) && current_mode != mode {
                            next_mode = Some(mode);
                        }
                    }
                });
                if !current_mode.is_pc_only() {
                    hint(ui, current_mode.summary(), t);
                }
            });

            // PC-only curated + custom font sets
            if font_sets::SUPPORTED {
                let mut select_custom: Option<usize> = None;
                let mut add_new = false;
                let mut duplicate_curated = false;

                field(ui, "PC font sets (PC only)", t, |ui| {
                    row(ui, |ui| {
                        for mode in FontMode::PC_CURATED {
                            if pill(ui, None, mode.label(), current_mode == mode, t) && current_mode != mode {
                                next_mode = Some(mode);
                            }
                        }
                        for (i, set) in acrux.prefs.font_sets.iter().enumerate() {
                            let label = if set.name.trim().is_empty() { "Untitled" } else { set.name.as_str() };
                            let selected = current_mode == FontMode::Custom
                                && acrux.prefs.active_font_set == set.name;
                            if pill(ui, None, label, selected, t) && !selected {
                                select_custom = Some(i);
                            }
                        }
                        if pill(ui, Some(Icon::Plus), "New custom set", false, t) {
                            add_new = true;
                        }
                    });
                    hint(
                        ui,
                        "PC only — uses fonts installed on this computer or local .ttf/.otf files. Not available on Naron mobile / Android.",
                        t,
                    );
                    if current_mode.is_pc_only() && current_mode != FontMode::Custom {
                        hint(ui, current_mode.summary(), t);
                        if button(ui, Btn::Secondary, None, "Duplicate as custom set", true, t) {
                            duplicate_curated = true;
                        }
                    }
                });

                if let Some(i) = select_custom {
                    acrux.prefs.font_mode = Some(FontMode::Custom);
                    acrux.prefs.system_font = false;
                    acrux.prefs.active_font_set = acrux.prefs.font_sets[i].name.clone();
                    font_changed = true;
                    prefs_changed = true;
                } else if add_new || duplicate_curated {
                    let mut template = if duplicate_curated {
                        current_mode.as_template()
                    } else {
                        FontSet::new("Custom set", "", "", "")
                    };
                    template.name = unique_name(&acrux.prefs.font_sets, &template.name);
                    acrux.prefs.active_font_set = template.name.clone();
                    acrux.prefs.font_sets.push(template);
                    acrux.prefs.font_mode = Some(FontMode::Custom);
                    acrux.prefs.system_font = false;
                    font_changed = true;
                    prefs_changed = true;
                }
            } else {
                hint(ui, "Curated PC and custom font sets are PC only and unavailable on Android.", t);
            }

            if let Some(mode) = next_mode {
                acrux.prefs.font_mode = Some(mode);
                acrux.prefs.system_font = mode == FontMode::System;
                font_changed = true;
                prefs_changed = true;
            }

            if acrux.prefs.font_mode() == FontMode::Custom && font_sets::SUPPORTED {
                let (fc, pc) = custom_set_editor(ui, acrux, t);
                font_changed |= fc;
                prefs_changed |= pc;
            }
        },
    );

    (font_changed, prefs_changed)
}

fn unique_name(sets: &[FontSet], base: &str) -> String {
    if !sets.iter().any(|s| s.name == base) {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} {n}");
        if !sets.iter().any(|s| s.name == candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn custom_set_editor(ui: &mut Ui, acrux: &mut Acrux, t: &Tokens) -> (bool, bool) {
    let mut font_changed = false;
    let mut prefs_changed = false;

    if acrux.prefs.font_sets.is_empty() {
        let starter = FontSet::new("Custom set", "", "", "");
        acrux.prefs.active_font_set = starter.name.clone();
        acrux.prefs.font_sets.push(starter);
        prefs_changed = true;
    }

    let idx = acrux
        .prefs
        .font_sets
        .iter()
        .position(|s| s.name == acrux.prefs.active_font_set)
        .unwrap_or(0);
    if acrux.prefs.active_font_set != acrux.prefs.font_sets[idx].name {
        acrux.prefs.active_font_set = acrux.prefs.font_sets[idx].name.clone();
        prefs_changed = true;
    }

    let mut delete_current = false;
    let mut apply_now = false;

    let filter_id = Id::unique("acrux-pc-fonts-filter");
    let slot_id = Id::unique("acrux-pc-fonts-slot");
    let picker_open_id = Id::unique("acrux-pc-fonts-open");
    let mut filter = ui.data(|d| d.get_temp::<String>(filter_id)).unwrap_or_default();
    let mut target_slot = ui.data(|d| d.get_temp::<Slot>(slot_id)).unwrap_or(Slot::Sans);
    let mut picker_open = ui.data(|d| d.get_temp::<bool>(picker_open_id)).unwrap_or(false);

    boxed(ui, t, |ui| {
        let set = &mut acrux.prefs.font_sets[idx];
        let old_name = set.name.clone();

        field(ui, "Custom font set name (PC only)", t, |ui| {
            let del_w = button_width(ui, None, "Delete") + S2;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = S2;
                let w = (ui.available_width() - del_w).max(120.0);
                let r = input_w(ui, w, "Font set name", &mut set.name, "e.g. My Laptop Set", Input::Text, t);
                if r.changed() {
                    prefs_changed = true;
                }
                if button(ui, Btn::Danger, None, "Delete", true, t) {
                    delete_current = true;
                }
            });
        });
        if set.name != old_name {
            acrux.prefs.active_font_set = set.name.clone();
        }

        let (fc1, pc1) = font_slot_row(ui, "Body (UI & chat)", &mut set.sans, "Bundled Inter (or font name / .ttf path)", t);
        let (fc2, pc2) = font_slot_row(ui, "Headings (titles)", &mut set.display, "Follows Body (or Space Grotesk)", t);
        let (fc3, pc3) = font_slot_row(ui, "Code (mono & paths)", &mut set.mono, "Bundled JetBrains Mono", t);
        let (fc4, pc4) = font_slot_row(ui, "Extended characters", &mut set.extended, "Bundled Noto Sans SC", t);
        hint(ui, "Used for characters the fonts above don't include.", t);
        font_changed |= fc1 || fc2 || fc3 || fc4;
        prefs_changed |= pc1 || pc2 || pc3 || pc4;

        ui.add_space(4.0);
        row(ui, |ui| {
            if button(ui, Btn::Primary, None, "Apply font set", true, t) {
                apply_now = true;
            }
            let toggle_label = if picker_open { "Hide installed PC fonts" } else { "Pick from installed PC fonts…" };
            if button(ui, Btn::Secondary, None, toggle_label, true, t) {
                picker_open = !picker_open;
            }
        });
        hint(
            ui,
            "Leave any slot empty to keep the bundled face. Type a PC font family name (e.g. Iosevka, Segoe UI, Cascadia Code) or browse to a .ttf/.otf file.",
            t,
        );

        if picker_open {
            ui.add_space(4.0);
            field(ui, "Apply picked font to", t, |ui| {
                row(ui, |ui| {
                    for s in Slot::ALL {
                        if pill(ui, None, s.label(), target_slot == s, t) {
                            target_slot = s;
                        }
                    }
                });
            });
            input(
                ui,
                "Filter installed PC fonts",
                &mut filter,
                "Search installed fonts (e.g. Iosevka, Consolas, Segoe)…",
                Input::Text,
                t,
            );
            let families = font_sets::installed_families();
            let q = filter.trim().to_ascii_lowercase();
            let shown: Vec<&String> = families
                .iter()
                .filter(|name| q.is_empty() || name.to_ascii_lowercase().contains(&q))
                .take(24)
                .collect();
            if shown.is_empty() {
                hint(ui, "No installed PC fonts match that search.", t);
            } else {
                let target_field = match target_slot {
                    Slot::Sans => &mut set.sans,
                    Slot::Display => &mut set.display,
                    Slot::Mono => &mut set.mono,
                    Slot::Extended => &mut set.extended,
                };
                row(ui, |ui| {
                    for fam in shown {
                        let sel = target_field.eq_ignore_ascii_case(fam);
                        if pill(ui, None, fam, sel, t) {
                            *target_field = fam.clone();
                            apply_now = true;
                            prefs_changed = true;
                        }
                    }
                });
                if families.len() > 24 && q.is_empty() {
                    hint(ui, &format!("Showing first 24 of {} installed PC fonts — type above to filter.", families.len()), t);
                }
            }
        }
    });

    ui.data_mut(|d| {
        d.insert_temp(filter_id, filter);
        d.insert_temp(slot_id, target_slot);
        d.insert_temp(picker_open_id, picker_open);
    });

    if delete_current {
        acrux.prefs.font_sets.remove(idx);
        if let Some(first) = acrux.prefs.font_sets.first() {
            acrux.prefs.active_font_set = first.name.clone();
        } else {
            acrux.prefs.active_font_set.clear();
            acrux.prefs.font_mode = Some(FontMode::Orbit);
        }
        font_changed = true;
        prefs_changed = true;
    }
    if apply_now {
        font_changed = true;
        prefs_changed = true;
    }

    (font_changed, prefs_changed)
}

fn font_slot_row(ui: &mut Ui, label: &str, value: &mut String, placeholder: &str, t: &Tokens) -> (bool, bool) {
    let mut font_changed = false;
    let mut prefs_changed = false;
    field(ui, label, t, |ui| {
        let browse_w = button_width(ui, None, "Browse…");
        let clear_w = if value.is_empty() { 0.0 } else { button_width(ui, None, "Clear") + S2 };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(S2, S2);
            let w = (ui.available_width() - browse_w - clear_w - S2).max(100.0);
            let r = input_w(ui, w, label, value, placeholder, Input::Code, t);
            if r.changed() {
                prefs_changed = true;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                font_changed = true;
            }
            if button(ui, Btn::Secondary, None, "Browse…", true, t)
                && let Some(path) = font_sets::pick_font_file()
            {
                *value = path;
                font_changed = true;
                prefs_changed = true;
            }
            if !value.is_empty() && button(ui, Btn::Ghost, None, "Clear", true, t) {
                value.clear();
                font_changed = true;
                prefs_changed = true;
            }
        });
    });
    (font_changed, prefs_changed)
}
