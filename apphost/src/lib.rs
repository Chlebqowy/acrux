//! Hosts other applications' windows inside one of ours: the engine behind Acrux's app tabs.
//!
//! * **Windows**: the app's top-level window becomes a child of a container window inside ours
//!   (`SetParent`), without its frame. Real embedding: it moves, hides and clips with the tab.
//! * **Linux, X11** (XWayland included): the same with `ReparentWindow`.
//! * **Linux, Wayland**: a Wayland client can't hold another client's surface, so embedding needs
//!   our window on XWayland ([`Parent::Wayland`] says so). Apps launched from an X11 parent get
//!   X11 backends ([`Launch`]), so they stay embeddable on a Wayland desktop.
//! * **macOS**: no app may hold another app's window either. The window is *docked* instead:
//!   the Accessibility API keeps it on the tab's rectangle, hides it with the tab and raises it.
//!
//! Everything runs on the UI thread: call [`Hosted::update`] every frame the tab exists.

pub mod memory;
mod process;

#[cfg(windows)]
#[path = "windows.rs"]
mod sys;

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
#[path = "x11.rs"]
mod sys;

#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod sys;

#[cfg(not(any(windows, all(unix, not(target_os = "android")))))]
#[path = "other.rs"]
mod sys;

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// A native window, as the platform names it (HWND, X11 window id, or `pid << 32 | index` on
/// macOS).
pub type WindowId = u64;

/// Native capture state for the shown window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct InputCapture {
    pub ready: bool,
    pub active: bool,
    pub released: bool,
    pub toggle_fullscreen: bool,
}

/// Whether the reserved shortcuts take Shift too (Linux: plain Ctrl+Alt+Fn switches virtual
/// terminals).
pub const SHORTCUT_SHIFT: bool = cfg!(not(any(windows, target_os = "macos")));

/// Gives the keyboard back from a captured app, as shown to the user.
pub const RELEASE_CHORD: &str = if cfg!(windows) {
    "Ctrl+Alt+F12"
} else if cfg!(target_os = "macos") {
    "Control+Option+F12"
} else {
    "Ctrl+Alt+Shift+F12"
};

/// Toggles an app tab's fullscreen, as shown to the user.
pub const FULLSCREEN_CHORD: &str = if cfg!(windows) {
    "Ctrl+Alt+F11"
} else if cfg!(target_os = "macos") {
    "Control+Option+F11"
} else {
    "Ctrl+Alt+Shift+F11"
};

/// How long a launched app may take to show a window.
const SEARCH_FOR: Duration = Duration::from_secs(30);
/// How often to look for it meanwhile.
const SEARCH_EVERY: Duration = Duration::from_millis(250);
/// Re-applies the place now and then, in case the app moved itself.
const REAPPLY_EVERY: Duration = Duration::from_millis(1000);
/// Faster cadence while a newly placed or moved window is still settling into its target rect.
const SETTLE_EVERY: Duration = Duration::from_millis(100);

/// The window that hosts the apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Parent {
    #[default]
    Unknown,
    /// An HWND.
    Win32(isize),
    /// An X11 window id.
    X11(u32),
    /// A macOS window (docking needs nothing from it).
    AppKit,
    /// A native Wayland window: can't host anything.
    Wayland,
    Other,
}

impl Parent {
    pub fn of(window: &impl HasWindowHandle) -> Self {
        match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => Self::Win32(h.hwnd.get()),
            // `c_ulong`: 32 bits on Windows, 64 on Linux; X11 ids fit in 32.
            #[allow(clippy::unnecessary_cast)]
            Ok(RawWindowHandle::Xlib(h)) => Self::X11(h.window as u32),
            Ok(RawWindowHandle::Xcb(h)) => Self::X11(h.window.get()),
            Ok(RawWindowHandle::AppKit(_)) => Self::AppKit,
            Ok(RawWindowHandle::Wayland(_)) => Self::Wayland,
            _ => Self::Other,
        }
    }

    /// Why app tabs can't work with this window, if they can't.
    pub fn unsupported(self) -> Option<&'static str> {
        match self {
            Self::Win32(_) | Self::X11(_) | Self::AppKit => None,
            Self::Wayland => Some(
                "Wayland doesn't let one app hold another's window. Turn on \"Run on X11 (XWayland)\" in \
                 Settings > General and restart Acrux: apps then open inside their tabs.",
            ),
            Self::Unknown | Self::Other => Some("This platform can't hold other apps' windows."),
        }
    }

    /// Whether apps follow the tab as separate windows instead of being inside it (macOS).
    pub fn docks(self) -> bool {
        self == Self::AppKit
    }
}

/// Where the tab shows its app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// `[x, y, width, height]` in physical pixels inside the parent's client area (Windows, X11).
    pub client: [i32; 4],
    /// The same rectangle in points on the screen, top-left origin (macOS docking). `None`
    /// where the window's position isn't known.
    pub screen: Option<[f32; 4]>,
}

/// A program to start in a tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

