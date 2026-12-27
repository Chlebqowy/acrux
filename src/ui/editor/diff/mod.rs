//! Diff viewer mode (`EditorMode::Diff`), ported 1:1 from Orbit mobile
//! (`agy-pocket/android-egui/src/editor/diff/mod.rs`), with the two sides tiled vertically
//! (old on top, new on bottom) like mobile.
//!
//! Diff engine and row layout are adapted from `fastframe-ui-diff` (MIT License) + `similar`.

pub mod document;
pub(crate) mod embed;
pub(super) mod view;

mod pair;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::Path;

use egui::{Color32, Vec2};
use syntect::easy::HighlightLines;

use super::hex::MAX_HEX_BYTES;
use super::highlight::{leaf_name, syntax_set, theme_set};
use document::{DiffDocument, DiffLayout};

const MAX_HIGHLIGHT_LINES: usize = 4000;

/// What the open file's current draft is compared against.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DiffSource {
    /// Git `HEAD` when available, otherwise the last saved text.
    #[default]
    Auto,
    /// Explicitly the last saved text (useful when git `HEAD` is also available).
    Saved,
    /// Another file loaded for comparison.
    File(String),
    /// Two explicit revision snapshots (e.g. a commit opened from the Git tab).
    Commit { old_label: String, new_label: String },
}

/// Syntax-highlighted byte spans for one line.
pub(super) type LineSpans = Vec<(Color32, Range<usize>)>;

/// Cached syntax colours for every line of one side (`old` or `new`).
#[derive(Debug, Clone)]
struct SyntaxCache {
    key: u64,
    old_spans: Vec<LineSpans>,
    new_spans: Vec<LineSpans>,
}

/// Persistent state of a pane's Diff viewer mode.
#[derive(Debug, Default)]
pub struct DiffState {
    pub picker_open: bool,
    pub pair_reply: Option<crate::orbit::remote::link::Reply>,
    pub paths: [String; 2],
    pub revisions: [String; 2],
    pending_pair: Option<([String; 2], String)>,
    pub source: DiffSource,
    /// Another file's loaded text when `source == DiffSource::File(..)`.
    pub compare_path: Option<String>,
    pub compare_text: Option<String>,
    pub compare_error: Option<String>,
    /// Explicit `(old, new)` texts when `source == DiffSource::Commit { .. }`.
    pub commit_old: Option<String>,
    pub commit_new: Option<String>,
    /// Cached diff document and key `(old_hash, new_hash)` so diffing never runs per frame.
    doc_key: (u64, u64),
    pub doc: Option<DiffDocument>,
    /// Cached syntax highlighting spans for the cached document.
    syntax: Option<SyntaxCache>,
    /// Synchronized scroll offset `(x, y)` shared between the left and right tiles.
    pub scroll: Vec2,
    /// Pending target row to scroll into view (e.g. from Prev/Next hunk).
    pub scroll_to_row: Option<usize>,
    /// Active hunk index for Prev/Next hunk stepping.
    pub current_hunk: Option<usize>,
}

impl Clone for DiffState {
    fn clone(&self) -> Self {
        Self {
            source: self.source.clone(),
            compare_path: self.compare_path.clone(),
            compare_text: self.compare_text.clone(),
            compare_error: self.compare_error.clone(),
            commit_old: self.commit_old.clone(),
            commit_new: self.commit_new.clone(),
            ..Default::default()
        }
    }
}

impl DiffState {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Loads an explicit commit `(old, new)` pair for viewing in Diff mode.
    pub fn set_commit_diff(
        &mut self,
        old_label: String,
        new_label: String,
        old_text: String,
        new_text: String,
    ) {
        self.compare_error = None;
        self.commit_old = Some(old_text);
        self.commit_new = Some(new_text);
        self.source = DiffSource::Commit { old_label, new_label };
        self.scroll = Vec2::ZERO;
        self.scroll_to_row = None;
        self.current_hunk = None;
    }

