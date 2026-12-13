//! Design tokens. Every colour the UI paints comes from [`Tokens`]: a base theme (Orbit Deck's
//! and Orbit mobile's themes, `orbit::theme::Theme`) supplies surfaces and text, the engine ramp
//! (or Acrux's own gold, or the theme's own accent for themes without agent colours) supplies
//! the accents and the sky, and the linked-mode hue shift (phone connected) rotates everything
//! at the end.

use egui::Color32;

use super::fx;
use super::look::{AccentPreset, LookPrefs, SkyStyle, SurfaceStyle};
use super::paint::{Gradient, fade, mix};
use crate::orbit::backend::BackendKind;
use crate::orbit::config::ThemeMode;
use crate::orbit::theme::{Theme, blend, contrast_ratio, parse_hex, scheme_index, shift_hue};
use crate::sky::{SkyPalette, mix_colors};

mod work;
pub use work::WorkColors;

// Spacing scale and radii (the only values layouts use).
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S5: f32 = 24.0;
pub const R_SM: u8 = 6;
pub const R_LG: u8 = 10;
/// The three window dots on a code block's header, the same in every theme.
pub const WINDOW_DOTS: [Color32; 3] =
    [Color32::from_rgb(0xef, 0x6b, 0x5f), Color32::from_rgb(0xf0, 0xb5, 0x4a), Color32::from_rgb(0x5a, 0xd0, 0x8a)];
/// Height of list rows, tabs and chips.
pub const ROW: f32 = 26.0;
/// Text sizes (Orbit mobile's `TEXT_*`): body, small, title, code.
pub const T_BODY: f32 = 14.0;
pub const T_SMALL: f32 = 12.0;
pub const T_TITLE: f32 = 16.0;
pub const T_CODE: f32 = 12.5;

type Rgb = (u8, u8, u8);

