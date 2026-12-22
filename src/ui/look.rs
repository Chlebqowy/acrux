//! Visual customisation preferences and resolved surface styling: theme shapes & effects,
//! easy visual overrides (corners, surface finish, border weight, sky backdrop, UI scale,
//! quick accent tint) and speech-bubble customisation.
//!
//! Every visual override defaults to `Theme`, so each built-in theme drives its own shapes
//! and effects out of the box (e.g. Paper's crisp 4 px corners, bold `#b25435` borders and
//! warm amber shadows vs Orbit's rounded cosmic glass) while letting the user override any
//! single dimension with one click in Settings > Look.

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::orbit::config::ThemeMode;
use crate::orbit::theme::parse_hex;

/// Corner geometry across cards, panels, controls, tabs, and popups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CornerStyle {
    /// Follow the active theme's own shape profile.
    #[default]
    Theme,
    /// Square corners, including focus outlines.
    Sharp,
    /// Crisp 4 px corners (dotfiles Paper standard).
    Crisp,
    /// Orbit's signature rounded glass (14 px cards, 20 px composer, 8 px controls).
    Rounded,
    /// Extra-soft pill geometry (18 px cards, 24 px composer).
    Soft,
}

impl CornerStyle {
    pub const ALL: [Self; 5] = [Self::Theme, Self::Sharp, Self::Crisp, Self::Rounded, Self::Soft];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Sharp => "Sharp",
            Self::Crisp => "Crisp (4 px)",
            Self::Rounded => "Rounded",
            Self::Soft => "Soft",
        }
    }
}

/// Panel and floating surface finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SurfaceFinish {
    /// Follow the active theme's surface effects.
    #[default]
    Theme,
    /// Frosted translucent glass with ribbons and sheen.
    Glass,
    /// Clean solid panels without glass ribbons, blobs, or sheen.
    Solid,
    /// Crisp framed parchment/sheet look with bold accent trim and offset shadow.
    Framed,
}

impl SurfaceFinish {
    pub const ALL: [Self; 4] = [Self::Theme, Self::Glass, Self::Solid, Self::Framed];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Glass => "Glass",
            Self::Solid => "Solid",
            Self::Framed => "Framed",
        }
    }
}

/// Panel, card, and control outline thickness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BorderWeight {
    /// Follow the active theme (Paper: 2 px, others: 1 px).
    #[default]
    Theme,
    /// 1 px hairline.
    Hairline,
    /// 2 px crisp frame.
    Bold,
    /// 3 px heavy frame.
    Heavy,
}

impl BorderWeight {
    pub const ALL: [Self; 4] = [Self::Theme, Self::Hairline, Self::Bold, Self::Heavy];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Hairline => "1 px",
            Self::Bold => "2 px",
            Self::Heavy => "3 px",
        }
    }
}

/// Intensity of the sky background behind panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SkyStyle {
    /// Active theme's sky balance.
    #[default]
    Theme,
    /// Stronger glows and nebula ribbons.
    Vivid,
    /// Quieter backdrop.
    Subtle,
    /// Soft colour mesh only (no nebula, stars, or grain).
    Minimal,
    /// Flat single background colour.
    Solid,
}

impl SkyStyle {
    pub const ALL: [Self; 5] = [Self::Theme, Self::Vivid, Self::Subtle, Self::Minimal, Self::Solid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Vivid => "Vivid",
            Self::Subtle => "Subtle",
            Self::Minimal => "Mesh only",
            Self::Solid => "Flat",
        }
    }
}

/// Interface scale as a percentage of the window's base zoom (multiplied with it).
///
/// Stored as whole percent in `prefs.toml`. Older builds saved one of four names (`s90`..`s120`);
/// those still load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct UiScale(pub u16);

impl UiScale {
    pub const MIN: u16 = 70;
    pub const MAX: u16 = 200;
    /// One stepper press.
    pub const STEP: u16 = 5;

