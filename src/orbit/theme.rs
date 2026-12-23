#![allow(dead_code)]
use crate::orbit::config::{AppConfig, ThemeMode};
use crate::orbit::backend::BackendKind;
/// Colour value (was `ratatui::style::Color` in Orbit Deck; only RGB is used).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    Rgb(u8, u8, u8),
}

impl Color {
    pub fn egui(self) -> egui::Color32 {
        let Color::Rgb(r, g, b) = self;
        egui::Color32::from_rgb(r, g, b)
    }

    pub fn rgb(self) -> (u8, u8, u8) {
        let Color::Rgb(r, g, b) = self;
        (r, g, b)
    }
}
use std::collections::HashMap;
use std::fs;

/// Default mapping from UI roles to chezmoi theme palette keys.
/// Users can override any role in `~/.config/acrux-ai/theme.toml` with e.g. `role.accent = "light_cyan"`.
pub const DEFAULT_ROLES: &[(&str, &str)] = &[
    ("bg", "bg"),
    ("text", "fg"),
    ("text_muted", "light_gray"),
    ("border_strong", "gray"),
    ("accent", "primary2"),
    ("accent_strong", "light_blue"),
    ("selection", "primbg"),
    ("info", "secondary"),
    ("success", "light_green"),
    ("warning", "light_yellow"),
    ("danger", "light_red"),
    ("purple", "light_purple"),
];

#[derive(Debug, Clone)]
pub struct Theme {
    pub mode: ThemeMode,
    pub source_note: String,

    // Surfaces (ordered from deepest base to raised)
    pub bg: Color,
    pub surface: Color,
    /// Surface used by the right inspector (a different hue of the engine's background mesh).
    pub surface_alt: Color,
    pub surface_raised: Color,
    pub surface_code: Color,
    pub surface_active: Color,

    // Borders & hairlines
    pub border: Color,
    pub border_strong: Color,

    // Text hierarchy (3 tiers, all >= 4.5:1 on bg)
    pub text: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_on_accent: Color,

    // Brand / accent (one accent family)
    pub primary1: Color,
    pub accent: Color,
    pub accent_strong: Color,
    pub accent_soft_bg: Color,

    // Semantic status colors (never for decoration)
    pub info: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub purple: Color,
    /// Violet used for the user's own messages.
    pub violet: Color,
    /// Plain blue tone for section headers / web tools.
    pub blue: Color,
    /// Active engine ramp (start, end); `accent` is the start colour.
    pub ramp: (Color, Color),
    /// Middle stop of the ramp (gradients run start -> mid -> end).
    pub ramp_mid: Color,
    /// Empty progress-bar track: dark, low-chroma tint of the ramp.
    pub bar_track: Color,
    /// Far end of the selected-row background gradient (starts at `surface_active`).
    pub surface_active_end: Color,
    /// Far end of the engine status segment gradient (starts at `accent`).
    pub accent_end: Color,

    // Diff & subtle status tints
    pub diff_add_bg: Color,
    pub diff_del_bg: Color,
    pub warn_bg: Color,
    pub danger_bg: Color,

    /// Custom theme only: each agent's own colours (see [`AgentScheme`]); empty = defaults.
    pub schemes: Schemes,
}

