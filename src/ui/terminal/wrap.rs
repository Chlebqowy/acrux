//! Variable-width line wrapping for the terminal when its work surface is notched around
//! floating mode-guide cards (disabled automatically while a TUI uses the alternate screen or
//! mouse tracking).

use egui::{Pos2, Rect, pos2};

use super::prompt::PROMPT_PAD_X;
use crate::ui::fx::NotchedSurface;

/// Minimum usable columns for a visual row slot beside a floating guide card (matches
/// `TerminalState::update_size`'s minimum width so narrow slivers beside cards are skipped).
const MIN_SLOT_COLS: usize = 20;

/// One unobstructed horizontal row slot inside a notched terminal surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RowSlot {
    pub y: f32,
    pub left: f32,
    pub right: f32,
    pub cols: usize,
}

/// One placed visual row after wrapping logical terminal lines into [`RowSlot`]s.
#[derive(Debug, Clone)]
pub(super) struct VisualRow {
    pub slot: RowSlot,
    pub logical_idx: usize,
    pub is_prompt: bool,
    pub is_active_prompt: bool,
    /// `(visual_col, orig_row, orig_col)` for every cell painted on this visual row.
    pub cells: Vec<(u16, u16, u16)>,
}

/// Complete wrapped terminal layout for a single frame.
#[derive(Debug, Clone)]
pub(super) struct WrappedLayout {
    pub rows: Vec<VisualRow>,
    /// Mapped cursor `(visual_row_index, visual_col)` when the cursor is on screen.
    pub cursor: Option<(usize, u16)>,
}

/// Returns true when a full-screen TUI is running (alternate screen buffer or mouse tracking).
pub(super) fn is_tui(screen: &vt100::Screen) -> bool {
    screen.alternate_screen() || screen.mouse_protocol_mode() != vt100::MouseProtocolMode::None
}

/// Computes the unobstructed visual row slots inside `notched` for a font cell `(cell_w, cell_h)`
/// with inner padding `pad`.
pub(super) fn build_slots(notched: &NotchedSurface, cell_w: f32, cell_h: f32, pad: f32) -> Vec<RowSlot> {
    let host = notched.inner.shrink(pad);
    if !host.is_positive() || cell_w <= 0.0 || cell_h <= 0.0 {
        return Vec::new();
    }
    let mut slots = Vec::new();
    let mut vr = 0usize;
    loop {
        let y = host.top() + vr as f32 * cell_h;
        if y + cell_h > host.bottom() + 0.5 {
            break;
        }
        vr += 1;
        let mut samples = vec![y + 0.5, y + cell_h - 0.5];
        for b in &notched.bands {
            for edge in [b.top(), b.bottom()] {
                if edge > y + 0.5 && edge < y + cell_h - 0.5 {
                    samples.push((edge - 0.25).max(y + 0.5));
                    samples.push((edge + 0.25).min(y + cell_h - 0.5));
                }
            }
        }
        let mut spans = intervals_at_y(&notched.bands, samples[0]);
        for &sy in &samples[1..] {
            spans = intersect_intervals(&spans, &intervals_at_y(&notched.bands, sy));
            if spans.is_empty() {
                break;
            }
        }
        // Prefer the leftmost horizontal span wide enough for `MIN_SLOT_COLS` so text flows down
        // one continuous column instead of jumping across a floating card mid-line.
        let picked = spans.into_iter().find_map(|(l, r)| {
            let left = l + pad;
            let right = r - pad;
            let cols = ((right - left - PROMPT_PAD_X) / cell_w).floor().max(0.0) as usize;
            (cols >= MIN_SLOT_COLS).then_some(RowSlot { y, left, right, cols })
        });
        if let Some(slot) = picked {
            slots.push(slot);
        }
    }
    slots
}

fn intervals_at_y(bands: &[Rect], y: f32) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = bands
        .iter()
        .filter(|b| b.top() <= y && y <= b.bottom())
        .map(|b| (b.left(), b.right()))
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::with_capacity(out.len());
    for (l, r) in out {
        if let Some(last) = merged.last_mut()
            && l <= last.1 + 1.0
        {
            last.1 = last.1.max(r);
        } else {
            merged.push((l, r));
        }
    }
    merged
}

fn intersect_intervals(a: &[(f32, f32)], b: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for &(l0, r0) in a {
        for &(l1, r1) in b {
            let l = l0.max(l1);
            let r = r0.min(r1);
            if r > l + 0.5 {
                out.push((l, r));
            }
        }
    }
    out
}

#[derive(Clone, Copy)]
struct LogicalCell {
    row: u16,
    col: u16,
    width: u16,
}

struct LogicalLine {
    logical_idx: usize,
    is_prompt: bool,
    is_active_prompt: bool,
    cells: Vec<LogicalCell>,
    /// Index in `0..=cells.len()` where the terminal cursor sits on this line, if any.
    cursor_at: Option<usize>,
}