fn hex(v: u32) -> Rgb {
    ((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Hand-authored four-stop ramps (close hues, colour to colour, never to grey).
pub fn ramp_stops(world: Option<BackendKind>) -> [Rgb; 4] {
    match world {
        Some(BackendKind::Agy) => [hex(0x7fe3ff), hex(0x36bdd8), hex(0x3f8cff), hex(0x6b6bff)],
        Some(BackendKind::Claude) => [hex(0xffd08a), hex(0xf0a35e), hex(0xef7a6b), hex(0xe0609a)],
        Some(BackendKind::Codex) => [hex(0xf0b3ff), hex(0xc084fc), hex(0xe879c9), hex(0xff8fb1)],
        Some(BackendKind::Kimi) => [hex(0xffed9a), hex(0xf5d04a), hex(0xe8a82e), hex(0xd98b2b)],
        Some(BackendKind::Local) => [hex(0xa7f3d0), hex(0x34d399), hex(0x22c1c3), hex(0x3aa0d8)],
        // Acrux: the sun's corona, gold to ember.
        None => [hex(0xffe29a), hex(0xffc24b), hex(0xff9a3d), hex(0xff7a59)],
    }
}

/// Three-hue background mesh (left, centre, right).
pub fn mesh_stops(world: Option<BackendKind>) -> [Rgb; 3] {
    match world {
        Some(BackendKind::Agy) => [hex(0x0c1a3e), hex(0x07303f), hex(0x221358)],
        Some(BackendKind::Claude) => [hex(0x2c0f33), hex(0x3d1024), hex(0x1d1346)],
        Some(BackendKind::Codex) => [hex(0x261044), hex(0x3e0f35), hex(0x1b1036)],
        Some(BackendKind::Kimi) => [hex(0x302508), hex(0x3a2b0a), hex(0x292008)],
        Some(BackendKind::Local) => [hex(0x062c2a), hex(0x08263f), hex(0x10204a)],
        None => [hex(0x2a1230), hex(0x33181a), hex(0x1a1840)],
    }
}

/// The sky's three mesh hues in `mode` (Orbit mobile's `--bg-1..3`; `None` = Acrux gold).
fn theme_mesh(mode: ThemeMode, world: Option<BackendKind>, base: &Theme) -> [Rgb; 3] {
    use BackendKind::*;
    let three = |v: [u32; 3]| v.map(hex);
    match mode {
        ThemeMode::Dark => mesh_stops(world),
        ThemeMode::BlackHole => [(0, 0, 0); 3],
        ThemeMode::Slate => three(match world {
            Some(Agy) => [0x1c2026, 0x20242c, 0x242832],
            Some(Claude) => [0x261f22, 0x292125, 0x27222b],
            Some(Local) => [0x1c2423, 0x1f2726, 0x20262b],
            Some(Codex) => [0x231e28, 0x28202b, 0x26202a],
            Some(Kimi) => [0x29261c, 0x2d281d, 0x29251e],
            None => [0x25221f, 0x29241f, 0x27232a],
        }),
        ThemeMode::Light => three(match world {
            Some(Agy) => [0xddf1fb, 0xe6e7ff, 0xf1e3fb],
            Some(Claude) => [0xffeedd, 0xffe3ea, 0xf1e4fb],
            Some(Local) => [0xdcf6ec, 0xdef0fb, 0xe8e9ff],
            Some(Codex) => [0xf1e3ff, 0xffe3f2, 0xffe6e8],
            Some(Kimi) => [0xfff2cf, 0xffedc7, 0xffe8d4],
            None => [0xfff1dc, 0xffe6e0, 0xf3e6fb],
        }),
        ThemeMode::LightColor => three(match world {
            Some(Agy) => [0xb9e6ff, 0xc9d4ff, 0xe3c9ff],
            Some(Claude) => [0xffd8b8, 0xffc7dc, 0xe5c9ff],
            Some(Local) => [0xb8f2dc, 0xbde6ff, 0xcfd6ff],
            Some(Codex) => [0xe4c4ff, 0xffc4e4, 0xffd0d6],
            Some(Kimi) => [0xffe3a3, 0xffd995, 0xffd0a8],
            None => [0xffe0b8, 0xffcfd2, 0xe8d2ff],
        }),
        // Paper (Chlebqowy/dotfiles Laptop): warm parchment #F3E6CA / #F3EADA, no agent hues.
        ThemeMode::Laptop => three([0xf3e6ca, 0xf3eada, 0xeadbc0]),
        ThemeMode::Custom => [base.surface.rgb(), base.bg.rgb(), base.surface_alt.rgb()],
    }
}

/// The four-stop ramp in `mode`: the engine's (or gold), or the theme's own accent family.
fn theme_ramp(mode: ThemeMode, world: Option<BackendKind>, base: &Theme) -> [Rgb; 4] {
    match mode {
        // Chlebqowy/dotfiles Laptop: #ef8528 accent, #b25435 dark accent, deep rust, #1a5d99 secondary.
        ThemeMode::Laptop => [hex(0xef8528), hex(0xb25435), hex(0x8a4526), hex(0x1a5d99)],
        ThemeMode::Custom => {
            [base.accent_strong.rgb(), base.accent.rgb(), base.ramp_mid.rgb(), base.ramp.1.rgb()]
        }
        _ => ramp_stops(world),
    }
}

/// How strongly the sky glows in `mode` (Orbit mobile's `--glow-*`).
fn theme_nebula(mode: ThemeMode) -> f32 {
    match mode {
        ThemeMode::Dark | ThemeMode::LightColor => 1.0,
        ThemeMode::BlackHole => 0.0,
        ThemeMode::Slate => 0.35,
        ThemeMode::Light => 0.7,
        ThemeMode::Laptop => 0.08,
        ThemeMode::Custom => 0.5,
    }
}

/// Mobile's effect tokens faded like the rest: colours mix, strengths blend, flags switch
/// halfway (`--sheen: none` counts as zero).
fn fx_lerp(a: &fx::Tokens, b: &fx::Tokens, t: f32) -> fx::Tokens {
    let c = |x: Color32, y: Color32| x.lerp_to_gamma(y, t);
    let c2 = |x: [Color32; 2], y: [Color32; 2]| [c(x[0], y[0]), c(x[1], y[1])];
    let f3 = |x: [f32; 3], y: [f32; 3]| [0, 1, 2].map(|i| x[i] + (y[i] - x[i]) * t);
    let (sa, sb) = (a.fx.sheen.unwrap_or([0.0; 2]), b.fx.sheen.unwrap_or([0.0; 2]));
    let late = if t < 0.5 { a.fx } else { b.fx };
    fx::Tokens {
        agent: [0, 1, 2].map(|i| c(a.agent[i], b.agent[i])),
        glass: c(a.glass, b.glass),
        glass_strong: c(a.glass_strong, b.glass_strong),
        glass_grad: c2(a.glass_grad, b.glass_grad),
        glass_strong_grad: c2(a.glass_strong_grad, b.glass_strong_grad),
        surface: c(a.surface, b.surface),
        surface_raised: c(a.surface_raised, b.surface_raised),
        surface_hover: c(a.surface_hover, b.surface_hover),
        border: c(a.border, b.border),
        border_strong: c(a.border_strong, b.border_strong),
        scrim: c(a.scrim, b.scrim),
        bg: c(a.bg, b.bg),
        warning: c(a.warning, b.warning),
        danger: c(a.danger, b.danger),
        tone_search: c(a.tone_search, b.tone_search),
        tone_edit_2: c(a.tone_edit_2, b.tone_edit_2),
        fx: fx::FxTheme {
            blob: f3(a.fx.blob, b.fx.blob),
            ribbon: f3(a.fx.ribbon, b.fx.ribbon),
            sheen: (a.fx.sheen.is_some() || b.fx.sheen.is_some()).then(|| [0, 1].map(|i| sa[i] + (sb[i] - sa[i]) * t)),
            ..late
        },
        shape: a.shape.lerp(b.shape, t),
    }
}

/// `c` moved away from the surfaces (darker on light themes, lighter on dark ones) until it
/// reads at 4.5:1 on every one of them: accent-coloured text.
fn readable(c: Rgb, on: &[Rgb], dark: bool) -> Rgb {
    let ok = |c: Rgb| on.iter().all(|s| contrast_ratio(c, *s) >= 4.5);
    let mut k = 0.0;
    loop {
        let out = if dark { blend(c, (0xff, 0xff, 0xff), k) } else { blend(c, (0, 0, 0), k) };
        if ok(out) || k >= 0.9 {
            return out;
        }
        k += 0.03;
    }
}

/// Text on filled controls, and the contrast the fill must give it.
const ON_FILL: Rgb = (0xf6, 0xf7, 0xfb);
const FILL_CONTRAST: f32 = 4.6;

/// Orbit mobile's `--fill-1`/`--fill-2` stops (`agy-pocket/android-egui/src/theme.rs`).
fn fill_stops(mode: ThemeMode, world: Option<BackendKind>, ramp: [Rgb; 4]) -> [Rgb; 2] {
    if matches!(mode, ThemeMode::Laptop | ThemeMode::Custom) {
        return [ramp[1], ramp[2]];
    }
    match world {
        Some(BackendKind::Agy) => [hex(0x17739f), hex(0x1f5fcc)],
        Some(BackendKind::Claude) => [hex(0xad5326), hex(0xb63d4e)],
        Some(BackendKind::Codex) => [hex(0x7e22ce), hex(0xa21caf)],
        Some(BackendKind::Kimi) => [hex(0x9a6700), hex(0xa86416)],
        Some(BackendKind::Local) => [hex(0x0f766e), hex(0x0d8a61)],
        None => [ramp[1], ramp[2]],
    }
}

/// A ramp stop deepened for a filled control: every channel scaled down together (hue and
/// saturation stay, so it doesn't turn muddy) until `ON_FILL` text reads at 4.5:1.
fn deepen(c: Rgb) -> Rgb {
    let mut k = 1.0;
    loop {
        let f = |v: u8| (v as f32 * k).round() as u8;
        let out = (f(c.0), f(c.1), f(c.2));
        if contrast_ratio(out, ON_FILL) >= FILL_CONTRAST || k <= 0.2 {
            return out;
        }
        k -= 0.02;
    }
}

/// Rotate hue and scale saturation (the phone-linked shift: CSS `hue-rotate` + `saturate`).
fn linked(c: Rgb, hue: f32, sat: f32) -> Rgb {
    if hue.abs() < 0.01 && (sat - 1.0).abs() < 0.001 {
        return c;
    }
    let c = shift_hue(c, hue);
    if (sat - 1.0).abs() < 0.001 {
        return c;
    }
    let grey = (c.0 as f32 * 0.299 + c.1 as f32 * 0.587 + c.2 as f32 * 0.114).round();
    let f = |v: u8| (grey + (v as f32 - grey) * sat).round().clamp(0.0, 255.0) as u8;
    (f(c.0), f(c.1), f(c.2))
}

fn c32((r, g, b): Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a * 255.0).round() as u8)
}

/// Orbit mobile's `--user-grad` ("You" bubble, 135deg; `agy-pocket/android-egui/src/theme.rs`).
fn user_grad(mode: ThemeMode, accent: Color32, shift: impl Fn(Rgb) -> Color32) -> Gradient {
    let s = |c: Color32| shift((c.r(), c.g(), c.b()));
    match mode {
        ThemeMode::Slate => Gradient::even(135.0, &[shift(hex(0x3246b8)), shift(hex(0x4b3fb5))]),
        // Chlebqowy/dotfiles Laptop: warm charcoal-olive bar (#6f6b60) with light ink (#e7e3e0).
        ThemeMode::Laptop => Gradient::even(135.0, &[shift(hex(0x6f6b60)), shift(hex(0x5c584e))]),
        ThemeMode::Custom => Gradient::even(
            135.0,
            &[
                s(mix(accent, 0.84, c32(hex(0x4f46e5)))),
                s(mix(accent, 0.64, c32(hex(0x312e81)))),
            ],
        ),
        _ => Gradient::new(
            135.0,
            &[(0.0, shift(hex(0x3b36d9))), (0.55, shift(hex(0x5a3fd0))), (1.0, shift(hex(0x7d3fbf)))],
        ),
    }
}

fn lerp_grad(a: Gradient, b: Gradient, t: f32) -> Gradient {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let c = |x: Color32, y: Color32| x.lerp_to_gamma(y, t);
    let angle = a.angle + (b.angle - a.angle) * t;
    Gradient::new(
        angle,
        &[(0.0, c(a.at(0.0), b.at(0.0))), (0.55, c(a.at(0.55), b.at(0.55))), (1.0, c(a.at(1.0), b.at(1.0)))],
    )
}

/// Every colour the UI uses for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    /// Engine of the active tab, or `None` when per-agent colours are off (Acrux gold) or the
    /// theme has none.
    pub world: Option<BackendKind>,
    pub bg: Color32,
    /// Glass panels over the sky: sidebar, inspector, stage.
    pub glass_side: Color32,
    pub glass_alt: Color32,
    pub glass_stage: Color32,
    /// Opaque-ish surfaces: overlays, composer, tab strip.
    pub raised: Color32,
    pub overlay: Color32,
    pub code: Color32,
    pub work: WorkColors,
    pub active: Color32,
    pub active_end: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub muted: Color32,
    pub on_accent: Color32,
    pub accent: Color32,
    pub accent_strong: Color32,
    pub ramp: [Color32; 4],
    /// The ramp made readable on the panels: text painted in the ramp (wordmark, engine name,
    /// markdown accents). Same as `ramp` wherever that already reads.
    pub ramp_ink: [Color32; 4],
    pub bar_track: Color32,
    pub info: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub purple: Color32,
    pub violet: Color32,
    pub blue: Color32,
    pub diff_add: Color32,
    pub diff_del: Color32,
    pub warn_bg: Color32,
    pub danger_bg: Color32,
    /// Filled controls (selected tiles, primary buttons): two darkened ramp stops under
    /// `on_fill` text (>= 4.5:1, see the tests).
    pub fill: [Color32; 2],
    pub on_fill: Color32,
    /// Soft agent tint for selected rows and tags, and its 1 px line.
    pub soft: [Color32; 2],
    pub line: Color32,
    pub danger_tint: Color32,
    pub sky: SkyPalette,
    /// Orbit mobile's `--user-grad` ("You" bubble, 135deg).
    pub user_grad: Gradient,
    /// Orbit mobile's effect tokens (`ui::fx`: glass, borders, agent colours, per-theme
    /// ribbon/sheen strengths), for the panels and every mobile surface.
    pub fx: fx::Tokens,
    /// Resolved shapes, borders, shadows, and speech-bubble profile for this theme + overrides.
    pub surface: SurfaceStyle,
}