impl Theme {
    pub fn load(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::deep_space(),
            ThemeMode::BlackHole => Self::black_hole(),
            ThemeMode::Light => Self::light_paper_slate(),
            ThemeMode::LightColor => Self::light_color(),
            ThemeMode::Slate => Self::slate(),
            ThemeMode::Custom => Self::load_custom(),
            ThemeMode::Laptop => Self::laptop(),
        }
    }

    /// User-customisable theme (`~/.config/acrux-ai/custom-theme.toml`, available to all users).
    pub fn load_custom() -> Self {
        Self::custom_at(AppConfig::custom_theme_path())
    }

    fn custom_at(path: Option<std::path::PathBuf>) -> Self {
        let text = path.and_then(|p| fs::read_to_string(p).ok());
        Self::custom_from_text(text.as_deref())
    }

    pub fn custom_values(colours: &[String; 4], schemes: &Schemes) -> Result<Self, String> {
        let text = with_schemes(&with_custom_colours("", colours)?, schemes)?;
        Ok(Self::custom_from_text(Some(&text)))
    }

    fn custom_from_text(text: Option<&str>) -> Self {
        let mut theme = Self::load_toml_theme(
            ThemeMode::Custom,
            None,
            "custom (~/.config/acrux-ai/custom-theme.toml)",
            text,
        );
        if let Some(text) = text {
            theme.schemes = schemes_in(text);
        }
        theme
    }

    fn load_toml_theme(mode: ThemeMode, path_opt: Option<std::path::PathBuf>, fallback_note: &str, text_override: Option<&str>) -> Self {
        let mut palette: HashMap<String, (u8, u8, u8)> = HashMap::new();
        let mut role_overrides: HashMap<String, String> = HashMap::new();

        // Compiled-in neutral dark-gray / blue defaults
        let fallbacks: &[(&str, &str)] = &[
            ("bg", "#1F2023"),
            ("fg", "#E2E9FF"),
            ("gray", "#515561"),
            ("light_gray", "#999eab"),
            ("primary1", "#2b28ed"),
            ("primary2", "#2887ed"),
            ("primbg", "#24236a"),
            ("secondary", "#36bdd8"),
            ("light_blue", "#7a97fb"),
            ("dark_blue", "#3e55c8"),
            ("light_cyan", "#06b1ce"),
            ("light_green", "#4cb86a"),
            ("light_yellow", "#be9a2a"),
            ("light_red", "#ed7665"),
            ("light_purple", "#d179ca"),
        ];
        for (k, hex) in fallbacks {
            if let Some(rgb) = parse_hex(hex) {
                palette.insert((*k).to_string(), rgb);
            }
        }

        let mut source_note = fallback_note.to_string();
        let content = text_override.map(str::to_owned).or_else(|| {
            path_opt.as_ref().and_then(|path| fs::read_to_string(path).ok())
        });
        if let Some(content) = content
            && let Ok(table) = content.parse::<toml::Table>()
        {
            for (k, v) in &table {
                if let Some(s) = v.as_str() {
                    if let Some(rgb) = parse_hex(s) {
                        palette.insert(k.clone(), rgb);
                    }
                } else if k == "role"
                    && let Some(role_tbl) = v.as_table()
                {
                    for (rk, rv) in role_tbl {
                        if let Some(target) = rv.as_str() {
                            role_overrides.insert(rk.clone(), target.to_string());
                        }
                    }
                }
            }
            if text_override.is_none()
                && let Some(path) = &path_opt
            {
                source_note = format!("{} ({})", mode.label().to_ascii_lowercase(), path.display());
            }
        }

        let resolve = |role: &str, default_rgb: (u8, u8, u8)| -> (u8, u8, u8) {
            if let Some(override_key) = role_overrides.get(role) {
                if let Some(rgb) = parse_hex(override_key) {
                    return rgb;
                }
                if let Some(&rgb) = palette.get(override_key) {
                    return rgb;
                }
            }
            if let Some((_, key)) = DEFAULT_ROLES.iter().find(|(r, _)| *r == role)
                && let Some(&rgb) = palette.get(*key) {
                    return rgb;
                }
            default_rgb
        };

        let bg_rgb = resolve("bg", (0x1F, 0x20, 0x23));
        let text_rgb = resolve("text", (0xE2, 0xE9, 0xFF));
        let muted_rgb = resolve("text_muted", (0x99, 0x9E, 0xAB));
        let border_strong_rgb = resolve("border_strong", (0x51, 0x55, 0x61));
        let primary1_rgb = palette
            .get("primary1")
            .copied()
            .unwrap_or((0x2B, 0x28, 0xED));
        let accent_rgb = resolve("accent", (0x28, 0x87, 0xED));
        let accent_strong_rgb = resolve("accent_strong", (0x7A, 0x97, 0xFB));
        let info_rgb = resolve("info", (0x36, 0xBD, 0xD8));
        let success_rgb = resolve("success", (0x4C, 0xB8, 0x6A));
        let warning_rgb = resolve("warning", (0xBE, 0x9A, 0x2A));
        let danger_rgb = resolve("danger", (0xED, 0x76, 0x65));
        let purple_rgb = resolve("purple", (0xD1, 0x79, 0xCA));

        // Derived elevation surfaces (lighter than bg, never darker)
        let surface_rgb = resolve("surface", lighten(bg_rgb, 0.035));
        let surface_raised_rgb = lighten(bg_rgb, 0.068);
        let surface_code_rgb = lighten(bg_rgb, 0.048);
        let surface_active_rgb = blend(bg_rgb, accent_rgb, 0.22);
        let border_rgb = blend(bg_rgb, border_strong_rgb, 0.55);
        let text_secondary_rgb = blend(text_rgb, muted_rgb, 0.35);

        let text_on_accent_rgb = if contrast_ratio(accent_rgb, (0x12, 0x15, 0x1C))
            >= contrast_ratio(accent_rgb, (0xF2, 0xF5, 0xFC))
        {
            (0x12, 0x15, 0x1C)
        } else {
            (0xF2, 0xF5, 0xFC)
        };

        Self {
            mode,
            source_note,
            bg: rgb_color(bg_rgb),
            surface: rgb_color(surface_rgb),
            surface_alt: rgb_color(surface_rgb),
            surface_raised: rgb_color(surface_raised_rgb),
            surface_code: rgb_color(surface_code_rgb),
            surface_active: rgb_color(surface_active_rgb),
            border: rgb_color(border_rgb),
            border_strong: rgb_color(border_strong_rgb),
            text: rgb_color(text_rgb),
            text_secondary: rgb_color(text_secondary_rgb),
            text_muted: rgb_color(muted_rgb),
            text_on_accent: rgb_color(text_on_accent_rgb),
            primary1: rgb_color(primary1_rgb),
            accent: rgb_color(accent_rgb),
            accent_strong: rgb_color(accent_strong_rgb),
            accent_soft_bg: rgb_color(blend(bg_rgb, accent_rgb, 0.14)),
            info: rgb_color(info_rgb),
            success: rgb_color(success_rgb),
            warning: rgb_color(warning_rgb),
            danger: rgb_color(danger_rgb),
            purple: rgb_color(purple_rgb),
            violet: rgb_color(blend(accent_strong_rgb, purple_rgb, 0.5)),
            blue: rgb_color(accent_strong_rgb),
            ramp: (rgb_color(accent_rgb), rgb_color(info_rgb)),
            ramp_mid: rgb_color(blend(accent_rgb, info_rgb, 0.5)),
            bar_track: rgb_color(border_strong_rgb),
            surface_active_end: rgb_color(surface_active_rgb),
            accent_end: rgb_color(accent_rgb),
            diff_add_bg: rgb_color(blend(bg_rgb, success_rgb, 0.14)),
            diff_del_bg: rgb_color(blend(bg_rgb, danger_rgb, 0.14)),
            warn_bg: rgb_color(blend(bg_rgb, warning_rgb, 0.14)),
            danger_bg: rgb_color(blend(bg_rgb, danger_rgb, 0.16)),
            schemes: Schemes::default(),
        }
    }


    fn from_palette(mode: ThemeMode, note: &str, p: &Pal) -> Self {
        let c = rgb_color;
        let kind = BackendKind::Agy;
        Self {
            mode,
            source_note: note.to_string(),
            bg: c(p.bg),
            surface: c(p.surface),
            surface_alt: c(p.surface),
            surface_raised: c(p.raised),
            surface_code: c(p.code),
            surface_active: c(p.selection),
            border: c(blend(p.bg, p.border_strong, 0.5)),
            border_strong: c(p.border_strong),
            text: c(p.text),
            text_secondary: c(blend(p.text, p.muted, 0.5)),
            text_muted: c(p.muted),
            text_on_accent: c(if contrast_ratio(p.accent, p.text) >= contrast_ratio(p.accent, (0xF4, 0xF6, 0xFA)) {
                p.text
            } else {
                (0xF4, 0xF6, 0xFA)
            }),
            primary1: c(p.primary1),
            accent: c(p.accent),
            accent_strong: c(p.accent),
            accent_soft_bg: c(blend(p.bg, p.accent, 0.12)),
            info: c(p.info),
            success: c(p.success),
            warning: c(p.warning),
            danger: c(p.danger),
            purple: c(p.purple),
            violet: c(p.violet),
            blue: c(p.blue),
            ramp: engine_ramp(kind, mode),
            ramp_mid: engine_ramp_mid(kind, mode),
            bar_track: c(p.border_strong),
            surface_active_end: c(p.selection),
            accent_end: c(p.accent),
            diff_add_bg: c(blend(p.bg, p.success, 0.14)),
            diff_del_bg: c(blend(p.bg, p.danger, 0.14)),
            warn_bg: c(blend(p.bg, p.warning, 0.14)),
            danger_bg: c(blend(p.bg, p.danger, 0.16)),
            schemes: Schemes::default(),
        }
        .for_engine(kind)
    }

    /// "Dark": deep indigo/navy surfaces with per-engine gradient accents.
    pub fn deep_space() -> Self {
        Self::from_palette(
            ThemeMode::Dark,
            "deep space",
            &Pal {
                bg: (0x10, 0x12, 0x2B),
                surface: (0x16, 0x19, 0x39),
                raised: (0x1D, 0x21, 0x47),
                code: (0x14, 0x17, 0x34),
                selection: (0x1D, 0x21, 0x47),
                border_strong: (0x4A, 0x50, 0x88),
                text: (0xE4, 0xE8, 0xFF),
                muted: (0xA3, 0xAA, 0xD4),
                primary1: (0x3A, 0x3A, 0xE6),
                accent: (0x36, 0xBD, 0xD8),
                info: (0x36, 0xBD, 0xD8),
                success: (0x5A, 0xD0, 0x8A),
                warning: (0xF0, 0xB3, 0x5E),
                danger: (0xFF, 0x7A, 0x85),
                purple: (0xD1, 0x79, 0xCA),
                violet: (0x8F, 0x7D, 0xFF),
                blue: (0x7A, 0xA2, 0xFF),
            },
        )
    }

    /// "Black Hole" (Orbit mobile): pure black surfaces, the agent's colours only as accents.
    pub fn black_hole() -> Self {
        Self::from_palette(
            ThemeMode::BlackHole,
            "black hole",
            &Pal {
                bg: (0x00, 0x00, 0x00),
                surface: (0x05, 0x05, 0x08),
                raised: (0x0E, 0x0E, 0x14),
                code: (0x00, 0x00, 0x00),
                selection: (0x17, 0x17, 0x21),
                border_strong: (0x47, 0x47, 0x50),
                text: (0xF1, 0xF4, 0xFC),
                muted: (0x8D, 0x94, 0xAD),
                primary1: (0x3A, 0x3A, 0xE6),
                accent: (0x36, 0xBD, 0xD8),
                info: (0x36, 0xBD, 0xD8),
                success: (0x5A, 0xD0, 0x8A),
                warning: (0xF0, 0xB5, 0x4A),
                danger: (0xEF, 0x7B, 0x6B),
                purple: (0xD1, 0x79, 0xCA),
                violet: (0x8F, 0x7D, 0xFF),
                blue: (0x7A, 0xA2, 0xFF),
            },
        )
    }

    /// "Slate": dark gray-ish neutral theme similar to the chezmoi aesthetic (for all users).
    pub fn slate() -> Self {
        Self::from_palette(
            ThemeMode::Slate,
            "slate (dark gray)",
            &Pal {
                bg: (0x1E, 0x20, 0x24),
                surface: (0x24, 0x27, 0x2D),
                raised: (0x2B, 0x2F, 0x37),
                code: (0x18, 0x1A, 0x1E),
                selection: (0x2B, 0x30, 0x3D),
                border_strong: (0x54, 0x5A, 0x68),
                text: (0xE6, 0xEB, 0xF5),
                muted: (0x9C, 0xA3, 0xB5),
                primary1: (0x3A, 0x4E, 0xD8),
                accent: (0x36, 0xBD, 0xD8),
                info: (0x36, 0xBD, 0xD8),
                success: (0x5A, 0xD0, 0x8A),
                warning: (0xF0, 0xB3, 0x5E),
                danger: (0xFF, 0x7A, 0x85),
                purple: (0xDF, 0x8C, 0xDC),
                violet: (0x9E, 0x92, 0xFF),
                blue: (0x7A, 0xA2, 0xFF),
            },
        )
    }

    /// "Aurora Light": vibrant light colored theme mirroring the default Dark's multi-hue mesh
    /// with saturated luminous light values (all text >= 4.5:1 contrast).
    pub fn light_color() -> Self {
        Self::from_palette(
            ThemeMode::LightColor,
            "aurora light (colored)",
            &Pal {
                bg: (0xD2, 0xE6, 0xFF),
                surface: (0xDD, 0xEC, 0xFF),
                raised: (0xEA, 0xF3, 0xFF),
                code: (0xC6, 0xDD, 0xFA),
                selection: (0xBD, 0xD6, 0xF8),
                border_strong: (0x6B, 0x7F, 0xA8),
                text: (0x0F, 0x16, 0x2E),
                muted: (0x39, 0x44, 0x6B),
                primary1: (0x29, 0x44, 0xC4),
                accent: (0x08, 0x5C, 0x7A),
                info: (0x08, 0x5C, 0x7A),
                success: (0x10, 0x63, 0x35),
                warning: (0x78, 0x4B, 0x00),
                danger: (0xA8, 0x24, 0x22),
                purple: (0x69, 0x23, 0x82),
                violet: (0x4B, 0x36, 0xB8),
                blue: (0x16, 0x4C, 0xAE),
            },
        )
    }

    /// "Laptop": warm paper palette from the user's dotfiles (rice_standards.md), text >= 4.5:1.
    pub fn laptop() -> Self {
        let bg = (0xF3, 0xE6, 0xCA);
        let sel = (0xD8, 0xC1, 0xAD);
        Self::from_palette(
            ThemeMode::Laptop,
            "laptop (warm paper)",
            &Pal {
                bg,
                surface: (0xF3, 0xEA, 0xDA),
                raised: (0xF8, 0xF1, 0xE3),
                code: (0xEA, 0xDB, 0xBC),
                selection: blend(bg, sel, 0.45),
                border_strong: (0x6F, 0x6B, 0x60),
                text: (0x0A, 0x05, 0x0F),
                muted: (0x4F, 0x3F, 0x38),
                primary1: (0x1A, 0x5D, 0x99),
                accent: (0x8A, 0x45, 0x26),
                info: (0x1A, 0x66, 0x66),
                success: (0x2A, 0x6B, 0x2A),
                warning: (0x6B, 0x55, 0x00),
                danger: (0x93, 0x32, 0x32),
                purple: (0x93, 0x32, 0x93),
                violet: (0x32, 0x32, 0x93),
                blue: (0x1A, 0x5D, 0x99),
            },
        )
    }

    /// Soft, comfortable paper-slate light mode — zero pure `#ffffff` glare,
    /// all body/muted/semantic text >= 4.5:1 contrast on `#E7EBF2` and `#EFF2F7`.
    pub fn light_paper_slate() -> Self {
        let bg_rgb = (0xE7, 0xEB, 0xF2);
        let surface_rgb = (0xEF, 0xF2, 0xF7);
        let surface_raised_rgb = (0xF4, 0xF6, 0xFA);
        let surface_code_rgb = (0xE0, 0xE6, 0xF0);
        let surface_active_rgb = (0xD6, 0xDF, 0xEE);

        let border_rgb = (0xC5, 0xCE, 0xDE);
        let border_strong_rgb = (0x8F, 0x9D, 0xB3);

        let text_rgb = (0x1A, 0x21, 0x30);
        let text_secondary_rgb = (0x35, 0x41, 0x56);
        let text_muted_rgb = (0x4E, 0x5B, 0x73);

        let accent_rgb = (0x1D, 0x5B, 0xBD);
        let accent_strong_rgb = (0x16, 0x48, 0x99);
        let info_rgb = (0x0E, 0x6A, 0x80);
        let success_rgb = (0x1C, 0x69, 0x39);
        let warning_rgb = (0x85, 0x56, 0x00);
        let danger_rgb = (0xB0, 0x2B, 0x22);
        let purple_rgb = (0x6B, 0x33, 0x82);

        Self {
            mode: ThemeMode::Light,
            source_note: "paper-slate light".to_string(),
            bg: rgb_color(bg_rgb),
            surface: rgb_color(surface_rgb),
            surface_alt: rgb_color(surface_rgb),
            surface_raised: rgb_color(surface_raised_rgb),
            surface_code: rgb_color(surface_code_rgb),
            surface_active: rgb_color(surface_active_rgb),
            border: rgb_color(border_rgb),
            border_strong: rgb_color(border_strong_rgb),
            text: rgb_color(text_rgb),
            text_secondary: rgb_color(text_secondary_rgb),
            text_muted: rgb_color(text_muted_rgb),
            text_on_accent: rgb_color((0xF4, 0xF6, 0xFA)),
            primary1: rgb_color((0x36, 0x52, 0xC4)),
            accent: rgb_color(accent_rgb),
            accent_strong: rgb_color(accent_strong_rgb),
            accent_soft_bg: rgb_color(blend(bg_rgb, accent_rgb, 0.12)),
            info: rgb_color(info_rgb),
            success: rgb_color(success_rgb),
            warning: rgb_color(warning_rgb),
            danger: rgb_color(danger_rgb),
            purple: rgb_color(purple_rgb),
            violet: rgb_color((0x57, 0x45, 0xD0)),
            blue: rgb_color(accent_rgb),
            ramp: engine_ramp(BackendKind::Agy, ThemeMode::Light),
            ramp_mid: engine_ramp_mid(BackendKind::Agy, ThemeMode::Light),
            bar_track: rgb_color(border_strong_rgb),
            surface_active_end: rgb_color(surface_active_rgb),
            accent_end: rgb_color(accent_rgb),
            diff_add_bg: rgb_color(blend(bg_rgb, success_rgb, 0.13)),
            diff_del_bg: rgb_color(blend(bg_rgb, danger_rgb, 0.13)),
            warn_bg: rgb_color(blend(bg_rgb, warning_rgb, 0.12)),
            danger_bg: rgb_color(blend(bg_rgb, danger_rgb, 0.14)),
            schemes: Schemes::default(),
        }
    }

    pub fn color_to_rgb(c: Color, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
        let _ = fallback;
        c.rgb()
    }

    /// The breathing colour while the agent works (Meissa's composer hairline): a slow sine
    /// between the engine ramp's two ends, with no dip to a dark valley.
    /// Returns `(bg, fg_primary, fg_muted)` with guaranteed readable contrast.
    pub fn thinking_bar_colors(&self, tick: u64) -> (Color, Color, Color) {
        let a = Self::color_to_rgb(self.ramp.0, (0x36, 0xBD, 0xD8));
        let e = Self::color_to_rgb(self.ramp.1, a);

        // One full breath = 44 ticks (4.4 s at 100 ms a tick), ramp start -> ramp end -> start.
        let period = 44.0_f64;
        let phase = (tick as f64 / period) * std::f64::consts::TAU;
        let breath = (0.5 - 0.5 * phase.cos()) as f32;
        let bg_rgb = blend(a, e, breath);

        let dark_ink = (0x10, 0x13, 0x1A);
        let light_ink = (0xF4, 0xF7, 0xFF);
        let use_light = contrast_ratio(bg_rgb, light_ink) >= contrast_ratio(bg_rgb, dark_ink);
        let fg_rgb = if use_light { light_ink } else { dark_ink };
        let muted_rgb = blend(fg_rgb, bg_rgb, 0.24);

        (rgb_color(bg_rgb), rgb_color(fg_rgb), rgb_color(muted_rgb))
    }
}

