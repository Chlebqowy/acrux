//! The agent tab strip and its commands, on demo tabs.

use acrux::prelude::*;
use acrux::ui::{Overlay, Shell};
use acrux::ui::tabs::{self, TabCmd};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

struct Window {
    app: App,
    shell: Shell,
    ctx: egui::Context,
    time: f64,
}

impl Window {
    /// The demo's three tabs (Claude, Antigravity, Codex).
    fn new() -> Self {
        let mut config = acrux::setup::config();
        config.app.log_errors = false;
        let shell = Shell::with_demo(Some("empty".to_owned()));
        let app = acrux::setup::build_with(config, shell.clone());
        let mut window = Self { app, shell, ctx: egui::Context::default(), time: 0.0 };
        for _ in 0..3 {
            window.run(Vec::new());
        }
        window
    }

    fn run(&mut self, events: Vec<Event>) {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
        // Frames far enough apart that two clicks aren't a double click.
        self.time += 0.5;
        let input = RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
        self.ctx.run_ui(input, |ui| self.app.frame_ui(ui)).textures_delta.clear();
        assert!(self.app.shown_errors().is_empty());
    }

    fn tab(&mut self, cmd: TabCmd) {
        self.shell.with(&self.ctx, |a| tabs::run(a, cmd));
        self.run(Vec::new());
    }

    /// (number of tabs, active index)
    fn count(&self) -> (usize, usize) {
        self.shell.with(&self.ctx, |a| (a.tabs.len(), a.active))
    }

    fn title(&self) -> Option<String> {
        self.shell.with(&self.ctx, |a| a.tabs[a.active].title.clone())
    }

    /// The middle of the `index`th pill: they are 200 wide with 6 between, at this size.
    fn pill(&self, index: usize) -> Pos2 {
        let strip = self.app.layout().component(Name::new("tabs")).unwrap().inner;
        strip.left_center() + vec2(100.0 + 206.0 * index as f32, 0.0)
    }

    fn click(&mut self, at: Pos2, button: PointerButton) {
        let event = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        self.run(vec![Event::PointerMoved(at)]);
        self.run(vec![event(true), event(false)]);
        self.run(Vec::new());
    }
}

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

#[test]
fn closing_agent_tabs_releases_their_ui_state_and_preserves_survivors() {
    use egui::text_edit::TextEditState;
    let mut w = Window::new();
    w.tab(TabCmd::Select(0));
    w.tab(TabCmd::CloseOthers);
    let original = w.shell.with(&w.ctx, |a| {
        a.tabs[0].draft = "keep this".into();
        acrux::ui::composer::field_id(&a.tabs[0])
    });
    w.run(Vec::new());
    let counts = |w: &Window| w.ctx.data(|d| (d.count::<TextEditState>(), d.count::<egui::scroll_area::State>()));
    let before = counts(&w);
    let mut settled = None;
    for _ in 0..4 {
        w.tab(TabCmd::New(None));
        w.tab(TabCmd::New(None));
        assert!(counts(&w).0 > before.0);
        w.tab(TabCmd::Close);
        w.tab(TabCmd::Select(0));
        w.tab(TabCmd::CloseOthers);
        assert_eq!(counts(&w), before);
        let entries = w.ctx.data(|d| d.len());
        assert_eq!(entries, *settled.get_or_insert(entries));
        assert!(TextEditState::load(&w.ctx, original).is_some());
        w.shell.with(&w.ctx, |a| assert_eq!(a.tabs[0].draft, "keep this"));
    }
}

#[test]
fn commands_open_switch_move_and_close_tabs() {
    let mut w = Window::new();
    assert_eq!(w.count(), (3, 0));
    // The ends don't wrap round.
    w.tab(TabCmd::Prev);
    assert_eq!(w.count(), (3, 0));
    w.tab(TabCmd::Next);
    assert_eq!(w.count(), (3, 1));
    w.tab(TabCmd::Prev);
    assert_eq!(w.count(), (3, 0));
    w.tab(TabCmd::New(None));
    assert_eq!(w.count(), (4, 1));
    w.tab(TabCmd::Move(5));
    assert_eq!(w.count(), (4, 3));
    w.tab(TabCmd::Close);
    assert_eq!(w.count(), (3, 2));
    w.tab(TabCmd::Select(0));
    w.tab(TabCmd::CloseOthers);
    assert_eq!(w.count(), (1, 0));
    // The last tab is replaced by a fresh one.
    w.tab(TabCmd::Close);
    assert_eq!(w.count(), (1, 0));
}

