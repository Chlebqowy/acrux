//! Native code editor with Markdown preview and hex editing, ported from Orbit mobile (`agy-pocket/android-egui/src/editor.rs`)
//! and extended with desktop local file I/O, micro keyboard shortcuts, `~/.config/micro/settings.json`
//! and `bindings.json` support, splits, multi-cursors, diff gutter, and command/shell bars.

mod brackets;
pub mod commands;
mod comments;
pub mod config;
pub mod diff;
pub mod hex;
pub mod highlight;
mod history;
mod navigation;
mod persistence;
mod protection;
mod remote;
mod search;
mod shell;
mod splits;
mod view;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use egui::{Key, Modifiers};

use crate::ui::terminal::{Shell, TerminalState};

use config::{MicroAction, MicroBindings, MicroSettings};
use hex::{HexEditorState, MAX_HEX_BYTES};
use highlight::{
    DiffMark, compute_diff_marks, detect_filetype,
    hex_filetype, leaf_name, matching_bracket_line,
};

pub use view::show;
pub use persistence::SaveOutcome;

pub(super) const INVALID_PATH: &str = "Cannot edit a path that is not valid UTF-8";

// egui shapes an entire line before clipping. A single megabyte-wide row can
// exhaust memory during tab restoration even within the file size limit.
const MAX_LINE_BYTES: usize = 64 * 1024;

/// Styling follows the outcome of an operation regardless of the displayed wording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Info(String),
    Error(String),
}

impl Message {
    pub fn text(&self) -> &str {
        match self {
            Self::Info(text) | Self::Error(text) => text,
        }
    }
}

pub const DEFAULT_FONT_SIZE: f32 = 13.0;
const MIN_FONT_SIZE: f32 = 8.0;
const MAX_FONT_SIZE: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorMode {
    #[default]
    Visual,
    Preview,
    Diff,
    Hex,
    /// The file in the terminal editor of Settings > Editor, running inside the pane.
    Terminal,
}

/// A pane's terminal editor in [`EditorMode::Terminal`]. A copied pane starts without one.
#[derive(Default)]
pub struct PaneTerminal(pub(crate) Option<Box<TerminalState>>);

impl Clone for PaneTerminal {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for PaneTerminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "PaneTerminal(running)" } else { "PaneTerminal" })
    }
}

