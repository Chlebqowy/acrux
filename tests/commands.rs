//! The commands table end to end, on demo tabs: keys, composer `/commands` and the sidebar's
//! keys pane.

use acrux::prelude::*;
use acrux::ui::Shell;
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

struct Window {
    app: App,
    shell: Shell,
    ctx: egui::Context,
    time: f64,
}

impl Window {
    fn new() -> Self {
        let mut config = acrux::setup::config();
        config.app.log_errors = false;
        let shell = Shell::with_demo(Some("populated".to_owned()));
        let app = acrux::setup::build_with(config, shell.clone());
        let mut window = Self { app, shell, ctx: egui::Context::default(), time: 0.0 };
        for _ in 0..3 {
            window.run(Vec::new());
        }
        window
    }

    fn run(&mut self, events: Vec<Event>) {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
        self.time += 0.5;
        let input = RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
        self.ctx.run_ui(input, |ui| self.app.frame_ui(ui)).textures_delta.clear();
        assert!(self.app.shown_errors().is_empty(), "{:?}", self.app.shown_errors().first().map(|r| &r.error.message));
    }

    /// A key press, then frames for its action to land.
    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.run(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.run(Vec::new());
        self.run(Vec::new());
    }

    fn type_line(&mut self, text: &str) {
        self.run(vec![Event::Text(text.to_owned())]);
        self.press(Key::Enter, Modifiers::NONE);
    }

    fn acrux<R>(&self, f: impl FnOnce(&mut acrux::ui::Acrux) -> R) -> R {
        self.shell.with(&self.ctx, f)
    }
}

const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
const CTRL_SHIFT: Modifiers = Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE };

#[test]
fn keys_toggle_panels_and_cycle_themes_even_while_typing() {
    let mut w = Window::new();
    let sidebar = |w: &Window| w.acrux(|a| a.prefs.show_sidebar);
    assert!(sidebar(&w));
    // The composer has the keyboard (it is typing), and the shortcut still works.
    w.press(Key::B, CTRL_SHIFT);
    assert!(!sidebar(&w));
    w.press(Key::B, CTRL_SHIFT);
    assert!(sidebar(&w));

    let mode = |w: &Window| w.acrux(|a| a.theme.mode);
    let first = mode(&w);
    w.press(Key::T, CTRL);
    assert_ne!(mode(&w), first);
    w.press(Key::T, CTRL_SHIFT);
    assert_eq!(mode(&w), first);
}

#[test]
fn composer_commands_run_in_the_app_and_stay_out_of_the_prompt_history() {
    let mut w = Window::new();
    w.type_line("/inspector");
    assert!(!w.acrux(|a| a.prefs.show_inspector));
    w.type_line("/inspector");
    assert!(w.acrux(|a| a.prefs.show_inspector));
    w.type_line("/card sessions");
    assert!(w.acrux(|a| a.inspector.closed.contains(&acrux::ui::inspector::Section::Sessions)));
    w.type_line("/theme slate");
    assert_eq!(w.acrux(|a| a.theme.mode.label().to_owned()), "Slate");
    assert_eq!(w.acrux(|a| a.focused().unwrap().draft.clone()), "");
}

#[test]
fn f1_shows_the_keys_pane_and_f1_again_hides_it() {
    let mut w = Window::new();
    w.press(Key::F1, Modifiers::NONE);
    assert!(w.acrux(|a| a.sidebar.show_keys));
    w.press(Key::F1, Modifiers::NONE);
    assert!(w.acrux(|a| !a.sidebar.show_keys));
}

#[test]
fn the_menu_opens_even_with_the_sidebar_folded() {
    let mut w = Window::new();
    w.press(Key::B, CTRL_SHIFT);
    w.press(Key::F1, Modifiers::NONE);
    let width = w.app.layout().component(Name::new("sidebar")).unwrap().area.width();
    assert!(width > 250.0, "{width}");
}