#[test]
fn the_strip_selects_and_closes_with_the_mouse() {
    let mut w = Window::new();
    let second = w.pill(1);
    w.click(second, PointerButton::Primary);
    assert_eq!(w.count(), (3, 1));
    let third = w.pill(2);
    w.click(third, PointerButton::Middle);
    assert_eq!(w.count(), (2, 1));
}

#[test]
fn renaming_keeps_with_enter_and_drops_with_escape() {
    let mut w = Window::new();
    let rename = |w: &mut Window, text: &str, end: Key| {
        w.tab(TabCmd::Rename(None));
        w.run(Vec::new());
        // The whole name is selected, so typing replaces it.
        w.run(vec![Event::Text(text.to_owned())]);
        w.run(vec![key(end)]);
        w.run(Vec::new());
    };
    rename(&mut w, "build", Key::Enter);
    assert_eq!(w.title().as_deref(), Some("build"));
    rename(&mut w, "other", Key::Escape);
    assert_eq!(w.title().as_deref(), Some("build"));
    // The composer has the keyboard again.
    w.run(vec![Event::Text("hi".to_owned())]);
    assert_eq!(w.shell.with(&w.ctx, |a| a.focused().unwrap().draft.clone()), "hi");
    w.tab(TabCmd::Rename(Some(String::new())));
    assert_eq!(w.title(), None);
}

#[test]
fn tab_mode_renames_the_cursor_tab_with_r() {
    let mut w = Window::new();
    w.tab(TabCmd::Mode);
    w.run(vec![key(Key::ArrowRight)]);
    w.run(vec![key(Key::R)]);
    w.run(vec![Event::Text("focused tab".to_owned())]);
    w.run(vec![key(Key::Enter)]);
    assert_eq!(w.count(), (3, 1));
    assert_eq!(w.title().as_deref(), Some("focused tab"));
}

#[test]
fn tab_mode_n_and_plus_open_the_full_picker() {
    let mut w = Window::new();
    let plus = w.pill(2) + vec2(122.0, 0.0);
    let overlay = |w: &Window| w.shell.with(&w.ctx, |a| a.overlay.clone());
    w.tab(TabCmd::Mode);
    w.run(vec![key(Key::ArrowRight)]);
    w.run(vec![key(Key::N)]);
    assert_eq!(overlay(&w), Overlay::NewTab { index: 0, return_to: Some(1), from_plus: false, apps: false });
    w.run(vec![key(Key::Escape)]);
    assert_eq!(overlay(&w), Overlay::Tabs { cursor: 1 });
    w.click(plus, PointerButton::Primary);
    assert_eq!(w.count(), (3, 0));
    assert_eq!(overlay(&w), Overlay::NewTab { index: 0, return_to: Some(1), from_plus: true, apps: false });
    w.run(vec![key(Key::Escape)]);
    assert_eq!(overlay(&w), Overlay::Tabs { cursor: 1 });
    w.run(vec![key(Key::Escape)]);
    w.click(plus, PointerButton::Primary);
    assert_eq!(overlay(&w), Overlay::NewTab { index: 0, return_to: None, from_plus: true, apps: false });
    w.run(vec![key(Key::E)]);
    assert_eq!(w.count(), (4, 1));
    assert!(w.shell.with(&w.ctx, |a| a.focused().is_some_and(|tab| tab.editor().is_some())));
}

#[test]
fn picker_and_new_tab_command_share_the_usage_tab() {
    let mut w = Window::new();
    let plus = w.pill(2) + vec2(122.0, 0.0);
    w.click(plus, PointerButton::Primary);
    w.run(vec![key(Key::U)]);
    let usage = w.shell.with(&w.ctx, |a| {
        assert_eq!(a.overlay, Overlay::None);
        let tab = a.focused().unwrap();
        assert!(matches!(tab.kind, acrux::ui::TabKind::Usage));
        tab.id
    });
    w.tab(TabCmd::Select(0));
    w.run(vec![Event::Text("/new-tab usage".to_owned())]);
    w.run(vec![key(Key::Enter)]);
    w.run(Vec::new());
    assert_eq!(w.count().0, 4);
    assert_eq!(w.shell.with(&w.ctx, |a| a.focused().unwrap().id), usage);
}

