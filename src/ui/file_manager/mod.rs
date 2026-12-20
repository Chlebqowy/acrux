//! File manager tab, ported from Orbit mobile (`agy-pocket/android-egui/src/file_manager.rs`)
//! and extended with local filesystem operations and full arrow-key navigation.

mod ls_colors;
pub(crate) use ls_colors::filename;
mod remote;
mod view;

use std::path::{Path, PathBuf};

use egui::{Key, Modifiers};

use crate::orbit::remote::link::PeerLink;
use crate::ui::editor::highlight::{detect_filetype, leaf_name};

pub use ls_colors::EntryStyle;
pub use view::show;
pub(crate) use view::dock;

/// Kind of item being created in the inline creator bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateKind {
    File,
    Dir,
}

/// One folder or file entry in the current directory listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    /// Resolved `LS_COLORS` style (computed once when listing the directory).
    pub ls_style: Option<EntryStyle>,
}

/// Actions the file manager asks the shell to perform after drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileAction {
    OpenEditor(PathBuf),
    /// Open it rendered in an editor tab (Markdown).
    OpenPreview(PathBuf),
    OpenExternal(PathBuf),
    OpenTerminal(PathBuf),
    LinkToChat(String),
    /// Show it in the inspector's Document card (Markdown).
    Pin(PathBuf),
    Toast(String),
}

/// Per-tab state for the file manager.
#[derive(Debug, Clone)]
pub struct FileManagerState {
    pub cwd: PathBuf,
    pub parent: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub path_input: String,
    pub dirs: Vec<DirEntry>,
    pub files: Vec<DirEntry>,
    /// Combined cursor index: `0..dirs.len()` are directories, `dirs.len()..` are files.
    pub selected_idx: usize,
    /// Scroll the selected row into view on the next frame (set by keyboard navigation).
    pub reveal: bool,
    pub creating: Option<CreateKind>,
    pub new_name: String,
    pub focus_new_name: bool,
    pub focus_path: bool,
    /// Path currently armed for moving to `.orbit-trash` (first press arms, second confirms).
    pub confirm_trash: Option<String>,
    pub dir_error: String,
    /// Demo mode uses an in-memory directory tree so screenshots and tests never touch disk.
    pub demo: bool,
    /// Browsing the linked computer: every path is one of its own and never touches this disk.
    pub remote: Option<PeerLink>,
    pending: Vec<remote::Pending>,
    /// When the listed folder last changed ([`Self::refresh_if_changed`]).
    stamp: Option<std::time::SystemTime>,
}

impl FileManagerState {
    pub fn new(start_dir: Option<PathBuf>) -> Self {
        let home = dirs::home_dir();
        let initial = start_dir
            .filter(|p| p.is_dir())
            .or_else(|| std::env::current_dir().ok())
            .or_else(|| home.clone())
            .unwrap_or_else(|| PathBuf::from("."));
        let mut state = Self {
            cwd: initial.clone(),
            parent: None,
            home,
            path_input: String::new(),
            dirs: Vec::new(),
            files: Vec::new(),
            selected_idx: 0,
            reveal: false,
            creating: None,
            new_name: String::new(),
            focus_new_name: false,
            focus_path: false,
            confirm_trash: None,
            dir_error: String::new(),
            demo: false,
            remote: None,
            pending: Vec::new(),
            stamp: None,
        };
        state.browse(&initial);
        state
    }

    /// Canned directory tree for `ACRUX_DEMO` screenshots and headless tests.
    pub fn demo() -> Self {
        let mut state = Self {
            cwd: PathBuf::from("~/projects/acrux"),
            parent: Some(PathBuf::from("~/projects")),
            home: Some(PathBuf::from("~")),
            path_input: "~/projects/acrux".to_owned(),
            dirs: Vec::new(),
            files: Vec::new(),
            selected_idx: 0,
            reveal: false,
            creating: None,
            new_name: String::new(),
            focus_new_name: false,
            focus_path: false,
            confirm_trash: None,
            dir_error: String::new(),
            demo: true,
            remote: None,
            pending: Vec::new(),
            stamp: None,
        };
        state.load_demo_dir("~/projects/acrux", None);
        state
    }