struct Pal {
    bg: (u8, u8, u8),
    surface: (u8, u8, u8),
    raised: (u8, u8, u8),
    code: (u8, u8, u8),
    selection: (u8, u8, u8),
    border_strong: (u8, u8, u8),
    text: (u8, u8, u8),
    muted: (u8, u8, u8),
    primary1: (u8, u8, u8),
    accent: (u8, u8, u8),
    info: (u8, u8, u8),
    success: (u8, u8, u8),
    warning: (u8, u8, u8),
    danger: (u8, u8, u8),
    purple: (u8, u8, u8),
    violet: (u8, u8, u8),
    blue: (u8, u8, u8),
}

type Rgb = (u8, u8, u8);

/// Per-engine 3-stop ramp `(start, mid, end)`; light/laptop use darker variants (>= 4.5:1 text).
pub fn engine_ramp_stops(kind: BackendKind, mode: ThemeMode) -> (Rgb, Rgb, Rgb) {
    let two = |a: Rgb, b: Rgb| (a, blend(a, b, 0.5), b);
    match (mode, kind) {
        (ThemeMode::Dark | ThemeMode::BlackHole | ThemeMode::Slate | ThemeMode::Custom, BackendKind::Agy) => two((0x36, 0xBD, 0xD8), (0x4F, 0x8D, 0xFF)),
        (ThemeMode::Dark | ThemeMode::BlackHole | ThemeMode::Slate | ThemeMode::Custom, BackendKind::Claude) => two((0xF0, 0xA3, 0x5E), (0xEF, 0x7A, 0x6B)),
        (ThemeMode::Dark | ThemeMode::BlackHole | ThemeMode::Slate | ThemeMode::Custom, BackendKind::Local) => two((0x34, 0xD3, 0x99), (0x22, 0xC1, 0xC3)),
        (ThemeMode::Dark | ThemeMode::BlackHole | ThemeMode::Slate | ThemeMode::Custom, BackendKind::Codex) => two((0xC0, 0x84, 0xFC), (0xE8, 0x79, 0xC9)),
        (ThemeMode::Dark | ThemeMode::BlackHole | ThemeMode::Slate | ThemeMode::Custom, BackendKind::Kimi) => two((0xF5, 0xD0, 0x4A), (0xE8, 0xA8, 0x2E)),
        (ThemeMode::Light, BackendKind::Agy) => two((0x0A, 0x66, 0x7A), (0x1F, 0x4F, 0xC0)),
        (ThemeMode::Light, BackendKind::Claude) => two((0x95, 0x4A, 0x08), (0xA8, 0x3A, 0x2C)),
        (ThemeMode::Light, BackendKind::Local) => two((0x0F, 0x6B, 0x3E), (0x0B, 0x68, 0x6E)),
        (ThemeMode::Light, BackendKind::Codex) => two((0x6D, 0x28, 0xD9), (0x9A, 0x22, 0xA8)),
        (ThemeMode::Light, BackendKind::Kimi) => two((0x76, 0x50, 0x00), (0x7F, 0x56, 0x00)),
        (ThemeMode::LightColor, BackendKind::Agy) => two((0x06, 0x5A, 0x75), (0x17, 0x44, 0xB3)),
        (ThemeMode::LightColor, BackendKind::Claude) => two((0x8A, 0x3E, 0x05), (0x9C, 0x2C, 0x24)),
        (ThemeMode::LightColor, BackendKind::Local) => two((0x0B, 0x61, 0x36), (0x08, 0x5E, 0x66)),
        (ThemeMode::LightColor, BackendKind::Codex) => two((0x5F, 0x1F, 0xC4), (0x8D, 0x1A, 0x9B)),
        (ThemeMode::LightColor, BackendKind::Kimi) => two((0x78, 0x50, 0x00), (0x8A, 0x5A, 0x00)),
        (ThemeMode::Laptop, BackendKind::Agy) => two((0x1A, 0x5D, 0x99), (0x32, 0x45, 0x9E)),
        (ThemeMode::Laptop, BackendKind::Claude) => two((0x8A, 0x45, 0x26), (0x96, 0x38, 0x38)),
        (ThemeMode::Laptop, BackendKind::Local) => two((0x1A, 0x60, 0x48), (0x1A, 0x5F, 0x68)),
        (ThemeMode::Laptop, BackendKind::Codex) => two((0x86, 0x2A, 0x86), (0x93, 0x30, 0x5E)),
        (ThemeMode::Laptop, BackendKind::Kimi) => two((0x7A, 0x52, 0x00), (0x8A, 0x5A, 0x10)),
    }
}