/// Whether the editor can render `path` ([`EditorMode::Preview`]); such files open rendered from
/// the chat and the file manager, like in Orbit mobile.
pub fn is_previewable(path: &str) -> bool {
    let clean = path.split('#').next().unwrap_or(path);
    clean.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx" | "mkd")
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarKind {
    Command,
    Shell,
}

#[derive(Debug, Clone)]
pub struct CommandBar {
    pub kind: BarKind,
    pub input: String,
    pub focus_requested: bool,
    /// Position in `cmd_history` while browsing it with Up / Down.
    pub hist: Option<usize>,
}

type PendingGitBaseline = Arc<Mutex<Option<(String, Option<String>)>>>;

/// One editable file buffer (an editor tab holds one or more split panes).
#[derive(Debug, Clone)]
pub struct EditorPane {
    pub id: u64,
    /// Shared identity survives Save As and changes when this view opens another file.
    document: Arc<()>,
    pub open_path: Option<String>,
    pub mode: EditorMode,
    pub saved_content: String,
    revision: Option<String>,
    endings: persistence::LineEndings,
    pub git_baseline: Option<String>,
    /// Populated by a background thread running `git show HEAD:<file>` so opening a file never
    /// stalls the UI thread on subprocess I/O.
    pending_git_baseline: Option<PendingGitBaseline>,
    pub draft: String,
    pub diff: diff::DiffState,
    pub hex: HexEditorState,
    pub term: PaneTerminal,
    pub file_error: Option<String>,
    pub unreadable: bool,
    history: history::History<String>,
    pub find_open: bool,
    pub find_query: String,
    pub focus_find: bool,
    search: search::Search,
    /// 1-based cursor line and column.
    pub active_line: usize,
    pub active_col: usize,
    /// Extra 1-based lines spawned via `SpawnMultiCursorDown` (`Alt-s`) / `SpawnMultiCursorUp` (`Alt-w`).
    pub extra_lines: Vec<usize>,
    pub wrap: bool,
    /// Extra visual rows of each wrapped line, for the gutter (from the last frame).
    pub wrap_rows: Vec<usize>,
    pub font_size: f32,
    pending_cursor: Option<(usize, usize)>,
    pub focus_editor: bool,
    /// The file is on the linked computer; `open_path` is a path of its own.
    pub remote: Option<remote::PaneRemote>,
}

impl EditorPane {
    pub fn new(id: u64, settings: &MicroSettings) -> Self {
        Self {
            id,
            document: Arc::new(()),
            open_path: None,
            mode: EditorMode::Visual,
            saved_content: String::new(),
            revision: None,
            endings: Default::default(),
            git_baseline: None,
            pending_git_baseline: None,
            draft: String::new(),
            diff: diff::DiffState::default(),
            hex: HexEditorState::default(),
            term: PaneTerminal::default(),
            file_error: None,
            unreadable: false,
            history: history::History::new(String::new()),
            find_open: false,
            find_query: String::new(),
            focus_find: false,
            search: Default::default(),
            active_line: 1,
            active_col: 1,
            extra_lines: Vec::new(),
            wrap: settings.softwrap,
            wrap_rows: Vec::new(),
            font_size: DEFAULT_FONT_SIZE,
            pending_cursor: None,
            focus_editor: true,
            remote: None,
        }
    }

    pub fn is_dirty(&self) -> bool {
        if self.mode == EditorMode::Hex {
            self.hex.is_dirty()
        } else {
            self.draft != self.saved_content
        }
    }

    /// Hands the file to the terminal editor `preferred`. Refused with unsaved changes.
    pub fn open_term(&mut self, preferred: &str, demo: bool, ctx: &egui::Context) -> Result<(), String> {
        if self.is_dirty() {
            return Err("Save the current file before switching editors".into());
        }
        let Some(path) = self.open_path.clone() else {
            return Err("Open a file first".into());
        };
        let term = if let Some(remote) = &self.remote {
            let ctx = ctx.clone();
            let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(move || ctx.request_repaint());
            let link = remote.link.for_tab(remote.link.name.clone(), wake);
            TerminalState::linked_editor(remote.base.clone(), link, path, preferred)
        } else if demo {
            TerminalState::demo()
        } else {
            let line = u32::try_from(self.active_line).ok();
            let launch = crate::ui::terminal::editor::launch(preferred, Path::new(&path), line)?;
            let cwd = launch.cwd.as_ref().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default();
            let ctx = ctx.clone();
            let wake = std::sync::Arc::new(move || ctx.request_repaint());
            TerminalState::start(cwd, Shell::Default, Some(launch), wake)
        };
        self.term = PaneTerminal(Some(Box::new(term)));
        self.mode = EditorMode::Terminal;
        self.find_open = false;
        Ok(())
    }

    /// Switches between the source and its rendering, keeping the draft. Leaving the terminal
    /// editor closes it and reads the file again.
    pub fn switch_text_mode(&mut self, mode: EditorMode) -> bool {
        if matches!(self.mode, EditorMode::Hex) || matches!(mode, EditorMode::Hex | EditorMode::Terminal) {
            return false;
        }
        let leaving_term = self.mode == EditorMode::Terminal;
        if leaving_term {
            self.term = PaneTerminal::default();
        }
        self.mode = mode;
        if leaving_term {
            if self.remote.is_some() {
                self.read_remote();
            } else if let Some(path) = self.open_path.clone()
                && Path::new(&path).is_file()
            {
                self.load_file(Path::new(&path), mode);
            }
        }
        self.focus_editor = mode == EditorMode::Visual;
        true
    }

    pub fn total_lines(&self) -> usize {
        self.draft.split('\n').count().max(1)
    }

    pub fn display_name(&self, basename: bool) -> String {
        match &self.open_path {
            Some(p) if basename => leaf_name(p).to_owned(),
            Some(p) => p.clone(),
            None => "Untitled".to_owned(),
        }
    }

    pub fn filetype(&self) -> String {
        let path = self.open_path.as_deref().unwrap_or("untitled.txt");
        if self.mode == EditorMode::Hex {
            hex_filetype(path)
        } else {
            detect_filetype(path)
        }
    }

    pub fn zoom_by(&mut self, delta: f32) {
        self.font_size = (self.font_size + delta).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    }

    pub fn zoom_scale(&mut self, factor: f32) {
        self.font_size = (self.font_size * factor).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    }

    pub fn reset_zoom(&mut self) {
        self.font_size = DEFAULT_FONT_SIZE;
    }

    pub fn reset_history(&mut self, text: &str) {
        self.history = history::History::new(text.to_owned());
    }

    fn record_draft(&mut self) {
        self.history.record(&self.draft);
    }

    pub fn can_undo(&self) -> bool {
        if self.mode == EditorMode::Hex { self.hex.can_undo() } else { self.history.can_undo() }
    }

    pub fn can_redo(&self) -> bool {
        if self.mode == EditorMode::Hex {
            self.hex.can_redo()
        } else {
            self.history.can_redo()
        }
    }

    pub fn undo(&mut self) {
        if self.mode == EditorMode::Hex {
            self.hex.undo();
        } else if let Some(text) = self.history.undo() {
            self.draft = text;
        }
    }

    pub fn redo(&mut self) {
        if self.mode == EditorMode::Hex {
            self.hex.redo();
        } else if let Some(text) = self.history.redo() {
            self.draft = text;
        }
    }

    /// All targeted 1-based lines (primary cursor + any spawned multi-cursors), sorted & deduped.
    pub fn target_lines(&self) -> Vec<usize> {
        let total = self.total_lines();
        let mut lines = Vec::with_capacity(1 + self.extra_lines.len());
        lines.push(self.active_line.clamp(1, total));
        for &ln in &self.extra_lines {
            let clamped = ln.clamp(1, total);
            if !lines.contains(&clamped) {
                lines.push(clamped);
            }
        }
        lines.sort_unstable();
        lines
    }

    pub fn spawn_cursor(&mut self, down: bool) {
        let total = self.total_lines();
        let anchor = if down {
            self.extra_lines.iter().copied().max().unwrap_or(self.active_line).max(self.active_line)
        } else {
            self.extra_lines.iter().copied().min().unwrap_or(self.active_line).min(self.active_line)
        };
        let next = if down {
            (anchor + 1).min(total)
        } else {
            anchor.saturating_sub(1).max(1)
        };
        if next != self.active_line && !self.extra_lines.contains(&next) {
            self.extra_lines.push(next);
            self.extra_lines.sort_unstable();
        }
    }

    pub fn clear_extra_cursors(&mut self) -> bool {
        let had = !self.extra_lines.is_empty();
        self.extra_lines.clear();
        had
    }

    /// Indents or dedents all active lines by `unit` (defaults to `settings.tabsize_for(ft)` spaces).
    pub fn indent_lines(&mut self, dedent: bool, tabsize: usize) {
        let indent = " ".repeat(tabsize.clamp(1, 16));
        let targets = self.target_lines();
        let mut lines: Vec<String> = self.draft.split('\n').map(str::to_owned).collect();
        let mut changed = false;
        for ln in targets {
            let idx = ln.saturating_sub(1);
            if let Some(line) = lines.get_mut(idx) {
                if dedent {
                    if let Some(rest) = line.strip_prefix(indent.as_str()) {
                        *line = rest.to_owned();
                        changed = true;
                    } else if let Some(rest) = line.strip_prefix('\t') {
                        *line = rest.to_owned();
                        changed = true;
                    } else {
                        let spaces = line.bytes().take_while(|&b| b == b' ').count().min(tabsize);
                        if spaces > 0 {
                            line.drain(..spaces);
                            changed = true;
                        }
                    }
                } else {
                    line.insert_str(0, &indent);
                    changed = true;
                }
            }
        }
        if changed {
            self.draft = lines.join("\n");
            self.record_draft();
        }
    }

    /// Duplicates all active lines (downwards).
    pub fn duplicate_lines(&mut self) {
        let targets = self.target_lines();
        let mut lines: Vec<String> = self.draft.split('\n').map(str::to_owned).collect();
        for &ln in targets.iter().rev() {
            let idx = ln.saturating_sub(1).min(lines.len().saturating_sub(1));
            if let Some(copy) = lines.get(idx).cloned() {
                lines.insert(idx + 1, copy);
            }
        }
        self.draft = lines.join("\n");
        self.active_line = (self.active_line + 1).min(self.total_lines());
        self.extra_lines.clear();
        self.record_draft();
    }

    /// Cuts all active lines and returns the cut text (for the clipboard).
    pub fn cut_lines(&mut self) -> String {
        let targets = self.target_lines();
        let mut lines: Vec<String> = self.draft.split('\n').map(str::to_owned).collect();
        let mut cut = Vec::new();
        for &ln in targets.iter().rev() {
            let idx = ln.saturating_sub(1);
            if idx < lines.len() {
                cut.push(lines.remove(idx));
            }
        }
        cut.reverse();
        if lines.is_empty() {
            lines.push(String::new());
        }
        self.draft = lines.join("\n");
        self.active_line = self.active_line.min(self.total_lines()).max(1);
        self.extra_lines.clear();
        self.record_draft();
        cut.join("\n")
    }

    /// Moves the active line up (`-1`) or down (`+1`).
    pub fn move_line(&mut self, delta: isize) {
        let mut lines: Vec<String> = self.draft.split('\n').map(str::to_owned).collect();
        let idx = self.active_line.saturating_sub(1);
        let target = idx as isize + delta;
        if idx < lines.len() && target >= 0 && (target as usize) < lines.len() {
            lines.swap(idx, target as usize);
            self.draft = lines.join("\n");
            self.active_line = target as usize + 1;
            self.pending_cursor = Some((self.active_line, 1));
            self.record_draft();
        }
    }

    pub fn toggle_comment(&mut self) {
        let edited = comments::toggle(&self.draft, &self.target_lines(), &self.filetype());
        if edited != self.draft {
            self.draft = edited;
            self.record_draft();
        }
    }

    /// Replaces all occurrences of `from` with `to`, returning the count.
    pub fn replace_all(&mut self, from: &str, to: &str) -> usize {
        if from.is_empty() {
            return 0;
        }
        let count = self.draft.matches(from).count();
        if count > 0 {
            self.draft = self.draft.replace(from, to);
            self.record_draft();
        }
        count
    }

    /// Loads `path` from local disk in `mode`.
    pub fn load_file(&mut self, path: &Path, mode: EditorMode) {
        let Some(path_str) = path.to_str().map(str::to_owned) else {
            self.file_error = Some(INVALID_PATH.into());
            return;
        };
        self.revision = None;
        self.mode = if mode == EditorMode::Preview && !is_previewable(&path_str) {
            EditorMode::Visual
        } else {
            mode
        };
        self.open_path = Some(path_str);
        self.term = PaneTerminal::default();
        self.file_error = None;
        self.unreadable = false;
        self.diff.clear();
        self.extra_lines.clear();
        // A new file starts at its top, not wherever egui's cursor or the old scroll was.
        self.active_line = 1;
        self.active_col = 1;
        self.search = Default::default();
        self.pending_cursor = Some((1, 1));
        if self.remote.is_some() {
            self.read_remote();
            return;
        }
        let read = crate::file_io::read(path, MAX_HEX_BYTES as u64).map(|(data, revision)| {
            self.revision = Some(revision);
            data
        }).map_err(|e| format!("Could not read file: {e}"));
        if self.apply_read(read) {
            self.spawn_git_baseline(path);
        }
    }

    /// An unreadable or still-loading file must never inherit another file's undo stack.
    fn lock_buffer(&mut self) {
        self.unreadable = true;
        self.draft.clear();
        self.saved_content.clear();
        self.history = history::History::default();
        self.hex.clear();
        self.diff.clear();
        self.endings = persistence::LineEndings::default();
        self.git_baseline = None;
        self.pending_git_baseline = None;
    }

    /// Fills the buffer with a file's bytes; true when a text buffer was loaded.
    fn apply_read(&mut self, read: Result<Vec<u8>, String>) -> bool {
        let hex = self.mode == EditorMode::Hex;
        let error = match read {
            Ok(bytes) if hex && bytes.len() > MAX_HEX_BYTES => {
                format!("Too large for hex mode (max {} KB).", MAX_HEX_BYTES / 1024)
            }
            Ok(bytes) if hex => {
                self.hex.load(bytes);
                self.git_baseline = None;
                return false;
            }
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) if text.lines().any(|line| line.len() > MAX_LINE_BYTES) => {
                    format!("Line exceeds {} KiB. Open in Hex mode instead.", MAX_LINE_BYTES / 1024)
                }
                Ok(text) if !text.contains('\0') => {
                    self.endings = persistence::LineEndings::detect(&text);
                    let normalized = text.replace("\r\n", "\n");
                    self.saved_content = normalized.clone();
                    self.draft = normalized;
                    self.git_baseline = None;
                    self.history = history::History::new(self.saved_content.clone());
                    return true;
                }
                _ => {
                    "Not a text file (UTF-8). Open in Hex mode instead.".into()
                }
            },
            Err(error) => error,
        };
        self.lock_buffer();
        self.file_error = Some(error);
        false
    }

    /// Populates a demo buffer without touching the filesystem.
    pub fn load_demo(&mut self, path: &str, mode: EditorMode, content: &str, baseline: Option<&str>) {
        self.open_path = Some(path.to_owned());
        self.mode = mode;
        self.file_error = None;
        self.unreadable = false;
        self.saved_content = content.to_owned();
        self.git_baseline = baseline.map(str::to_owned);
        self.draft = content.to_owned();
        self.reset_history(content);
    }

    /// Starts loading `git show HEAD:<path>` in the background so opening files never blocks UI.
    fn spawn_git_baseline(&mut self, path: &Path) {
        let slot: PendingGitBaseline = Arc::new(Mutex::new(None));
        self.pending_git_baseline = Some(slot.clone());
        let owned_path = path.to_path_buf();
        let key = owned_path.to_string_lossy().into_owned();
        let _ = std::thread::Builder::new().name("acrux-git-head".into()).spawn(move || {
            let content = load_git_head_content(&owned_path);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some((key, content));
            }
        });
    }

    /// Applies the background `git show HEAD` result once ready; returns true if still pending.
    pub fn poll_git_baseline(&mut self) -> bool {
        let Some(slot) = &self.pending_git_baseline else { return false };
        let Ok(mut guard) = slot.try_lock() else { return true };
        if let Some((path, content)) = guard.take() {
            drop(guard);
            self.pending_git_baseline = None;
            if self.open_path.as_deref() == Some(path.as_str()) {
                self.git_baseline = content;
            }
            false
        } else {
            true
        }
    }

    pub fn diff_marks(&self) -> Vec<Option<DiffMark>> {
        let base = self.git_baseline.as_deref().unwrap_or(&self.saved_content);
        compute_diff_marks(base, &self.draft)
    }
}