    fn load_demo_dir(&mut self, dir: &str, select_name: Option<&str>) {
        let dir = dir.trim_end_matches(['/', '\\']);
        let dir = if dir.is_empty() { "~" } else { dir };
        self.cwd = PathBuf::from(dir);
        self.path_input = dir.to_owned();
        self.confirm_trash = None;
        self.dir_error.clear();

        let (parent, dirs, files): (Option<&str>, &[&str], &[&str]) = match dir {
            "~" => (
                None,
                &["Documents", "Downloads", "projects"],
                &[".bashrc", ".gitconfig"],
            ),
            "~/projects" => (
                Some("~"),
                &["acrux", "agy-pocket", "agytui"],
                &["notes.md"],
            ),
            "~/projects/acrux/src" => (
                Some("~/projects/acrux"),
                &["components", "error", "layout", "orbit", "render", "ui"],
                &["app.rs", "config.rs", "keymap.rs", "lib.rs", "main.rs", "setup.rs", "sky.rs"],
            ),
            "~/projects/acrux/src/ui" => (
                Some("~/projects/acrux/src"),
                &["editor", "file_manager", "fx", "home", "inspector", "menus", "sidebar", "tabs"],
                &["commands.rs", "composer.rs", "files.rs", "mod.rs", "style.rs", "widgets.rs"],
            ),
            _ => (
                Some("~/projects"),
                &["android", "assets", "config", "docs", "examples", "src", "tests"],
                &[
                    "AGENTS.md",
                    "ARCHITECTURE.md",
                    "Cargo.lock",
                    "Cargo.toml",
                    "README.md",
                    "build.rs",
                    "install.ps1",
                    "install.sh",
                ],
            ),
        };

        self.parent = parent.map(PathBuf::from);
        self.dirs = dirs
            .iter()
            .map(|name| DirEntry {
                name: (*name).to_owned(),
                path: format!("{dir}/{name}"),
                ls_style: ls_colors::style_for_virtual(name, true),
            })
            .collect();
        self.files = files
            .iter()
            .map(|name| DirEntry {
                name: (*name).to_owned(),
                path: format!("{dir}/{name}"),
                ls_style: ls_colors::style_for_virtual(name, false),
            })
            .collect();
        self.restore_selection(select_name);
    }

    pub fn tab_label(&self) -> String {
        let name = leaf_name(&self.path_input);
        let label = if name.is_empty() { "Files".to_owned() } else { format!("Files · {name}") };
        match &self.remote {
            Some(link) => format!("{} · {label}", link.name),
            None => label,
        }
    }

    pub fn total_entries(&self) -> usize {
        self.dirs.len() + self.files.len()
    }

