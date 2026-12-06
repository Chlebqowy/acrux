//! App tabs: another application's window inside Acrux, held by the `apphost` crate (Win32 and
//! X11 reparenting, macOS docking). A tab either starts a command or takes over a window that is
//! already open (the new-tab picker's "App" list, `tabs::apps`).
//!
//! The native window always sits on top of what egui paints, so it is hidden while a menu or
//! dialog is open and kept clear of the mode guide (`view`). Tabs in the background are hidden
//! every frame ([`hide_background`]). A started app is closed with its tab (it may ask to save
//! first, as a normal window); a taken-over window is given back to the desktop instead.

mod view;

use std::path::PathBuf;

use apphost::{Hosted, Launch, Parent, Place, Status, WindowId, WindowInfo};

pub use view::show;

/// What the tab holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A command it starts (and can start again).
    Launch(Launch),
    /// A window that was already open.
    Window { id: WindowId, title: String, program: String },
}

/// Where the tab stands, for its view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Not started yet: it starts the first time the tab is shown.
    Idle,
    /// Started; its window hasn't appeared yet.
    Waiting,
    Shown,
    /// The window was closed.
    Closed,
    Failed(String),
    /// Screenshots and demos: never starts anything.
    Demo,
}

/// Something the tab asks of the shell after drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppAction {
    CloseTab,
    Toast(String),
}

pub struct AppTab {
    source: Source,
    hosted: Option<Hosted>,
    /// Why the last start failed before anything ran (the command wasn't found, ...).
    error: Option<String>,
    /// On screen last frame: showing it again gives it the keyboard.
    visible: bool,
    demo: bool,
    /// Let go of because Acrux is quitting: never starts again.
    closing: bool,
}

impl AppTab {
    /// A tab that starts `launch` when it is first shown.
    pub fn launch(launch: Launch) -> Self {
        Self { source: Source::Launch(launch), hosted: None, error: None, visible: false, demo: false, closing: false }
    }

    /// A tab that takes over the open window `info`.
    pub fn attach(info: &WindowInfo) -> Self {
        let source = Source::Window { id: info.id, title: info.title.clone(), program: info.program.clone() };
        Self { source, hosted: None, error: None, visible: false, demo: false, closing: false }
    }

