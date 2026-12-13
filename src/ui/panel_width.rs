//! Width of each expanded desktop dock in logical points.
use super::{Acrux, Overlay, inspector, prefs::Prefs, sidebar};
use egui::{CursorIcon, Event, Key, Modifiers, Sense, Ui};

#[derive(Clone, Copy)]
pub(super) enum Panel {
    Sidebar,
    Inspector,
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

    pub(super) fn measure(self, prefs: &Prefs, window: f32) -> f32 {
        match self {
            Self::Sidebar if !prefs.show_sidebar || sidebar::compact(window) => sidebar::RAIL,
            Self::Inspector if !prefs.show_inspector => 0.0,
            Self::Sidebar => self.bounded(prefs.sidebar_width, window),
            Self::Inspector => self.bounded(prefs.inspector_width, window),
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
