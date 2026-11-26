//! [`Theme`]: named styles with dotted fallback, on top of egui's dark/light visuals.
//!
//! Look-ups fall back by dropping the last dotted segment: `popup.title.error` →
//! `popup.title` → `popup` → `StyleSpec::default()`. So you can style a whole family with one
//! key and override single members.
//!
//! Every [`StyleSpec`] field is optional; unset fields use egui's current visuals. Colors can
//! name a [`Palette`] entry instead of a fixed value, so the default theme follows dark and
//! light mode without hard-coding a single color.

use std::collections::BTreeMap;
use std::fmt;

use egui::{Color32, FontFamily, FontId, RichText, TextStyle, Visuals};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::name::Name;

/// Theme keys used by the framework itself. Components can use any other keys.
pub mod keys {
    use crate::name::Name;

    /// Fill behind the whole layout.
    pub const BACKGROUND: Name = Name::from_static("background");
    /// Default text style for components.
    pub const TEXT: Name = Name::from_static("text");
    /// Secondary text.
    pub const TEXT_DIM: Name = Name::from_static("text.dim");
    /// Block box (fill, border, radius), its title, and the patch applied while focused.
    pub const BLOCK: Name = Name::from_static("block");
    pub const BLOCK_TITLE: Name = Name::from_static("block.title");
    pub const BLOCK_FOCUSED: Name = Name::from_static("block.focused");
    /// Error popup box. `popup.info`/`.warning`/`.error`/`.fatal` are patches over it.
    pub const POPUP: Name = Name::from_static("popup");
    /// Popup title; `popup.title.<severity>` patches it.
    pub const POPUP_TITLE: Name = Name::from_static("popup.title");
    pub const POPUP_MESSAGE: Name = Name::from_static("popup.message");
    /// Secondary popup text (causes, origin, hints).
    pub const POPUP_DETAIL: Name = Name::from_static("popup.detail");
    /// Backdrop painted behind a modal popup (`bg`).
    pub const POPUP_BACKDROP: Name = Name::from_static("popup.backdrop");
    /// Placeholder drawn where a component failed to draw.
    pub const RENDER_FAILED: Name = Name::from_static("render.failed");
    /// Outlines and labels of the layout debug overlay.
    pub const DEBUG: Name = Name::from_static("debug");

    // Role keys. The user's chezmoi palette (`src/palette.rs`) fills them; components use
    // these instead of fixed colours. Status roles carry `fg` (text), `bg` (a tint for chips)
    // and `border`.
    /// `fg`: accent as readable text; `bg`/`border`: the accent itself (fills, rings).
    pub const ACCENT: Name = Name::from_static("accent");
    /// A brighter accent for text (links, highlighted values).
    pub const ACCENT_STRONG: Name = Name::from_static("accent.strong");
    /// The one filled primary button: `bg` accent, `fg` readable on it. See `StyleSpec::button`.
    pub const PRIMARY: Name = Name::from_static("primary");
    /// Selected rows/items: `bg` fill, `fg` text on it.
    pub const SELECTION: Name = Name::from_static("selection");
    pub const INFO: Name = Name::from_static("info");
    pub const SUCCESS: Name = Name::from_static("success");
    pub const WARNING: Name = Name::from_static("warning");
    pub const DANGER: Name = Name::from_static("danger");
}

/// A color from egui's current [`Visuals`], so it follows dark/light mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Palette {
    Text,
    Strong,
    Weak,
    Panel,
    Window,
    Faint,
    Extreme,
    Code,
    Border,
    Selection,
    SelectionText,
    Hyperlink,
    Warn,
    Error,
    Transparent,
}

impl Palette {
    const ALL: [Palette; 15] = [
        Palette::Text,
        Palette::Strong,
        Palette::Weak,
        Palette::Panel,
        Palette::Window,
        Palette::Faint,
        Palette::Extreme,
        Palette::Code,
        Palette::Border,
        Palette::Selection,
        Palette::SelectionText,
        Palette::Hyperlink,
        Palette::Warn,
        Palette::Error,
        Palette::Transparent,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Palette::Text => "text",
            Palette::Strong => "strong",
            Palette::Weak => "weak",
            Palette::Panel => "panel",
            Palette::Window => "window",
            Palette::Faint => "faint",
            Palette::Extreme => "extreme",
            Palette::Code => "code",
            Palette::Border => "border",
            Palette::Selection => "selection",
            Palette::SelectionText => "selection_text",
            Palette::Hyperlink => "hyperlink",
            Palette::Warn => "warn",
            Palette::Error => "error",
            Palette::Transparent => "transparent",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|entry| entry.name().eq_ignore_ascii_case(name))
    }

    pub fn resolve(self, visuals: &Visuals) -> Color32 {
        match self {
            Palette::Text => visuals.text_color(),
            Palette::Strong => visuals.strong_text_color(),
            Palette::Weak => visuals.weak_text_color(),
            Palette::Panel => visuals.panel_fill,
            Palette::Window => visuals.window_fill,
            Palette::Faint => visuals.faint_bg_color,
            Palette::Extreme => visuals.extreme_bg_color,
            Palette::Code => visuals.code_bg_color,
            Palette::Border => visuals.widgets.noninteractive.bg_stroke.color,
            Palette::Selection => visuals.selection.bg_fill,
            Palette::SelectionText => visuals.selection.stroke.color,
            Palette::Hyperlink => visuals.hyperlink_color,
            Palette::Warn => visuals.warn_fg_color,
            Palette::Error => visuals.error_fg_color,
            Palette::Transparent => Color32::TRANSPARENT,
        }
    }
}