fn extract_logical_lines(
    screen: &vt100::Screen,
    prompt_bands: &[(u16, u16)],
    active_prompt: Option<(u16, u16)>,
) -> Vec<LogicalLine> {
    let (s_rows, s_cols) = screen.size();
    let (cur_r, cur_c) = screen.cursor_position();
    let has_cursor = screen.scrollback() == 0;

    let mut lines = Vec::new();
    let mut r = 0u16;
    while r < s_rows {
        let start_row = r;
        while r + 1 < s_rows && screen.row_wrapped(r) {
            r += 1;
        }
        let end_row = r;
        r += 1;

        let mut cells = Vec::new();
        let mut last_non_empty = 0usize;
        let mut cursor_at = None;

        for row in start_row..=end_row {
            for col in 0..s_cols {
                let Some(cell) = screen.cell(row, col) else { continue };
                if cell.is_wide_continuation() {
                    continue;
                }
                if has_cursor && row == cur_r && col == cur_c {
                    cursor_at = Some(cells.len());
                }
                let width = if cell.is_wide() { 2 } else { 1 };
                let non_empty = cell.has_contents() || cell.bgcolor() != vt100::Color::Default;
                cells.push(LogicalCell { row, col, width });
                if non_empty {
                    last_non_empty = cells.len();
                }
            }
            if has_cursor && row == cur_r && cur_c >= s_cols {
                cursor_at = Some(cells.len());
            }
        }

        let keep_len = last_non_empty.max(cursor_at.unwrap_or(0));
        cells.truncate(keep_len);

        let is_prompt = prompt_bands.iter().any(|&(s, e)| start_row <= e && end_row >= s);
        let is_active_prompt = active_prompt.is_some_and(|(s, e)| start_row <= e && end_row >= s);
        let logical_idx = lines.len();
        lines.push(LogicalLine { logical_idx, is_prompt, is_active_prompt, cells, cursor_at });
    }

    // Drop trailing completely empty lines after the last non-empty / cursor line so fresh shells
    // start at the top unobstructed slot instead of pushing text upward.
    let last_used = lines
        .iter()
        .rposition(|l| !l.cells.is_empty() || l.cursor_at.is_some())
        .unwrap_or(0);
    if !lines.is_empty() {
        lines.truncate(last_used + 1);
    }
    lines
}

type WrappedGroup = (Vec<VisualRow>, Option<(usize, u16)>);

/// Wraps one `line` across `slots[start..end]`. Returns `Some((rows, cursor_offset))` if the
/// entire line (including any cursor) fits within those slots, or `None` if it overflows.
fn wrap_line_into(line: &LogicalLine, slots: &[RowSlot]) -> Option<WrappedGroup> {
    if slots.is_empty() {
        return None;
    }
    if line.cells.is_empty() {
        let cursor = line.cursor_at.map(|_| (0, 0));
        return Some((
            vec![VisualRow {
                slot: slots[0],
                logical_idx: line.logical_idx,
                is_prompt: line.is_prompt,
                is_active_prompt: line.is_active_prompt,
                cells: Vec::new(),
            }],
            cursor,
        ));
    }

    let mut out = Vec::new();
    let mut cursor_pos = None;
    let mut idx = 0usize;
    let mut slot_i = 0usize;

    while idx < line.cells.len() {
        if slot_i >= slots.len() {
            return None;
        }
        let slot = slots[slot_i];
        let max_cols = slot.cols.max(1) as u16;
        let mut vcol = 0u16;
        let mut row_cells = Vec::new();

        while idx < line.cells.len() {
            let c = line.cells[idx];
            if vcol > 0 && vcol + c.width > max_cols {
                break;
            }
            if line.cursor_at == Some(idx) {
                cursor_pos = Some((out.len(), vcol));
            }
            row_cells.push((vcol, c.row, c.col));
            vcol += c.width;
            idx += 1;
        }

        // Handle cursor immediately after the final cell of the line.
        if idx == line.cells.len() && line.cursor_at == Some(idx) {
            if vcol < max_cols {
                cursor_pos = Some((out.len(), vcol));
            } else if slot_i + 1 < slots.len() {
                out.push(VisualRow {
                    slot,
                    logical_idx: line.logical_idx,
                    is_prompt: line.is_prompt,
                    is_active_prompt: line.is_active_prompt,
                    cells: row_cells,
                });
                slot_i += 1;
                cursor_pos = Some((out.len(), 0));
                out.push(VisualRow {
                    slot: slots[slot_i],
                    logical_idx: line.logical_idx,
                    is_prompt: line.is_prompt,
                    is_active_prompt: line.is_active_prompt,
                    cells: Vec::new(),
                });
                return Some((out, cursor_pos));
            } else {
                cursor_pos = Some((out.len(), max_cols.saturating_sub(1)));
            }
        }

        out.push(VisualRow {
            slot,
            logical_idx: line.logical_idx,
            is_prompt: line.is_prompt,
            is_active_prompt: line.is_active_prompt,
            cells: row_cells,
        });
        slot_i += 1;
    }

    Some((out, cursor_pos))
}

