//! Markdown to styled, word-wrapped ratatui lines (CommonMark + GFM tables, strikethrough and task
//! lists, via pulldown-cmark). Incomplete markdown (streaming) renders as far as it parses; an
//! unclosed fence is a code block.

use crate::config::ThemeMode;
use crate::theme::Theme;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme as SyntectTheme, ThemeSet};
use syntect::parsing::SyntaxSet;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};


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
    let mut r = Renderer::new(width.max(20), theme);
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for ev in Parser::new_ext(md, opts) {
        r.event(ev);
    }
    r.finish()
}

type Frags = Vec<(String, Style)>;

/// One piece of inline content.
enum Seg {
    /// Text that may break at whitespace.
    Text(String, Style),
    /// Text that never breaks (inline code).
    Atom(String, Style),
    Hard,
}

/// Line prefix of a container: the bar of a quote, the marker (then indent) of a list item.
struct Ctx {
    first: (String, Style),
    rest: (String, Style),
    used: bool,
}

#[derive(Default)]
struct TableBuf {
    aligns: Vec<Alignment>,
    head: Vec<Frags>,
    rows: Vec<Vec<Frags>>,
    cur: Vec<Frags>,
}

struct Renderer<'a> {
    theme: &'a Theme,
    width: usize,
    out: Vec<Line<'static>>,
    ctxs: Vec<Ctx>,
    styles: Vec<Style>,
    segs: Vec<Seg>,
    need_gap: bool,
    lists: Vec<Option<u64>>,
    code: Option<(String, String)>,
    table: Option<TableBuf>,
    links: Vec<(String, usize)>,
}

impl<'a> Renderer<'a> {
    fn new(width: usize, theme: &'a Theme) -> Self {
        Self {
            theme,
            width,
            out: Vec::new(),
            ctxs: Vec::new(),
            styles: vec![Style::default().fg(theme.text)],
            segs: Vec::new(),
            need_gap: false,
            lists: Vec::new(),
            code: None,
            table: None,
            links: Vec::new(),
        }
    }

    fn style(&self) -> Style {
        *self.styles.last().expect("style stack never empty")
    }

    fn push_mod(&mut self, m: Modifier) {
        let s = self.style().add_modifier(m);
        self.styles.push(s);
    }

    fn content_width(&self) -> usize {
        let prefix: usize = self.ctxs.iter().map(|c| c.rest.0.width()).sum();
        self.width.saturating_sub(prefix).max(8)
    }

    fn muted(&self) -> Style {
        Style::default().fg(self.theme.text_muted)
    }

    /// A blank separator line before a new block (carries the container prefixes).
    fn gap(&mut self) {
        if self.need_gap && !self.out.is_empty() {
            let spans: Vec<Span<'static>> = self
                .ctxs
                .iter()
                .map(|c| Span::styled(c.rest.0.clone(), c.rest.1))
                .collect();
            self.out.push(Line::from(spans));
        }
        self.need_gap = false;
    }

    /// Push lines, each behind the container prefixes.
    fn emit(&mut self, lines: Vec<Vec<Span<'static>>>) {
        for spans in lines {
            let mut line: Vec<Span<'static>> = Vec::with_capacity(spans.len() + self.ctxs.len());
            for c in &self.ctxs {
                let (t, s) = if c.used { &c.rest } else { &c.first };
                line.push(Span::styled(t.clone(), *s));
            }
            line.extend(spans);
            self.out.push(Line::from(line));
            for c in &mut self.ctxs {
                c.used = true;
            }
        }
    }

    /// Wrap and emit the pending inline content.
    fn flush_inline(&mut self) {
        while matches!(self.segs.last(), Some(Seg::Hard)) {
            self.segs.pop();
        }
        if self.segs.is_empty() {
            return;
        }
        let segs = std::mem::take(&mut self.segs);
        let lines = wrap_segs(&segs, self.content_width(), self.style());
        self.emit(lines);
    }