impl Launch {
    /// Reads a command line: words split on spaces, `"double"` or `'single'` quotes keep
    /// spaces. `None` when it is empty.
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut quote = None;
        let mut started = false;
        for c in line.trim().chars() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), c) => word.push(c),
                (None, '"' | '\'') => {
                    quote = Some(c);
                    started = true;
                }
                (None, c) if c.is_whitespace() => {
                    if started || !word.is_empty() {
                        words.push(std::mem::take(&mut word));
                    }
                    started = false;
                }
                (None, c) => word.push(c),
            }
        }
        if started || !word.is_empty() {
            words.push(word);
        }
        let mut words = words.into_iter();
        let program = words.next().filter(|p| !p.is_empty())?;
        Some(Self { program, args: words.collect(), cwd: None })
    }

    /// The command line again, quoted where needed (what [`Launch::parse`] reads back).
    pub fn line(&self) -> String {
        std::iter::once(&self.program)
            .chain(&self.args)
            .map(|w| if w.is_empty() || w.contains(char::is_whitespace) { format!("\"{w}\"") } else { w.clone() })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The program's name without folders or extension, lower case: matched against the
    /// executables of new windows (launchers often hand over to another process).
    pub fn stem(&self) -> String {
        process::stem(&self.program)
    }
}

/// A window of another app, for the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub pid: u32,
    /// Its executable's name (see [`Launch::stem`]).
    pub program: String,
}

/// The windows other apps show now, for attaching one to a tab.
pub fn windows() -> Vec<WindowInfo> {
    sys::list()
}

/// Gives the keyboard back to the parent window (after a click outside the app).
pub fn unfocus(parent: Parent) {
    sys::unfocus(parent);
}

/// Where a hosted app stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Started; its window hasn't appeared yet.
    Waiting,
    /// Its window is in the tab (or docked on it).
    Shown,
    /// The window was closed, or given back to the desktop.
    Closed,
    Failed(String),
}

enum Target {
    /// A window of the started program: from its process family or with its executable's
    /// name, and not open before the start.
    Launched { family: HashSet<u32>, stem: String, before: HashSet<WindowId> },
    /// A window that already exists.
    Window(WindowId),
}

/// One app in one tab.
pub struct Hosted {
    target: Target,
    child: Option<Child>,
    started: Instant,
    searched: Option<Instant>,
    window: Option<sys::Embedded>,
    status: Status,
    /// Started by us: closed with the tab. An attached window is only given back.
    owned: bool,
    applied: Option<(Option<Place>, Instant)>,
    title: String,
    titled: Option<Instant>,
}

impl Hosted {
    /// Starts `launch` for a tab of `parent`.
    pub fn launch(parent: Parent, launch: &Launch) -> std::io::Result<Self> {
        let before = sys::list().into_iter().map(|w| w.id).collect();
        let child = process::spawn(launch, parent)?;
        let family = HashSet::from([child.id()]);
        Ok(Self::new(Target::Launched { family, stem: launch.stem(), before }, Some(child), true))
    }

    /// Takes over an open window (from [`windows`]).
    pub fn attach(window: WindowId) -> Self {
        Self::new(Target::Window(window), None, false)
    }