    /// Returns `(entry, is_dir)` for the currently selected row.
    pub fn selected_entry(&self) -> Option<(&DirEntry, bool)> {
        if self.selected_idx < self.dirs.len() {
            self.dirs.get(self.selected_idx).map(|d| (d, true))
        } else {
            self.files.get(self.selected_idx - self.dirs.len()).map(|f| (f, false))
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        let total = self.total_entries();
        if total == 0 {
            self.selected_idx = 0;
            return;
        }
        self.selected_idx = self.selected_idx.saturating_add_signed(delta).min(total - 1);
        self.reveal = true;
        self.confirm_trash = None;
    }

    pub fn select_first(&mut self) {
        self.selected_idx = 0;
        self.reveal = true;
        self.confirm_trash = None;
    }

    pub fn select_last(&mut self) {
        self.selected_idx = self.total_entries().saturating_sub(1);
        self.reveal = true;
        self.confirm_trash = None;
    }

    fn restore_selection(&mut self, select_name: Option<&str>) {
        if let Some(target) = select_name {
            if let Some(i) = self.dirs.iter().position(|d| d.name.eq_ignore_ascii_case(target)) {
                self.selected_idx = i;
                self.reveal = true;
                return;
            }
            if let Some(i) = self.files.iter().position(|f| f.name.eq_ignore_ascii_case(target)) {
                self.selected_idx = self.dirs.len() + i;
                self.reveal = true;
                return;
            }
        }
        self.selected_idx = self.selected_idx.min(self.total_entries().saturating_sub(1));
    }

    /// Expands leading `~` and navigates to the given directory path string.
    pub fn browse_str(&mut self, raw: &str) {
        let trimmed = raw.trim();
        // The other computer expands `~` and relative paths itself.
        if self.remote.is_some() {
            self.list(trimmed, None);
            return;
        }
        if self.demo {
            let target = if trimmed.is_empty() { "~" } else { trimmed };
            self.load_demo_dir(target, None);
            return;
        }
        let target = if trimmed.is_empty() {
            self.home.clone().unwrap_or_else(|| PathBuf::from("."))
        } else if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
            self.home.as_ref().map(|h| h.join(rest)).unwrap_or_else(|| PathBuf::from(trimmed))
        } else if trimmed == "~" {
            self.home.clone().unwrap_or_else(|| PathBuf::from("."))
        } else {
            let p = PathBuf::from(trimmed);
            if p.is_absolute() { p } else { self.cwd.join(p) }
        };
        self.browse(&target);
    }

    pub fn browse(&mut self, target: &Path) {
        self.browse_and_select(target, None);
    }

    fn local_name(&mut self, name: std::ffi::OsString) -> Option<String> {
        name.into_string().map_err(|_| {
            self.dir_error = "Some filenames are not valid UTF-8 and are hidden".into();
        }).ok()
    }

    fn browse_and_select(&mut self, target: &Path, select_name: Option<&str>) {
        if self.remote.is_some() {
            self.list(&target.to_string_lossy(), select_name);
            return;
        }
        if self.demo {
            self.load_demo_dir(&target.to_string_lossy(), select_name);
            return;
        }
        self.confirm_trash = None;
        self.dir_error.clear();

        let canonical = std::fs::canonicalize(target)
            .map(strip_windows_verbatim)
            .unwrap_or_else(|_| target.to_path_buf());

        if canonical.to_str().is_none() {
            self.dir_error = "Unsupported directory path encoding".into();
            return;
        }
        let read = match std::fs::read_dir(&canonical) {
            Ok(rd) => rd,
            Err(e) => {
                self.dir_error = format!("Could not open {}: {e}", target.display());
                return;
            }
        };

        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for entry in read.flatten() {
            let path = entry.path();
            let Some(name) = self.local_name(entry.file_name()) else { continue };
            let Ok(path_str) = path.clone().into_os_string().into_string() else { continue };
            let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or_else(|_| path.is_dir());
            let ls_style = ls_colors::style_for_local(&path);
            if is_dir {
                dirs.push(DirEntry { name, path: path_str, ls_style });
            } else {
                files.push(DirEntry { name, path: path_str, ls_style });
            }
        }
        dirs.sort_by_key(|a| a.name.to_ascii_lowercase());
        files.sort_by_key(|a| a.name.to_ascii_lowercase());

        self.cwd = canonical.clone();
        self.parent = canonical.parent().map(Path::to_path_buf);
        self.path_input = canonical.to_string_lossy().into_owned();
        self.dirs = dirs;
        self.files = files;
        self.stamp = modified(&self.cwd);
        self.selected_idx = 0;
        self.restore_selection(select_name);
    }

    pub fn go_up(&mut self) {
        let Some(parent) = self.parent.clone() else { return };
        // `leaf_name` splits at either separator: the path may be another system's.
        let cwd = self.cwd.to_string_lossy();
        let child_name = Some(leaf_name(&cwd).to_owned()).filter(|name| !name.is_empty());
        self.browse_and_select(&parent, child_name.as_deref());
    }

