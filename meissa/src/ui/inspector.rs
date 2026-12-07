use crate::acp::{PlanStatus, ToolCallStatus};
use crate::ui::section_header;
use crate::state::{truncate_ellipsis, AppState, FocusPane};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::symbols::merge::MergeStrategy;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Padding, Paragraph};
use ratatui::Frame;

pub fn render(frame: &mut Frame, area: Rect, state: &AppState) {
    let mut themed = crate::theme::of(state);
    themed.surface = themed.surface_alt;
    let t = &themed;
    let focused = state.focus == FocusPane::Inspector;
    let border_color = if focused { t.accent } else { t.border };

    // Single left hairline divider — cleanly merges with touching borders, zero double lines
    let block = Block::default()
        .borders(Borders::LEFT)
        .merge_borders(MergeStrategy::Exact)
        .border_style(Style::default().fg(border_color))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(t.surface).fg(t.text));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let max_w = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();

    // Header: Live status (including Local LLM launching/computing) + elapsed turn timer
    let elapsed = state.turn_elapsed_secs();
    let timer = format!("{:02}:{:02}", elapsed / 60, elapsed % 60);
    let (activity, act_color) = if let Some(loc_st) = &state.local_status {
        (
            format!(
                "{} {}",
                crate::ui::BUSY,
                truncate_ellipsis(loc_st, max_w.saturating_sub(9))
            ),
            t.warning,
        )
    } else if state.turn_active {
        (format!("{} Working", crate::ui::BUSY), t.info)
    } else {
        ("● Idle".to_string(), t.success)
    };
    // Meissa's icon (3 rows, square) sits in the top-right corner, beside the first three rows.
    let icon = crate::icon::size_for(3);
    let icon_w = if inner.width >= 24 && inner.height >= 8 { icon.width + 1 } else { 0 };
    let pad = max_w.saturating_sub(activity.chars().count() + timer.len() + icon_w as usize);
    lines.push(Line::from(vec![
        Span::styled(
            activity,
            Style::default().fg(act_color).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(pad.max(1))),
        Span::styled(timer, Style::default().fg(t.text_muted)),
    ]));
    lines.push(Line::from(""));
    if icon_w > 0 {
        lines.push(Line::from(""));
    }

    // Section 1: Steps checklist
    let done_steps = state
        .plan
        .iter()
        .filter(|p| p.status == PlanStatus::Completed)
        .count();
    let steps_count = if state.plan.is_empty() {
        None
    } else {
        Some(format!("{done_steps}/{}", state.plan.len()))
    };
    lines.push(section_header("▤", "Steps", steps_count, t.warning, true, t));
    if !state.plan.is_empty() {
        let n = state.plan.len();
        let w = max_w.saturating_sub(2).min(26);
        let mut bar = vec![Span::raw("  ")];
        bar.extend(t.gradient_bar(w, (w * done_steps + n / 2) / n));
        lines.push(Line::from(bar));
    }
    if state.plan.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No active plan",
            Style::default().fg(t.text_muted),
        )));
    } else {
        for entry in &state.plan {
            let (sym, col) = match entry.status {
                PlanStatus::Completed => (entry.status.symbol(), t.success),
                PlanStatus::InProgress => (crate::ui::BUSY, t.accent_strong),
                PlanStatus::Failed => (entry.status.symbol(), t.danger),
                PlanStatus::Skipped | PlanStatus::Pending => (entry.status.symbol(), t.text_muted),
            };
            let text_col = match entry.status {
                PlanStatus::Completed | PlanStatus::Skipped => t.text_muted,
                PlanStatus::InProgress => t.text,
                PlanStatus::Failed => t.danger,
                PlanStatus::Pending => t.text_secondary,
            };
            lines.push(Line::from(vec![
                Span::styled(format!("  {sym} "), Style::default().fg(col)),
                Span::styled(
                    truncate_ellipsis(&entry.content, max_w.saturating_sub(4)),
                    Style::default().fg(text_col),
                ),
            ]));
        }
    }
    lines.push(Line::from(""));

    // Section 2: Live tool-call timeline with expandable args/output/diff
    lines.push(section_header(
        "◈",
        "Tools",
        Some(state.tools.len().to_string()),
        t.success,
        true,
        t,
    ));

    if state.tools.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No tool calls yet",
            Style::default().fg(t.text_muted),
        )));
    } else {
        for (idx, tc) in state.tools.iter().enumerate() {
            let selected = focused && idx == state.inspector_tool_index;
            let row_bg = if selected { t.surface_active } else { t.surface };
            let (sym, sc) = match tc.status {
                ToolCallStatus::Completed => ("✓", t.success),
                ToolCallStatus::Failed => ("×", t.danger),
                ToolCallStatus::InProgress => (crate::ui::BUSY, t.info),
                ToolCallStatus::Pending => ("○", t.text_muted),
            };
            let dur = tc.duration_label();
            let (cat_glyph, cat_color) = crate::ui::tool_style(tc.kind, t);
            let title_w = max_w.saturating_sub(dur.len() + 8);
            let title = truncate_ellipsis(&tc.title, title_w);
            let spacer = max_w.saturating_sub(6 + title.chars().count() + dur.len());

            lines.push(Line::from(vec![
                Span::styled(
                    if selected { "▌ " } else { "  " },
                    Style::default().fg(t.accent).bg(row_bg),
                ),
                Span::styled(format!("{sym} "), Style::default().fg(sc).bg(row_bg)),
                Span::styled(format!("{cat_glyph} "), Style::default().fg(cat_color).bg(row_bg)),
                Span::styled(
                    title,
                    Style::default()
                        .fg(cat_color)
                        .bg(row_bg)
                        .add_modifier(if tc.expanded {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(" ".repeat(spacer.max(1)), Style::default().bg(row_bg)),
                Span::styled(dur, Style::default().fg(t.text_muted).bg(row_bg)),
            ]));

            if tc.expanded {
                if let Some(diff) = &tc.diff_preview {
                    for dline in diff.lines().skip(2).take(4) {
                        let (fg, bg) = if dline.starts_with('+') {
                            (t.success, t.diff_add_bg)
                        } else if dline.starts_with('-') {
                            (t.danger, t.diff_del_bg)
                        } else {
                            (t.text_secondary, t.surface_code)
                        };
                        lines.push(Line::from(vec![
                            Span::raw("    "),
                            Span::styled(
                                truncate_ellipsis(dline, max_w.saturating_sub(4)),
                                Style::default().fg(fg).bg(bg),
                            ),
                        ]));
                    }
                } else if !tc.raw_output.is_empty() {
                    for oline in tc.raw_output.lines().take(2) {
                        lines.push(Line::from(vec![
                            Span::styled("    ", Style::default()),
                            Span::styled(
                                truncate_ellipsis(oline, max_w.saturating_sub(4)),
                                Style::default().fg(t.text_muted),
                            ),
                        ]));
                    }
                }
            }
        }
    }
    lines.push(Line::from(""));

    // Section 3: Subagents & background tasks
    lines.push(section_header(
        "◇",
        "Subagents",
        Some(state.subagents.len().to_string()),
        t.purple,
        true,
        t,
    ));
    if state.subagents.is_empty() {
        lines.push(Line::from(Span::styled(
            "  None running",
            Style::default().fg(t.text_muted),
        )));
    } else {
        for sa in &state.subagents {
            let sym = match sa.status {
                ToolCallStatus::InProgress => crate::ui::BUSY,
                ToolCallStatus::Completed => "✓",
                ToolCallStatus::Failed => "✕",
                ToolCallStatus::Pending => "○",
            };
            let right = &sa.elapsed_label;
            let left_max = max_w.saturating_sub(right.len() + 5);
            let label = truncate_ellipsis(&format!("{} · {}", sa.name, sa.role), left_max);
            let sp = max_w.saturating_sub(4 + label.chars().count() + right.len());
            lines.push(Line::from(vec![
                Span::styled(format!("  {sym} "), Style::default().fg(t.purple)),
                Span::styled(label, Style::default().fg(t.text)),
                Span::raw(" ".repeat(sp.max(1))),
                Span::styled(right.clone(), Style::default().fg(t.text_muted)),
            ]));
        }
    }
    lines.push(Line::from(""));

    // Section 4: Usage & Context meter
    let ratio = state.context_ratio();
    let pct = (ratio * 100.0).round() as u64;
    let bar_w = max_w.saturating_sub(2).min(26);
    let filled = ((bar_w as f64) * ratio).round() as usize;
    let empty = bar_w.saturating_sub(filled);
    let bar_alert = if pct >= 85 {
        Some(t.danger)
    } else if pct >= 65 {
        Some(t.warning)
    } else {
        None
    };

    let cost_str = state
        .cost_usd
        .map(|c| format!("last turn ${c:.2}"))
        .unwrap_or_default();
    let usage_gap = max_w.saturating_sub(7 + cost_str.len());
    let mut usage_hdr = section_header("◉", "Usage", None, t.accent, true, t);
    usage_hdr.spans.push(Span::raw(" ".repeat(usage_gap.max(1))));
    usage_hdr
        .spans
        .push(Span::styled(cost_str, Style::default().fg(t.text_secondary)));
    lines.push(usage_hdr);
    let mut ubar = vec![Span::raw("  ")];
    if let Some(c) = bar_alert {
        ubar.push(Span::styled("█".repeat(filled), Style::default().fg(c)));
        ubar.push(Span::styled("░".repeat(empty), Style::default().fg(t.bar_track)));
    } else {
        ubar.extend(t.gradient_bar(bar_w, filled));
    }
    lines.push(Line::from(ubar));
    lines.push(Line::from(vec![
        Span::styled(
            format!("  {pct}%"),
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                "  ·  {} / {}",
                fmt_tokens(state.used_tokens),
                fmt_tokens(state.context_window())
            ),
            Style::default().fg(t.text_muted),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("  In ", Style::default().fg(t.text_muted)),
        Span::styled(
            fmt_tokens(state.input_tokens),
            Style::default().fg(t.text_secondary),
        ),
        Span::styled("  ·  Out ", Style::default().fg(t.text_muted)),
        Span::styled(
            fmt_tokens(state.output_tokens),
            Style::default().fg(t.text_secondary),
        ),
    ]));
    let turns_label = if state.turn_count == 1 { "turn" } else { "turns" };
    let tools_label = if state.tools.len() == 1 { "tool" } else { "tools" };
    if state.cached_tokens > 0 {
        lines.push(Line::from(vec![
            Span::styled("  Cache ", Style::default().fg(t.text_muted)),
            Span::styled(
                fmt_tokens(state.cached_tokens),
                Style::default().fg(t.info),
            ),
            Span::styled(
                format!("  ·  {} {turns_label}", state.turn_count),
                Style::default().fg(t.text_muted),
            ),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            format!(
                "  {} {turns_label}  ·  {} {tools_label}",
                state.turn_count,
                state.tools.len()
            ),
            Style::default().fg(t.text_muted),
        )));
    }
    lines.push(Line::from(""));

    // Section 5: 5-hour & Weekly (7d) Limits (Antigravity, Claude Code & Codex)
    lines.push(section_header("◎", "Limits", Some("5h / 7d".to_string()), t.accent, true, t));
    lines.push(render_limit_row("agy   ", crate::backend::BackendKind::Agy, &state.limits.agy, t));
    lines.push(render_limit_row("claude", crate::backend::BackendKind::Claude, &state.limits.claude, t));
    lines.push(render_limit_row("codex ", crate::backend::BackendKind::Codex, &state.limits.codex, t));
    lines.push(Line::from(""));

    // Section 6: Mobile Remote Control (Orbit phone app)
    lines.push(section_header("◌", "Remote", None, t.info, true, t));
    if state.remote_peer {
        lines.push(Line::from(Span::styled(
            truncate_ellipsis(&format!("  Driving {}", state.peer_url), max_w),
            Style::default().fg(t.accent_strong),
        )));
    }
    if let Some(url) = &state.remote_url {
        let client_word = if state.remote_clients == 1 {
            "phone"
        } else {
            "phones"
        };
        lines.push(Line::from(vec![
            Span::styled("  ● ", Style::default().fg(t.success)),
            Span::styled(
                format!("Listening ({} {client_word})", state.remote_clients),
                Style::default().fg(t.text),
            ),
        ]));
        lines.push(Line::from(Span::styled(
            format!("  {}", truncate_ellipsis(url, max_w.saturating_sub(2))),
            Style::default().fg(t.accent_strong),
        )));
        let hints = match &state.remote_pair_code {
            Some(code) => [format!("  Pair? Code {code}"), "  Ctrl+Y to answer".to_owned()],
            None => ["  Ctrl+Y: QR and link".to_owned(), "  full control: own devices".to_owned()],
        };
        let colour = if state.remote_pair_code.is_some() { t.warning } else { t.text_muted };
        lines.extend(hints.map(|hint| Line::from(Span::styled(truncate_ellipsis(&hint, max_w), Style::default().fg(colour)))));
    } else {
        lines.push(Line::from(vec![
            Span::styled("  ○ ", Style::default().fg(t.text_muted)),
            Span::styled("Off  ·  Ctrl+Y", Style::default().fg(t.text_muted)),
        ]));
    }

    frame.render_widget(Paragraph::new(lines).style(Style::default().bg(t.surface)), inner);
    if icon_w > 0 {
        crate::icon::draw(frame, Rect::new(inner.right() - icon.width, inner.y, icon.width, icon.height), state.backend, t.surface);
    }
}

fn render_limit_row(
    label: &str,
    backend: crate::backend::BackendKind,
    stats: &crate::usage::AgentLimits,
    t: &crate::theme::Theme,
) -> Line<'static> {
    let ((p5_opt, e5), (p7_opt, e7)) = crate::usage::effective_windows(backend, stats);
    let short = crate::usage::display_5h_window(stats, (p5_opt, e5), p7_opt);
    let (p5_opt, e5) = (short.pct, short.exact);
    let bar5_w = 6usize;
    let bar7_w = 5usize;
    let alert = |p: Option<f64>| match p {
        Some(v) if v >= 0.90 => Some(t.danger),
        Some(v) if v >= 0.70 => Some(t.warning),
        _ => None,
    };
    let bar = |w: usize, p: Option<f64>| -> Vec<Span<'static>> {
        let f = p.map(|v| ((w as f64) * v.clamp(0.0, 1.0)).round() as usize).unwrap_or(0);
        if let Some(c) = alert(p) {
            vec![
                Span::styled("█".repeat(f), Style::default().fg(c)),
                Span::styled("░".repeat(w - f), Style::default().fg(t.bar_track)),
            ]
        } else if p.is_some() {
            t.gradient_bar(w, f)
        } else {
            vec![Span::styled("░".repeat(w), Style::default().fg(t.bar_track))]
        }
    };
    let fmt_pct = |p: Option<f64>, exact: bool| match p {
        Some(v) => {
            let n = (v * 100.0).round().clamp(0.0, 100.0) as u64;
            if exact { format!("{n:>3}%") } else { format!("~{n:>2}%") }
        }
        None => " N/A".to_string(),
    };

    let mut spans = vec![Span::styled(format!("  {label} "), Style::default().fg(t.text_secondary))];
    spans.extend(bar(bar5_w, p5_opt));
    let p5_text = if short.unlimited { "none".to_string() } else { fmt_pct(p5_opt, e5) };
    spans.push(Span::styled(format!("{p5_text} "), Style::default().fg(t.text)));
    spans.extend(bar(bar7_w, p7_opt));
    spans.push(Span::styled(fmt_pct(p7_opt, e7), Style::default().fg(t.text_muted)));
    Line::from(spans)
}

fn fmt_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}
