//! Shell prompt detection and band layout in the VT100 grid.
//!
//! Copied 1:1 from Orbit mobile (`agy-pocket/android-egui/src/terminal/prompt.rs`).

use egui::{Color32, Rect, Stroke, pos2};

// SGR foreground tags from Orbit's Bash startup. The terminal grid retains them with the
// text through redraws, wrapping and scrollback.
pub(super) const PROMPT_BODY: vt100::Color = vt100::Color::Rgb(222, 231, 248);
pub(super) const PROMPT_CONTEXT: vt100::Color = vt100::Color::Rgb(180, 198, 235);
pub(super) const PROMPT_CHEVRON: vt100::Color = vt100::Color::Rgb(111, 214, 244);
/// Extra left inset for shell prompt rows so text clears the left orbital accent rail.
pub(super) const PROMPT_PAD_X: f32 = 6.0;

/// A segment separator (`·`) of a tagged Bash prompt. Every one of them is drawn as
/// [`paint_prompt_separator`] instead of the font's dot.
pub(super) fn is_prompt_separator(shell_prompt: bool, fg: vt100::Color, contents: &str) -> bool {
    shell_prompt && fg == PROMPT_CONTEXT && contents == "·"
}

/// A tiny orbit in the separator's cell: a tilted ring (`ring`) with a moon (`moon`) on it.
/// It stays inside the cell, so the grid's column positions don't change.
pub(super) fn paint_prompt_separator(painter: &egui::Painter, cell: Rect, ring: Color32, moon: Color32) {
    let c = pos2(cell.center().x, cell.top() + cell.height() * 0.54);
    let (rx, ry) = ((cell.width() * 0.5).max(3.0), (cell.height() * 0.09).max(1.2));
    let (sin, cos) = (-0.4f32).sin_cos();
    let at = |t: f32| {
        let (x, y) = (rx * t.cos(), ry * t.sin());
        pos2(c.x + x * cos - y * sin, c.y + x * sin + y * cos)
    };
    let points = (0..=24).map(|i| at(i as f32 / 24.0 * std::f32::consts::TAU)).collect();
    painter.add(egui::Shape::closed_line(points, Stroke::new(0.9, ring.gamma_multiply(0.75))));
    painter.circle_filled(c, (cell.height() * 0.06).clamp(1.0, 1.8), ring);
    painter.circle_filled(at(-0.9), (cell.height() * 0.075).clamp(1.2, 2.2), moon);
}

fn has_orbit_prompt_tag(screen: &vt100::Screen, (first, last): (u16, u16)) -> bool {
    (first..=last).any(|row| {
        (0..screen.size().1).any(|col| {
            screen.cell(row, col).is_some_and(|cell| {
                cell.has_contents() && matches!(cell.fgcolor(), PROMPT_BODY | PROMPT_CONTEXT | PROMPT_CHEVRON)
            })
        })
    })
}

pub(super) fn legacy_prompt_input(screen: &vt100::Screen, row: u16) -> bool {
    let at = |col, glyph| screen.cell(row, col).is_some_and(|cell| cell.contents() == glyph);
    at(0, "╰") && at(1, "─") && at(2, "❯")
}

fn logical_line_end(screen: &vt100::Screen, mut row: u16) -> u16 {
    while row + 1 < screen.size().0 && screen.row_wrapped(row) {
        row += 1;
    }
    row
}

pub(super) fn get_prompt_line(screen: &vt100::Screen, row: u16, shell: bool) -> (u16, u16) {
    let mut start = row;
    while start > 0 && screen.row_wrapped(start - 1) {
        start -= 1;
    }
    if shell && start > 0 && legacy_prompt_input(screen, start)
        && screen.cell(start - 1, 0).is_some_and(|cell| cell.contents() == "╭")
    {
        start -= 1;
    }
    (start, logical_line_end(screen, row))
}

/// The prompt line holding the cursor, in visible rows. Scrolling back moves it down the view;
/// `None` once it has left the bottom.
pub(super) fn active_prompt_line(screen: &vt100::Screen, shell: bool) -> Option<(u16, u16)> {
    let row = usize::from(screen.cursor_position().0) + screen.scrollback();
    (row < usize::from(screen.size().0)).then(|| get_prompt_line(screen, row as u16, shell))
}

pub(super) fn prompt_band_rect(host: Rect, win: Rect, (start, end): (u16, u16), cell_h: f32) -> Rect {
    Rect::from_min_max(
        pos2(host.left() - 4.0, host.top() + f32::from(start) * cell_h - 2.0),
        pos2(host.right() + 4.0, host.top() + f32::from(end + 1) * cell_h + 2.0),
    )
    .intersect(win.shrink(2.0))
}

/// Find prompt lines in the visible grid, including legacy Orbit prompts from older bridges.
pub(super) fn past_prompt_lines(screen: &vt100::Screen) -> impl Iterator<Item = (u16, u16)> + '_ {
    let rows = screen.size().0;
    let mut start = 0;
    std::iter::from_fn(move || {
        while start < rows {
            let end = logical_line_end(screen, start);
            let line = start..=end;
            start = end + 1;
            if legacy_prompt_input(screen, *line.start()) {
                return Some(get_prompt_line(screen, *line.start(), true));
            }
            if has_orbit_prompt_tag(screen, (*line.start(), end))
                || screen.cell(*line.start(), 0).is_some_and(|cell| {
                    // The previous in-app Bash prompt was a bold cyan chevron.
                    cell.contents() == "❯" && cell.bold() && cell.fgcolor() == vt100::Color::Idx(6)
                })
            {
                return Some((*line.start(), end));
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn active_prompt_moves_with_scrollback_and_wraps() {
        let mut parser = vt100::Parser::new(6, 20, 20);
        parser.process(b"12345678901234567890abcd");
        assert_eq!(active_prompt_line(parser.screen(), true), Some((0, 1)));
        parser.process(b"\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\nprompt$ ");
        assert_eq!(active_prompt_line(parser.screen(), true), Some((5, 5)));
        parser.screen_mut().set_scrollback(1);
        assert_eq!(active_prompt_line(parser.screen(), true), None);
    }

    #[test]
    fn past_prompt_lines_detects_orbit_tags_and_legacy_prompts() {
        let mut parser = vt100::Parser::new(8, 40, 20);
        parser.process(b"\x1b[38;2;222;231;248m~/acrux\x1b[0m \x1b[38;2;111;214;244m>\x1b[0m ls\r\nfile.rs\r\n");
        parser.process("╭─ dir\r\n╰─❯ echo hi\r\nhi\r\nnext$ ".as_bytes());
        let past: Vec<_> = past_prompt_lines(parser.screen()).collect();
        assert_eq!(past, vec![(0, 0), (2, 3)]);

        let win = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0));
        let host = win.shrink(9.0);
        let band = prompt_band_rect(host, win, (2, 3), 20.0);
        assert!(band.height() > 40.0);
    }
}
