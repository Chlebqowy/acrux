pub mod composer;
pub mod inspector;
pub mod links;
pub mod overlays;
pub mod settings;
pub mod sidebar;
pub mod statusbar;
pub mod stream;
pub mod turn;

use crate::state::AppState;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::widgets::Block;
use ratatui::Frame;

/// Width of the conversation column (Orbit Deck's was ~78; Meissa reads wider).
pub const COLUMN: u16 = 112;

/// Static "working" glyph: Meissa animates only the breathing composer hairline.
pub const BUSY: &str = "◌";

/// Top-level 3-region spacious shell:
/// [Left Sidebar (optional)] │ [Center Stream + Composer] │ [Right Inspector (optional)]
/// [1-line quiet Status Footer]
pub fn render(frame: &mut Frame, state: &AppState, links: &crate::links::Links, settings: &crate::settings::SettingsSheet) {
    render_inner(frame, state, settings);
    if links.open {
        links::render(frame, frame.area(), state, links);
    }
    apply_bg_gradients(frame, &crate::theme::of(state));
    if state.link_hue_current.abs() >= 0.25 {
        apply_link_hue_shift(frame, state.link_hue_current);
    }
}

/// Shift rendered RGB cell hues smoothly while in a linked mode (PC↔Phone / PC↔PC),
/// keeping lightness and readability intact across every pane.
fn apply_link_hue_shift(frame: &mut Frame, deg: f32) {
    use crate::theme::{rgb_color, shift_hue};
    use ratatui::style::Color;
    let area = frame.area();
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            if let Color::Rgb(r, g, b) = cell.bg {
                cell.bg = rgb_color(shift_hue((r, g, b), deg));
            }
            if let Color::Rgb(r, g, b) = cell.fg {
                // Shift chromatic accents while leaving near-neutral body text clean
                let chroma = r.max(g).max(b).saturating_sub(r.min(g).min(b));
                if chroma >= 28 {
                    cell.fg = rgb_color(shift_hue((r, g, b), deg));
                }
            }
        }
    }
}

/// Turn solid tinted background runs (selected rows, diffs, banners, accent chips) into
/// subtle horizontal gradients between two close hues. No-op for the flat Chezmoi theme.
fn apply_bg_gradients(frame: &mut Frame, t: &crate::theme::Theme) {
    use crate::theme::{blend, rgb_color, Theme};
    let area = frame.area();
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        let mut x = area.left();
        while x < area.right() {
            let bg = buf[(x, y)].bg;
            let Some(end) = t.end_for(bg) else {
                x += 1;
                continue;
            };
            let mut x2 = x;
            while x2 < area.right() && buf[(x2, y)].bg == bg {
                x2 += 1;
            }
            let n = (x2 - x) as usize;
            if n >= 3 {
                let a = Theme::color_to_rgb(bg, (0, 0, 0));
                let b = Theme::color_to_rgb(end, a);
                for i in 0..n {
                    let tt = i as f32 / (n - 1) as f32;
                    buf[(x + i as u16, y)].bg = rgb_color(blend(a, b, tt));
                }
            }
            x = x2;
        }
    }
}