/// The engine's three-hue background mesh (dark: deep tones, light: pastels, light-color: saturated).
pub fn engine_mesh(kind: BackendKind, mode: ThemeMode) -> [Rgb; 3] {
    let h = |s: u32| ((s >> 16) as u8, (s >> 8) as u8, s as u8);
    if mode == ThemeMode::LightColor {
        match kind {
            BackendKind::Agy => [h(0xc4ebff), h(0xd4dcff), h(0xe8d0ff)],
            BackendKind::Claude => [h(0xffdfc2), h(0xffd2e2), h(0xead2ff)],
            BackendKind::Local => [h(0xc2f5e2), h(0xc8eaff), h(0xd6dcff)],
            BackendKind::Codex => [h(0xe8ccff), h(0xffcee8), h(0xffd6dc)],
            BackendKind::Kimi => [h(0xffedb8), h(0xffe2ad), h(0xffd8bd)],
        }
    } else if mode.is_dark() {
        match kind {
            BackendKind::Agy => [h(0x0c1a3e), h(0x07303f), h(0x221358)],
            BackendKind::Claude => [h(0x2c0f33), h(0x3d1024), h(0x1d1346)],
            BackendKind::Local => [h(0x062c2a), h(0x08263f), h(0x10204a)],
            BackendKind::Codex => [h(0x261044), h(0x3e0f35), h(0x1b1036)],
            BackendKind::Kimi => [h(0x302508), h(0x3a2b0a), h(0x292008)],
        }
    } else {
        match kind {
            BackendKind::Agy => [h(0xddf1fb), h(0xe6e7ff), h(0xf1e3fb)],
            BackendKind::Claude => [h(0xffeedd), h(0xffe3ea), h(0xf1e4fb)],
            BackendKind::Local => [h(0xdcf6ec), h(0xdef0fb), h(0xe8e9ff)],
            BackendKind::Codex => [h(0xf1e3ff), h(0xffe3f2), h(0xffe6e8)],
            BackendKind::Kimi => [h(0xfff2cf), h(0xffedc7), h(0xffe8d4)],
        }
    }
}

