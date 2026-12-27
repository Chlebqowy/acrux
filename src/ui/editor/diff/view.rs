//! Vertically tiled diff viewer UI for Acrux (top tile = Old / baseline,
//! bottom tile = New / current draft) with synchronized 2D scrolling.
//!
//! Ported 1:1 from Orbit mobile (`agy-pocket/android-egui/src/editor/diff/view.rs`),
//! adapted to Acrux's [`Tokens`] and multi-pane ids.
//! Row layout, line-number gutters, word-level emphasis and clickable folded unchanged runs
//! are adapted from `fastframe-ui-diff` (`crates/fastframe-ui-diff/src/lib.rs`,
//! https://github.com/crmne/fastframe, MIT License, Copyright (c) 2026 Carmine Paolino).

use std::ops::Range;

use egui::text::{CharIndex, LayoutJob};
use egui::{
    Align2, Color32, CornerRadius, FontId, Rect, Role, Sense, Stroke, StrokeKind, TextFormat, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};

use super::document::{DiffDocument, DiffLayout, DiffLine, DiffRow, LineKind};
use super::{DiffSource, DiffState, LineSpans};
use crate::ui::editor::highlight::leaf_name;
use crate::ui::fonts::{self, Family, TextStyle, Weight};
use crate::ui::paint::{fade, mix};
use crate::ui::style::Tokens;

/// Space either side of line numbers, in points (from `fastframe-ui-diff`).
pub(super) const GUTTER_PADDING: f32 = 8.0;
/// Height of each tile's compact header bar (`OLD · ...` / `NEW · ...`).
const TILE_HEADER_H: f32 = 24.0;
/// Horizontal scroll padding after the widest line.
pub(super) const RIGHT_PAD: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Old,
    New,
}

