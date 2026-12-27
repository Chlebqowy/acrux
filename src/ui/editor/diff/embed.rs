//! A diff as part of a longer page (the Git tab's pull requests): one column, as tall as its text,
//! with the page's own cards between the lines. It shares the document, folds and line painting
//! with the Diff viewer (`view.rs`). Copied from Naron (`agy-pocket/android-egui/src/editor/diff/embed.rs`).

use egui::{Align, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::DiffState;
use super::document::{DiffLayout, DiffRow, LineKind};
use super::view::{GUTTER_PADDING, RIGHT_PAD, Side, digit_count, paint_folded_row, paint_line_cell};
use crate::ui::fonts::{self, Weight};
use crate::ui::paint::fade;
use crate::ui::style::Tokens;

/// What the page adds to a diff. Lines are numbers in the new text, from 1.
pub(crate) struct DiffLook<'a> {
    /// A coloured bar beside a line.
    pub marks: &'a [(u64, Color32)],
    /// Lines with a card under them, in order.
    pub notes: &'a [u64],
    pub selected: Option<(u64, u64)>,
    /// Scroll the page to this line.
    pub reveal: Option<u64>,
}

/// Draws the diff over the full width and calls `card` under every line of `look.notes`. Returns the
/// line that was clicked.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show(
    ui: &mut Ui,
    diff: &mut DiffState,
    path: &str,
    old: &str,
    new: &str,
    look: &DiffLook,
    font_size: f32,
    t: &Tokens,
    card: &mut dyn FnMut(&mut Ui, u64),
) -> Option<u64> {
    diff.ensure_document(old, new);
    diff.ensure_syntax(path, t.dark);
    let doc = diff.doc.as_mut()?;
    for line in look.notes.iter().chain(&look.reveal) {
        doc.reveal(*line as u32);
    }
    let (doc, syntax) = (diff.doc.as_ref()?, diff.syntax.as_ref()?);

    let font = fonts::mono(Weight::W400, font_size);
    let (row_h, digit_w, char_w) = ui.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0'), f.glyph_width(&font, 'm')));
    let row_h = (row_h + 6.0).round();
    let num_w = (digit_count(doc.last_line_number()) as f32).mul_add(digit_w, GUTTER_PADDING * 2.0);
    let marker_w = (digit_w * 2.0).round();
    let gutter_w = num_w + marker_w;
    let width = ui.available_width();
    let text_w = doc.widest_line() as f32 * char_w + RIGHT_PAD;
    let max_x = (gutter_w + GUTTER_PADDING / 2.0 + text_w - width).max(0.0);
    let scroll_x = diff.scroll.x.clamp(0.0, max_x);

    let new_line = |row: DiffRow| match row {
        DiffRow::Line(i) => doc.lines()[i as usize].new_number.map(u64::from),
        _ => None,
    };
    let rows = doc.rows(DiffLayout::Unified);
    let (mut clicked, mut expand, mut over) = (None, None, false);
    let mut start = 0;
    ui.spacing_mut().item_spacing.y = 0.0;
    if rows.is_empty() || doc.is_unchanged() {
        ui.label(fonts::TextStyle::new(fonts::Family::Sans, Weight::W400, 12.0).rich("The text is unchanged.").color(t.muted));
    }
    while start < rows.len() {
        // Up to and with the next line that has a card.
        let note = (start..rows.len()).find_map(|i| new_line(rows[i]).filter(|n| look.notes.binary_search(n).is_ok()).map(|n| (i, n)));
        let end = note.map_or(rows.len(), |(i, _)| i + 1);
        let (block, response) = ui.allocate_exact_size(vec2(width, (end - start) as f32 * row_h), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Diff of {path}")));
        let clip = ui.clip_rect();
        over |= response.contains_pointer();
        let row_rect = |i: usize| Rect::from_min_size(pos2(block.left(), block.top() + (i - start) as f32 * row_h), vec2(width, row_h));
        // Only what is on screen; the page may hold thousands of lines.
        let first = start + ((clip.top() - block.top()) / row_h).floor().max(0.0) as usize;
        let last = (start + ((clip.bottom() - block.top()) / row_h).ceil().max(0.0) as usize).min(end);
        for (i, row) in rows.iter().enumerate().take(last).skip(first) {
            let rect = row_rect(i);
            match *row {
                DiffRow::Folded(fold) => {
                    if paint_folded_row(ui, rect, gutter_w, doc.folds()[fold as usize].len(), &font, t, ("embedded", 0, fold)) {
                        expand = Some(fold as usize);
                    }
                }
                DiffRow::Line(at) => {
                    let line = &doc.lines()[at as usize];
                    let (side, spans) = if line.kind == LineKind::Deleted { (Side::Old, &syntax.old_spans) } else { (Side::New, &syntax.new_spans) };
                    paint_line_cell(ui, rect, side, doc, Some(line), spans, &font, num_w, marker_w, scroll_x, t);
                    let Some(number) = line.new_number.map(u64::from) else { continue };
                    let hovered = response.hovered() && ui.rect_contains_pointer(rect);
                    if look.selected.is_some_and(|(a, b)| (a..=b).contains(&number)) {
                        ui.painter().rect_filled(rect, 0.0, fade(t.ramp[1], 0.2));
                    } else if hovered {
                        ui.painter().rect_filled(rect, 0.0, fade(t.ramp[1], 0.08));
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if let Some((_, colour)) = look.marks.iter().find(|(n, _)| *n == number) {
                        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, row_h)), 0.0, *colour);
                    }
                }
                DiffRow::Pair { .. } => {}
            }
        }
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            let i = start + ((at.y - block.top()) / row_h).max(0.0) as usize;
            clicked = rows.get(i.min(end - 1)).and_then(|row| new_line(*row));
        }
        if let Some(i) = look.reveal.and_then(|n| (start..end).find(|i| new_line(rows[*i]) == Some(n))) {
            ui.scroll_to_rect(row_rect(i), Some(Align::Center));
        }
        ui.painter().rect_stroke(block, 0.0, Stroke::new(1.0, fade(t.border, 0.6)), egui::StrokeKind::Inside);
        if let Some((_, line)) = note {
            ui.push_id(("note", line), |ui| {
                ui.add_space(6.0);
                card(ui, line);
                ui.add_space(6.0);
            });
        }
        start = end;
    }

    // Long lines move sideways by hand: a scroll area of its own would keep a finger that starts here
    // from scrolling the page.
    let mut by = 0.0;
    if over && max_x > 0.0 {
        by = ui.input(|i| {
            let drag = if i.any_touches() && i.pointer.is_decidedly_dragging() { i.pointer.delta().x } else { 0.0 };
            i.smooth_scroll_delta().x + drag
        });
    }
    diff.scroll.x = (scroll_x - by).clamp(0.0, max_x);
    if let Some(fold) = expand {
        if let Some(doc) = diff.doc.as_mut() {
            doc.expand(fold);
        }
        ui.ctx().request_repaint();
    }
    clicked
}
