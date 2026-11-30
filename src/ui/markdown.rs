//! Streaming markdown -> egui text, following Orbit Deck's `markdown.rs` rules (headings, lists,
//! quotes, inline code, bold/italic, fenced blocks). Code blocks are shown as plain monospace
//! text for now: the code viewer (highlighting, copy, collapse) comes later.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Stroke};

use super::style::{self, Tokens};

/// One rendered block: a paragraph-like text job, or a code block.
pub enum Block {
    Text(LayoutJob),
    Code { lang: String, text: String },
    Rule,
}

fn fmt(color: Color32, size: f32) -> TextFormat {
    TextFormat { font_id: FontId::monospace(size), color, ..Default::default() }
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
                let mut f = base.clone();
                f.color = t.accent_strong;
                f.background = style::alpha(t.code, 0.9);
                job.append(&code, 0.0, f);
                i += end + 2;
                continue;
            }
        if c == '*' && chars.get(i + 1) == Some(&'*')
            && let Some(end) = find(&chars, i + 2, "**") {
                flush(job, &mut buf, base);
                let inner: String = chars[i + 2..end].iter().collect();
                let mut f = base.clone();
                f.color = t.text;
                // Bold: a faint underline-free emphasis via brighter colour (one font weight).
                f.font_id = FontId::monospace(base.font_id.size);
                f.color = brighten(base.color);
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

fn brighten(c: Color32) -> Color32 {
    c.lerp_to_gamma(Color32::WHITE, 0.35)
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
    let body = fmt(t.text, style::T_BODY);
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
                job.append("\n", 0.0, fmt(t.text, style::T_BODY));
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
            let color = match level {
                1 => t.accent_strong,
                2 => t.ramp_ink[1],
                _ => t.blue,
            };
            let size = if level <= 2 { style::T_TITLE } else { style::T_BODY };
            let mut f = fmt(color, size);
            f.underline = if level == 1 { Stroke::new(1.0, style::alpha(color, 0.5)) } else { Stroke::NONE };
            inline(&mut job, text, &f, t);
            push_job(&mut blocks, &mut job);
            continue;
        }
        nl(&mut job);
        let indent = (line.len() - trimmed.len()) as f32 * 4.0;
        if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")).or_else(|| trimmed.strip_prefix("+ ")) {
            let mut bullet = fmt(t.ramp_ink[1], style::T_BODY);
            bullet.line_height = None;
            job.append("• ", indent, bullet);
            inline(&mut job, rest, &body, t);
        } else if let Some(pos) = trimmed.find(". ").filter(|&p| p <= 3 && trimmed[..p].chars().all(|c| c.is_ascii_digit())) {
            job.append(&trimmed[..pos + 2], indent, fmt(t.ramp_ink[1], style::T_BODY));
            inline(&mut job, &trimmed[pos + 2..], &body, t);
        } else if let Some(rest) = trimmed.strip_prefix("> ").or_else(|| trimmed.strip_prefix('>').filter(|r| r.is_empty())) {
            job.append("▍ ", indent, fmt(t.violet, style::T_BODY));
            let mut q = body.clone();
            q.color = t.text2;
            q.italics = true;
            inline(&mut job, rest, &q, t);
        } else if trimmed.starts_with('|') {
            let mut f = fmt(t.text2, style::T_BODY);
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
