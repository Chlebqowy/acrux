//! Native VT100 terminal tab (`TabKind::Terminal`), ported from Orbit mobile
//! (`agy-pocket/android-egui/src/terminal.rs`) without custom shell rice and with direct desktop
//! keyboard input (no mobile composer bar).

pub mod pty;
pub mod view;

pub use pty::Shell;
pub use view::show;

use std::fmt::Write as _;
use std::sync::Arc;

use egui::{Color32, Key, Modifiers};

use pty::{LocalPty, PtyMsg};

pub const SCROLLBACK_LINES: usize = 1500;
/// Default monospace font size in points (matches Orbit mobile's `FONT_SIZE`).
pub const FONT_SIZE: f32 = 13.0;
/// Line height multiplier (matches Orbit mobile's `LINE_HEIGHT`).
pub const LINE_HEIGHT: f32 = 1.25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalStatus {
    Idle,
    Running,
    Exited(Option<i32>),
    Error(String),
}

#[derive(Default)]
pub(crate) struct TerminalEvents {
    pub(crate) reply_colors: Option<(Color32, Color32)>,
    pub(crate) replies: String,
}

impl vt100::Callbacks for TerminalEvents {
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if let [number @ (b"10" | b"11"), b"?"] = params
            && let Some((bg, fg)) = self.reply_colors
        {
            let (number, color) = if *number == b"10" { (10, fg) } else { (11, bg) };
            let _ = write!(
                self.replies,
                "\x1b]{number};rgb:{:04x}/{:04x}/{:04x}\x07",
                u16::from(color.r()) * 257,
                u16::from(color.g()) * 257,
                u16::from(color.b()) * 257
            );
        }
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        ch: char,
    ) {
        if self.reply_colors.is_some()
            && first.is_none()
            && second.is_none()
            && ch == 'n'
            && params == [&[6][..]]
        {
            let (row, col) = screen.cursor_position();
            let _ = write!(self.replies, "\x1b[{};{}R", row + 1, (col + 1).min(screen.size().1));
        }
    }
}

pub struct TerminalState {
    pub(crate) parser: vt100::Parser<TerminalEvents>,
    pty: Option<LocalPty>,
    pub status: TerminalStatus,
    pub cols: u16,
    pub rows: u16,
    pub cwd: String,
    pub shell: Shell,
    pub(crate) scroll_pixels: f32,
    pub font_size: f32,
    pub has_output: bool,
    pub demo: bool,
    pub(crate) focus_requested: bool,
    /// Visible-grid `(row, col)` selection endpoints while/after dragging.
    pub(crate) selection: Option<((u16, u16), (u16, u16))>,
    pub(crate) selecting: bool,
}

impl TerminalState {
    pub fn new(cwd: String, shell: Shell, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let mut state = Self {
            parser: vt100::Parser::new_with_callbacks(28, 80, SCROLLBACK_LINES, TerminalEvents::default()),
            pty: None,
            status: TerminalStatus::Idle,
            cols: 80,
            rows: 28,
            cwd,
            shell,
            scroll_pixels: 0.0,
            font_size: FONT_SIZE,
            has_output: false,
            demo: false,
            focus_requested: true,
            selection: None,
            selecting: false,
        };
        state.spawn(wake);
        state
    }