    pub fn go_home(&mut self) {
        let home = self.home.clone().unwrap_or_else(|| PathBuf::from("~"));
        self.browse(&home);
    }

    pub fn refresh(&mut self) {
        let current_name = self.selected_entry().map(|(e, _)| e.name.clone());
        let cwd = self.cwd.clone();
        self.browse_and_select(&cwd, current_name.as_deref());
    }

    /// Reads the folder again if something was added, removed or renamed in it. Leaves a path or
    /// a new name being typed, the scroll position and an armed delete alone.
    pub fn refresh_if_changed(&mut self) {
        let typing = self.creating.is_some() || self.path_input != self.cwd.to_string_lossy();
        if self.demo || self.remote.is_some() || typing || modified(&self.cwd) == self.stamp {
            return;
        }
        let (reveal, armed) = (self.reveal, self.confirm_trash.take());
        self.refresh();
        // A folder that is gone keeps its last listing; don't try again each time.
        self.stamp = modified(&self.cwd);
        self.reveal = reveal;
        self.confirm_trash = armed.filter(|path| self.files.iter().any(|f| f.path == *path));
    }

    /// Creates a new file or folder inside `self.cwd`, refreshes, and selects it.
    pub fn create_item(&mut self, kind: CreateKind, name: &str) -> Result<PathBuf, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Name cannot be empty".to_owned());
        }
        if name == "." || name == ".." || name.contains(['/', '\\']) {
            return Err("Enter a single file or folder name".to_owned());
        }
        if self.demo {
            let path = format!("{}/{}", self.path_input.trim_end_matches('/'), name);
            match kind {
                CreateKind::Dir => {
                    if !self.dirs.iter().any(|d| d.name == name) {
                        self.dirs.push(DirEntry {
                            name: name.to_owned(),
                            path: path.clone(),
                            ls_style: ls_colors::style_for_virtual(name, true),
                        });
                        self.dirs.sort_by_key(|a| a.name.to_ascii_lowercase());
                    }
                }
                CreateKind::File => {
                    if !self.files.iter().any(|f| f.name == name) {
                        self.files.push(DirEntry {
                            name: name.to_owned(),
                            path: path.clone(),
                            ls_style: ls_colors::style_for_virtual(name, false),
                        });
                        self.files.sort_by_key(|a| a.name.to_ascii_lowercase());
                    }
                }
            }
            self.creating = None;
            self.new_name.clear();
            self.restore_selection(Some(name));
            return Ok(PathBuf::from(path));
        }
        if self.remote.is_some() {
            self.create_remote(kind, name);
            return Ok(PathBuf::from(name));
        }

        let target = self.cwd.join(name);
        if target.exists() {
            return Err(format!("{name} already exists"));
        }
        match kind {
            CreateKind::Dir => {
                std::fs::create_dir(&target).map_err(|e| format!("Could not create folder {name}: {e}"))?;
            }
            CreateKind::File => {
                std::fs::File::create_new(&target).map_err(|e| format!("Could not create file {name}: {e}"))?;
            }
        }
        self.creating = None;
        self.new_name.clear();
        let cwd = self.cwd.clone();
        self.browse_and_select(&cwd, Some(name));
        Ok(target)
    }

    /// Moves `path` into `<parent>/.orbit-trash/<name>` (matching Orbit mobile's bridge).
    pub fn trash_item(&mut self, path: &str) -> Result<String, String> {
        self.confirm_trash = None;
        let name = leaf_name(path).to_owned();
        if self.demo {
            self.files.retain(|f| f.path != path);
            self.selected_idx = self.selected_idx.min(self.total_entries().saturating_sub(1));
            return Ok(format!("Moved {name} to .orbit-trash"));
        }
        if self.remote.is_some() {
            return Ok(self.trash_remote(path));
        }
        let src = Path::new(path);
        let parent = src.parent().unwrap_or(&self.cwd);
        let trash_dir = parent.join(".orbit-trash");
        std::fs::create_dir_all(&trash_dir).map_err(|e| format!("Could not create .orbit-trash: {e}"))?;
        if !std::fs::symlink_metadata(&trash_dir).is_ok_and(|m| m.is_dir()) {
            return Err("Expected .orbit-trash to be a directory".into());
        }
        // A hard link reserves the name without replacing a previous recovery copy.
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or(&name);
        let ext = src.extension().and_then(|s| s.to_str());
        for n in 0..10_000 {
            let dest = match (n, ext) {
                (0, _) => trash_dir.join(&name),
                (_, Some(e)) => trash_dir.join(format!("{stem}-{n}.{e}")),
                _ => trash_dir.join(format!("{stem}-{n}")),
            };
            match std::fs::hard_link(src, dest) {
                Ok(()) => {
                    std::fs::remove_file(src).map_err(|e| format!("Could not remove {name}: {e}"))?;
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 9999 => continue,
                Err(e) => return Err(format!("Could not move {name} to .orbit-trash: {e}")),
            }
        }
        let cwd = self.cwd.clone();
        let keep_idx = self.selected_idx;
        self.browse(&cwd);
        self.selected_idx = keep_idx.min(self.total_entries().saturating_sub(1));
        Ok(format!("Moved {name} to .orbit-trash"))
    }

    /// Keys claimed by the file manager so global keymap shortcuts (like PageUp/PageDown for
    /// conversation scroll or Ctrl+L for composer mode) don't swallow them while browsing files.
    pub fn handles_key(&self, key: Key, mods: Modifiers) -> bool {
        if (mods.ctrl || mods.command) && !mods.alt && !mods.shift && key == Key::L {
            return true;
        }
        if mods.alt && !mods.ctrl && !mods.command && !mods.shift && matches!(key, Key::D | Key::T) {
            return true;
        }
        if mods.ctrl || mods.command || mods.alt {
            return false;
        }
        matches!(
            key,
            Key::Tab
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::ArrowLeft
                | Key::ArrowRight
                | Key::PageUp
                | Key::PageDown
                | Key::Home
                | Key::End
                | Key::Enter
                | Key::Backspace
                | Key::Delete
                | Key::Escape
                | Key::Slash
                | Key::P
                | Key::T
        )
    }
}