pub fn engine_ramp(kind: BackendKind, mode: ThemeMode) -> (Color, Color) {
    let (a, _, b) = engine_ramp_stops(kind, mode);
    (rgb_color(a), rgb_color(b))
}

pub fn engine_ramp_mid(kind: BackendKind, mode: ThemeMode) -> Color {
    rgb_color(engine_ramp_stops(kind, mode).1)
}

impl Theme {
    /// Copy of this theme whose accent family follows the active engine's ramp.
    /// Themes without agent colours (Paper, Custom) stay untouched.
    pub fn for_engine(&self, kind: BackendKind) -> Theme {
        if !self.mode.agent_colors() {
            return self.clone();
        }
        let (a, m, b) = engine_ramp_stops(kind, self.mode);
        let dark = self.mode.is_dark();
        let mut t = self.clone();
        t.apply_engine_surfaces(kind);
        let bg = Self::color_to_rgb(t.bg, (0, 0, 0));
        let surface = Self::color_to_rgb(t.surface, bg);
        t.ramp = (rgb_color(a), rgb_color(b));
        t.ramp_mid = rgb_color(m);
        t.accent = rgb_color(a);
        t.accent_strong = rgb_color(if dark { lighten(blend(a, m, 0.5), 0.3) } else { blend(a, m, 0.5) });
        if self.mode != ThemeMode::Laptop {
            t.surface_active = rgb_color(blend(surface, a, if dark { 0.09 } else { 0.08 }));
        }
        t.accent_soft_bg = rgb_color(blend(bg, a, if dark { 0.14 } else { 0.12 }));
        t.bar_track = rgb_color(blend(surface, m, if dark { 0.24 } else { 0.22 }));
        t.accent_end = rgb_color(b);
        let sa = Self::color_to_rgb(t.surface_active, surface);
        t.surface_active_end = rgb_color(blend(sa, b, if dark { 0.05 } else { 0.04 }));
        let ink = if self.mode == ThemeMode::Laptop { (0x0A, 0x05, 0x0F) } else { (0x12, 0x15, 0x1C) };
        t.text_on_accent = rgb_color(
            if contrast_ratio(a, ink).min(contrast_ratio(b, ink))
                >= contrast_ratio(a, (0xF4, 0xF6, 0xFA)).min(contrast_ratio(b, (0xF4, 0xF6, 0xFA)))
            {
                ink
            } else {
                (0xF4, 0xF6, 0xFA)
            },
        );
        t
    }

    /// Tint the base surfaces with the engine's three-hue background mesh:
    /// sidebar = hue 1, stream = hue 2, inspector = hue 3.
    fn apply_engine_surfaces(&mut self, kind: BackendKind) {
        let ((bg0, sf0, rs0, cd0), strength) = match self.mode {
            ThemeMode::Dark => (((0x10, 0x12, 0x2B), (0x16, 0x19, 0x39), (0x1D, 0x21, 0x47), (0x14, 0x17, 0x34)), 0.8),
            ThemeMode::Light => (((0xE7, 0xEB, 0xF2), (0xEF, 0xF2, 0xF7), (0xF4, 0xF6, 0xFA), (0xE0, 0xE6, 0xF0)), 0.7),
            ThemeMode::LightColor => (((0xD2, 0xE6, 0xFF), (0xDD, 0xEC, 0xFF), (0xEA, 0xF3, 0xFF), (0xC6, 0xDD, 0xFA)), 0.92),
            ThemeMode::Slate | ThemeMode::BlackHole => return,
            ThemeMode::Laptop => (((0xF3, 0xE6, 0xCA), (0xF3, 0xEA, 0xDA), (0xF8, 0xF1, 0xE3), (0xEA, 0xDB, 0xBC)), 1.0),
            ThemeMode::Custom => return,
        };
        let dark = self.mode.is_dark();
        let (sidebar, stream, inspector): (Rgb, Rgb, Rgb) = if self.mode == ThemeMode::Laptop {
            let d = match kind {
                BackendKind::Agy => -9.0,
                BackendKind::Claude => 7.0,
                BackendKind::Local => -16.0,
                BackendKind::Codex => 13.0,
                BackendKind::Kimi => 28.0,
            };
            (shift_hue(sf0, d), shift_hue(bg0, d * 0.8), shift_hue(sf0, d * 1.3))
        } else {
            let m = engine_mesh(kind, self.mode);
            (
                blend(sf0, m[0], strength),
                blend(bg0, m[1], strength),
                blend(sf0, m[2], strength),
            )
        };
        let tint_surface = |c: Rgb| if dark { lighten(c, 0.03) } else { c };
        let bg = stream;
        let surf = if dark { tint_surface(sidebar) } else { blend(sidebar, sf0, 0.4) };
        let alt = if dark { tint_surface(inspector) } else { blend(inspector, sf0, 0.4) };
        self.bg = rgb_color(bg);
        self.surface = rgb_color(surf);
        self.surface_alt = rgb_color(alt);
        if dark {
            self.surface_raised = rgb_color(lighten(bg, 0.068));
            self.surface_code = rgb_color(lighten(bg, 0.045));
        } else {
            self.surface_raised = rgb_color(blend(rs0, stream, 0.3));
            self.surface_code = rgb_color(blend(cd0, stream, 0.5));
        }
        let bs = Self::color_to_rgb(self.border_strong, bg);
        self.border = rgb_color(blend(bg, bs, 0.5));
        let _ = (rs0, cd0);
    }