    fn heading_style(&self, level: HeadingLevel) -> Style {
        let t = self.theme;
        match level {
            HeadingLevel::H1 => Style::default()
                .fg(t.accent_strong)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            HeadingLevel::H2 => Style::default().fg(t.accent_strong).add_modifier(Modifier::BOLD),
            HeadingLevel::H3 => Style::default().fg(t.text).add_modifier(Modifier::BOLD),
            HeadingLevel::H4 => Style::default().fg(t.text_secondary).add_modifier(Modifier::BOLD),
            HeadingLevel::H5 => Style::default()
                .fg(t.text_secondary)
                .add_modifier(Modifier::BOLD | Modifier::ITALIC),
            HeadingLevel::H6 => Style::default()
                .fg(t.text_muted)
                .add_modifier(Modifier::BOLD | Modifier::ITALIC),
        }
    }

    fn event(&mut self, ev: Event<'_>) {
        match ev {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => {
                if let Some((_, buf)) = self.code.as_mut() {
                    buf.push_str(&t);
                } else {
                    let st = self.style();
                    self.segs.push(Seg::Text(t.to_string(), st));
                }
            }
            Event::Code(c) => {
                let st = Style::default().fg(self.theme.info).bg(self.theme.surface_code);
                self.segs.push(Seg::Atom(format!(" {c} "), st));
            }
            Event::Html(h) => {
                let st = self.muted();
                for l in h.lines() {
                    self.segs.push(Seg::Text(l.trim_end().to_string(), st));
                    self.segs.push(Seg::Hard);
                }
                if h.trim().is_empty() {
                    self.segs.push(Seg::Hard);
                }
            }
            Event::InlineHtml(h) => {
                let st = self.muted();
                self.segs.push(Seg::Text(h.to_string(), st));
            }
            Event::SoftBreak => {
                let st = self.style();
                self.segs.push(Seg::Text(" ".into(), st));
            }
            Event::HardBreak => self.segs.push(Seg::Hard),
            Event::Rule => {
                self.flush_inline();
                self.gap();
                let line = "─".repeat(self.content_width());
                let st = Style::default().fg(self.theme.border);
                self.emit(vec![vec![Span::styled(line, st)]]);
                self.need_gap = true;
            }
            Event::TaskListMarker(done) => {
                if let Some(c) = self.ctxs.last_mut() {
                    let lead = c.first.0.len() - c.first.0.trim_start().len();
                    let (mark, color) = if done {
                        ("[x] ", self.theme.success)
                    } else {
                        ("[ ] ", self.theme.text_muted)
                    };
                    let text = format!("{}{mark}", " ".repeat(lead));
                    c.rest.0 = " ".repeat(text.width());
                    c.first = (text, Style::default().fg(color));
                }
            }
            Event::FootnoteReference(n) => {
                let st = self.muted();
                self.segs.push(Seg::Text(format!("[^{n}]"), st));
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                self.flush_inline();
                self.gap();
            }
            Tag::Heading { level, .. } => {
                self.flush_inline();
                self.gap();
                let st = self.heading_style(level);
                self.styles.push(st);
            }
            Tag::BlockQuote(_) => {
                self.flush_inline();
                self.gap();
                let bar = ("▎ ".to_string(), Style::default().fg(self.theme.accent));
                self.ctxs.push(Ctx { first: bar.clone(), rest: bar, used: false });
                self.styles.push(Style::default().fg(self.theme.text_secondary));
            }
            Tag::CodeBlock(kind) => {
                self.flush_inline();
                self.gap();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
                        .next()
                        .unwrap_or("")
                        .to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::HtmlBlock => {
                self.flush_inline();
                self.gap();
            }
            Tag::List(start) => {
                self.flush_inline();
                self.gap();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush_inline();
                self.gap();
                let depth = self.lists.len().saturating_sub(1);
                let lead = if depth == 0 { "  " } else { "" };
                let accent = Style::default().fg(self.theme.accent);
                let text = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let s = format!("{lead}{n}. ");
                        *n += 1;
                        s
                    }
                    _ => format!("{lead}{} ", ["•", "◦", "◇"][depth % 3]),
                };
                let rest = (" ".repeat(text.width()), Style::default());
                self.ctxs.push(Ctx { first: (text, accent), rest, used: false });
            }
            Tag::Emphasis => self.push_mod(Modifier::ITALIC),
            Tag::Strong => self.push_mod(Modifier::BOLD),
            Tag::Strikethrough => self.push_mod(Modifier::CROSSED_OUT),
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                let st = Style::default().fg(self.theme.info).add_modifier(Modifier::UNDERLINED);
                self.styles.push(st);
                self.links.push((dest_url.to_string(), self.segs.len()));
            }
            Tag::Table(aligns) => {
                self.flush_inline();
                self.gap();
                self.table = Some(TableBuf { aligns, ..TableBuf::default() });
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.flush_inline();
                self.need_gap = true;
            }
            TagEnd::Heading(_) => {
                self.flush_inline();
                self.styles.pop();
                self.need_gap = true;
            }
            TagEnd::BlockQuote(_) => {
                self.flush_inline();
                self.ctxs.pop();
                self.styles.pop();
                self.need_gap = true;
            }
            TagEnd::CodeBlock => {
                if let Some((lang, buf)) = self.code.take() {
                    let lines: Vec<String> =
                        buf.lines().map(|l| l.replace('\t', "    ")).collect();
                    let mut tmp = Vec::new();
                    flush_code_block(&lang, &lines, self.content_width(), self.theme, &mut tmp);
                    self.emit(tmp.into_iter().map(|l| l.spans).collect());
                }
                self.need_gap = true;
            }
            TagEnd::HtmlBlock => {
                self.flush_inline();
                self.need_gap = true;
            }
            TagEnd::List(_) => {
                self.flush_inline();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.need_gap = true;
                }
            }
            TagEnd::Item => {
                self.flush_inline();
                if self.ctxs.last().is_some_and(|c| !c.used) {
                    self.emit(vec![Vec::new()]);
                }
                self.ctxs.pop();
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                self.styles.pop();
            }
            TagEnd::Link | TagEnd::Image => {
                self.styles.pop();
                if let Some((url, from)) = self.links.pop() {
                    let text: String = self.segs[from.min(self.segs.len())..]
                        .iter()
                        .filter_map(|s| match s {
                            Seg::Text(t, _) | Seg::Atom(t, _) => Some(t.as_str()),
                            Seg::Hard => None,
                        })
                        .collect();
                    if !url.is_empty() && url != text.trim() {
                        let st = self.muted();
                        self.segs.push(Seg::Text(format!(" ({url})"), st));
                    }
                }
            }
            TagEnd::TableCell => {
                let cell = segs_to_frags(&std::mem::take(&mut self.segs));
                if let Some(t) = self.table.as_mut() {
                    t.cur.push(cell);
                }
            }
            TagEnd::TableHead => {
                if let Some(t) = self.table.as_mut() {
                    t.head = std::mem::take(&mut t.cur);
                }
            }
            TagEnd::TableRow => {
                if let Some(t) = self.table.as_mut() {
                    let row = std::mem::take(&mut t.cur);
                    t.rows.push(row);
                }
            }
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    self.render_table(t);
                }
                self.need_gap = true;
            }
            _ => {}
        }
    }

    fn render_table(&mut self, t: TableBuf) {
        let n = t
            .rows
            .iter()
            .map(Vec::len)
            .chain([t.head.len(), t.aligns.len()])
            .max()
            .unwrap_or(0);
        if n == 0 {
            return;
        }
        let fwidth = |f: &Frags| f.iter().map(|(s, _)| s.width()).sum::<usize>();
        let mut cw: Vec<usize> = (0..n)
            .map(|c| {
                t.rows
                    .iter()
                    .chain(std::iter::once(&t.head))
                    .filter_map(|r| r.get(c))
                    .map(fwidth)
                    .max()
                    .unwrap_or(1)
                    .max(1)
            })
            .collect();
        let avail = self.content_width();
        let overhead = 3 * n + 1;
        for min in [3usize, 1] {
            while cw.iter().sum::<usize>() + overhead > avail {
                let (i, &m) = cw.iter().enumerate().max_by_key(|(_, w)| **w).expect("n > 0");
                if m <= min {
                    break;
                }
                cw[i] -= 1;
            }
        }

        let bs = Style::default().fg(self.theme.border_strong);
        let border = |l: &str, m: &str, r: &str| -> Vec<Span<'static>> {
            let parts: Vec<String> = cw.iter().map(|w| "─".repeat(w + 2)).collect();
            vec![Span::styled(format!("{l}{}{r}", parts.join(m)), bs)]
        };
        let row_line = |cells: &[Frags], bold: bool| -> Vec<Span<'static>> {
            let mut spans = vec![Span::styled("│", bs)];
            for (c, &w) in cw.iter().enumerate() {
                let empty = Frags::new();
                let cell = cells.get(c).unwrap_or(&empty);
                let (mut body, used) = fit_frags(cell, w, bold);
                let pad = w - used;
                let (l, r) = match t.aligns.get(c) {
                    Some(Alignment::Right) => (pad, 0),
                    Some(Alignment::Center) => (pad / 2, pad - pad / 2),
                    _ => (0, pad),
                };
                spans.push(Span::raw(" ".repeat(1 + l)));
                spans.append(&mut body);
                spans.push(Span::raw(" ".repeat(r + 1)));
                spans.push(Span::styled("│", bs));
            }
            spans
        };

        let mut lines = vec![border("┌", "┬", "┐")];
        if !t.head.is_empty() {
            lines.push(row_line(&t.head, true));
            lines.push(border("├", "┼", "┤"));
        }
        for r in &t.rows {
            lines.push(row_line(r, false));
        }
        lines.push(border("└", "┴", "┘"));
        self.emit(lines);
    }

    fn finish(mut self) -> Vec<Line<'static>> {
        self.flush_inline();
        while self
            .out
            .last()
            .is_some_and(|l| l.spans.iter().all(|s| s.content.trim().is_empty()))
        {
            self.out.pop();
        }
        self.out
    }
}