    /// Clamps to the supported range and snaps to whole steps from `MIN`.
    pub fn new(percent: u16) -> Self {
        let clamped = percent.clamp(Self::MIN, Self::MAX);
        let steps = (clamped - Self::MIN + Self::STEP / 2) / Self::STEP;
        Self((Self::MIN + steps * Self::STEP).min(Self::MAX))
    }

    /// Moves by `steps` stepper presses (negative = smaller), clamped to the range.
    pub fn stepped(self, steps: i32) -> Self {
        let next = i32::from(self.0) + steps * i32::from(Self::STEP);
        Self::new(next.clamp(i32::from(Self::MIN), i32::from(Self::MAX)) as u16)
    }

    pub fn label(self) -> String {
        format!("{}%", self.0)
    }

    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.0
    }

    /// Maps a stored value: a percent number, or a legacy name like `s110`.
    fn from_stored(value: &StoredScale) -> Self {
        match value {
            StoredScale::Percent(p) => Self::new(*p),
            StoredScale::Legacy(name) => match name.as_str() {
                "s90" => Self::new(90),
                "s110" => Self::new(110),
                "s120" => Self::new(120),
                _ => Self::default(),
            },
        }
    }
}

impl Default for UiScale {
    fn default() -> Self {
        Self(100)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredScale {
    Percent(u16),
    Legacy(String),
}

impl<'de> Deserialize<'de> for UiScale {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        StoredScale::deserialize(deserializer).map(|v| Self::from_stored(&v))
    }
}

/// One-click accent colour override (overrides agent/theme accents without editing hex codes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccentPreset {
    #[default]
    Theme,
    Gold,
    Cyan,
    Ember,
    Violet,
    Emerald,
    PaperOrange,
    PaperBlue,
}

impl AccentPreset {
    pub const ALL: [Self; 8] = [
        Self::Theme,
        Self::Gold,
        Self::Cyan,
        Self::Ember,
        Self::Violet,
        Self::Emerald,
        Self::PaperOrange,
        Self::PaperBlue,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Gold => "Gold",
            Self::Cyan => "Cyan",
            Self::Ember => "Ember",
            Self::Violet => "Violet",
            Self::Emerald => "Emerald",
            Self::PaperOrange => "Rust",
            Self::PaperBlue => "Cobalt",
        }
    }

    /// 4-stop ramp when this preset overrides the theme's accent.
    pub fn ramp(self) -> Option<[(u8, u8, u8); 4]> {
        let h = |v: u32| ((v >> 16) as u8, (v >> 8) as u8, v as u8);
        match self {
            Self::Theme => None,
            Self::Gold => Some([h(0xffe29a), h(0xffc24b), h(0xff9a3d), h(0xff7a59)]),
            Self::Cyan => Some([h(0x7fe3ff), h(0x36bdd8), h(0x3f8cff), h(0x6b6bff)]),
            Self::Ember => Some([h(0xffd08a), h(0xf0a35e), h(0xef7a6b), h(0xe0609a)]),
            Self::Violet => Some([h(0xf0b3ff), h(0xc084fc), h(0xe879c9), h(0xff8fb1)]),
            Self::Emerald => Some([h(0xa7f3d0), h(0x34d399), h(0x22c1c3), h(0x3aa0d8)]),
            Self::PaperOrange => Some([h(0xef8528), h(0xb25435), h(0x8a4526), h(0x2892ef)]),
            Self::PaperBlue => Some([h(0x5eb4ff), h(0x2892ef), h(0x1a5d99), h(0xef8528)]),
        }
    }

    /// Swatch preview colour.
    pub fn swatch(self) -> Option<Color32> {
        let [_, b, _, _] = self.ramp()?;
        Some(Color32::from_rgb(b.0, b.1, b.2))
    }
}

/// Geometry of the user's speech bubble in the conversation stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BubbleShape {
    /// Follow the active theme (Orbit: Chat, Black Hole: Card, Paper: Sharp with trim).
    #[default]
    Theme,
    /// Classic speech bubble with a tucked bottom tail corner (`18 18 6 18`).
    Chat,
    /// Soft pill (`20 20 20 20`).
    Pill,
    /// Clean rounded card (`10 10 10 10`).
    Card,
    /// Crisp 4 px framed box (Paper dotfiles aesthetic).
    Sharp,
    /// Minimal accent bar with subtle wash.
    Minimal,
}