fn modified(dir: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(dir).and_then(|meta| meta.modified()).ok()
}

/// Strip Windows `\\?\` verbatim prefix from `canonicalize()` so paths stay readable.
fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path
}

/// Whether clicking/pressing Enter on `path` should open it in Acrux's built-in Editor
/// rather than the OS default app.
pub fn open_in_editor_by_default(path: &str) -> bool {
    if detect_filetype(path) != "Plain Text" {
        return true;
    }
    let name = leaf_name(path).to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "readme" | "license" | "makefile" | "dockerfile" | "cargo.lock" | ".gitignore" | ".env"
    ) {
        return true;
    }
    matches!(
        Path::new(&name).extension().and_then(|e| e.to_str()),
        Some(
            "txt"
                | "md"
                | "markdown"
                | "ron"
                | "toml"
                | "json"
                | "yaml"
                | "yml"
                | "ini"
                | "cfg"
                | "conf"
                | "log"
                | "csv"
                | "tsv"
                | "env"
                | "ps1"
                | "sh"
                | "zsh"
                | "fish"
                | "bat"
                | "cmd"
                | "nix"
                | "zig"
                | "wgsl"
                | "glsl"
                | "lua"
                | "luau"
                | "svg"
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_navigation_and_arrow_selection() {
        let mut fm = FileManagerState::demo();
        assert!(!fm.dirs.is_empty());
        assert!(!fm.files.is_empty());
        assert_eq!(fm.selected_idx, 0);

        // Move down into files
        let total = fm.total_entries();
        fm.move_selection(1);
        assert_eq!(fm.selected_idx, 1);
        fm.select_last();
        assert_eq!(fm.selected_idx, total - 1);
        fm.select_first();
        assert_eq!(fm.selected_idx, 0);

        // Enter `src` directory and go back up — cursor should land on `src` again.
        let src_idx = fm.dirs.iter().position(|d| d.name == "src").unwrap();
        fm.selected_idx = src_idx;
        let src_path = fm.dirs[src_idx].path.clone();
        fm.browse_str(&src_path);
        assert_eq!(fm.path_input, "~/projects/acrux/src");
        assert!(fm.files.iter().any(|f| f.name == "setup.rs"));

        fm.go_up();
        assert_eq!(fm.path_input, "~/projects/acrux");
        assert_eq!(fm.selected_entry().map(|(e, _)| e.name.as_str()), Some("src"));
    }

    #[test]
    fn local_create_browse_and_trash() {
        let root = std::env::temp_dir().join(format!("acrux-fm-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let mut fm = FileManagerState::new(Some(root.clone()));
        assert_eq!(fm.total_entries(), 0);

        let dir_path = fm.create_item(CreateKind::Dir, "alpha").unwrap();
        assert!(dir_path.is_dir());
        assert_eq!(fm.dirs.len(), 1);
        assert_eq!(fm.selected_entry().map(|(e, is_dir)| (e.name.as_str(), is_dir)), Some(("alpha", true)));

        let file_path = fm.create_item(CreateKind::File, "hello.rs").unwrap();
        assert!(file_path.is_file());
        assert_eq!(fm.files.len(), 1);
        assert_eq!(fm.selected_entry().map(|(e, is_dir)| (e.name.as_str(), is_dir)), Some(("hello.rs", false)));

        // Enter alpha, then go up — cursor lands back on alpha.
        fm.browse(&dir_path);
        assert_eq!(fm.total_entries(), 0);
        fm.go_up();
        assert_eq!(fm.selected_entry().map(|(e, _)| e.name.as_str()), Some("alpha"));

        // Another program's file appears without moving the selection.
        fm.restore_selection(Some("hello.rs"));
        fm.refresh_if_changed();
        std::fs::write(root.join("aaa.txt"), "").unwrap();
        fm.stamp = None;
        fm.refresh_if_changed();
        assert_eq!(fm.files.len(), 2);
        assert_eq!(fm.selected_entry().map(|(e, _)| e.name.as_str()), Some("hello.rs"));
        std::fs::remove_file(root.join("aaa.txt")).unwrap();
        fm.refresh();

        // Trash hello.rs into .orbit-trash
        let msg = fm.trash_item(&file_path.to_string_lossy()).unwrap();
        assert!(msg.contains(".orbit-trash"));
        assert!(!file_path.exists());
        assert!(root.join(".orbit-trash").join("hello.rs").is_file());
        std::fs::write(&file_path, "second").unwrap();
        fm.trash_item(file_path.to_str().unwrap()).unwrap();
        assert_eq!(std::fs::read(root.join(".orbit-trash/hello.rs")).unwrap(), b"");
        assert_eq!(std::fs::read(root.join(".orbit-trash/hello-1.rs")).unwrap(), b"second");
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let invalid = std::ffi::OsStr::from_bytes(b"bad\xff");
            let created = std::fs::write(root.join(invalid), "one");
            std::fs::write(root.join("bad�"), "two").unwrap();
            fm.browse(&root);
            if let Err(error) = created {
                // APFS rejects invalid bytes before read_dir can expose them.
                assert!(cfg!(target_os = "macos") && error.raw_os_error() == Some(92), "{error}");
                assert_eq!(fm.local_name(invalid.to_owned()), None);
            }
            assert_eq!(fm.files.iter().filter(|e| e.name == "bad�").count(), 1);
            assert!(!fm.dir_error.is_empty());
        }

        let _ = std::fs::remove_dir_all(&root);
    }
}
