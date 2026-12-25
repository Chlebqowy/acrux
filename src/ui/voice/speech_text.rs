//! Turns a reply's markdown into sentences a speech engine can read, while it still streams.
//! Code blocks are left out; links, paths and marks are read the way a person would say them.
//! Acrux keeps the same file (`src/ui/voice/speech_text.rs`): change both.

/// How far one message has been read.
#[derive(Debug, Clone, Default)]
pub struct SpeechText {
    at: usize,
    /// The marker that closes the code block `at` is in.
    fence: Option<String>,
}

/// Longer pieces are cut at a space: engines limit what they take at once.
const MAX_PIECE: usize = 600;

impl SpeechText {
    /// Everything so far counts as read.
    pub fn skip(&mut self, source: &str) {
        self.fence = None;
        self.at = 0;
        // Finds out whether the text ends inside a code block.
        while self.next(source, false).is_some() {}
        self.at = source.len();
    }

    /// The next sentence of `source`, which only ever grows; `done` when it won't any more.
    pub fn next(&mut self, source: &str, done: bool) -> Option<String> {
        if !source.is_char_boundary(self.at) {
            self.at = source.len(); // Another text: nothing sensible is left to read.
        }
        while self.at < source.len() {
            let rest = &source[self.at..];
            let line_start = self.at == 0 || source.as_bytes()[self.at - 1] == b'\n';
            let (line, whole) = match rest.find('\n') {
                Some(end) => (&rest[..end], true),
                None => (rest, done),
            };
            let after_line = (self.at + line.len() + 1).min(source.len());
            if line_start {
                let trimmed = line.trim_start();
                if let Some(close) = &self.fence {
                    if !whole {
                        return None;
                    }
                    if trimmed.starts_with(close.as_str()) {
                        self.fence = None;
                    }
                    self.at = after_line;
                    continue;
                }
                // The first characters decide what a line is.
                if !whole && (trimmed.len() < 4 || trimmed.starts_with(['|', '`', '~'])) {
                    return None;
                }
                if let Some(mark) = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m)) {
                    self.fence = Some(mark.to_owned());
                    self.at = after_line;
                    continue;
                }
            }
            let (piece, next) = match sentence_end(line) {
                Some(end) => (&line[..end], self.at + end),
                None if whole => (line, after_line),
                None => return None,
            };
            self.at = next;
            let spoken = speakable(piece);
            if !spoken.is_empty() {
                return Some(spoken);
            }
        }
        None
    }
}

/// Where the first sentence of `line` ends, if more follows it. Marks inside code, links or
/// a list number ("1. First") don't end one.
fn sentence_end(line: &str) -> Option<usize> {
    let mut code = false;
    let mut brackets = 0i32;
    let mut last_space = None;
    let mut words = 0;
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '`' => code = !code,
            '[' | '(' if !code => brackets += 1,
            ']' | ')' if !code => brackets = (brackets - 1).max(0),
            ' ' if !code => {
                last_space = Some(i + 1);
                words += 1;
            }
            _ => {}
        }
        let end = i + c.len_utf8();
        let ends = matches!(c, '.' | '!' | '?' | '…' | ':')
            && chars.peek().is_some_and(|(_, next)| next.is_whitespace())
            && !(words == 0 && line[..i].bytes().all(|b| b.is_ascii_digit()))
            && !["e.g", "i.e", "etc", "vs", "Mr", "Mrs", "Dr"].iter().any(|a| line[..i].ends_with(a));
        if (ends && !code && brackets == 0) || matches!(c, '。' | '！' | '？') {
            return Some(end);
        }
        if end >= MAX_PIECE {
            return last_space.or(Some(end));
        }
    }
    None
}

/// One line (or a part of it) of markdown as it is said.
pub fn speakable(line: &str) -> String {
    let mut s = line.trim();
    s = s.trim_start_matches('#').trim_start_matches(['>', ' ']);
    for bullet in ["- ", "* ", "+ "] {
        s = s.strip_prefix(bullet).unwrap_or(s);
    }
    for task in ["[ ] ", "[x] ", "[X] "] {
        s = s.strip_prefix(task).unwrap_or(s);
    }
    if s.starts_with('|') {
        let cells = s.trim_matches('|').split('|').map(str::trim);
        if cells.clone().all(|c| c.bytes().all(|b| matches!(b, b'-' | b':' | b' '))) {
            return String::new();
        }
        return cells.map(inline).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(", ");
    }
    inline(s)
}

