//! Width of each expanded desktop dock in logical points.
use super::{Acrux, Overlay, inspector, manual, prefs::Prefs, sidebar};
use egui::{CursorIcon, Event, Key, Modifiers, Sense, Ui};

#[derive(Clone, Copy)]
pub(super) enum Panel {
    Sidebar,
    Inspector,
    Files,
}

/// The least width the tab keeps beside the docks; under it the AI sidebar folds to its rail.
const MIN_BODY: f32 = 420.0;
/// The row's margins around the tabs and body (`setup::layouts`).
const MARGINS: f32 = 24.0;

/// What the docks share a window with.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub window: f32,
    /// The focused tab is an agent's: in Manual mode only those have the AI sidebar.
    pub agent: bool,
}

impl Room {
    /// The AI sidebar is docked at all (Manual mode keeps it to agent tabs).
    pub fn has_sidebar(self, prefs: &Prefs) -> bool {
        !prefs.manual_mode || self.agent
    }

    /// The AI sidebar only fits as a rail, and opens over the body.
    pub fn narrow(self, prefs: &Prefs) -> bool {
        if sidebar::compact(self.window) {
            return true;
        }
        let files = Panel::Files.measure(prefs, self);
        if files < 1.0 {
            return false;
        }
        let inspector = if self.window >= inspector::MIN_WINDOW { Panel::Inspector.measure(prefs, self) } else { 0.0 };
        let sidebar = Panel::Sidebar.bounded(prefs.sidebar_width, self.window);
        self.window - files - inspector - sidebar - MARGINS < MIN_BODY
    }
}

impl Panel {
    fn maximum(self, window: f32) -> f32 {
        // Leave space for the conversation even with both docks expanded.
        let share = if window >= inspector::MIN_WINDOW { 0.32 } else { 0.48 };
        (window * share).clamp(1.0, 640.0)
    }

    fn bounded(self, width: f32, window: f32) -> f32 {
        let max = self.maximum(window);
        let width = if width.is_finite() { width } else { sidebar::WIDTH };
        width.clamp(220.0_f32.min(max), max)
    }

    pub(super) fn measure(self, prefs: &Prefs, room: Room) -> f32 {
        let window = room.window;
        match self {
            Self::Sidebar if !room.has_sidebar(prefs) => 0.0,
            // In Manual mode the gap to the body is the sidebar's, so it goes when the sidebar does.
            Self::Sidebar => {
                let folded = !prefs.show_sidebar || room.narrow(prefs);
                let width = if folded { sidebar::RAIL } else { self.bounded(prefs.sidebar_width, window) };
                width + if prefs.manual_mode { manual::GAP } else { 0.0 }
            }
            Self::Inspector if !prefs.show_inspector => 0.0,
            // Folded, Manual mode's main sidebar leaves a rail; AI mode's extra one nothing.
            Self::Files if !prefs.show_files() || sidebar::compact(window) => {
                if prefs.manual_mode { sidebar::RAIL } else { 0.0 }
            }
            Self::Inspector => self.bounded(prefs.inspector_width, window),
            Self::Files => self.bounded(prefs.files_width, window),
        }
    }

    pub(super) fn resize(self, ui: &mut Ui, acrux: &mut Acrux, focused: bool) {
        if acrux.overlay != Overlay::None {
            return;
        }
        let rect = ui.max_rect();
        let mut handle = rect;
        let (width, direction) = match self {
            Self::Sidebar => {
                handle.min.x = handle.max.x - 6.0;
                (&mut acrux.prefs.sidebar_width, 1.0)
            }
            Self::Files => {
                handle.min.x = handle.max.x - 6.0;
                (&mut acrux.prefs.files_width, 1.0)
            }
            Self::Inspector => {
                handle.max.x = handle.min.x + 6.0;
                (&mut acrux.prefs.inspector_width, -1.0)
            }
        };
        let response = ui
            .interact(handle, ui.scope_id().with("resize_width"), Sense::drag())
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        let mut step = 0.0;
        if focused {
            ui.input_mut(|input| {
                input.events.retain(|event| {
                    let Event::Key { key, physical_key, pressed: true, modifiers, .. } = event
                    else {
                        return true;
                    };
                    if *modifiers != Modifiers::SHIFT {
                        return true;
                    }
                    match physical_key.unwrap_or(*key) {
                        Key::Minus => step -= 16.0,
                        Key::Equals | Key::Plus => step += 16.0,
                        _ => return true,
                    }
                    false
                })
            });
        }
        let delta = if response.dragged() { direction * response.drag_delta().x } else { step };
        if delta != 0.0 {
            *width = self.bounded(rect.width() + delta, ui.ctx().content_rect().width());
            ui.ctx().request_repaint();
        }
        if response.drag_stopped() || step != 0.0 {
            acrux.prefs.save();
        }
    }
}