/// Draws the vertically tiled diff view (top = Old / baseline, bottom = New / working draft)
/// inside `ui`'s available rectangle, matching Orbit mobile's `show_vertical`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_vertical(
    ui: &mut Ui,
    diff: &mut DiffState,
    file_path: &str,
    git_baseline: Option<&str>,
    saved_content: &str,
    draft: &str,
    dirty: bool,
    font_size: f32,
    t: &Tokens,
    pane_id: u64,
) {
    let (old_label, old_text) = diff.resolve_baseline(git_baseline, saved_content);
    let old_owned = old_text.to_owned();
    let (new_label, new_owned) = match &diff.source {
        DiffSource::Commit { new_label, .. } => (
            new_label.clone(),
            diff.commit_new.as_deref().unwrap_or(draft).to_owned(),
        ),
        _ => {
            let file_name = leaf_name(file_path).to_owned();
            let lbl = if dirty { format!("{file_name} ●") } else { file_name };
            (lbl, draft.to_owned())
        }
    };

    diff.ensure_document(&old_owned, &new_owned);
    diff.ensure_syntax(file_path, t.dark);

    let font = fonts::mono(Weight::W400, font_size);
    let (base_row_h, digit_w, char_w) = ui.fonts_mut(|f| {
        (
            f.row_height(&font),
            f.glyph_width(&font, '0'),
            f.glyph_width(&font, 'm'),
        )
    });
    let row_h = (base_row_h + 6.0).round();
    let digits = digit_count(diff.doc.as_ref().map_or(0, DiffDocument::last_line_number));
    let num_col_w = (digits as f32).mul_add(digit_w, GUTTER_PADDING * 2.0);
    let marker_w = (digit_w * 2.0).round();
    let gutter_w = num_col_w + marker_w;

    let total_rect = ui.available_rect_before_wrap();
    let divider_h = 1.0;
    let half_h = ((total_rect.height() - divider_h) / 2.0).floor().max(TILE_HEADER_H + row_h);
    let top_rect = Rect::from_min_size(total_rect.min, vec2(total_rect.width(), half_h));
    let div_y = top_rect.bottom();
    let bottom_rect = Rect::from_min_max(pos2(total_rect.left(), div_y + divider_h), total_rect.max);

    let (deletions, insertions, widest_chars) = {
        let doc = diff.doc.as_ref().expect("DiffDocument initialized");
        (doc.deletions(), doc.insertions(), doc.widest_line())
    };
    let content_text_w = (widest_chars as f32 * char_w + RIGHT_PAD).max(1.0);

    // Apply pending hunk scroll jump before drawing either tile so both land on the hunk together.
    if let Some(target_row) = diff.scroll_to_row.take() {
        let body_h = (half_h - TILE_HEADER_H).max(row_h);
        let target_y = ((target_row as f32) * row_h - body_h * 0.25).max(0.0);
        diff.scroll.y = target_y;
    }

    let prev_scroll = diff.scroll;
    let mut expanded_fold: Option<usize> = None;

    // Top tile: Old / Baseline
    let top_scroll = {
        let doc = diff.doc.as_ref().expect("DiffDocument initialized");
        let spans = &diff.syntax.as_ref().expect("SyntaxCache").old_spans;
        show_tile(
            ui,
            top_rect,
            ("diff-tile-old", pane_id),
            Side::Old,
            &format!("OLD · {old_label}"),
            deletions,
            doc,
            spans,
            &font,
            row_h,
            num_col_w,
            marker_w,
            gutter_w,
            content_text_w,
            prev_scroll,
            t,
            &mut expanded_fold,
        )
    };

    // Horizontal divider between the vertically tiled panes.
    ui.painter().hline(
        total_rect.x_range(),
        div_y + divider_h * 0.5,
        Stroke::new(1.0, t.border_strong),
    );

    // If the top tile moved this frame, feed its new offset to the bottom tile immediately.
    let bottom_in_scroll = if (top_scroll - prev_scroll).length_sq() > 0.25 {
        top_scroll
    } else {
        prev_scroll
    };

    // Bottom tile: New / Working draft
    let bottom_scroll = {
        let doc = diff.doc.as_ref().expect("DiffDocument initialized");
        let spans = &diff.syntax.as_ref().expect("SyntaxCache").new_spans;
        show_tile(
            ui,
            bottom_rect,
            ("diff-tile-new", pane_id),
            Side::New,
            &format!("NEW · {new_label}"),
            insertions,
            doc,
            spans,
            &font,
            row_h,
            num_col_w,
            marker_w,
            gutter_w,
            content_text_w,
            bottom_in_scroll,
            t,
            &mut expanded_fold,
        )
    };

    // Synchronize whichever tile scrolled so both stay locked row-for-row and column-for-column.
    if (top_scroll - prev_scroll).length_sq() > 0.25 {
        diff.scroll = top_scroll;
    } else if (bottom_scroll - bottom_in_scroll).length_sq() > 0.25 {
        diff.scroll = bottom_scroll;
        ui.ctx().request_repaint();
    }

    if let Some(fold) = expanded_fold {
        if let Some(doc) = diff.doc.as_mut() {
            doc.expand(fold);
        }
        ui.ctx().request_repaint();
    }

    let _ = ui.allocate_rect(total_rect, Sense::hover());
}