    fn new(target: Target, child: Option<Child>, owned: bool) -> Self {
        Self {
            target,
            child,
            started: Instant::now(),
            searched: None,
            window: None,
            status: Status::Waiting,
            owned,
            applied: None,
            title: String::new(),
            titled: None,
        }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// The window's title (empty until it is shown).
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Finds and takes the window, then keeps it on `place` (`None`: hidden). Call it every
    /// frame while the tab exists. Returns whether the status changed.
    pub fn update(&mut self, parent: Parent, place: Option<Place>) -> bool {
        let before = self.status.clone();
        match self.status {
            Status::Waiting => {
                self.search(parent);
                if self.status == Status::Shown {
                    self.keep(parent, place);
                }
            }
            Status::Shown => self.keep(parent, place),
            Status::Closed | Status::Failed(_) => {}
        }
        self.status != before
    }

    fn search(&mut self, parent: Parent) {
        if let Some(why) = parent.unsupported() {
            self.status = Status::Failed(why.to_owned());
            return;
        }
        let now = Instant::now();
        if self.searched.is_some_and(|at| now - at < SEARCH_EVERY) {
            return;
        }
        self.searched = Some(now);
        let exited = self.child.as_mut().and_then(|c| c.try_wait().ok().flatten());
        let found = match &mut self.target {
            Target::Window(id) => Some(*id),
            Target::Launched { family, stem, before } => {
                process::grow(family);
                sys::list()
                    .into_iter()
                    .filter(|w| !before.contains(&w.id))
                    .find(|w| family.contains(&w.pid) || (!stem.is_empty() && w.program == *stem))
                    .map(|w| w.id)
            }
        };
        match found {
            Some(id) => match sys::embed(parent, id) {
                Ok(window) => {
                    self.window = Some(window);
                    self.status = Status::Shown;
                    self.applied = None;
                    self.titled = None;
                }
                Err(why) => self.status = Status::Failed(why),
            },
            None if now - self.started > SEARCH_FOR => {
                self.status = Status::Failed(match exited {
                    Some(code) if !code.success() => format!("It exited ({code}) without showing a window."),
                    _ => "No window of it appeared.".to_owned(),
                });
            }
            None => {}
        }
    }

    fn keep(&mut self, parent: Parent, place: Option<Place>) {
        let Some(window) = &mut self.window else { return };
        if !sys::alive(window) {
            if let Some(window) = self.window.take() {
                sys::release(window);
            }
            self.status = Status::Closed;
            return;
        }
        let now = Instant::now();
        let drifting = place.is_some() && sys::needs_place(window);
        let stale = match self.applied {
            Some((applied, at)) => {
                applied != place
                    || (drifting && now - at >= SETTLE_EVERY)
                    || (place.is_some() && now - at > REAPPLY_EVERY)
            }
            None => true,
        };
        if stale {
            sys::place(window, parent, place);
            self.applied = Some((place, now));
        }
        if self.titled.is_none_or(|at| now - at > REAPPLY_EVERY) {
            self.title = sys::title(window);
            self.titled = Some(now);
        }
    }

    /// Gives the app the keyboard.
    pub fn focus(&mut self) {
        if let Some(window) = &self.window {
            sys::focus(window);
        }
    }

    pub fn has_keyboard_focus(&self) -> bool {
        #[cfg(any(windows, all(unix, not(target_os = "android"))))]
        if let Some(window) = &self.window {
            return sys::has_keyboard_focus(window);
        }
        false
    }

    /// Updates the native capture for the visible window. The release chord returns focus to
    /// the host without hiding the window. Only Win32 also confines the pointer.
    pub fn capture_input(&mut self, parent: Parent, wake: impl Fn() + Send + 'static) -> InputCapture {
        #[cfg(any(windows, all(unix, not(target_os = "android"))))]
        if self.applied.is_some_and(|(place, _)| place.is_some()) && let Some(window) = &mut self.window {
            return sys::capture_input(window, parent, wake);
        }
        let _ = (parent, wake);
        InputCapture::default()
    }

    /// Whether the OS cursor is currently owned by the hosted app (inside its view or held by
    /// its mouse capture during a drag).
    pub fn cursor_inside(&self) -> bool {
        self.window.as_ref().is_some_and(sys::cursor_inside)
    }

    /// Whether the hosted window is still settling into its target rectangle.
    pub fn settling(&self) -> bool {
        self.window.as_ref().is_some_and(sys::needs_place)
    }

    /// Hands the window back to the desktop as a normal window; the tab is done with it.
    pub fn release(&mut self) {
        if let Some(window) = self.window.take() {
            sys::release(window);
        }
        self.child = None;
        self.owned = false;
        self.status = Status::Closed;
    }

    /// Asks the app to close its window (it may ask to save first).
    pub fn close(&mut self) {
        // Restoring focus can reorder AXWindows. Keep the actual macOS window alive
        // through release and close, including when a save dialog cancels the close.
        #[cfg(target_os = "macos")]
        if let Some(window) = self.window.take() {
            sys::close(window);
        }
        #[cfg(not(target_os = "macos"))]
        let id = self.window.as_ref().map(sys::Embedded::id);
        self.release();
        #[cfg(not(target_os = "macos"))]
        if let Some(id) = id {
            sys::close(id);
        }
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        if self.owned { self.close() } else { self.release() }
    }
}

/// How a hosted app is started.
pub(crate) fn command(launch: &Launch, parent: Parent) -> Command {
    let mut cmd = Command::new(&launch.program);
    cmd.args(&launch.args);
    if let Some(cwd) = launch.cwd.as_ref().filter(|d| d.is_dir()) {
        cmd.current_dir(cwd);
    }
    // On a Wayland desktop with our window on XWayland: X11 backends, or the app opens a
    // Wayland window that can't be embedded.
    if matches!(parent, Parent::X11(_)) && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        cmd.env_remove("WAYLAND_DISPLAY")
            .env("GDK_BACKEND", "x11")
            .env("QT_QPA_PLATFORM", "xcb")
            .env("SDL_VIDEODRIVER", "x11")
            .env("MOZ_ENABLE_WAYLAND", "0")
            .env("ELECTRON_OZONE_PLATFORM_HINT", "x11");
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_command_lines() {
        let l = Launch::parse(r#"  code --new-window "C:/My Projects/x" '' "#).unwrap();
        assert_eq!(l.program, "code");
        assert_eq!(l.args, ["--new-window", "C:/My Projects/x", ""]);
        assert_eq!(Launch::parse(&l.line()).unwrap(), l);
        assert!(Launch::parse("   ").is_none());
        assert_eq!(Launch::parse("notepad").unwrap().stem(), "notepad");
        assert_eq!(Launch::parse(r"C:\Windows\System32\Notepad.EXE").unwrap().stem(), "notepad");
        assert_eq!(Launch::parse("/Applications/TextEdit.app").unwrap().stem(), "textedit");
    }

    #[test]
    fn wayland_explains_itself() {
        assert!(Parent::Wayland.unsupported().is_some());
        assert!(Parent::Win32(1).unsupported().is_none());
        assert!(Parent::AppKit.docks());
    }
}