#[test]
fn the_picker_opens_app_tabs_from_a_typed_command() {
    let mut w = Window::new();
    let plus = w.pill(2) + vec2(122.0, 0.0);
    let overlay = |w: &Window| w.shell.with(&w.ctx, |a| a.overlay.clone());
    w.click(plus, PointerButton::Primary);
    w.run(vec![key(Key::P)]);
    assert_eq!(overlay(&w), Overlay::NewTab { index: 0, return_to: None, from_plus: true, apps: true });
    // Escape goes back a page, P comes back to it with the command field focused.
    w.run(vec![key(Key::Escape)]);
    assert_eq!(overlay(&w), Overlay::NewTab { index: 0, return_to: None, from_plus: true, apps: false });
    w.run(vec![key(Key::P)]);
    w.run(Vec::new());
    w.run(vec![Event::Text("notepad".to_owned())]);
    w.run(vec![key(Key::Enter)]);
    w.run(Vec::new());
    assert_eq!(overlay(&w), Overlay::None);
    assert_eq!(w.count(), (4, 1));
    // Demo app tabs start nothing; the strip names the program.
    assert!(w.shell.with(&w.ctx, |a| a.focused().is_some_and(|tab| tab.app().is_some() && tab.label() == "notepad")));
}

#[test]
fn new_tab_app_takes_a_command_line() {
    let parsed = tabs::parse(r#"/new-tab app code --new-window "C:/My Projects""#).unwrap().unwrap();
    let TabCmd::NewApp(acrux::ui::app_tab::Source::Launch(launch)) = parsed else { panic!("{parsed:?}") };
    assert_eq!(launch.program, "code");
    assert_eq!(launch.args, ["--new-window", "C:/My Projects"]);
    assert_eq!(tabs::parse("/new-tab app").unwrap(), Ok(TabCmd::PickApp));
    assert!(tabs::parse("/new-tab app   ").unwrap().is_ok());
}

fn chord(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

/// The registry's keys (`ui::commands`), pressed while the composer has the keyboard.
#[test]
fn keys_and_typed_commands_drive_the_tabs() {
    let mut w = Window::new();
    let ctrl = Modifiers::COMMAND | Modifiers::CTRL;
    let ctrl_shift = ctrl | Modifiers::SHIFT;
    let press = |w: &mut Window, k: Key, m: Modifiers| {
        w.run(vec![chord(k, m)]);
        w.run(Vec::new());
    };
    press(&mut w, Key::Tab, ctrl);
    assert_eq!(w.count(), (3, 1));
    press(&mut w, Key::Tab, ctrl_shift);
    assert_eq!(w.count(), (3, 0));
    press(&mut w, Key::Num3, ctrl);
    assert_eq!(w.count(), (3, 2));
    // Moving is tab mode's: Ctrl+Space, then Shift+arrow.
    press(&mut w, Key::Space, ctrl);
    press(&mut w, Key::ArrowLeft, Modifiers::SHIFT);
    press(&mut w, Key::Enter, Modifiers::NONE);
    assert_eq!(w.count(), (3, 1));
    press(&mut w, Key::N, ctrl_shift);
    assert_eq!(w.count(), (4, 2));
    press(&mut w, Key::F4, ctrl);
    assert_eq!(w.count(), (3, 2));
    press(&mut w, Key::Num9, ctrl);
    assert_eq!(w.count(), (3, 2));
    // The composer still has the keyboard, and runs the command form.
    w.run(vec![Event::Text("/rename-tab release notes".to_owned())]);
    press(&mut w, Key::Enter, Modifiers::NONE);
    assert_eq!(w.title().as_deref(), Some("release notes"));
    assert_eq!(w.shell.with(&w.ctx, |a| a.focused().unwrap().draft.clone()), "");
    press(&mut w, Key::Space, ctrl);
    press(&mut w, Key::R, Modifiers::NONE);
    assert!(w.shell.with(&w.ctx, |a| matches!(a.overlay, acrux::ui::Overlay::Rename { .. })));
}
