use crate::state::{truncate_ellipsis, AppState};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;


pub fn render_command_palette(frame: &mut Frame, area: Rect, state: &AppState) {
    let themed = crate::theme::of(state);
    let t = &themed;
    let items = state.palette_items();
    let w = area.width.saturating_sub(8).clamp(48, 68);
    let visible_rows = items.len().clamp(1, 10) as u16;
    let h = (visible_rows + 9).min(area.height.saturating_sub(4));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 3;
    let modal = Rect {
        x,
        y,
        width: w,
        height: h,
    };

    frame.render_widget(Clear, modal);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(t.surface_raised).fg(t.text));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let max_w = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();

    // Header + scroll counter
    let counter = if items.is_empty() {
        "0".to_string()
    } else {
        format!("{}/{}", state.palette_idx.min(items.len() - 1) + 1, items.len())
    };
    let title = "Command palette";
    let title_gap = max_w.saturating_sub(title.len() + counter.len());
    lines.push(Line::from(vec![
        Span::styled(
            title,
            Style::default()
                .fg(t.text)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(title_gap.max(1))),
        Span::styled(counter, Style::default().fg(t.text_muted)),
    ]));

    // Filter line
    let query_display = if state.palette_query.is_empty() {
        Span::styled("Type to filter commands…", Style::default().fg(t.text_muted))
    } else {
        Span::styled(
            state.palette_query.clone(),
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        )
    };
    lines.push(Line::from(vec![
        Span::styled("› ", Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
        query_display,
    ]));
    lines.push(Line::from(Span::styled(
        "─".repeat(max_w),
        Style::default().fg(t.border),
    )));

    let max_items = inner.height.saturating_sub(5).max(1) as usize;
    if items.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("No matches for '{}'", state.palette_query),
            Style::default().fg(t.text_muted),
        )));
    } else {
        let sel = state.palette_idx.min(items.len().saturating_sub(1));
        let start = if sel >= max_items {
            (sel + 1 - max_items).min(items.len().saturating_sub(max_items))
        } else {
            0
        };
        for (offset, item) in items.iter().skip(start).take(max_items).enumerate() {
            let abs_i = start + offset;
            let selected = abs_i == sel;
            let bg = if selected {
                t.surface_active
            } else {
                t.surface_raised
            };
            let left = truncate_ellipsis(&item.label, max_w.saturating_sub(item.shortcut.len() + 4));
            let gap = max_w.saturating_sub(2 + left.chars().count() + item.shortcut.len());
            lines.push(Line::from(vec![
                Span::styled(
                    if selected { "▌ " } else { "  " },
                    Style::default().fg(t.accent).bg(bg),
                ),
                Span::styled(
                    left,
                    Style::default()
                        .fg(t.text)
                        .bg(bg)
                        .add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(" ".repeat(gap.max(1)), Style::default().bg(bg)),
                Span::styled(
                    item.shortcut.clone(),
                    Style::default().fg(t.text_muted).bg(bg),
                ),
            ]));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "↑/↓ scroll  ·  Enter run  ·  Esc close",
        Style::default().fg(t.text_muted),
    )));

    frame.render_widget(Paragraph::new(lines), inner);
}

