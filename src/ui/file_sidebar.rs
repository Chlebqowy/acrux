//! The file sidebar: the file manager (`ui::file_manager`) docked on the left. In Manual mode it
//! is the window's main sidebar and folds to a rail; in AI mode it is an extra beside the AI
//! sidebar and hides completely. Alt+Shift+F enters it, Alt+Shift+B shows or hides it, apart from
//! the AI sidebar's Ctrl+B and Ctrl+Shift+B. It only lists this computer's files.

use egui::{Rect, Ui, vec2};

use super::file_manager::dock::{self, Act};
use super::file_manager::{FileAction, FileManagerState};
use super::glass::{self, Edge};
use super::panel_width::Panel;
use super::{Acrux, Overlay, Shell, sidebar};
use crate::prelude::*;

/// What the file sidebar remembers between frames.
#[derive(Default)]
pub struct FileSidebarState {
    /// The listing, made when the sidebar is first drawn.
    pub files: Option<Box<FileManagerState>>,
    /// A narrow window opens it over the body without changing the saved dock.
    pub drawer: bool,
    /// When the folder was last compared with the disk.
    checked: f64,
}

pub struct FileSidebar {
    pub shell: Shell,
}

impl Component for FileSidebar {
    fn ui(&mut self, ui: &mut Ui, cx: &mut ComponentCx<'_>) -> Result<()> {
        let rect = ui.max_rect();
        let ctx = ui.ctx().clone();
        self.shell.with(&ctx, |acrux| {
            let screen = ctx.content_rect();
            let narrow = sidebar::compact(screen.width());
            if !narrow {
                acrux.file_sidebar.drawer = false;
            }
            let manual = acrux.prefs.manual_mode;
            let expanded = if narrow { acrux.file_sidebar.drawer } else { acrux.prefs.show_files() };
            if rect.width() < 1.0 && !expanded {
                return;
            }
            let mut panel = rect;
            if narrow && expanded {
                panel.set_width(sidebar::WIDTH.min(screen.width()));
            }
            acrux.list_files();
            let mine = cx.focused && acrux.overlay == Overlay::None;
            let (clock, busy) = (acrux.sky_clock, acrux.busy > 0.01);
            let t = acrux.tokens.clone();
            let theme = acrux.theme.mode;
            let Some(mut files) = acrux.file_sidebar.files.take() else { return };
            let mut paint = |ui: &mut Ui| {
                glass::panel_at(ui, panel, &t, Edge::Right, clock, busy, "files");
                if expanded {
                    dock::show(ui, panel, &mut files, &t, &dock::View { manual, theme, keyboard: mine })
                } else {
                    dock::rail(ui, panel, &t, theme)
                }
            };
            let mut acts = if narrow && expanded {
                let drawer = egui::Area::new(egui::Id::unique("acrux-files-drawer"))
                    .order(egui::Order::Middle)
                    .fixed_pos(panel.min)
                    .default_size(panel.size())
                    .movable(false)
                    .show(&ctx, |ui| {
                        ui.expand_to_include_rect(panel);
                        paint(ui)
                    });
                let mut acts = drawer.inner;
                if drawer.response.clicked_elsewhere() && acrux.overlay == Overlay::None {
                    acts.push(Act::Hide);
                }
                acts
            } else {
                paint(ui)
            };
            if files.cwd.to_string_lossy() != acrux.prefs.files_dir.as_str() && acrux.demo.is_none() {
                acrux.prefs.files_dir = files.cwd.to_string_lossy().into_owned();
                acrux.prefs.save();
            }
            acrux.file_sidebar.files = Some(files);
            if expanded && !narrow {
                Panel::Files.resize(ui, acrux, mine);
            }
            for act in acts.drain(..) {
                let to_tab = match &act {
                    Act::Leave => true,
                    Act::File(action) => {
                        matches!(action, FileAction::OpenEditor(_) | FileAction::OpenPreview(_) | FileAction::OpenTerminal(_) | FileAction::LinkToChat(_))
                    }
                    _ => false,
                };
                if to_tab {
                    acrux.file_sidebar.drawer = false;
                    acrux.tool_focused = None;
                    cx.emit(Action::Focus(Name::from_static("body")));
                }
                apply(acrux, act);
            }
        });
        Ok(())
    }

    fn focusable(&self) -> bool {
        true
    }

    fn measure(&self, request: Measure, cx: &MeasureCx<'_>) -> Option<f32> {
        match request {
            Measure::Width { .. } => Some(self.shell.panel_width(Panel::Files, cx.painter.ctx().content_rect().width())),
            Measure::Height { .. } => None,
        }
    }
}

fn apply(acrux: &mut Acrux, act: Act) {
    match act {
        Act::File(action) => acrux.file_action(action, true),
        Act::Hide => toggle(acrux),
        Act::Leave => acrux.focus_composer = acrux.focused().is_some_and(|tab| tab.agent().is_some()),
        Act::CycleTheme(step) => acrux.cycle_theme(step),
        Act::Settings => super::menus::toggle(acrux, super::menus::SETTINGS),
        Act::AiMode => super::manual::set(acrux, false),
    }
    acrux.ctx.request_repaint();
}

/// Shows or hides it (the drawer, in a narrow window).
pub fn toggle(acrux: &mut Acrux) {
    if sidebar::compact(acrux.ctx.content_rect().width()) {
        acrux.file_sidebar.drawer = !acrux.file_sidebar.drawer;
        acrux.sidebar.drawer = false;
        return;
    }
    let show = !acrux.prefs.show_files();
    acrux.prefs.set_show_files(show);
    if acrux.demo.is_none() {
        acrux.prefs.save();
    }
}

/// Whether it is on screen.
pub fn visible(acrux: &Acrux) -> bool {
    acrux.file_sidebar.drawer || (acrux.prefs.show_files() && !sidebar::compact(acrux.ctx.content_rect().width()))
}

/// Shows it for the keyboard (File sidebar mode).
pub fn focus(acrux: &mut Acrux) {
    if !visible(acrux) {
        toggle(acrux);
    }
    if let Some(files) = acrux.file_sidebar.files.as_mut() {
        files.reveal = true;
    }
}

impl Acrux {
    /// Makes the listing, and reads the folder again when it changed on disk.
    fn list_files(&mut self) {
        let Some(files) = self.file_sidebar.files.as_mut() else {
            let files = if self.demo.is_some() {
                FileManagerState::demo()
            } else {
                let saved = std::path::PathBuf::from(&self.prefs.files_dir);
                let dir = Some(saved).filter(|dir| dir.is_dir()).unwrap_or_else(|| self.focused_cwd().into());
                FileManagerState::new(Some(dir))
            };
            self.file_sidebar.files = Some(Box::new(files));
            return;
        };
        if self.now - self.file_sidebar.checked > 1.0 {
            self.file_sidebar.checked = self.now;
            files.refresh_if_changed();
        }
    }
}

/// The footer's and the rail's button square.
pub(super) fn square(center: egui::Pos2, side: f32) -> Rect {
    Rect::from_center_size(center, vec2(side, side))
}
