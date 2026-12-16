//! One-based editor positions and egui character indices. Navigation mirrors
//! Orbit mobile editor/buffer.rs, including the column of each find match.
use super::EditorPane;

impl EditorPane {
    pub fn goto_line(&mut self, line: usize) {
        self.goto_position(line, 1);
    }

    pub(super) fn goto_position(&mut self, line: usize, column: usize) {
        self.active_line = line.clamp(1, self.total_lines());
        self.active_col = column.max(1);
        self.pending_cursor = Some((self.active_line, self.active_col));
    }

    pub(super) fn find_first(&mut self) -> bool {
        self.search.refresh(&self.draft, &self.find_query, self.total_lines());
        let Some((line, col)) = self.search.first() else { return false };
        self.goto_position(line, col);
        true
    }

    pub(super) fn step_match(&mut self, forward: bool) {
        self.search.refresh(&self.draft, &self.find_query, self.total_lines());
        if let Some((line, col)) = self.search.step(forward) {
            self.goto_position(line, col);
        }
    }
}

pub(super) fn line_start_char_index(text: &str, line_1based: usize) -> usize {
    if line_1based <= 1 {
        return 0;
    }
    let mut line = 1usize;
    for (idx, ch) in text.chars().enumerate() {
        if ch == '\n' {
            line += 1;
            if line == line_1based {
                return idx + 1;
            }
        }
    }
    text.chars().count()
}

pub(super) fn line_col_to_char_index(text: &str, line_1based: usize, col_1based: usize) -> usize {
    let start = line_start_char_index(text, line_1based);
    let rest_len = text.chars().skip(start).take_while(|&ch| ch != '\n').count();
    start + col_1based.saturating_sub(1).min(rest_len)
}

pub(super) fn char_index_to_line_col(text: &str, char_idx: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut col = 1usize;
    for (i, ch) in text.chars().enumerate() {
        if i >= char_idx {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::editor::{BarKind, EditorState};

    #[test]
    fn goto_and_find_use_character_columns_and_clamp_at_line_end() {
        let mut ed = EditorState::new();
        ed.active_mut().draft = "a\n日本x x\nz".into();
        let ctx = egui::Context::default();
        for (command, col, index) in
            [("goto 2:3", 3, 4), ("goto 2:99", 99, 7), ("find x", 3, 4), ("findnext", 5, 6)]
        {
            ed.run_bar_command(BarKind::Command, command, &ctx, false);
            let (line, column) = ed.active_mut().pending_cursor.take().unwrap();
            assert_eq!((line, column), (2, col));
            assert_eq!(line_col_to_char_index(&ed.active().draft, line, column), index);
        }
    }
}
