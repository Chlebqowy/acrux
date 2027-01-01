//! Model-generated conversation titles: copied 1:1 from `agy-pocket/core/naron-core/src/title.rs`.
//! Default prompt, wire-level first-turn instruction, title cleanup, and a streaming tag filter
//! that strips `<conversation-title>...</conversation-title>` from the start of a model's first
//! reply without delaying normal text.

/// Default customisable instruction describing how the model should write a short title.
pub const DEFAULT_TITLE_PROMPT: &str = "Write a short title (2-5 words, plain text, no quotes or punctuation) for this conversation in the user's language.";

/// Opening tag expected at the start of the model's first reply when title generation is enabled.
pub const OPEN_TAG: &str = "<conversation-title>";

/// Closing tag matching [`OPEN_TAG`].
pub const CLOSE_TAG: &str = "</conversation-title>";

/// Longest title stored (matches `session_meta::MAX_TITLE`).
pub const MAX_TITLE_CHARS: usize = 80;

const INSTRUCTION_PREFIX: &str = "[Title] Before answering, output a conversation title on the very first line wrapped in <conversation-title>...</conversation-title>, then a blank line, then your normal reply. Instructions for the title: ";
const MAX_LEADING_WS_BYTES: usize = 32;
const MAX_TAG_BODY_BYTES: usize = 240;

/// Returns `custom` trimmed if non-empty, otherwise [`DEFAULT_TITLE_PROMPT`].
pub fn effective_prompt(custom: &str) -> &str {
    let trimmed = custom.trim();
    if trimmed.is_empty() {
        DEFAULT_TITLE_PROMPT
    } else {
        trimmed
    }
}

/// Normalises a user-edited prompt for persistence: stores `""` when blank or equal to the default
/// so future default improvements still apply when untouched.
pub fn normalize_prompt_for_storage(custom: &str) -> String {
    let trimmed = custom.trim();
    if trimmed.is_empty() || trimmed == DEFAULT_TITLE_PROMPT {
        String::new()
    } else {
        trimmed.to_owned()
    }
}

/// Builds the wire-level instruction prepended to a session's first user turn.
pub fn build_instruction(custom_prompt: &str) -> String {
    format!("{INSTRUCTION_PREFIX}{}", effective_prompt(custom_prompt))
}

/// Cleans a model-generated title: collapses whitespace, trims surrounding quotes/markdown
/// markers, and caps at [`MAX_TITLE_CHARS`] characters.
pub fn clean_title(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s = collapsed.as_str();
    loop {
        let next = s
            .trim()
            .trim_start_matches(['#', '*'])
            .trim_end_matches('*')
            .trim();
        let next = strip_matching_quotes(next);
        if next == s {
            break;
        }
        s = next;
    }
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect()
}

fn strip_matching_quotes(s: &str) -> &str {
    for (open, close) in [('"', '"'), ('\'', '\''), ('`', '`'), ('“', '”'), ('«', '»')] {
        if let Some(rest) = s.strip_prefix(open)
            && let Some(inner) = rest.strip_suffix(close)
        {
            return inner.trim();
        }
    }
    s
}

/// Strips injected `[Acrux runtime]` / `[Meissa runtime]` and `[Title] ...\n\n` prefixes
/// from a user prompt when keeping local/direct histories or backfilling native CLI logs.
pub fn strip_injected_instruction(text: &str) -> &str {
    let mut current = text;
    loop {
        if (current.starts_with(INSTRUCTION_PREFIX)
            || current.starts_with(crate::orbit::memory::PREFIX)
            || crate::orbit::runtime_env::is_runtime_note_prefix(current))
            && let Some(pos) = current.find("\n\n")
        {
            current = &current[pos + 2..];
            continue;
        }
        break;
    }
    current
}