impl BubbleShape {
    pub const ALL: [Self; 6] = [Self::Theme, Self::Chat, Self::Pill, Self::Card, Self::Sharp, Self::Minimal];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Chat => "Chat",
            Self::Pill => "Pill",
            Self::Card => "Card",
            Self::Sharp => "Sharp",
            Self::Minimal => "Minimal",
        }
    }
}

/// Fill and border treatment of the user's speech bubble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BubbleStyle {
    /// Follow the active theme (Orbit: cosmic indigo gradient, Paper: warm charcoal pill with orange/rust trim).
    #[default]
    Theme,
    /// 135° gradient.
    Gradient,
    /// Matches the active agent's fill gradient.
    Agent,
    /// Soft translucent tint with a border and theme body text.
    Soft,
    /// Crisp outline only, with theme body text.
    Outlined,
    /// Flat solid fill.
    Solid,
}

impl BubbleStyle {
    pub const ALL: [Self; 6] = [Self::Theme, Self::Gradient, Self::Agent, Self::Soft, Self::Outlined, Self::Solid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Gradient => "Gradient",
            Self::Agent => "Agent",
            Self::Soft => "Soft glass",
            Self::Outlined => "Outlined",
            Self::Solid => "Solid",
        }
    }
}

/// Horizontal placement of the user's speech bubble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BubbleAlign {
    #[default]
    Right,
    Left,
    Full,
}

impl BubbleAlign {
    pub const ALL: [Self; 3] = [Self::Right, Self::Left, Self::Full];

    pub fn label(self) -> &'static str {
        match self {
            Self::Right => "Right",
            Self::Left => "Left",
            Self::Full => "Full width",
        }
    }
}

/// Quick one-click speech bubble colour swatches `(label, hex)`.
pub const BUBBLE_SWATCHES: [(&str, &str); 8] = [
    ("Theme", ""),
    ("Indigo", "#4f46e5"),
    ("Slate", "#6f6b60"),
    ("Rust", "#b25435"),
    ("Amber", "#d97706"),
    ("Cobalt", "#1a5d99"),
    ("Emerald", "#1c7c54"),
    ("Plum", "#7d3fbf"),
];

/// Speech-bubble preferences saved in `prefs.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BubblePrefs {
    pub shape: BubbleShape,
    pub style: BubbleStyle,
    pub align: BubbleAlign,
    /// Optional `#rrggbb` override for the bubble colour; empty = theme default.
    pub color: String,
}

impl BubblePrefs {
    pub fn parsed_color(&self) -> Option<Color32> {
        let (r, g, b) = parse_hex(&self.color)?;
        Some(Color32::from_rgb(r, g, b))
    }

    pub fn is_default(&self) -> bool {
        self.shape == BubbleShape::Theme
            && self.style == BubbleStyle::Theme
            && self.align == BubbleAlign::Right
            && self.color.trim().is_empty()
    }
}

/// All visual customisation preferences saved in `prefs.toml` (separate from fonts).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LookPrefs {
    pub corners: CornerStyle,
    pub surface: SurfaceFinish,
    pub border: BorderWeight,
    pub sky: SkyStyle,
    pub accent: AccentPreset,
    pub ui_scale: UiScale,
    pub bubble: BubblePrefs,
}

impl LookPrefs {
    /// True when any visual override differs from the pure theme default.
    pub fn has_overrides(&self) -> bool {
        self.corners != CornerStyle::Theme
            || self.surface != SurfaceFinish::Theme
            || self.border != BorderWeight::Theme
            || self.sky != SkyStyle::Theme
            || self.accent != AccentPreset::Theme
            || self.ui_scale != UiScale::default()
    }

    /// Resets shape/surface/sky/accent/scale overrides back to theme defaults (keeps speech bubble).
    pub fn reset_overrides(&mut self) {
        self.corners = CornerStyle::Theme;
        self.surface = SurfaceFinish::Theme;
        self.border = BorderWeight::Theme;
        self.sky = SkyStyle::Theme;
        self.accent = AccentPreset::Theme;
        self.ui_scale = UiScale::default();
    }
}