/// A fixed color or a [`Palette`] entry. In config files: `"#rrggbb"`, `"#rrggbbaa"` or a
/// palette name such as `"weak"` or `"error"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    /// Unmultiplied red, green, blue, alpha.
    Rgba([u8; 4]),
    Visual(Palette),
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color::Rgba([r, g, b, 255])
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color::Rgba([r, g, b, a])
    }

    /// The same color with alpha multiplied by `factor` (`0..=1`). Palette colors are resolved
    /// first, so this needs the visuals.
    pub fn faded(self, factor: f32, visuals: &Visuals) -> Color32 {
        self.resolve(visuals).gamma_multiply(factor.clamp(0.0, 1.0))
    }

    /// Parse `#rgb`, `#rrggbb`, `#rrggbbaa` (the `#` is optional) or a palette name.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(entry) = Palette::from_name(text) {
            return Some(Color::Visual(entry));
        }
        let hex = text.strip_prefix('#').unwrap_or(text);
        if !hex.is_ascii() {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        let nibble = |i: usize| u8::from_str_radix(hex.get(i..=i)?, 16).ok().map(|v| v * 17);
        match hex.len() {
            3 => Some(Color::rgb(nibble(0)?, nibble(1)?, nibble(2)?)),
            6 => Some(Color::rgb(byte(0)?, byte(2)?, byte(4)?)),
            8 => Some(Color::rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            _ => None,
        }
    }

    pub fn resolve(self, visuals: &Visuals) -> Color32 {
        match self {
            Color::Rgba([r, g, b, a]) => Color32::from_rgba_unmultiplied(r, g, b, a),
            Color::Visual(entry) => entry.resolve(visuals),
        }
    }
}

impl From<Palette> for Color {
    fn from(entry: Palette) -> Self {
        Color::Visual(entry)
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Color::Rgba([r, g, b, 255]) => write!(f, "#{r:02x}{g:02x}{b:02x}"),
            Color::Rgba([r, g, b, a]) => write!(f, "#{r:02x}{g:02x}{b:02x}{a:02x}"),
            Color::Visual(entry) => f.write_str(entry.name()),
        }
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Color::parse(&text).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "invalid color {text:?}: expected \"#rrggbb\", \"#rrggbbaa\" or a palette name"
            ))
        })
    }
}

/// One named style. Unset fields fall back to egui's visuals (or to whatever the drawing code
/// uses as its default).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleSpec {
    /// Text and foreground color.
    pub fg: Option<Color>,
    /// Fill.
    pub bg: Option<Color>,
    pub border: Option<Color>,
    /// Border width in points.
    pub border_width: Option<f32>,
    /// Corner radius in points.
    pub radius: Option<f32>,
    /// Font size in points.
    pub size: Option<f32>,
    pub monospace: Option<bool>,
    /// egui's "strong" text (brighter color).
    pub strong: Option<bool>,
    pub italics: Option<bool>,
    pub underline: Option<bool>,
}

impl StyleSpec {
    pub const fn new() -> Self {
        StyleSpec {
            fg: None,
            bg: None,
            border: None,
            border_width: None,
            radius: None,
            size: None,
            monospace: None,
            strong: None,
            italics: None,
            underline: None,
        }
    }

    pub const fn fg(mut self, color: Color) -> Self {
        self.fg = Some(color);
        self
    }

