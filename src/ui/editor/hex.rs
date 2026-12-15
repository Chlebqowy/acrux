//! Virtualized hex + ASCII byte editor for [`super::EditorMode::Hex`].
//!
//! Ported from Orbit mobile (`agy-pocket/android-egui/src/hex_editor.rs`) and adapted to Acrux's
//! [`Tokens`] and desktop input: offset gutter, 16-col (or 8-col on narrow panes) hex byte grid,
//! synchronized ASCII column (`0x00` and non-printable bytes render as `.`), direct keyboard
//! navigation/typing, and a compact selected-byte edit bar.

use egui::{CornerRadius, Key, Modifiers, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::ui::fonts::{self, Family, TextStyle, Weight};
use crate::ui::fx;
use crate::ui::paint::fade;
use crate::ui::style::Tokens;
use crate::ui::tui_key::{KeyLook, TuiKey};

use super::history::History;
/// 2 MB virtualized limit (matches Orbit mobile).
pub const MAX_HEX_BYTES: usize = 2 * 1024 * 1024;

// The selected-byte bar: its 30 pt row plus padding, stroke and bottom margin.
const EDIT_BAR_H: f32 = 40.0;
const HEX_PAD_L: f32 = 6.0;
const MID_GAP: f32 = 6.0;
const DIV_GAP: f32 = 8.0;
const HEX_PAD_R: f32 = 6.0;

/// Column widths of the byte table for one character width (Orbit's `Columns`).
struct Columns {
    /// Bytes per row.
    cols: usize,
    offset_w: f32,
    byte_w: f32,
    ascii_w: f32,
}

impl Columns {
    /// 16 bytes per row where they fit, else 8, else 4, so the ASCII preview is never cut off.
    fn fit(avail_w: f32, char_w: f32, offset_chars: usize) -> Self {
        let at = |cols| Self {
            cols,
            offset_w: offset_chars as f32 * char_w + 8.0,
            byte_w: (char_w * 2.0 + 5.0).ceil(),
            ascii_w: (char_w + 1.5).ceil(),
        };
        [16, 8].into_iter().map(at).find(|c| c.width() <= avail_w).unwrap_or_else(|| at(4))
    }

    fn hex_w(&self) -> f32 {
        self.cols as f32 * self.byte_w + MID_GAP
    }

    fn width(&self) -> f32 {
        HEX_PAD_L + self.offset_w + self.hex_w() + DIV_GAP + self.cols as f32 * self.ascii_w + HEX_PAD_R
    }
}

/// Printable ASCII byte -> character; `0x00` and all non-printable bytes render as `.`.
pub fn byte_to_ascii(byte: u8) -> char {
    if (0x20..=0x7E).contains(&byte) {
        byte as char
    } else {
        '.'
    }
}

/// Bytes from text: hex pairs (`DE AD be ef`, `0xDE,0xAD`) or, when `ascii` or the text isn't
/// hex, its characters.
pub fn parse_bytes(text: &str, ascii: bool) -> Vec<u8> {
    let hex = parse_hex_bytes(text);
    match hex {
        Some(bytes) if !ascii => bytes,
        _ => text.bytes().collect(),
    }
}

/// `DE AD be ef`, `0xDEAD`, `de,ad`: pairs of hex digits, with spaces, commas and `0x` ignored.
pub fn parse_hex_bytes(text: &str) -> Option<Vec<u8>> {
    let digits: String = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|w| w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")).unwrap_or(w))
        .collect();
    if digits.is_empty() || !digits.len().is_multiple_of(2) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..digits.len()).step_by(2).map(|i| u8::from_str_radix(&digits[i..i + 2], 16).ok()).collect()
}

/// An offset: `255`, `0xFF`, or `+16` / `-16` relative to `from`.
pub fn parse_offset(text: &str, from: usize) -> Option<usize> {
    let text = text.trim();
    let number = |s: &str| match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => usize::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    };
    if let Some(rest) = text.strip_prefix('+') {
        number(rest).map(|n| from.saturating_add(n))
    } else if let Some(rest) = text.strip_prefix('-') {
        number(rest).map(|n| from.saturating_sub(n))
    } else {
        number(text)
    }
}