fn segs_to_frags(segs: &[Seg]) -> Frags {
    segs.iter()
        .map(|s| match s {
            Seg::Text(t, st) | Seg::Atom(t, st) => (t.replace('\n', " "), *st),
            Seg::Hard => (" ".to_string(), Style::default()),
        })
        .collect()
}

/// Spans of `frags` cut to `max` columns (with `…`), and the width used.
fn fit_frags(frags: &Frags, max: usize, bold: bool) -> (Vec<Span<'static>>, usize) {
    let fix = |st: Style| if bold { st.add_modifier(Modifier::BOLD) } else { st };
    let total: usize = frags.iter().map(|(s, _)| s.width()).sum();
    if total <= max {
        let spans = frags.iter().map(|(s, st)| Span::styled(s.clone(), fix(*st))).collect();
        return (spans, total);
    }
    let budget = max.saturating_sub(1);
    let mut used = 0;
    let mut spans = Vec::new();
    let mut last = Style::default();
    'outer: for (s, st) in frags {
        last = fix(*st);
        let mut buf = String::new();
        for ch in s.chars() {
            let w = ch.width().unwrap_or(0);
            if used + w > budget {
                if !buf.is_empty() {
                    spans.push(Span::styled(buf, last));
                }
                break 'outer;
            }
            used += w;
            buf.push(ch);
        }
        spans.push(Span::styled(buf, last));
    }
    spans.push(Span::styled("…", last));
    (spans, used + 1)
}

