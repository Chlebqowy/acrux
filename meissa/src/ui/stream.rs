use crate::acp::ToolCallStatus;
use crate::markdown::{render_markdown, wrap_plain};
use crate::state::{
    truncate_ellipsis, truncate_middle_path, AppState, StreamItem,
};
use crate::ui::centered_column;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph, Wrap};
use ratatui::Frame;


pub fn render_paused_banner(frame: &mut Frame, area: Rect, state: &AppState) {
    let themed = crate::theme::of(state);
    let t = &themed;
    let col = centered_column(area, crate::ui::COLUMN);
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(t.warning))
        .padding(Padding::new(1, 1, 0, 0))
        .style(Style::default().bg(t.warn_bg).fg(t.text));
    let inner = block.inner(col);
    frame.render_widget(block, col);

    let line = Line::from(vec![
        Span::styled(
            "⏸ Paused & saved  ",
            Style::default().fg(t.warning).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "Alt+Z to resume",
            Style::default().fg(t.text),
        ),
    ]);
    frame.render_widget(Paragraph::new(line).wrap(Wrap { trim: true }), inner);
}


pub fn render_error_banner(frame: &mut Frame, area: Rect, state: &AppState) {
    let Some(err) = &state.error_banner else {
        return;
    };
    let themed = crate::theme::of(state);
    let t = &themed;
    let col = centered_column(area, crate::ui::COLUMN);
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(t.danger))
        .padding(Padding::new(1, 1, 0, 0))
        .style(Style::default().bg(t.danger_bg).fg(t.text));
    let inner = block.inner(col);
    frame.render_widget(block, col);

    let line = Line::from(vec![
        Span::styled(
            "× Connection error  ",
            Style::default().fg(t.danger).add_modifier(Modifier::BOLD),
        ),
        Span::styled(err.clone(), Style::default().fg(t.text)),
    ]);
    frame.render_widget(
        Paragraph::new(line).wrap(Wrap { trim: true }),
        inner,
    );
}

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, prefs: &acrux::ui::prefs::Prefs) {
    let themed = crate::theme::of(state);
    let t = &themed;
    let col = centered_column(area, crate::ui::COLUMN);

    if state.items.is_empty() {
        render_empty_state(frame, col, state);
        return;
    }

    let width = col.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(""));

    let mut prev_was_tool = false;
    let mut turn = crate::ui::turn::Turn::default();
    for item in &state.items {
        let is_tool = matches!(item, StreamItem::ToolInline { .. });
        // A new prompt closes the turn before it: what it used goes under its replies.
        if let StreamItem::User { text, .. } = item {
            if !turn.is_empty() {
                if prev_was_tool {
                    lines.push(Line::from(""));
                }
                lines.extend(crate::ui::turn::summary(&turn, state, prefs, width, t));
                turn = crate::ui::turn::Turn::default();
            }
            turn.prompts.push(text);
        }
        match item {
            StreamItem::Assistant { markdown, .. } => {
                if !turn.markdown.is_empty() {
                    turn.markdown.push('\n');
                }
                turn.markdown.push_str(markdown);
            }
            StreamItem::ToolInline { tool_call_id } => {
                if let Some(tc) = state.tools.iter().find(|x| x.id == *tool_call_id) {
                    turn.tools.push(tc);
                }
            }
            _ => {}
        }
        if prev_was_tool && !is_tool {
            lines.push(Line::from(""));
        }
        prev_was_tool = is_tool;

        match item {
            StreamItem::User {
                text,
                timestamp,
                delivered,
            } => {
                let bar_col = if *delivered { t.violet } else { t.border_strong };
                let body_col = if *delivered { t.text } else { t.text_muted };
                // Header
                let mut hdr = vec![
                    Span::styled("▌ ", Style::default().fg(bar_col)),
                    Span::styled(
                        "You",
                        Style::default().fg(bar_col).add_modifier(Modifier::BOLD),
                    ),
                ];
                if !timestamp.is_empty() {
                    hdr.push(Span::styled(
                        format!("  {timestamp}"),
                        Style::default().fg(t.text_muted),
                    ));
                }
                if !*delivered {
                    hdr.push(Span::styled(
                        "  · not seen by agent  ",
                        Style::default().fg(t.border_strong),
                    ));
                    hdr.push(Span::styled(
                        "Alt+Enter",
                        Style::default()
                            .fg(t.accent_strong)
                            .add_modifier(Modifier::BOLD),
                    ));
                    hdr.push(Span::styled(
                        " resend",
                        Style::default().fg(t.text_muted),
                    ));
                }
                lines.push(Line::from(hdr));

                // Body on subtle raised surface tint (grayed out if not seen by agent)
                for wrapped in wrap_plain(text, width.saturating_sub(4)) {
                    lines.push(Line::from(vec![
                        Span::styled("▌ ", Style::default().fg(bar_col)),
                        Span::styled(wrapped, Style::default().fg(body_col)),
                    ]));
                }
                lines.push(Line::from(""));
            }

            StreamItem::Assistant {
                thought,
                thought_expanded,
                thought_seconds,
                markdown,
                streaming,
                elapsed_secs,
            } => {
                let mut hdr = vec![Span::styled(
                    format!("◆ {}", state.agent_name),
                    Style::default()
                        .fg(t.accent)
                        .add_modifier(Modifier::BOLD),
                )];
                if *streaming && state.turn_active {
                    let detail = truncate_ellipsis(&state.live_activity_detail(), width.saturating_sub(state.agent_name.len() + 6));
                    hdr.push(Span::styled(
                        format!("  {} {detail}", crate::ui::BUSY),
                        Style::default().fg(t.info),
                    ));
                } else if let Some(secs) = elapsed_secs {
                    hdr.push(Span::styled(
                        format!(
                            "  {} {} for {secs:.1}s",
                            state.completed_glyph(),
                            state.thinking_past_label()
                        ),
                        Style::default().fg(t.text_muted),
                    ));
                }
                lines.push(Line::from(hdr));

                // Collapsible thinking trace
                if !thought.is_empty() {
                    let chevron = if *thought_expanded { "▾" } else { "▸" };
                    let dur = thought_seconds
                        .map(|s| format!(" ({s:.1}s)"))
                        .unwrap_or_default();
                    let glyph = if *streaming && state.turn_active && markdown.is_empty() {
                        crate::ui::BUSY
                    } else {
                        state.completed_glyph()
                    };
                    let verb = if *streaming && state.turn_active && markdown.is_empty() {
                        state.thinking_label()
                    } else {
                        state.thinking_past_label()
                    };
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("{chevron} {glyph} {verb}{dur}"),
                            Style::default().fg(t.text_muted),
                        ),
                    ]));
                    if *thought_expanded {
                        for wrapped in wrap_plain(thought, width.saturating_sub(3)) {
                            lines.push(Line::from(vec![
                                Span::styled("│ ", Style::default().fg(t.border_strong)),
                                Span::styled(wrapped, Style::default().fg(t.text_muted)),
                            ]));
                        }
                    }
                    lines.push(Line::from(""));
                }

                // Markdown body
                if !markdown.is_empty() {
                    let md_lines = render_markdown(markdown, width, t);
                    lines.extend(md_lines);
                    if *streaming && state.turn_active && let Some(last) = lines.last_mut() {
                        last.spans.push(Span::styled("▍", Style::default().fg(t.accent)));
                    }
                } else if *streaming && state.turn_active {
                    let detail = truncate_ellipsis(&state.live_activity_detail(), width.saturating_sub(4));
                    lines.push(Line::from(Span::styled(
                        format!("{} {detail}", crate::ui::BUSY),
                        Style::default().fg(t.accent_strong),
                    )));
                }
                lines.push(Line::from(""));
            }

            StreamItem::ToolInline { tool_call_id } => {
                if let Some(tc) = state.tools.iter().find(|x| x.id == *tool_call_id) {
                    let (sym, status_color) = match tc.status {
                        ToolCallStatus::Completed => ("✓", t.success),
                        ToolCallStatus::Failed => ("×", t.danger),
                        ToolCallStatus::InProgress => (crate::ui::BUSY, t.info),
                        ToolCallStatus::Pending => ("○", t.text_muted),
                    };
                    let loc = tc
                        .locations
                        .first()
                        .map(|p| truncate_middle_path(p, width.saturating_sub(34)))
                        .unwrap_or_else(|| {
                            truncate_ellipsis(
                                tc.raw_input.lines().next().unwrap_or(""),
                                width.saturating_sub(34),
                            )
                        });
                    let dur = tc.duration_label();
                    let row_bg = t.surface;

                    let (cat_glyph, cat_color) = crate::ui::tool_style(tc.kind, t);
                    let used = 2 + 2 + 2 + tc.title.len() + 3 + loc.chars().count() + 3 + dur.len() + 1;
                    let pad = width.saturating_sub(used);

                    lines.push(Line::from(vec![
                        Span::styled("▎ ", Style::default().fg(status_color).bg(row_bg)),
                        Span::styled(
                            format!("{sym} "),
                            Style::default()
                                .fg(status_color)
                                .bg(row_bg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            format!("{cat_glyph} "),
                            Style::default().fg(cat_color).bg(row_bg),
                        ),
                        Span::styled(
                            tc.title.clone(),
                            Style::default()
                                .fg(cat_color)
                                .bg(row_bg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(" · ", Style::default().fg(t.text_muted).bg(row_bg)),
                        Span::styled(loc, Style::default().fg(t.text_secondary).bg(row_bg)),
                        Span::styled(" ".repeat(pad.max(1)), Style::default().bg(row_bg)),
                        Span::styled(format!("{dur} "), Style::default().fg(t.text_muted).bg(row_bg)),
                    ]));
                }
            }

            StreamItem::SystemNote { text, is_error } => {
                let color = if *is_error { t.danger } else { t.text_muted };
                let icon = if *is_error { "× " } else { "• " };
                for (i, wrapped) in wrap_plain(text, width.saturating_sub(3))
                    .into_iter()
                    .enumerate()
                {
                    let prefix = if i == 0 { icon } else { "  " };
                    lines.push(Line::from(vec![
                        Span::styled(prefix, Style::default().fg(color)),
                        Span::styled(wrapped, Style::default().fg(color)),
                    ]));
                }
                lines.push(Line::from(""));
            }
        }
    }

    if prev_was_tool && !turn.is_empty() {
        lines.push(Line::from(""));
    }
    lines.extend(crate::ui::turn::summary(&turn, state, prefs, width, t));

    // If a turn is active before the first streaming assistant chunk arrives, show live activity right below the prompt
    let has_streaming_assistant = matches!(
        state.items.last(),
        Some(StreamItem::Assistant { streaming: true, .. })
    );
    if state.turn_active && !has_streaming_assistant {
        let detail = truncate_ellipsis(&state.live_activity_detail(), width.saturating_sub(4));
        lines.push(Line::from(vec![
            Span::styled(
                format!("{} ", crate::ui::BUSY),
                Style::default()
                    .fg(t.accent_strong)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(detail, Style::default().fg(t.info)),
        ]));
        lines.push(Line::from(""));
    }

    let total_lines = lines.len() as u16;
    let visible_h = col.height;
    let max_scroll = total_lines.saturating_sub(visible_h);
    let scroll_y = if state.stream_auto_follow {
        max_scroll
    } else {
        state.stream_scroll.min(max_scroll)
    };

    let para = Paragraph::new(lines)
        .scroll((scroll_y, 0))
        .style(Style::default().bg(t.bg).fg(t.text));
    frame.render_widget(para, col);
}

fn render_empty_state(frame: &mut Frame, area: Rect, state: &AppState) {
    let themed = crate::theme::of(state);
    let t = &themed;
    // Meissa's icon (sixel / kitty / iTerm2, half blocks elsewhere) above the agent's name.
    let icon_rows: u16 = if area.height >= 26 && area.width >= 44 { 8 } else if area.height >= 18 { 5 } else { 0 };
    let gap = if icon_rows > 0 { 1 } else { 0 };
    let body_h = 4 + icon_rows + gap;
    let top_pad = area.height.saturating_sub(body_h) / 2;
    frame.render_widget(Block::default().style(Style::default().bg(t.bg)), area);
    if icon_rows > 0 {
        let size = crate::icon::size_for(icon_rows);
        let x = area.x + area.width.saturating_sub(size.width) / 2;
        let icon_area = Rect::new(x, area.y + top_pad, size.width.min(area.width), size.height);
        crate::icon::draw(frame, icon_area, state.backend, t.bg);
    }
    let mut lines = vec![Line::from(""); (top_pad + icon_rows + gap) as usize];

    lines.push(Line::from(t.gradient_spans(state.backend.label(), true, None)));
    lines.push(Line::from(Span::styled(
        format!(
            "{}  ·  {}  ·  {}",
            state.workspace_short_name(),
            state.current_model_name(),
            state.current_mode_name()
        ),
        Style::default().fg(t.text_muted),
    )));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("Ctrl+P", Style::default().fg(t.accent_strong).add_modifier(Modifier::BOLD)),
        Span::styled(" palette   ", Style::default().fg(t.text_muted)),
        Span::styled("Ctrl+G", Style::default().fg(t.accent_strong).add_modifier(Modifier::BOLD)),
        Span::styled(" engine   ", Style::default().fg(t.text_muted)),
        Span::styled("Ctrl+T", Style::default().fg(t.accent_strong).add_modifier(Modifier::BOLD)),
        Span::styled(" theme", Style::default().fg(t.text_muted)),
    ]));

    let skip = (top_pad + icon_rows + gap).min(area.height);
    let text_area = Rect::new(area.x, area.y + skip, area.width, area.height - skip);
    let lines = lines.split_off(skip as usize);
    frame.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .style(Style::default().bg(t.bg)),
        text_area,
    );
}

