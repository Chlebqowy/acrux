//! Design tokens: one theme for now (the deep-space dark one from Orbit Deck), built so more
//! themes can plug in later. Every colour the UI paints comes from [`Tokens`]: the base theme
//! supplies surfaces and text, the engine (or Acrux's own gold ramp) supplies the accents, and the
//! linked-mode hue shift (phone connected) rotates everything at the end.

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};

use super::paint::{Gradient, fade};
use crate::orbit::backend::BackendKind;
use crate::orbit::theme::{Theme, blend, contrast_ratio, shift_hue};
use crate::sky::{SkyPalette, World};

// Spacing scale and radii (the only values layouts use).
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S5: f32 = 24.0;
pub const R_SM: u8 = 6;
pub const R_LG: u8 = 10;
/// Height of list rows, tabs and chips.
pub const ROW: f32 = 26.0;
/// Text sizes: body, small, title.
pub const T_BODY: f32 = 13.5;
pub const T_SMALL: f32 = 12.0;
pub const T_TITLE: f32 = 15.0;

/// Which base theme the tokens start from. Only one exists for now; new themes add a variant
/// here and a constructor in `orbit::theme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BaseTheme {
    #[default]
    DeepSpace,
}

impl BaseTheme {
    fn theme(self) -> Theme {
        match self {
            BaseTheme::DeepSpace => Theme::deep_space(),
        }
    }
}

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
        Some(BackendKind::Local) => [hex(0x062c2a), hex(0x08263f), hex(0x10204a)],
        None => [hex(0x2a1230), hex(0x33181a), hex(0x1a1840)],
    }
}

/// Text on filled controls, and the contrast the fill must give it.
const ON_FILL: Rgb = (0xf6, 0xf7, 0xfb);
const FILL_CONTRAST: f32 = 4.6;

/// A ramp stop deepened for a filled control: every channel scaled down together (hue and
/// saturation stay, so it doesn't turn muddy) until `ON_FILL` text reads at 4.5:1.
fn deepen(c: Rgb) -> Rgb {
    let mut k = 0.8;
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

/// Every colour the UI uses for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    /// Engine of the active tab, or `None` when per-agent colours are off (Acrux gold).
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
}

