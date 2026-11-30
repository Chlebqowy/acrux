//! Streaming markdown -> egui text, following Orbit Deck's `markdown.rs` rules (headings, lists,
//! quotes, inline code, bold/italic, fenced blocks). Code blocks are shown as plain monospace
//! text for now: the code viewer (highlighting, copy, collapse) comes later.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Stroke};

use super::fonts::TextStyle;
use super::style::{self, Tokens};
use super::typography::{BODY, BODY_HEADING, BODY_STRONG, CODE_INLINE, Ink};

/// One rendered block: a paragraph-like text job, or a code block.
pub enum Block {
    Text(LayoutJob),
    Code { lang: String, text: String },
    Rule,
}

/// A text format in a typography role.
fn fmt(role: TextStyle, color: Color32) -> TextFormat {
    role.format(color)
}

/// Inline spans: `**bold**`, `*italic*`/`_italic_`, `` `code` ``.
fn inline(job: &mut LayoutJob, text: &str, base: &TextFormat, t: &Tokens) {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut buf = String::new();
    let flush = |job: &mut LayoutJob, buf: &mut String, f: &TextFormat| {
        if !buf.is_empty() {
            job.append(buf, 0.0, f.clone());
            buf.clear();
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '`'
            && let Some(end) = chars[i + 1..].iter().position(|&x| x == '`') {
                flush(job, &mut buf, base);
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                let mut f = CODE_INLINE.format(t.ink(Ink::AccentStrong));
                f.background = style::alpha(t.code, 0.9);
                job.append(&code, 0.0, f);
                i += end + 2;
                continue;
            }
        if c == '*' && chars.get(i + 1) == Some(&'*')
            && let Some(end) = find(&chars, i + 2, "**") {
                flush(job, &mut buf, base);
                let inner: String = chars[i + 2..end].iter().collect();
                // Bold: Inter 600 in the surrounding colour.
                let mut f = base.clone();
                f.font_id = BODY_STRONG.font_id();
                job.append(&inner, 0.0, f);
                i = end + 2;
                continue;
            }
        if (c == '*' || c == '_') && chars.get(i + 1).is_some_and(|n| !n.is_whitespace()) {
            let prev_ok = i == 0 || !chars[i - 1].is_alphanumeric();
            if prev_ok
                && let Some(end) = chars[i + 1..].iter().position(|&x| x == c) {
                    let end = i + 1 + end;
                    if end > i + 1 {
                        flush(job, &mut buf, base);
                        let inner: String = chars[i + 1..end].iter().collect();
                        let mut f = base.clone();
                        f.italics = true;
                        job.append(&inner, 0.0, f);
                        i = end + 1;
                        continue;
                    }
                }
        }
        buf.push(c);
        i += 1;
    }
    flush(job, &mut buf, base);
}

fn find(chars: &[char], from: usize, pat: &str) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    (from..chars.len().saturating_sub(p.len() - 1)).find(|&k| chars[k..k + p.len()] == p[..])
}

/// Parse markdown into blocks. `wrap` is the column width in points.
pub fn render(md: &str, t: &Tokens, wrap: f32) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut job = LayoutJob { wrap: egui::text::TextWrapping { max_width: wrap, ..Default::default() }, ..Default::default() };
    let mut in_code: Option<(String, String)> = None;
    let body = fmt(BODY, t.text);
    let push_job = |blocks: &mut Vec<Block>, job: &mut LayoutJob| {
        if !job.text.is_empty() {
            let done = std::mem::replace(
                job,
                LayoutJob { wrap: egui::text::TextWrapping { max_width: wrap, ..Default::default() }, ..Default::default() },
            );
            blocks.push(Block::Text(done));
        }
    };
    for raw in md.lines() {
        let line = raw.trim_end();
        if let Some((lang, code)) = &mut in_code {
            if line.trim_start().starts_with("```") {
                blocks.push(Block::Code { lang: std::mem::take(lang), text: std::mem::take(code) });
                in_code = None;
            } else {
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(line);
            }
            continue;
        }
        let trimmed = line.trim_start();
        if let Some(lang) = trimmed.strip_prefix("```") {
            push_job(&mut blocks, &mut job);
            in_code = Some((lang.trim().to_string(), String::new()));
            continue;
        }
        if trimmed == "---" || trimmed == "***" {
            push_job(&mut blocks, &mut job);
            blocks.push(Block::Rule);
            continue;
        }
        let nl = |job: &mut LayoutJob| {
            if !job.text.is_empty() {
                job.append("\n", 0.0, fmt(BODY, t.text));
            }
        };
        if trimmed.is_empty() {
            push_job(&mut blocks, &mut job);
            continue;
        }
        let level = trimmed.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&level) && trimmed.chars().nth(level) == Some(' ') {
            push_job(&mut blocks, &mut job);
            let text = &trimmed[level + 1..];
            let color = t.ink(Ink::Primary);
            let mut f = fmt(if level <= 2 { BODY_HEADING } else { BODY_STRONG }, color);
            f.underline = if level == 1 { Stroke::new(1.0, style::alpha(color, 0.5)) } else { Stroke::NONE };
            inline(&mut job, text, &f, t);
            push_job(&mut blocks, &mut job);
            continue;
        }
        nl(&mut job);
        let indent = (line.len() - trimmed.len()) as f32 * 4.0;
        if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")).or_else(|| trimmed.strip_prefix("+ ")) {
            let mut bullet = fmt(BODY, t.ramp_ink[1]);
            bullet.line_height = None;
            job.append("• ", indent, bullet);
            inline(&mut job, rest, &body, t);
        } else if let Some(pos) = trimmed.find(". ").filter(|&p| p <= 3 && trimmed[..p].chars().all(|c| c.is_ascii_digit())) {
            job.append(&trimmed[..pos + 2], indent, fmt(BODY, t.ramp_ink[1]));
            inline(&mut job, &trimmed[pos + 2..], &body, t);
        } else if let Some(rest) = trimmed.strip_prefix("> ").or_else(|| trimmed.strip_prefix('>').filter(|r| r.is_empty())) {
            job.append("▍ ", indent, fmt(BODY, t.violet));
            let mut q = body.clone();
            q.color = t.text2;
            q.italics = true;
            inline(&mut job, rest, &q, t);
        } else if trimmed.starts_with('|') {
            let mut f = fmt(BODY, t.text2);
            if trimmed.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                f.color = t.border_strong;
            }
            job.append(trimmed, indent, f);
        } else {
            inline(&mut job, trimmed, &body, t);
        }
    }
    if let Some((lang, text)) = in_code {
        blocks.push(Block::Code { lang, text });
    }
    push_job(&mut blocks, &mut job);
    blocks
}