    /// Resolves which baseline label and text to compare `draft` against.
    pub fn resolve_baseline<'a>(
        &'a self,
        git_baseline: Option<&'a str>,
        saved_content: &'a str,
    ) -> (String, &'a str) {
        match &self.source {
            DiffSource::Auto => match git_baseline {
                Some(head) => ("HEAD".into(), head),
                None => ("Saved".into(), saved_content),
            },
            DiffSource::Saved => ("Saved".into(), saved_content),
            DiffSource::File(path) => {
                let label = leaf_name(path).to_owned();
                let text = self.compare_text.as_deref().unwrap_or("");
                (label, text)
            }
            DiffSource::Commit { old_label, .. } => {
                (old_label.clone(), self.commit_old.as_deref().unwrap_or(""))
            }
        }
    }

    /// Loads a local file from disk as the comparison baseline.
    pub fn load_local_compare(&mut self, path: &Path) -> Result<(), String> {
        let path_str = path.to_str().ok_or(super::INVALID_PATH)?.to_owned();
        let (bytes, _) =
            crate::file_io::read(path, MAX_HEX_BYTES as u64).map_err(|e| format!("Could not read compare file: {e}"))?;
        let text = String::from_utf8(bytes)
            .ok()
            .filter(|t| !t.contains('\0'))
            .ok_or_else(|| "Cannot diff against a binary file.".to_owned())?;
        let normalized = text.replace("\r\n", "\n");
        self.compare_path = Some(path_str.clone());
        self.compare_text = Some(normalized);
        self.compare_error = None;
        self.source = DiffSource::File(path_str);
        self.scroll = Vec2::ZERO;
        self.current_hunk = None;
        Ok(())
    }

    /// Applies a remotely fetched comparison file's text.
    pub fn apply_remote_compare(&mut self, path: String, text: String) {
        let normalized = text.replace("\r\n", "\n");
        self.compare_path = Some(path.clone());
        self.compare_text = Some(normalized);
        self.compare_error = None;
        self.source = DiffSource::File(path);
        self.scroll = Vec2::ZERO;
        self.current_hunk = None;
    }

    /// Rebuilds the cached [`DiffDocument`] when either side changes.
    pub fn ensure_document(&mut self, old: &str, new: &str) -> &mut DiffDocument {
        let key = (hash_str(old), hash_str(new));
        let same = self.doc.as_ref().is_some_and(|d| {
            self.doc_key == key && d.old_text() == old && d.new_text() == new
        });
        if !same {
            self.doc = Some(DiffDocument::new(old, new));
            self.doc_key = key;
            self.syntax = None;
            self.current_hunk = None;
        }
        self.doc.as_mut().expect("DiffDocument initialized above")
    }

    /// Ensures syntax spans are cached for the current document, filetype and theme polarity.
    pub(super) fn ensure_syntax(&mut self, file_path: &str, dark: bool) -> (&[LineSpans], &[LineSpans]) {
        let mut h = DefaultHasher::new();
        (self.doc_key, file_path, dark).hash(&mut h);
        let key = h.finish();
        if self.syntax.as_ref().is_none_or(|c| c.key != key) {
            let (old_spans, new_spans) = match &self.doc {
                Some(doc) => (
                    highlight_lines(doc.old_text(), file_path, dark),
                    highlight_lines(doc.new_text(), file_path, dark),
                ),
                None => (Vec::new(), Vec::new()),
            };
            self.syntax = Some(SyntaxCache {
                key,
                old_spans,
                new_spans,
            });
        }
        let cache = self.syntax.as_ref().expect("SyntaxCache initialized above");
        (&cache.old_spans, &cache.new_spans)
    }

    /// Steps to the next (`forward == true`) or previous hunk in the side-by-side layout.
    pub fn step_hunk(&mut self, forward: bool) -> bool {
        let Some(doc) = &self.doc else { return false };
        let hunks = doc.hunk_starts(DiffLayout::SideBySide);
        if hunks.is_empty() {
            return false;
        }
        let next_idx = match (self.current_hunk, forward) {
            (None, true) => 0,
            (None, false) => hunks.len() - 1,
            (Some(i), true) => (i + 1) % hunks.len(),
            (Some(i), false) => (i + hunks.len() - 1) % hunks.len(),
        };
        self.current_hunk = Some(next_idx);
        self.scroll_to_row = Some(hunks[next_idx]);
        true
    }
}

fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Computes per-line `(color, byte_range)` spans for `text` using `syntect` (capped at
/// [`MAX_HIGHLIGHT_LINES`]).
fn highlight_lines(text: &str, path: &str, dark: bool) -> Vec<LineSpans> {
    let ss = syntax_set();
    let ts = theme_set();
    let theme_name = if !dark { "InspiredGitHub" } else { "base16-ocean.dark" };
    let theme = ts
        .themes
        .get(theme_name)
        .or_else(|| ts.themes.values().next())
        .expect("syntect default themes");
    let ext = path.rsplit('.').next().unwrap_or("");
    let syntax = ss
        .find_syntax_by_extension(ext)
        .or_else(|| ss.find_syntax_by_token(leaf_name(path)))
        .unwrap_or_else(|| ss.find_syntax_plain_text());
    let mut hl = HighlightLines::new(syntax, theme);
    let ranges = document::line_ranges(text);
    let mut out = Vec::with_capacity(ranges.len().min(MAX_HIGHLIGHT_LINES));
    for (idx, range) in ranges.iter().enumerate() {
        if idx >= MAX_HIGHLIGHT_LINES {
            break;
        }
        let line = &text[range.clone()];
        let mut spans = Vec::new();
        let mut with_nl = String::with_capacity(line.len() + 1);
        with_nl.push_str(line);
        with_nl.push('\n');
        if let Ok(tokens) = hl.highlight_line(&with_nl, ss) {
            let mut offset = 0usize;
            for (style, piece) in tokens {
                let trimmed = piece.strip_suffix('\n').unwrap_or(piece);
                if !trimmed.is_empty() {
                    let color = Color32::from_rgb(
                        style.foreground.r,
                        style.foreground.g,
                        style.foreground.b,
                    );
                    let end = (offset + trimmed.len()).min(line.len());
                    if end > offset {
                        spans.push((color, offset..end));
                    }
                    offset = end;
                }
            }
        }
        out.push(spans);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_baseline_prefers_git_head_then_saved_or_explicit_file() {
        let mut st = DiffState::default();
        assert_eq!(st.resolve_baseline(Some("head"), "saved"), ("HEAD".into(), "head"));
        assert_eq!(st.resolve_baseline(None, "saved"), ("Saved".into(), "saved"));
        st.source = DiffSource::Saved;
        assert_eq!(st.resolve_baseline(Some("head"), "saved"), ("Saved".into(), "saved"));
        st.compare_text = Some("other".into());
        st.source = DiffSource::File("/tmp/other.rs".into());
        assert_eq!(st.resolve_baseline(Some("head"), "saved"), ("other.rs".into(), "other"));
    }

    #[test]
    fn step_hunk_wraps_around_changes() {
        let mut st = DiffState::default();
        let old: String = (1..=30).map(|n| format!("line {n}\n")).collect();
        let new = old
            .replace("line 3\n", "line THREE\n")
            .replace("line 25\n", "line TWENTY-FIVE\n");
        st.ensure_document(&old, &new);
        assert!(st.step_hunk(true));
        let first = st.scroll_to_row.unwrap();
        assert!(st.step_hunk(true));
        let second = st.scroll_to_row.unwrap();
        assert_ne!(first, second);
        assert!(st.step_hunk(true));
        assert_eq!(st.scroll_to_row.unwrap(), first);
        assert!(st.step_hunk(false));
        assert_eq!(st.scroll_to_row.unwrap(), second);
    }
}
