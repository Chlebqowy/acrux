use crate::state::AppState;
use crate::theme::Theme;
use crate::ui;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use anyhow::{Context, Result};
use image::{Rgb, RgbImage};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;
use ratatui::Terminal;
use std::path::Path;

const CELL_W: u32 = 10;
const CELL_H: u32 = 20;
const FONT_SIZE: f32 = 15.5;
const PAD_PX: u32 = 12;

/// Render the current AppState headlessly at `(cols, rows)` into a crisp PNG file,
/// and return any double-border audit findings.
pub fn render_to_png(state: &AppState, cols: u16, rows: u16, out_path: &Path) -> Result<Vec<String>> {
    let backend = TestBackend::new(cols, rows);
    let mut terminal = Terminal::new(backend)?;
    terminal.draw(|frame| ui::render(frame, state))?;
    let buf = terminal.backend().buffer().clone();

    let findings = audit_no_double_borders(&buf);

    let font_bytes = load_system_mono_font()?;
    let font = FontRef::try_from_slice(&font_bytes).context("Invalid monospace TTF font")?;
    let scale = PxScale::from(FONT_SIZE);
    let scaled = font.as_scaled(scale);
    let baseline = scaled.ascent().round() as i32 + 2;

    let default_bg = Theme::color_to_rgb(crate::theme::of(state).bg, (31, 32, 35));
    let default_fg = Theme::color_to_rgb(crate::theme::of(state).text, (226, 233, 255));

    let img_w = cols as u32 * CELL_W + PAD_PX * 2;
    let img_h = rows as u32 * CELL_H + PAD_PX * 2;
    let mut img = RgbImage::from_pixel(img_w, img_h, Rgb([default_bg.0, default_bg.1, default_bg.2]));

    for row in 0..rows {
        for col in 0..cols {
            let cell = &buf[(col, row)];
            let x0 = PAD_PX + col as u32 * CELL_W;
            let y0 = PAD_PX + row as u32 * CELL_H;

            let bg = resolve_color(cell.bg, default_bg);
            let fg = resolve_color(cell.fg, default_fg);

            // Fill cell background
            fill_rect(&mut img, x0, y0, CELL_W, CELL_H, bg);

            let sym = cell.symbol();
            let ch = sym.chars().next().unwrap_or(' ');
            if ch == ' ' {
                continue;
            }

            // Crisp vector drawing for box-drawing & block elements
            if draw_vector_glyph(&mut img, x0, y0, ch, fg) {
                continue;
            }

            // Rasterize glyph with ab_glyph
            let glyph_id = font.glyph_id(ch);
            let glyph = glyph_id.with_scale_and_position(
                scale,
                ab_glyph::point(x0 as f32 + 1.0, (y0 as i32 + baseline) as f32),
            );
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px >= 0 && py >= 0 && (px as u32) < img_w && (py as u32) < img_h {
                        let a = cov.clamp(0.0, 1.0);
                        let dst = img.get_pixel(px as u32, py as u32);
                        let r = (dst[0] as f32 * (1.0 - a) + fg.0 as f32 * a).round() as u8;
                        let g = (dst[1] as f32 * (1.0 - a) + fg.1 as f32 * a).round() as u8;
                        let b = (dst[2] as f32 * (1.0 - a) + fg.2 as f32 * a).round() as u8;
                        img.put_pixel(px as u32, py as u32, Rgb([r, g, b]));
                    }
                });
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

fn draw_vector_glyph(img: &mut RgbImage, x0: u32, y0: u32, ch: char, fg: (u8, u8, u8)) -> bool {
    let cx = x0 + CELL_W / 2;
    let cy = y0 + CELL_H / 2;
    match ch {
        '│' => {
            fill_rect(img, cx, y0, 1, CELL_H, fg);
            true
        }
        '─' => {
            fill_rect(img, x0, cy, CELL_W, 1, fg);
            true
        }
        '┌' | '╭' => {
            fill_rect(img, cx, cy, CELL_W - CELL_W / 2, 1, fg);
            fill_rect(img, cx, cy, 1, CELL_H - CELL_H / 2, fg);
            true
        }
        '┐' | '╮' => {
            fill_rect(img, x0, cy, CELL_W / 2 + 1, 1, fg);
            fill_rect(img, cx, cy, 1, CELL_H - CELL_H / 2, fg);
            true
        }
        '└' | '╰' => {
            fill_rect(img, cx, y0, 1, CELL_H / 2 + 1, fg);
            fill_rect(img, cx, cy, CELL_W - CELL_W / 2, 1, fg);
            true
        }
        '┘' | '╯' => {
            fill_rect(img, cx, y0, 1, CELL_H / 2 + 1, fg);
            fill_rect(img, x0, cy, CELL_W / 2 + 1, 1, fg);
            true
        }
        '├' => {
            fill_rect(img, cx, y0, 1, CELL_H, fg);
            fill_rect(img, cx, cy, CELL_W - CELL_W / 2, 1, fg);
            true
        }
        '┤' => {
            fill_rect(img, cx, y0, 1, CELL_H, fg);
            fill_rect(img, x0, cy, CELL_W / 2 + 1, 1, fg);
            true
        }
        '┬' => {
            fill_rect(img, x0, cy, CELL_W, 1, fg);
            fill_rect(img, cx, cy, 1, CELL_H - CELL_H / 2, fg);
            true
        }
        '┴' => {
            fill_rect(img, x0, cy, CELL_W, 1, fg);
            fill_rect(img, cx, y0, 1, CELL_H / 2 + 1, fg);
            true
        }
        '┼' => {
            fill_rect(img, x0, cy, CELL_W, 1, fg);
            fill_rect(img, cx, y0, 1, CELL_H, fg);
            true
        }
        '▎' => {
            fill_rect(img, x0, y0, 2, CELL_H, fg);
            true
        }
        '▍' => {
            fill_rect(img, x0, y0 + 2, 4, CELL_H - 4, fg);
            true
        }
        '█' => {
            fill_rect(img, x0, y0 + 5, CELL_W, CELL_H - 10, fg);
            true
        }
        '░' => {
            fill_rect(img, x0, y0 + 8, CELL_W, 4, fg);
            true
        }
        _ => false,
    }
}

fn load_system_mono_font() -> Result<Vec<u8>> {
    let candidates = [
        // Windows
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        r"C:\Windows\Fonts\consola.ttf",
        r"C:\Windows\Fonts\CascadiaCode.ttf",
        // Linux
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
        // macOS
        "/System/Library/Fonts/Menlo.ttc",
    ];
    for p in candidates {
        if let Ok(bytes) = std::fs::read(p) {
            return Ok(bytes);
        }
    }
    anyhow::bail!("No system monospace TTF font found for headless screenshot rendering")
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
        terminal.draw(|frame| ui::render(frame, &state)).unwrap();
        let issues = audit_no_double_borders(terminal.backend().buffer());
        assert!(issues.is_empty(), "{issues:?}");
    }
}