    /// Colour at position `i` of `n` cells along the 3-stop ramp.
    pub fn ramp_at(&self, i: usize, n: usize) -> Color {
        let a = Self::color_to_rgb(self.ramp.0, (255, 255, 255));
        let m = Self::color_to_rgb(self.ramp_mid, (255, 255, 255));
        let b = Self::color_to_rgb(self.ramp.1, (255, 255, 255));
        let tt = if n <= 1 { 0.0 } else { i as f32 / (n - 1) as f32 };
        rgb_color(if tt < 0.5 { blend(a, m, tt * 2.0) } else { blend(m, b, (tt - 0.5) * 2.0) })
    }

    /// Far end of a horizontal background gradient for a known solid tinted background
    /// (`None` for unknown colours and for flat Slate / Custom themes).
    pub fn end_for(&self, bg: Color) -> Option<Color> {
        if matches!(self.mode, ThemeMode::Custom | ThemeMode::Slate) {
            return None;
        }
        let rgb = |c: Color| Self::color_to_rgb(c, (0, 0, 0));
        let base = rgb(self.bg);
        let tint = |c: Color, deg: f32, k: f32| Some(rgb_color(blend(base, shift_hue(rgb(c), deg), k)));
        if bg == self.surface_active {
            Some(self.surface_active_end)
        } else if bg == self.diff_add_bg {
            tint(self.success, 35.0, if self.mode.is_dark() { 0.14 } else { 0.09 })
        } else if bg == self.diff_del_bg {
            tint(self.danger, -30.0, if self.mode.is_dark() { 0.14 } else { 0.09 })
        } else if bg == self.warn_bg {
            tint(self.warning, -25.0, if self.mode.is_dark() { 0.14 } else { 0.08 })
        } else if bg == self.danger_bg {
            tint(self.danger, -30.0, if self.mode.is_dark() { 0.14 } else { 0.09 })
        } else if bg == self.accent {
            Some(self.accent_end)
        } else {
            None
        }
    }

    /// Two close tints (start, end) of `c` over the surface, for segment backgrounds.
    pub fn tint_pair(&self, c: Color) -> (Color, Color) {
        let surf = Self::color_to_rgb(self.surface, (0, 0, 0));
        let cc = Self::color_to_rgb(c, (128, 128, 128));
        let k = if self.mode.is_dark() { 0.11 } else { 0.07 };
        let a = rgb_color(blend(surf, cc, k));
        if matches!(self.mode, ThemeMode::Custom | ThemeMode::Slate) {
            return (a, a);
        }
        (a, rgb_color(blend(surf, shift_hue(cc, 30.0), k)))
    }

    /// Horizontal background gradient for selected rows: cell `i` of `n`.
    pub fn row_bg_at(&self, i: usize, n: usize) -> Color {
        let a = Self::color_to_rgb(self.surface_active, (0, 0, 0));
        let b = Self::color_to_rgb(self.surface_active_end, a);
        let tt = if n <= 1 { 0.0 } else { i as f32 / (n - 1) as f32 };
        rgb_color(blend(a, b, tt))
    }

}

/// Rotate the hue of an RGB colour by `deg` degrees (lightness and saturation kept).
pub fn shift_hue((r, g, b): Rgb, deg: f32) -> Rgb {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return ((l * 255.0).round() as u8, (l * 255.0).round() as u8, (l * 255.0).round() as u8);
    }
    let sat = d / (1.0 - (2.0 * l - 1.0).abs());
    let mut h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    h = (h + deg).rem_euclid(360.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * sat;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (f(r1), f(g1), f(b1))
}

pub fn rgb_color((r, g, b): (u8, u8, u8)) -> Color {
    Color::Rgb(r, g, b)
}

pub fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    let s = s.trim().strip_prefix('#')?;
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some((r, g, b))
}

fn lighten((r, g, b): (u8, u8, u8), amount: f32) -> (u8, u8, u8) {
    let f = |c: u8| -> u8 {
        let v = c as f32 + (255.0 - c as f32) * amount;
        v.round().clamp(0.0, 255.0) as u8
    };
    (f(r), f(g), f(b))
}

pub fn blend(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let f = |x: u8, y: u8| -> u8 {
        let v = x as f32 * (1.0 - t) + y as f32 * t;
        v.round().clamp(0.0, 255.0) as u8
    };
    (f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
}

fn rel_luminance((r, g, b): (u8, u8, u8)) -> f32 {
    let chan = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b)
}