struct Word {
    frags: Frags,
    width: usize,
    space: Option<Style>,
}

enum Item {
    Word(Word),
    Break,
}

fn finish_word(cur: &mut Frags, space: &mut Option<Style>, items: &mut Vec<Item>) {
    if cur.is_empty() {
        return;
    }
    let frags = std::mem::take(cur);
    let width = frags.iter().map(|(t, _)| t.width()).sum();
    items.push(Item::Word(Word { frags, width, space: space.take() }));
}

/// Split inline segments into words (made of styled fragments) and forced breaks.
fn tokenize(segs: &[Seg]) -> Vec<Item> {
    let mut items = Vec::new();
    let mut cur: Frags = Vec::new();
    let mut space: Option<Style> = None;
    for seg in segs {
        match seg {
            Seg::Text(s, st) => {
                let mut buf = String::new();
                for ch in s.chars() {
                    if ch.is_whitespace() {
                        if !buf.is_empty() {
                            cur.push((std::mem::take(&mut buf), *st));
                        }
                        finish_word(&mut cur, &mut space, &mut items);
                        space.get_or_insert(*st);
                    } else {
                        buf.push(ch);
                    }
                }
                if !buf.is_empty() {
                    cur.push((buf, *st));
                }
            }
            Seg::Atom(s, st) => cur.push((s.clone(), *st)),
            Seg::Hard => {
                finish_word(&mut cur, &mut space, &mut items);
                space = None;
                items.push(Item::Break);
            }
        }
    }
    finish_word(&mut cur, &mut space, &mut items);
    items
}