/// Keys of the hex tab, for its help panel.
pub const HEX_KEYS: &[(&str, &str)] = &[
    ("Arrows / h j k l", "move (Shift selects)"),
    ("Home / End", "row start / end (Ctrl: file start / end)"),
    ("PgUp / PgDn", "page"),
    ("0-9 A-F", "type a byte (two digits)"),
    ("Tab", "hex / ASCII side"),
    ("Insert", "insert 00 (Shift: after)"),
    ("Del", "delete selection"),
    ("Ctrl+A", "select all"),
    ("Ctrl+C / X / V", "copy / cut / paste (hex or text)"),
    ("Ctrl+Z / Y", "undo / redo"),
    ("Ctrl+F", "find bytes or text"),
    ("Ctrl+N / P", "next / previous match"),
    ("Ctrl+L", "go to offset"),
    ("Ctrl+S", "save"),
    ("Ctrl+E", "command bar"),
    ("Ctrl+O / Q", "open / close"),
];

fn parse_hex_nibble(ch: char) -> Option<u8> {
    ch.to_digit(16).map(|v| v as u8)
}

/// Parse a 2-digit hex string (ignoring surrounding whitespace) into a byte.
pub fn parse_hex_byte(text: &str) -> Option<u8> {
    let trimmed = text.trim();
    if trimmed.len() == 2 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        u8::from_str_radix(trimmed, 16).ok()
    } else {
        None
    }
}

/// Pure-byte state for the hex editor (undo/redo, selection, inline edit inputs).
#[derive(Debug, Clone, Default)]
pub struct HexEditorState {
    pub saved: Vec<u8>,
    pub bytes: Vec<u8>,
    history: History<Vec<u8>>,
    /// Selected byte index (`0..bytes.len()`).
    pub cursor: usize,
    /// Pending high nibble when typing a hex byte directly on the grid.
    pending_nibble: Option<u8>,
    /// Where a Shift selection started; it runs from here to the cursor.
    anchor: Option<usize>,
    /// Scroll the cursor's row into view on the next frame.
    reveal: bool,
    /// Whether the ASCII side (right column) currently owns focus; both sides still highlight.
    pub focus_ascii: bool,
    hex_input: String,
    ascii_input: String,
    synced_cursor: Option<(usize, u8)>,
    /// The last `find` pattern, for next / previous match.
    find_pattern: Vec<u8>,
}

impl HexEditorState {
    pub fn load(&mut self, bytes: Vec<u8>) {
        self.saved = bytes.clone();
        self.bytes = bytes.clone();
        self.history = History::new(bytes);
        self.cursor = 0;
        self.anchor = None;
        self.reveal = true;
        self.pending_nibble = None;
        self.focus_ascii = false;
        self.synced_cursor = None;
        self.sync_inputs();
    }

    pub fn clear(&mut self) {
        self.saved.clear();
        self.bytes.clear();
        self.history = History::default();
        self.cursor = 0;
        self.anchor = None;
        self.pending_nibble = None;
        self.focus_ascii = false;
        self.hex_input.clear();
        self.ascii_input.clear();
        self.synced_cursor = None;
    }

    /// The selected bytes: from the anchor to the cursor, or just the cursor.
    pub fn selection(&self) -> std::ops::RangeInclusive<usize> {
        let anchor = self.anchor.unwrap_or(self.cursor);
        anchor.min(self.cursor)..=anchor.max(self.cursor)
    }

    /// Drops a multi-byte selection; `false` if there was none.
    pub fn clear_selection(&mut self) -> bool {
        self.anchor.take().is_some_and(|a| a != self.cursor)
    }

    pub fn toggle_side(&mut self) {
        self.focus_ascii = !self.focus_ascii;
        self.pending_nibble = None;
    }

    /// Moves the cursor to `index` (clamped), as `goto` does.
    pub fn goto(&mut self, index: usize) {
        self.move_to(index, false);
    }

    /// The selected bytes, copied.
    pub fn selected_bytes(&self) -> Vec<u8> {
        self.bytes.get(self.selection()).map(<[u8]>::to_vec).unwrap_or_default()
    }

    /// Inserts `data` before the cursor (after it when `after`), leaving the cursor on the first
    /// inserted byte.
    pub fn insert(&mut self, data: &[u8], after: bool) {
        if data.is_empty() || data.len() > MAX_HEX_BYTES.saturating_sub(self.bytes.len()) {
            return;
        }
        let at = if after && !self.bytes.is_empty() { self.cursor + 1 } else { self.cursor }.min(self.bytes.len());
        self.bytes.splice(at..at, data.iter().copied());
        self.cursor = at;
        self.anchor = None;
        self.reveal = true;
        self.pending_nibble = None;
        self.record_history();
        self.synced_cursor = None;
        self.sync_inputs();
    }