/// Strips a leading `<conversation-title>...</conversation-title>` tag from a complete assistant
/// message, returning `(extracted_title, cleaned_body)`.
pub fn strip_leading_tag(text: &str) -> (Option<String>, &str) {
    let trimmed = text.trim_start();
    if trimmed.len() >= OPEN_TAG.len()
        && trimmed.as_bytes()[..OPEN_TAG.len()].eq_ignore_ascii_case(OPEN_TAG.as_bytes())
    {
        let after_open = &trimmed[OPEN_TAG.len()..];
        if let Some(close_pos) = find_ascii_ci(after_open, CLOSE_TAG) {
            let title = clean_title(&after_open[..close_pos]);
            let rest = after_open[close_pos + CLOSE_TAG.len()..].trim_start();
            return ((!title.is_empty()).then_some(title), rest);
        }
    }
    (None, text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum FilterState {
    #[default]
    Pending,
    TrimLeading,
    Done,
}

/// Output of feeding one streamed assistant text chunk into [`TitleFilter`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TitleChunk {
    /// Clean assistant text to display and persist (may be empty while buffering the tag).
    pub text: String,
    /// Extracted and cleaned conversation title, returned at most once.
    pub title: Option<String>,
}

/// Streaming filter that extracts and removes a leading
/// `<conversation-title>...</conversation-title>` tag from the first assistant reply of a turn.
#[derive(Debug, Clone, Default)]
pub struct TitleFilter {
    state: FilterState,
    buf: String,
}

impl TitleFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, chunk: &str) -> TitleChunk {
        if chunk.is_empty() {
            return TitleChunk::default();
        }
        match self.state {
            FilterState::Done => TitleChunk {
                text: chunk.to_owned(),
                title: None,
            },
            FilterState::TrimLeading => {
                let trimmed = chunk.trim_start();
                if trimmed.is_empty() {
                    TitleChunk::default()
                } else {
                    self.state = FilterState::Done;
                    TitleChunk {
                        text: trimmed.to_owned(),
                        title: None,
                    }
                }
            }
            FilterState::Pending => {
                self.buf.push_str(chunk);
                let ws_len = self.buf.len() - self.buf.trim_start().len();
                let trimmed = &self.buf[ws_len..];
                if trimmed.is_empty() {
                    if self.buf.len() > MAX_LEADING_WS_BYTES {
                        self.state = FilterState::Done;
                        return TitleChunk {
                            text: std::mem::take(&mut self.buf),
                            title: None,
                        };
                    }
                    return TitleChunk::default();
                }

                if trimmed.len() < OPEN_TAG.len() {
                    if trimmed.is_ascii()
                        && OPEN_TAG.as_bytes()[..trimmed.len()]
                            .eq_ignore_ascii_case(trimmed.as_bytes())
                    {
                        return TitleChunk::default();
                    }
                    self.state = FilterState::Done;
                    return TitleChunk {
                        text: std::mem::take(&mut self.buf),
                        title: None,
                    };
                }

                if !trimmed.as_bytes()[..OPEN_TAG.len()].eq_ignore_ascii_case(OPEN_TAG.as_bytes()) {
                    self.state = FilterState::Done;
                    return TitleChunk {
                        text: std::mem::take(&mut self.buf),
                        title: None,
                    };
                }

                let after_open = &trimmed[OPEN_TAG.len()..];
                if let Some(close_pos) = find_ascii_ci(after_open, CLOSE_TAG) {
                    let title = clean_title(&after_open[..close_pos]);
                    let title = (!title.is_empty()).then_some(title);
                    let rest = after_open[close_pos + CLOSE_TAG.len()..].trim_start();
                    let text = if rest.is_empty() {
                        self.state = FilterState::TrimLeading;
                        String::new()
                    } else {
                        self.state = FilterState::Done;
                        rest.to_owned()
                    };
                    self.buf.clear();
                    return TitleChunk { text, title };
                }

                if after_open.len() > MAX_TAG_BODY_BYTES || after_open.contains("\n\n") {
                    self.state = FilterState::Done;
                    return TitleChunk {
                        text: std::mem::take(&mut self.buf),
                        title: None,
                    };
                }

                TitleChunk::default()
            }
        }
    }

    /// Flushes any buffered text when the turn ends before a decision was reached.
    pub fn finish(&mut self) -> String {
        self.state = FilterState::Done;
        std::mem::take(&mut self.buf)
    }
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return None;
    }
    hb.windows(nb.len())
        .position(|w| w.eq_ignore_ascii_case(nb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_title_across_small_chunks() {
        let mut f = TitleFilter::new();
        let pieces = [
            " ",
            "<conv",
            "ersation-title>",
            "Fix ",
            "sidebar layout",
            "</conver",
            "sation-title>",
            "\n",
            "\n",
            "Sure, ",
            "let's check it.",
        ];
        let mut out = String::new();
        let mut found = None;
        for p in pieces {
            let res = f.push(p);
            out.push_str(&res.text);
            if res.title.is_some() {
                assert!(found.is_none());
                found = res.title;
            }
        }
        out.push_str(&f.finish());
        assert_eq!(found.as_deref(), Some("Fix sidebar layout"));
        assert_eq!(out, "Sure, let's check it.");
    }

    #[test]
    fn passes_through_normal_text_without_delay() {
        let mut f = TitleFilter::new();
        let first = f.push("Hello!");
        assert_eq!(first.title, None);
        assert_eq!(first.text, "Hello!");
        let second = f.push(" <conversation-title>Later</conversation-title>");
        assert_eq!(second.title, None);
        assert_eq!(second.text, " <conversation-title>Later</conversation-title>");
    }

    #[test]
    fn handles_utf8_and_quotes_in_title() {
        let mut f = TitleFilter::new();
        let res = f.push("<Conversation-Title> \"Naprawa błędu 🚀\" </Conversation-Title>\n\nCześć!");
        assert_eq!(res.title.as_deref(), Some("Naprawa błędu 🚀"));
        assert_eq!(res.text, "Cześć!");
    }

    #[test]
    fn flushes_unclosed_tag_on_finish_or_double_newline() {
        let mut f = TitleFilter::new();
        assert_eq!(f.push("<conversation-title>Oops").text, "");
        assert_eq!(f.finish(), "<conversation-title>Oops");

        let mut f2 = TitleFilter::new();
        let res = f2.push("<conversation-title>Forgot close\n\nActual reply");
        assert_eq!(res.title, None);
        assert_eq!(res.text, "<conversation-title>Forgot close\n\nActual reply");
    }

    #[test]
    fn strip_injected_instruction_recovers_user_prompt() {
        let wire = format!("{}\n\nHow do I sort a Vec?", build_instruction(""));
        assert_eq!(strip_injected_instruction(&wire), "How do I sort a Vec?");
        let meissa_wire = format!(
            "[Meissa runtime] You are running inside Meissa.\n\n{}\n\nHow do I sort a Vec?",
            build_instruction("")
        );
        assert_eq!(strip_injected_instruction(&meissa_wire), "How do I sort a Vec?");
        assert_eq!(strip_injected_instruction("Plain prompt"), "Plain prompt");
    }

    #[test]
    fn normalize_prompt_roundtrip() {
        assert_eq!(normalize_prompt_for_storage(""), "");
        assert_eq!(normalize_prompt_for_storage(DEFAULT_TITLE_PROMPT), "");
        assert_eq!(
            normalize_prompt_for_storage("  Short Polish title  "),
            "Short Polish title"
        );
    }
}