pub fn render_permission_prompt(frame: &mut Frame, area: Rect, state: &AppState) {
    let Some(req) = &state.pending_permission else {
        return;
    };
    let themed = crate::theme::of(state);
    let t = &themed;
    let col = centered_column(area, crate::ui::COLUMN);

    // Subtle raised surface with left amber accent bar — NO 4-sided box!
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(t.warning))
        .padding(Padding::new(2, 1, 0, 0))
        .style(Style::default().bg(t.warn_bg).fg(t.text));
    let inner = block.inner(col);
    frame.render_widget(block, col);

    let max_w = inner.width as usize;
    let queue_note = if state.permission_queue.is_empty() {
        String::new()
    } else {
        format!("  (+{} queued)", state.permission_queue.len())
    };

    let mut actions = vec![Span::styled(
        " y  Allow once ",
        Style::default()
            .fg(t.text_on_accent)
            .bg(t.accent)
            .add_modifier(Modifier::BOLD),
    )];
    if req.find_option(&["allow_always"]).is_some() {
        actions.extend([
            Span::raw("   "),
            Span::styled(
                " a ",
                Style::default()
                    .fg(t.text)
                    .bg(t.surface_raised)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" Always allow", Style::default().fg(t.text_secondary)),
        ]);
    }
    actions.extend([
        Span::raw("   "),
        Span::styled(
            " n ",
            Style::default()
                .fg(t.danger)
                .bg(t.surface_raised)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" Deny   ", Style::default().fg(t.text_secondary)),
        Span::styled("Ctrl+K quick allow", Style::default().fg(t.text_muted)),
    ]);

    let lines = vec![
        Line::from(vec![
            Span::styled(
                "▲ Permission required",
                Style::default()
                    .fg(t.warning)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ·  {} ({}){queue_note}", req.title, req.kind.label()),
                Style::default().fg(t.text_secondary),
            ),
        ]),
        Line::from(Span::styled(
            truncate_ellipsis(&req.summary, max_w),
            Style::default()
                .fg(t.text)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(actions),
    ];

    frame.render_widget(Paragraph::new(lines), inner);
}

pub fn render_out_of_tokens_banner(frame: &mut Frame, area: Rect, state: &AppState) {
    let Some((headline, detail)) = state.out_of_tokens_notice() else {
        return;
    };
    let themed = crate::theme::of(state);
    let t = &themed;
    let col = centered_column(area, crate::ui::COLUMN);

    // High-visibility danger banner with left accent bar — zero 4-sided box clutter
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(t.danger))
        .padding(Padding::new(2, 1, 0, 0))
        .style(Style::default().bg(t.danger_bg).fg(t.text));
    let inner = block.inner(col);
    frame.render_widget(block, col);

    let max_w = inner.width as usize;
    let lines = vec![
        Line::from(vec![
            Span::styled(
                " ▲ OUT OF TOKENS ",
                Style::default()
                    .fg(t.text_on_accent)
                    .bg(t.danger)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            Span::styled(
                truncate_ellipsis(&headline, max_w.saturating_sub(20)),
                Style::default()
                    .fg(t.danger)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            truncate_ellipsis(&detail, max_w),
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("Ctrl+G", Style::default().fg(t.accent_strong).add_modifier(Modifier::BOLD)),
            Span::styled(" switch engine   ", Style::default().fg(t.text_secondary)),
            Span::styled("Ctrl+H", Style::default().fg(t.accent_strong).add_modifier(Modifier::BOLD)),
            Span::styled(" rollover   ", Style::default().fg(t.text_secondary)),
            Span::styled("/local", Style::default().fg(t.accent_strong).add_modifier(Modifier::BOLD)),
            Span::styled(" offline LLM", Style::default().fg(t.text_secondary)),
        ]),
    ];

    frame.render_widget(Paragraph::new(lines), inner);
}
