//! Work-area colors copied from Orbit Android's theme and terminal palette.

use egui::Color32;

use super::{Rgb, c32, fade, fx, hex, readable};
use crate::orbit::backend::BackendKind;
use crate::orbit::config::ThemeMode;
use crate::orbit::theme::Theme;

/// Orbit Android's terminal and editor colors (`theme.rs` work area and agent tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkColors {
    pub background: Color32,
    pub terminal_text: Color32,
    pub terminal_ansi: [Color32; 3],
    pub gutter: Color32,
    pub gutter_text: Color32,
    pub gutter_current: Color32,
}

impl WorkColors {
    pub(super) fn new(
        theme: &Theme,
        world: Option<BackendKind>,
        left: Color32,
        ramp: [Rgb; 4],
        linked: impl Fn(Rgb) -> Color32,
        text: Color32,
        dark: bool,
    ) -> Self {
        let mode = theme.mode;
        let rgb = |value| c32(hex(value));
        let color = |value| linked(hex(value));
        let base = if mode == ThemeMode::Custom { linked(theme.bg.rgb()) } else { left };
        let (background, terminal_text) = if mode == ThemeMode::Laptop {
            // Chlebqowy/dotfiles Laptop: exact #F3E6CA warm paper background and #0A050F ink.
            (linked(hex(0xf3e6ca)), rgb(0x0a050f))
        } else if mode == ThemeMode::Custom {
            // A custom palette can be light. Follow its background and resolved ink.
            (base, text)
        } else if mode.is_dark() {
            (fx::mix(base, rgb(0x070910), 0.55), rgb(0xe6ebff))
        } else {
            (fx::mix(base, Color32::WHITE, 0.45), rgb(0x161a33))
        };
        let (gutter, gutter_text) = match mode {
            ThemeMode::Dark => (fade(rgb(0x96a5ff), 0.055), rgb(0x9099c0)),
            ThemeMode::BlackHole => (Color32::from_white_alpha(11), rgb(0x8d94ad)),
            ThemeMode::Slate => (fade(rgb(0x999eab), 0.08), rgb(0x969eb2)),
            ThemeMode::Light => (fade(Color32::WHITE, 0.62), rgb(0x5a6185)),
            ThemeMode::Laptop => (linked(hex(0xeadbc0)), rgb(0x6f6b60)),
            ThemeMode::LightColor => (fade(Color32::WHITE, 0.56), rgb(0x4b5584)),
            ThemeMode::Custom => {
                (fade(linked(theme.surface.rgb()), 0.58), fx::color_mix(text, 0.64, base))
            }
        };
        let (terminal_ansi, gutter_current) = match world {
            Some(world) => {
                let ([a, b, c], dark, light, aurora) = match world {
                    BackendKind::Agy => {
                        ([0x36bdd8, 0x2887ed, 0x6b5cff], 0x7fd6ee, 0x14639e, 0x0c5d99)
                    }
                    BackendKind::Claude => {
                        ([0xf0a35e, 0xed7665, 0xd179ca], 0xf6a98f, 0xa8402c, 0x9e3522)
                    }
                    BackendKind::Codex => {
                        ([0xc084fc, 0xd946ef, 0xf43f5e], 0xe879f9, 0x86198f, 0x7d158a)
                    }
                    BackendKind::Kimi => {
                        ([0xf5d04a, 0xe8a82e, 0xd98b2b], 0xffdf70, 0x8a6000, 0x785000)
                    }
                    BackendKind::Local => {
                        ([0x5eead4, 0x10b981, 0x0ea5e9], 0x6ee7b7, 0x0c6e52, 0x08684d)
                    }
                };
                let ink = match mode {
                    ThemeMode::Light => light,
                    ThemeMode::LightColor => aurora,
                    _ => dark,
                };
                ([color(a), color(b), color(c)], color(ink))
            }
            None => {
                let accent = linked(ramp[1]);
                let ansi = if mode == ThemeMode::Laptop {
                    // Dotfiles Laptop: #ef8528 orange accent, #2892ef secondary blue, #b25435 dark accent.
                    [linked(hex(0xef8528)), linked(hex(0x2892ef)), linked(hex(0xb25435))]
                } else if mode == ThemeMode::Custom {
                    [
                        fx::color_mix(accent, 0.78, Color32::WHITE),
                        accent,
                        fx::color_mix(accent, 0.64, rgb(0x6366f1)),
                    ]
                } else {
                    [accent, linked(ramp[2]), linked(ramp[3])]
                };
                let ink = if mode == ThemeMode::Custom {
                    fx::color_mix(accent, 0.68, Color32::WHITE)
                } else {
                    linked(readable(ramp[1], &[theme.bg.rgb()], mode.is_dark()))
                };
                (ansi, ink)
            }
        };
        let ink = |c: Color32| {
            if mode != ThemeMode::Custom {
                return c;
            }
            let rgb = |v: Color32| (v.r(), v.g(), v.b());
            c32(readable(rgb(c), &[rgb(background), rgb(linked(theme.surface.rgb()))], dark))
        };
        Self {
            background, terminal_text, terminal_ansi: terminal_ansi.map(ink), gutter,
            gutter_text: ink(gutter_text), gutter_current: ink(gutter_current),
        }
    }

    pub(super) fn lerp(self, to: Self, t: f32, ink: impl Fn(Color32, Color32) -> Color32) -> Self {
        let blend = |a, b| fx::mix(a, b, t);
        Self {
            background: blend(self.background, to.background),
            terminal_text: ink(self.terminal_text, to.terminal_text),
            terminal_ansi: std::array::from_fn(|i| ink(self.terminal_ansi[i], to.terminal_ansi[i])),
            gutter: blend(self.gutter, to.gutter),
            gutter_text: ink(self.gutter_text, to.gutter_text),
            gutter_current: ink(self.gutter_current, to.gutter_current),
        }
    }
}
