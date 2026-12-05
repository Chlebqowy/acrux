use crate::acp::SlashCommandInfo;
use crate::state::{truncate_ellipsis, AppState, FocusPane};
use crate::ui::centered_column;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::symbols::merge::MergeStrategy;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;

pub fn render(frame: &mut Frame, area: Rect, state: &AppState) {
    let themed = crate::theme::of(state);
    let t = &themed;
    let focused = state.focus == FocusPane::Composer
        && state.active_tile == 0
        && !state.show_palette
        && state.active_picker.is_none();
    let is_thinking = state.turn_active || state.local_status.is_some();
    let hairline = if is_thinking {
        t.thinking_bar_colors(state.tick).0
    } else if focused {
        t.accent
    } else {
        t.border
    };

    // Single top hairline separating stream from composer; breathes between the ramp ends while the agent works.
    let block = Block::default()
        .borders(Borders::TOP)
        .merge_borders(MergeStrategy::Exact)
        .border_style(Style::default().fg(hairline))
        .style(Style::default().bg(t.surface_raised).fg(t.text));
    let inner_full = block.inner(area);
    frame.render_widget(block, area);

    let col = centered_column(inner_full, crate::ui::COLUMN);
    let padded = Rect {
        x: col.x,
        y: col.y.saturating_add(1),
        width: col.width,
        height: col.height.saturating_sub(1),
    };

    let is_empty = state.input_lines.len() == 1 && state.input_lines[0].is_empty();
    let mut lines: Vec<Line<'static>> = Vec::new();

    if is_empty {
        let unseen = state.unseen_user_count();
        let placeholder = if let Some(req) = &state.pending_permission {
            if req.find_option(&["allow_always"]).is_some() {
                "y / a / n".to_string()
            } else {
                "y / n".to_string()
            }
        } else if unseen > 0 && !state.turn_active {
            format!(
                "Alt+Enter sends {unseen} unseen message{}",
                if unseen == 1 { "" } else { "s" }
            )
        } else if state.turn_active {
            "Working…  Esc to cancel".to_string()
        } else {
            format!("Message {}…", state.backend.label())
        };
        lines.push(Line::from(vec![
            Span::styled(
                "› ",
                Style::default()
                    .fg(t.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                truncate_ellipsis(&placeholder, padded.width.saturating_sub(3) as usize),
                Style::default().fg(t.text_muted),
            ),
        ]));
    } else {
        for (row_idx, line) in state.input_lines.iter().enumerate() {
            let prefix = if row_idx == 0 { "› " } else { "  " };
            lines.push(Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default()
                        .fg(t.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(line.clone(), Style::default().fg(t.text)),
            ]));
        }
    }

    frame.render_widget(
        Paragraph::new(lines).style(Style::default().bg(t.surface_raised)),
        padded,
    );

    // Hardware cursor placement when composer is focused
    if focused && padded.height > 0 && padded.width > 3 {
        let cx = (padded.x + 2 + state.cursor_col as u16).min(padded.x + padded.width - 1);
        let cy = (padded.y + state.cursor_row as u16).min(padded.y + padded.height - 1);
        frame.set_cursor_position((cx, cy));
    }
}


pub fn render_autocomplete(
    frame: &mut Frame,
    center_area: Rect,
    state: &AppState,
    matches: &[&SlashCommandInfo],
) {
    let themed = crate::theme::of(state);
    let t = &themed;
    let total = matches.len();
    let max_visible = 8usize.min(total);
    let show_header = total > max_visible;
    let popup_h = (max_visible as u16) + 2 + if show_header { 1 } else { 0 };
    let col = centered_column(center_area, 62);
    let input_rows = (state.input_lines.len() as u16).clamp(1, 5);
    let composer_h = input_rows + 3;
    let y = center_area
        .y
        .saturating_add(center_area.height)
        .saturating_sub(composer_h + popup_h);

    let popup = Rect {
        x: col.x,
        y,
        width: col.width,
        height: popup_h,
    };

    // Scroll window tracks state.autocomplete_idx
    let selected_idx = state.autocomplete_idx.min(total.saturating_sub(1));
    let start = if selected_idx >= max_visible {
        (selected_idx + 1 - max_visible).min(total.saturating_sub(max_visible))
    } else {
        0
    };

    frame.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .padding(Padding::new(1, 1, 0, 0))
        .style(Style::default().bg(t.surface_raised).fg(t.text));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let mut lines = Vec::new();
    if show_header {
        lines.push(Line::from(vec![
            Span::styled(
                format!("Commands ({}/{total})", selected_idx + 1),
                Style::default()
                    .fg(t.text_muted)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "  ·  Tab",
                Style::default().fg(t.border_strong),
            ),
        ]));
    }
    let inner_w = inner.width as usize;
    for (offset, cmd) in matches.iter().skip(start).take(max_visible).enumerate() {
        let abs_idx = start + offset;
        let selected = abs_idx == selected_idx;
        let bg = if selected {
            t.surface_active
        } else {
            t.surface_raised
        };
        let marker = if selected { "▌ " } else { "  " };
        let name_col = format!("/{:<11} ", cmd.name);
        let desc = truncate_ellipsis(&cmd.description, inner_w.saturating_sub(name_col.len() + 3));
        let pad = inner_w.saturating_sub(2 + name_col.len() + desc.chars().count());
        lines.push(Line::from(vec![
            Span::styled(marker, Style::default().fg(t.accent).bg(bg)),
            Span::styled(
                name_col,
                Style::default()
                    .fg(t.accent_strong)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(desc, Style::default().fg(t.text_secondary).bg(bg)),
            Span::styled(" ".repeat(pad), Style::default().bg(bg)),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}
