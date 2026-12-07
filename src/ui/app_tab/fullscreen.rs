use std::cell::Cell;
use std::rc::Rc;

use egui::{Key, Modifiers, Ui};

use super::{AppTab, Phase, hide_background, view};
use crate::prelude::*;
use crate::ui::{Overlay, Shell};

#[derive(Clone, Copy)]
struct Session {
    tab: u64,
    layout: Name,
    focus: Option<Name>,
}

#[derive(Clone)]
pub(crate) struct Fullscreen {
    shell: Shell,
    session: Rc<Cell<Option<Session>>>,
}

impl Fullscreen {
    pub(crate) const NAME: &str = "acrux-app-fullscreen";
    const TOGGLE: &str = "toggle-app-fullscreen";
    const EXIT: &str = "exit-app-fullscreen";

    pub(crate) fn new(shell: Shell) -> Self {
        Self { shell, session: Rc::new(Cell::new(None)) }
    }

    pub(crate) fn toggle() -> Action {
        Action::custom(Self::TOGGLE)
    }

    pub(crate) fn is_toggle_key(key: Key, mods: Modifiers) -> bool {
        key == Key::F11 && mods.ctrl && mods.alt && mods.shift == apphost::SHORTCUT_SHIFT && !mods.mac_cmd
    }

    pub(super) fn toggle_requested(ui: &Ui, app: &mut AppTab) -> bool {
        let keyboard = ui.input_mut(|input| {
            let mut toggle = false;
            input.events.retain(|event| {
                if let egui::Event::Key { key, modifiers, pressed: true, repeat, .. } = event
                    && Self::is_toggle_key(*key, *modifiers)
                {
                    toggle |= !repeat;
                    return false;
                }
                true
            });
            toggle
        });
        let native = std::mem::take(&mut app.input_capture.toggle_fullscreen);
        keyboard || native
    }

    pub(crate) fn hook(self) -> impl FnMut(&mut App, &Action) -> Result<()> {
        move |app, action| {
            let name = Name::from_static(Self::NAME);
            if let Some(session) = self.session.get() {
                let switched = app.current != name;
                if switched || action.is_custom(Self::EXIT) || action.is_custom(Self::TOGGLE) {
                    self.session.set(None);
                    app.view_to_save = None;
                    app.layouts.remove(&name);
                    if !switched {
                        app.current = session.layout;
                        app.set_focus(session.focus);
                    } else if app.focus() == Some(name) {
                        app.set_focus(session.focus);
                    }
                }
            } else if action.is_custom(Self::TOGGLE) && !app.layouts.contains_key(&name) {
                let mut selected = None;
                self.shell.with_loaded(|acrux| {
                    if acrux.overlay == Overlay::None
                        && let Some(tab) = acrux.focused_mut()
                    {
                        let tab_id = tab.id;
                        if tab.app().is_some_and(AppTab::can_fullscreen) {
                            selected = Some(tab_id);
                        }
                    }
                });
                if let Some(tab) = selected {
                    self.session.set(Some(Session {
                        tab,
                        layout: app.current,
                        focus: app.focus(),
                    }));
                    app.view_to_save = Some((app.current, app.focus()));
                    app.layouts.insert(name, Node::leaf(name));
                    app.current = name;
                    app.set_focus(Some(name));
                }
            }
            Ok(())
        }
    }
}

impl Component for Fullscreen {
    fn focusable(&self) -> bool {
        true
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut ComponentCx<'_>) -> Result<()> {
        let Some(session) = self.session.get() else { return Ok(()) };
        self.shell.with_loaded(|acrux| {
            let ctx = ui.ctx();
            hide_background(ctx, &mut acrux.tabs, Some(session.tab));
            let covered = acrux.overlay != Overlay::None || !ui.is_enabled();
            let rect = ui.max_rect();
            let Some(hosted) = acrux
                .focused_mut()
                .filter(|tab| tab.id == session.tab)
                .and_then(|tab| tab.app_mut())
            else {
                cx.emit(Action::custom(Self::EXIT));
                return;
            };
            if covered || Self::toggle_requested(ui, hosted) {
                if covered {
                    hosted.update(crate::window::parent(ctx), None);
                }
                cx.emit(Action::custom(Self::EXIT));
                return;
            }

            hosted.update(crate::window::parent(ctx), Some(view::place(ctx, rect)));
            match hosted.phase() {
                Phase::Shown => ctx.request_repaint_after(if hosted.settling() {
                    view::SETTLE
                } else {
                    view::SHOWN
                }),
                Phase::Demo => {}
                _ => cx.emit(Action::custom(Self::EXIT)),
            }
        });
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use egui::{Context, Event, RawInput, Rect, pos2};

    use super::*;
    use crate::ui::app_tab::Source;

    const TOGGLE_MODIFIERS: Modifiers =
        Modifiers { ctrl: true, alt: true, command: true, ..Modifiers::NONE };

    fn frame(app: &mut App, ctx: &Context, area: Rect, events: Vec<Event>) {
        let input = RawInput { screen_rect: Some(area), events, ..Default::default() };
        ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
        assert!(app.shown_errors().is_empty());
    }

    #[test]
    fn fullscreen_fills_the_client_and_restores_the_previous_layout() {
        let shell = Shell::with_demo(Some("empty".to_owned()));
        let mut app = crate::setup::build_with(crate::setup::config(), shell.clone());
        let custom = Name::from_static("custom");
        app.layouts.insert(custom, app.root().unwrap().clone());
        app.current = custom;
        let ctx = Context::default();
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(720.0, 480.0));
        frame(&mut app, &ctx, area, Vec::new());
        shell.with_loaded(|acrux| {
            acrux.open_app(Source::Launch(apphost::Launch::parse("demo").unwrap()))
        });

        app.dispatch(Fullscreen::toggle());
        frame(&mut app, &ctx, area, Vec::new());
        let fullscreen = Name::from_static(Fullscreen::NAME);
        assert_eq!(app.current, fullscreen);
        let [item] = app.layout().items.as_slice() else {
            panic!("fullscreen has one layout node")
        };
        assert_eq!(item.inner, area);
        assert_eq!(app.view_to_save.map(|(layout, _)| layout), Some(custom));

        frame(
            &mut app,
            &ctx,
            area,
            vec![Event::Key {
                key: Key::F12,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: TOGGLE_MODIFIERS,
            }],
        );
        assert_eq!(app.current, fullscreen, "releasing capture must not exit fullscreen");

        frame(
            &mut app,
            &ctx,
            area,
            vec![Event::Key {
                key: Key::F11,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: TOGGLE_MODIFIERS,
            }],
        );
        assert_eq!(app.current, custom);
        assert!(!app.layouts.contains_key(&fullscreen));
        assert_eq!(app.view_to_save, None);

        app.dispatch(Fullscreen::toggle());
        assert_eq!(app.current, fullscreen);
        shell.with_loaded(|acrux| acrux.close_tab(acrux.focused_index()));
        frame(&mut app, &ctx, area, Vec::new());
        assert_eq!(app.current, custom);
    }
}
