//! Copied from Orbit mobile (`agy-pocket/android-egui/src/fonts.rs`), as `AESTHETIC.md` asks:
//! Inter for body text and controls, Space Grotesk for headings, JetBrains Mono for paths and
//! code (bundled static TTFs, SIL OFL 1.1, `assets/fonts/`), Noto Emoji as fallback, then
//! Windows' Segoe UI Symbol for the odd glyph; Nerd symbols in the mono faces. Mobile's Android
//! text scale is left out.
//!
//! Usage: `fonts::font(Family::Display, Weight::W700, 16.0)` gives the `FontId` for CSS
//! `font-family: var(--font-display); font-weight: 700; font-size: 16px`. Letter spacing:
//! [`TextStyle::tracking`] (CSS `em`) -> `TextFormat::extra_letter_spacing`, e.g.
//! `TextStyle::new(Family::Display, Weight::W700, 12.0).tracking(0.06).galley(ui, "LABEL", c)`.
//! `FontFamily::Proportional` / `Monospace` (plain `ui.label`, `RichText`, `TextEdit`) are
//! Inter 400 / JetBrains Mono 400.
//!
//! Weights resolve like the browser does with the faces Orbit loads (Inter 400 + 600, Space
//! Grotesk 500 + 700, JetBrains Mono 400 + 700), using the CSS font-matching rule
//! ([`css_match`]): Inter 500 -> 400, Inter 700 -> 600, Space Grotesk 600 -> 700.

use egui::epaint::text::{FontData, FontDefinitions, LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Ui};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static FONT_GEN: AtomicU64 = AtomicU64::new(1);

/// Monotonic counter bumped whenever laid out text kept from earlier frames is no longer good: its
/// fonts were installed or switched, or egui started a new glyph atlas.
pub fn generation() -> u64 {
    FONT_GEN.load(Ordering::Relaxed)
}

/// Call first in a frame. egui applies new fonts and text options at the start of the next one, and
/// empties a glyph atlas that gets full; galleys from before then point at the wrong glyphs.
pub fn watch(ctx: &egui::Context) {
    let id = egui::Id::unique("acrux-font-atlas");
    let (options, filled) = ctx.fonts(|f| (*f.options(), f.font_atlas_fill_ratio()));
    let old = ctx.data(|d| d.get_temp::<(u64, egui::epaint::text::TextOptions, f32)>(id));
    if old.is_some_and(|(seen, with, before)| seen != generation() || with != options || filled < before) {
        FONT_GEN.fetch_add(1, Ordering::Relaxed);
    }
    ctx.data_mut(|d| d.insert_temp(id, (generation(), options, filled)));
}

/// CSS `font-family` token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// `--font-sans` (Inter): body text, controls.
    Sans,
    /// `--font-display` (Space Grotesk): titles, section labels, chips with display text.
    Display,
    /// `--font-mono` (JetBrains Mono): code, paths, terminal.
    Mono,
}

/// CSS `font-weight` values used by `styles.css`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Weight {
    W400 = 400,
    W500 = 500,
    W600 = 600,
    W700 = 700,
}

impl Weight {
    pub const ALL: [Weight; 4] = [Weight::W400, Weight::W500, Weight::W600, Weight::W700];

    pub fn css(self) -> u16 {
        self as u16
    }
}

/// The egui family name that stands for `family` at `weight`.
pub fn family_name(family: Family, weight: Weight) -> &'static str {
    use {Family::*, Weight::*};
    match (family, weight) {
        (Sans, W400) => "orbit-sans-400",
        (Sans, W500) => "orbit-sans-500",
        (Sans, W600) => "orbit-sans-600",
        (Sans, W700) => "orbit-sans-700",
        (Display, W400) => "orbit-display-400",
        (Display, W500) => "orbit-display-500",
        (Display, W600) => "orbit-display-600",
        (Display, W700) => "orbit-display-700",
        (Mono, W400) => "orbit-mono-400",
        (Mono, W500) => "orbit-mono-500",
        (Mono, W600) => "orbit-mono-600",
        (Mono, W700) => "orbit-mono-700",
    }
}

/// `FontId` for CSS family + weight + size (px = points).
pub fn font(family: Family, weight: Weight, size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(family_name(family, weight).into()))
}

/// `--font-sans` at `weight`.
pub fn sans(weight: Weight, size: f32) -> FontId {
    font(Family::Sans, weight, size)
}

/// `--font-display` at `weight`.
pub fn display(weight: Weight, size: f32) -> FontId {
    font(Family::Display, weight, size)
}

/// `--font-mono` at `weight`.
pub fn mono(weight: Weight, size: f32) -> FontId {
    font(Family::Mono, weight, size)
}