fn inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        // [text](target) and ![text](target)
        let link = rest.strip_prefix('!').unwrap_or(rest);
        if let Some(inner) = link.strip_prefix('[')
            && let Some(mid) = inner.find("](")
            && let Some(end) = inner[mid..].find(')')
        {
            out.push_str(&inline(&inner[..mid]));
            rest = &inner[mid + end + 1..];
            continue;
        }
        if let Some(code) = rest.strip_prefix('`') {
            let code = code.trim_start_matches('`');
            let end = code.find('`').unwrap_or(code.len());
            out.push_str(name_of(&code[..end]));
            rest = code[end..].trim_start_matches('`');
            continue;
        }
        if rest.starts_with("https://") || rest.starts_with("http://") {
            let end = rest.find(|c: char| c.is_whitespace() || matches!(c, ')' | '>' | '"' | '*')).unwrap_or(rest.len());
            let host = rest[..end].split('/').nth(2).unwrap_or_default();
            out.push_str(host.trim_start_matches("www.").trim_end_matches(['.', ',', ':', ';']));
            rest = &rest[end..];
            continue;
        }
        // <br>, </b>, <https://…> (its address is read above)
        if c == '<' && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            if !rest[1..].starts_with("http")
                && let Some(end) = rest.find('>')
            {
                out.push(' ');
                rest = &rest[end + 1..];
                continue;
            }
            rest = &rest[1..];
            continue;
        }
        let before = out.chars().next_back();
        rest = &rest[c.len_utf8()..];
        let inside_word = before.is_some_and(char::is_alphanumeric) && rest.starts_with(char::is_alphanumeric);
        match c {
            '*' | '~' | '>' if !(before == Some(' ') && rest.starts_with(' ')) => {}
            '_' if !inside_word => {}
            '_' => out.push(' '),
            '→' | '⇒' => out.push_str("to"),
            _ if silent(c) => {}
            _ => out.push(c),
        }
    }
    let words: Vec<&str> = out.split_whitespace().map(name_of).collect();
    let text = words.join(" ");
    // Rules, lone marks: nothing to say.
    if text.chars().any(char::is_alphanumeric) { text } else { String::new() }
}

/// The last part of a path ("src/ui/mod.rs" is said as "mod.rs"); other text unchanged.
fn name_of(word: &str) -> &str {
    let path = word.trim_end_matches(['/', '.', ',', ':', ';']);
    let is_path = !path.contains(' ') && (path.matches('/').count() > 1 || path.starts_with(['/', '~']) || (path.contains('/') && path.contains('.')));
    match path.rfind('/') {
        Some(i) if is_path && i + 1 < path.len() => &word[i + 1..],
        _ => word,
    }
}

/// Emoji, their joiners and box drawing.
fn silent(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2190..=0x21FF | 0x2300..=0x23FF | 0x2500..=0x27BF | 0x2B00..=0x2BFF | 0xFE00..=0xFE0F | 0x200B..=0x200D | 0xE0000..=0xE007F)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        let mut speech = SpeechText::default();
        std::iter::from_fn(|| speech.next(source, true)).collect()
    }

    #[test]
    fn reads_markdown_as_sentences_without_code() {
        let text = "## Done\n\nI **fixed** the `bug` in [the parser](src/parse.rs). Now _all_ tests pass! See https://www.example.com/a/b.\n\n```rust\nfn main() {}\n```\n\n- [x] Edited `src/ui/mod.rs`\n- snake_case stays readable 🎉\n\n---\n1. First. Second";
        assert_eq!(
            all(text),
            ["Done", "I fixed the bug in the parser.", "Now all tests pass!", "See example.com", "Edited mod.rs", "snake case stays readable", "1. First.", "Second"]
        );
    }

    #[test]
    fn reads_tables_and_drops_their_rules() {
        assert_eq!(all("| Name | Size |\n|---|:-:|\n| core | 3 MB |"), ["Name, Size", "core, 3 MB"]);
        assert_eq!(all("2 * 3 = 6, a <b>bold</b> x"), ["2 * 3 = 6, a bold x"]);
    }

    #[test]
    fn streamed_text_reads_the_same_however_it_arrives() {
        let text = "Hello there. This is e.g. a `list.first()` test: ok\n```sh\nls. Then\n```\nAfter the code. The end";
        let whole = all(text);
        assert_eq!(whole, ["Hello there.", "This is e.g. a list.first() test:", "ok", "After the code.", "The end"]);
        for step in [1, 3, 7] {
            let mut speech = SpeechText::default();
            let mut got = Vec::new();
            let mut end = 0;
            while end < text.len() {
                end = (end + step).min(text.len());
                while let Some(s) = speech.next(&text[..end], false) {
                    got.push(s);
                }
            }
            got.extend(std::iter::from_fn(|| speech.next(text, true)));
            assert_eq!(got, whole, "step {step}");
        }
    }

    #[test]
    fn skipping_remembers_an_open_code_block() {
        let mut speech = SpeechText::default();
        let start = "Old text.\n```\ncode\n";
        speech.skip(start);
        let text = format!("{start}more code. Really\n```\nNew text.");
        assert_eq!(speech.next(&text, true).as_deref(), Some("New text."));
        assert_eq!(speech.next(&text, true), None);
        // A shorter, different text neither panics nor repeats itself.
        assert_eq!(speech.next("żółw", true), None);
    }

    #[test]
    fn long_text_is_cut_at_a_space() {
        let pieces = all(&"word ".repeat(400));
        assert!(pieces.len() >= 3 && pieces.iter().all(|p| p.len() <= MAX_PIECE));
        assert_eq!(pieces.join(" ").split(' ').count(), 400);
    }
}
