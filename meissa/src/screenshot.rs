use crate::state::AppState;
use crate::theme::Theme;
use crate::ui;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use anyhow::{Context, Result};
use image::{Rgb, RgbImage};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use std::path::Path;

/// The em size: Windows Terminal's default 12 pt at 96 dpi.
const FONT_PX: f32 = 16.0;
const PAD_PX: u32 = 12;

/// Render the current AppState headlessly at `(cols, rows)` into a crisp PNG file,
/// and return any double-border audit findings.
pub fn render_to_png(
    state: &AppState,
    links: &crate::links::Links,
    settings: &crate::settings::SettingsSheet,
    cols: u16,
    rows: u16,
    out_path: &Path,
) -> Result<Vec<String>> {
    let backend = TestBackend::new(cols, rows);
    let mut terminal = Terminal::new(backend)?;
    terminal.draw(|frame| ui::render(frame, state, links, settings))?;
    let buf = terminal.backend().buffer().clone();

    let findings = audit_no_double_borders(&buf);

    let fonts = load_fonts()?;
    let regular = FontRef::try_from_slice(&fonts.regular).context("Invalid monospace TTF font")?;
    let (bold, italic, bold_italic, fallback) =
        (parse_font(&fonts.bold), parse_font(&fonts.italic), parse_font(&fonts.bold_italic), parse_font(&fonts.fallback));
    // PxScale is the font's full height; scale it so the em is FONT_PX, as terminals size fonts.
    let em = regular.units_per_em().unwrap_or(1000.0);
    let scale = PxScale::from(FONT_PX * regular.height_unscaled() / em);
    let scaled = regular.as_scaled(scale);
    // Cell size from the font's own metrics, as a terminal lays it out.
    let cw = scaled.h_advance(regular.glyph_id('M')).round().max(1.0) as u32;
    let chh = (scaled.ascent() - scaled.descent() + scaled.line_gap()).ceil().max(1.0) as u32;
    let baseline = scaled.ascent().round() as i32;

    let default_bg = Theme::color_to_rgb(crate::theme::of(state).bg, (31, 32, 35));
    let default_fg = Theme::color_to_rgb(crate::theme::of(state).text, (226, 233, 255));

    let img_w = cols as u32 * cw + PAD_PX * 2;
    let img_h = rows as u32 * chh + PAD_PX * 2;
    let mut img = RgbImage::from_pixel(img_w, img_h, Rgb([default_bg.0, default_bg.1, default_bg.2]));

    for row in 0..rows {
        for col in 0..cols {
            let cell = &buf[(col, row)];
            let x0 = PAD_PX + col as u32 * cw;
            let y0 = PAD_PX + row as u32 * chh;

            let (mut bg, mut fg) = (resolve_color(cell.bg, default_bg), resolve_color(cell.fg, default_fg));
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut bg, &mut fg);
            }
            fill_rect(&mut img, x0, y0, cw, chh, bg);

            let ch = cell.symbol().chars().next().unwrap_or(' ');
            if ch != ' ' && !draw_vector_glyph(&mut img, x0, y0, cw, chh, ch, fg, bg) {
                let m = cell.modifier;
                let styled = match (m.contains(Modifier::BOLD), m.contains(Modifier::ITALIC)) {
                    (true, true) => bold_italic.as_ref().or(bold.as_ref()),
                    (true, false) => bold.as_ref(),
                    (false, true) => italic.as_ref(),
                    _ => None,
                };
                let font = styled.unwrap_or(&regular);
                let font = if font.glyph_id(ch).0 == 0 { fallback.as_ref().unwrap_or(font) } else { font };
                let fg = if m.contains(Modifier::DIM) { blend_rgb(fg, bg, 0.4) } else { fg };
                draw_glyph(&mut img, font, scale, ch, x0, y0 as i32 + baseline, fg);
            }
            let line_fg = resolve_color(cell.fg, default_fg);
            if cell.modifier.contains(Modifier::UNDERLINED) {
                fill_rect(&mut img, x0, y0 + baseline as u32 + 2, cw, 1, line_fg);
            }
            if cell.modifier.contains(Modifier::CROSSED_OUT) {
                fill_rect(&mut img, x0, y0 + chh / 2 + 1, cw, 1, line_fg);
            }
        }
    }

    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    img.save(out_path)
        .with_context(|| format!("Failed to save PNG to {}", out_path.display()))?;
    Ok(findings)
}