/// Wraps the visible terminal `screen` into `slots`.
/// When all lines fit from the top slot down, they start at `slots[0]`; when they overflow, the
/// suffix is anchored to the bottom slot so the active prompt and cursor remain visible.
pub(super) fn layout_wrapped(
    screen: &vt100::Screen,
    slots: &[RowSlot],
    prompt_bands: &[(u16, u16)],
    active_prompt: Option<(u16, u16)>,
) -> WrappedLayout {
    if slots.is_empty() {
        return WrappedLayout { rows: Vec::new(), cursor: None };
    }
    let lines = extract_logical_lines(screen, prompt_bands, active_prompt);
    if lines.is_empty() {
        return WrappedLayout { rows: Vec::new(), cursor: None };
    }

    // 1. Try top-aligned forward wrap first.
    let mut top_rows = Vec::new();
    let mut top_cursor = None;
    let mut slot_i = 0usize;
    let mut fits = true;
    for line in &lines {
        if let Some((rows, cur)) = wrap_line_into(line, &slots[slot_i..]) {
            if let Some((r_off, vcol)) = cur {
                top_cursor = Some((top_rows.len() + r_off, vcol));
            }
            slot_i += rows.len();
            top_rows.extend(rows);
        } else {
            fits = false;
            break;
        }
    }
    if fits {
        return WrappedLayout { rows: top_rows, cursor: top_cursor };
    }

    // 2. Overflow: pack logical lines from the bottom slot upward so the latest output and cursor
    //    land cleanly at the bottom, with every visual row wrapped to its own slot's width.
    let mut placed_groups: Vec<WrappedGroup> = Vec::new();
    let mut slot_end = slots.len();
    for line in lines.iter().rev() {
        if slot_end == 0 {
            break;
        }
        let mut matched = None;
        for k in 1..=slot_end {
            if let Some(res) = wrap_line_into(line, &slots[slot_end - k..slot_end])
                && res.0.len() <= k
            {
                // Re-wrap tightly into the exact last `res.0.len()` slots when `res.0.len() < k`.
                let used = res.0.len();
                let exact = if used == k {
                    res
                } else {
                    wrap_line_into(line, &slots[slot_end - used..slot_end]).unwrap_or(res)
                };
                matched = Some(exact);
                break;
            }
        }
        if let Some(group) = matched {
            slot_end -= group.0.len();
            placed_groups.push(group);
        } else {
            // Single logical line longer than all remaining slots: keep its trailing visual rows.
            let fallback_cols = slots[0].cols.max(1);
            let mut virtual_slots = Vec::new();
            let extra = (line.cells.len() / fallback_cols).saturating_add(2);
            for _ in 0..extra {
                virtual_slots.push(slots[0]);
            }
            virtual_slots.extend_from_slice(&slots[..slot_end]);
            if let Some((mut rows, cur)) = wrap_line_into(line, &virtual_slots) {
                let drop_n = rows.len().saturating_sub(slot_end);
                rows.drain(..drop_n);
                let n = rows.len();
                for (row, &slot) in rows.iter_mut().zip(&slots[..n]) {
                    row.slot = slot;
                }
                let mapped_cur = cur.and_then(|(r, c)| r.checked_sub(drop_n).map(|nr| (nr, c)));
                placed_groups.push((rows, mapped_cur));
            }
            break;
        }
    }

    placed_groups.reverse();
    let mut rows = Vec::with_capacity(slots.len());
    let mut cursor = None;
    for (group_rows, group_cur) in placed_groups {
        if let Some((r_off, vcol)) = group_cur {
            cursor = Some((rows.len() + r_off, vcol));
        }
        rows.extend(group_rows);
    }
    WrappedLayout { rows, cursor }
}

impl WrappedLayout {
    /// Maps a pointer position back to `(orig_row, orig_col)` in the VT100 grid for drag selection.
    pub(super) fn cell_at(&self, pos: Pos2, cell_w: f32, cell_h: f32) -> Option<(u16, u16)> {
        if self.rows.is_empty() {
            return None;
        }
        let vr = self
            .rows
            .iter()
            .find(|r| pos.y >= r.slot.y && pos.y < r.slot.y + cell_h)
            .unwrap_or_else(|| {
                if pos.y < self.rows[0].slot.y {
                    &self.rows[0]
                } else {
                    self.rows.last().expect("non-empty")
                }
            });
        let pad_x = if vr.is_prompt { PROMPT_PAD_X } else { 0.0 };
        let target_vcol = ((pos.x - vr.slot.left - pad_x) / cell_w).floor().max(0.0) as u16;
        if let Some(&(_, r, c)) = vr.cells.iter().rev().find(|&&(vcol, _, _)| vcol <= target_vcol) {
            Some((r, c))
        } else {
            vr.cells.first().map(|&(_, r, c)| (r, c))
        }
    }