    /// Demo terminal for headless screenshots and tests (plain shell output, no custom rice).
    pub fn demo() -> Self {
        let mut parser = vt100::Parser::new_with_callbacks(28, 80, SCROLLBACK_LINES, TerminalEvents::default());
        let sample = concat!(
            "user@desktop:~/Projects/acrux$ git status -sb\r\n",
            "## main...origin/main\r\n",
            " \x1b[32mM\x1b[0m src/ui/mod.rs\r\n",
            " \x1b[32mA\x1b[0m src/ui/terminal/mod.rs\r\n",
            "user@desktop:~/Projects/acrux$ cargo test --quiet\r\n",
            "\x1b[32mrunning 42 tests\x1b[0m\r\n",
            "..........................................\r\n",
            "test result: \x1b[32mok\x1b[0m. 42 passed; 0 failed; 0 ignored\r\n",
            "user@desktop:~/Projects/acrux$ "
        );
        parser.process(sample.as_bytes());
        Self {
            parser,
            pty: None,
            status: TerminalStatus::Running,
            cols: 80,
            rows: 28,
            cwd: std::env::current_dir()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| ".".to_owned()),
            scroll_pixels: 0.0,
            font_size: FONT_SIZE,
            has_output: true,
            shell: Shell::Default,
            demo: true,
            focus_requested: true,
            selection: None,
            selecting: false,
        }
    }

    fn spawn(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.pty = None;
        self.parser = vt100::Parser::new_with_callbacks(self.rows, self.cols, SCROLLBACK_LINES, TerminalEvents::default());
        self.scroll_pixels = 0.0;
        self.has_output = false;
        self.selection = None;
        self.selecting = false;
        self.focus_requested = true;
        match LocalPty::spawn(self.cols, self.rows, Some(&self.cwd), self.shell, wake) {
            Ok(pty) => {
                self.pty = Some(pty);
                self.status = TerminalStatus::Running;
            }
            Err(err) => {
                self.status = TerminalStatus::Error(err);
            }
        }
    }

    pub fn restart(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if self.demo {
            return;
        }
        self.spawn(wake);
    }

    pub fn shell_name(&self) -> &str {
        if self.demo {
            return "shell";
        }
        self.pty.as_ref().map_or("shell", LocalPty::shell_name)
    }

    pub fn tab_label(&self) -> String {
        let dir = self.cwd.rsplit(['/', '\\']).find(|s| !s.is_empty());
        match dir {
            Some(name) => format!("Terminal · {name}"),
            None => "Terminal".to_owned(),
        }
    }

    pub fn cwd(&self) -> &str {
        &self.cwd
    }

    pub fn zoom_by(&mut self, delta: f32) {
        self.font_size = (self.font_size + delta).clamp(8.0, 24.0);
    }

    pub fn reset_zoom(&mut self) {
        self.font_size = FONT_SIZE;
    }

    pub fn poll(&mut self, bg: Color32, fg: Color32) {
        let Some(pty) = &self.pty else { return };
        let msgs = pty.poll();
        if msgs.is_empty() {
            return;
        }
        for msg in msgs {
            match msg {
                PtyMsg::Output(bytes) => {
                    self.has_output |= !bytes.is_empty();
                    self.parser.callbacks_mut().reply_colors = Some((bg, fg));
                    self.parser.process(&bytes);
                    let replies = std::mem::take(&mut self.parser.callbacks_mut().replies);
                    if !replies.is_empty() {
                        pty.write(&replies);
                    }
                }
                PtyMsg::Exited(code) => {
                    self.status = TerminalStatus::Exited(code);
                    let msg = format!("\r\n[Process exited with code {}]\r\n", code.unwrap_or(0));
                    self.parser.process(msg.as_bytes());
                }
            }
        }
    }

    pub fn send(&mut self, data: &str) {
        self.parser.screen_mut().set_scrollback(0);
        self.scroll_pixels = 0.0;
        self.selection = None;
        if let Some(pty) = &self.pty {
            pty.write(data);
        }
    }

    pub fn update_size(&mut self, cols: u16, rows: u16) {
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(2, 120);
        if cols == self.cols && rows == self.rows {
            return;
        }
        let screen = self.parser.screen();
        let (row, col) = screen.cursor_position();
        if row >= rows && !screen.alternate_screen() {
            // Move excess lines into scrollback before vt100 truncates the grid.
            let mut resize = vt100::Parser::default();
            std::mem::swap(self.parser.screen_mut(), resize.screen_mut());
            resize.process(
                format!("\x1b[r\x1b[{}S\x1b[{rows};{}H", row + 1 - rows, (col + 1).min(self.cols)).as_bytes(),
            );
            std::mem::swap(self.parser.screen_mut(), resize.screen_mut());
        }
        self.cols = cols;
        self.rows = rows;
        self.parser.screen_mut().set_size(rows, cols);
        self.selection = None;
        if let Some(pty) = &self.pty {
            pty.resize(cols, rows);
        }
    }

    pub(crate) fn adjust_scrollback(&mut self, delta_lines: isize) {
        let next = self.parser.screen().scrollback().saturating_add_signed(delta_lines);
        self.parser.screen_mut().set_scrollback(next);
    }

    /// Extracts the currently selected text from the visible screen grid.
    pub(crate) fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection?;
        if a == b {
            return None;
        }
        let ((r0, c0), (r1, c1)) = if a <= b { (a, b) } else { (b, a) };
        let screen = self.parser.screen();
        let (s_rows, s_cols) = screen.size();
        let mut lines = Vec::new();
        for r in r0..=r1.min(s_rows.saturating_sub(1)) {
            let start = if r == r0 { c0 } else { 0 };
            let end = if r == r1 { c1 } else { s_cols.saturating_sub(1) };
            let mut line = String::new();
            for c in start..=end.min(s_cols.saturating_sub(1)) {
                if let Some(cell) = screen.cell(r, c) {
                    if cell.is_wide_continuation() {
                        continue;
                    }
                    let s = cell.contents();
                    if s.is_empty() {
                        line.push(' ');
                    } else {
                        line.push_str(s);
                    }
                }
            }
            lines.push(line.trim_end().to_owned());
        }
        let text = lines.join("\n");
        (!text.trim().is_empty()).then_some(text)
    }

    /// Whether the terminal should claim this key before Acrux's global keymap runs.
    ///
    /// Keeps Acrux's window/tab/panel shortcuts working (`F1..F12`, `Ctrl+Tab`, `Ctrl+F4`,
    /// `Ctrl+1..9`, `Ctrl+,`, `Ctrl+B`, `Ctrl+I`, `Ctrl+T`, `Ctrl+Shift+N/T/F/PageUp/PageDown`)
    /// while passing normal terminal keys (`Ctrl+C/D/L/R/G/M/O/E/N/S/Z/...`, `PageUp/PageDown`,
    /// navigation, and typing) straight to the shell.
    pub fn handles_key(&self, key: Key, mods: Modifiers) -> bool {
        // Function keys belong to Acrux (F1..F12).
        if matches!(
            key,
            Key::F1 | Key::F2 | Key::F3 | Key::F4 | Key::F5 | Key::F6 | Key::F7 | Key::F8 | Key::F9 | Key::F10 | Key::F11 | Key::F12
        ) {
            return false;
        }
        // App & tab management chords stay with Acrux.
        if mods.ctrl && !mods.alt {
            if matches!(
                key,
                Key::Tab
                    | Key::Space
                    | Key::Comma
                    | Key::Num1
                    | Key::Num2
                    | Key::Num3
                    | Key::Num4
                    | Key::Num5
                    | Key::Num6
                    | Key::Num7
                    | Key::Num8
                    | Key::Num9
            ) {
                return false;
            }
            if !mods.shift && matches!(key, Key::B | Key::I | Key::T) {
                return false;
            }
            if mods.shift
                && matches!(
                    key,
                    Key::B | Key::I | Key::T | Key::F | Key::N | Key::O | Key::E | Key::J | Key::P | Key::PageUp | Key::PageDown
                )
            {
                return false;
            }
            // All other Ctrl chords (Ctrl+C/D/E/G/K/L/M/N/O/P/Q/R/S/U/V/W/X/Y/Z, Ctrl+Shift+C/V) go to the terminal.
            return true;
        }
        // Plain navigation / editing keys (including PageUp/PageDown so conversation scroll doesn't steal them).
        if !mods.ctrl && !mods.alt {
            return matches!(
                key,
                Key::Enter
                    | Key::Backspace
                    | Key::Tab
                    | Key::Escape
                    | Key::ArrowUp
                    | Key::ArrowDown
                    | Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::Home
                    | Key::End
                    | Key::Delete
                    | Key::PageUp
                    | Key::PageDown
            );
        }
        // Alt word keys.
        mods.alt && !mods.ctrl && matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::Backspace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vt100_parses_ansi_text_and_colors() {
        let mut s = TerminalState::demo();
        s.parser.process(b"\x1b[2J\x1b[H\x1b[32mhello\x1b[0m world");
        let screen = s.parser.screen();
        assert_eq!(screen.cell(0, 0).unwrap().contents(), "h");
        assert_eq!(screen.cell(0, 0).unwrap().fgcolor(), vt100::Color::Idx(2));
        assert_eq!(screen.cell(0, 6).unwrap().contents(), "w");
        assert_eq!(screen.cell(0, 6).unwrap().fgcolor(), vt100::Color::Default);
    }

    #[test]
    fn zoom_clamps_and_resets() {
        let mut s = TerminalState::demo();
        assert_eq!(s.font_size, FONT_SIZE);
        s.zoom_by(20.0);
        assert_eq!(s.font_size, 24.0);
        s.zoom_by(-50.0);
        assert_eq!(s.font_size, 8.0);
        s.reset_zoom();
        assert_eq!(s.font_size, FONT_SIZE);
    }

    #[test]
    fn shrinking_keeps_cursor_and_moves_old_rows_to_scrollback() {
        let mut s = TerminalState::demo();
        s.parser = vt100::Parser::new_with_callbacks(8, 32, SCROLLBACK_LINES, TerminalEvents::default());
        s.cols = 32;
        s.rows = 8;
        s.parser.process(b"first\r\nsecond\r\nthird\r\nfourth\r\nfifth\r\nsixth\r\nseventh\r\nprompt");
        s.update_size(32, 3);
        let screen = s.parser.screen_mut();
        assert_eq!(screen.cursor_position(), (2, 6));
        assert_eq!(screen.contents(), "sixth\nseventh\nprompt");
        screen.set_scrollback(5);
        assert_eq!(screen.contents(), "first\nsecond\nthird");
    }

    #[test]
    fn handles_key_preserves_app_shortcuts_and_claims_terminal_keys() {
        let s = TerminalState::demo();
        let ctrl = Modifiers::CTRL;
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        // App shortcuts are NOT claimed:
        assert!(!s.handles_key(Key::Tab, ctrl));
        assert!(!s.handles_key(Key::F4, ctrl));
        assert!(!s.handles_key(Key::F5, Modifiers::NONE));
        assert!(!s.handles_key(Key::Comma, ctrl));
        assert!(!s.handles_key(Key::B, ctrl));
        assert!(!s.handles_key(Key::I, ctrl));
        assert!(!s.handles_key(Key::T, ctrl));
        assert!(!s.handles_key(Key::Num1, ctrl));
        // Terminal keys ARE claimed:
        assert!(s.handles_key(Key::C, ctrl));
        assert!(s.handles_key(Key::L, ctrl));
        assert!(s.handles_key(Key::R, ctrl));
        assert!(s.handles_key(Key::D, ctrl));
        assert!(s.handles_key(Key::C, ctrl_shift));
        assert!(s.handles_key(Key::V, ctrl_shift));
        assert!(s.handles_key(Key::PageUp, Modifiers::NONE));
        assert!(s.handles_key(Key::Enter, Modifiers::NONE));
    }
}