    /// Overwrites bytes from the cursor on with `data` (growing the file at its end).
    pub fn overwrite_with(&mut self, data: &[u8]) {
        if data.len() > MAX_HEX_BYTES.saturating_sub(self.cursor) {
            return;
        }
        for &b in data {
            if self.cursor >= self.bytes.len() {
                self.bytes.push(b);
            } else {
                self.bytes[self.cursor] = b;
            }
            self.cursor += 1;
        }
        self.cursor = self.cursor.min(self.bytes.len().saturating_sub(1));
        self.anchor = None;
        self.reveal = true;
        self.pending_nibble = None;
        self.record_history();
        self.synced_cursor = None;
        self.sync_inputs();
    }

    /// Cuts or pads the file to `len` bytes.
    pub fn truncate(&mut self, len: usize) {
        self.bytes.resize(len, 0);
        self.clamp_cursor();
        self.anchor = None;
        self.reveal = true;
        self.pending_nibble = None;
        self.record_history();
        self.synced_cursor = None;
        self.sync_inputs();
    }

    /// Deletes `count` bytes from the cursor on.
    pub fn delete_count(&mut self, count: usize) {
        if self.cursor < self.bytes.len() && count > 0 {
            let end = self.cursor.saturating_add(count).min(self.bytes.len());
            self.bytes.drain(self.cursor..end);
            self.anchor = None;
            self.reveal = true;
            self.clamp_cursor();
            self.pending_nibble = None;
            self.record_history();
            self.synced_cursor = None;
            self.sync_inputs();
        }
    }

    /// Finds `pattern` after (or before) the cursor, wrapping; selects the match.
    pub fn find(&mut self, pattern: &[u8], forward: bool) -> bool {
        if pattern.is_empty() || pattern.len() > self.bytes.len() {
            return false;
        }
        self.find_pattern = pattern.to_vec();
        let n = self.bytes.len() - pattern.len() + 1;
        let base = *self.selection().start();
        let hit = |i: &usize| self.bytes[*i..].starts_with(pattern);
        let found = if forward {
            (base + 1..n).chain(0..base.min(n)).find(hit)
        } else {
            (0..base.min(n)).rev().chain((base + 1..n).rev()).find(hit)
        };
        let Some(at) = found else { return false };
        self.move_to(at, false);
        self.move_to(at + pattern.len() - 1, true);
        true
    }

    /// Repeats the last `find` (`false` when there was none or nothing matches).
    pub fn find_again(&mut self, forward: bool) -> bool {
        let pattern = self.find_pattern.clone();
        self.find(&pattern, forward)
    }

    /// Moves the cursor (clamped), growing the selection when `extend`.
    fn move_to(&mut self, index: usize, extend: bool) {
        let anchor = extend.then(|| self.anchor.unwrap_or(self.cursor));
        self.select(index, self.focus_ascii);
        self.anchor = anchor;
        self.reveal = true;
    }

    fn select_all(&mut self) {
        self.move_to(0, false);
        self.move_to(usize::MAX, true);
    }

    /// The selection as text: hex pairs, or characters on the ASCII side.
    fn selected_text(&self) -> String {
        let Some(bytes) = self.bytes.get(self.selection()) else { return String::new() };
        if self.focus_ascii {
            bytes.iter().map(|&b| byte_to_ascii(b)).collect()
        } else {
            bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
        }
    }

    /// Writes a typed byte at the cursor and steps to the next one.
    fn overwrite(&mut self, value: u8) {
        self.set_byte(self.cursor, value);
        self.move_to(self.cursor + 1, false);
    }

