//! [`UserPalette`]: the user's machine-wide colour palette (chezmoi), mapped onto egui's
//! [`Visuals`] and the theme's role keys.
//!
//! chezmoi generates `~/.config/<app>/theme.toml` from `.chezmoidata/theme.toml`: one
//! `name = "#rrggbb"` line per palette colour. UI roles (`accent`, `danger`, ...) map to palette
//! names through [`DEFAULT_ROLES`]; the file can override one with `role.accent = "light_cyan"`.
//! A missing file, missing names or bad lines never fail: [`FALLBACK`] (compiled in, matching
//! the current theme) fills the gaps, and problems come back as one warning.
//!
//! Two outputs, both applied in `main.rs` (and by `examples/screenshot.rs`):
//! * [`UserPalette::visuals`]: egui's visuals (panels, windows, widgets, selection), so plain
//!   egui widgets and the theme's [`Palette`](crate::theme::Palette) references follow it.
//! * [`UserPalette::under`]: the role keys (`keys::ACCENT`, `PRIMARY`, `SUCCESS`, ...) and the
//!   focus/popup keys in palette colours, with the config's own `theme` merged on top.
//!
//! Precedence: `Theme::default()` < palette < `theme` in the config.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use egui::style::WidgetVisuals;
use egui::{Color32, CornerRadius, Stroke, Visuals};
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::name::Name;
use crate::theme::{Color, StyleSpec, Theme, ThemeMode, keys};

/// UI role → palette name.
pub const DEFAULT_ROLES: &[(&str, &str)] = &[
    ("bg", "bg"),
    ("text", "fg"),
    ("text_muted", "light_gray"),
    ("border", "gray"),
    ("accent", "primary2"),
    ("accent_strong", "light_blue"),
    ("selection", "primbg"),
    ("info", "secondary"),
    ("success", "light_green"),
    ("warning", "light_yellow"),
    ("danger", "light_red"),
    ("fatal", "light_purple"),
];

/// Role → colour used when the file or a name is missing (the chezmoi "blue" theme).
pub const FALLBACK: &[(&str, [u8; 3])] = &[
    ("bg", [0x1f, 0x20, 0x23]),
    ("text", [0xe2, 0xe9, 0xff]),
    ("text_muted", [0x99, 0x9e, 0xab]),
    ("border", [0x51, 0x55, 0x61]),
    ("accent", [0x28, 0x87, 0xed]),
    ("accent_strong", [0x7a, 0x97, 0xfb]),
    ("selection", [0x24, 0x23, 0x6a]),
    ("info", [0x36, 0xbd, 0xd8]),
    ("success", [0x4c, 0xb8, 0x6a]),
    ("warning", [0xbe, 0x9a, 0x2a]),
    ("danger", [0xed, 0x76, 0x65]),
    ("fatal", [0xd1, 0x79, 0xca]),
];

/// Minimum contrast for text colours derived from the palette (WCAG AA body text).
const MIN_TEXT_CONTRAST: f32 = 4.5;

/// Palette colours by name plus role overrides, as read from the file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPalette {
    pub colors: BTreeMap<String, Color32>,
    /// `role.<role> = "<name>"` lines.
    pub roles: BTreeMap<String, String>,
    /// Where the palette came from; `None` means compiled-in fallbacks only.
    pub source: Option<PathBuf>,
}

/// Colours derived from the roles. Surfaces step from `bg` towards `text`, so the same code
/// works for dark and light palettes.
#[derive(Debug, Clone, Copy)]
struct Tokens {
    dark: bool,
    bg: Color32,
    /// Striped rows, subtle wells.
    surface: Color32,
    /// Popups, code.
    raised: Color32,
    /// Buttons at rest (a step above `raised`, so they show on popups too).
    control: Color32,
    hover: Color32,
    /// Text fields (darker than `bg` on dark palettes, lighter on light ones).
    sunken: Color32,
    border: Color32,
    border_strong: Color32,
    text: Color32,
    text_strong: Color32,
    muted: Color32,
    /// Accent as a fill (buttons, focus rings) and as text (contrast-checked).
    accent: Color32,
    accent_text: Color32,
    on_accent: Color32,
    link: Color32,
    selection: Color32,
    selection_text: Color32,
    info: Color32,
    success: Color32,
    warning: Color32,
    danger: Color32,
    fatal: Color32,
}

impl UserPalette {
    /// `%USERPROFILE%\.config\<app>\theme.toml` (or `$HOME/.config/<app>/theme.toml`).
    pub fn user_path(app: &str) -> Option<PathBuf> {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
        Some(PathBuf::from(home).join(".config").join(app).join("theme.toml"))
    }