/// Resolved, numeric, smoothly-interpolated shape and surface tokens carried in [`super::style::Tokens`]
/// and [`super::fx::Tokens`]. Derived from `(ThemeMode, &LookPrefs)` and lerped during theme fades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceStyle {
    /// Cards, popovers, tool cards, work surfaces (Orbit: 14, Paper: 4).
    pub card_radius: f32,
    /// Small controls, buttons, inputs, agent tiles (Orbit: 8, Paper: 4).
    pub ctrl_radius: f32,
    /// Composer outer container radius (Orbit: 20, Paper: 4).
    pub composer_radius: f32,
    /// 0.0 = pills use `ctrl_radius` (Paper crisp 4 px), 1.0 = full half-height capsule.
    pub pill_roundness: f32,
    /// Modal sheet top corners (Orbit: 22, Paper: 6).
    pub sheet_radius: f32,
    /// Primary structural/active border width in points (Orbit: 1.0, Paper: 2.0).
    pub border_width: f32,
    /// Secondary hairline/card border width in points (Orbit: 1.0, Paper: 1.5).
    pub border_subtle: f32,
    /// Glass decoration multiplier (1.0 = full theme ribbons/sheen/blobs, 0.0 = flat/matte/paper).
    pub glass_strength: f32,
    /// Directional offset for elevation shadows (Paper: `[-3.0, 3.0]`, Orbit: `[0.0, 6.0]`).
    pub shadow_offset: [f32; 2],
    /// Optional shadow colour tint (Paper: warm amber `#ffaa00`).
    pub shadow_tint: Option<Color32>,
    /// Paper/dotfiles diagonal accent trim & high-contrast frame cues.
    pub paper_trim: bool,
    /// Resolved speech bubble shape (never `Theme`).
    pub bubble_shape: BubbleShape,
    /// Resolved speech bubble style (never `Theme`).
    pub bubble_style: BubbleStyle,
    /// Resolved speech bubble alignment.
    pub bubble_align: BubbleAlign,
    /// Optional user-chosen speech bubble colour.
    pub bubble_color: Option<Color32>,
}