    fn type_char(&mut self, ch: char, cols: usize) {
        if self.focus_ascii {
            if ch == ' ' || ch.is_ascii_graphic() {
                self.overwrite(ch as u8);
            }
        } else if let Some(nibble) = parse_hex_nibble(ch) {
            match self.pending_nibble.take() {
                Some(high) => self.overwrite((high << 4) | nibble),
                None => {
                    self.anchor = None;
                    self.reveal = true;
                    self.pending_nibble = Some(nibble);
                }
            }
        } else {
            // h j k l aren't hex digits, so they move; with Shift they select.
            let to = match ch.to_ascii_lowercase() {
                'h' => self.cursor.saturating_sub(1),
                'j' => self.cursor + cols,
                'k' => self.cursor.saturating_sub(cols),
                'l' => self.cursor + 1,
                _ => return,
            };
            self.move_to(to, ch.is_ascii_uppercase());
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers, cols: usize, page: usize) {
        let command = modifiers.command || modifiers.ctrl;
        if modifiers.alt || (command && !matches!(key, Key::Home | Key::End | Key::A)) {
            return;
        }
        let (at, last) = (self.cursor, self.bytes.len() - 1);
        let row = at - at % cols;
        let to = match key {
            Key::A if command => return self.select_all(),
            Key::Tab => return self.toggle_side(),
            Key::Insert => return self.insert(&[0], modifiers.shift),
            Key::Delete => return self.delete_selected(),
            Key::Backspace if self.pending_nibble.take().is_some() => return,
            Key::ArrowLeft | Key::Backspace => at.saturating_sub(1),
            Key::ArrowRight => at + 1,
            Key::ArrowUp => at.checked_sub(cols).unwrap_or(at),
            Key::ArrowDown if at + cols <= last => at + cols,
            Key::ArrowDown => at,
            Key::PageUp => at.checked_sub(page).unwrap_or(at % cols),
            Key::PageDown => (at + page).min(last),
            Key::Home if command => 0,
            Key::Home => row,
            Key::End if command => last,
            Key::End => row + cols - 1,
            _ => return,
        };
        self.move_to(to, modifiers.shift);
    }

    /// Applies this frame's key presses, typed text and copy to the grid.
    fn keyboard(&mut self, ui: &Ui, cols: usize, page: usize) {
        for event in ui.input(|i| i.events.clone()) {
            if self.bytes.is_empty() {
                return;
            }
            match event {
                egui::Event::Key { key, pressed: true, modifiers, .. } => self.key(key, modifiers, cols, page),
                egui::Event::Text(text) => text.chars().for_each(|ch| self.type_char(ch, cols)),
                egui::Event::Copy => ui.ctx().copy_text(self.selected_text()),
                egui::Event::Cut => {
                    ui.ctx().copy_text(self.selected_text());
                    self.delete_selected();
                }
                egui::Event::Paste(text) => {
                    let data = parse_bytes(&text, self.focus_ascii);
                    self.overwrite_with(&data);
                }
                _ => {}
            }
        }
    }

    /// Update the document without moving this view's cursor or changing its input side.
    pub(super) fn mirror(&mut self, source: &Self) {
        if self.bytes != source.bytes {
            self.bytes.clone_from(&source.bytes);
            self.clamp_cursor();
            self.anchor = None;
            self.pending_nibble = None;
            self.synced_cursor = None;
            self.sync_inputs();
        }
        if self.saved != source.saved {
            self.saved.clone_from(&source.saved);
        }
        if !self.history.same_revision(&source.history) {
            self.history.clone_from(&source.history);
        }
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.bytes.clone();
    }

    pub fn is_dirty(&self) -> bool {
        self.bytes != self.saved
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo(&mut self) {
        if let Some(bytes) = self.history.undo() {
            self.bytes = bytes;
            self.clamp_cursor();
            self.anchor = None;
            self.reveal = true;
            self.pending_nibble = None;
            self.synced_cursor = None;
            self.sync_inputs();
        }
    }

    pub fn redo(&mut self) {
        if let Some(bytes) = self.history.redo() {
            self.bytes = bytes;
            self.clamp_cursor();
            self.anchor = None;
            self.reveal = true;
            self.pending_nibble = None;
            self.synced_cursor = None;
            self.sync_inputs();
        }
    }

    fn record_history(&mut self) {
        self.history.record(&self.bytes);
    }

    fn clamp_cursor(&mut self) {
        if self.bytes.is_empty() {
            self.cursor = 0;
        } else {
            self.cursor = self.cursor.min(self.bytes.len() - 1);
        }
    }

    pub fn set_byte(&mut self, index: usize, value: u8) {
        if index < self.bytes.len() && self.bytes[index] != value {
            self.bytes[index] = value;
            self.record_history();
            self.synced_cursor = None;
            self.sync_inputs();
        }
    }

    pub fn append_byte(&mut self, value: u8) {
        self.bytes.push(value);
        self.cursor = self.bytes.len() - 1;
        self.anchor = None;
        self.reveal = true;
        self.pending_nibble = None;
        self.record_history();
        self.synced_cursor = None;
        self.sync_inputs();
    }

    pub fn delete_selected(&mut self) {
        if self.cursor < self.bytes.len() {
            let range = self.selection();
            self.cursor = *range.start();
            self.bytes.drain(range);
            self.anchor = None;
            self.reveal = true;
            self.clamp_cursor();
            self.pending_nibble = None;
            self.record_history();
            self.synced_cursor = None;
            self.sync_inputs();
        }
    }

    fn select(&mut self, index: usize, ascii_side: bool) {
        if self.bytes.is_empty() {
            self.cursor = 0;
        } else {
            self.cursor = index.min(self.bytes.len() - 1);
        }
        self.focus_ascii = ascii_side;
        self.anchor = None;
        self.pending_nibble = None;
        self.sync_inputs();
    }

    fn sync_inputs(&mut self) {
        if let Some(&b) = self.bytes.get(self.cursor) {
            if self.synced_cursor != Some((self.cursor, b)) {
                self.hex_input = format!("{b:02X}");
                self.ascii_input = if (0x20..=0x7E).contains(&b) {
                    (b as char).to_string()
                } else {
                    String::new()
                };
                self.synced_cursor = Some((self.cursor, b));
            }
        } else {
            self.hex_input.clear();
            self.ascii_input.clear();
            self.synced_cursor = None;
        }
    }

    /// Renders the virtualized hex + ASCII table and the compact selected-byte edit bar.
    /// `keys` is `None` when the keyboard belongs elsewhere; `Some(true)` also takes egui's focus.
    /// Returns `true` if the user interacted with this pane.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        t: &Tokens,
        inner_h: f32,
        font_size: f32,
        pane_id: u64,
        keys: Option<bool>,
    ) -> bool {
        self.clamp_cursor();
        self.sync_inputs();

        let bar_gap = 6.0;
        let grid_h = (inner_h - EDIT_BAR_H - bar_gap).max(40.0);

        let avail_w = ui.available_width().max(120.0);
        let hex_font = font_size.clamp(9.0, 20.0);
        let char_w = TextStyle::new(Family::Mono, Weight::W400, hex_font)
            .galley(ui, "0", t.text)
            .size()
            .x
            .max(5.0);
        let row_h = (hex_font * 1.65).max(20.0);

        let offset_chars = if self.bytes.len() > 0xFFFF { 8 } else { 6 };
        let columns = Columns::fit(avail_w, char_w, offset_chars);
        let cols = columns.cols;
        let mid_col = cols / 2;

        // The grid is a widget of its own: egui drops the focus of an id no widget claims.
        let grid_id = ui.make_persistent_id(("acrux-hex-grid", pane_id));
        let grid_rect = egui::Rect::from_min_size(ui.cursor().min, vec2(avail_w, grid_h));
        let grid_resp = ui.interact(grid_rect, grid_id, Sense::click());
        match keys {
            Some(grab) => {
                // With nothing focused (after a toolbar click), typing belongs to the grid.
                let orphaned = ui.memory(|m| m.focused().is_none())
                    && ui.input(|i| {
                        i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { pressed: true, .. }))
                    });
                if grab || orphaned || grid_resp.clicked() {
                    ui.memory_mut(|m| m.request_focus(grid_id));
                }
            }
            None => ui.memory_mut(|m| m.surrender_focus(grid_id)),
        }
        if keys.is_some() && ui.memory(|m| m.has_focus(grid_id)) {
            // Arrows, Tab and Escape are the grid's, not egui's focus navigation.
            let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|m| m.set_focus_lock_filter(grid_id, filter));
            let page = ((grid_h / row_h) as usize).saturating_sub(1).max(1) * cols;
            self.keyboard(ui, cols, page);
        }

        // Virtualized row table (no syntax highlighting).
        let total_rows = if self.bytes.is_empty() { 1 } else { self.bytes.len().div_ceil(cols) };
        let content_w = columns.width().max(avail_w);

        let mut clicked: Option<(usize, bool)> = None;
        let reveal = std::mem::take(&mut self.reveal);
        let selection = self.selection();

        // Rows are exactly `row_h` apart, which scrolling to the cursor relies on.
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::both()
            .id_salt(("acrux-hex-scroll", pane_id))
            .max_height(grid_h)
            .auto_shrink([false, false])
            .show_rows(ui, row_h, total_rows, |ui, row_range| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if self.bytes.is_empty() {
                    let (r, _) = ui.allocate_exact_size(vec2(content_w, row_h), Sense::hover());
                    let g = TextStyle::new(Family::Mono, Weight::W400, hex_font)
                        .galley(ui, "Empty file (0 bytes) — click +00 below to add a byte", t.muted);
                    ui.painter().galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, t.muted);
                    return;
                }

                let selected_row = self.cursor / cols;
                if reveal {
                    let top = ui.cursor().top() + (selected_row as f32 - row_range.start as f32) * row_h;
                    let x = ui.clip_rect().x_range();
                    let row = egui::Rect::from_x_y_ranges(x, top..=top + row_h);
                    ui.scroll_to_rect_animation(row, None, egui::style::ScrollAnimation::none());
                }
                for row in row_range {
                    let base = row * cols;
                    let (rect, _) = ui.allocate_exact_size(vec2(content_w, row_h), Sense::hover());
                    let p = ui.painter();

                    let hex_x0 = rect.left() + HEX_PAD_L + columns.offset_w;
                    let div_x = hex_x0 + columns.hex_w() + DIV_GAP * 0.5;
                    let ascii_x0 = hex_x0 + columns.hex_w() + DIV_GAP;

                    // Active-row highlight (orbital selected-line tint with halo on the selected cell)
                    if row == selected_row {
                        let sel_col = self.cursor % cols;
                        let cursor_x = if self.focus_ascii {
                            ascii_x0 + sel_col as f32 * columns.ascii_w + columns.ascii_w * 0.5
                        } else {
                            let extra_mid = if sel_col >= mid_col { MID_GAP } else { 0.0 };
                            hex_x0 + sel_col as f32 * columns.byte_w + extra_mid + (columns.byte_w - 1.0) * 0.5
                        };
                        let fx_now = fx::Fx::of(ui.ctx());
                        fx::selected_line::paint_selected_line(p, rect, t.fx.agent, fx_now, Some(cursor_x));
                        fx_now.animate(ui.ctx());
                    }

                    // Offset column (e.g. 000010)
                    let off_str = if offset_chars == 8 {
                        format!("{base:08X}")
                    } else {
                        format!("{base:06X}")
                    };
                    let off_col = if row == selected_row { t.accent } else { t.muted };
                    let off_g = TextStyle::new(Family::Mono, Weight::W400, hex_font).galley(ui, &off_str, off_col);
                    p.galley(pos2(rect.left() + HEX_PAD_L, rect.center().y - off_g.size().y / 2.0), off_g, off_col);

                    // Vertical separator between hex bytes and ASCII letters.
                    p.vline(div_x, rect.y_range(), Stroke::new(1.0, fade(t.border, 0.7)));

                    for col in 0..cols {
                        let idx = base + col;
                        if idx >= self.bytes.len() {
                            break;
                        }
                        let byte = self.bytes[idx];
                        let is_selected = idx == self.cursor;
                        let extra_mid = if col >= mid_col { MID_GAP } else { 0.0 };

                        let hx = hex_x0 + col as f32 * columns.byte_w + extra_mid;
                        let hrect = egui::Rect::from_min_size(pos2(hx, rect.top() + 1.0), vec2(columns.byte_w - 1.0, row_h - 2.0));
                        let hresp = ui.interact(hrect, grid_id.with(("h", idx)), Sense::click());
                        if hresp.clicked() {
                            clicked = Some((idx, false));
                        }

                        let ax = ascii_x0 + col as f32 * columns.ascii_w;
                        let arect = egui::Rect::from_min_size(pos2(ax, rect.top() + 1.0), vec2(columns.ascii_w, row_h - 2.0));
                        let aresp = ui.interact(arect, grid_id.with(("a", idx)), Sense::click());
                        if aresp.clicked() {
                            clicked = Some((idx, true));
                        }

                        if !is_selected && selection.contains(&idx) {
                            p.rect_filled(hrect, CornerRadius::same(4), fade(t.ramp[1], 0.22));
                            p.rect_filled(arect, CornerRadius::same(4), fade(t.ramp[1], 0.22));
                        }

                        // Synchronized highlight on BOTH the hex cell and the ASCII letter cell.
                        if is_selected {
                            let (h_fill, h_stroke) = if !self.focus_ascii {
                                (fade(t.ramp[1], 0.28), t.ramp[0])
                            } else {
                                (fade(t.ramp[1], 0.16), t.line)
                            };
                            let (a_fill, a_stroke) = if self.focus_ascii {
                                (fade(t.ramp[1], 0.28), t.ramp[0])
                            } else {
                                (fade(t.ramp[1], 0.16), t.line)
                            };
                            p.rect_filled(hrect, CornerRadius::same(4), h_fill);
                            p.rect_stroke(hrect, CornerRadius::same(4), Stroke::new(1.0, h_stroke), StrokeKind::Inside);
                            p.rect_filled(arect, CornerRadius::same(4), a_fill);
                            p.rect_stroke(arect, CornerRadius::same(4), Stroke::new(1.0, a_stroke), StrokeKind::Inside);
                        } else if !selection.contains(&idx) && (hresp.hovered() || aresp.hovered()) {
                            p.rect_filled(hrect, CornerRadius::same(4), fade(t.hover, 0.7));
                            p.rect_filled(arect, CornerRadius::same(4), fade(t.hover, 0.7));
                        }

                        let hex_str = if is_selected && let Some(hi) = self.pending_nibble {
                            format!("{hi:X}_")
                        } else {
                            format!("{byte:02X}")
                        };
                        let (h_weight, h_col) = if is_selected {
                            (Weight::W700, t.accent)
                        } else if byte == 0 {
                            (Weight::W400, t.muted)
                        } else {
                            (Weight::W400, t.text)
                        };
                        let hg = TextStyle::new(Family::Mono, h_weight, hex_font).galley(ui, &hex_str, h_col);
                        p.galley(hrect.center() - hg.size() / 2.0, hg, h_col);

                        let ch = byte_to_ascii(byte);
                        let is_printable = (0x20..=0x7E).contains(&byte);
                        let (a_weight, a_col) = if is_selected {
                            (Weight::W700, t.accent)
                        } else if is_printable {
                            (Weight::W400, t.text)
                        } else {
                            (Weight::W400, t.muted)
                        };
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        let ag = TextStyle::new(Family::Mono, a_weight, hex_font).galley(ui, s, a_col);
                        p.galley(arect.center() - ag.size() / 2.0, ag, a_col);
                    }
                }
            });

        let mut interacted = false;
        if let Some((idx, ascii_side)) = clicked {
            if ui.input(|i| i.modifiers.shift) {
                self.move_to(idx, true);
                self.focus_ascii = ascii_side;
            } else {
                self.select(idx, ascii_side);
            }
            ui.memory_mut(|m| m.request_focus(grid_id));
            interacted = true;
        }

        // Compact selected-byte edit bar
        ui.add_space(bar_gap);
        egui::Frame::new()
            .fill(fade(t.bg, 0.85))
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(CornerRadius::same(t.surface.ctrl_radius as u8))
            .outer_margin(egui::Margin { left: 4, right: 4, top: 0, bottom: 4 })
            .inner_margin(egui::Margin::symmetric(8, 2))
            .show(ui, |ui| {
                // Margins and the 1 pt stroke on both sides, so the bar never widens the surface.
                let width = (avail_w - 26.0).max(120.0);
                ui.allocate_ui_with_layout(vec2(width, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                    if let Some(&b) = self.bytes.get(self.cursor) {
                        let off_label = format!("0x{:04X}", self.cursor);
                        ui.label(egui::RichText::new(off_label).font(fonts::mono(Weight::W700, 11.5)).color(t.accent));

                        {
                            let hex_resp = ui.add_sized(
                                vec2(34.0, 24.0),
                                egui::TextEdit::singleline(&mut self.hex_input)
                                    .id(ui.make_persistent_id(("acrux-hex-byte", pane_id)))
                                    .hint_text("00")
                                    .font(fonts::mono(Weight::W400, 12.0))
                                    .text_color(t.text),
                            );
                            if hex_resp.changed() {
                                self.focus_ascii = false;
                                if let Some(val) = parse_hex_byte(&self.hex_input) {
                                    let idx = self.cursor;
                                    self.set_byte(idx, val);
                                }
                            }
                            if hex_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && self.cursor + 1 < self.bytes.len() {
                                self.select(self.cursor + 1, false);
                            }

                            let asc_resp = ui.add_sized(
                                vec2(26.0, 24.0),
                                egui::TextEdit::singleline(&mut self.ascii_input)
                                    .id(ui.make_persistent_id(("acrux-hex-ascii", pane_id)))
                                    .hint_text(".")
                                    .font(fonts::mono(Weight::W400, 12.0))
                                    .text_color(t.text),
                            );
                            if asc_resp.changed() {
                                self.focus_ascii = true;
                                if let Some(ch) = self.ascii_input.chars().last()
                                    && ch.is_ascii()
                                {
                                    let idx = self.cursor;
                                    self.set_byte(idx, ch as u8);
                                    self.ascii_input = ch.to_string();
                                }
                            }
                            if asc_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && self.cursor + 1 < self.bytes.len() {
                                self.select(self.cursor + 1, true);
                            }
                        }

                        ui.label(
                            egui::RichText::new(match self.selection().count() {
                                1 => format!("dec {b} · {} B", self.bytes.len()),
                                n => format!("{n} selected · {} B", self.bytes.len()),
                            })
                                .font(fonts::mono(Weight::W400, 11.0))
                                .color(t.muted),
                        );
                    } else {
                        ui.label(egui::RichText::new("0 bytes").font(fonts::mono(Weight::W400, 11.0)).color(t.muted));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                        if !self.bytes.is_empty() && TuiKey::new("Del", KeyLook::Tone(t.muted)).show(ui, t).clicked() {
                            self.delete_selected();
                            interacted = true;
                        }
                        if TuiKey::new("+00", KeyLook::Tone(t.info)).show(ui, t).clicked() {
                            self.append_byte(0);
                            interacted = true;
                        }
                    });
                });
            });
        // Del and +00 hand the keyboard back to the grid.
        if interacted {
            ui.memory_mut(|m| m.request_focus(grid_id));
        }

        interacted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_never_exceed_the_surface() {
        for width in [296.0, 336.0, 388.0, 800.0] {
            for char_w in [6.0, 7.8, 9.0, 12.0] {
                let c = Columns::fit(width, char_w, 6);
                assert!(c.cols == 4 || c.width() <= width, "{width} {char_w}");
            }
        }
        assert_eq!(Columns::fit(336.0, 7.8, 6).cols, 8);
        assert_eq!(Columns::fit(800.0, 7.8, 6).cols, 16);
    }

    #[test]
    fn byte_to_ascii_renders_nul_and_non_printable_as_dot() {
        assert_eq!(byte_to_ascii(0x00), '.');
        assert_eq!(byte_to_ascii(0x0A), '.');
        assert_eq!(byte_to_ascii(0x1F), '.');
        assert_eq!(byte_to_ascii(0x7F), '.');
        assert_eq!(byte_to_ascii(0xFF), '.');
        assert_eq!(byte_to_ascii(b' '), ' ');
        assert_eq!(byte_to_ascii(b'A'), 'A');
        assert_eq!(byte_to_ascii(b'~'), '~');
    }

    #[test]
    fn hex_editor_state_edits_and_undoes_bytes() {
        let mut h = HexEditorState::default();
        h.load(vec![0x48, 0x00, 0x69]);
        assert!(!h.is_dirty());
        h.set_byte(1, b'!');
        assert!(h.is_dirty());
        assert_eq!(h.bytes, vec![0x48, b'!', 0x69]);
        h.undo();
        assert!(!h.is_dirty());
        assert_eq!(h.bytes, vec![0x48, 0x00, 0x69]);
        h.redo();
        assert_eq!(h.bytes, vec![0x48, b'!', 0x69]);
        h.append_byte(0x00);
        assert_eq!(h.bytes.len(), 4);
        assert_eq!(h.cursor, 3);
        h.delete_selected();
        assert_eq!(h.bytes.len(), 3);
        assert_eq!(h.cursor, 2);
    }

    #[test]
    fn hex_find_insert_fill_and_parsing_work() {
        let mut h = HexEditorState::default();
        h.load(vec![1, 2, 3, 0xDE, 0xAD, 4, 0xDE, 0xAD]);
        assert!(h.find(&[0xDE, 0xAD], true));
        assert_eq!(h.cursor, 4);
        assert!(h.find_again(true));
        assert_eq!(*h.selection().start(), 6);
        h.goto(0);
        h.insert(&[9, 9], false);
        assert_eq!(h.bytes.len(), 10);
        h.overwrite_with(&[7]);
        assert_eq!(h.bytes[0], 7);
        assert_eq!(parse_hex_bytes("0xDE, ad be"), Some(vec![0xDE, 0xAD, 0xBE]));
        assert_eq!(parse_hex_bytes("xyz"), None);
        assert_eq!(parse_offset("0x10", 0), Some(16));
        assert_eq!(parse_offset("-4", 10), Some(6));
        h.truncate(3);
        assert_eq!(h.bytes.len(), 3);
    }
}