    pub const fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self
    }

    pub const fn border(mut self, color: Color, width: f32) -> Self {
        self.border = Some(color);
        self.border_width = Some(width);
        self
    }

    pub const fn radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }

    pub const fn size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    pub const fn monospace(mut self) -> Self {
        self.monospace = Some(true);
        self
    }

    pub const fn strong(mut self) -> Self {
        self.strong = Some(true);
        self
    }

    pub const fn italics(mut self) -> Self {
        self.italics = Some(true);
        self
    }

    /// `self` with every field that `patch` sets replaced.
    pub fn patch(self, patch: StyleSpec) -> Self {
        StyleSpec {
            fg: patch.fg.or(self.fg),
            bg: patch.bg.or(self.bg),
            border: patch.border.or(self.border),
            border_width: patch.border_width.or(self.border_width),
            radius: patch.radius.or(self.radius),
            size: patch.size.or(self.size),
            monospace: patch.monospace.or(self.monospace),
            strong: patch.strong.or(self.strong),
            italics: patch.italics.or(self.italics),
            underline: patch.underline.or(self.underline),
        }
    }

    pub fn fg_or(&self, visuals: &Visuals, default: Palette) -> Color32 {
        self.fg.unwrap_or(Color::Visual(default)).resolve(visuals)
    }

    pub fn bg_or(&self, visuals: &Visuals, default: Palette) -> Color32 {
        self.bg.unwrap_or(Color::Visual(default)).resolve(visuals)
    }

    pub fn border_or(&self, visuals: &Visuals, default: Palette) -> Color32 {
        self.border.unwrap_or(Color::Visual(default)).resolve(visuals)
    }

    /// The font: `size`/`monospace` over egui's body font.
    pub fn font(&self, style: &egui::Style) -> FontId {
        let body = TextStyle::Body.resolve(style);
        let family =
            if self.monospace == Some(true) { FontFamily::Monospace } else { body.family.clone() };
        FontId::new(self.size.unwrap_or(body.size), family)
    }

    /// `text` as egui rich text in this style (for labels and buttons). `bg` is not applied.
    pub fn rich(&self, text: impl Into<String>, style: &egui::Style) -> RichText {
        let mut rich = RichText::new(text).font(self.font(style));
        if let Some(color) = self.fg {
            rich = rich.color(color.resolve(&style.visuals));
        }
        if self.strong == Some(true) {
            rich = rich.strong();
        }
        if self.italics == Some(true) {
            rich = rich.italics();
        }
        if self.underline == Some(true) {
            rich = rich.underline();
        }
        rich
    }

    /// A button in this style: `fg` text, `bg` fill, `border`, `radius`. For the primary
    /// action: `ui.add(cx.style(keys::PRIMARY).button("Start", ui.style()))`.
    pub fn button<'a>(&self, text: impl Into<String>, style: &egui::Style) -> egui::Button<'a> {
        let mut button = egui::Button::new(self.rich(text, style));
        if let Some(fill) = self.bg {
            button = button.fill(fill.resolve(&style.visuals));
        }
        if let Some(border) = self.border {
            let width = self.border_width.unwrap_or(1.0);
            button = button.stroke(egui::Stroke::new(width, border.resolve(&style.visuals)));
        }
        if let Some(radius) = self.radius {
            button = button.corner_radius(radius);
        }
        button
    }
}

/// egui's base visuals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    /// Follow the operating system.
    #[default]
    System,
    Dark,
    Light,
}

impl ThemeMode {
    pub fn preference(self) -> egui::ThemePreference {
        match self {
            ThemeMode::System => egui::ThemePreference::System,
            ThemeMode::Dark => egui::ThemePreference::Dark,
            ThemeMode::Light => egui::ThemePreference::Light,
        }
    }
}

/// Named styles plus the base visuals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub mode: ThemeMode,
    /// Empty when missing from a file (a theme in a config file lists overrides only).
    #[serde(default)]
    pub styles: BTreeMap<Name, StyleSpec>,
}