impl Tokens {
    /// `base`: the loaded theme (`Theme::load`). `world`: the active tab's engine, or `None`
    /// for Acrux gold; ignored by themes without agent colours. `hue`/`sat`: the linked-mode
    /// shift (0 / 1 when no phone is connected).
    pub fn build(base: &Theme, world: Option<BackendKind>, hue: f32, sat: f32) -> Self {
        Self::build_with_look(base, world, hue, sat, &LookPrefs::default())
    }

    /// Like [`Self::build`], with the user's visual customisation overrides (`LookPrefs`).
    pub fn build_with_look(base: &Theme, world: Option<BackendKind>, hue: f32, sat: f32, look: &LookPrefs) -> Self {
        let mode = base.mode;
        // Custom keeps one accent, except for agents with a colour scheme of their own.
        let world = world.filter(|k| {
            look.accent == AccentPreset::Theme
                && (mode.agent_colors() || (mode == ThemeMode::Custom && base.has_scheme(*k)))
        });
        let scheme = world.filter(|_| mode == ThemeMode::Custom).map(|k| &base.schemes[scheme_index(k)]);
        let theme = match world {
            Some(kind) => base.for_engine(kind),
            None => base.clone(),
        };
        let l = |c: Rgb| c32(linked(c, hue, sat));
        let r = |c: crate::orbit::theme::Color| c.rgb();
        let mut ramp = look.accent.ramp().unwrap_or_else(|| theme_ramp(mode, world, &theme));
        let mut mesh = theme_mesh(mode, world, &theme);
        // The agent's own colours win, one by one (agent-1..3 = ramp 1..3, agent-ink = ramp 0,
        // bg-1..3 = the sky mesh); empty entries keep the theme's.
        let own = |i: usize| scheme.and_then(|s| parse_hex(&s[i]));
        for (slot, i) in [(1, 0), (2, 1), (3, 2), (0, 3)] {
            ramp[slot] = own(i).unwrap_or(ramp[slot]);
        }
        for (slot, i) in [(0, 7), (1, 8), (2, 9)] {
            mesh[slot] = own(i).unwrap_or(mesh[slot]);
        }
        let bg = r(theme.bg);
        let white = (0xf4, 0xf6, 0xfa);
        let dark = contrast_ratio(bg, white) > contrast_ratio(bg, (0, 0, 0));
        // Surfaces lean towards the mesh hue under them, so panels read as tinted glass.
        let side = blend(r(theme.surface), mesh[0], 0.35);
        let alt = blend(r(theme.surface_alt), mesh[2], 0.35);
        let stage = blend(bg, mesh[1], 0.4);
        let raised = blend(r(theme.surface_raised), mesh[1], 0.25);
        // Accent-coloured text must read on every panel it sits on.
        let panels = [bg, side, alt, raised];
        // Custom can be light or dark. Its fallback status colours come from a dark
        // palette, so check the final linked colours against the actual surfaces.
        let custom_panels = panels.map(|c| linked(c, hue, sat));
        let foreground = |c: Rgb| {
            if mode != ThemeMode::Custom {
                return l(c);
            }
            let shifted = linked(c, hue, sat);
            let adjusted = readable(shifted, &custom_panels, dark);
            // Opposing surface colours may have no shared solution. Prefer the
            // background over pushing an already readable colour past it.
            if contrast_ratio(adjusted, custom_panels[0]) < 4.5 {
                c32(readable(shifted, &custom_panels[..1], dark))
            } else {
                c32(adjusted)
            }
        };
        let accent = readable(ramp[1], &panels, dark);
        let accent_strong = readable(blend(ramp[0], ramp[1], 0.3), &panels, dark);
        let active = blend(r(theme.surface), ramp[1], 0.16);
        let ink = (0x10, 0x12, 0x1a);
        let on_accent = if contrast_ratio(accent, ink) >= contrast_ratio(accent, white) { ink } else { white };
        let mut fill_pair = if look.accent != AccentPreset::Theme {
            [ramp[1], ramp[2]]
        } else {
            fill_stops(mode, world, ramp)
        };
        // fill-1 and fill-2 are the control gradient's stops; fill-3 has no use on the desktop.
        for (slot, i) in [(0, 4), (1, 5)] {
            fill_pair[slot] = own(i).unwrap_or(fill_pair[slot]);
        }
        let fill = |c: Rgb| c32(deepen(linked(c, hue, sat)));
        let star = match mode {
            _ if dark => (0xf4, 0xf7, 0xff),
            ThemeMode::Laptop => (0x6f, 0x6b, 0x60),
            _ => (0x4a, 0x4f, 0x7a),
        };
        let mut sky_pal = SkyPalette {
            dark,
            mesh: mesh.map(l),
            ramp: ramp.map(l),
            ink: l(star),
            nebula: theme_nebula(mode),
            detail: if mode == ThemeMode::Laptop { 0.45 } else { 1.0 },
        };
        match look.sky {
            SkyStyle::Theme => {}
            SkyStyle::Vivid => {
                sky_pal.nebula = (sky_pal.nebula * 1.4).clamp(0.6, 1.5);
                sky_pal.detail = 1.0;
            }
            SkyStyle::Subtle => {
                sky_pal.nebula *= 0.45;
                sky_pal.detail *= 0.55;
            }
            SkyStyle::Minimal => {
                sky_pal.nebula = 0.0;
                sky_pal.detail = 0.0;
            }
            SkyStyle::Solid => {
                sky_pal.mesh = [l(bg); 3];
                sky_pal.nebula = 0.0;
                sky_pal.detail = 0.0;
            }
        }
        let surface = SurfaceStyle::resolve(mode, look);
        let fx_agent = if mode == ThemeMode::Laptop && look.accent == AccentPreset::Theme {
            // Paper keeps #ef8528 orange, #b25435 dark accent, #2892ef secondary blue.
            [l(hex(0xef8528)), l(hex(0xb25435)), l(hex(0x2892ef))]
        } else {
            [l(ramp[1]), l(ramp[2]), l(ramp[3])]
        };
        let text = foreground(r(theme.text));
        let fx_tokens = fx::Tokens::resolve(
            mode,
            sky_pal.mesh,
            fx_agent,
            (mode == ThemeMode::Custom).then(|| (c32(r(theme.surface)), c32(r(theme.bg)), text)),
        )
        .with_shape(surface);
        let glass_side_a = if surface.glass_strength <= 0.05 { 0.94 } else { 0.80 };
        Tokens {
            dark,
            world,
            bg: l(bg),
            glass_side: with_alpha(l(side), glass_side_a),
            glass_alt: with_alpha(l(alt), glass_side_a),
            glass_stage: with_alpha(l(stage), if surface.glass_strength <= 0.05 { 0.82 } else { 0.62 }),
            raised: with_alpha(l(raised), if surface.glass_strength <= 0.05 { 0.98 } else { 0.92 }),
            overlay: with_alpha(l(blend(raised, mesh[1], 0.2)), 0.97),
            code: with_alpha(l(blend(r(theme.surface_code), mesh[1], if world.is_some() { 0.3 } else { 0.0 })), 0.94),
            work: WorkColors::new(&theme, world, sky_pal.mesh[0], ramp, l, text, dark),
            active: l(active),
            active_end: l(blend(active, ramp[3], 0.10)),
            hover: with_alpha(l(blend(r(theme.surface_raised), ramp[1], 0.08)), 0.9),
            border: if mode == ThemeMode::Laptop { l(hex(0x6f6b60)) } else { l(blend(r(theme.border), ramp[2], 0.15)) },
            border_strong: if mode == ThemeMode::Laptop { l(hex(0xb25435)) } else { l(r(theme.border_strong)) },
            text,
            text2: foreground(r(theme.text_secondary)),
            muted: foreground(r(theme.text_muted)),
            on_accent: l(on_accent),
            accent: foreground(accent),
            accent_strong: foreground(accent_strong),
            ramp: ramp.map(l),
            ramp_ink: ramp.map(|c| l(readable(c, &panels, dark))),
            bar_track: l(blend(r(theme.surface), ramp[2], 0.22)),
            info: foreground(r(theme.info)),
            success: foreground(r(theme.success)),
            warning: foreground(r(theme.warning)),
            danger: foreground(r(theme.danger)),
            purple: foreground(r(theme.purple)),
            violet: foreground(r(theme.violet)),
            blue: foreground(r(theme.blue)),
            diff_add: l(r(theme.diff_add_bg)),
            diff_del: l(r(theme.diff_del_bg)),
            warn_bg: l(r(theme.warn_bg)),
            danger_bg: l(r(theme.danger_bg)),
            fill: [fill(fill_pair[0]), fill(fill_pair[1])],
            on_fill: l(ON_FILL),
            soft: [fade(l(ramp[0]), 0.18), fade(l(ramp[1]), 0.18)],
            line: fade(l(ramp[1]), if mode == ThemeMode::Laptop { 0.85 } else { 0.45 }),
            danger_tint: fade(l(r(theme.danger)), 0.15),
            sky: sky_pal,
            user_grad: user_grad(mode, c32(r(theme.accent)), l),
            fx: fx_tokens,
            surface,
        }
    }

