//! Named user themes for Acrux. Stock themes stay pristine: editing a look option on one
//! forks it into a new entry with its own stable ID, palette and visual preferences.

use serde::{Deserialize, Serialize};

use super::Acrux;
use super::fx::Effects;
use super::look::LookPrefs;
use super::prefs::Prefs;
use crate::orbit::config::ThemeMode;
use crate::orbit::theme::{Schemes, Theme};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    pub base: ThemeMode,
    pub look: LookPrefs,
    pub palette: [String; 4],
    pub schemes: Schemes,
    pub per_agent_colors: bool,
    pub effects: Option<Effects>,
}

impl Default for CustomTheme {
    fn default() -> Self {
        let custom = Theme::load(ThemeMode::Custom);
        Self {
            id: String::new(),
            name: "New theme".into(),
            base: ThemeMode::Custom,
            look: LookPrefs::default(),
            palette: custom.custom_colours(),
            schemes: custom.schemes,
            per_agent_colors: true,
            effects: None,
        }
    }
}

impl CustomTheme {
    pub fn theme(&self) -> Theme {
        if self.base == ThemeMode::Custom {
            Theme::custom_values(&self.palette, &self.schemes)
                .unwrap_or_else(|_| Theme::load(ThemeMode::Custom))
        } else {
            Theme::load(self.base)
        }
    }
}

pub fn repair_custom_themes(prefs: &mut Prefs, legacy_mode: ThemeMode) {
    let mut i = 0;
    while i < prefs.custom_themes.len() {
        if prefs.custom_themes[i].id.is_empty()
            || prefs.custom_themes.iter().take(i).any(|p| p.id == prefs.custom_themes[i].id)
        {
            prefs.custom_themes[i].id = next_id(prefs);
        }
        let id = prefs.custom_themes[i].id.clone();
        let name = prefs.custom_themes[i].name.clone();
        prefs.custom_themes[i].name = unique_name(prefs, &name, Some(&id));
        i += 1;
    }
    if let Some(id) = prefs.active_custom_theme.as_deref() {
        if prefs.custom_themes.iter().any(|t| t.id == id) {
            return;
        }
        prefs.active_custom_theme = None;
    }
    if legacy_mode == ThemeMode::Custom
        || prefs.look != LookPrefs::default()
        || !prefs.per_agent_colors
        || prefs.effects.is_some()
    {
        let mut entry = CustomTheme::default();
        entry.base = legacy_mode;
        if legacy_mode != ThemeMode::Custom {
            entry.name = format!("{} custom", legacy_mode.label());
        } else {
            entry.name = "Custom".into();
        }
        entry.look = prefs.look.clone();
        entry.per_agent_colors = prefs.per_agent_colors;
        entry.effects = prefs.effects;
        let name = entry.name.clone();
        entry.name = unique_name(prefs, &name, None);
        entry.id = next_id(prefs);
        prefs.active_custom_theme = Some(entry.id.clone());
        prefs.custom_themes.push(entry);
    }
}

fn unique_name(prefs: &Prefs, wanted: &str, except_id: Option<&str>) -> String {
    let base = wanted.trim();
    let base = if base.is_empty() { "Custom theme" } else { base };
    let mut name = base.to_owned();
    let mut n = 2;
    while prefs
        .custom_themes
        .iter()
        .any(|t| t.name.eq_ignore_ascii_case(&name) && Some(t.id.as_str()) != except_id)
    {
        name = format!("{base} {n}");
        n += 1;
    }
    name
}

fn next_id(prefs: &Prefs) -> String {
    let mut n = prefs.custom_themes.len() + 1;
    loop {
        let id = format!("custom-{n}");
        if !prefs.custom_themes.iter().any(|t| t.id == id) {
            return id;
        }
        n += 1;
    }
}

impl Acrux {
    pub fn active_custom_theme(&self) -> Option<&CustomTheme> {
        let id = self.prefs.active_custom_theme.as_deref()?;
        self.prefs.custom_themes.iter().find(|t| t.id == id)
    }

    pub fn theme_display_name(&self) -> String {
        self.active_custom_theme()
            .map(|t| t.name.clone())
            .unwrap_or_else(|| self.theme.mode.label().to_owned())
    }

    pub fn sync_active_custom_theme(&mut self) {
        let Some(id) = self.prefs.active_custom_theme.clone() else { return };
        if let Some(t) = self.prefs.custom_themes.iter_mut().find(|t| t.id == id) {
            t.look = self.prefs.look.clone();
            t.per_agent_colors = self.prefs.per_agent_colors;
            t.effects = self.prefs.effects;
        }
    }

    pub fn select_stock_theme(&mut self, mode: ThemeMode) {
        let mode = if mode == ThemeMode::Custom { ThemeMode::Dark } else { mode };
        self.prefs.active_custom_theme = None;
        self.config.theme_mode = mode;
        self.prefs.look = LookPrefs::default();
        self.prefs.per_agent_colors = true;
        self.prefs.effects = None;
        self.prefs.fast_effects = false;
        self.reload_theme();
        self.apply_config();
        self.set_toast(format!("Theme: {}", mode.label()));
    }

