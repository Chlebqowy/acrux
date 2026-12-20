//! `LS_COLORS` support for the Acrux file manager, powered by the `lscolors` crate.
//!
//! Resolves directory/file/symlink/executable/extension styles once when listing a directory
//! (never stating disk per frame) and maps ANSI 0–15, xterm 256-color, and 24-bit RGB values onto
//! Acrux's theme-aware terminal palette ([`crate::ui::terminal::view::xterm_256`]).

use std::path::Path;
use crate::filename_colors::{Rules, rules};

use egui::Color32;
use lscolors::{Color, Indicator, LsColors, Style};

use crate::ui::style::Tokens;
use crate::ui::terminal::view::xterm_256;

/// Palette-independent `LS_COLORS` attributes cached per [`super::DirEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryStyle {
    pub fg: Option<LsColor>,
    pub bg: Option<LsColor>,
    pub bold: bool,
    pub dimmed: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LsColor {
    Ansi(u8),
    Rgb(u8, u8, u8),
}

/// Concrete `egui` colours and font flags for painting a row in the active theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedStyle {
    pub fg: Option<Color32>,
    pub bg: Option<Color32>,
    pub bold: bool,
    pub dimmed: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

impl EntryStyle {
    fn from_ls(style: &Style) -> Option<Self> {
        let out = Self {
            fg: style.foreground.map(LsColor::from_ls),
            bg: style.background.map(LsColor::from_ls),
            bold: style.font_style.bold,
            dimmed: style.font_style.dimmed,
            italic: style.font_style.italic,
            underline: style.font_style.underline,
            strikethrough: style.font_style.strikethrough,
        };
        (out.fg.is_some()
            || out.bg.is_some()
            || out.bold
            || out.dimmed
            || out.italic
            || out.underline
            || out.strikethrough)
            .then_some(out)
    }

    /// Maps cached `LS_COLORS` attributes into concrete colours for the active [`Tokens`].
    pub fn resolve(self, t: &Tokens) -> ResolvedStyle {
        let bg = self.bg.map(|c| c.to_color32(t, false));
        let surface = bg.unwrap_or(t.work.background);
        let mut fg = self
            .fg
            .map(|c| ensure_readable(c.to_color32(t, self.bold), surface));
        if self.dimmed
            && let Some(color) = fg
        {
            fg = Some(color.gamma_multiply(0.68));
        }
        ResolvedStyle {
            fg,
            bg,
            bold: self.bold,
            dimmed: self.dimmed,
            italic: self.italic,
            underline: self.underline,
            strikethrough: self.strikethrough,
        }
    }
}

impl LsColor {
    fn from_ls(color: Color) -> Self {
        match color {
            Color::Black => Self::Ansi(0),
            Color::Red => Self::Ansi(1),
            Color::Green => Self::Ansi(2),
            Color::Yellow => Self::Ansi(3),
            Color::Blue => Self::Ansi(4),
            Color::Magenta => Self::Ansi(5),
            Color::Cyan => Self::Ansi(6),
            Color::White => Self::Ansi(7),
            Color::BrightBlack => Self::Ansi(8),
            Color::BrightRed => Self::Ansi(9),
            Color::BrightGreen => Self::Ansi(10),
            Color::BrightYellow => Self::Ansi(11),
            Color::BrightBlue => Self::Ansi(12),
            Color::BrightMagenta => Self::Ansi(13),
            Color::BrightCyan => Self::Ansi(14),
            Color::BrightWhite => Self::Ansi(15),
            Color::Fixed(idx) => Self::Ansi(idx),
            Color::RGB(r, g, b) => Self::Rgb(r, g, b),
        }
    }

    fn to_color32(self, t: &Tokens, bold: bool) -> Color32 {
        match self {
            // Bold + ANSI 0..7 -> bright 8..15, matching Acrux's terminal view and xterm.
            Self::Ansi(idx) if bold && idx < 8 => xterm_256(idx + 8, t),
            Self::Ansi(idx) => xterm_256(idx, t),
            Self::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        }
    }
}