    /// `self` faded towards `to` by `t` (0..1): every colour mixes, the light/dark switch
    /// (egui's base visuals) happens halfway, the engine is `to`'s at once. Across dark and
    /// light, text would pass through the panels' grey on the way, so it dips out instead: the
    /// old text fades away, then the new one fades in.
    pub fn lerp(&self, to: &Self, t: f32) -> Self {
        let c = |a: Color32, b: Color32| a.lerp_to_gamma(b, t);
        let flip = self.dark != to.dark;
        let ink = |a: Color32, b: Color32| match (flip, t < 0.5) {
            (false, _) => c(a, b),
            (true, true) => a.gamma_multiply(1.0 - 2.0 * t),
            (true, false) => b.gamma_multiply(2.0 * t - 1.0),
        };
        let inks = |a: &[Color32; 4], b: &[Color32; 4]| [0, 1, 2, 3].map(|i| ink(a[i], b[i]));
        Tokens {
            dark: if t < 0.5 { self.dark } else { to.dark },
            world: to.world,
            bg: c(self.bg, to.bg),
            glass_side: c(self.glass_side, to.glass_side),
            glass_alt: c(self.glass_alt, to.glass_alt),
            glass_stage: c(self.glass_stage, to.glass_stage),
            raised: c(self.raised, to.raised),
            overlay: c(self.overlay, to.overlay),
            code: c(self.code, to.code),
            work: self.work.lerp(to.work, t, ink),
            active: c(self.active, to.active),
            active_end: c(self.active_end, to.active_end),
            hover: c(self.hover, to.hover),
            border: c(self.border, to.border),
            border_strong: c(self.border_strong, to.border_strong),
            text: ink(self.text, to.text),
            text2: ink(self.text2, to.text2),
            muted: ink(self.muted, to.muted),
            on_accent: c(self.on_accent, to.on_accent),
            accent: ink(self.accent, to.accent),
            accent_strong: ink(self.accent_strong, to.accent_strong),
            ramp: mix_colors(&self.ramp, &to.ramp, t),
            ramp_ink: inks(&self.ramp_ink, &to.ramp_ink),
            bar_track: c(self.bar_track, to.bar_track),
            info: c(self.info, to.info),
            success: c(self.success, to.success),
            warning: c(self.warning, to.warning),
            danger: c(self.danger, to.danger),
            purple: c(self.purple, to.purple),
            violet: c(self.violet, to.violet),
            blue: c(self.blue, to.blue),
            diff_add: c(self.diff_add, to.diff_add),
            diff_del: c(self.diff_del, to.diff_del),
            warn_bg: c(self.warn_bg, to.warn_bg),
            danger_bg: c(self.danger_bg, to.danger_bg),
            fill: mix_colors(&self.fill, &to.fill, t),
            on_fill: c(self.on_fill, to.on_fill),
            soft: mix_colors(&self.soft, &to.soft, t),
            line: c(self.line, to.line),
            danger_tint: c(self.danger_tint, to.danger_tint),
            sky: self.sky.lerp(&to.sky, t),
            user_grad: lerp_grad(self.user_grad, to.user_grad, t),
            fx: fx_lerp(&self.fx, &to.fx, t),
            surface: self.surface.lerp(to.surface, t),
        }
    }