#[test]
fn page_keys_scroll_and_the_workspace_browser_takes_the_keyboard() {
    let mut w = Window::new();
    w.press(Key::PageDown, Modifiers::NONE);
    w.press(Key::PageUp, Modifiers { shift: true, ..Modifiers::NONE });
    w.press(Key::D, CTRL);
    assert_eq!(w.acrux(|a| a.overlay.clone()), acrux::ui::Overlay::Workspace);
    w.press(Key::Escape, Modifiers::NONE);
    assert_eq!(w.acrux(|a| a.overlay.clone()), acrux::ui::Overlay::None);
}

#[test]
fn the_workspace_picker_opens_from_a_tool_tab() {
    let mut w = Window::new();
    let overlay = |w: &Window| w.acrux(|a| a.overlay.clone());
    let on_agent = |w: &Window| w.acrux(|a| a.active_state().is_some());
    w.press(Key::F4, Modifiers::NONE);
    assert!(!on_agent(&w));
    // Ctrl+D is the editor's own there; Ctrl+Shift+O works anywhere.
    w.press(Key::D, CTRL);
    assert_eq!(overlay(&w), acrux::ui::Overlay::None);
    w.press(Key::O, CTRL_SHIFT);
    assert_eq!(overlay(&w), acrux::ui::Overlay::Workspace);
    assert!(on_agent(&w));
    w.press(Key::O, CTRL_SHIFT);
    assert_eq!(overlay(&w), acrux::ui::Overlay::None);
}

#[test]
fn setup_and_bare_menu_commands_open_ui_and_f1_closes_settings() {
    let mut w = Window::new();
    w.type_line("/setup");
    assert_eq!(w.acrux(|a| a.overlay.clone()), acrux::ui::Overlay::Settings);
    assert_eq!(w.acrux(|a| a.menus.tab), acrux::ui::menus::SettingsTab::Accounts);
    // F1 while Settings is open closes Settings and shows the keys in the sidebar.
    w.press(Key::F1, Modifiers::NONE);
    assert_eq!(w.acrux(|a| a.overlay.clone()), acrux::ui::Overlay::None);
    assert!(w.acrux(|a| a.sidebar.show_keys));
    w.press(Key::Escape, Modifiers::NONE);
}

#[test]
fn shell_lines_run_in_the_folder_and_show_their_output() {
    use acrux::orbit::state::StreamItem;
    let mut w = Window::new();
    w.type_line("!echo acrux-shell");
    let reply = |w: &Window| {
        let state = w.acrux(|a| a.active_state()).unwrap();
        let at = state.items.iter().position(|i| matches!(i, StreamItem::User { text, .. } if text == "!echo acrux-shell"))?;
        match state.items.get(at + 1) {
            Some(StreamItem::Assistant { markdown, .. }) => Some(markdown.clone()),
            _ => None,
        }
    };
    let started = std::time::Instant::now();
    while !reply(&w).is_some_and(|text| text.contains("*Exit 0")) {
        assert!(started.elapsed().as_secs() < 60, "{:?}", reply(&w));
        std::thread::sleep(std::time::Duration::from_millis(100));
        w.run(Vec::new());
    }
    assert!(reply(&w).unwrap().starts_with("```text\nacrux-shell\n```"));
}

#[test]
fn rename_login_and_remote_control_commands_open_their_ui() {
    use acrux::ui::Overlay;
    use acrux::ui::menus::SettingsTab;
    let mut w = Window::new();
    w.type_line("/rename");
    assert!(w.acrux(|a| a.sidebar.rename.is_some()));
    w.press(Key::Escape, Modifiers::NONE);

    let mut w = Window::new();
    w.type_line("/rename Better title");
    let titled = |w: &Window| w.acrux(|a| a.active_state().unwrap().sessions.iter().any(|s| s.title == "Better title"));
    let started = std::time::Instant::now();
    while !titled(&w) {
        assert!(started.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(50));
        w.run(Vec::new());
    }

    let mut w = Window::new();
    w.type_line("/login");
    assert_eq!(w.acrux(|a| (a.overlay.clone(), a.menus.tab)), (Overlay::Settings, SettingsTab::Accounts));
    let mut w = Window::new();
    w.type_line("/rc");
    assert_eq!(w.acrux(|a| (a.overlay.clone(), a.menus.tab)), (Overlay::Settings, SettingsTab::Bridges));
}