fn luminance(c: Color32) -> f32 {
    let ch = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let (l1, l2) = (luminance(a), luminance(b));
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

/// Keeps an `LS_COLORS` foreground legible (>= 4.5:1) on light and dark work surfaces without
/// altering colours that already meet contrast.
fn ensure_readable(fg: Color32, on: Color32) -> Color32 {
    if contrast(fg, on) >= 4.5 {
        return fg;
    }
    let goal = if luminance(on) > 0.4 {
        Color32::from_rgb(10, 14, 28)
    } else {
        Color32::from_rgb(245, 248, 255)
    };
    let mix = |t: f32| {
        let lerp = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Color32::from_rgb(lerp(fg.r(), goal.r()), lerp(fg.g(), goal.g()), lerp(fg.b(), goal.b()))
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..10 {
        let mid = (lo + hi) * 0.5;
        if contrast(mix(mid), on) >= 4.5 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    mix(hi)
}

pub fn style_for_local(path: &Path) -> Option<EntryStyle> {
    let rules = rules(None)?;
    let meta = path.symlink_metadata().ok();
    let kind = match meta.as_ref() {
        Some(m) if m.is_symlink() => "ln",
        Some(m) if m.is_dir() => "di",
        #[cfg(unix)]
        Some(m) if std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0 => "ex",
        _ => "fi",
    };
    rules.eza(path.to_str()?, kind).and_then(EntryStyle::from_ls)
        .or_else(|| rules.ls.as_ref()?.style_for_path_with_metadata(path, meta.as_ref()).and_then(EntryStyle::from_ls))
}

pub fn style_for_virtual(name: &str, is_dir: bool) -> Option<EntryStyle> {
    virtual_entry(&*rules(None)?, name, if is_dir { "di" } else { "fi" })
}

pub(super) fn virtual_entry(rules: &Rules, name: &str, kind: &str) -> Option<EntryStyle> {
    rules.eza(name, kind).and_then(EntryStyle::from_ls).or_else(|| {
        let ls = rules.ls.as_ref()?;
        match kind {
            "ln" => ls.style_for_indicator(Indicator::SymbolicLink).and_then(EntryStyle::from_ls),
            "ex" => ls.style_for_indicator(Indicator::ExecutableFile).and_then(EntryStyle::from_ls),
            _ => style_for_virtual_with(ls, name, kind == "di"),
        }
    })
}

pub(crate) fn filename(path: &str, peer: Option<&str>, t: &Tokens) -> Option<Color32> {
    virtual_entry(&*rules(peer)?, path, "fi")?.resolve(t).fg
}

#[cfg(test)]
fn style_for_local_with(ls: &LsColors, path: &Path) -> Option<EntryStyle> {
    ls.style_for_path(path).and_then(EntryStyle::from_ls)
}

fn style_for_virtual_with(ls: &LsColors, name: &str, is_dir: bool) -> Option<EntryStyle> {
    let style = if is_dir {
        ls.style_for_indicator(Indicator::Directory)
    } else {
        ls.style_for_path_with_metadata(Path::new(name), None)
    };
    style.and_then(EntryStyle::from_ls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::config::ThemeMode;
    use crate::orbit::theme::Theme;

    #[test]
    fn parses_types_extensions_and_truecolor_from_ls_colors() {
        let ls = LsColors::from_string("di=01;34:ln=01;36:*.rs=38;2;240;163;94:*.md=3;38;5;114:ow=30;42");
        let theme = Theme::load(ThemeMode::Dark);
        let tokens = Tokens::build(&theme, None, 0.0, 1.0);

        let dir = style_for_virtual_with(&ls, "src", true).unwrap();
        assert!(dir.bold);
        assert_eq!(dir.fg, Some(LsColor::Ansi(4)));
        let dir_res = dir.resolve(&tokens);
        // Bold + ANSI 4 maps to bright blue (12), which tracks the theme's terminal_ansi[0].
        assert_eq!(dir_res.fg, Some(tokens.work.terminal_ansi[0]));

        let rs = style_for_virtual_with(&ls, "main.rs", false).unwrap();
        assert_eq!(rs.fg, Some(LsColor::Rgb(240, 163, 94)));
        assert_eq!(rs.resolve(&tokens).fg, Some(Color32::from_rgb(240, 163, 94)));

        let md = style_for_virtual_with(&ls, "README.md", false).unwrap();
        assert!(md.italic);
        assert_eq!(md.fg, Some(LsColor::Ansi(114)));
        assert!(md.resolve(&tokens).fg.is_some());

        // Contrast stays readable (>= 4.5:1) even on light themes like Starlight.
        let light = Theme::load(ThemeMode::Light);
        let light_tokens = Tokens::build(&light, None, 0.0, 1.0);
        let light_dir_fg = dir.resolve(&light_tokens).fg.unwrap();
        assert!(contrast(light_dir_fg, light_tokens.work.background) >= 4.4);
    }

    #[test]
    fn local_metadata_distinguishes_directories_executables_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("folder");
        std::fs::create_dir(&dir).unwrap();
        let file = tmp.path().join("archive.tar.gz");
        std::fs::write(&file, b"data").unwrap();

        let ls = LsColors::from_string("di=01;34:ex=01;32:*.gz=01;31");
        assert_eq!(style_for_local_with(&ls, &dir).and_then(|s| s.fg), Some(LsColor::Ansi(4)));
        assert_eq!(style_for_local_with(&ls, &file).and_then(|s| s.fg), Some(LsColor::Ansi(1)));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let bin = tmp.path().join("run.sh");
            std::fs::write(&bin, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            let style = style_for_local_with(&ls, &bin).unwrap();
            assert!(style.bold);
            assert_eq!(style.fg, Some(LsColor::Ansi(2)));
        }
    }
}