    /// `fill` as a gradient (Orbit's `--fill-grad`).
    pub fn fill_grad(&self) -> Gradient {
        Gradient::even(120.0, &self.fill)
    }

    /// `soft` as a gradient (Orbit's `--agent-soft-grad`).
    pub fn soft_grad(&self) -> Gradient {
        Gradient::even(120.0, &self.soft)
    }

    /// The ramp's first two stops (Orbit's `--agent-grad`, used for the wordmark).
    pub fn agent_grad(&self) -> Gradient {
        Gradient::even(120.0, &[self.ramp[0], self.ramp[1]])
    }

    /// Colour at `t` (0..1) along the four-stop ramp.
    pub fn ramp_at(&self, t: f32) -> Color32 {
        ramp_sample(&self.ramp, t)
    }

    /// egui's own widget colours (buttons, text fields, scrollbars, selection) from the tokens.
    pub fn visuals(&self) -> egui::Visuals {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = Color32::TRANSPARENT;
        v.window_fill = self.overlay;
        v.extreme_bg_color = self.code;
        v.faint_bg_color = self.hover;
        v.code_bg_color = self.code;
        v.hyperlink_color = self.accent_strong;
        v.selection.bg_fill = with_alpha(self.accent, 0.35);
        v.selection.stroke = egui::Stroke::new(1.0, self.text);
        v.override_text_color = None;
        v.window_stroke = egui::Stroke::new(self.surface.border_subtle, self.border);
        let ctrl_r = self.surface.ctrl_radius.round().clamp(0.0, 255.0) as u8;
        let card_r = self.surface.card_radius.round().clamp(0.0, 255.0) as u8;
        v.window_corner_radius = card_r.into();
        v.menu_corner_radius = ctrl_r.into();
        let w = &mut v.widgets;
        let radius: egui::CornerRadius = ctrl_r.into();
        let bw = self.surface.border_subtle;
        w.noninteractive.bg_fill = self.raised;
        w.noninteractive.weak_bg_fill = self.raised;
        w.noninteractive.bg_stroke = egui::Stroke::new(bw, self.border);
        w.noninteractive.fg_stroke = egui::Stroke::new(1.0, self.text2);
        w.noninteractive.corner_radius = radius;
        w.inactive.bg_fill = self.raised;
        w.inactive.weak_bg_fill = self.raised;
        w.inactive.bg_stroke = egui::Stroke::new(bw, self.border);
        w.inactive.fg_stroke = egui::Stroke::new(1.0, self.text);
        w.inactive.corner_radius = radius;
        w.hovered.bg_fill = self.active;
        w.hovered.weak_bg_fill = self.active;
        w.hovered.bg_stroke = egui::Stroke::new(bw, self.accent);
        w.hovered.fg_stroke = egui::Stroke::new(1.0, self.text);
        w.hovered.corner_radius = radius;
        w.active.bg_fill = self.active_end;
        w.active.weak_bg_fill = self.active_end;
        w.active.bg_stroke = egui::Stroke::new(self.surface.border_width, self.accent_strong);
        w.active.fg_stroke = egui::Stroke::new(1.0, self.text);
        w.active.corner_radius = radius;
        w.open = w.active;
        v
    }
}