#[allow(clippy::too_many_arguments)]
fn show_tile(
    parent_ui: &mut Ui,
    rect: Rect,
    id_salt: (&str, u64),
    side: Side,
    title: &str,
    change_count: usize,
    doc: &DiffDocument,
    syntax_spans: &[LineSpans],
    font: &FontId,
    row_h: f32,
    num_col_w: f32,
    marker_w: f32,
    gutter_w: f32,
    content_text_w: f32,
    scroll: egui::Vec2,
    t: &Tokens,
    expanded_fold: &mut Option<usize>,
) -> egui::Vec2 {
    let header_rect = Rect::from_min_size(rect.min, vec2(rect.width(), TILE_HEADER_H));
    let body_rect = Rect::from_min_max(pos2(rect.left(), header_rect.bottom()), rect.max);

    paint_tile_header(parent_ui, header_rect, side, title, change_count, t);

    let mut body_ui = parent_ui.new_child(UiBuilder::new().max_rect(body_rect));
    body_ui.set_clip_rect(body_rect.intersect(parent_ui.clip_rect()));

    let rows = doc.rows(DiffLayout::SideBySide);
    if rows.is_empty() {
        let hint = if doc.old_text().is_empty() && doc.new_text().is_empty() {
            "Empty file"
        } else {
            "No lines"
        };
        body_ui.painter().text(
            body_rect.center(),
            Align2::CENTER_CENTER,
            hint,
            TextStyle::new(Family::Sans, Weight::W400, 12.0).font_id(),
            t.muted,
        );
        return scroll;
    }

    let total_h = rows.len() as f32 * row_h;
    let total_w = (gutter_w + GUTTER_PADDING / 2.0 + content_text_w).max(body_rect.width());

    let out = egui::ScrollArea::both()
        .id_salt(id_salt)
        .scroll_offset(scroll)
        .max_width(body_rect.width())
        .max_height(body_rect.height())
        .auto_shrink([false, false])
        .show_viewport(&mut body_ui, |ui, viewport| {
            let (content_rect, _) = ui.allocate_exact_size(vec2(total_w, total_h), Sense::hover());
            let first = (viewport.top() / row_h).floor().max(0.0) as usize;
            let last = ((viewport.bottom() / row_h).ceil().max(0.0) as usize).min(rows.len());
            let sticky_x = content_rect.left() + viewport.left();
            let visible_w = viewport.width();

            for (row_idx, &row) in rows.iter().enumerate().take(last).skip(first) {
                let top = content_rect.top() + row_idx as f32 * row_h;
                let row_rect = Rect::from_min_size(pos2(sticky_x, top), vec2(visible_w, row_h));
                match row {
                    DiffRow::Folded(fold) => {
                        let hidden = doc.folds()[fold as usize].len();
                        if paint_folded_row(
                            ui,
                            row_rect,
                            gutter_w,
                            hidden,
                            font,
                            t,
                            (id_salt.0, id_salt.1, fold),
                        ) {
                            *expanded_fold = Some(fold as usize);
                        }
                    }
                    DiffRow::Pair { old, new } => {
                        let line_idx = match side {
                            Side::Old => old,
                            Side::New => new,
                        };
                        let line = line_idx.map(|i| &doc.lines()[i as usize]);
                        paint_line_cell(
                            ui,
                            row_rect,
                            side,
                            doc,
                            line,
                            syntax_spans,
                            font,
                            num_col_w,
                            marker_w,
                            viewport.left(),
                            t,
                        );
                    }
                    DiffRow::Line(i) => {
                        let line = &doc.lines()[i as usize];
                        paint_line_cell(
                            ui,
                            row_rect,
                            side,
                            doc,
                            Some(line),
                            syntax_spans,
                            font,
                            num_col_w,
                            marker_w,
                            viewport.left(),
                            t,
                        );
                    }
                }
            }
        });

    out.state.clamped_offset()
}