/// Verify that no adjacent vertical double borders (`││`) or adjacent horizontal
/// double borders (`──` on consecutive rows) appear in the rendered buffer.
pub fn audit_no_double_borders(buf: &Buffer) -> Vec<String> {
    let mut issues = Vec::new();
    let area = buf.area;

    // Check adjacent vertical lines: ││
    for y in 0..area.height {
        for x in 0..area.width.saturating_sub(1) {
            let a = buf[(x, y)].symbol();
            let b = buf[(x + 1, y)].symbol();
            if is_vertical_border(a) && is_vertical_border(b) {
                issues.push(format!("Double vertical border `{a}{b}` at ({x}, {y})"));
            }
        }
    }

    // Check stacked horizontal lines (at least 4 consecutive columns of ─ on row y and y+1)
    for y in 0..area.height.saturating_sub(1) {
        let mut run = 0u16;
        for x in 0..area.width {
            let a = buf[(x, y)].symbol();
            let b = buf[(x, y + 1)].symbol();
            if is_horizontal_border(a) && is_horizontal_border(b) {
                run += 1;
                if run == 4 {
                    issues.push(format!("Double horizontal border at rows {y}/{} col {x}", y + 1));
                }
            } else {
                run = 0;
            }
        }
    }

    issues
}

fn is_vertical_border(s: &str) -> bool {
    matches!(s, "│" | "┃" | "║")
}

fn is_horizontal_border(s: &str) -> bool {
    matches!(s, "─" | "━" | "═")
}

fn resolve_color(c: Color, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Reset => fallback,
        _ => fallback,
    }
}

fn fill_rect(img: &mut RgbImage, x0: u32, y0: u32, w: u32, h: u32, rgb: (u8, u8, u8)) {
    let p = Rgb([rgb.0, rgb.1, rgb.2]);
    let max_x = (x0 + w).min(img.width());
    let max_y = (y0 + h).min(img.height());
    for y in y0..max_y {
        for x in x0..max_x {
            img.put_pixel(x, y, p);
        }
    }
}

fn parse_font(bytes: &Option<Vec<u8>>) -> Option<FontRef<'_>> {
    bytes.as_deref().and_then(|b| FontRef::try_from_slice(b).ok())
}

