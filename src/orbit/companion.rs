//! The `/pet` companion's comments. They ride on a normal turn: now and then one prompt carries a
//! short instruction, and the agent ends its reply with `<pet-comment>…</pet-comment>` on a line
//! of its own. [`CommentFilter`] takes that line out of the reply before it is shown, saved or
//! mirrored to a phone. There are no separate agent requests.

use std::borrow::Cow;
use std::sync::Mutex;

pub const OPEN_TAG: &str = "<pet-comment>";
pub const CLOSE_TAG: &str = "</pet-comment>";
const FENCE: &str = "```";
const MAX_TAG_BODY_BYTES: usize = 600;
const MAX_COMMENT_CHARS: usize = 140;

/// The instruction waiting for the next prompt of any tab: there is one companion for all of them.
static REQUEST: Mutex<Option<String>> = Mutex::new(None);

fn request() -> std::sync::MutexGuard<'static, Option<String>> {
    REQUEST.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Asks for a comment with the next prompt.
pub fn offer(instruction: String) {
    *request() = Some(instruction);
}

/// Takes the waiting instruction: by the prompt that carries it, or to withdraw it.
pub fn take() -> Option<String> {
    request().take()
}

pub fn is_waiting() -> bool {
    request().is_some()
}

/// The wire instruction. The `[Acrux runtime]` prefix and the single paragraph are what
/// [`super::title::strip_injected_instruction`] removes from histories.
/// `language` is whatever the user typed ("Polish", "pirate English"); blank follows the
/// conversation.
pub fn build_instruction(name: &str, character: &str, language: &str) -> String {
    let language = one_line(language).replace(['<', '>'], "");
    let language = if language.is_empty() {
        "the user's language".to_owned()
    } else {
        format!("this language, whatever the conversation uses: {language}")
    };
    let name = one_line(name).replace(['<', '>'], "");
    let character = one_line(character);
    format!(
        "[Acrux runtime] {name}, the user's small star companion in Acrux, may say something this time. Once your entire reply is finished, add one last line of its own: {OPEN_TAG}...{CLOSE_TAG} with one short sentence (at most 100 characters, plain text) in {name}'s voice, specific to what you just worked on, written in {language}. Acrux shows it in a speech bubble outside the chat. Don't mention it, don't let it change your work or reply, never put secrets or private data in it, and leave it out if the reply has to follow an exact format. Let the character below show in the tone, without naming its traits, quirks or mood. {name}'s character: {character}"
    )
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean(raw: &str) -> String {
    let line = one_line(raw);
    let line = line.trim_matches(['"', '*', '_', '`', '“', '”']).trim();
    if line.chars().count() <= MAX_COMMENT_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(MAX_COMMENT_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Removes comment lines from streamed text. A tag counts only at the start of a line outside a
/// code fence, so replies that talk about the tag keep it. Text is held back only while it could
/// still turn into a tag.
#[derive(Debug, Clone)]
pub struct CommentFilter {
    buf: String,
    line_start: bool,
    fenced: bool,
}

impl Default for CommentFilter {
    fn default() -> Self {
        Self { buf: String::new(), line_start: true, fenced: false }
    }
}

impl CommentFilter {
    /// The next chunk starts a separate message (after a tool call, or with whole messages).
    /// Returns text that was still held back.
    pub fn new_message(&mut self) -> String {
        std::mem::take(self).buf
    }

    /// Returns the text to show and the comment, if one was completed.
    pub fn push(&mut self, chunk: &str) -> (String, Option<String>) {
        self.buf.push_str(chunk);
        let (mut out, mut comment) = (String::new(), None);
        while !self.buf.is_empty() {
            if self.line_start {
                let line = self.buf.trim_start_matches([' ', '\t']);
                if !self.fenced && let Some(body) = line.strip_prefix(OPEN_TAG) {
                    let end = body.find(CLOSE_TAG);
                    let inside = &body[..end.unwrap_or(body.len())];
                    let valid = inside.len() <= MAX_TAG_BODY_BYTES && !inside.contains("\n\n");
                    if let Some(end) = end.filter(|_| valid) {
                        let text = clean(inside);
                        if !text.is_empty() {
                            comment = Some(text);
                        }
                        self.buf = body[end + CLOSE_TAG.len()..].to_owned();
                        continue;
                    }
                    if valid {
                        break;
                    }
                } else if (!self.fenced && OPEN_TAG.starts_with(line)) || FENCE.starts_with(line) {
                    break;
                }
                if line.starts_with(FENCE) {
                    self.fenced = !self.fenced;
                }
                self.line_start = false;
            }
            let end = self.buf.find('\n').map_or(self.buf.len(), |at| at + 1);
            self.line_start = self.buf[..end].ends_with('\n');
            out.extend(self.buf.drain(..end));
        }
        (out, comment)
    }
}

/// A complete message without its comment line.
pub fn strip(text: &str) -> Cow<'_, str> {
    if !text.contains(OPEN_TAG) {
        return Cow::Borrowed(text);
    }
    let mut filter = CommentFilter::default();
    let (mut out, _) = filter.push(text);
    out.push_str(&filter.new_message());
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every way of cutting `text` in two, and one character at a time.
    fn run(text: &str) -> (String, Option<String>) {
        let feed = |parts: &[&str]| {
            let mut filter = CommentFilter::default();
            let (mut out, mut comment) = (String::new(), None);
            for part in parts {
                let (text, found) = filter.push(part);
                out += &text;
                comment = found.or(comment);
            }
            out += &filter.new_message();
            (out, comment)
        };
        let whole = feed(&[text]);
        for (at, _) in text.char_indices() {
            assert_eq!(feed(&[&text[..at], &text[at..]]), whole, "cut at {at}");
        }
        let chars: Vec<String> = text.chars().map(String::from).collect();
        assert_eq!(feed(&chars.iter().map(String::as_str).collect::<Vec<_>>()), whole);
        assert_eq!(strip(text), whole.0);
        whole
    }

    #[test]
    fn takes_the_comment_out_however_it_is_streamed() {
        let (text, comment) = run("Fixed ż.\n\n<pet-comment> \"Shiny  parser!\" </pet-comment>\n");
        assert_eq!((text.trim_end(), comment.as_deref()), ("Fixed ż.", Some("Shiny parser!")));
        assert_eq!(run("<pet-comment>Hi</pet-comment>"), (String::new(), Some("Hi".into())));
        assert_eq!(run("a\n<pet-comment></pet-comment>").1, None);
    }

    #[test]
    fn leaves_everything_else_alone() {
        for text in [
            "Plain\ntext <b>\n<p>x</p>\n  indented\n\n",
            "The `<pet-comment>x</pet-comment>` tag",
            "```xml\n<pet-comment>x</pet-comment>\n```\ndone",
            "Never closed\n<pet-comment>oops",
            "Broken\n<pet-comment>oops\n\nmore </pet-comment>",
        ] {
            assert_eq!(run(text), (text.to_owned(), None));
        }
    }

    #[test]
    fn a_long_comment_is_cut_and_a_new_message_starts_a_line() {
        let long = format!("<pet-comment>{}</pet-comment>", "ab ".repeat(100));
        assert!(run(&long).1.unwrap().chars().count() <= MAX_COMMENT_CHARS);
        let mut filter = CommentFilter::default();
        filter.push("Let me check.");
        filter.new_message();
        assert_eq!(filter.push("<pet-comment>Ok</pet-comment>").1.as_deref(), Some("Ok"));
    }

    #[test]
    fn the_instruction_disappears_from_histories() {
        let wire = format!("{}\n\nHello", build_instruction("P\n\nip<", "Curious.\n\nShy.", " Pol\n\nish "));
        assert!(wire.contains(": Pol ish."));
        assert_eq!(super::super::title::strip_injected_instruction(&wire), "Hello");
    }
}