fn paint_tile_header(
    ui: &Ui,
    rect: Rect,
    side: Side,
    title: &str,
    change_count: usize,
    t: &Tokens,
) {
    let accent = match side {
        Side::Old => t.danger,
        Side::New => t.success,
    };
    let bg = mix(accent, 0.08, t.work.gutter);
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let top_r = (t.surface.card_radius.round() as u8).saturating_sub(1);
    let corner = match side {
        Side::Old => CornerRadius { nw: top_r, ne: 0, sw: 0, se: 0 },
        Side::New => CornerRadius { nw: 0, ne: top_r, sw: 0, se: 0 },
    };
    p.rect_filled(rect, corner, bg);
    p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.fx.border));

    // Leading colour rail matching AESTHETIC.md.
    p.rect_filled(
        Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
        CornerRadius {
            nw: if side == Side::Old { top_r } else { 0 },
            ne: 0,
            sw: 0,
            se: 0,
        },
        fade(accent, 0.75),
    );

    let title_style = TextStyle::new(Family::Mono, Weight::W600, 11.0);
    let badge = match side {
        Side::Old => format!("-{change_count}"),
        Side::New => format!("+{change_count}"),
    };
    let badge_col = if change_count > 0 { accent } else { t.muted };
    let badge_galley = ui.fonts_mut(|f| f.layout_no_wrap(badge, title_style.font_id(), badge_col));
    let badge_x = rect.right() - 10.0 - badge_galley.size().x;
    p.galley(
        pos2(badge_x, rect.center().y - badge_galley.size().y / 2.0),
        badge_galley,
        badge_col,
    );

    let title_clip = Rect::from_min_max(
        pos2(rect.left() + 10.0, rect.top()),
        pos2((badge_x - 8.0).max(rect.left() + 10.0), rect.bottom()),
    );
    p.with_clip_rect(title_clip.intersect(p.clip_rect())).text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        title_style.font_id(),
        t.text2,
    );
}

pub(super) fn paint_folded_row(
    ui: &mut Ui,
    rect: Rect,
    gutter_w: f32,
    hidden: usize,
    font: &FontId,
    t: &Tokens,
    id_salt: (&str, u64, u32),
) -> bool {
    let resp = ui.interact(rect, ui.make_persistent_id(id_salt), Sense::click());
    resp.widget_info(|| {
        WidgetInfo::labeled(Role::Button, true, format!("Show {hidden} unchanged lines"))
    });
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let fill = if resp.hovered() {
        mix(t.ramp[1], 0.16, t.work.gutter)
    } else {
        fade(t.work.gutter, 0.85)
    };
    painter.rect_filled(rect, 0.0, fill);
    painter.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(0.5, fade(t.fx.border, 0.6)));
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(0.5, fade(t.fx.border, 0.6)));

    let label = if hidden == 1 {
        "··· 1 unchanged line (click to expand)".to_owned()
    } else {
        format!("··· {hidden} unchanged lines (click to expand)")
    };
    let text_col = if resp.hovered() { t.accent } else { t.muted };
    painter.text(
        pos2(rect.left() + gutter_w + GUTTER_PADDING / 2.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font.clone(),
        text_col,
    );
    if resp.has_focus() {
        painter.rect_stroke(
            rect.shrink(1.0),
            2.0,
            Stroke::new(1.5, fade(t.ramp[1], 0.7)),
            StrokeKind::Inside,
        );
    }
    resp.clicked()
}