/// This frame's tokens and frost, for helpers that get neither (hover messages, context menus;
/// Orbit mobile's `style::current`).
#[derive(Debug, Clone)]
pub struct Current {
    pub t: std::sync::Arc<Tokens>,
    pub frost: Option<super::fx::Frost>,
}

impl Current {
    fn id() -> egui::Id {
        egui::Id::unique("acrux-current-look")
    }

    /// Called by the app once per frame, after the tokens are settled.
    pub(super) fn install(ctx: &egui::Context, t: &Tokens, frost: Option<super::fx::Frost>) {
        ctx.data_mut(|d| d.insert_temp(Self::id(), Self { t: std::sync::Arc::new(t.clone()), frost }));
    }

    pub fn of(ctx: &egui::Context) -> Option<Self> {
        ctx.data(|d| d.get_temp(Self::id()))
    }

    pub fn env(&self, ctx: &egui::Context) -> super::fx::Env<'_> {
        super::fx::Env { t: &self.t.fx, frost: self.frost, busy: false, launching: false, fx: super::fx::Fx::of(ctx) }
    }
}

pub fn ramp_sample(ramp: &[Color32; 4], t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0) * 3.0;
    let i = (t.floor() as usize).min(2);
    ramp[i].lerp_to_gamma(ramp[i + 1], t - i as f32)
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    with_alpha(c, a)
}