    /// The user's palette for `app`. A missing file is not an error (fallbacks apply).
    pub fn load_user(app: &str) -> (UserPalette, Option<AppError>) {
        let installed = (app == crate::APP_ID)
            .then(crate::config_dir)
            .flatten()
            .map(|path| path.join("theme.toml"));
        let chezmoi = Self::user_path(app).filter(|path| path.exists());
        match chezmoi.or(installed) {
            Some(path) if path.exists() => Self::load(&path),
            _ => (UserPalette::default(), None),
        }
    }

    /// Read a palette file. Unreadable files and bad lines become one warning.
    pub fn load(path: &Path) -> (UserPalette, Option<AppError>) {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let (mut palette, problems) = Self::parse(&text);
                palette.source = Some(path.to_path_buf());
                (palette, warning(path, problems))
            }
            Err(error) => {
                let problem = format!("can't read it: {error}");
                (UserPalette::default(), warning(path, vec![problem]))
            }
        }
    }

    /// Parse `name = "#rrggbb"` / `role.<role> = "<name>"` lines; `#` starts a comment line.
    /// Returns the palette and a list of problems (bad lines, unknown role targets).
    pub fn parse(text: &str) -> (UserPalette, Vec<String>) {
        let mut palette = UserPalette::default();
        let mut problems = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parsed = line.split_once('=').and_then(|(key, value)| {
                let value = value.trim().strip_prefix('"')?.strip_suffix('"')?;
                Some((key.trim(), value))
            });
            let Some((key, value)) = parsed else {
                problems.push(format!("line {}: expected `name = \"value\"`", number + 1));
                continue;
            };
            if let Some(role) = key.strip_prefix("role.") {
                palette.roles.insert(role.to_owned(), value.to_owned());
            } else if let Some(color) = parse_hex(value) {
                palette.colors.insert(key.to_owned(), color);
            } else {
                problems.push(format!("line {}: `{value}` is not a #rrggbb colour", number + 1));
            }
        }
        for (role, name) in &palette.roles {
            if !palette.colors.contains_key(name) {
                problems.push(format!("role.{role} names `{name}`, which isn't in the palette"));
            }
        }
        (palette, problems)
    }

    /// The colour for a UI role: override → default mapping → compiled-in fallback. Black only
    /// for a role that is in none of them.
    pub fn role(&self, role: &str) -> Color32 {
        let name = self
            .roles
            .get(role)
            .map(String::as_str)
            .or_else(|| DEFAULT_ROLES.iter().find(|(r, _)| *r == role).map(|(_, n)| *n));
        name.and_then(|name| self.colors.get(name).copied())
            .or_else(|| {
                let fallback = FALLBACK.iter().find(|(r, _)| *r == role);
                fallback.map(|(_, [r, g, b])| Color32::from_rgb(*r, *g, *b))
            })
            .unwrap_or(Color32::BLACK)
    }

    /// Whether the background is dark (decides egui's base visuals and the theme mode).
    pub fn is_dark(&self) -> bool {
        // Below this relative luminance white text contrasts more than black.
        luminance(self.role("bg")) < 0.179
    }

    /// The theme mode that matches the palette.
    pub fn mode(&self) -> ThemeMode {
        if self.is_dark() { ThemeMode::Dark } else { ThemeMode::Light }
    }

    fn tokens(&self) -> Tokens {
        let dark = self.is_dark();
        let bg = self.role("bg");
        let text = self.role("text");
        let away = if dark { Color32::BLACK } else { Color32::WHITE };
        let raised = mix(bg, text, 0.06);
        let accent = self.role("accent");
        let selection = mix(self.role("selection"), accent, 0.4);
        // Status colours are used as text on popups and tints, so check them on `raised`.
        let status = |role: &str| ensure(self.role(role), raised, MIN_TEXT_CONTRAST);
        Tokens {
            dark,
            bg,
            surface: mix(bg, text, 0.04),
            raised,
            control: mix(bg, text, 0.12),
            hover: mix(bg, text, 0.2),
            sunken: mix(bg, away, if dark { 0.35 } else { 0.7 }),
            border: self.role("border"),
            border_strong: mix(self.role("border"), self.role("text_muted"), 0.5),
            text,
            text_strong: mix(text, if dark { Color32::WHITE } else { Color32::BLACK }, 0.5),
            muted: ensure(self.role("text_muted"), bg, MIN_TEXT_CONTRAST),
            accent,
            accent_text: ensure(accent, raised, MIN_TEXT_CONTRAST),
            on_accent: most_readable(accent, [text, mix(bg, away, 0.6)]),
            link: ensure(self.role("accent_strong"), bg, MIN_TEXT_CONTRAST),
            selection,
            selection_text: most_readable(selection, [text, mix(bg, away, 0.6)]),
            info: status("info"),
            success: status("success"),
            warning: status("warning"),
            danger: status("danger"),
            fatal: status("fatal"),
        }
    }

    /// egui visuals in palette colours, based on egui's dark or light visuals. Install them for
    /// the matching egui theme (`App::with_visuals` does).
    pub fn visuals(&self) -> Visuals {
        let t = self.tokens();
        let mut v = if t.dark { Visuals::dark() } else { Visuals::light() };
        v.panel_fill = t.bg;
        v.window_fill = t.raised;
        v.window_stroke = Stroke::new(1.0, t.border);
        v.extreme_bg_color = t.sunken;
        v.text_edit_bg_color = Some(t.sunken);
        v.faint_bg_color = t.surface;
        v.code_bg_color = t.raised;
        v.hyperlink_color = t.link;
        v.warn_fg_color = t.warning;
        v.error_fg_color = t.danger;
        v.override_text_color = None;
        v.weak_text_color = Some(t.muted);
        // Selected buttons/labels use `selection.stroke` as their text colour, and focused text
        // fields as their outline, so it must read on the selection fill.
        v.selection.bg_fill = t.selection;
        v.selection.stroke = Stroke::new(1.0, t.selection_text);

        let widget = |weak_bg_fill, bg_fill, stroke: Stroke, fg| WidgetVisuals {
            weak_bg_fill,
            bg_fill,
            bg_stroke: stroke,
            fg_stroke: Stroke::new(1.0, fg),
            corner_radius: CornerRadius::same(4),
            expansion: 0.0,
        };
        let line = |color| Stroke::new(1.0, color);
        let pressed = mix(t.hover, t.accent, 0.3);
        // weak_bg_fill: button backgrounds; bg_fill: checkboxes, slider rails, scroll handles.
        v.widgets.noninteractive = widget(t.bg, t.bg, line(t.border), t.text);
        v.widgets.inactive = widget(t.control, mix(t.control, t.text, 0.06), Stroke::NONE, t.text);
        v.widgets.hovered = widget(t.hover, t.hover, line(t.border_strong), t.text_strong);
        v.widgets.active = widget(pressed, pressed, line(t.accent), t.text_strong);
        v.widgets.open = widget(t.hover, t.control, line(t.border), t.text);
        v
    }

    /// Role keys plus the framework keys that need palette colours (focus border, popup
    /// severities). Plain keys (`text`, `block`, ...) keep their `Palette` references and follow
    /// [`UserPalette::visuals`].
    pub fn styles(&self) -> Theme {
        let t = self.tokens();
        let fg = |color: Color32| StyleSpec::new().fg(rgb(color));
        // Role style: text colour, tint fill and border, so components can draw chips with it.
        let role = |text: Color32, color: Color32| {
            fg(text).bg(rgb(mix(t.bg, color, 0.2))).border(rgb(color), 1.0)
        };
        let base = Theme::default();
        let patch = |key: Name, patch: StyleSpec| base.exact(key).unwrap_or_default().patch(patch);

        let mut theme = Theme::empty()
            .with(keys::ACCENT, fg(t.accent_text).bg(rgb(t.accent)).border(rgb(t.accent), 1.0))
            .with(keys::ACCENT_STRONG, fg(t.link))
            .with(keys::PRIMARY, fg(t.on_accent).bg(rgb(t.accent)).radius(4.0))
            .with(keys::SELECTION, fg(t.selection_text).bg(rgb(t.selection)))
            .with(keys::INFO, role(t.info, t.info))
            .with(keys::SUCCESS, role(t.success, t.success))
            .with(keys::WARNING, role(t.warning, t.warning))
            .with(keys::DANGER, role(t.danger, t.danger))
            .with(
                keys::BLOCK_FOCUSED,
                patch(keys::BLOCK_FOCUSED, StyleSpec::new().border(rgb(t.accent), 1.5)),
            );
        let levels = [
            ("", t.danger, 1.5),
            (".info", t.info, 1.5),
            (".warning", t.warning, 1.5),
            (".fatal", t.fatal, 3.0),
        ];
        for (suffix, color, width) in levels {
            let popup = Name::new(&format!("{}{suffix}", keys::POPUP.as_str()));
            let title = Name::new(&format!("{}{suffix}", keys::POPUP_TITLE.as_str()));
            theme.set(popup, patch(popup, StyleSpec::new().border(rgb(color), width)));
            theme.set(title, patch(title, fg(color)));
        }
        theme.mode = self.mode();
        theme
    }

    /// The palette styles with `overrides` (a config's `theme`) merged on top. The mode is the
    /// palette's unless the overrides pick `Dark` or `Light` themselves.
    pub fn under(&self, overrides: &Theme) -> Theme {
        let mut theme = self.styles();
        theme.merge(overrides);
        if overrides.mode == ThemeMode::System {
            theme.mode = self.mode();
        }
        theme
    }
}