impl SurfaceStyle {
    /// Theme-native shape & effect profile (before user overrides).
    pub fn for_theme(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                card_radius: 14.0,
                ctrl_radius: 8.0,
                composer_radius: 20.0,
                pill_roundness: 1.0,
                sheet_radius: 22.0,
                border_width: 1.0,
                border_subtle: 1.0,
                glass_strength: 1.0,
                shadow_offset: [0.0, 6.0],
                shadow_tint: None,
                paper_trim: false,
                bubble_shape: BubbleShape::Chat,
                bubble_style: BubbleStyle::Gradient,
                bubble_align: BubbleAlign::Right,
                bubble_color: None,
            },
            ThemeMode::BlackHole => Self {
                card_radius: 8.0,
                ctrl_radius: 6.0,
                composer_radius: 12.0,
                pill_roundness: 0.55,
                sheet_radius: 14.0,
                border_width: 1.0,
                border_subtle: 1.0,
                glass_strength: 0.45,
                shadow_offset: [0.0, 4.0],
                shadow_tint: None,
                paper_trim: false,
                bubble_shape: BubbleShape::Card,
                bubble_style: BubbleStyle::Gradient,
                bubble_align: BubbleAlign::Right,
                bubble_color: None,
            },
            ThemeMode::Slate => Self {
                card_radius: 10.0,
                ctrl_radius: 6.0,
                composer_radius: 14.0,
                pill_roundness: 0.7,
                sheet_radius: 16.0,
                border_width: 1.0,
                border_subtle: 1.0,
                glass_strength: 0.55,
                shadow_offset: [0.0, 5.0],
                shadow_tint: None,
                paper_trim: false,
                bubble_shape: BubbleShape::Chat,
                bubble_style: BubbleStyle::Gradient,
                bubble_align: BubbleAlign::Right,
                bubble_color: None,
            },
            ThemeMode::Light => Self {
                card_radius: 14.0,
                ctrl_radius: 8.0,
                composer_radius: 20.0,
                pill_roundness: 1.0,
                sheet_radius: 22.0,
                border_width: 1.0,
                border_subtle: 1.0,
                glass_strength: 0.95,
                shadow_offset: [0.0, 6.0],
                shadow_tint: None,
                paper_trim: false,
                bubble_shape: BubbleShape::Chat,
                bubble_style: BubbleStyle::Gradient,
                bubble_align: BubbleAlign::Right,
                bubble_color: None,
            },
            ThemeMode::LightColor => Self {
                card_radius: 16.0,
                ctrl_radius: 10.0,
                composer_radius: 22.0,
                pill_roundness: 1.0,
                sheet_radius: 24.0,
                border_width: 1.0,
                border_subtle: 1.0,
                glass_strength: 1.15,
                shadow_offset: [0.0, 8.0],
                shadow_tint: None,
                paper_trim: false,
                bubble_shape: BubbleShape::Chat,
                bubble_style: BubbleStyle::Gradient,
                bubble_align: BubbleAlign::Right,
                bubble_color: None,
            },
            // Chlebqowy/dotfiles Laptop branch: 4 px corners, bold #b25435 borders,
            // translucent warm parchment without neon glass blobs/sheen, warm amber (-3, 3) shadow.
            ThemeMode::Laptop => Self {
                card_radius: 4.0,
                ctrl_radius: 4.0,
                composer_radius: 4.0,
                pill_roundness: 0.0,
                sheet_radius: 6.0,
                border_width: 2.0,
                border_subtle: 1.5,
                glass_strength: 0.0,
                shadow_offset: [-3.0, 3.0],
                shadow_tint: Some(Color32::from_rgba_unmultiplied(0xff, 0xaa, 0x00, 0x55)),
                paper_trim: true,
                bubble_shape: BubbleShape::Sharp,
                bubble_style: BubbleStyle::Solid,
                bubble_align: BubbleAlign::Right,
                bubble_color: None,
            },
            ThemeMode::Custom => Self {
                card_radius: 12.0,
                ctrl_radius: 8.0,
                composer_radius: 16.0,
                pill_roundness: 0.85,
                sheet_radius: 18.0,
                border_width: 1.0,
                border_subtle: 1.0,
                glass_strength: 0.75,
                shadow_offset: [0.0, 6.0],
                shadow_tint: None,
                paper_trim: false,
                bubble_shape: BubbleShape::Chat,
                bubble_style: BubbleStyle::Gradient,
                bubble_align: BubbleAlign::Right,
                bubble_color: None,
            },
        }
    }

    /// Theme profile combined with the user's explicit visual overrides.
    pub fn resolve(mode: ThemeMode, look: &LookPrefs) -> Self {
        let mut s = Self::for_theme(mode);
        match look.corners {
            CornerStyle::Theme => {}
            CornerStyle::Sharp => {
                s.card_radius = 0.0;
                s.ctrl_radius = 0.0;
                s.composer_radius = 0.0;
                s.pill_roundness = 0.0;
                s.sheet_radius = 0.0;
            }
            CornerStyle::Crisp => {
                s.card_radius = 4.0;
                s.ctrl_radius = 4.0;
                s.composer_radius = 4.0;
                s.pill_roundness = 0.0;
                s.sheet_radius = 6.0;
            }
            CornerStyle::Rounded => {
                s.card_radius = 14.0;
                s.ctrl_radius = 8.0;
                s.composer_radius = 20.0;
                s.pill_roundness = 0.0;
                s.sheet_radius = 22.0;
            }
            CornerStyle::Soft => {
                s.card_radius = 18.0;
                s.ctrl_radius = 12.0;
                s.composer_radius = 24.0;
                s.pill_roundness = 1.0;
                s.sheet_radius = 26.0;
            }
        }
        match look.surface {
            SurfaceFinish::Theme => {}
            SurfaceFinish::Glass => {
                s.glass_strength = 1.0;
                s.paper_trim = false;
                if mode == ThemeMode::Laptop {
                    s.shadow_tint = None;
                    s.shadow_offset = [0.0, 6.0];
                }
            }
            SurfaceFinish::Solid => {
                s.glass_strength = 0.0;
                s.paper_trim = false;
            }
            SurfaceFinish::Framed => {
                s.glass_strength = 0.0;
                s.paper_trim = true;
                if look.border == BorderWeight::Theme {
                    s.border_width = s.border_width.max(2.0);
                    s.border_subtle = s.border_subtle.max(1.5);
                }
                s.shadow_offset = [-3.0, 3.0];
                if s.shadow_tint.is_none() {
                    s.shadow_tint = Some(Color32::from_rgba_unmultiplied(0xff, 0xaa, 0x00, 0x45));
                }
            }
        }
        match look.border {
            BorderWeight::Theme => {}
            BorderWeight::Hairline => {
                s.border_width = 1.0;
                s.border_subtle = 1.0;
            }
            BorderWeight::Bold => {
                s.border_width = 2.0;
                s.border_subtle = 1.5;
            }
            BorderWeight::Heavy => {
                s.border_width = 3.0;
                s.border_subtle = 2.0;
            }
        }
        if look.bubble.shape != BubbleShape::Theme {
            s.bubble_shape = look.bubble.shape;
        } else if look.corners != CornerStyle::Theme {
            // Let the bubble inherit the selected card corners.
            s.bubble_shape = BubbleShape::Theme;
        }
        if look.bubble.style != BubbleStyle::Theme {
            s.bubble_style = look.bubble.style;
        }
        s.bubble_align = look.bubble.align;
        s.bubble_color = look.bubble.parsed_color();
        s
    }

    /// List rows, a step rounder than small controls (Orbit: 12).
    pub fn row_radius(self) -> f32 {
        self.ctrl_radius * 1.5
    }

    /// Avatars, icon tiles and large buttons (Orbit: 10).
    pub fn tile_radius(self) -> f32 {
        self.ctrl_radius * 1.25
    }

    /// Corner radius for a pill-like widget of height `h` (capsule when `pill_roundness == 1`,
    /// `ctrl_radius` when `0`).
    pub fn pill_radius(self, height: f32) -> f32 {
        let cap = height * 0.5;
        self.ctrl_radius + (cap - self.ctrl_radius) * self.pill_roundness
    }

    /// Smoothly interpolates numeric shape parameters between two themes.
    pub fn lerp(self, to: Self, t: f32) -> Self {
        let f = |a: f32, b: f32| a + (b - a) * t;
        let shadow_tint = match (self.shadow_tint, to.shadow_tint) {
            (Some(a), Some(b)) => Some(a.lerp_to_gamma(b, t)),
            (Some(a), None) => Some(a.gamma_multiply(1.0 - t)),
            (None, Some(b)) => Some(b.gamma_multiply(t)),
            (None, None) => None,
        };
        let late = if t < 0.5 { self } else { to };
        Self {
            card_radius: f(self.card_radius, to.card_radius),
            ctrl_radius: f(self.ctrl_radius, to.ctrl_radius),
            composer_radius: f(self.composer_radius, to.composer_radius),
            pill_roundness: f(self.pill_roundness, to.pill_roundness),
            sheet_radius: f(self.sheet_radius, to.sheet_radius),
            border_width: f(self.border_width, to.border_width),
            border_subtle: f(self.border_subtle, to.border_subtle),
            glass_strength: f(self.glass_strength, to.glass_strength),
            shadow_offset: [f(self.shadow_offset[0], to.shadow_offset[0]), f(self.shadow_offset[1], to.shadow_offset[1])],
            shadow_tint,
            paper_trim: late.paper_trim,
            bubble_shape: late.bubble_shape,
            bubble_style: late.bubble_style,
            bubble_align: to.bubble_align,
            bubble_color: to.bubble_color,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_scale_steps_clamps_and_snaps() {
        assert_eq!(UiScale::default(), UiScale(100));
        assert_eq!(UiScale::new(1), UiScale(UiScale::MIN));
        assert_eq!(UiScale::new(999), UiScale(UiScale::MAX));
        assert_eq!(UiScale::new(93), UiScale(95));
        assert_eq!(UiScale::default().stepped(1), UiScale(105));
        assert_eq!(UiScale(UiScale::MAX).stepped(1), UiScale(UiScale::MAX));
        assert_eq!(UiScale(UiScale::MIN).stepped(-3), UiScale(UiScale::MIN));
        assert_eq!(UiScale(150).label(), "150%");
        assert!((UiScale(125).factor() - 1.25).abs() < f32::EPSILON);
    }

    #[test]
    fn ui_scale_loads_percent_and_legacy_names() {
        let load = |text: &str| toml::from_str::<LookPrefs>(text).unwrap().ui_scale;
        assert_eq!(load("ui_scale = 135"), UiScale(135));
        assert_eq!(load("ui_scale = \"s110\""), UiScale(110));
        assert_eq!(load("ui_scale = \"s90\""), UiScale(90));
        assert_eq!(load("ui_scale = \"s120\""), UiScale(120));
        assert_eq!(load("ui_scale = \"bogus\""), UiScale::default());
        assert_eq!(load(""), UiScale::default());
    }

    #[test]
    fn paper_theme_uses_dotfiles_shapes_and_shadows() {
        let paper = SurfaceStyle::for_theme(ThemeMode::Laptop);
        assert_eq!(paper.card_radius, 4.0);
        assert_eq!(paper.ctrl_radius, 4.0);
        assert_eq!(paper.composer_radius, 4.0);
        assert_eq!(paper.pill_radius(32.0), 4.0);
        assert_eq!(paper.border_width, 2.0);
        assert_eq!(paper.shadow_offset, [-3.0, 3.0]);
        assert!(paper.paper_trim);
        assert_eq!(paper.bubble_shape, BubbleShape::Sharp);

        let orbit = SurfaceStyle::for_theme(ThemeMode::Dark);
        assert_eq!(orbit.card_radius, 14.0);
        assert_eq!(orbit.pill_radius(32.0), 16.0);
        assert_eq!(orbit.border_width, 1.0);
        assert!(!orbit.paper_trim);
        assert_eq!(orbit.bubble_shape, BubbleShape::Chat);
    }

    #[test]
    fn corner_presets_reach_controls_and_panels() {
        let resolve = |corners| SurfaceStyle::resolve(ThemeMode::Dark, &LookPrefs { corners, ..Default::default() });
        let sharp = resolve(CornerStyle::Sharp);
        assert_eq!([sharp.card_radius, sharp.ctrl_radius, sharp.composer_radius, sharp.sheet_radius, sharp.pill_radius(32.0)], [0.0; 5]);
        assert_eq!(sharp.bubble_shape, BubbleShape::Theme);
        let rounded = resolve(CornerStyle::Rounded);
        let soft = resolve(CornerStyle::Soft);
        assert_eq!(rounded.pill_radius(32.0), 8.0);
        assert_eq!(soft.pill_radius(32.0), 16.0);
        assert!(rounded.ctrl_radius < soft.ctrl_radius);
        assert!(rounded.composer_radius < soft.composer_radius);
    }

    #[test]
    fn user_overrides_layer_cleanly_over_theme_profile() {
        let mut prefs = LookPrefs::default();
        assert!(!prefs.has_overrides());
        prefs.corners = CornerStyle::Rounded;
        prefs.border = BorderWeight::Hairline;
        prefs.bubble.shape = BubbleShape::Pill;
        prefs.bubble.color = "#2892ef".to_owned();
        assert!(prefs.has_overrides());

        let resolved = SurfaceStyle::resolve(ThemeMode::Laptop, &prefs);
        assert_eq!(resolved.card_radius, 14.0);
        assert_eq!(resolved.border_width, 1.0);
        assert_eq!(resolved.bubble_shape, BubbleShape::Pill);
        assert_eq!(resolved.bubble_color, Some(Color32::from_rgb(0x28, 0x92, 0xef)));
    }
}
