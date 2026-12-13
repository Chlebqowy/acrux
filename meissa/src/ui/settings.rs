//! Tabbed Settings sheet renderer (`crate::settings`): matches the Links overlay's tab strip
//! and Meissa's hairline/accent styling.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};

use crate::settings::{Page, Row, SettingsSheet};
use crate::state::{AppState, truncate_ellipsis};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, sheet: &SettingsSheet) {
    let themed = crate::theme::of(state);
    let t = &themed;
    let rows = sheet.rows(state);
    let selectable_total = rows.iter().filter(|r| matches!(r, Row::Item { .. })).count();
    let sel_item = sheet.row.min(selectable_total.saturating_sub(1));

    let w = area.width.saturating_sub(6).clamp(66, 90);
    let h = area.height.saturating_sub(4).clamp(16, 26);
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let modal = Rect { x, y, width: w, height: h };

    frame.render_widget(Clear, modal);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(t.surface_raised).fg(t.text));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let max_w = inner.width as usize;

    // Header: "Settings" + tab chips + counter
    let mut header = vec![Span::styled(
        "Settings  ",
        Style::default().fg(t.text).add_modifier(Modifier::BOLD),
    )];
    for page in Page::ALL {
        let active = page == sheet.page;
        let style = if active {
            Style::default().fg(t.text).bg(t.surface_active).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(t.text_muted)
        };
        header.push(Span::styled(format!(" {} ", page.label()), style));
        header.push(Span::raw(" "));
    }
    let counter = if selectable_total == 0 {
        String::new()
    } else {
        format!("{}/{selectable_total}", sel_item + 1)
    };
    let head_len: usize = header.iter().map(|s| s.content.chars().count()).sum();
    if head_len + counter.len() < max_w {
        let gap = max_w - head_len - counter.len();
        header.push(Span::raw(" ".repeat(gap)));
        header.push(Span::styled(counter, Style::default().fg(t.text_muted)));
    }

    let mut lines: Vec<Line<'static>> = vec![
        Line::from(header),
        Line::from(Span::styled("─".repeat(max_w), Style::default().fg(t.border))),
    ];

    // Convert logical rows to display lines, tracking which visual line holds the selected item.
    let mut body: Vec<Line<'static>> = Vec::new();
    let mut selected_line = 0usize;
    let mut item_idx = 0usize;

    for row in &rows {
        match row {
            Row::Section(title) => {
                if !body.is_empty() {
                    body.push(Line::from(""));
                }
                body.push(Line::from(Span::styled(
                    (*title).to_string(),
                    Style::default().fg(t.accent_strong).add_modifier(Modifier::BOLD),
                )));
            }
            Row::Item { label, value, hint, .. } => {
                let selected = item_idx == sel_item;
                if selected {
                    selected_line = body.len();
                }
                item_idx += 1;

                let bg = if selected { t.surface_active } else { t.surface_raised };
                let marker = if selected { "▌ " } else { "  " };
                let val_shown = if selected && sheet.editing {
                    format!("{}▍", sheet.buf)
                } else {
                    value.clone()
                };
                let left_w = 28usize.min(max_w.saturating_sub(24));
                let left = truncate_ellipsis(label, left_w);
                let right_hint = if selected && !hint.is_empty() {
                    format!("  {hint}")
                } else {
                    String::new()
                };
                let val_avail = max_w.saturating_sub(2 + left_w + 2 + right_hint.chars().count());
                let val_fit = truncate_ellipsis(&val_shown, val_avail.max(8));
                let val_col = if selected && sheet.editing { t.warning } else { t.accent_strong };
                let pad_mid = left_w.saturating_sub(left.chars().count()) + 2;
                let used = 2 + left.chars().count() + pad_mid + val_fit.chars().count() + right_hint.chars().count();
                let pad_end = max_w.saturating_sub(used);

                body.push(Line::from(vec![
                    Span::styled(marker, Style::default().fg(t.accent).bg(bg)),
                    Span::styled(
                        left,
                        Style::default().fg(t.text).bg(bg).add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                    ),
                    Span::styled(" ".repeat(pad_mid), Style::default().bg(bg)),
                    Span::styled(
                        val_fit,
                        Style::default().fg(val_col).bg(bg).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(right_hint, Style::default().fg(t.text_muted).bg(bg)),
                    Span::styled(" ".repeat(pad_end), Style::default().bg(bg)),
                ]));
            }
        }
    }

    let list_cap = inner.height.saturating_sub(4).max(1) as usize;
    let start = if selected_line >= list_cap {
        (selected_line + 1 - list_cap).min(body.len().saturating_sub(list_cap))
    } else {
        0
    };
    lines.extend(body.into_iter().skip(start).take(list_cap));
    while lines.len() < inner.height.saturating_sub(2) as usize {
        lines.push(Line::from(""));
    }

    lines.push(Line::from(""));
    let footer = if sheet.editing {
        "Type value  ·  Enter save  ·  Esc cancel"
    } else {
        "Tab / 1-6 page  ·  ↑/↓ select  ·  ←/→ adjust  ·  Enter edit  ·  Esc close"
    };
    lines.push(Line::from(Span::styled(
        truncate_ellipsis(footer, max_w),
        Style::default().fg(t.text_muted),
    )));

    frame.render_widget(Paragraph::new(lines), inner);
}