    /// Groups consecutive visual rows of each prompt logical line that share a horizontal slot
    /// span into `(band_rect, is_active, cursor_x)` tuples for Orbit's prompt highlight painting.
    pub(super) fn prompt_segments(&self, win: Rect, cell_w: f32, cell_h: f32) -> Vec<(Rect, bool, Option<f32>)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.rows.len() {
            if !self.rows[i].is_prompt {
                i += 1;
                continue;
            }
            let start = i;
            let logical = self.rows[i].logical_idx;
            let left = self.rows[i].slot.left;
            let right = self.rows[i].slot.right;
            let active = self.rows[i].is_active_prompt;
            while i + 1 < self.rows.len()
                && self.rows[i + 1].is_prompt
                && self.rows[i + 1].logical_idx == logical
                && (self.rows[i + 1].slot.left - left).abs() < 0.5
                && (self.rows[i + 1].slot.right - right).abs() < 0.5
            {
                i += 1;
            }
            let rect = Rect::from_min_max(
                pos2(left - 4.0, self.rows[start].slot.y - 2.0),
                pos2(right + 4.0, self.rows[i].slot.y + cell_h + 2.0),
            )
            .intersect(win.shrink(2.0));
            let cursor_x = self.cursor.and_then(|(vr, vcol)| {
                (active && vr >= start && vr <= i).then(|| left + PROMPT_PAD_X + (f32::from(vcol) + 0.5) * cell_w)
            });
            out.push((rect, active, cursor_x));
            i += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_long_shell_lines_around_top_right_notch_and_expands_below() {
        let surface = Rect::from_min_max(pos2(312.0, 90.0), pos2(1128.0, 600.0));
        let switch = Rect::from_min_max(pos2(798.0, 52.0), pos2(1128.0, 308.0));
        let notched = NotchedSurface::compute(surface, &[switch], 8.0);
        let slots = build_slots(&notched, 8.0, 16.0, 8.0);
        assert!(!slots.is_empty());
        // Top slots beside the cutout are narrower than bottom slots below it.
        assert!(slots[0].cols < slots.last().unwrap().cols);
        assert!(slots[0].right <= switch.left() - 8.0);
        assert!(slots.last().unwrap().right > switch.left());

        let mut parser = vt100::Parser::new(slots.len() as u16, slots.last().unwrap().cols as u16, 100);
        let long_line = "0123456789".repeat(8); // 80 chars: wraps beside notch, fits in bottom
        parser.process(format!("{long_line}\r\nprompt$ ").as_bytes());
        let wrapped = layout_wrapped(parser.screen(), &slots, &[], None);
        // 80 chars should wrap across 2 visual rows in the narrow top region, plus 1 row for prompt.
        assert_eq!(wrapped.rows.len(), 3);
        assert!(wrapped.rows[0].cells.len() <= slots[0].cols);
        assert!(wrapped.rows[1].cells.len() <= slots[1].cols);
        assert_eq!(wrapped.cursor, Some((2, 8)));
    }

    #[test]
    fn tui_detection_triggers_on_alternate_screen_and_mouse_protocol() {
        let mut parser = vt100::Parser::new(24, 80, 100);
        assert!(!is_tui(parser.screen()));
        parser.process(b"\x1b[?1049h");
        assert!(is_tui(parser.screen()));
        parser.process(b"\x1b[?1049l");
        assert!(!is_tui(parser.screen()));
        parser.process(b"\x1b[?1000h");
        assert!(is_tui(parser.screen()));
    }

    #[test]
    fn overflow_anchors_latest_lines_and_cursor_to_bottom_slot() {
        let surface = Rect::from_min_max(pos2(312.0, 90.0), pos2(1128.0, 420.0));
        let switch = Rect::from_min_max(pos2(798.0, 52.0), pos2(1128.0, 260.0));
        let notched = NotchedSurface::compute(surface, &[switch], 8.0);
        let slots = build_slots(&notched, 8.0, 16.0, 8.0);
        let mut parser = vt100::Parser::new(40, 80, 100);
        for i in 0..30 {
            parser.process(format!("line-{i:02} {}", "x".repeat(60)).as_bytes());
            parser.process(b"\r\n");
        }
        parser.process(b"end$ ");
        let wrapped = layout_wrapped(parser.screen(), &slots, &[], None);
        assert_eq!(wrapped.rows.len(), slots.len());
        assert_eq!(wrapped.cursor, Some((slots.len() - 1, 5)));
    }
}
