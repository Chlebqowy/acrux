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
    let is_workspace = kind == crate::state::PickerKind::Workspace;
    let opts = crate::keys::picker_options(state);
    let max_modal_w = if is_workspace { 76 } else { 68 };
    let w = area.width.saturating_sub(8).clamp(48, max_modal_w);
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

    // Filter / path input (tail-scrolled so the end being typed stays visible)
    let mut input_spans = vec![Span::styled(
        "› ",
        Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
    )];
    if state.picker_query.is_empty() {
        let placeholder = if is_workspace {
            "Type a path or filter workspaces…"
        } else {
            "Type to filter…"
        };
        input_spans.push(Span::styled(
            truncate_ellipsis(placeholder, max_w.saturating_sub(2)),
            Style::default().fg(t.text_muted),
        ));
    } else {
        let avail = max_w.saturating_sub(3).max(1);
        let chars: Vec<char> = state.picker_query.chars().collect();
        let shown = if chars.len() > avail {
            let keep = avail.saturating_sub(1);
            let tail: String = chars[chars.len() - keep..].iter().collect();
            format!("…{tail}")
        } else {
            state.picker_query.clone()
        };
        input_spans.push(Span::styled(
            shown,
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        ));
        input_spans.push(Span::styled("▍", Style::default().fg(t.accent)));
    }
    lines.push(Line::from(input_spans));
    lines.push(Line::from(Span::styled(
        "─".repeat(max_w),
        Style::default().fg(t.border),
    )));

    let list_cap = inner.height.saturating_sub(5).max(1) as usize;
    if opts.is_empty() {
        let (msg, col) = if is_workspace
            && let Some(missing) = crate::workspace::missing_local_path(state)
        {
            (format!("Folder not found: {missing}"), t.warning)
        } else {
            (format!("No matches for '{}'", state.picker_query), t.text_muted)
        };
        lines.push(Line::from(Span::styled(
            truncate_ellipsis(&msg, max_w),
            Style::default().fg(col),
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
    let footer = if is_workspace {
        "↑/↓ select · Tab complete · Ctrl+V paste · Enter open · Esc close"
    } else {
        "↑/↓ navigate  ·  Enter select  ·  Esc close"
    };
    lines.push(Line::from(Span::styled(
        truncate_ellipsis(footer, max_w),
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

pub fn render_keybinds_modal(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    overrides: &std::collections::BTreeMap<String, String>,
) {
    let themed = crate::theme::of(state);
    let t = &themed;
    let w = area.width.saturating_sub(6).clamp(60, 82);
    let h = area.height.saturating_sub(4).clamp(16, 34);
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
    // Grouped in Acrux's section order (Mode switching, Globals, Composer, Conversation,
    // Sidebar, Inspector, Settings, Prompt editing) for the panes Meissa has.
    let groups: &[(&str, &[(&str, &str)])] = &[
        (
            "Mode switching",
            &[
                ("Composer mode (/composer-mode)", "Ctrl+L · Ctrl+Shift+Space"),
                ("Conversation mode (/conversation-mode)", "Ctrl+Shift+M"),
                ("Sidebar mode (/sidebar-mode)", "Ctrl+B"),
                ("Inspector mode (/inspector-mode)", "Ctrl+I"),
                ("Settings mode (/settings)", "Ctrl+,"),
                ("Workspace picker (/workspace)", "Ctrl+Shift+O · Ctrl+D"),
            ],
        ),
        (
            "Globals",
            &[
                ("Keybindings sheet (/keys)", "F1"),
                ("Expand or collapse current item (/fold)", "Ctrl+."),
                ("Command palette", "Ctrl+Shift+P · Ctrl+P"),
                ("Show or hide sidebar (/sidebar)", "Ctrl+Shift+B"),
                ("Show or hide inspector (/inspector)", "Ctrl+Shift+I"),
                ("Next / previous theme (/theme)", "Ctrl+T · Ctrl+Shift+T"),
                ("Cycle pane focus", "Tab / Shift+Tab"),
                ("Quit Meissa (/exit)", "Ctrl+Q"),
            ],
        ),
        (
            "Composer mode",
            &[
                ("Send or queue / Newline", "Enter / Shift+Enter"),
                ("Resend unseen messages", "Alt+Enter / Ctrl+Enter"),
                ("Stop turn, or leave to Conversation", "Esc"),
                ("Halt active turn (/halt)", "Alt+X"),
                ("Choose agent (/backend)", "Ctrl+G"),
                ("Antigravity / Claude / Codex / Local / Kimi", "Alt+1 2 3 4 9"),
                ("Check for agents again", "Shift+F5"),
                ("Model / Mode / Reasoning effort", "Ctrl+M · Ctrl+O · Ctrl+E"),
                ("New session (/new) · Resume (/resume)", "Ctrl+N · Ctrl+S"),
                ("Agent Setup & Auth (/setup)", "Ctrl+U"),
                ("Pause or resume work (/pause)", "Alt+Z"),
                ("Rollover macro (/rollover)", "Ctrl+H"),
                ("Links: share, pair, peers, RC (/remote)", "Ctrl+Shift+L · Ctrl+Y"),
                ("Copy phone link URL", "Ctrl+Shift+R"),
                ("Cloud save / sync / status / init / next", "Alt+S · Ctrl+Shift+G · Alt+T I L"),
            ],
        ),
        (
            "Conversation mode",
            &[
                ("Scroll up / down", "↑ ↓ · k j · PageUp/Dn"),
                ("Jump to top / latest", "g / Home · G / End · Alt+PgUp/Dn"),
                ("Previous / next tool", "[ / ] · Alt+K / Alt+J"),
                ("Toggle selected tool", "o / Enter / Space · Alt+O"),
                ("Show or hide latest thinking (/thought)", "t · Ctrl+R"),
                ("Copy latest reply", "c / Shift+C"),
                ("Allow once / Always allow / Deny", "y / a / n · Alt+Y / A / N · Ctrl+K"),
                ("Back to Composer mode", "i / Esc"),
            ],
        ),
        (
            "Sidebar mode",
            &[
                ("Jump to section (Workspaces…Commands)", "1 … 6"),
                ("Previous / next section", "← → · h l · Tab / Shift+Tab"),
                ("Choose row / activate", "↑ ↓ · k j · Enter"),
                ("New session / Sync / Cloud save", "n · s · c"),
                ("Back to Composer mode", "i / Esc"),
            ],
        ),
        (
            "Inspector mode",
            &[
                ("Choose tool", "↑ ↓ · k j"),
                ("Toggle tool details", "Enter / Space"),
                ("Refresh usage limits", "r"),
                ("Back to Composer mode", "i / Esc"),
            ],
        ),
        (
            "Settings mode",
            &[
                ("Switch / jump to Settings tab", "Tab / Shift+Tab · 1 … 6"),
                ("Select row / adjust value", "↑ ↓ · k j · ← → · h l"),
                ("Edit text value / activate / close", "Enter / Space · Esc"),
            ],
        ),
        (
            "Prompt editing",
            &[
                ("Copy / cut / paste", "Ctrl+C / X / V"),
                ("Undo / redo", "Ctrl+Z / Ctrl+Shift+Z"),
                ("Jump word left / right", "Ctrl+← / Ctrl+→"),
                ("Delete word back / forward", "Ctrl+Bksp / Ctrl+Del"),
                ("Start / end of line (or prompt)", "Home/End · Ctrl+Home/End"),
                ("Recall sent prompts", "↑ / ↓ (at edge)"),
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
            let shown = crate::shortcuts::display_key(keys, overrides);
            let left = truncate_ellipsis(action, max_w.saturating_sub(shown.chars().count() + 4));
            let gap = max_w.saturating_sub(2 + left.chars().count() + shown.chars().count());
            body.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(left, Style::default().fg(t.text)),
                Span::raw(" ".repeat(gap.max(1))),
                Span::styled(
                    shown,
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
