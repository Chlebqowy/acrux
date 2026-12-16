//! The Find bar, keyboard shortcuts and commands use the same result set.
use std::sync::Arc;

type Hit = (usize, usize, String);

#[derive(Clone, Debug, Default)]
pub(super) struct Search {
    query: String,
    source: Arc<str>,
    hits: Arc<[Hit]>,
    current: usize,
    pub goto: Option<usize>,
}

impl Search {
    pub fn refresh(&mut self, text: &str, query: &str, lines: usize) {
        let query = query.trim();
        let goto = parse_goto_line(query, lines);
        // Line jumps and an empty Find bar need no snapshot of the document.
        let source = if goto.is_none() && !query.is_empty() {
            text
        } else {
            ""
        };
        if self.query == query && self.goto == goto && self.source.as_ref() == source {
            return;
        }
        let changed_query = self.query != query;
        query.clone_into(&mut self.query);
        self.goto = goto;
        if self.source.as_ref() != source {
            self.source = source.into();
        }
        self.hits = find_matches(source, query).into();
        if changed_query || self.current >= self.hits.len() {
            self.current = 0;
        }
    }

    /// Keep the position for Find Next after the bar closes, without keeping the file alive.
    pub fn release_results(&mut self) {
        if !self.source.is_empty() {
            self.source = Arc::default();
            self.hits = Arc::default();
        }
    }

    pub fn count_label(&self) -> String {
        if let Some(line) = self.goto {
            format!("Ln {line}")
        } else if self.query.is_empty() {
            String::new()
        } else if self.hits.is_empty() {
            "0/0".into()
        } else {
            format!("{}/{}", self.current + 1, self.hits.len())
        }
    }

    pub fn hit(&self) -> Option<&Hit> {
        self.hits.get(self.current)
    }

    pub fn first(&mut self) -> Option<(usize, usize)> {
        self.current = 0;
        self.goto
            .map(|line| (line, 1))
            .or_else(|| self.hit().map(|h| (h.0, h.1)))
    }

    pub fn step(&mut self, forward: bool) -> Option<(usize, usize)> {
        let len = self.hits.len();
        if len == 0 {
            return None;
        }
        self.current = if forward {
            (self.current + 1) % len
        } else {
            (self.current + len - 1) % len
        };
        self.hit().map(|h| (h.0, h.1))
    }
}

/// Case-insensitive substring search returning `(1-based line, 1-based col, line_preview)` matches.
pub fn find_matches(text: &str, query: &str) -> Vec<(usize, usize, String)> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let q_low = q.to_lowercase();
    let mut hits = Vec::new();
    for (idx, line) in text.lines().enumerate() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_frames_reuse_results_and_new_queries_start_at_one() {
        let mut search = Search::default();
        let text = "ab ab ab";
        search.refresh(text, "a", 1);
        assert_eq!(search.step(false), Some((1, 7)));
        let hits = search.hits.clone();
        search.refresh(text, "a", 1);
        assert!(Arc::ptr_eq(&hits, &search.hits));
        assert_eq!(search.count_label(), "3/3");
        search.refresh(text, "b", 1);
        assert_eq!(search.count_label(), "1/3");
        assert_eq!(search.first(), Some((1, 2)));
        assert_eq!(search.step(true), Some((1, 5)));
    }

    #[test]
    fn closed_bar_keeps_the_position_for_shortcuts() {
        let mut search = Search::default();
        search.refresh("aaa", "a", 1);
        assert_eq!(search.step(true), Some((1, 2)));
        search.release_results();
        assert!(search.source.is_empty());
        search.refresh("aaa", "a", 1);
        assert_eq!(search.step(true), Some((1, 3)));
    }

    #[test]
    fn equal_length_edits_and_line_jumps_cannot_reuse_old_hits() {
        let mut search = Search::default();
        search.refresh("ax", "x", 1);
        assert_eq!(search.first(), Some((1, 2)));
        search.refresh("xa", "x", 1);
        assert_eq!(search.first(), Some((1, 1)));
        search.refresh("xa", "z", 1);
        assert_eq!(search.step(true), None);
        assert_eq!(search.count_label(), "0/0");
        search.refresh(":2\nx", ":2", 2);
        assert_eq!(search.first(), Some((2, 1)));
        assert_eq!(search.step(false), None);
        assert!(search.source.is_empty());
    }
}
