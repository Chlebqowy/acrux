use crate::config::ThemeMode;
use crate::theme::Theme;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme as SyntectTheme, ThemeSet};
use syntect::parsing::SyntaxSet;

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();

fn syntax_set() -> &'static SyntaxSet {
    SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn syntect_theme(mode: ThemeMode) -> &'static SyntectTheme {
    let ts = THEME_SET.get_or_init(ThemeSet::load_defaults);
    match mode {
        ThemeMode::Dark | ThemeMode::BlackHole | ThemeMode::Slate | ThemeMode::Custom => ts
            .themes
            .get("base16-ocean.dark")
            .or_else(|| ts.themes.values().next())
            .expect("syntect default themes"),
        ThemeMode::Light | ThemeMode::LightColor | ThemeMode::Laptop => ts
            .themes
            .get("InspiredGitHub")
            .or_else(|| ts.themes.get("base16-ocean.light"))
            .or_else(|| ts.themes.values().next())
            .expect("syntect default themes"),
    }
}

/// Render markdown text into styled, word-wrapped ratatui `Line`s with syntax-highlighted code blocks.
pub fn render_markdown(md: &str, width: usize, theme: &Theme) -> Vec<Line<'static>> {
    let max_w = width.max(20);
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_buf: Vec<String> = Vec::new();

    for raw_line in md.lines() {
        let trimmed = raw_line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if !in_code {
                in_code = true;
                code_lang = rest.trim().to_string();
                code_buf.clear();
            } else {
                flush_code_block(&code_lang, &code_buf, max_w, theme, &mut out);
                in_code = false;
                code_lang.clear();
                code_buf.clear();
            }
            continue;
        }

        if in_code {
            code_buf.push(raw_line.to_string());
            continue;
        }

        if trimmed.is_empty() {
            out.push(Line::from(""));
            continue;
        }

        // Headings
        if let Some(h) = trimmed.strip_prefix("### ") {
            out.push(Line::from(Span::styled(
                h.to_string(),
                Style::default()
                    .fg(theme.text)
                    .add_modifier(Modifier::BOLD),
            )));
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("## ") {
            out.push(Line::from(Span::styled(
                h.to_string(),
                Style::default()
                    .fg(theme.accent_strong)
                    .add_modifier(Modifier::BOLD),
            )));
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("# ") {
            out.push(Line::from(Span::styled(
                h.to_string(),
                Style::default()
                    .fg(theme.accent_strong)
                    .add_modifier(Modifier::BOLD),
            )));
            continue;
        }

        // Blockquote
        if let Some(q) = trimmed.strip_prefix("> ") {
            for wrapped in wrap_plain(q, max_w.saturating_sub(3)) {
                out.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(theme.border_strong)),
                    Span::styled(wrapped, Style::default().fg(theme.text_muted)),
                ]));
            }
            continue;
        }

        // Bullet list
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let wrapped = wrap_plain(item, max_w.saturating_sub(3));
            for (idx, part) in wrapped.into_iter().enumerate() {
                let mut spans = Vec::new();
                if idx == 0 {
                    spans.push(Span::styled("  • ", Style::default().fg(theme.accent)));
                } else {
                    spans.push(Span::raw("    "));
                }
                spans.extend(parse_inline_spans(&part, theme));
                out.push(Line::from(spans));
            }
            continue;
        }

        // Normal paragraph line
        for wrapped in wrap_plain(raw_line, max_w) {
            out.push(Line::from(parse_inline_spans(&wrapped, theme)));
        }
    }

    // Streaming unclosed code block
    if in_code {
        flush_code_block(&code_lang, &code_buf, max_w, theme, &mut out);
    }

    out
}