pub fn render_picker_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    let Some(kind) = state.active_picker else {
        return;
    };
    let themed = crate::theme::of(state);
    let t = &themed;
    let opts = state.picker_options();
    let w = area.width.saturating_sub(8).clamp(48, 68);
    let visible_rows = opts.len().clamp(1, 10) as u16;
    let h = (visible_rows + 9).min(area.height.saturating_sub(4));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 3;
    let modal = Rect {
        x,
        y,
        width: w,
        height: h,
    };

    frame.render_widget(Clear, modal);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(t.surface_raised).fg(t.text));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let max_w = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();

    // Title + counter
    let counter = if opts.is_empty() {
        "0".to_string()
    } else {
        format!("{}/{}", state.picker_idx.min(opts.len() - 1) + 1, opts.len())
    };
    let title = kind.title();
    let title_gap = max_w.saturating_sub(title.len() + counter.len());
    lines.push(Line::from(vec![
        Span::styled(
            title.to_string(),
            Style::default()
                .fg(t.text)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(title_gap.max(1))),
        Span::styled(counter, Style::default().fg(t.text_muted)),
    ]));

    // Filter input
    let q_span = if state.picker_query.is_empty() {
        Span::styled("Type to filter…", Style::default().fg(t.text_muted))
    } else {
        Span::styled(
            state.picker_query.clone(),
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        )
    };
    lines.push(Line::from(vec![
        Span::styled("› ", Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
        q_span,
    ]));
    lines.push(Line::from(Span::styled(
        "─".repeat(max_w),
        Style::default().fg(t.border),
    )));

    let list_cap = inner.height.saturating_sub(5).max(1) as usize;
    if opts.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("No matches for '{}'", state.picker_query),
            Style::default().fg(t.text_muted),
        )));
    } else {
        let sel = state.picker_idx.min(opts.len().saturating_sub(1));
        let start = if sel >= list_cap {
            (sel + 1 - list_cap).min(opts.len().saturating_sub(list_cap))
        } else {
            0
        };
        for (offset, opt) in opts.iter().skip(start).take(list_cap).enumerate() {
            let abs_i = start + offset;
            let selected = abs_i == sel;
            let bg = if selected {
                t.surface_active
            } else {
                t.surface_raised
            };
            let marker = if selected { "▌ " } else { "  " };
            let badge = if opt.active { "● " } else { "  " };
            let badge_col = if opt.active { t.success } else { t.text_muted };
            let max_label = if kind == crate::state::PickerKind::Session {
                32
            } else {
                20
            };
            let label = truncate_ellipsis(&opt.label, max_label);
            let label_w = label.chars().count();
            let desc_max = max_w.saturating_sub(6 + label_w);
            let desc = truncate_ellipsis(&opt.description, desc_max);
            let gap = max_w.saturating_sub(4 + label.chars().count() + 2 + desc.chars().count());
            lines.push(Line::from(vec![
                Span::styled(marker, Style::default().fg(t.accent).bg(bg)),
                Span::styled(badge, Style::default().fg(badge_col).bg(bg)),
                Span::styled(
                    label,
                    Style::default()
                        .fg(t.text)
                        .bg(bg)
                        .add_modifier(if selected || opt.active {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled("  ", Style::default().bg(bg)),
                Span::styled(desc, Style::default().fg(t.text_muted).bg(bg)),
                Span::styled(" ".repeat(gap), Style::default().bg(bg)),
            ]));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "↑/↓ navigate  ·  Enter select  ·  Esc close",
        Style::default().fg(t.text_muted),
    )));

    frame.render_widget(Paragraph::new(lines), inner);
}

pub fn render_setup_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    use acrux::orbit::agents::AgentAvailability;
    let themed = crate::theme::of(state);
    let t = &themed;
    let statuses = &state.agent_registry.statuses;
    let w = area.width.saturating_sub(6).clamp(56, 78);
    let h = (statuses.len() as u16 * 2 + 10).min(area.height.saturating_sub(4));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 3;
    let modal = Rect {
        x,
        y,
        width: w,
        height: h,
    };

    frame.render_widget(Clear, modal);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(t.surface_raised).fg(t.text));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let max_w = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(
            "Agent Setup & Auth Manager",
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "  ·  optional engines (use any 1+)",
            Style::default().fg(t.text_muted),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        "─".repeat(max_w),
        Style::default().fg(t.border),
    )));
    lines.push(Line::from(""));

    let sel = state.setup_idx.min(statuses.len().saturating_sub(1));
    for (i, st) in statuses.iter().enumerate() {
        let selected = i == sel;
        let bg = if selected {
            t.surface_active
        } else {
            t.surface_raised
        };
        let marker = if selected { "▌ " } else { "  " };
        let status_col = match st.availability {
            AgentAvailability::Ready => t.success,
            AgentAvailability::NeedsAuth => t.warning,
            AgentAvailability::NotInstalled => t.text_muted,
        };
        let badge = format!("{} {}", st.availability.symbol(), st.availability.label());
        let name = format!("{:<13}", st.kind.label());
        let gap = max_w.saturating_sub(2 + name.len() + badge.chars().count() + 1);
        lines.push(Line::from(vec![
            Span::styled(marker, Style::default().fg(t.accent).bg(bg)),
            Span::styled(
                name,
                Style::default()
                    .fg(t.text)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                badge,
                Style::default()
                    .fg(status_col)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ".repeat(gap), Style::default().bg(bg)),
        ]));
        let sub_text = match st.availability {
            AgentAvailability::NotInstalled => format!("Install: {}", st.install_hint),
            AgentAvailability::NeedsAuth => format!("Auth: {}", st.auth_hint),
            AgentAvailability::Ready => st.detail.clone(),
        };
        lines.push(Line::from(vec![
            Span::styled("    ", Style::default().bg(t.surface_raised)),
            Span::styled(
                truncate_ellipsis(&sub_text, max_w.saturating_sub(4)),
                Style::default().fg(t.text_muted),
            ),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(
            " a ",
            Style::default()
                .fg(t.text_on_accent)
                .bg(t.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" Auth/Login   ", Style::default().fg(t.text_secondary)),
        Span::styled(
            " i ",
            Style::default()
                .fg(t.text)
                .bg(t.surface)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" Install   ", Style::default().fg(t.text_secondary)),
        Span::styled(
            " Enter ",
            Style::default()
                .fg(t.text)
                .bg(t.surface)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" Use   ", Style::default().fg(t.text_secondary)),
        Span::styled("r Refresh · Esc Close", Style::default().fg(t.text_muted)),
    ]));

    frame.render_widget(Paragraph::new(lines), inner);
}

pub fn render_keybinds_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    let themed = crate::theme::of(state);
    let t = &themed;
    let w = area.width.saturating_sub(6).clamp(56, 76);
    let h = area.height.saturating_sub(4).clamp(16, 32);
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let modal = Rect {
        x,
        y,
        width: w,
        height: h,
    };

    frame.render_widget(Clear, modal);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(t.surface_raised).fg(t.text));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let max_w = inner.width as usize;
    let groups: &[(&str, &[(&str, &str)])] = &[
        (
            "Navigation & Layout",
            &[
                ("Command palette", "Ctrl+P"),
                ("All keybindings cheatsheet", "F1 / /keys"),
                ("Toggle left sidebar", "Ctrl+B"),
                ("Toggle right inspector", "Ctrl+I"),
                ("Cycle theme", "Ctrl+T"),
                ("Cycle pane focus (Composer/Stream/Insp/Sidebar)", "Tab"),
                ("Cycle sidebar sections (Workspaces/Sessions/…)", "← / → (in sidebar)"),
                ("Navigate items in sidebar / inspector", "↑ / ↓ (j / k) · Enter"),
                ("Scroll stream / modals", "PageUp/Dn · Wheel"),
                ("Stream: newest / top", "G · End / g · Home"),
            ],
        ),
        (
            "Pickers & Setup",
            &[
                ("Switch workspace picker (or /cd <path>)", "Ctrl+D / /workspace"),
                ("Visual Settings & Defaults editor", "Ctrl+, / /settings"),
                ("Select agent engine (agy/claude/codex/local)", "Ctrl+G"),
                ("Select model", "Ctrl+M"),
                ("Select mode", "Ctrl+O"),
                ("Select reasoning effort", "Ctrl+E"),
                ("Resume conversation picker", "Ctrl+S / /resume"),
                ("Agent Setup & Auth Manager", "Ctrl+U / /setup"),
            ],
        ),
        (
            "Agent Control & Macros",
            &[
                ("Halt active agent turn", "Alt+X / /halt"),
                ("Cancel active turn / close modal", "Esc"),
                ("Rollover macro (handoff → new → pickup)", "Ctrl+H / /rollover"),
                ("Pause & save all work / Resume checkpoint", "Alt+Z / /pause"),
                ("Expand / collapse latest thinking trace", "Ctrl+R"),
                ("Quit Meissa", "Ctrl+Q / /exit"),
            ],
        ),
        (
            "Permissions & Mobile Remote",
            &[
                ("Allow tool once / quick allow", "y / Ctrl+K"),
                ("Always allow tool", "a"),
                ("Deny tool call", "n"),
                ("Links: share, pair, peers, Remote Control", "Ctrl+Y"),
                ("Share this session / stop", "/remote"),
                ("Connect to a device (pairing link or URL)", "/connect"),
                ("Back to this computer's agent", "/reconnect"),
            ],
        ),
        (
            "Windows Prompt Editing",
            &[
                ("Send prompt / Newline", "Enter / Shift+Enter"),
                ("Send unseen messages immediately", "Alt+Enter / Ctrl+Enter"),
                ("Copy prompt (or latest agent output)", "Ctrl+C"),
                ("Cut prompt to clipboard", "Ctrl+X"),
                ("Paste from clipboard", "Ctrl+V"),
                ("Undo / Redo prompt edit", "Ctrl+Z / Ctrl+Shift+Z"),
                ("Jump word left / right", "Ctrl+← / Ctrl+→"),
                ("Delete word back / forward", "Ctrl+Bksp / Ctrl+Del"),
                ("Start / end of line (or prompt)", "Home/End · Ctrl+Home/End"),
                ("Recall previous / next sent prompt", "↑ / ↓ (at edge)"),
            ],
        ),
    ];

    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(
            "Meissa Keybindings",
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "  ·  ↑/↓ scroll  ·  Esc close",
            Style::default().fg(t.text_muted),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        "─".repeat(max_w),
        Style::default().fg(t.border),
    )));

    let mut body: Vec<Line<'static>> = Vec::new();
    for (cat, rows) in groups {
        body.push(Line::from(""));
        body.push(Line::from(Span::styled(
            (*cat).to_string(),
            Style::default()
                .fg(t.accent_strong)
                .add_modifier(Modifier::BOLD),
        )));
        for (action, keys) in *rows {
            let left = truncate_ellipsis(action, max_w.saturating_sub(keys.len() + 4));
            let gap = max_w.saturating_sub(2 + left.chars().count() + keys.len());
            body.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(left, Style::default().fg(t.text)),
                Span::raw(" ".repeat(gap.max(1))),
                Span::styled(
                    (*keys).to_string(),
                    Style::default()
                        .fg(t.text_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        }
    }

    let body_h = inner.height.saturating_sub(2) as usize;
    let max_scroll = body.len().saturating_sub(body_h) as u16;
    let scroll = state.keybinds_scroll.min(max_scroll) as usize;
    lines.extend(body.into_iter().skip(scroll).take(body_h));

    frame.render_widget(Paragraph::new(lines), inner);
}

pub fn render_settings_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    use crate::backend::BackendKind;
    let themed = crate::theme::of(state);
    let t = &themed;
    let cfg = &state.config;
    let cur_model = state.current_model.clone();
    let per_model_effort = cfg
        .model_efforts
        .get(&cur_model)
        .cloned()
        .unwrap_or_else(|| "Inherit".to_string());

    let rows: Vec<(String, String, &'static str)> = vec![
        ("Theme".to_string(), cfg.theme_mode.label().to_string(), "←/→ toggle"),
        ("Default engine".to_string(), cfg.backend.label().to_string(), "←/→ cycle"),
        (
            "Default model (Antigravity)".to_string(),
            cfg.default_model_for(BackendKind::Agy)
                .unwrap_or_else(|| crate::backend::AGY_DEFAULT_MODEL.to_string()),
            "←/→ · Enter edit",
        ),
        (
            "Default model (Claude Code)".to_string(),
            cfg.default_model_for(BackendKind::Claude)
                .unwrap_or_else(|| crate::backend::CLAUDE_DEFAULT_MODEL.to_string()),
            "←/→ · Enter edit",
        ),
        (
            "Default model (Codex)".to_string(),
            cfg.default_model_for(BackendKind::Codex)
                .unwrap_or_else(|| crate::backend::CODEX_DEFAULT_MODEL.to_string()),
            "←/→ · Enter edit",
        ),
        (
            "Default model (Local LLM)".to_string(),
            cfg.default_model_for(BackendKind::Local)
                .unwrap_or_else(|| "gemma4:12b".to_string()),
            "←/→ · Enter edit",
        ),
        (
            "Default effort (global)".to_string(),
            if cfg.effort.is_empty() {
                "Medium".to_string()
            } else {
                cfg.effort.clone()
            },
            "←/→ cycle",
        ),
        (
            format!("Effort for `{}`", truncate_ellipsis(&cur_model, 16)),
            per_model_effort,
            "←/→ cycle",
        ),
        (
            "Antigravity 5h cap".to_string(),
            format!("{}M", cfg.agy_5h_cap / 1_000_000),
            "←/→ ±5M · Enter",
        ),
        (
            "Antigravity 7d cap".to_string(),
            format!("{}M", cfg.agy_7d_cap / 1_000_000),
            "←/→ ±25M · Enter",
        ),
        (
            "Claude 5h cap".to_string(),
            format!("{:.1}M", cfg.claude_5h_cap as f64 / 1_000_000.0),
            "←/→ ±2M · Enter",
        ),
        (
            "Claude 7d cap".to_string(),
            format!("{}M", cfg.claude_7d_cap / 1_000_000),
            "←/→ ±25M · Enter",
        ),
        (
            "Ollama address".to_string(),
            cfg.ollama_url.clone(),
            "Enter edit",
        ),
        (
            "Show left sidebar".to_string(),
            if cfg.show_sidebar { "On" } else { "Off" }.to_string(),
            "←/→ toggle",
        ),
        (
            "Show right inspector".to_string(),
            if cfg.show_inspector { "On" } else { "Off" }.to_string(),
            "←/→ toggle",
        ),
    ];

    let total = rows.len();
    let w = area.width.saturating_sub(6).clamp(62, 82);
    let max_vis = 12usize.min(total);
    let h = (max_vis as u16 + 8).min(area.height.saturating_sub(4));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let modal = Rect {
        x,
        y,
        width: w,
        height: h,
    };

    frame.render_widget(Clear, modal);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(t.surface_raised).fg(t.text));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let max_w = inner.width as usize;
    let sel = state.settings_idx.min(total.saturating_sub(1));
    let counter = format!("{}/{total}", sel + 1);
    let title = "Settings & Defaults";
    let hdr_gap = max_w.saturating_sub(title.len() + counter.len());

    let mut lines: Vec<Line<'static>> = vec![
        Line::from(vec![
            Span::styled(
                title,
                Style::default().fg(t.text).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" ".repeat(hdr_gap.max(1))),
            Span::styled(counter, Style::default().fg(t.text_muted)),
        ]),
        Line::from(Span::styled(
            "─".repeat(max_w),
            Style::default().fg(t.border),
        )),
    ];

    let list_cap = inner.height.saturating_sub(4).max(1) as usize;
    let start = if sel >= list_cap {
        (sel + 1 - list_cap).min(total.saturating_sub(list_cap))
    } else {
        0
    };

    for (offset, (label, val, hint)) in rows.iter().skip(start).take(list_cap).enumerate() {
        let abs_i = start + offset;
        let selected = abs_i == sel;
        let bg = if selected {
            t.surface_active
        } else {
            t.surface_raised
        };
        let marker = if selected { "▌ " } else { "  " };
        let val_shown = if selected && state.settings_editing {
            format!("{}▍", state.settings_edit_buf)
        } else {
            val.clone()
        };
        let left_w = 32usize.min(max_w.saturating_sub(24));
        let left = truncate_ellipsis(label, left_w);
        let right_hint = if selected {
            format!("  {hint}")
        } else {
            String::new()
        };
        let val_col = if selected && state.settings_editing {
            t.warning
        } else {
            t.accent_strong
        };
        let used = 2 + left.chars().count() + 2 + val_shown.chars().count() + right_hint.chars().count();
        let pad = max_w.saturating_sub(used);

        lines.push(Line::from(vec![
            Span::styled(marker, Style::default().fg(t.accent).bg(bg)),
            Span::styled(
                format!("{:<width$}", left, width = left_w),
                Style::default()
                    .fg(t.text)
                    .bg(bg)
                    .add_modifier(if selected {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled("  ", Style::default().bg(bg)),
            Span::styled(
                val_shown,
                Style::default()
                    .fg(val_col)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(right_hint, Style::default().fg(t.text_muted).bg(bg)),
            Span::styled(" ".repeat(pad), Style::default().bg(bg)),
        ]));
    }

    lines.push(Line::from(""));
    let footer = if state.settings_editing {
        "Type value  ·  Enter save  ·  Esc cancel edit"
    } else {
        "↑/↓ select  ·  ←/→ adjust  ·  Enter edit value  ·  Esc close (auto-saves to config.toml)"
    };
    lines.push(Line::from(Span::styled(
        truncate_ellipsis(footer, max_w),
        Style::default().fg(t.text_muted),
    )));

    frame.render_widget(Paragraph::new(lines), inner);
}