impl Tokens {
    /// `hue`/`sat`: the linked-mode shift (0 / 1 when no phone is connected).
    pub fn build(base: BaseTheme, world: Option<BackendKind>, hue: f32, sat: f32) -> Self {
        let mut theme = base.theme();
        if let Some(kind) = world {
            theme = theme.for_engine(kind);
        }
        let l = |c: Rgb| c32(linked(c, hue, sat));
        let r = |c: crate::orbit::theme::Color| c.rgb();
        let ramp = ramp_stops(world);
        let mesh = mesh_stops(world);
        let bg = r(theme.bg);
        // Surfaces lean towards the mesh hue under them, so panels read as tinted glass.
        let side = blend(r(theme.surface), mesh[0], 0.35);
        let alt = blend(r(theme.surface_alt), mesh[2], 0.35);
        let stage = blend(bg, mesh[1], 0.4);
        let raised = blend(r(theme.surface_raised), mesh[1], 0.25);
        let accent = ramp[1];
        let active = blend(r(theme.surface), ramp[1], 0.16);
        let ink = (0x10, 0x12, 0x1a);
        let on_accent = if contrast_ratio(accent, ink) >= contrast_ratio(accent, (0xf4, 0xf6, 0xfa)) {
            ink
        } else {
            (0xf4, 0xf6, 0xfa)
        };
        let dark = true;
        let fill = |c: Rgb| c32(deepen(linked(c, hue, sat)));
        let sky_pal = SkyPalette {
            dark,
            mesh: mesh.map(l),
            ramp: ramp.map(l),
            ink: l((0xf4, 0xf7, 0xff)),
        };
        Tokens {
            dark,
            world,
            bg: l(bg),
            glass_side: with_alpha(l(side), 0.80),
            glass_alt: with_alpha(l(alt), 0.80),
            glass_stage: with_alpha(l(stage), 0.62),
            raised: with_alpha(l(raised), 0.92),
            overlay: with_alpha(l(blend(raised, mesh[1], 0.2)), 0.97),
            code: with_alpha(l(r(theme.surface_code)), 0.9),
            active: l(active),
            active_end: l(blend(active, ramp[3], 0.10)),
            hover: with_alpha(l(blend(r(theme.surface_raised), ramp[1], 0.08)), 0.9),
            border: l(blend(r(theme.border), ramp[2], 0.15)),
            border_strong: l(r(theme.border_strong)),
            text: l(r(theme.text)),
            text2: l(r(theme.text_secondary)),
            muted: l(r(theme.text_muted)),
            on_accent: l(on_accent),
            accent: l(accent),
            accent_strong: l(blend(ramp[0], ramp[1], 0.3)),
            ramp: ramp.map(l),
            bar_track: l(blend(r(theme.surface), ramp[2], 0.22)),
            info: l(r(theme.info)),
            success: l(r(theme.success)),
            warning: l(r(theme.warning)),
            danger: l(r(theme.danger)),
            purple: l(r(theme.purple)),
            violet: l(r(theme.violet)),
            blue: l(r(theme.blue)),
            diff_add: l(r(theme.diff_add_bg)),
            diff_del: l(r(theme.diff_del_bg)),
            warn_bg: l(r(theme.warn_bg)),
            danger_bg: l(r(theme.danger_bg)),
            fill: [fill(ramp[1]), fill(ramp[2])],
            on_fill: l(ON_FILL),
            soft: [fade(l(ramp[0]), 0.18), fade(l(ramp[1]), 0.18)],
            line: fade(l(ramp[1]), 0.45),
            danger_tint: fade(l(r(theme.danger)), 0.15),
            sky: sky_pal,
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

    pub fn sky_world(&self) -> World {
        match self.world {
            Some(BackendKind::Claude) => World::Claude,
            Some(BackendKind::Codex) => World::Codex,
            Some(BackendKind::Local) => World::Local,
            _ => World::Agy,
        }
    }

    /// egui's own widget colours (buttons, text fields, scrollbars, selection) from the tokens.
    pub fn visuals(&self) -> egui::Visuals {
        let mut v = egui::Visuals::dark();
        v.panel_fill = Color32::TRANSPARENT;
        v.window_fill = self.overlay;
        v.extreme_bg_color = self.code;
        v.faint_bg_color = self.hover;
        v.code_bg_color = self.code;
        v.hyperlink_color = self.accent_strong;
        v.selection.bg_fill = with_alpha(self.accent, 0.35);
        v.selection.stroke = egui::Stroke::new(1.0, self.text);
        v.override_text_color = None;
        v.window_stroke = egui::Stroke::new(1.0, self.border);
        v.window_corner_radius = R_LG.into();
        v.menu_corner_radius = R_SM.into();
        let w = &mut v.widgets;
        let radius: egui::CornerRadius = R_SM.into();
        w.noninteractive.bg_fill = self.raised;
        w.noninteractive.weak_bg_fill = self.raised;
        w.noninteractive.bg_stroke = egui::Stroke::new(1.0, self.border);
        w.noninteractive.fg_stroke = egui::Stroke::new(1.0, self.text2);
        w.noninteractive.corner_radius = radius;
        w.inactive.bg_fill = self.raised;
        w.inactive.weak_bg_fill = self.raised;
        w.inactive.bg_stroke = egui::Stroke::new(1.0, self.border);
        w.inactive.fg_stroke = egui::Stroke::new(1.0, self.text);
        w.inactive.corner_radius = radius;
        w.hovered.bg_fill = self.active;
        w.hovered.weak_bg_fill = self.active;
        w.hovered.bg_stroke = egui::Stroke::new(1.0, self.accent);
        w.hovered.fg_stroke = egui::Stroke::new(1.0, self.text);
        w.hovered.corner_radius = radius;
        w.active.bg_fill = self.active_end;
        w.active.weak_bg_fill = self.active_end;
        w.active.bg_stroke = egui::Stroke::new(1.0, self.accent_strong);
        w.active.fg_stroke = egui::Stroke::new(1.0, self.text);
        w.active.corner_radius = radius;
        w.open = w.active;
        v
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

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Fonts: Cascadia Mono (the TTY feel) for everything when installed, with Segoe UI Symbol
/// and egui's defaults behind it for glyphs it lacks.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let candidates = [
        ("cascadia", format!(r"{windir}\Fonts\CascadiaMono.ttf")),
        ("symbols", format!(r"{windir}\Fonts\seguisym.ttf")),
    ];
    let mut loaded = Vec::new();
    for (name, path) in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            fonts.font_data.insert(name.to_owned(), FontData::from_owned(bytes).into());
            loaded.push(name);
        }
    }
    for family in [FontFamily::Monospace, FontFamily::Proportional] {
        let list = fonts.families.entry(family).or_default();
        if loaded.contains(&"cascadia") {
            list.insert(0, "cascadia".to_owned());
        }
        if loaded.contains(&"symbols") {
            list.push("symbols".to_owned());
        }
    }
    ctx.set_fonts(fonts);
    ctx.global_style_mut(|style| {
        use egui::TextStyle;
        style.text_styles = [
            (TextStyle::Heading, FontId::monospace(T_TITLE)),
            (TextStyle::Body, FontId::monospace(T_BODY)),
            (TextStyle::Button, FontId::monospace(T_BODY)),
            (TextStyle::Small, FontId::monospace(T_SMALL)),
            (TextStyle::Monospace, FontId::monospace(T_BODY)),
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

    #[test]
    fn text_on_fill_reads_for_every_world_and_linked_hue() {
        let worlds = [None, Some(BackendKind::Agy), Some(BackendKind::Claude), Some(BackendKind::Codex), Some(BackendKind::Local)];
        for world in worlds {
            for hue in [0.0, 18.0, 36.0] {
                let t = Tokens::build(BaseTheme::DeepSpace, world, hue, 1.14);
                for fill in t.fill {
                    let ratio = contrast_ratio((fill.r(), fill.g(), fill.b()), (t.on_fill.r(), t.on_fill.g(), t.on_fill.b()));
                    assert!(ratio >= 4.5, "{world:?} hue {hue}: {ratio:.2} on {fill:?}");
                }
            }
        }
    }
}