fn flush_code_block(
    lang: &str,
    lines: &[String],
    width: usize,
    theme: &Theme,
    out: &mut Vec<Line<'static>>,
) {
    let ss = syntax_set();
    let syntax = if lang.is_empty() {
        ss.find_syntax_plain_text()
    } else {
        ss.find_syntax_by_token(lang)
            .unwrap_or_else(|| ss.find_syntax_plain_text())
    };
    let mut hl = HighlightLines::new(syntax, syntect_theme(theme.mode));

    // Subtle header bar with language tag (no 4-sided box)
    let lang_label = if lang.is_empty() { "code" } else { lang };
    let cbg = theme.surface_code;
    // Header bar: horizontal gradient between two close tints (flat in Slate/Custom/Chezmoi).
    let hdr_end = if matches!(theme.mode, ThemeMode::Slate | ThemeMode::Custom) {
        cbg
    } else {
        let a = Theme::color_to_rgb(cbg, (0, 0, 0));
        let b = Theme::color_to_rgb(theme.ramp.1, a);
        crate::theme::rgb_color(crate::theme::blend(a, b, if theme.mode.is_dark() { 0.16 } else { 0.07 }))
    };
    let hdr_a = Theme::color_to_rgb(cbg, (0, 0, 0));
    let hdr_b = Theme::color_to_rgb(hdr_end, hdr_a);
    let mut hdr_cells: Vec<(String, Style)> = vec![(" ".to_string(), Style::default())];
    for (g, col) in [("● ", theme.danger), ("● ", theme.warning), ("● ", theme.success)] {
        for ch in g.chars() {
            hdr_cells.push((ch.to_string(), Style::default().fg(col)));
        }
    }
    for ch in lang_label.chars() {
        hdr_cells.push((
            ch.to_string(),
            Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD),
        ));
    }
    while hdr_cells.len() < width {
        hdr_cells.push((" ".to_string(), Style::default()));
    }
    let n_hdr = hdr_cells.len();
    out.push(Line::from(
        hdr_cells
            .into_iter()
            .enumerate()
            .map(|(i, (ch, st))| {
                let tt = if n_hdr <= 1 { 0.0 } else { i as f32 / (n_hdr - 1) as f32 };
                Span::styled(ch, st.bg(crate::theme::rgb_color(crate::theme::blend(hdr_a, hdr_b, tt))))
            })
            .collect::<Vec<_>>(),
    ));

    for line in lines {
        let mut spans: Vec<Span<'static>> = vec![Span::styled(
            "▎ ",
            Style::default().fg(theme.border_strong).bg(theme.surface_code),
        )];
        let mut used_chars = 2usize;

        let line_with_nl = format!("{line}\n");
        match hl.highlight_line(&line_with_nl, ss) {
            Ok(ranges) => {
                for (style, text) in ranges {
                    let clean = text.trim_end_matches('\n');
                    if clean.is_empty() {
                        continue;
                    }
                    let fg = Color::Rgb(style.foreground.r, style.foreground.g, style.foreground.b);
                    let remaining = width.saturating_sub(used_chars);
                    if remaining == 0 {
                        break;
                    }
                    let slice: String = clean.chars().take(remaining).collect();
                    used_chars += slice.chars().count();
                    spans.push(Span::styled(
                        slice,
                        Style::default().fg(fg).bg(theme.surface_code),
                    ));
                }
            }
            Err(_) => {
                let slice: String = line.chars().take(width.saturating_sub(2)).collect();
                used_chars += slice.chars().count();
                spans.push(Span::styled(
                    slice,
                    Style::default().fg(theme.text).bg(theme.surface_code),
                ));
            }
        }

        if used_chars < width {
            spans.push(Span::styled(
                " ".repeat(width - used_chars),
                Style::default().bg(theme.surface_code),
            ));
        }
        out.push(Line::from(spans));
    }
}

fn parse_inline_spans(text: &str, theme: &Theme) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut buf = String::new();

    let flush_buf = |buf: &mut String, spans: &mut Vec<Span<'static>>| {
        if !buf.is_empty() {
            spans.push(Span::styled(
                std::mem::take(buf),
                Style::default().fg(theme.text),
            ));
        }
    };

    while i < chars.len() {
        // Inline code `...`
        if chars[i] == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '`') {
                flush_buf(&mut buf, &mut spans);
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                spans.push(Span::styled(
                    format!(" {code} "),
                    Style::default().fg(theme.info).bg(theme.surface_code),
                ));
                i += end + 2;
                continue;
            }
        }
        // Bold **...**
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(rel) = find_double_star(&chars[i + 2..]) {
                flush_buf(&mut buf, &mut spans);
                let bold: String = chars[i + 2..i + 2 + rel].iter().collect();
                spans.push(Span::styled(
                    bold,
                    Style::default()
                        .fg(theme.text)
                        .add_modifier(Modifier::BOLD),
                ));
                i += rel + 4;
                continue;
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    flush_buf(&mut buf, &mut spans);
    spans
}

fn find_double_star(slice: &[char]) -> Option<usize> {
    for j in 0..slice.len().saturating_sub(1) {
        if slice[j] == '*' && slice[j + 1] == '*' {
            return Some(j);
        }
    }
    None
}

pub fn wrap_plain(text: &str, max_width: usize) -> Vec<String> {
    let max_w = max_width.max(12);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_len = 0usize;

    for word in text.split_whitespace() {
        let wlen = word.chars().count();
        if current_len == 0 {
            if wlen <= max_w {
                current.push_str(word);
                current_len = wlen;
            } else {
                // Hard-break a very long token (e.g. long file path)
                let mut rest = word;
                while rest.chars().count() > max_w {
                    let take: String = rest.chars().take(max_w).collect();
                    let byte_len = take.len();
                    lines.push(take);
                    rest = &rest[byte_len..];
                }
                current = rest.to_string();
                current_len = current.chars().count();
            }
        } else if current_len + 1 + wlen <= max_w {
            current.push(' ');
            current.push_str(word);
            current_len += 1 + wlen;
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
            current_len = wlen;
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}