/// CSS `letter-spacing: <em>em` at `size` in points.
pub fn tracking(size: f32, em: f32) -> f32 {
    size * em
}

/// A CSS text style: family, weight, size, letter-spacing (em) and line-height (multiple).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub family: Family,
    pub weight: Weight,
    pub size: f32,
    /// `letter-spacing` in em (0 = normal).
    pub tracking_em: f32,
    /// `line-height` as a multiple of the size (`None` = the font's normal height).
    pub line_height: Option<f32>,
}

impl TextStyle {
    pub const fn new(family: Family, weight: Weight, size: f32) -> Self {
        Self { family, weight, size, tracking_em: 0.0, line_height: None }
    }

    /// `letter-spacing: <em>em`.
    pub const fn tracking(self, em: f32) -> Self {
        Self { tracking_em: em, ..self }
    }

    /// `line-height: <m>` (unitless multiple).
    pub const fn line_height(self, m: f32) -> Self {
        Self { line_height: Some(m), ..self }
    }

    pub fn font_id(&self) -> FontId {
        font(self.family, self.weight, self.size)
    }

    pub fn format(&self, color: Color32) -> TextFormat {
        TextFormat {
            font_id: self.font_id(),
            extra_letter_spacing: tracking(self.size, self.tracking_em),
            line_height: self.line_height.map(|m| m * self.size),
            color,
            ..Default::default()
        }
    }

    /// A layout job; `max_width` = wrap width (`f32::INFINITY` for one line).
    pub fn job(&self, text: &str, color: Color32, max_width: f32) -> LayoutJob {
        let mut job = LayoutJob::single_section(text.to_owned(), self.format(color));
        job.wrap.max_width = max_width;
        job
    }

    /// One line of text, laid out (for custom widgets: `painter.galley(pos, g, color)`).
    pub fn galley(&self, ui: &Ui, text: &str, color: Color32) -> Arc<egui::Galley> {
        ui.fonts_mut(|f| f.layout_job(self.job(text, color, f32::INFINITY)))
    }

    /// Wrapped at `max_width`.
    pub fn galley_wrapped(&self, ui: &Ui, text: &str, color: Color32, max_width: f32) -> Arc<egui::Galley> {
        ui.fonts_mut(|f| f.layout_job(self.job(text, color, max_width)))
    }

    /// One line of text truncated with `…` at `max_width` (CSS `text-overflow: ellipsis`).
    pub fn galley_ellipsized(&self, ui: &Ui, text: &str, color: Color32, max_width: f32) -> Arc<egui::Galley> {
        let mut job = self.job(text, color, max_width.max(1.0));
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        ui.fonts_mut(|f| f.layout_job(job))
    }

    /// `RichText` in this style (no letter-spacing: `RichText` has none; use `galley` for that).
    pub fn rich(&self, text: impl Into<String>) -> egui::RichText {
        let mut r = egui::RichText::new(text).font(self.font_id());
        if let Some(m) = self.line_height {
            r = r.line_height(Some(m * self.size));
        }
        r
    }
}

/// CSS Fonts 4 font matching: which available weight the browser uses for `desired`.
pub fn css_match(available: &[u16], desired: u16) -> u16 {
    let mut sorted = available.to_vec();
    sorted.sort_unstable();
    if sorted.is_empty() || sorted.contains(&desired) {
        return desired;
    }
    let up = |from: u16, to: u16| sorted.iter().copied().find(|w| *w >= from && *w <= to);
    let down = |below: u16| sorted.iter().rev().copied().find(|w| *w < below);
    let pick = if (400..=500).contains(&desired) {
        up(desired, 500).or_else(|| down(desired)).or_else(|| up(501, u16::MAX))
    } else if desired < 400 {
        down(desired).or_else(|| up(desired, u16::MAX))
    } else {
        up(desired, u16::MAX).or_else(|| down(desired))
    };
    pick.unwrap_or(sorted[0])
}