/// Resolves a remote path relative to `open_path`'s folder when it isn't absolute or under `~`.
fn resolve_beside(open_path: &str, name: &str) -> String {
    let absolute = name.starts_with(['/', '~']) || name.get(1..3) == Some(":\\");
    match open_path.rsplit_once(['/', '\\']) {
        Some((folder, _)) if !absolute && !folder.is_empty() => format!("{folder}/{name}"),
        _ => name.to_owned(),
    }
}

/// Resolves a local path relative to `open_path`'s parent directory when `name` is relative.
fn resolve_local_beside(open_path: Option<&str>, name: &str) -> PathBuf {
    let candidate = Path::new(name);
    if candidate.is_absolute() {
        return candidate.to_path_buf();
    }
    if let Some(parent) = open_path.and_then(|p| Path::new(p).parent()).filter(|d| !d.as_os_str().is_empty()) {
        return parent.join(candidate);
    }
    candidate.to_path_buf()
}

/// A child process that doesn't flash a console window over the app on Windows.
fn hidden_command(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

/// Best-effort `git show HEAD:<rel>` for `diffgutter: true` (fails silently outside git repos).
fn load_git_head_content(path: &Path) -> Option<String> {
    let dir = path.parent()?;
    let out = hidden_command("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let root = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let canonical_root = std::fs::canonicalize(&root).unwrap_or(root);
    let canonical_file = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let rel = canonical_file.strip_prefix(&canonical_root).ok()?;
    let rel_posix = rel.to_string_lossy().replace('\\', "/");
    let show = hidden_command("git")
        .arg("-C")
        .arg(&canonical_root)
        .arg("show")
        .arg(format!("HEAD:{rel_posix}"))
        .output()
        .ok()?;
    show.status.success().then(|| String::from_utf8_lossy(&show.stdout).replace("\r\n", "\n"))
}

/// Complete state of one Editor tab (may hold multiple split panes).
#[derive(Debug, Clone)]
pub struct EditorState {
    pub panes: Vec<EditorPane>,
    pub active_pane: usize,
    /// `true` = vertical split (side-by-side, matching `multiopen: "vsplit"`), `false` = horizontal.
    pub split_vertical: bool,
    pub settings: MicroSettings,
    pub bindings: MicroBindings,
    pub cmd_bar: Option<CommandBar>,
    pub shell_output: Option<String>,
    local_shell: Option<shell::CommandOutput>,
    pub help_open: bool,
    /// A hex tab (`/hex`): every file opens as bytes, with its own toolbar and keys.
    pub hex_tab: bool,
    /// A file this tab wants opened in another tab (`true`: a hex tab), for the app to do.
    pub pending_open: Option<(PathBuf, bool)>,
    /// The message line above the status bar (micro's info bar): outcome and time shown.
    pub info: Option<(Message, f64)>,
    /// Command bar lines already run, oldest first (Up / Down in the bar).
    pub cmd_history: Vec<String>,
    pub want_close_tab: bool,
    /// Whether the app's focus is on this tab, so the hex grid may read keys.
    pub keyboard: bool,
    /// The terminal editor of Settings > Editor, for [`EditorMode::Terminal`].
    pub term_editor: String,
    pub copy_on_select: bool,
    other_tab_paths: Vec<PathBuf>,
    next_pane_id: u64,
}

impl EditorState {
    pub fn new() -> Self {
        let settings = MicroSettings::load();
        let bindings = MicroBindings::load();
        let split_vertical = !settings.multiopen.eq_ignore_ascii_case("hsplit");
        let pane = EditorPane::new(1, &settings);
        Self {
            panes: vec![pane],
            active_pane: 0,
            split_vertical,
            settings,
            bindings,
            cmd_bar: None,
            shell_output: None,
            local_shell: None,
            help_open: false,
            hex_tab: false,
            pending_open: None,
            info: None,
            cmd_history: Vec::new(),
            want_close_tab: false,
            keyboard: true,
            term_editor: "auto".to_owned(),
            copy_on_select: false,
            other_tab_paths: Vec::new(),
            next_pane_id: 2,
        }
    }

    /// An editor tab that only edits bytes.
    pub fn new_hex() -> Self {
        let mut ed = Self::new();
        ed.hex_tab = true;
        ed.panes[0].mode = EditorMode::Hex;
        ed
    }

    /// The mode a file opens in here.
    fn file_mode(&self) -> EditorMode {
        if self.hex_tab { EditorMode::Hex } else { EditorMode::Visual }
    }

    pub fn demo() -> Self {
        let mut ed = Self::new();
        let sample = concat!(
            "// Acrux Editor — micro keybindings + settings.json\n",
            "use std::collections::HashMap;\n\n",
            "pub struct MetricsWriter {\n",
            "    batch_size: usize,\n",
            "    counters: HashMap<String, u64>,\n",
            "}\n\n",
            "impl MetricsWriter {\n",
            "    pub fn new(batch_size: usize) -> Self {\n",
            "        Self { batch_size, counters: HashMap::new() }\n",
            "    }\n\n",
            "    pub fn record(&mut self, key: &str, delta: u64) {\n",
            "        *self.counters.entry(key.to_owned()).or_insert(0) += delta;\n",
            "    }\n",
            "}\n",
        );
        let baseline = sample.replace("delta: u64", "value: u64");
        ed.panes[0].load_demo("src/db/writer.rs", EditorMode::Visual, sample, Some(&baseline));
        ed.panes[0].active_line = 14;
        ed
    }

    /// Creates an editor tab opened directly in Diff mode for a commit file snapshot.
    pub fn for_commit_diff(
        full_path: &str,
        old_label: String,
        new_label: String,
        old_content: String,
        new_content: String,
    ) -> Self {
        let mut ed = Self::new();
        ed.panes[0].load_demo(full_path, EditorMode::Diff, &new_content, Some(&old_content));
        ed.panes[0].diff.set_commit_diff(old_label, new_label, old_content, new_content);
        ed
    }

    pub fn active(&self) -> &EditorPane {
        &self.panes[self.active_pane.min(self.panes.len().saturating_sub(1))]
    }

    pub fn active_mut(&mut self) -> &mut EditorPane {
        let idx = self.active_pane.min(self.panes.len().saturating_sub(1));
        self.active_pane = idx;
        &mut self.panes[idx]
    }

    pub fn is_dirty(&self) -> bool {
        self.panes.iter().any(EditorPane::is_dirty)
    }

    pub fn tab_label(&self) -> String {
        let pane = self.active();
        let mut name = pane.display_name(self.settings.basename);
        if self.hex_tab {
            name = format!("{name} (hex)");
        }
        if self.is_dirty() {
            name = format!("{name} ●");
        }
        match self.linked() {
            Some(link) => format!("{} · {name}", link.name),
            None => name,
        }
    }

    pub fn open_path(&self) -> Option<&str> {
        self.active().open_path.as_deref()
    }

    pub fn handles_key(&self, key: Key, mods: Modifiers) -> bool {
        // When command/shell bar is open, Escape/Enter belong to the editor.
        if self.cmd_bar.is_some() && matches!(key, Key::Escape | Key::Enter) {
            return true;
        }
        // The hex grid pages itself; the global keymap would scroll a conversation instead.
        if self.active().mode == EditorMode::Hex && matches!(key, Key::PageUp | Key::PageDown) && !mods.alt && !mods.ctrl {
            return true;
        }
        self.bindings.lookup(key, mods).is_some_and(|a| !self.is_text_key(a))
    }

    /// A split-switching binding with nothing to switch to: the key keeps its usual text
    /// editing meaning (Ctrl+A selects all).
    pub fn is_text_key(&self, action: MicroAction) -> bool {
        action == MicroAction::SelectAll
            || (self.panes.len() < 2 && matches!(action, MicroAction::PreviousSplit | MicroAction::NextSplit))
    }

    pub fn open_file(&mut self, path: &Path, line: Option<usize>) {
        if path.to_str().is_none() {
            self.active_mut().file_error = Some(INVALID_PATH.into());
            return;
        }
        if self.active().protected().is_some() {
            return;
        }
        self.sync_splits();
        let mode = self.file_mode();
        let already_open = self.panes.iter().position(|pane| pane.open_path.as_deref().map(Path::new) == Some(path));
        if let Some(index) = already_open.filter(|&index| index != self.active_pane) {
            self.select_split(index);
        } else {
            if already_open.is_none() {
                self.active_mut().document = Arc::new(());
            }
            self.active_mut().load_file(path, mode);
        }
        if let Some(remote) = self.active_mut().remote.as_mut() {
            remote.goto = line;
        } else if let Some(ln) = line {
            if self.hex_tab {
                self.active_mut().hex.goto(ln);
            } else {
                self.active_mut().goto_line(ln);
            }
        }
    }

    pub fn close_active_pane(&mut self) -> Option<String> {
        if let Some(reason) = self.active().protected() {
            return Some(reason);
        }
        self.sync_splits();
        if self.panes.len() > 1 {
            self.panes.remove(self.active_pane);
            self.active_pane = self.active_pane.min(self.panes.len() - 1);
            self.active_mut().focus_editor = true;
        } else {
            self.want_close_tab = true;
        }
        None
    }

    /// Executes a micro action on the active pane; returns an optional toast message.
    pub fn apply_action(&mut self, action: MicroAction, ctx: &egui::Context, demo: bool) -> Option<Message> {
        if self.active().unreadable && matches!(action,
            MicroAction::Undo | MicroAction::Redo | MicroAction::CutLine | MicroAction::DuplicateLine
            | MicroAction::DeleteLine | MicroAction::MoveLinesUp | MicroAction::MoveLinesDown
            | MicroAction::IndentSelection | MicroAction::OutdentSelection | MicroAction::ToggleComment
        ) {
            return Some(Message::Error("File unavailable for editing".into()));
        }
        if self.active().mode == EditorMode::Diff {
            match action {
                MicroAction::FindNext | MicroAction::FindPrevious => {
                    self.active_mut().diff.step_hunk(action == MicroAction::FindNext);
                    return None;
                }
                MicroAction::Save
                | MicroAction::Reload
                | MicroAction::OpenFile
                | MicroAction::Quit
                | MicroAction::Escape
                | MicroAction::PreviousSplit
                | MicroAction::NextSplit
                | MicroAction::VSplit
                | MicroAction::HSplit
                | MicroAction::CommandMode
                | MicroAction::ShellMode
                | MicroAction::ToggleHelp
                | MicroAction::ZoomIn
                | MicroAction::ZoomOut
                | MicroAction::ResetZoom => {}
                _ => return None,
            }
        }
        if self.active().mode == EditorMode::Preview
            && !matches!(
                action,
                MicroAction::Save
                    | MicroAction::Reload
                    | MicroAction::OpenFile
                    | MicroAction::Quit
                    | MicroAction::Escape
                    | MicroAction::PreviousSplit
                    | MicroAction::NextSplit
                    | MicroAction::VSplit
                    | MicroAction::HSplit
                    | MicroAction::ToggleHelp
            )
        {
            return None;
        }
        if self.active().mode == EditorMode::Hex {
            let overlay_open = self.cmd_bar.is_some() || self.help_open;
            let hex = &mut self.active_mut().hex;
            match action {
                // Line editing would change the hidden text draft.
                MicroAction::CutLine
                | MicroAction::DuplicateLine
                | MicroAction::DeleteLine
                | MicroAction::MoveLinesUp
                | MicroAction::MoveLinesDown
                | MicroAction::IndentSelection
                | MicroAction::ToggleComment => return None,
                MicroAction::OutdentSelection => {
                    hex.toggle_side();
                    return None;
                }
                MicroAction::Escape if !overlay_open && hex.clear_selection() => return None,
                MicroAction::Find => return self.open_bar("find "),
                MicroAction::JumpLine => return self.open_bar("goto "),
                MicroAction::FindNext | MicroAction::FindPrevious => {
                    let found = hex.find_again(action == MicroAction::FindNext);
                    return (!found).then(|| Message::Error("No match (use find first)".into()));
                }
                _ => {}
            }
        }
        match action {
            MicroAction::Save => self.save_command(None, demo, false),
            MicroAction::Quit => self.close_active_pane().map(Message::Error),
            MicroAction::OpenFile => self.pick_and_open_file(),
            MicroAction::Reload => {
                if let Some(reason) = self.active().protected() {
                    return Some(Message::Error(reason));
                }
                if let Some(p) = self.active().open_path.clone() {
                    let mode = self.active().mode;
                    if !demo {
                        self.active_mut().load_file(Path::new(&p), mode);
                    }
                    self.open_feedback("Reloaded", &p)
                } else {
                    None
                }
            }
            MicroAction::Undo => {
                self.active_mut().undo();
                None
            }
            MicroAction::Redo => {
                self.active_mut().redo();
                None
            }
            MicroAction::CutLine => {
                let cut = self.active_mut().cut_lines();
                ctx.copy_text(cut);
                None
            }
            MicroAction::DuplicateLine => {
                self.active_mut().duplicate_lines();
                None
            }
            MicroAction::DeleteLine => {
                let _ = self.active_mut().cut_lines();
                None
            }
            MicroAction::MoveLinesUp => {
                self.active_mut().move_line(-1);
                None
            }
            MicroAction::MoveLinesDown => {
                self.active_mut().move_line(1);
                None
            }
            MicroAction::IndentSelection => {
                let ft = self.active().filetype();
                let ts = self.settings.tabsize_for(&ft);
                self.active_mut().indent_lines(false, ts);
                None
            }
            MicroAction::OutdentSelection => {
                let ft = self.active().filetype();
                let ts = self.settings.tabsize_for(&ft);
                self.active_mut().indent_lines(true, ts);
                None
            }
            MicroAction::ToggleComment => {
                self.active_mut().toggle_comment();
                None
            }
            MicroAction::Find => {
                let p = self.active_mut();
                p.find_open = !p.find_open;
                if p.find_open {
                    p.focus_find = true;
                }
                None
            }
            MicroAction::FindNext | MicroAction::FindPrevious => {
                let p = self.active_mut();
                p.step_match(action == MicroAction::FindNext);
                None
            }
            MicroAction::JumpLine => {
                let p = self.active_mut();
                p.find_open = true;
                if !p.find_query.starts_with(':') {
                    p.find_query = ":".to_owned();
                }
                p.focus_find = true;
                None
            }
            MicroAction::JumpToMatchingBrace => {
                let p = self.active_mut();
                if let Some((_, target_ln)) = matching_bracket_line(&p.draft, p.active_line) {
                    p.goto_line(target_ln);
                }
                None
            }
            MicroAction::SelectAll => None,
            MicroAction::PreviousSplit => {
                if self.panes.len() > 1 {
                    self.prev_split();
                    None
                } else {
                    Some(Message::Error("Only one split open (use > vsplit)".into()))
                }
            }
            MicroAction::NextSplit => {
                if self.panes.len() > 1 {
                    self.next_split();
                    None
                } else {
                    Some(Message::Error("Only one split open (use > vsplit)".into()))
                }
            }
            MicroAction::VSplit => {
                self.split_pane(true, None);
                None
            }
            MicroAction::HSplit => {
                self.split_pane(false, None);
                None
            }
            MicroAction::SpawnMultiCursorDown => {
                self.active_mut().spawn_cursor(true);
                None
            }
            MicroAction::SpawnMultiCursorUp => {
                self.active_mut().spawn_cursor(false);
                None
            }
            MicroAction::RemoveAllMultiCursors => {
                self.active_mut().clear_extra_cursors();
                None
            }
            MicroAction::CommandMode => self.open_bar(""),
            MicroAction::ShellMode => {
                self.cmd_bar = Some(CommandBar {
                    kind: BarKind::Shell,
                    input: String::new(),
                    focus_requested: true,
                    hist: None,
                });
                None
            }
            MicroAction::ToggleHelp => {
                self.help_open = !self.help_open;
                None
            }
            MicroAction::ToggleSoftWrap => {
                let p = self.active_mut();
                p.wrap = !p.wrap;
                None
            }
            MicroAction::ZoomIn => {
                self.active_mut().zoom_by(1.0);
                None
            }
            MicroAction::ZoomOut => {
                self.active_mut().zoom_by(-1.0);
                None
            }
            MicroAction::ResetZoom => {
                self.active_mut().reset_zoom();
                None
            }
            MicroAction::Escape => {
                if self.cmd_bar.take().is_some() {
                    self.active_mut().focus_editor = true;
                } else if self.help_open {
                    self.help_open = false;
                } else if self.shell_output.take().is_none()
                    && !self.active_mut().clear_extra_cursors()
                    && self.active().find_open
                {
                    self.active_mut().find_open = false;
                }
                None
            }
        }
    }

    /// Opens the command bar with `input` already typed.
    pub fn open_bar(&mut self, input: &str) -> Option<Message> {
        self.cmd_bar = Some(CommandBar { kind: BarKind::Command, input: input.to_owned(), focus_requested: true, hist: None });
        None
    }

    #[cfg(not(target_os = "android"))]
    pub fn pick_and_compare_file(&mut self) -> Option<Message> {
        if self.active().remote.is_some() {
            return self.open_bar("diff ");
        }
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = self.active().open_path.as_deref().and_then(|p| Path::new(p).parent())
            && dir.is_dir()
        {
            dialog = dialog.set_directory(dir);
        }
        let file = dialog.pick_file()?;
        self.compare_local_path(&file)
    }

    #[cfg(target_os = "android")]
    pub fn pick_and_compare_file(&mut self) -> Option<Message> {
        self.open_bar("diff ")
    }

    /// Loads `arg` (resolved relative to the open file's folder when relative) as the Diff baseline.
    pub fn compare_file(&mut self, arg: &str) -> Option<Message> {
        let arg = arg.trim();
        if arg.is_empty() {
            return None;
        }
        if self.active().remote.is_some() {
            let resolved = resolve_beside(self.active().open_path.as_deref().unwrap_or(""), arg);
            return self.active_mut().read_remote_compare(&resolved);
        }
        let target = resolve_local_beside(self.active().open_path.as_deref(), arg);
        self.compare_local_path(&target)
    }

    fn compare_local_path(&mut self, path: &Path) -> Option<Message> {
        match self.active_mut().diff.load_local_compare(path) {
            Ok(()) => Some(Message::Info(format!(
                "Comparing against {}",
                leaf_name(path.to_str().unwrap_or_default())
            ))),
            Err(err) => {
                self.active_mut().diff.compare_error = Some(err.clone());
                Some(Message::Error(err))
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    pub fn pick_and_open_file(&mut self) -> Option<Message> {
        if let Some(reason) = self.active().protected() {
            return Some(Message::Error(reason));
        }
        // The system's dialog only sees this computer.
        if self.active().remote.is_some() {
            return self.open_bar("open ");
        }
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = self.active().open_path.as_deref().and_then(|p| Path::new(p).parent())
            && dir.is_dir()
        {
            dialog = dialog.set_directory(dir);
        }
        let files = dialog.pick_files()?;
        if files.is_empty() {
            return None;
        }
        if files.iter().any(|file| file.to_str().is_none()) {
            return Some(Message::Error(INVALID_PATH.into()));
        }
        self.open_file(&files[0], None);
        let vertical = !self.settings.multiopen.eq_ignore_ascii_case("hsplit");
        for extra in files.iter().skip(1) {
            self.split_pane(vertical, Some(extra));
        }
        self.open_feedback("Opened", files[0].to_str()?)
    }

    #[cfg(target_os = "android")]
    pub fn pick_and_open_file(&mut self) -> Option<Message> {
        self.cmd_bar = Some(CommandBar {
            kind: BarKind::Command,
            input: "open ".to_owned(),
            focus_requested: true,
            hist: None,
        });
        None
    }

    /// Runs a `CommandMode` (`>`) or `ShellMode` (`$`) command line.
    pub fn run_bar_command(&mut self, kind: BarKind, raw: &str, ctx: &egui::Context, demo: bool) -> Option<Message> {
        let line = raw.trim();
        if line.is_empty() {
            return None;
        }
        if self.cmd_history.last().map(String::as_str) != Some(line) {
            self.cmd_history.push(line.to_owned());
        }
        match kind {
            BarKind::Shell => {
                if demo {
                    self.shell_output = Some(format!("$ {line}\n(shell output disabled in demo mode)"));
                    return None;
                }
                if self.active().remote.is_some() {
                    self.shell_remote(line);
                    return None;
                }
                self.start_local_shell(line, ctx);
                None
            }
            BarKind::Command => self.run_micro_command(line, ctx, demo),
        }
    }
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_a_wide_line_locks_the_buffer_without_overwriting_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.txt");
        let bytes = vec![b'a'; 1024 * 1024];
        std::fs::write(&path, &bytes).unwrap();
        for _ in 0..2 {
            let mut editor = EditorState::new();
            let pane = editor.active_mut();
            pane.load_file(&path, EditorMode::Visual);
            assert!(pane.unreadable && pane.draft.is_empty());
            assert!(pane.file_error.as_deref().unwrap().contains("Hex"));
            assert!(pane.save_file(false).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            pane.load_file(&path, EditorMode::Hex);
            assert!(!pane.unreadable && pane.file_error.is_none());
        }
        let mut editor = EditorState::new();
        let pane = editor.active_mut();
        let rows = format!("{}\n", "a".repeat(63)).repeat(16384);
        assert!(pane.apply_read(Ok(rows.into_bytes())));
        let boundary = "é".repeat(MAX_LINE_BYTES / 2);
        assert!(pane.apply_read(Ok(format!("{boundary}\r\n").into_bytes())));
        assert!(!pane.apply_read(Ok(format!("{boundary}a").into_bytes())));
    }

    #[test]
    fn markdown_preview_preserves_the_dirty_draft_and_undo_history() {
        for path in ["README.md", "GUIDE.MD#heading", "notes.markdown", "page.mdx", "docs.mkd"] {
            assert!(is_previewable(path));
        }
        for path in ["", "README", "main.rs", "notes.md.txt"] {
            assert!(!is_previewable(path));
        }

        let mut editor = EditorState::demo();
        let pane = editor.active_mut();
        pane.load_demo("README.md", EditorMode::Visual, "# Saved", None);
        pane.draft = "# Draft".into();
        pane.record_draft();
        assert!(pane.switch_text_mode(EditorMode::Preview));
        let ctx = egui::Context::default();
        let mut term = pane.clone();
        term.draft.clone_from(&term.saved_content);
        term.open_term("auto", true, &ctx).unwrap();
        assert!(term.save_file(true).is_err());
        assert!(term.switch_text_mode(EditorMode::Visual) && term.term.0.is_none());
        assert!(pane.is_dirty());
        editor.apply_action(MicroAction::Undo, &egui::Context::default(), true);
        let pane = editor.active_mut();
        assert_eq!(pane.draft, "# Draft");
        assert!(pane.switch_text_mode(EditorMode::Visual));
        pane.undo();
        assert_eq!(pane.draft, "# Saved");
        assert!(!pane.is_dirty());
    }

    #[test]
    fn remote_pane_opens_bridge_terminal_editor_and_reloads_on_exit() {
        let ctx = egui::Context::default();
        let link = crate::orbit::remote::link::PeerLink::demo("https://studio-linux.local:8787");
        let mut editor = EditorState::new();
        editor.link(link, "/home/sam/projects/weather-station".to_owned());
        editor.open_file(Path::new("src/main.rs"), None);
        editor.poll_remote();
        assert!(!editor.active().draft.is_empty());

        editor.active_mut().open_term("micro", false, &ctx).unwrap();
        assert_eq!(editor.active().mode, EditorMode::Terminal);
        let term = editor.active().term.0.as_ref().expect("remote terminal editor");
        assert_eq!(term.remote_editor.as_ref().and_then(|e| e.editor.as_deref()), Some("micro"));
        assert!(term.remote_editor.as_ref().is_some_and(|e| e.file.ends_with("src/main.rs")));

        assert!(editor.active_mut().switch_text_mode(EditorMode::Visual));
        assert!(editor.active().term.0.is_none());
        // Returning from remote terminal mode queues a remote reload and refreshes the buffer.
        editor.poll_remote();
        assert!(!editor.active().unreadable);
        assert!(!editor.active().draft.is_empty());
    }

    #[test]
    fn micro_editing_operations_work() {
        let mut ed = EditorState::demo();
        let p = ed.active_mut();
        p.draft = "fn main() {\n    let x = 1;\n}".into();
        p.saved_content = p.draft.clone();
        p.reset_history(&p.draft.clone());

        // Indent / dedent honours tabsize=4 from user's settings.json
        p.active_line = 2;
        let ts = ed.settings.tabsize_for("Rust");
        assert_eq!(ts, 4);
        ed.active_mut().indent_lines(false, ts);
        assert_eq!(ed.active().draft, "fn main() {\n        let x = 1;\n}");
        ed.active_mut().indent_lines(true, ts);
        assert_eq!(ed.active().draft, "fn main() {\n    let x = 1;\n}");

        // Multi-cursor spawn down + toggle comment
        ed.active_mut().active_line = 1;
        ed.active_mut().spawn_cursor(true);
        assert_eq!(ed.active().target_lines(), vec![1, 2]);
        ed.active_mut().toggle_comment();
        assert!(ed.active().draft.starts_with("// fn main() {\n    // let x = 1;\n"));
        ed.active_mut().toggle_comment();
        assert_eq!(ed.active().draft, "fn main() {\n    let x = 1;\n}");

        // Undo / redo
        ed.active_mut().duplicate_lines();
        assert!(ed.active().is_dirty());
        ed.active_mut().undo();
        assert!(!ed.active().is_dirty());
        ed.active_mut().redo();
        assert!(ed.active().is_dirty());
    }

    #[test]
    fn splits_and_navigation_work() {
        let mut ed = EditorState::demo();
        assert_eq!(ed.panes.len(), 1);
        ed.split_pane(true, None);
        assert_eq!(ed.panes.len(), 2);
        assert_eq!(ed.active_pane, 1);
        ed.prev_split();
        assert_eq!(ed.active_pane, 0);
        ed.next_split();
        assert_eq!(ed.active_pane, 1);
        ed.close_active_pane();
        assert_eq!(ed.panes.len(), 1);
        assert!(!ed.want_close_tab);
    }

    #[test]
    fn command_bar_runs_micro_and_hex_commands() {
        let ctx = egui::Context::default();
        let mut ed = EditorState::demo();
        assert_eq!(ed.complete_command("fi").as_deref(), Some("find"));
        assert_eq!(ed.complete_command("sav").as_deref(), Some("save "));
        assert!(matches!(ed.run_bar_command(BarKind::Command, "nope", &ctx, true), Some(Message::Error(_))));
        ed.run_bar_command(BarKind::Command, "term", &ctx, true);
        assert_eq!(ed.cmd_bar.as_ref().map(|b| b.kind), Some(BarKind::Shell));
        ed.run_bar_command(BarKind::Command, "goto 3:2", &ctx, true);
        assert_eq!(ed.active().active_line, 3);

        let mut hex = EditorState::new_hex();
        hex.active_mut().hex.load(vec![0, 1, 2, 3]);
        hex.run_bar_command(BarKind::Command, "goto 0x2", &ctx, true);
        assert_eq!(hex.active().hex.cursor, 2);
        hex.run_bar_command(BarKind::Command, "insert ff ee", &ctx, true);
        assert_eq!(hex.active().hex.bytes, vec![0, 1, 0xFF, 0xEE, 2, 3]);
    }
}
