//! Native VT100 terminal tab (`TabKind::Terminal`), ported from Orbit mobile
//! (`agy-pocket/android-egui/src/terminal.rs`) without custom shell rice and with direct desktop
//! keyboard input (no mobile composer bar).

pub(crate) mod editor;
mod input;
pub(crate) mod prompt;
pub mod pty;
mod remote;
pub mod view;
mod wrap;

pub use pty::Shell;
pub use view::show;

use std::fmt::Write as _;
use std::sync::Arc;

use egui::Color32;

use pty::{LocalPty, PtyMsg};
use remote::Pty;

use crate::orbit::remote::link::PeerLink;

use crate::orbit::backend::BackendKind;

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
    pub(crate) running: bool,
    pub(crate) reply_colors: Option<(Color32, Color32)>,
    pub(crate) replies: String,
    /// File the shell's `acrux-edit` (OSC 7777) asked to open in the visual editor.
    pub(crate) open_file: Option<String>,
}

impl vt100::Callbacks for TerminalEvents {
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        match params {
            [b"133", b"C", ..] => self.running = true,
            [b"133", b"A" | b"D", ..] => self.running = false,
            // The parser splits at `;`, which file names may contain.
            [b"7777", b"acrux-edit" | b"meissa-edit" | b"naron-edit" | b"orbit-edit", path @ ..] => {
                if let Ok(path) = String::from_utf8(path.join(&b';'))
                    && !path.is_empty()
                    && !path.chars().any(char::is_control)
                {
                    self.open_file = Some(path);
                }
            }
            [number @ (b"10" | b"11"), b"?"] => {
                if let Some((bg, fg)) = self.reply_colors {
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
            _ => {}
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
        if self.reply_colors.is_none() || first.is_some() || second.is_some() {
            return;
        }
        match ch {
            // Fish uses primary device attributes to mark the end of its startup probes.
            'c' if params.is_empty() || params == [&[0][..]] => self.replies.push_str("\x1b[?1;0c"),
            'n' if params == [&[6][..]] => {
                let (row, col) = screen.cursor_position();
                let _ = write!(self.replies, "\x1b[{};{}R", row + 1, (col + 1).min(screen.size().1));
            }
            _ => {}
        }
    }
}

/// File and editor preference for a remote terminal editor (`/ws/tui?cmd=editor&file=...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEditor {
    pub file: String,
    pub editor: Option<String>,
}

/// The next [`TerminalState::content_rev`].
pub(crate) fn next_rev() -> u64 {
    static REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub struct TerminalState {
    pub(crate) parser: vt100::Parser<TerminalEvents>,
    pty: Option<Pty>,
    /// The shell runs on the linked computer; `cwd` is a folder of its own.
    pub remote: Option<PeerLink>,
    /// When set alongside `remote`, `/ws/tui` opens a terminal editor for this file instead of a shell.
    pub remote_editor: Option<RemoteEditor>,
    pub status: TerminalStatus,
    pub cols: u16,
    pub rows: u16,
    pub cwd: String,
    pub shell: Shell,
    /// The tab's other sessions, kept running while another kind is shown.
    parked: Vec<TerminalState>,
    pub(crate) editor: Option<apphost::Launch>,
    pub(crate) scroll_pixels: f32,
    pub font_size: f32,
    pub has_output: bool,
    pub demo: bool,
    pub(crate) focus_requested: bool,
    /// Visible-grid `(row, col)` selection endpoints while/after dragging.
    pub(crate) selection: Option<((u16, u16), (u16, u16))>,
    pub(crate) selecting: bool,
    /// New whenever the visible screen buffer changes (render cache key), and never shared with
    /// another terminal: a tab swaps between parked ones ([`Self::cycle`]).
    pub(crate) content_rev: u64,
}

impl TerminalState {
    pub fn new(cwd: String, shell: Shell, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::start(cwd, shell, None, wake)
    }

    pub(crate) fn start(cwd: String, shell: Shell, editor: Option<apphost::Launch>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let mut state = Self {
            parser: vt100::Parser::new_with_callbacks(28, 80, SCROLLBACK_LINES, TerminalEvents::default()),
            pty: None,
            remote: None,
            remote_editor: None,
            status: TerminalStatus::Idle,
            cols: 80,
            rows: 28,
            cwd,
            shell,
            parked: Vec::new(),
            editor,
            scroll_pixels: 0.0,
            font_size: FONT_SIZE,
            has_output: false,
            demo: false,
            focus_requested: true,
            selection: None,
            selecting: false,
            content_rev: next_rev(),
        };
        state.spawn(wake, false);
        state
    }

    /// A shell on the linked computer, starting in `cwd` there.
    pub fn linked(cwd: String, link: PeerLink) -> Self {
        let mut state = Self::demo();
        state.demo = link.is_demo();
        state.cwd = cwd;
        let demo = link.is_demo();
        state.remote = Some(link);
        state.remote_editor = None;
        if demo {
            state.parser = vt100::Parser::new_with_callbacks(28, 80, SCROLLBACK_LINES, TerminalEvents::default());
            state.parser.process(b"sam@studio-linux:~/projects/weather-station$ ");
        } else {
            state.spawn(Arc::new(|| {}), false);
        }
        state
    }

    /// A terminal editor on the linked computer (`/ws/tui?cmd=editor&file=...`), matching Orbit mobile.
    pub fn linked_editor(cwd: String, link: PeerLink, file: String, preferred: &str) -> Self {
        let editor = {
            let trimmed = preferred.trim();
            (!trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("auto")).then(|| trimmed.to_owned())
        };
        let mut state = Self::demo();
        state.demo = link.is_demo();
        state.cwd = cwd;
        let demo = link.is_demo();
        let host = link.name.clone();
        state.remote = Some(link);
        state.remote_editor = Some(RemoteEditor { file: file.clone(), editor });
        if demo {
            state.parser = vt100::Parser::new_with_callbacks(28, 80, SCROLLBACK_LINES, TerminalEvents::default());
            let banner = format!("[{host}] editing {file}\r\n");
            state.parser.process(banner.as_bytes());
        } else {
            state.spawn(Arc::new(|| {}), false);
        }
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
            remote: None,
            remote_editor: None,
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
            parked: Vec::new(),
            editor: None,
            demo: true,
            focus_requested: true,
            selection: None,
            selecting: false,
            content_rev: next_rev(),
        }
    }

    fn spawn(&mut self, wake: Arc<dyn Fn() + Send + Sync>, fresh: bool) {
        self.pty = None;
        self.content_rev = next_rev();
        self.parser = vt100::Parser::new_with_callbacks(self.rows, self.cols, SCROLLBACK_LINES, TerminalEvents::default());
        self.scroll_pixels = 0.0;
        self.has_output = false;
        self.selection = None;
        self.selecting = false;
        self.focus_requested = true;
        let pty = match (&self.remote, &self.remote_editor) {
            (Some(link), Some(ed)) => Ok(Pty::remote_editor(
                link,
                &self.cwd,
                &ed.file,
                ed.editor.as_deref(),
                self.cols,
                self.rows,
                fresh,
            )),
            (Some(link), None) => Ok(Pty::remote(link, &self.cwd, self.cols, self.rows)),
            (None, _) => {
                LocalPty::spawn(self.cols, self.rows, Some(&self.cwd), self.shell, self.editor.as_ref(), wake)
                    .map(Pty::Local)
            }
        };
        match pty {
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
        self.spawn(wake, true);
    }

    /// Shows the next of `agent`'s TUI and the shells, starting it the first time. The one
    /// left behind keeps running. The new one's name, if it changed.
    pub fn cycle(&mut self, agent: BackendKind, wake: Arc<dyn Fn() + Send + Sync>) -> Option<&'static str> {
        if self.demo || self.editor.is_some() || self.remote.is_some() {
            return None;
        }
        let options = Shell::cycle_options(agent);
        let at = options.iter().position(|s| *s == self.shell);
        let next = *options.get(at.map_or(0, |i| (i + 1) % options.len()))?;
        if next == self.shell {
            return None;
        }
        let mut parked = std::mem::take(&mut self.parked);
        let mut other = match parked.iter().position(|p| p.shell == next) {
            Some(i) => parked.remove(i),
            None => Self::new(self.cwd.clone(), next, wake),
        };
        other.font_size = self.font_size;
        other.focus_requested = true;
        std::mem::swap(self, &mut other);
        parked.push(other);
        self.parked = parked;
        Some(next.label())
    }

    pub fn shell_name(&self) -> &str {
        if let Shell::Agent(_) = self.shell {
            return self.shell.label();
        }
        if self.demo {
            return if let Some(ed) = &self.remote_editor {
                ed.editor.as_deref().unwrap_or("editor")
            } else {
                "shell"
            };
        }
        self.pty.as_ref().map_or("shell", Pty::shell_name)
    }

    pub fn tab_label(&self) -> String {
        let label = if let Some(ed) = &self.remote_editor {
            let leaf = ed.file.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(&ed.file);
            format!("Edit · {leaf}")
        } else {
            let dir = self.cwd.rsplit(['/', '\\']).find(|s| !s.is_empty());
            match dir {
                Some(name) => format!("Terminal · {name}"),
                None => "Terminal".to_owned(),
            }
        };
        match &self.remote {
            Some(link) => format!("{} · {label}", link.name),
            None => label,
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
        for other in &mut self.parked {
            other.poll(bg, fg);
            // A hidden session must not switch to the editor later.
            other.parser.callbacks_mut().open_file = None;
        }
        let Some(pty) = self.pty.as_mut() else { return };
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
                    self.content_rev = next_rev();
                    let replies = std::mem::take(&mut self.parser.callbacks_mut().replies);
                    if !replies.is_empty() {
                        pty.write(&replies);
                    }
                }
                PtyMsg::Exited(code) => {
                    self.status = TerminalStatus::Exited(code);
                    self.parser.callbacks_mut().running = false;
                    let msg = match code {
                        Some(code) => format!("\r\n[Process exited with code {code}]\r\n"),
                        None => "\r\n[Terminal closed, exit status unknown]\r\n".to_owned(),
                    };
                    self.parser.process(msg.as_bytes());
                    self.content_rev = next_rev();
                }
            }
        }
    }

    /// Whether an OSC 133 foreground command (`133;C` without `133;A`/`133;D`) is currently running.
    pub fn command_running(&self) -> bool {
        matches!(self.status, TerminalStatus::Running) && self.parser.callbacks().running
    }

    pub(crate) fn any_command_running(&self) -> bool {
        self.command_running() || self.parked.iter().any(Self::any_command_running)
    }

    /// Consumes the latest `acrux-edit` (`OSC 7777;acrux-edit;<path>`) request from an interactive
    /// shell. Non-shell PTYs (editors, agent TUIs) are ignored and cleared so they cannot hijack
    /// the visual editor.
    pub fn take_open_file(&mut self) -> Option<String> {
        let path = self.parser.callbacks_mut().open_file.take();
        // A file name from the other computer means nothing here.
        let shell = self.remote.is_none() && self.editor.is_none() && !matches!(self.shell, Shell::Agent(_));
        shell.then_some(path).flatten()
    }

    pub fn send(&mut self, data: &str) {
        if self.parser.screen().scrollback() != 0 {
            self.parser.screen_mut().set_scrollback(0);
            self.content_rev = next_rev();
        }
        self.scroll_pixels = 0.0;
        self.selection = None;
        if let Some(pty) = &self.pty {
            if !pty.write(data) {
                self.parser.process(b"\r\n[Terminal input busy or disconnected. Input not sent.]\r\n");
                self.content_rev = next_rev();
            }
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
        self.content_rev = next_rev();
        self.selection = None;
        if let Some(pty) = &self.pty {
            pty.resize(cols, rows);
        }
    }

    pub(crate) fn adjust_scrollback(&mut self, delta_lines: isize) {
        let prev = self.parser.screen().scrollback();
        let next = prev.saturating_add_signed(delta_lines);
        if next != prev {
            self.parser.screen_mut().set_scrollback(next);
            self.content_rev = next_rev();
        }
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
}

/// Resolves a path emitted by `OSC 7777;acrux-edit;<path>` against `cwd`, translating WSL
/// (`/mnt/<drive>/...`) and Git Bash (`/c/...`) paths on Windows.
pub fn resolve_acrux_edit_path(cwd: &str, shell: Shell, raw: &str) -> std::path::PathBuf {
    let trimmed = raw.trim();
    #[cfg(windows)]
    {
        if shell == Shell::Wsl
            && let Some(rest) = trimmed.strip_prefix("/mnt/")
            && let Some((drive, tail)) = rest.split_once('/')
            && drive.len() == 1
            && drive.bytes().all(|b| b.is_ascii_alphabetic())
        {
            return std::path::PathBuf::from(format!(
                "{}:\\{}",
                drive.to_ascii_uppercase(),
                tail.replace('/', "\\")
            ));
        }
        if shell == Shell::Bash
            && let Some(rest) = trimmed.strip_prefix('/')
            && let Some((drive, tail)) = rest.split_once('/')
            && drive.len() == 1
            && drive.bytes().all(|b| b.is_ascii_alphabetic())
        {
            return std::path::PathBuf::from(format!(
                "{}:\\{}",
                drive.to_ascii_uppercase(),
                tail.replace('/', "\\")
            ));
        }
    }
    let _ = shell;
    crate::ui::files::resolve(cwd, trimmed)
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
    fn replies_to_primary_device_queries_only() {
        let mut s = TerminalState::demo();
        s.parser.callbacks_mut().reply_colors = Some((Color32::BLACK, Color32::WHITE));
        s.parser.process(b"\x1b[c\x1b[0");
        s.parser.process(b"c\x1b[>0c\x1b[?1;0c");
        assert_eq!(s.parser.callbacks().replies, "\x1b[?1;0c\x1b[?1;0c");
    }

    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn interactive_fish_and_separate_bash() {
        if crate::test_profile::isolated(|cmd, _| {
            let fish = crate::orbit::agents::find_on_path("fish").expect("install fish for PTY tests");
            cmd.env("SHELL", fish);
        }) {
            return;
        }
        for (shell, command) in [
            (Shell::Default, "echo (math 24680 + 13579) $version"),
            (Shell::parse("bash").unwrap(), "echo $((24680 + 13579)) $BASH_VERSION"),
        ] {
            assert!(Shell::available().contains(&shell));
            let mut term = TerminalState::new(String::new(), shell, Arc::new(|| {}));
            assert_eq!(term.shell_name(), if shell == Shell::Default { "fish" } else { "bash" });
            let started = std::time::Instant::now();
            let mut sent = false;
            loop {
                term.poll(Color32::BLACK, Color32::WHITE);
                if term.parser.screen().contents().contains("38259 ") {
                    break;
                }
                if !sent && started.elapsed() > std::time::Duration::from_secs(1) {
                    term.send(&format!("{command}\r"));
                    sent = true;
                }
                assert!(started.elapsed() < std::time::Duration::from_secs(8), "{shell:?} failed to run input");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }

    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn missing_bash_reports_launch_error() {
        if crate::test_profile::isolated(|cmd, home| {
            cmd.env("PATH", home);
        }) {
            return;
        }
        assert!(Shell::available().contains(&Shell::Bash));
        let term = TerminalState::new(String::new(), Shell::Bash, Arc::new(|| {}));
        assert!(matches!(term.status, TerminalStatus::Error(ref message) if message.contains("bash")));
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
    fn osc_133_tracks_split_foreground_command_markers() {
        let mut s = TerminalState::demo();
        assert!(!s.command_running());
        let mut parked = TerminalState::demo();
        parked.parser.process(b"\x1b]133;C\x07");
        s.parked.push(parked);
        assert!(s.any_command_running());
        s.parked.clear();
        assert!(!s.any_command_running());
        for (chunk, running) in [
            (b"\x1b]133;".as_slice(), false),
            (b"C\x07", true),
            (b"building...\r\n", true),
            (b"\x1b]133;D;0\x07", false),
            (b"\x1b]133;C\x1b\\", true),
            (b"\x1b]133;A\x07", false),
        ] {
            s.parser.process(chunk);
            assert_eq!(s.command_running(), running);
        }
    }

    #[test]
    fn osc_7777_acrux_edit_captures_paths_with_semicolons_and_rejects_control_chars() {
        let mut s = TerminalState::demo();
        s.parser.process(b"\x1b]7777;acrux-edit;/tmp/a;b.rs\x07");
        assert_eq!(s.take_open_file().as_deref(), Some("/tmp/a;b.rs"));
        assert_eq!(s.take_open_file(), None);

        s.parser.process(b"\x1b]7777;meissa-edit;m.rs\x07");
        assert_eq!(s.take_open_file().as_deref(), Some("m.rs"));
        for name in ["naron-edit", "orbit-edit"] {
            s.parser.process(format!("\x1b]7777;{name};/tmp/{name}.rs\x07").as_bytes());
            assert_eq!(s.take_open_file(), Some(format!("/tmp/{name}.rs")));
        }

        s.parser.process(b"\x1b]7777;acrux-edit;\x07");
        assert_eq!(s.take_open_file(), None);

        // Non-shell PTYs (editors) must not forward acrux-edit requests.
        s.editor = Some(apphost::Launch { program: "micro".into(), args: Vec::new(), cwd: None });
        s.parser.process(b"\x1b]7777;acrux-edit;/tmp/other.rs\x07");
        assert_eq!(s.take_open_file(), None);
    }

    #[test]
    fn resolve_acrux_edit_path_handles_wsl_msys_and_relative_paths() {
        let resolved = resolve_acrux_edit_path("/work", Shell::Default, "src/main.rs");
        assert!(resolved.ends_with(std::path::Path::new("src/main.rs")));

        #[cfg(windows)]
        {
            assert_eq!(
                resolve_acrux_edit_path(r"C:\work", Shell::Wsl, "/mnt/c/Users/test/a.rs"),
                std::path::PathBuf::from(r"C:\Users\test\a.rs")
            );
            assert_eq!(
                resolve_acrux_edit_path(r"C:\work", Shell::Bash, "/d/proj/b.rs"),
                std::path::PathBuf::from(r"D:\proj\b.rs")
            );
        }
    }
}