// --- bundled faces ---
const INTER_400: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const INTER_600: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
const GROTESK_500: &[u8] = include_bytes!("../../assets/fonts/SpaceGrotesk-Medium.ttf");
const GROTESK_700: &[u8] = include_bytes!("../../assets/fonts/SpaceGrotesk-Bold.ttf");
const MONO_400: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");
const MONO_700: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf");
/// The Alpine set ([`super::font_sets::FontMode::Alpine`]) as `(weight, bytes)`: Barlow (body),
/// Chakra Petch (headings), Geist Mono (code).
pub(super) const ALPINE: [[(u16, &[u8]); 2]; 3] = [
    [
        (400, include_bytes!("../../assets/fonts/Barlow-Regular.ttf")),
        (600, include_bytes!("../../assets/fonts/Barlow-SemiBold.ttf")),
    ],
    [
        (600, include_bytes!("../../assets/fonts/ChakraPetch-SemiBold.ttf")),
        (700, include_bytes!("../../assets/fonts/ChakraPetch-Bold.ttf")),
    ],
    [
        (400, include_bytes!("../../assets/fonts/GeistMono-Regular.ttf")),
        (700, include_bytes!("../../assets/fonts/GeistMono-Bold.ttf")),
    ],
];
/// Nerd Font symbols (v3.4.0): prompt capsules and icons in the terminal, as in Orbit.
const NERD_SYMBOLS: &[u8] = include_bytes!("../../assets/fonts/SymbolsNerdFontMono-Regular.ttf");
/// Caveat Medium, Latin and Cyrillic: the handwriting of `letter.rs`.
const CAVEAT_500: &[u8] = include_bytes!("../../assets/fonts/Caveat-Medium.ttf");
/// Last in every family: characters the other faces don't include, unless the font set names another.
const NOTO_SANS_SC: &[u8] = include_bytes!("../../assets/fonts/NotoSansSC-Regular.otf");
const NOTO_EMOJI: &[u8] = include_bytes!("../../assets/fonts/NotoEmoji.ttf");

/// Builds the font definitions. `system`: the computer's UI font ([`crate::ui::system::font`]),
/// put in front of the sans and display faces.
pub fn definitions(system: Option<Vec<u8>>) -> FontDefinitions {
    let custom = match system {
        Some(bytes) => super::font_sets::LoadedFontSet {
            sans: vec![(400, bytes.clone())],
            display: vec![(400, bytes)],
            mono: Vec::new(),
            ..Default::default()
        },
        None => super::font_sets::LoadedFontSet::default(),
    };
    definitions_with_custom(custom)
}

/// Builds the font definitions with optional PC-only custom font faces for each family.
/// Bundled faces, Nerd Symbols, Noto Emoji, and OS symbol fallbacks stay behind custom faces
/// so missing glyphs never render as boxes.
pub fn definitions_with_custom(custom: super::font_sets::LoadedFontSet) -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let tail_prop = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let tail_mono = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let mut add = |key: &str, data: FontData| {
        defs.font_data.insert(key.to_owned(), Arc::new(data));
        key.to_owned()
    };
    add("noto_emoji", FontData::from_static(NOTO_EMOJI));
    add("nerd_symbols", FontData::from_static(NERD_SYMBOLS));
    add("caveat-500", FontData::from_static(CAVEAT_500));
    // Acrux: glyphs none of the bundled faces have (arrows, shapes) come from Windows.
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_owned());
    let symbols = std::fs::read(format!(r"{windir}\Fonts\seguisym.ttf")).ok().map(|b| add("symbols", FontData::from_owned(b)));
    let bundled: [Vec<(u16, String)>; 3] = [
        vec![(400, add("inter-400", FontData::from_static(INTER_400))), (600, add("inter-600", FontData::from_static(INTER_600)))],
        vec![(500, add("space-grotesk-500", FontData::from_static(GROTESK_500))), (700, add("space-grotesk-700", FontData::from_static(GROTESK_700)))],
        vec![(400, add("jetbrains-mono-400", FontData::from_static(MONO_400))), (700, add("jetbrains-mono-700", FontData::from_static(MONO_700)))],
    ];
    let mut register_custom = |prefix: &str, entries: Vec<(u16, Vec<u8>)>| -> Vec<(u16, String)> {
        entries
            .into_iter()
            .enumerate()
            .map(|(i, (w, bytes))| (w, add(&format!("custom-{prefix}-{i}-{w}"), FontData::from_owned(bytes))))
            .collect()
    };
    let mut extended: Vec<(u16, String)> = register_custom("extended", custom.extended);
    let bundled_map = custom.bundled_map;
    let custom_faces: [Vec<(u16, String)>; 3] = [
        register_custom("sans", custom.sans),
        register_custom("display", custom.display),
        register_custom("mono", custom.mono),
    ];
    // A chosen face may lack some characters too, so the bundled one stays behind it.
    let bundled_extended = add("noto-sans-sc-400", FontData::from_static(NOTO_SANS_SC));
    if extended.is_empty() {
        extended.push((400, bundled_extended.clone()));
    }
    let family_idx = |f: Family| match f {
        Family::Sans => 0,
        Family::Display => 1,
        Family::Mono => 2,
    };
    for (fi, family) in [Family::Sans, Family::Display, Family::Mono].into_iter().enumerate() {
        let bfi = family_idx(bundled_map[fi]);
        let avail_bundled: Vec<u16> = bundled[bfi].iter().map(|(w, _)| *w).collect();
        let avail_custom: Vec<u16> = custom_faces[fi].iter().map(|(w, _)| *w).collect();
        let tail = if family == Family::Mono || bundled_map[fi] == Family::Mono { &tail_mono } else { &tail_prop };
        for weight in Weight::ALL {
            let mut list: Vec<String> = Vec::new();
            if !avail_custom.is_empty() {
                let cw = css_match(&avail_custom, weight.css());
                list.extend(custom_faces[fi].iter().filter(|(fw, _)| *fw == cw).map(|(_, k)| k.clone()));
            }
            let bw = css_match(&avail_bundled, weight.css());
            for (_, k) in bundled[bfi].iter().filter(|(fw, _)| *fw == bw) {
                if !list.contains(k) {
                    list.push(k.clone());
                }
            }
            let rest: Vec<String> = tail.iter().filter(|k| !list.contains(k)).cloned().collect();
            list.extend(rest);
            if family == Family::Mono || bundled_map[fi] == Family::Mono {
                let insert_at = if avail_custom.is_empty() { list.len().min(1) } else { list.len().min(2) };
                list.insert(insert_at, "nerd_symbols".to_owned());
            }
            list.push("noto_emoji".to_owned());
            list.extend(symbols.clone());
            let weights: Vec<u16> = extended.iter().map(|(w, _)| *w).collect();
            let ew = css_match(&weights, weight.css());
            list.extend(extended.iter().filter(|(w, _)| *w == ew).map(|(_, k)| k.clone()));
            if !list.contains(&bundled_extended) {
                list.push(bundled_extended.clone());
            }
            defs.families.insert(FontFamily::Name(family_name(family, weight).into()), list);
        }
    }
    let sans = defs.families[&FontFamily::Name(family_name(Family::Sans, Weight::W400).into())].clone();
    let mono = defs.families[&FontFamily::Name(family_name(Family::Mono, Weight::W400).into())].clone();
    let hand = std::iter::once("caveat-500".to_owned()).chain(sans.iter().cloned()).collect();
    defs.families.insert(FontFamily::Name(super::letter::HAND.into()), hand);
    defs.families.insert(FontFamily::Proportional, sans);
    defs.families.insert(FontFamily::Monospace, mono);
    defs
}