fn blend_rgb(a: (u8, u8, u8), b: (u8, u8, u8), k: f32) -> (u8, u8, u8) {
    let m = |x: u8, y: u8| (x as f32 * (1.0 - k) + y as f32 * k).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// One glyph with its left edge at `x0` and its baseline at `baseline`, alpha-blended.
fn draw_glyph(img: &mut RgbImage, font: &FontRef<'_>, scale: PxScale, ch: char, x0: u32, baseline: i32, fg: (u8, u8, u8)) {
    let glyph = font.glyph_id(ch).with_scale_and_position(scale, ab_glyph::point(x0 as f32, baseline as f32));
    let Some(outlined) = font.outline_glyph(glyph) else { return };
    let bounds = outlined.px_bounds();
    let (w, h) = (img.width(), img.height());
    outlined.draw(|gx, gy, cov| {
        let px = bounds.min.x as i32 + gx as i32;
        let py = bounds.min.y as i32 + gy as i32;
        if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
            let dst = img.get_pixel(px as u32, py as u32);
            let (r, g, b) = blend_rgb((dst[0], dst[1], dst[2]), fg, cov.clamp(0.0, 1.0));
            img.put_pixel(px as u32, py as u32, Rgb([r, g, b]));
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_vector_glyph(img: &mut RgbImage, x0: u32, y0: u32, cw: u32, chh: u32, ch: char, fg: (u8, u8, u8), bg: (u8, u8, u8)) -> bool {
    let cx = x0 + cw / 2;
    let cy = y0 + chh / 2;
    match ch {
        '│' => {
            fill_rect(img, cx, y0, 1, chh, fg);
            true
        }
        '─' => {
            fill_rect(img, x0, cy, cw, 1, fg);
            true
        }
        '┌' | '╭' => {
            fill_rect(img, cx, cy, cw - cw / 2, 1, fg);
            fill_rect(img, cx, cy, 1, chh - chh / 2, fg);
            true
        }
        '┐' | '╮' => {
            fill_rect(img, x0, cy, cw / 2 + 1, 1, fg);
            fill_rect(img, cx, cy, 1, chh - chh / 2, fg);
            true
        }
        '└' | '╰' => {
            fill_rect(img, cx, y0, 1, chh / 2 + 1, fg);
            fill_rect(img, cx, cy, cw - cw / 2, 1, fg);
            true
        }
        '┘' | '╯' => {
            fill_rect(img, cx, y0, 1, chh / 2 + 1, fg);
            fill_rect(img, x0, cy, cw / 2 + 1, 1, fg);
            true
        }
        '├' => {
            fill_rect(img, cx, y0, 1, chh, fg);
            fill_rect(img, cx, cy, cw - cw / 2, 1, fg);
            true
        }
        '┤' => {
            fill_rect(img, cx, y0, 1, chh, fg);
            fill_rect(img, x0, cy, cw / 2 + 1, 1, fg);
            true
        }
        '┬' => {
            fill_rect(img, x0, cy, cw, 1, fg);
            fill_rect(img, cx, cy, 1, chh - chh / 2, fg);
            true
        }
        '┴' => {
            fill_rect(img, x0, cy, cw, 1, fg);
            fill_rect(img, cx, y0, 1, chh / 2 + 1, fg);
            true
        }
        '┼' => {
            fill_rect(img, x0, cy, cw, 1, fg);
            fill_rect(img, cx, y0, 1, chh, fg);
            true
        }
        '▎' => {
            fill_rect(img, x0, y0, 2, chh, fg);
            true
        }
        '▍' => {
            fill_rect(img, x0, y0 + chh / 10, cw * 2 / 5, chh - chh / 5, fg);
            true
        }
        '█' => {
            fill_rect(img, x0, y0 + chh / 4, cw, chh / 2, fg);
            true
        }
        '░' => {
            fill_rect(img, x0, y0 + chh * 2 / 5, cw, chh / 5, fg);
            true
        }
        // Half blocks (the icon's fallback rendering): exact halves, no font gaps.
        '▀' => {
            fill_rect(img, x0, y0, cw, chh / 2, fg);
            fill_rect(img, x0, y0 + chh / 2, cw, chh - chh / 2, bg);
            true
        }
        '▄' => {
            fill_rect(img, x0, y0, cw, chh / 2, bg);
            fill_rect(img, x0, y0 + chh / 2, cw, chh - chh / 2, fg);
            true
        }
        _ => false,
    }
}

/// The faces of the user's terminal font: Windows Terminal's default profile uses JetBrainsMono
/// Nerd Font, so screenshots use it too (then plain JetBrains Mono, Cascadia, DejaVu).
struct Fonts {
    regular: Vec<u8>,
    bold: Option<Vec<u8>>,
    italic: Option<Vec<u8>>,
    bold_italic: Option<Vec<u8>>,
    /// For glyphs the main font lacks.
    fallback: Option<Vec<u8>>,
}

fn font_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(std::path::PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
    }
    dirs.push(r"C:\Windows\Fonts".into());
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local/share/fonts"));
        dirs.push(home.join(".fonts"));
    }
    for d in [
        "/usr/share/fonts/TTF",
        "/usr/share/fonts/truetype/jetbrains-mono",
        "/usr/share/fonts/truetype/dejavu",
        "/usr/share/fonts/dejavu-sans-mono-fonts",
        "assets/fonts",
        "../assets/fonts",
    ] {
        dirs.push(d.into());
    }
    dirs
}

fn find_font(names: &[&str]) -> Option<Vec<u8>> {
    let dirs = font_dirs();
    names.iter().find_map(|name| dirs.iter().find_map(|d| std::fs::read(d.join(name)).ok()))
}

fn load_fonts() -> Result<Fonts> {
    for family in ["JetBrainsMonoNerdFont", "JetBrainsMonoNFM", "JetBrainsMono"] {
        if let Some(regular) = find_font(&[&format!("{family}-Regular.ttf")]) {
            return Ok(Fonts {
                regular,
                bold: find_font(&[&format!("{family}-Bold.ttf")]),
                italic: find_font(&[&format!("{family}-Italic.ttf")]),
                bold_italic: find_font(&[&format!("{family}-BoldItalic.ttf")]),
                fallback: find_font(&["CascadiaMono.ttf", "seguisym.ttf", "DejaVuSansMono.ttf"]),
            });
        }
    }
    let regular = find_font(&["CascadiaMono.ttf", "consola.ttf", "DejaVuSansMono.ttf"])
        .context("No monospace TTF font found for headless screenshot rendering")?;
    Ok(Fonts { regular, bold: None, italic: None, bold_italic: None, fallback: find_font(&["seguisym.ttf"]) })
}

// Kept light on purpose (Meissa is developed on a laptop): one frame, one size.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, ThemeMode};
    use crate::demo::{DemoScenario, apply_demo};

    #[test]
    fn populated_frame_has_no_double_borders() {
        let mut state = AppState::new("workspace".to_string(), AppConfig::default());
        state.set_theme(ThemeMode::Dark);
        apply_demo(&mut state, DemoScenario::Populated);
        let mut terminal = Terminal::new(TestBackend::new(120, 36)).unwrap();
        let settings = crate::settings::SettingsSheet::new(true);
        terminal.draw(|frame| ui::render(frame, &state, &Default::default(), &settings)).unwrap();
        let issues = audit_no_double_borders(terminal.backend().buffer());
        assert!(issues.is_empty(), "{issues:?}");
    }
}
