//! Syntax highlighting, hex conversion, search, matching brackets, and diff-gutter marks.
//!
//! Largely copied from Orbit mobile (`agy-pocket/android-egui/src/editor.rs`) and extended for
//! Acrux's live `TextEdit` layouter, `matchbracestyle: "highlight"`, `showchars: "tab"`, and
//! `diffgutter: true`.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::OnceLock;

use egui::text::LayoutJob;
use egui::{Color32, FontId, TextFormat};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;

use crate::ui::fonts::{self, Weight};
use crate::ui::paint::fade;
use crate::ui::style::Tokens;

pub const MAX_HEX_BYTES: usize = 256 * 1024;
pub const HEX_BYTES_PER_LINE: usize = 8;
pub const MAX_HIGHLIGHT_LINES: usize = 4000;

thread_local! {
    static JOBS: RefCell<Vec<(u64, LayoutJob)>> = const { RefCell::new(Vec::new()) };
}

/// Diff status of a single 1-based line for `diffgutter: true`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffMark {
    Added,
    Modified,
    DeletedBelow,
}

/// Computes simple line-based diff marks between `baseline` (saved / git HEAD) and `current`.
pub fn compute_diff_marks(baseline: &str, current: &str) -> Vec<Option<DiffMark>> {
    let old: Vec<&str> = baseline.split('\n').collect();
    let new: Vec<&str> = current.split('\n').collect();
    let mut marks = vec![None; new.len()];
    if old == new {
        return marks;
    }
    // Lightweight LCS-free prefix/suffix + line match heuristic (fast enough for every frame).
    let mut prefix = 0;
    while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (old.len() - prefix)
        && suffix < (new.len() - prefix)
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let old_mid = &old[prefix..old.len() - suffix];
    let new_mid_len = new.len() - prefix - suffix;
    if new_mid_len == 0 && !old_mid.is_empty() {
        let at = prefix.min(marks.len().saturating_sub(1));
        if let Some(slot) = marks.get_mut(at) {
            *slot = Some(DiffMark::DeletedBelow);
        }
        return marks;
    }
    for i in 0..new_mid_len {
        let line_idx = prefix + i;
        let mark = if i < old_mid.len() {
            if old_mid[i] == new[line_idx] {
                None
            } else {
                Some(DiffMark::Modified)
            }
        } else {
            Some(DiffMark::Added)
        };
        marks[line_idx] = mark;
    }
    marks
}

/// Bytes as the text hex mode edits: `48 65 6C …`, eight to a line.
pub fn to_hex_text(bytes: &[u8]) -> String {
    let line = |chunk: &[u8]| chunk.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
    bytes.chunks(HEX_BYTES_PER_LINE).map(line).collect::<Vec<_>>().join("\n")
}

/// The reverse of [`to_hex_text`]; spacing is free, but every byte needs its two digits.
pub fn parse_hex_text(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    for word in text.split_whitespace() {
        if word.len() % 2 != 0 || !word.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        for i in (0..word.len()).step_by(2) {
            bytes.push(u8::from_str_radix(&word[i..i + 2], 16).ok()?);
        }
    }
    Some(bytes)
}

pub fn leaf_name(p: &str) -> &str {
    p.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(p)
}

/// Hex mode's file type label: the extension as written, or `"Binary"` without one.
pub fn hex_filetype(path: &str) -> String {
    std::path::Path::new(leaf_name(path))
        .extension()
        .map_or_else(|| "Binary".into(), |e| e.to_string_lossy().into_owned())
}

/// Case-insensitive substring search returning `(1-based line, 1-based col, line_preview)` matches.
pub fn find_matches(text: &str, query: &str) -> Vec<(usize, usize, String)> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let q_low = q.to_lowercase();
    let mut hits = Vec::new();
    for (idx, line) in text.split('\n').enumerate() {
        let low = line.to_lowercase();
        // A lowercase expansion such as İ → i + combining dot still occupies one source column.
        let mut source = line.chars();
        let mut folded_end = 0;
        let mut char_col = 0;
        for (byte_col, _) in low.match_indices(&q_low) {
            while folded_end <= byte_col {
                let Some(ch) = source.next() else { break };
                folded_end += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
                char_col += 1;
            }
            hits.push((idx + 1, char_col, line.trim().chars().take(60).collect()));
            if hits.len() >= 500 {
                return hits;
            }
        }
    }
    hits
}

/// Micro-style `:42` go-to-line parser.
pub fn parse_goto_line(query: &str, max_lines: usize) -> Option<usize> {
    let n: usize = query.trim().strip_prefix(':')?.trim().parse().ok()?;
    (n >= 1).then_some(n.min(max_lines.max(1)))
}