/// Paints one line cell (sticky gutter + line number + `+/-` marker + row tint + word emphasis +
/// syntax-highlighted text), copied 1:1 from Orbit mobile (`editor/diff/view.rs`).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_line_cell(
    ui: &Ui,
    rect: Rect,
    side: Side,
    doc: &DiffDocument,
    line: Option<&DiffLine>,
    syntax_spans: &[LineSpans],
    font: &FontId,
    num_col_w: f32,
    marker_w: f32,
    scroll_x: f32,
    t: &Tokens,
) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let gutter_w = num_col_w + marker_w;
    let gutter = Rect::from_min_size(rect.min, vec2(gutter_w, rect.height()));
    let num_rect = Rect::from_min_size(rect.min, vec2(num_col_w, rect.height()));
    let marker_rect = Rect::from_min_size(pos2(num_rect.right(), rect.top()), vec2(marker_w, rect.height()));
    let text_clip = Rect::from_min_max(
        pos2(gutter.right() + GUTTER_PADDING / 2.0, rect.top()),
        rect.max,
    );

    let Some(line) = line else {
        painter.rect_filled(rect, 0.0, fade(t.work.gutter, 0.45));
        painter.rect_filled(gutter, 0.0, fade(t.work.gutter, 0.65));
        painter.vline(gutter.right(), rect.y_range(), Stroke::new(1.0, fade(t.fx.border, 0.6)));
        return;
    };

    let tint = match line.kind {
        LineKind::Inserted => Some(t.success),
        LineKind::Deleted => Some(t.danger),
        LineKind::Unchanged => None,
    };

    if let Some(tint) = tint {
        painter.rect_filled(rect, 0.0, fade(tint, 0.13));
    }
    let gutter_bg = match tint {
        Some(tint) => mix(tint, 0.18, t.work.gutter),
        None => t.work.gutter,
    };
    painter.rect_filled(gutter, 0.0, gutter_bg);
    painter.vline(gutter.right(), rect.y_range(), Stroke::new(1.0, t.fx.border));

    let number = match side {
        Side::Old => line.old_number,
        Side::New => line.new_number,
    };
    if let Some(n) = number {
        painter.text(
            pos2(num_rect.right() - GUTTER_PADDING, num_rect.center().y),
            Align2::RIGHT_CENTER,
            n,
            font.clone(),
            t.work.gutter_text,
        );
    }

    if let Some(tint) = tint {
        let marker = match line.kind {
            LineKind::Inserted => "+",
            LineKind::Deleted => "-",
            LineKind::Unchanged => "",
        };
        painter.text(
            marker_rect.center(),
            Align2::CENTER_CENTER,
            marker,
            font.clone(),
            tint,
        );
    }

    let text = doc.text(line);
    if text.is_empty() {
        return;
    }

    let spans = number
        .and_then(|n| syntax_spans.get(n.saturating_sub(1) as usize))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let job = line_layout_job(text, spans, font, t.text);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let top = text_clip.center().y - galley.size().y / 2.0;
    let origin = pos2(text_clip.left() - scroll_x, top);
    let text_painter = painter.with_clip_rect(text_clip.intersect(painter.clip_rect()));

    if let (Some(tint), Some(row)) = (tint, galley.rows.first()) {
        let emphasis_fill = fade(tint, 0.32);
        for range in doc.emphasis(line) {
            let start = text[..range.start as usize].chars().count();
            let end = start + text[range.start as usize..range.end as usize].chars().count();
            let left = origin.x + row.x_offset(CharIndex(start));
            let right = origin.x + row.x_offset(CharIndex(end));
            let highlight = Rect::from_min_max(
                pos2(left, rect.top() + 1.0),
                pos2(right, rect.bottom() - 1.0),
            );
            text_painter.rect_filled(highlight, 2.0, emphasis_fill);
        }
    }

    text_painter.galley(origin, galley, t.text);
}

fn line_layout_job(
    text: &str,
    spans: &[(Color32, Range<usize>)],
    font: &FontId,
    default_color: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    if spans.is_empty() {
        job.append(
            text,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: default_color,
                ..Default::default()
            },
        );
        return job;
    }
    let mut cursor = 0usize;
    for (color, range) in spans {
        if range.start > cursor && range.start <= text.len() {
            job.append(
                &text[cursor..range.start],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: default_color,
                    ..Default::default()
                },
            );
        }
        let end = range.end.min(text.len());
        let start = range.start.min(end);
        if end > start {
            job.append(
                &text[start..end],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: *color,
                    ..Default::default()
                },
            );
            cursor = end;
        }
    }
    if cursor < text.len() {
        job.append(
            &text[cursor..],
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: default_color,
                ..Default::default()
            },
        );
    }
    job
}

pub(super) fn digit_count(number: u32) -> u32 {
    number.max(10).ilog10() + 1
}

/// Label describing the active diff baseline for the status bar.
pub(crate) fn source_pill_label(diff: &DiffState, has_git_baseline: bool) -> String {
    match &diff.source {
        DiffSource::Auto => if has_git_baseline { "vs HEAD" } else { "vs Saved" }.into(),
        DiffSource::Saved => "vs Saved".into(),
        DiffSource::File(path) => format!("vs {}", leaf_name(path)),
        DiffSource::Commit { old_label, new_label } => format!("{old_label} → {new_label}"),
    }
}