fn render_inner(frame: &mut Frame, state: &AppState, settings: &crate::settings::SettingsSheet) {
    let canvas = crate::theme::of(state);
    let area = frame.area();

    // Base canvas fill
    frame.render_widget(
        Block::default().style(Style::default().bg(canvas.bg).fg(canvas.text)),
        area,
    );

    if area.width < 30 || area.height < 8 {
        return;
    }

    let overlay_open = state.show_palette
        || state.active_picker.is_some()
        || state.show_setup
        || state.show_keybinds
        || state.show_settings;
    let active_mode = crate::mode::Mode::of(state);
    let show_guide = !overlay_open && active_mode.show_guide(settings.prefs.show_mode_tips) && area.height >= 10;

    // Main workspace + optional 1-line mode guide + 1-line status bar.
    let (main_area, guide_area, status_area) = if show_guide {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(6), Constraint::Length(1), Constraint::Length(1)])
            .split(area);
        (chunks[0], Some(chunks[1]), chunks[2])
    } else {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(6), Constraint::Length(1)])
            .split(area);
        (chunks[0], None, chunks[1])
    };

    // Responsive breakpoints so narrow terminals never clip or squash the center stream
    let show_left = state.show_sidebar && area.width >= 92;
    let show_right = state.show_inspector && area.width >= 122;

    let mut constraints = Vec::new();
    if show_left {
        constraints.push(Constraint::Length(26));
    }
    constraints.push(Constraint::Min(44));
    if show_right {
        constraints.push(Constraint::Length(34));
    }

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(constraints)
        .split(main_area);

    let mut col_idx = 0;
    if show_left {
        sidebar::render(frame, cols[col_idx], state);
        col_idx += 1;
    }
    let center_area = cols[col_idx];
    col_idx += 1;
    if show_right {
        inspector::render(frame, cols[col_idx], state);
    }

    render_center(frame, center_area, state, settings);

    if let Some(ga) = guide_area {
        render_mode_guide(frame, ga, state, active_mode);
    }

    // Quiet 1-line status bar
    statusbar::render(frame, status_area, state);

    // Floating slash-command autocomplete popup (anchored above composer)
    let matches = state.matching_slash_commands();
    if !matches.is_empty()
        && !state.show_palette
        && state.active_picker.is_none()
        && !state.show_setup
        && !state.show_keybinds
        && !state.show_settings
    {
        composer::render_autocomplete(frame, center_area, state, &matches);
    }

    // Command palette modal (Ctrl+P)
    if state.show_palette {
        overlays::render_command_palette(frame, area, state);
    }

    // Picker menu modal (Ctrl+M model, Ctrl+O mode, Ctrl+E effort, Ctrl+G engine, Ctrl+S session, Ctrl+D workspace)
    if state.active_picker.is_some() {
        overlays::render_picker_modal(frame, area, state);
    }

    // Agent Setup & Auth Manager modal (Ctrl+U / /setup)
    if state.show_setup {
        overlays::render_setup_modal(frame, area, state);
    }

    // Keybindings cheatsheet modal (F1 / /keys / /help)
    if state.show_keybinds {
        overlays::render_keybinds_modal(frame, area, state, &settings.prefs.shortcuts);
    }

    // Visual Settings & Defaults modal (Ctrl+, / /settings / /config)
    if state.show_settings {
        settings::render(frame, area, state, settings);
    }
}

fn render_mode_guide(frame: &mut Frame, area: Rect, state: &AppState, mode: crate::mode::Mode) {
    use crate::state::truncate_ellipsis;
    use ratatui::style::Modifier;
    use ratatui::text::{Line, Span};
    use ratatui::widgets::Paragraph;

    let t = crate::theme::of(state);
    let badge_bg = if mode == crate::mode::Mode::Composer { t.surface_raised } else { t.accent };
    let badge_fg = if mode == crate::mode::Mode::Composer { t.accent_strong } else { t.text_on_accent };
    let badge = format!(" {} ", mode.label());
    let hints = truncate_ellipsis(
        mode.guide(),
        (area.width as usize).saturating_sub(badge.chars().count() + 3),
    );
    let line = Line::from(vec![
        Span::raw(" "),
        Span::styled(badge, Style::default().fg(badge_fg).bg(badge_bg).add_modifier(Modifier::BOLD)),
        Span::raw("  "),
        Span::styled(hints, Style::default().fg(t.text_muted)),
    ]);
    frame.render_widget(
        Paragraph::new(line).style(Style::default().bg(t.bg).fg(t.text_muted)),
        area,
    );
}