/// Finds the matching closing/opening bracket line for the last bracket on `line_1based`.
pub fn matching_bracket_line(text: &str, line_1based: usize) -> Option<(char, usize)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let idx = line_1based.checked_sub(1)?;
    let line = *lines.get(idx)?;
    let (open, close, forward) = line.chars().rev().find_map(|c| match c {
        '{' => Some(('{', '}', true)),
        '(' => Some(('(', ')', true)),
        '[' => Some(('[', ']', true)),
        '}' => Some(('}', '{', false)),
        ')' => Some((')', '(', false)),
        ']' => Some((']', '[', false)),
        _ => None,
    })?;
    let mut depth = 0i32;
    if forward {
        for (i, l) in lines.iter().enumerate().skip(idx) {
            for c in l.chars() {
                if c == open {
                    depth += 1;
                } else if c == close {
                    depth -= 1;
                    if depth == 0 {
                        return (i != idx).then_some((close, i + 1));
                    }
                }
            }
        }
    } else {
        for i in (0..=idx).rev() {
            for c in lines[i].chars().rev() {
                if c == open {
                    depth += 1;
                } else if c == close {
                    depth -= 1;
                    if depth == 0 {
                        return (i != idx).then_some((close, i + 1));
                    }
                }
            }
        }
    }
    None
}

fn syntax_set() -> &'static SyntaxSet {
    static SS: OnceLock<SyntaxSet> = OnceLock::new();
    SS.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn theme_set() -> &'static ThemeSet {
    static TS: OnceLock<ThemeSet> = OnceLock::new();
    TS.get_or_init(ThemeSet::load_defaults)
}

pub fn detect_filetype(path: &str) -> String {
    let ss = syntax_set();
    let ext = path.rsplit('.').next().unwrap_or("");
    ss.find_syntax_by_extension(ext)
        .or_else(|| ss.find_syntax_by_token(leaf_name(path)))
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "Plain Text".into())
}

/// Comment prefix for `ToggleComment` (`Alt+/`) based on filetype.
pub fn comment_prefix(filetype: &str) -> &'static str {
    match filetype.to_ascii_lowercase().as_str() {
        "python" | "shell-unix-generic" | "bash" | "yaml" | "toml" | "ruby" | "makefile" | "dockerfile" => "#",
        "sql" | "lua" | "haskell" => "--",
        "html" | "xml" => "<!--",
        _ => "//",
    }
}

/// Options for building an editable `LayoutJob` for `egui::TextEdit::layouter`.
pub struct HighlightOpts<'a> {
    pub path: &'a str,
    pub font_size: f32,
    pub wrap_width: f32,
    pub query: &'a str,
    pub match_brace_line: Option<usize>,
    pub show_tabs: bool,
    pub tokens: &'a Tokens,
}

/// Builds a `LayoutJob` whose exact string equals `text` (required by `egui::TextEdit`),
/// with `syntect` syntax highlighting, search-match tinting, and matching-brace highlight.
pub fn build_editor_layout_job(text: &str, opts: &HighlightOpts<'_>) -> LayoutJob {
    // Highlighting a whole file is far too slow to repeat every frame (the line aura animates),
    // so the last few jobs are kept.
    let mut h = DefaultHasher::new();
    (text, opts.path, opts.query, opts.match_brace_line, opts.show_tabs).hash(&mut h);
    (opts.font_size.to_bits(), opts.wrap_width.to_bits(), opts.tokens.dark).hash(&mut h);
    (opts.tokens.text, opts.tokens.warning, opts.tokens.ramp[1], opts.tokens.muted).hash(&mut h);
    let key = h.finish();
    JOBS.with_borrow_mut(|jobs| {
        if let Some((_, job)) = jobs.iter().find(|(k, _)| *k == key) {
            return job.clone();
        }
        let job = highlight_job(text, opts);
        if jobs.len() >= 4 {
            jobs.remove(0);
        }
        jobs.push((key, job.clone()));
        job
    })
}