impl Default for Theme {
    fn default() -> Self {
        use Palette::*;
        let pal = Color::Visual;
        Theme::empty()
            .with(keys::BACKGROUND, StyleSpec::new().bg(pal(Panel)))
            .with(keys::TEXT, StyleSpec::new())
            .with(keys::TEXT_DIM, StyleSpec::new().fg(pal(Weak)))
            .with(keys::BLOCK, StyleSpec::new().bg(pal(Panel)).border(pal(Border), 1.0).radius(4.0))
            .with(keys::BLOCK_TITLE, StyleSpec::new().fg(pal(Strong)))
            .with(keys::BLOCK_FOCUSED, StyleSpec::new().border(pal(Selection), 1.5))
            .with(keys::POPUP, StyleSpec::new().bg(pal(Window)).border(pal(Error), 1.5).radius(6.0))
            .with("popup.info", StyleSpec::new().border(pal(Hyperlink), 1.5))
            .with("popup.warning", StyleSpec::new().border(pal(Warn), 1.5))
            .with("popup.fatal", StyleSpec::new().border(pal(Error), 3.0))
            .with(keys::POPUP_TITLE, StyleSpec::new().fg(pal(Error)).strong().size(16.0))
            .with("popup.title.info", StyleSpec::new().fg(pal(Hyperlink)))
            .with("popup.title.warning", StyleSpec::new().fg(pal(Warn)))
            .with(keys::POPUP_MESSAGE, StyleSpec::new().fg(pal(Strong)))
            .with(keys::POPUP_DETAIL, StyleSpec::new().fg(pal(Weak)))
            .with(keys::POPUP_BACKDROP, StyleSpec::new().bg(Color::rgba(0, 0, 0, 120)))
            .with(keys::RENDER_FAILED, StyleSpec::new().fg(pal(Error)).border(pal(Error), 1.0))
            .with(keys::DEBUG, StyleSpec::new().fg(pal(Warn)).bg(Color::rgba(0, 0, 0, 160)))
            // Role keys without a palette (the palette replaces them with its own colours).
            .with(keys::ACCENT, StyleSpec::new().fg(pal(Hyperlink)).bg(pal(Selection)))
            .with(keys::PRIMARY, StyleSpec::new().fg(pal(SelectionText)).bg(pal(Selection)))
            .with(keys::SELECTION, StyleSpec::new().fg(pal(SelectionText)).bg(pal(Selection)))
            .with(keys::INFO, StyleSpec::new().fg(pal(Hyperlink)))
            .with(keys::SUCCESS, StyleSpec::new().fg(Color::rgb(0x4c, 0xb8, 0x6a)))
            .with(keys::WARNING, StyleSpec::new().fg(pal(Warn)))
            .with(keys::DANGER, StyleSpec::new().fg(pal(Error)))
    }
}

impl Theme {
    /// A theme with no styles at all.
    pub fn empty() -> Self {
        Theme { mode: ThemeMode::default(), styles: BTreeMap::new() }
    }

    /// The style for `key`, falling back along dotted prefixes, then to `StyleSpec::default()`.
    pub fn get(&self, key: impl AsRef<str>) -> StyleSpec {
        let mut name = key.as_ref();
        loop {
            if let Some(style) = self.styles.get(name) {
                return *style;
            }
            match name.rfind('.') {
                Some(dot) => name = &name[..dot],
                None => return StyleSpec::default(),
            }
        }
    }

    /// The style stored under exactly `key` (no fallback).
    pub fn exact(&self, key: impl AsRef<str>) -> Option<StyleSpec> {
        self.styles.get(key.as_ref()).copied()
    }

    /// `get(base)` with `exact(patch)` (if any) applied over it.
    pub fn patched(&self, base: impl AsRef<str>, patch: impl AsRef<str>) -> StyleSpec {
        let base = self.get(base);
        self.exact(patch).map_or(base, |patch| base.patch(patch))
    }

    pub fn set(&mut self, key: impl Into<Name>, style: StyleSpec) -> &mut Self {
        self.styles.insert(key.into(), style);
        self
    }

    pub fn with(mut self, key: impl Into<Name>, style: StyleSpec) -> Self {
        self.set(key, style);
        self
    }

    /// Copy every style of `other` over this theme (and its mode).
    pub fn merge(&mut self, other: &Theme) -> &mut Self {
        self.mode = other.mode;
        self.styles.extend(other.styles.iter().map(|(key, style)| (*key, *style)));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotted_fallback_and_patches() {
        let theme = Theme::empty()
            .with("a", StyleSpec::new().fg(Color::rgb(255, 0, 0)).radius(2.0))
            .with("a.focused", StyleSpec::new().fg(Color::rgb(0, 0, 255)));
        assert_eq!(theme.get("a.b.c").fg, Some(Color::rgb(255, 0, 0)));
        assert_eq!(theme.get("other"), StyleSpec::default());
        let patched = theme.patched("a", "a.focused");
        assert_eq!(patched.fg, Some(Color::rgb(0, 0, 255)));
        assert_eq!(patched.radius, Some(2.0));
    }

    #[test]
    fn colors_parse_and_print() {
        assert_eq!(Color::parse("#ff8000"), Some(Color::rgb(255, 128, 0)));
        assert_eq!(Color::parse("f80"), Some(Color::rgb(255, 136, 0)));
        assert_eq!(Color::parse("#00000080"), Some(Color::rgba(0, 0, 0, 128)));
        assert_eq!(Color::parse("Weak"), Some(Color::Visual(Palette::Weak)));
        assert_eq!(Color::parse("#12345"), None);
        assert_eq!(Color::parse("#ééé"), None);
        assert_eq!(Color::rgb(255, 128, 0).to_string(), "#ff8000");
        assert_eq!(Color::rgba(0, 0, 0, 128).to_string(), "#00000080");
        assert_eq!(Color::Visual(Palette::SelectionText).to_string(), "selection_text");
    }
}