/// Orbit mobile's fonts (`ui::fonts`): egui's text styles map onto Inter (body, buttons,
/// small), Space Grotesk (headings) and JetBrains Mono (code).
pub fn install_fonts(ctx: &egui::Context, system: Option<Vec<u8>>) {
    super::fonts::install(ctx, system);
    install_text_styles(ctx);
}

/// Like [`install_fonts`], using a resolved PC-only custom font set.
pub fn install_fonts_custom(ctx: &egui::Context, custom: super::font_sets::LoadedFontSet) {
    super::fonts::install_custom(ctx, custom);
    install_text_styles(ctx);
}

fn install_text_styles(ctx: &egui::Context) {
    use super::fonts::{Weight::*, display, mono, sans};
    ctx.global_style_mut(|style| {
        use egui::TextStyle;
        style.text_styles = [
            (TextStyle::Heading, display(W700, T_TITLE)),
            (TextStyle::Body, sans(W400, T_BODY)),
            (TextStyle::Button, sans(W600, T_SMALL)),
            (TextStyle::Small, sans(W400, T_SMALL)),
            (TextStyle::Monospace, mono(W400, T_CODE)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(S2, S1);
        style.spacing.button_padding = egui::vec2(S2, S1);
        style.spacing.interact_size.y = ROW - 4.0;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(c: Color32) -> Rgb {
        (c.r(), c.g(), c.b())
    }

    #[test]
    fn custom_light_and_dark_text_survive_linked_hues() {
        use crate::orbit::theme::rgb_color;
        for (bg, surface) in [(0xfcf8f2, 0xfffefe), (0x06171c, 0x103139)] {
            let mut theme = Theme::deep_space();
            theme.mode = ThemeMode::Custom;
            theme.bg = rgb_color(hex(bg));
            theme.surface = rgb_color(hex(surface));
            theme.surface_alt = theme.surface;
            theme.surface_raised = theme.surface;
            theme.text = theme.bg;
            for hue in [0.0, 18.0, 36.0] {
                let t = Tokens::build(&theme, None, hue, 1.14);
                for ink in [t.work.terminal_text, t.work.gutter_text, t.work.gutter_current] {
                    assert!(contrast_ratio(rgb(ink), rgb(t.work.background)) >= 4.5, "{ink:?} on {:?}", t.work.background);
                }
                for ink in [t.text, t.text2, t.muted, t.accent, t.accent_strong, t.info, t.success, t.warning, t.danger] {
                    assert!(contrast_ratio(rgb(ink), rgb(t.bg)) >= 4.5, "{ink:?} on {:?}", t.bg);
                }
            }
        }
    }

    #[test]
    fn custom_agent_scheme_overrides_only_that_agent() {
        let mut theme = Theme::deep_space();
        theme.mode = ThemeMode::Custom;
        theme.schemes[scheme_index(BackendKind::Local)][1] = "#102030".to_owned();
        theme.schemes[scheme_index(BackendKind::Local)][8] = "#405060".to_owned();
        let local = Tokens::build(&theme, Some(BackendKind::Local), 0.0, 1.0);
        assert_eq!(rgb(local.ramp[2]), (0x10, 0x20, 0x30));
        assert_eq!(rgb(local.sky.mesh[1]), (0x40, 0x50, 0x60));
        // Other agents (Kimi too), and no agent, keep the theme's one accent.
        let kimi = Tokens::build(&theme, Some(BackendKind::Kimi), 0.0, 1.0);
        let none = Tokens::build(&theme, None, 0.0, 1.0);
        assert_eq!(rgb(kimi.ramp[2]), rgb(none.ramp[2]));
        assert_ne!(rgb(local.ramp[2]), rgb(none.ramp[2]));
    }

    /// Built-in themes only: Custom depends on the user's file.
    fn themes() -> Vec<Theme> {
        ThemeMode::ALL
            .into_iter()
            .filter(|m| *m != ThemeMode::Custom)
            .map(Theme::load)
            .collect()
    }

    const WORLDS: [Option<BackendKind>; 5] =
        [None, Some(BackendKind::Agy), Some(BackendKind::Claude), Some(BackendKind::Codex), Some(BackendKind::Local)];

    #[test]
    fn text_on_fill_reads_for_every_theme_world_and_linked_hue() {
        for base in themes() {
            for world in WORLDS {
                for hue in [0.0, 18.0, 36.0] {
                    let t = Tokens::build(&base, world, hue, 1.14);
                    for fill in t.fill {
                        let ratio = contrast_ratio(rgb(fill), rgb(t.on_fill));
                        assert!(ratio >= 4.5, "{:?} {world:?} hue {hue}: {ratio:.2} on {fill:?}", base.mode);
                    }
                }
            }
        }
    }

    #[test]
    fn text_and_accent_text_read_on_the_background() {
        for base in themes() {
            for world in WORLDS {
                let t = Tokens::build(&base, world, 0.0, 1.0);
                for (name, c) in [("text", t.text), ("muted", t.muted), ("accent", t.accent), ("accent_strong", t.accent_strong)] {
                    let ratio = contrast_ratio(rgb(c), rgb(t.bg));
                    assert!(ratio >= 4.5, "{:?} {world:?} {name}: {ratio:.2}", base.mode);
                }
                assert_eq!(t.dark, base.mode.is_dark(), "{:?}", base.mode);
            }
        }
    }

    #[test]
    fn lerp_ends_on_both_palettes() {
        let (dark, light) = (Theme::load(ThemeMode::Dark), Theme::load(ThemeMode::Light));
        let a = Tokens::build(&dark, Some(BackendKind::Claude), 0.0, 1.0);
        let b = Tokens::build(&light, Some(BackendKind::Agy), 0.0, 1.0);
        assert_eq!(a.lerp(&b, 0.0).bg, a.bg);
        assert_eq!(a.lerp(&b, 1.0), b);
        let mid = a.lerp(&b, 0.5);
        assert_ne!(mid.accent, a.accent);
        assert_ne!(mid.accent, b.accent);
        // dark -> light: the sky's detail is gone exactly where its style swaps
        assert!(mid.sky.detail < 0.01 && mid.sky.nebula < 0.01);
        assert!(a.lerp(&b, 0.25).sky.dark && !a.lerp(&b, 0.75).sky.dark);
    }

    #[test]
    fn paper_ignores_the_agent() {
        let paper = Theme::load(ThemeMode::Laptop);
        let gold = Tokens::build(&paper, None, 0.0, 1.0);
        for world in WORLDS {
            let t = Tokens::build(&paper, world, 0.0, 1.0);
            assert_eq!(t, gold, "{world:?}");
            assert_eq!(t.world, None);
        }
        let orbit = Theme::load(ThemeMode::Dark);
        assert_ne!(Tokens::build(&orbit, Some(BackendKind::Claude), 0.0, 1.0), Tokens::build(&orbit, None, 0.0, 1.0));
    }

    #[test]
    fn user_grad_matches_orbit_mobile() {
        let dark = Tokens::build(&Theme::load(ThemeMode::Dark), Some(BackendKind::Claude), 0.0, 1.0);
        assert_eq!(dark.user_grad.angle, 135.0);
        assert_eq!(dark.user_grad.stops().len(), 3);
        assert_eq!(dark.user_grad.first(), c32(hex(0x3b36d9)));
        assert_eq!(dark.user_grad.last(), c32(hex(0x7d3fbf)));

        let slate = Tokens::build(&Theme::load(ThemeMode::Slate), Some(BackendKind::Agy), 0.0, 1.0);
        assert_eq!(slate.user_grad.angle, 135.0);
        assert_eq!(slate.user_grad.stops().len(), 2);
        assert_eq!(slate.user_grad.first(), c32(hex(0x3246b8)));
        assert_eq!(slate.user_grad.last(), c32(hex(0x4b3fb5)));
        assert_eq!(dark.lerp(&slate, 0.0).user_grad, dark.user_grad);
        assert_eq!(dark.lerp(&slate, 1.0).user_grad, slate.user_grad);
    }
}