/// Installs the fonts (at start, and when the choice changes).
pub fn install(ctx: &egui::Context, system: Option<Vec<u8>>) {
    FONT_GEN.fetch_add(1, Ordering::Relaxed);
    ctx.set_fonts(definitions(system));
}

/// Installs bundled fonts with optional PC-only custom font faces.
pub fn install_custom(ctx: &egui::Context, custom: super::font_sets::LoadedFontSet) {
    FONT_GEN.fetch_add(1, Ordering::Relaxed);
    ctx.set_fonts(definitions_with_custom(custom));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_matching_like_the_browser() {
        assert_eq!(css_match(&[400, 600], 500), 400);
        assert_eq!(css_match(&[400, 600], 700), 600);
        assert_eq!(css_match(&[500, 700], 400), 500);
        assert_eq!(css_match(&[500, 700], 600), 700);
        assert_eq!(css_match(&[400], 700), 400);
    }

    #[test]
    fn every_family_and_weight_resolves() {
        let defs = definitions(None);
        for family in [Family::Sans, Family::Display, Family::Mono] {
            for weight in Weight::ALL {
                let list = &defs.families[&FontFamily::Name(family_name(family, weight).into())];
                assert!(defs.font_data.contains_key(&list[0]), "{family:?} {weight:?}");
            }
        }
    }

    /// Comments and chats in these languages must not turn into boxes in any role.
    #[test]
    fn every_role_shows_extended_characters() {
        let ctx = egui::Context::default();
        install(&ctx, None);
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        for family in [Family::Sans, Family::Display, Family::Mono] {
            for weight in Weight::ALL {
                let font = egui::FontId::new(14.0, FontFamily::Name(family_name(family, weight).into()));
                for text in ["简体中文解析器", "繁體中文請這個陣列", "日本語ですカタカナ", "Zażółć gęślą jaźń ñ ã ß"] {
                    assert!(ctx.fonts_mut(|f| f.has_glyphs(&font, text)), "{family:?} {weight:?}: {text}");
                }
            }
        }
    }

    #[test]
    fn a_chosen_extended_face_goes_before_the_bundled_one() {
        let custom = super::super::font_sets::LoadedFontSet {
            extended: vec![(400, INTER_400.to_vec())],
            ..Default::default()
        };
        let defs = definitions_with_custom(custom);
        let list = &defs.families[&FontFamily::Proportional];
        assert_eq!(list[list.len() - 2..], ["custom-extended-0-400", "noto-sans-sc-400"]);
    }
}