fn rgb(color: Color32) -> Color {
    Color::rgb(color.r(), color.g(), color.b())
}

fn parse_hex(value: &str) -> Option<Color32> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some(Color32::from_rgb(channel(0)?, channel(2)?, channel(4)?))
}

/// `a` moved towards `b` by `t` (0..=1), per sRGB channel.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}

/// WCAG relative luminance.
fn luminance(color: Color32) -> f32 {
    let linear = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

/// WCAG contrast ratio (1..=21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `fg` pushed away from `bg` (lighter on dark, darker on light) until it reaches `min`.
fn ensure(mut fg: Color32, bg: Color32, min: f32) -> Color32 {
    let target = if luminance(bg) < 0.179 { Color32::WHITE } else { Color32::BLACK };
    for _ in 0..20 {
        if contrast(fg, bg) >= min {
            break;
        }
        fg = mix(fg, target, 0.1);
    }
    fg
}

/// The candidate with the most contrast on `fill`.
fn most_readable(fill: Color32, candidates: [Color32; 2]) -> Color32 {
    let [a, b] = candidates;
    if contrast(a, fill) >= contrast(b, fill) { a } else { b }
}

fn warning(path: &Path, problems: Vec<String>) -> Option<AppError> {
    if problems.is_empty() {
        return None;
    }
    let mut error =
        AppError::msg(format!("theme palette {}: some entries ignored", path.display())).warning();
    for problem in problems {
        error = error.cause(problem);
    }
    Some(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colours_roles_and_problems() {
        let text = "# comment\nfg = \"#E2E9FF\"\nlight_cyan = \"#06b1ce\"\n\
                    role.accent = \"light_cyan\"\nrole.text = \"nope\"\nbroken line\nx = \"red\"\n";
        let (palette, problems) = UserPalette::parse(text);
        assert_eq!(palette.role("accent"), Color32::from_rgb(0x06, 0xb1, 0xce));
        // `text` points at a missing name: falls back to the compiled-in colour.
        assert_eq!(palette.role("text"), Color32::from_rgb(0xe2, 0xe9, 0xff));
        assert_eq!(problems.len(), 3, "{problems:?}");
    }

    #[test]
    fn fallbacks_cover_every_role_and_key() {
        let palette = UserPalette::default();
        for (role, _) in DEFAULT_ROLES {
            assert!(FALLBACK.iter().any(|(r, _)| r == role), "{role} has no fallback");
        }
        assert!(palette.is_dark());
        let theme = palette.under(&Theme::empty());
        assert_eq!(theme.mode, ThemeMode::Dark);
        assert!(matches!(theme.get("popup.title.warning").fg, Some(Color::Rgba(_))));
        // The popup keeps its default box; only the border colour comes from the palette.
        assert_eq!(theme.get(keys::POPUP).radius, Theme::default().get(keys::POPUP).radius);
        assert!(matches!(theme.get(keys::PRIMARY).bg, Some(Color::Rgba(_))));
    }

    #[test]
    fn text_colours_are_readable() {
        let palette = UserPalette::default();
        let t = palette.tokens();
        for (name, fg, bg) in [
            ("muted", t.muted, t.bg),
            ("accent text", t.accent_text, t.raised),
            ("on accent", t.on_accent, t.accent),
            ("selection text", t.selection_text, t.selection),
            ("danger", t.danger, t.raised),
            ("warning", t.warning, t.raised),
        ] {
            assert!(contrast(fg, bg) >= 4.5, "{name}: {:.2}", contrast(fg, bg));
        }
    }

    #[test]
    fn light_palettes_get_light_visuals() {
        let (palette, problems) = UserPalette::parse("bg = \"#f5f5f0\"\nfg = \"#202124\"\n");
        assert!(problems.is_empty());
        assert!(!palette.is_dark());
        let visuals = palette.visuals();
        assert!(!visuals.dark_mode);
        assert_eq!(visuals.panel_fill, Color32::from_rgb(0xf5, 0xf5, 0xf0));
        // Text fields are lighter than the panel on a light palette.
        assert!(luminance(visuals.extreme_bg_color) > luminance(visuals.panel_fill));
    }

    #[test]
    fn the_default_config_does_not_hide_the_palette() {
        let palette = UserPalette::default();
        let theme = palette.under(&crate::config::Config::default().theme);
        assert_eq!(theme.get(keys::PRIMARY).bg, Some(rgb(palette.role("accent"))));
        let parsed = crate::config::Config::parse("(theme: (mode: Dark))").unwrap();
        assert!(parsed.theme.styles.is_empty(), "a file's theme lists overrides only");
    }

    #[test]
    fn config_mode_wins_over_the_palette() {
        let palette = UserPalette::default();
        let mut overrides = Theme::empty();
        overrides.mode = ThemeMode::Light;
        assert_eq!(palette.under(&overrides).mode, ThemeMode::Light);
    }
}