    /// For screenshots: shows the tab's frame, starts nothing.
    pub fn demo() -> Self {
        let launch = Launch::parse("notepad").unwrap_or_default();
        Self { demo: true, ..Self::launch(launch) }
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    /// The command line, for tabs that start one (saved with the tabs).
    pub fn command_line(&self) -> Option<String> {
        match &self.source {
            Source::Launch(launch) => Some(launch.line()),
            Source::Window { .. } => None,
        }
    }

    pub fn cwd(&self) -> Option<&PathBuf> {
        match &self.source {
            Source::Launch(launch) => launch.cwd.as_ref(),
            Source::Window { .. } => None,
        }
    }

    /// The program's short name (`notepad`, `Code`), or the taken-over window's title.
    pub fn name(&self) -> String {
        match &self.source {
            Source::Launch(launch) => std::path::Path::new(&launch.program)
                .file_stem()
                .map_or_else(|| launch.program.clone(), |s| s.to_string_lossy().into_owned()),
            Source::Window { title, program, .. } if title.trim().is_empty() => program.clone(),
            Source::Window { title, .. } => title.clone(),
        }
    }

    /// The strip's label: the window's own title once it is shown.
    pub fn tab_label(&self) -> String {
        let title = self.hosted.as_ref().map(Hosted::title).unwrap_or_default().trim();
        if title.is_empty() { self.name() } else { title.to_owned() }
    }

    pub fn phase(&self) -> Phase {
        if self.demo {
            return Phase::Demo;
        }
        if let Some(error) = &self.error {
            return Phase::Failed(error.clone());
        }
        match self.hosted.as_ref().map(Hosted::status) {
            None => Phase::Idle,
            Some(Status::Waiting) => Phase::Waiting,
            Some(Status::Shown) => Phase::Shown,
            Some(Status::Closed) => Phase::Closed,
            Some(Status::Failed(why)) => Phase::Failed(why.clone()),
        }
    }

    /// Whether it can be started (again): commands can, a closed taken-over window can't.
    pub fn restartable(&self) -> bool {
        !self.demo && matches!(self.source, Source::Launch(_))
    }

    fn start(&mut self, parent: Parent) {
        self.error = None;
        self.hosted = match &self.source {
            Source::Launch(launch) => match Hosted::launch(parent, launch) {
                Ok(hosted) => Some(hosted),
                Err(error) => {
                    self.error = Some(format!("Couldn't start {}: {error}", launch.program));
                    None
                }
            },
            Source::Window { id, .. } => Some(Hosted::attach(*id)),
        };
    }

    /// Closes the app (a started one) and starts it again on the next frame.
    pub fn restart(&mut self) {
        self.hosted = None;
        self.error = None;
    }

    /// Hands the window back to the desktop as a normal window.
    pub fn release(&mut self) {
        if let Some(hosted) = self.hosted.as_mut() {
            hosted.release();
        }
    }

    /// Closes a started app and gives a taken-over window back (Acrux is quitting).
    pub fn shut(&mut self) {
        self.hosted = None;
        self.closing = true;
    }

    /// Finds, takes and places the window (`None`: hidden). Starts the app the first time it is
    /// placed. Returns whether its phase changed.
    pub fn update(&mut self, parent: Parent, place: Option<Place>) -> bool {
        if self.demo || self.closing {
            return false;
        }
        if self.hosted.is_none() && self.error.is_none() && place.is_some() {
            self.start(parent);
            return true;
        }
        let changed = self.hosted.as_mut().is_some_and(|hosted| hosted.update(parent, place));
        let visible = place.is_some() && self.phase() == Phase::Shown;
        if visible && !self.visible
            && let Some(hosted) = self.hosted.as_mut()
        {
            hosted.focus();
        }
        self.visible = visible;
        changed
    }

    /// Gives the hosted app keyboard focus.
    pub fn focus(&mut self) {
        if let Some(hosted) = self.hosted.as_mut() {
            hosted.focus();
        }
    }

    pub fn has_keyboard_focus(&self) -> bool {
        self.visible && self.hosted.as_ref().is_some_and(Hosted::has_keyboard_focus)
    }

    pub fn shortcut_events(&mut self, ctx: &egui::Context) -> Vec<egui::Event> {
        let Some(hosted) = &mut self.hosted else { return Vec::new() };
        let wake = ctx.clone();
        hosted.take_shortcuts(move || wake.request_repaint()).into_iter().filter_map(|shortcut| {
            use apphost::Shortcut;
            use egui::{Key, Modifiers};

            let key = match shortcut {
                Shortcut::Tab(number) => *[
                    Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8,
                ].get(usize::from(number.checked_sub(1)?))?,
                Shortcut::Tabs => Key::Space,
                Shortcut::Inspector => Key::I,
            };
            if matches!(shortcut, Shortcut::Tabs | Shortcut::Inspector) {
                apphost::unfocus(crate::window::parent(ctx));
            }
            Some(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers { ctrl: true, command: !cfg!(target_os = "macos"), ..Modifiers::NONE },
            })
        }).collect()
    }

    /// Whether its window is on screen now (clicks elsewhere take the keyboard back).
    pub fn visible(&self) -> bool {
        self.visible
    }

    /// Whether the OS cursor is currently owned by this tab's hosted window.
    pub fn cursor_inside(&self) -> bool {
        self.visible && self.hosted.as_ref().is_some_and(Hosted::cursor_inside)
    }

    /// Whether the hosted window is still settling into its target rectangle.
    pub fn settling(&self) -> bool {
        self.visible && self.hosted.as_ref().is_some_and(Hosted::settling)
    }
}

fn last_cursor_id() -> egui::Id {
    egui::Id::unique("acrux-app-tab-last-cursor")
}

/// While the OS cursor belongs to a visible hosted app, keep egui's output cursor icon equal to
/// the last one Acrux applied so `egui-winit` skips calling `SetCursor` and never overwrites the
/// hosted app's cursor when the pointer crosses into the app view.
pub fn preserve_cursor(ctx: &egui::Context, tabs: &[super::Tab]) {
    let captured = tabs.iter().any(|tab| tab.app().is_some_and(AppTab::cursor_inside));
    if captured {
        let last = ctx.data(|d| d.get_temp::<egui::CursorIcon>(last_cursor_id())).unwrap_or_default();
        ctx.set_cursor_icon(last);
    } else {
        let icon = ctx.output(|o| o.cursor_icon);
        ctx.data_mut(|d| d.insert_temp(last_cursor_id(), icon));
    }
}

/// Hides every app tab except `shown` (the tab in front draws its own), and lets go of them all
/// when the window is closing: started apps close, taken-over windows go back to the desktop.
pub fn hide_background(ctx: &egui::Context, tabs: &mut [super::Tab], shown: Option<u64>) {
    let parent = crate::window::parent(ctx);
    let closing = ctx.input(|i| i.viewport().close_requested());
    for tab in tabs.iter_mut() {
        let id = tab.id;
        let Some(app) = tab.app_mut() else { continue };
        if closing {
            app.shut();
        } else if Some(id) != shown && app.update(parent, None) {
            ctx.request_repaint();
        }
    }
}