fn render_center(frame: &mut Frame, area: Rect, state: &AppState, settings: &crate::settings::SettingsSheet) {
    let input_rows = (state.input_lines.len() as u16).clamp(1, 5);
    let composer_h = input_rows + 3; // top hairline + 1 top pad + lines + 1 bottom pad
    let perm_h = if state.pending_permission.is_some() {
        5
    } else {
        0
    };
    let err_h = if state.error_banner.is_some() { 2 } else { 0 };
    let oot_h = if state.out_of_tokens_notice().is_some() { 3 } else { 0 };
    let pause_h = if state.paused { 2 } else { 0 };

    let mut constraints = Vec::new();
    if pause_h > 0 {
        constraints.push(Constraint::Length(pause_h));
    }
    if oot_h > 0 {
        constraints.push(Constraint::Length(oot_h));
    }
    if err_h > 0 {
        constraints.push(Constraint::Length(err_h));
    }
    constraints.push(Constraint::Min(3));
    if perm_h > 0 {
        constraints.push(Constraint::Length(perm_h));
    }
    constraints.push(Constraint::Length(composer_h));

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    let mut idx = 0;
    if pause_h > 0 {
        stream::render_paused_banner(frame, rows[idx], state);
        idx += 1;
    }
    if oot_h > 0 {
        stream::render_out_of_tokens_banner(frame, rows[idx], state);
        idx += 1;
    }
    if err_h > 0 {
        stream::render_error_banner(frame, rows[idx], state);
        idx += 1;
    }
    let stream_area = rows[idx];
    idx += 1;
    let perm_area = if perm_h > 0 {
        let r = rows[idx];
        idx += 1;
        Some(r)
    } else {
        None
    };
    let composer_area = rows[idx];

    stream::render(frame, stream_area, state, &settings.prefs);
    if let Some(pa) = perm_area {
        stream::render_permission_prompt(frame, pa, state);
    }
    composer::render(frame, composer_area, state);
}

/// Compute a comfortably centered ~78ch readable column inside `area`.
pub fn centered_column(area: Rect, max_ch: u16) -> Rect {
    if area.width <= max_ch + 4 {
        let pad = if area.width > 24 { 2 } else { 1 };
        return Rect {
            x: area.x + pad,
            y: area.y,
            width: area.width.saturating_sub(pad * 2),
            height: area.height,
        };
    }
    let pad = (area.width - max_ch) / 2;
    Rect {
        x: area.x + pad,
        y: area.y,
        width: max_ch,
        height: area.height,
    }
}

/// Sidebar / inspector section header: tone-coloured glyph + title, muted count.
pub fn section_header(
    glyph: &str,
    title: &str,
    count: Option<String>,
    tone: ratatui::style::Color,
    focused: bool,
    t: &crate::theme::Theme,
) -> ratatui::text::Line<'static> {
    use ratatui::style::Modifier;
    use ratatui::text::{Line, Span};
    let mut title_style = Style::default().fg(tone);
    if focused {
        title_style = title_style.add_modifier(Modifier::BOLD);
    }
    let mut spans = vec![
        Span::styled(format!("{glyph} "), Style::default().fg(tone)),
        Span::styled(title.to_string(), title_style),
    ];
    if let Some(c) = count {
        spans.push(Span::styled(format!(" {c}"), Style::default().fg(t.text_muted)));
    }
    Line::from(spans)
}

/// Glyph + tint for a tool category (status glyph keeps its own semantic colour).
pub fn tool_style(kind: crate::acp::ToolCallKind, t: &crate::theme::Theme) -> (&'static str, ratatui::style::Color) {
    use crate::acp::ToolCallKind as K;
    match kind {
        K::Read => ("◇", t.info),
        K::Edit | K::Delete | K::Move => ("Δ", t.warning),
        K::Execute => ("❯", t.success),
        K::Search => ("◈", t.purple),
        K::Fetch => ("↗", t.blue),
        K::Think | K::Other => ("•", t.text_muted),
        // Subagents (`ToolCallKind::Agent` in newer engines).
        #[allow(unreachable_patterns)]
        _ => ("◆", t.violet),
    }
}

/// Status-bar mode segment tint by mode id.
pub fn mode_tone(mode_id: &str, t: &crate::theme::Theme) -> ratatui::style::Color {
    let m = mode_id.to_ascii_lowercase();
    if m.contains("danger") {
        t.danger
    } else if m.contains("plan") || m.contains("read-only") || m.contains("ask") {
        t.purple
    } else if m.contains("accept") || m.contains("write") {
        t.warning
    } else if m.contains("auto") || m.contains("code") {
        t.success
    } else {
        t.text_muted
    }
}