fn highlight_job(text: &str, opts: &HighlightOpts<'_>) -> LayoutJob {
    let font: FontId = fonts::mono(Weight::W400, opts.font_size);
    let mut job = LayoutJob::default();
    job.wrap.max_width = opts.wrap_width;

    let q_low = opts.query.trim().to_lowercase();
    let match_bg = fade(opts.tokens.warning, 0.24);
    let brace_bg = fade(opts.tokens.ramp[1], 0.24);
    let tab_bg = fade(opts.tokens.muted, 0.22);

    let ss = syntax_set();
    let ts = theme_set();
    let theme_name = if !opts.tokens.dark { "InspiredGitHub" } else { "base16-ocean.dark" };
    let theme = ts.themes.get(theme_name).or_else(|| ts.themes.values().next()).unwrap();
    let ext = opts.path.rsplit('.').next().unwrap_or("");
    let syntax = ss
        .find_syntax_by_extension(ext)
        .or_else(|| ss.find_syntax_by_token(leaf_name(opts.path)))
        .unwrap_or_else(|| ss.find_syntax_plain_text());
    let mut hl = HighlightLines::new(syntax, theme);

    for (line_idx, chunk) in text.split_inclusive('\n').enumerate() {
        let raw_line = chunk.strip_suffix('\n').unwrap_or(chunk);
        let is_match = !q_low.is_empty() && raw_line.to_lowercase().contains(&q_low);
        let is_brace = opts.match_brace_line == Some(line_idx + 1);
        let line_bg = if is_match {
            match_bg
        } else if is_brace {
            brace_bg
        } else {
            Color32::TRANSPARENT
        };

        if line_idx < MAX_HIGHLIGHT_LINES
            && let Ok(ranges) = hl.highlight_line(chunk, ss)
        {
            for (st, piece) in ranges {
                let fg = Color32::from_rgb(st.foreground.r, st.foreground.g, st.foreground.b);
                append_piece(&mut job, piece, &font, fg, line_bg, opts.show_tabs, tab_bg);
            }
        } else {
            append_piece(&mut job, chunk, &font, opts.tokens.text, line_bg, opts.show_tabs, tab_bg);
        }
    }

    // Trailing empty line if `text` is empty so TextEdit still has a valid font.
    if text.is_empty() {
        job.append(
            "",
            0.0,
            TextFormat {
                font_id: font,
                color: opts.tokens.text,
                ..Default::default()
            },
        );
    }

    job
}

fn append_piece(
    job: &mut LayoutJob,
    piece: &str,
    font: &FontId,
    fg: Color32,
    bg: Color32,
    show_tabs: bool,
    tab_bg: Color32,
) {
    if !show_tabs || !piece.contains('\t') {
        job.append(
            piece,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: fg,
                background: bg,
                ..Default::default()
            },
        );
        return;
    }
    let mut start = 0;
    for (idx, ch) in piece.char_indices() {
        if ch == '\t' {
            if idx > start {
                job.append(
                    &piece[start..idx],
                    0.0,
                    TextFormat { font_id: font.clone(), color: fg, background: bg, ..Default::default() },
                );
            }
            job.append(
                "\t",
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: fg,
                    background: tab_bg,
                    ..Default::default()
                },
            );
            start = idx + 1;
        }
    }
    if start < piece.len() {
        job.append(
            &piece[start..],
            0.0,
            TextFormat { font_id: font.clone(), color: fg, background: bg, ..Default::default() },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_text_round_trips() {
        let bytes: Vec<u8> = (0..20).collect();
        let text = to_hex_text(&bytes);
        assert_eq!(text.lines().count(), 3);
        assert_eq!(parse_hex_text(&text), Some(bytes));
        assert_eq!(parse_hex_text("ff00  0A"), Some(vec![255, 0, 10]));
        assert_eq!(parse_hex_text("F"), None);
        assert_eq!(hex_filetype("/a.b/photo.png"), "png");
        assert_eq!(hex_filetype("/a.b/.profile"), "Binary");
    }

    #[test]
    fn search_goto_brackets_and_diff_work() {
        let hits = find_matches("İ🪐XX", "x");
        assert_eq!((hits[0].1, hits[1].1), (3, 4));
        let hits = find_matches("alpha beta\ngamma BETA\n", "beta");
        assert_eq!(hits.len(), 2);
        assert_eq!((hits[0].0, hits[0].1), (1, 7));
        assert_eq!((hits[1].0, hits[1].1), (2, 7));
        assert_eq!(parse_goto_line(":12", 50), Some(12));
        assert_eq!(parse_goto_line(":999", 50), Some(50));
        assert_eq!(parse_goto_line("foo", 50), None);
        assert_eq!(matching_bracket_line("fn main() {\n    let x = 1;\n}", 1), Some(('}', 3)));
        assert_eq!(detect_filetype("/tmp/main.rs"), "Rust");

        let marks = compute_diff_marks("a\nb\nc", "a\nb2\nc\nd");
        assert_eq!(marks, vec![None, Some(DiffMark::Modified), None, Some(DiffMark::Added)]);
    }
}