    pub fn select_custom_theme(&mut self, id: &str) -> bool {
        let Some(t) = self.prefs.custom_themes.iter().find(|t| t.id == id).cloned() else {
            return false;
        };
        self.config.theme_mode = t.base;
        self.prefs.look = t.look;
        self.prefs.per_agent_colors = t.per_agent_colors;
        self.prefs.effects = t.effects;
        self.prefs.fast_effects = false;
        self.prefs.active_custom_theme = Some(t.id);
        self.reload_theme();
        self.apply_config();
        self.set_toast(format!("Theme: {}", t.name));
        true
    }

    pub fn create_custom_theme(&mut self, name: &str) -> String {
        let id = next_id(&self.prefs);
        let name = unique_name(&self.prefs, name, None);
        let palette_source = if self.theme.mode == ThemeMode::Custom {
            self.theme.custom_colours()
        } else {
            Theme::load(ThemeMode::Custom).custom_colours()
        };
        let schemes = if self.theme.mode == ThemeMode::Custom {
            self.theme.schemes.clone()
        } else {
            Theme::load(ThemeMode::Custom).schemes
        };
        self.prefs.custom_themes.push(CustomTheme {
            id: id.clone(),
            name,
            base: ThemeMode::Custom,
            look: self.prefs.look.clone(),
            palette: palette_source,
            schemes,
            per_agent_colors: self.prefs.per_agent_colors,
            effects: self.prefs.effects,
        });
        self.select_custom_theme(&id);
        id
    }

    pub fn fork_current_as_custom(&mut self) -> String {
        let id = next_id(&self.prefs);
        let base = self.theme.mode;
        let wanted = format!("{} custom", base.label());
        let name = unique_name(&self.prefs, &wanted, None);
        self.prefs.custom_themes.push(CustomTheme {
            id: id.clone(),
            name,
            base,
            look: self.prefs.look.clone(),
            palette: self.theme.custom_colours(),
            schemes: self.theme.schemes.clone(),
            per_agent_colors: self.prefs.per_agent_colors,
            effects: self.prefs.effects,
        });
        self.prefs.active_custom_theme = Some(id.clone());
        self.config.theme_mode = base;
        self.apply_config();
        id
    }

    pub fn rename_custom_theme(&mut self, id: &str, name: &str) {
        let unique = unique_name(&self.prefs, name, Some(id));
        if let Some(t) = self.prefs.custom_themes.iter_mut().find(|t| t.id == id) {
            t.name = unique;
            self.apply_config();
        }
    }

    pub fn cycle_theme(&mut self, step: i32) {
        let len = ThemeMode::ALL.len() + self.prefs.custom_themes.len();
        let pos = if let Some(id) = self.prefs.active_custom_theme.as_deref() {
            self.prefs
                .custom_themes
                .iter()
                .position(|t| t.id == id)
                .map(|i| ThemeMode::ALL.len() + i)
        } else {
            ThemeMode::ALL.iter().position(|m| *m == self.theme.mode)
        }
        .unwrap_or(0) as i32;
        let next = (pos + step).rem_euclid(len as i32) as usize;
        if next < ThemeMode::ALL.len() {
            self.select_stock_theme(ThemeMode::ALL[next]);
        } else {
            let id = self.prefs.custom_themes[next - ThemeMode::ALL.len()].id.clone();
            self.select_custom_theme(&id);
        }
    }

    pub fn apply_saved_custom_colours(
        &mut self,
        palette: &[String; 4],
        schemes: &Schemes,
    ) -> Result<(), String> {
        let Some(id) = self.prefs.active_custom_theme.clone() else {
            crate::orbit::theme::save_custom_colours(palette, schemes)?;
            return Ok(());
        };
        Theme::custom_values(palette, schemes)?;
        if let Some(t) = self.prefs.custom_themes.iter_mut().find(|t| t.id == id) {
            t.palette = palette.clone();
            t.schemes = schemes.clone();
        }
        self.reload_theme();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_theme_palette_and_names_survive_prefs_roundtrip() {
        let mut entry = CustomTheme::default();
        entry.id = "custom-1".into();
        entry.name = "Mine".into();
        entry.palette = ["#101010", "#202020", "#306090", "#f0f0f0"].map(str::to_owned);
        entry.schemes[0][1] = "#123456".into();
        let rendered = entry.theme();
        assert_eq!(rendered.custom_colours(), entry.palette);
        assert_eq!(rendered.schemes, entry.schemes);

        let mut prefs = Prefs::default();
        prefs.custom_themes = vec![entry.clone(), CustomTheme { id: "custom-2".into(), ..entry }];
        prefs.active_custom_theme = Some("custom-2".into());
        repair_custom_themes(&mut prefs, ThemeMode::Dark);
        assert_ne!(prefs.custom_themes[0].name, prefs.custom_themes[1].name);
        let text = toml::to_string(&prefs).unwrap();
        let back: Prefs = toml::from_str(&text).unwrap();
        assert_eq!(back.custom_themes.len(), 2);
        assert_eq!(back.active_custom_theme.as_deref(), Some("custom-2"));
    }
}