pub fn contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f32 {
    let la = rel_luminance(a);
    let lb = rel_luminance(b);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_theme_contrast_passes_wcag_aa() {
        let t = Theme::light_paper_slate();
        let bg = Theme::color_to_rgb(t.bg, (0, 0, 0));
        assert_ne!(bg, (255, 255, 255));
        assert_ne!(Theme::color_to_rgb(t.surface_raised, (0, 0, 0)), (255, 255, 255));

        for (name, c) in [
            ("text", t.text),
            ("text_secondary", t.text_secondary),
            ("text_muted", t.text_muted),
            ("accent", t.accent),
            ("info", t.info),
            ("success", t.success),
            ("warning", t.warning),
            ("danger", t.danger),
        ] {
            let ratio = contrast_ratio(bg, Theme::color_to_rgb(c, (0, 0, 0)));
            assert!(
                ratio >= 4.5,
                "light theme {name} contrast {ratio:.2} < 4.5"
            );
        }
    }

    fn themes() -> Vec<Theme> {
        vec![
            Theme::deep_space(),
            Theme::black_hole(),
            Theme::light_paper_slate(),
            Theme::light_color(),
            Theme::slate(),
            Theme::custom_at(None),
            Theme::laptop(),
        ]
    }

    #[test]
    fn engine_ramps_pass_contrast_in_all_themes() {
        let mut fails: Vec<String> = Vec::new();
        for base in themes() {
            let mode = base.mode;
            let bg = Theme::color_to_rgb(base.bg, (0, 0, 0));
            let surf = Theme::color_to_rgb(base.surface, (0, 0, 0));
            for kind in [BackendKind::Agy, BackendKind::Claude, BackendKind::Codex, BackendKind::Kimi, BackendKind::Local] {
                let t = base.for_engine(kind);
                let bg = Theme::color_to_rgb(t.bg, (0, 0, 0));
                let surf = Theme::color_to_rgb(t.surface, (0, 0, 0));
                let alt = Theme::color_to_rgb(t.surface_alt, (0, 0, 0));
                let is_user_toml = matches!(mode, ThemeMode::Custom);
                if !is_user_toml {
                    let (a, m, b) = engine_ramp_stops(kind, mode);
                    for (n, c) in [("start", a), ("mid", m), ("end", b)] {
                        // Gradient ends/mids in dark themes are decorative: 3:1 graphical minimum.
                        let min = if matches!(mode, ThemeMode::Dark | ThemeMode::Slate) && n != "start" { 3.0 } else { 4.5 };
                        for (bn, bgc) in [("bg", bg), ("surface", surf), ("surface_alt", alt)] {
                            let r = contrast_ratio(bgc, c);
                            if r.is_nan() || r < min { fails.push(format!("{mode:?} {kind:?} ramp {n} on {bn} = {r:.2}")); }
                        }
                    }
                }
                let sa = Theme::color_to_rgb(t.surface_active, (0, 0, 0));
                let sae = Theme::color_to_rgb(t.surface_active_end, (0, 0, 0));
                for (n, c) in [("accent", t.accent), ("accent_strong", t.accent_strong), ("text", t.text)] {
                    for (bn, bgc) in [("selected row", sa), ("selected row end", sae), ("bg", bg)] {
                        let r = contrast_ratio(bgc, Theme::color_to_rgb(c, (0, 0, 0)));
                        let min = if is_user_toml { 3.0 } else { 4.5 };
                        if r.is_nan() || r < min { fails.push(format!("{mode:?} {kind:?} {n} on {bn} = {r:.2}")); }
                    }
                }
                if !is_user_toml {
                    let r = contrast_ratio(
                        Theme::color_to_rgb(t.accent, (0, 0, 0)),
                        Theme::color_to_rgb(t.text_on_accent, (0, 0, 0)),
                    );
                    if r < 4.5 { fails.push(format!("{mode:?} {kind:?} text_on_accent = {r:.2}")); }
                }
            }
            if !matches!(mode, ThemeMode::Custom) {
                for (n, c) in [("violet", base.violet), ("blue", base.blue), ("purple", base.purple),
                               ("info", base.info), ("success", base.success), ("warning", base.warning),
                               ("danger", base.danger), ("text_muted", base.text_muted)] {
                    for (bn, bgc) in [("bg", bg), ("surface", surf)] {
                        let r = contrast_ratio(bgc, Theme::color_to_rgb(c, (0, 0, 0)));
                        assert!(r >= 4.5, "{mode:?} {n} on {bn} = {r:.2}");
                    }
                }
            }
        }
        assert!(fails.is_empty(), "{}", fails.join("
"));
    }

    #[test]
    fn tinted_block_gradient_ends_keep_text_contrast() {
        let mut fails: Vec<String> = Vec::new();
        for base in themes() {
            let t = base.for_engine(BackendKind::Agy);
            let rgb = |c: Color| Theme::color_to_rgb(c, (0, 0, 0));
            for (n, bg, fg) in [
                ("diff add", t.diff_add_bg, t.success),
                ("diff del", t.diff_del_bg, t.danger),
                ("warn", t.warn_bg, t.warning),
                ("danger", t.danger_bg, t.danger),
                ("warn text", t.warn_bg, t.text),
                ("danger text", t.danger_bg, t.text),
            ] {
                if let Some(end) = t.end_for(bg) {
                    let r = contrast_ratio(rgb(end), rgb(fg));
                    if r < 4.5 {
                        fails.push(format!("{:?} {n} end = {r:.2}", t.mode));
                    }
                }
            }
            for (n, c) in [("success", t.success), ("warning", t.warning), ("danger", t.danger), ("info", t.info), ("purple", t.purple)] {
                let (a, b) = t.tint_pair(c);
                for e in [a, b] {
                    let r = contrast_ratio(rgb(e), rgb(c));
                    if !matches!(t.mode, ThemeMode::Custom) && r < 4.5 {
                        fails.push(format!("{:?} segment {n} = {r:.2}", t.mode));
                    }
                }
            }
        }
        assert!(fails.is_empty(), "{}", fails.join("\n"));
    }

    #[test]
    fn engine_surfaces_keep_text_contrast() {
        let mut fails: Vec<String> = Vec::new();
        for base in themes() {
            for kind in [BackendKind::Agy, BackendKind::Claude, BackendKind::Codex, BackendKind::Kimi, BackendKind::Local] {
                let t = base.for_engine(kind);
                let rgb = |c: Color| Theme::color_to_rgb(c, (0, 0, 0));
                let surfaces = [
                    ("bg", t.bg),
                    ("surface", t.surface),
                    ("surface_alt", t.surface_alt),
                    ("raised", t.surface_raised),
                    ("code", t.surface_code),
                    ("selection", t.surface_active),
                ];
                for (sn, sc) in surfaces {
                    for (tn, tc) in [
                        ("text", t.text),
                        ("secondary", t.text_secondary),
                        ("muted", t.text_muted),
                        ("success", t.success),
                        ("warning", t.warning),
                        ("danger", t.danger),
                        ("info", t.info),
                        ("accent", t.accent),
                    ] {
                        let r = contrast_ratio(rgb(sc), rgb(tc));
                        if !matches!(t.mode, ThemeMode::Custom) && r < 4.5 {
                            fails.push(format!("{:?} {kind:?} {tn} on {sn} = {r:.2}", t.mode));
                        }
                    }
                }
            }
        }
        assert!(fails.is_empty(), "{}", fails.join("\n"));
    }

    #[test]
    fn laptop_and_deep_space_have_full_text_contrast() {
        for t in [Theme::laptop(), Theme::deep_space()] {
            let bg = Theme::color_to_rgb(t.bg, (0, 0, 0));
            for (n, c) in [("text", t.text), ("secondary", t.text_secondary), ("muted", t.text_muted)] {
                let r = contrast_ratio(bg, Theme::color_to_rgb(c, (0, 0, 0)));
                assert!(r >= 4.5, "{:?} {n} = {r:.2}", t.mode);
            }
        }
    }

    #[test]
    fn dark_theme_contrast_passes_wcag_aa() {
        let t = Theme::custom_at(None);
        let bg = Theme::color_to_rgb(t.bg, (0, 0, 0));
        assert_ne!(bg, (0, 0, 0));
        for (name, c) in [
            ("text", t.text),
            ("text_secondary", t.text_secondary),
            ("text_muted", t.text_muted),
            ("info", t.info),
            ("success", t.success),
            ("warning", t.warning),
            ("danger", t.danger),
        ] {
            let ratio = contrast_ratio(bg, Theme::color_to_rgb(c, (0, 0, 0)));
            assert!(
                ratio >= 4.5,
                "dark theme {name} contrast {ratio:.2} < 4.5"
            );
        }
    }
}

/// The four colours Settings edits in `custom-theme.toml`.
pub const CUSTOM_ROLES: [&str; 4] = ["bg", "surface", "accent", "text"];

impl Theme {
    /// This theme's [`CUSTOM_ROLES`] as `#rrggbb`.
    pub fn custom_colours(&self) -> [String; 4] {
        [self.bg, self.surface, self.accent, self.text].map(|colour| match colour {
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            #[allow(unreachable_patterns)]
            _ => "#000000".to_owned(),
        })
    }
}

/// One agent's own colours in the Custom theme, `#rrggbb` in [`SCHEME_LABELS`] order (Orbit's
/// `AgentScheme`: agent-1..3, agent-ink, fill-1..3, bg-1..3). An empty entry keeps the default.
pub type AgentScheme = [String; 10];
/// The schemes of every agent, in [`scheme_index`] order.
pub type Schemes = [AgentScheme; 5];

pub const SCHEME_LABELS: [&str; 10] =
    ["Accent 1", "Accent 2", "Accent 3", "Ink", "Fill 1", "Fill 2", "Fill 3", "Sky 1", "Sky 2", "Sky 3"];
/// The agents with a scheme, in storage order, with their `custom-theme.toml` keys.
pub const SCHEME_AGENTS: [(BackendKind, &str); 5] =
    [(BackendKind::Agy, "agy"), (BackendKind::Claude, "claude"), (BackendKind::Codex, "codex"), (BackendKind::Kimi, "kimi"), (BackendKind::Local, "local")];

pub fn scheme_index(kind: BackendKind) -> usize {
    SCHEME_AGENTS.iter().position(|(k, _)| *k == kind).unwrap_or(0)
}

/// The `[agent]` table of a custom theme file; entries that aren't `#rrggbb` stay empty.
pub fn schemes_in(text: &str) -> Schemes {
    let mut schemes = Schemes::default();
    let Ok(table) = text.parse::<toml::Table>() else { return schemes };
    for (scheme, (_, key)) in schemes.iter_mut().zip(SCHEME_AGENTS) {
        let list = table.get("agent").and_then(|a| a.get(key)).and_then(toml::Value::as_array);
        for (slot, value) in scheme.iter_mut().zip(list.into_iter().flatten()) {
            *slot = value.as_str().filter(|c| parse_hex(c).is_some()).unwrap_or_default().trim().to_owned();
        }
    }
    schemes
}

impl Theme {
    /// Whether `kind` has any colour of its own in the Custom theme.
    pub fn has_scheme(&self, kind: BackendKind) -> bool {
        self.schemes[scheme_index(kind)].iter().any(|c| !c.is_empty())
    }

    /// Cheap change detector for caches.
    pub fn schemes_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.schemes.hash(&mut hasher);
        hasher.finish()
    }
}

/// `text` (a custom theme file, possibly empty) with `colours` set for [`CUSTOM_ROLES`]; the
/// rest of the file is kept.
pub fn with_custom_colours(text: &str, colours: &[String; 4]) -> Result<String, String> {
    let mut table: toml::Table = text.parse().map_err(|e| format!("custom-theme.toml: {e}"))?;
    let roles = table.entry("role").or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let Some(roles) = roles.as_table_mut() else { return Err("custom-theme.toml: `role` is not a table".to_owned()) };
    for (role, colour) in CUSTOM_ROLES.iter().zip(colours) {
        if parse_hex(colour).is_none() {
            return Err(format!("{colour:?} is not a #rrggbb colour"));
        }
        roles.insert((*role).to_owned(), toml::Value::String(colour.trim().to_owned()));
    }
    // Gradients start from `primary1`.
    table.insert("primary1".to_owned(), toml::Value::String(colours[2].trim().to_owned()));
    toml::to_string_pretty(&table).map_err(|e| e.to_string())
}

/// `text` with the `[agent]` table set to `schemes`; removed when every entry is empty.
pub fn with_schemes(text: &str, schemes: &Schemes) -> Result<String, String> {
    let mut table: toml::Table = text.parse().map_err(|e| format!("custom-theme.toml: {e}"))?;
    let mut agents = toml::Table::new();
    for (scheme, (_, key)) in schemes.iter().zip(SCHEME_AGENTS) {
        if scheme.iter().all(String::is_empty) {
            continue;
        }
        if let Some(bad) = scheme.iter().find(|c| !c.trim().is_empty() && parse_hex(c).is_none()) {
            return Err(format!("{bad:?} is not a #rrggbb colour"));
        }
        let list = scheme.iter().map(|c| toml::Value::String(c.trim().to_owned())).collect();
        agents.insert(key.to_owned(), toml::Value::Array(list));
    }
    if agents.is_empty() {
        table.remove("agent");
    } else {
        table.insert("agent".to_owned(), toml::Value::Table(agents));
    }
    toml::to_string_pretty(&table).map_err(|e| e.to_string())
}

pub fn save_custom_colours(colours: &[String; 4], schemes: &Schemes) -> Result<(), String> {
    let path = AppConfig::custom_theme_path().ok_or("no home folder")?;
    save_custom_at(&path, colours, schemes)
}

fn save_custom_at(path: &std::path::Path, colours: &[String; 4], schemes: &Schemes) -> Result<(), String> {
    use std::io::Write;
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !path.is_symlink() => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let new = with_schemes(&with_custom_colours(&text, colours)?, schemes)?;
    // Respect dotfile symlinks and never truncate the working theme on a failed write.
    let write = || -> std::io::Result<()> {
        let target = if path.is_symlink() { path.canonicalize()? } else { path.to_owned() };
        let dir = target.parent().unwrap_or_else(|| std::path::Path::new("."));
        fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(new.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(target)?;
        Ok(())
    };
    write().map_err(|e| e.to_string())
}

#[cfg(test)]
mod custom_colour_tests {
    use super::*;

    #[test]
    fn custom_files_reload_all_roles_and_schemes_and_survive_invalid_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings/custom-theme.toml");
        let mut schemes = Schemes::default();
        for (i, scheme) in schemes.iter_mut().enumerate() {
            for (j, value) in scheme.iter_mut().enumerate() {
                *value = format!("#1{i}2{j}ff");
            }
        }
        for palette in [
            ["#06171c", "#103139", "#39efc5", "#f6f7f8"],
            ["#fcf8f2", "#fffefe", "#005447", "#151832"],
        ] {
            let colours = palette.map(str::to_owned);
            save_custom_at(&path, &colours, &schemes).unwrap();
            let loaded = Theme::custom_at(Some(path.clone()));
            assert_eq!(loaded.custom_colours(), colours);
            assert_eq!(loaded.schemes, schemes);
            let original = fs::read(&path).unwrap();
            for bad in ["#aébbb", "#+abcde", "#123", "123456", "#ffggff", ""] {
                let mut invalid = colours.clone();
                invalid[0] = bad.into();
                assert!(save_custom_at(&path, &invalid, &schemes).is_err());
                assert_eq!(fs::read(&path).unwrap(), original);
            }
        }
        for invalid in [b"role = [".as_slice(), &[0xff]] {
            fs::write(&path, invalid).unwrap();
            assert!(save_custom_at(&path, &["#000000".into(), "#111111".into(), "#222222".into(), "#333333".into()], &schemes).is_err());
            assert_eq!(fs::read(&path).unwrap(), invalid);
        }
    }

    #[test]
    fn colours_are_written_and_the_rest_kept() {
        let colours = ["#101010", "#202020", "#303030", "#f0f0f0"].map(str::to_owned);
        let out = with_custom_colours("bg = \"#000000\"\n[role]\ninfo = \"#123456\"\n", &colours).unwrap();
        let table: toml::Table = out.parse().unwrap();
        assert_eq!(table["bg"].as_str(), Some("#000000"));
        assert_eq!(table["role"]["info"].as_str(), Some("#123456"));
        assert_eq!(table["role"]["surface"].as_str(), Some("#202020"));
        assert!(with_custom_colours("", &["red"; 4].map(str::to_owned)).is_err());
    }

    #[test]
    fn schemes_round_trip_and_clear() {
        let mut schemes = Schemes::default();
        schemes[1][3] = "#112233".to_owned();
        let out = with_schemes("bg = \"#000000\"
", &schemes).unwrap();
        let back = schemes_in(&out);
        assert_eq!(back[1][3], "#112233");
        assert!(back[0].iter().all(String::is_empty));
        schemes[1][3] = "nope".to_owned();
        assert!(with_schemes("", &schemes).is_err());
        assert!(!with_schemes(&out, &Schemes::default()).unwrap().contains("agent"));
    }
}