/// Word-wrap inline segments to `max` display columns, keeping each fragment's style.
fn wrap_segs(segs: &[Seg], max: usize, base: Style) -> Vec<Vec<Span<'static>>> {
    let mut lines: Vec<Vec<Span<'static>>> = Vec::new();
    let mut line: Vec<Span<'static>> = Vec::new();
    let mut lw = 0usize;
    for item in tokenize(segs) {
        let w = match item {
            Item::Break => {
                lines.push(std::mem::take(&mut line));
                lw = 0;
                continue;
            }
            Item::Word(w) => w,
        };
        if lw > 0 {
            if lw + 1 + w.width <= max {
                let st = match w.space {
                    Some(s) if w.frags.first().map(|f| f.1) == Some(s) => s,
                    _ => base,
                };
                line.push(Span::styled(" ", st));
                lw += 1;
            } else {
                lines.push(std::mem::take(&mut line));
                lw = 0;
            }
        }
        if w.width <= max.saturating_sub(lw) {
            lw += w.width;
            line.extend(w.frags.into_iter().map(|(t, s)| Span::styled(t, s)));
            continue;
        }
        // Hard-break a very long token (e.g. a URL).
        for (t, st) in w.frags {
            let mut buf = String::new();
            for ch in t.chars() {
                let cw = ch.width().unwrap_or(0);
                if lw + cw > max && lw > 0 {
                    if !buf.is_empty() {
                        line.push(Span::styled(std::mem::take(&mut buf), st));
                    }
                    lines.push(std::mem::take(&mut line));
                    lw = 0;
                }
                buf.push(ch);
                lw += cw;
            }
            if !buf.is_empty() {
                line.push(Span::styled(buf, st));
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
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

/// Plain-text word wrap by display width (long tokens are hard-broken).
pub fn wrap_plain(text: &str, max_width: usize) -> Vec<String> {
    let max_w = max_width.max(12);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_len = 0usize;

    for word in text.split_whitespace() {
        let wlen = word.width();
        if current_len == 0 {
            if wlen <= max_w {
                current.push_str(word);
                current_len = wlen;
            } else {
                for ch in word.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if current_len + cw > max_w && current_len > 0 {
                        lines.push(std::mem::take(&mut current));
                        current_len = 0;
                    }
                    current.push(ch);
                    current_len += cw;
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn text(md: &str, width: usize) -> Vec<String> {
        let theme = Theme::load(ThemeMode::Dark);
        render_markdown(md, width, &theme)
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())
            .collect()
    }

    #[test]
    fn nested_lists_hang_and_tasks() {
        let t = text("- one two three four five six seven eight nine ten eleven\n  - nested\n- [x] done\n1. a\n", 24);
        assert!(t[0].starts_with("  • one"));
        assert!(t[1].starts_with("    ")); // hanging indent
        assert!(t.iter().any(|l| l.contains("◦ nested")));
        assert!(t.iter().any(|l| l.contains("[x] done")));
    }

    #[test]
    fn table_is_boxed_and_fits() {
        // `render_markdown` never goes below 20 columns.
        let t = text("| a | b |\n|---|---|\n| longcell-longcell-longcell | 2 |\n", 20);
        assert!(t[0].starts_with('┌'));
        assert!(t.iter().all(|l| l.width() <= 20), "{t:#?}");
        assert!(t.iter().any(|l| l.contains('…')));
    }

    #[test]
    fn unclosed_fence_is_code_card() {
        let t = text("hi\n\n```rust\nfn main() {", 30);
        assert!(t.iter().any(|l| l.contains("rust")));
        assert!(t.last().unwrap().contains("fn main() {"));
    }

    #[test]
    fn link_shows_url_after_text() {
        let t = text("see [docs](https://example.com) now", 60);
        assert_eq!(t[0], "see docs (https://example.com) now");
    }
}
