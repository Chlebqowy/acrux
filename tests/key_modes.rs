//! The app's key modes end to end, on demo tabs: the same key means what its mode says.

// egui_kittest needs `accesskit`, which Android builds don't have (see Cargo.toml).
#![cfg(not(target_os = "android"))]

use acrux::prelude::*;
use acrux::ui::mode::Mode;
use acrux::ui::{Overlay, Shell};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use egui_kittest::{Harness, kittest::Queryable};

struct Window {
    app: App,
    shell: Shell,
    ctx: egui::Context,
    time: f64,
}

impl Window {
    /// The demo's three agent tabs.
    fn new() -> Self {
        Self::with_demo("empty")
    }

    fn with_demo(scenario: &str) -> Self {
        let mut config = acrux::setup::config();
        config.app.log_errors = false;
        let shell = Shell::with_demo(Some(scenario.to_owned()));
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

    /// A key press, then frames for it to land.
    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.run(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.run(Vec::new());
        self.run(Vec::new());
    }

    fn key(&mut self, key: Key) {
        self.press(key, Modifiers::NONE);
    }

    fn acrux<R>(&self, f: impl FnOnce(&mut acrux::ui::Acrux) -> R) -> R {
        self.shell.with(&self.ctx, f)
    }

    fn mode(&self) -> Mode {
        self.acrux(|a| a.mode)
    }

    fn cursor(&self) -> Option<usize> {
        self.acrux(|a| match a.overlay {
            Overlay::Tabs { cursor, .. } => Some(cursor),
            _ => None,
        })
    }
}

const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
const CTRL_SHIFT: Modifiers = Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE };

#[test]
fn sidebar_session_shortcuts_open_in_the_background_or_switch_to_the_tab() {
    let mut w = Window::with_demo("populated");
    let (source, count) = w.acrux(|a| (a.focused().unwrap().id, a.tabs.len()));
    w.press(Key::B, CTRL);
    w.key(Key::Num6);
    w.key(Key::ArrowDown);
    let session = w.acrux(|a| a.active_state().unwrap().sessions[a.sidebar.index].clone());

    w.press(Key::Enter, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Sidebar);
    let target = w.acrux(|a| {
        assert_eq!(a.focused().unwrap().id, source);
        assert_eq!(a.tabs.len(), count + 1);
        a.tabs.iter().find(|t| t.state().is_some_and(|s| session.matches(s.backend, s.session_id.as_deref()))).unwrap().id
    });

    w.press(Key::Enter, CTRL);
    assert_eq!(w.mode(), Mode::Composer);
    w.acrux(|a| {
        assert_eq!(a.focused().unwrap().id, target);
        assert_eq!(a.tabs.len(), count + 1);
    });
}

#[test]
fn sidebar_session_menu_uses_shift_from_the_right_click() {
    for (modifiers, background) in [(Modifiers::NONE, false), (Modifiers::SHIFT, true)] {
        let shell = Shell::with_demo(Some("populated".to_owned()));
        let mut config = acrux::setup::config();
        config.app.log_errors = false;
        let app = acrux::setup::build_with(config, shell.clone());
        let mut harness = Harness::builder()
            .with_size(vec2(1440.0, 900.0))
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_eframe(|cc| app.start(cc));
        harness.run_ok();
        let (source, count) = shell.with(&harness.ctx, |a| (a.focused().unwrap().id, a.tabs.len()));
        harness.get_by_label("Open session Audit token telemetry parser")
            .click_button_modifiers(PointerButton::Secondary, modifiers);
        harness.run_ok();
        let label = if background { "Open in new tab Ctrl+Shift+Enter" } else { "Open in new tab Ctrl+Enter" };
        harness.get_by_label(label).click();
        harness.run_ok();

        shell.with(&harness.ctx, |a| {
            assert_eq!(a.tabs.len(), count + 1);
            assert_eq!(a.focused().unwrap().id == source, background);
            assert_eq!(a.tabs[1].state().unwrap().session_id.as_deref(), Some("sess_01jb7p9w4c"));
        });
    }
}

#[test]
fn app_mode_without_capture_hides_the_guide_and_allows_acrux_shortcuts() {
    let mut window = Window::new();
    window.acrux(|acrux| acrux.open_app(acrux::ui::app_tab::Source::Launch(apphost::Launch::parse("demo").unwrap())));
    window.run(Vec::new());
    window.run(Vec::new());
    assert_eq!(window.mode(), Mode::App);
    assert!(acrux::ui::mode::guide_cards(&window.ctx).is_empty());
    assert!(acrux::ui::mode::guide_rect(&window.ctx).is_none());
    window.press(Key::B, CTRL);
    assert_eq!(window.mode(), Mode::Sidebar);
    window.press(Key::Space, CTRL);
    assert_eq!(window.mode(), Mode::Tabs);
    window.key(Key::Escape);
    assert_eq!(window.mode(), Mode::App);
    window.press(Key::I, CTRL);
    assert_eq!(window.mode(), Mode::Inspector);
    window.key(Key::Escape);
    assert_eq!(window.mode(), Mode::App);
    window.press(Key::Num1, CTRL);
    assert_eq!(window.acrux(|acrux| acrux.active), 0);
    assert_eq!(window.mode(), Mode::Composer);
}

#[test]
fn an_arrow_means_what_the_mode_says() {
    let mut w = Window::new();
    assert_eq!(w.mode(), Mode::Composer);
    // In the composer it is the text cursor's: no tab moves.
    w.key(Key::ArrowRight);
    assert_eq!((w.mode(), w.cursor(), w.acrux(|a| a.active)), (Mode::Composer, None, 0));
    w.press(Key::Space, CTRL);
    assert_eq!(w.mode(), Mode::Tabs);
    w.key(Key::ArrowRight);
    assert_eq!(w.cursor(), Some(1));
    w.key(Key::Escape);
    assert_eq!(w.mode(), Mode::Composer);
}

#[test]
fn escape_walks_between_the_composer_and_the_conversation_and_back_from_panels() {
    let mut w = Window::new();
    w.key(Key::Escape);
    assert_eq!(w.mode(), Mode::Conversation);
    w.key(Key::ArrowUp);
    assert_eq!(w.mode(), Mode::Conversation);
    w.key(Key::I);
    assert_eq!(w.mode(), Mode::Composer);
    assert_eq!(w.acrux(|a| a.focused().unwrap().draft.clone()), "");
    for (key, mode) in [(Key::B, Mode::Sidebar), (Key::I, Mode::Inspector)] {
        w.press(key, CTRL);
        assert_eq!(w.mode(), mode);
        w.key(Key::Escape);
        assert_eq!(w.mode(), Mode::Composer);
    }
}

#[test]
fn cards_toggle_by_number_only_in_the_inspector() {
    let mut w = Window::new();
    let closed = |w: &Window| w.acrux(|a| a.inspector.closed.len());
    w.press(Key::Num5, Modifiers::ALT);
    assert_eq!(closed(&w), 0);
    w.press(Key::I, CTRL);
    w.press(Key::Num5, Modifiers::ALT);
    assert_eq!(closed(&w), 1);
    w.key(Key::Num2);
    assert_eq!(closed(&w), 2);
}

#[test]
fn the_inspector_moves_like_the_sidebar() {
    use acrux::ui::inspector::Section;
    let mut w = Window::new();
    let at = |w: &Window| w.acrux(|a| (a.inspector.section, a.inspector.index));
    w.press(Key::I, CTRL);
    // Enters on the focused tab's session (row 0 is the card's header).
    assert_eq!(at(&w), (Section::Sessions, 1));
    w.key(Key::ArrowDown);
    assert_eq!(at(&w), (Section::Sessions, 2));
    w.key(Key::K);
    w.key(Key::K);
    assert_eq!(at(&w), (Section::Sessions, 0));
    // ←/→, H/L and Tab change card, wrapping; Ctrl+↑/↓ stop at the ends.
    w.key(Key::ArrowRight);
    assert_eq!(at(&w).0, Section::Limits);
    w.key(Key::L);
    assert_eq!(at(&w).0, Section::Remote);
    w.key(Key::Tab);
    assert_eq!(at(&w).0, Section::Steps);
    w.press(Key::Tab, Modifiers::SHIFT);
    assert_eq!(at(&w).0, Section::Remote);
    w.press(Key::ArrowDown, CTRL);
    assert_eq!(at(&w).0, Section::Remote);
    w.press(Key::ArrowUp, CTRL);
    assert_eq!(at(&w).0, Section::Limits);
    // Enter on a header opens or closes the card; a digit jumps to a card and opens it.
    w.key(Key::Enter);
    assert!(w.acrux(|a| a.inspector.closed.contains(&Section::Limits)));
    w.key(Key::Num2);
    w.key(Key::Num3);
    assert_eq!(at(&w), (Section::Limits, 0));
    assert!(w.acrux(|a| a.inspector.closed.is_empty()));
    // Enter on a session switches to its tab.
    w.key(Key::Num2);
    w.key(Key::ArrowDown);
    w.key(Key::Enter);
    assert_eq!((w.mode(), w.acrux(|a| a.active)), (Mode::Composer, 1));
}

#[test]
fn every_mode_has_a_command_and_a_key() {
    let mut w = Window::new();
    for (line, mode) in [
        ("/conversation-mode", Mode::Conversation),
        ("/files-mode", Mode::Files),
        ("/terminal-mode", Mode::Terminal),
    ] {
        assert_eq!(w.mode(), Mode::Composer, "before {line}");
        w.run(vec![Event::Text(line.to_owned())]);
        w.key(Key::Enter);
        assert_eq!(w.mode(), mode, "{line}");
        // Every mode switch works from every mode, a terminal included.
        w.press(Key::Space, CTRL_SHIFT);
        assert_eq!(w.mode(), Mode::Composer, "after {line}");
    }
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Terminal);
    w.press(Key::M, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Conversation);
}

#[test]
fn hjkl_move_everywhere_but_the_composer() {
    let mut w = Window::new();
    // In the composer they are letters.
    w.run(vec![
        Event::Key { key: Key::L, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE },
        Event::Text("l".to_owned()),
    ]);
    assert_eq!(w.acrux(|a| a.focused().unwrap().draft.clone()), "l");
    w.press(Key::Space, CTRL);
    w.key(Key::L);
    assert_eq!(w.cursor(), Some(1));
    w.key(Key::H);
    assert_eq!(w.cursor(), Some(0));
    w.press(Key::L, Modifiers::SHIFT);
    assert_eq!(w.cursor(), Some(1), "Shift moves the tab");
    w.key(Key::Escape);
    w.press(Key::B, CTRL);
    let section = w.acrux(|a| a.sidebar.section);
    w.key(Key::L);
    assert_ne!(w.acrux(|a| a.sidebar.section), section);
}

#[test]
fn ctrl_hjkl_match_ctrl_arrows_in_sidebar_and_inspector() {
    use acrux::ui::inspector::Section as Card;
    use acrux::ui::sidebar::Section;

    let mut w = Window::new();
    // Sidebar mode: Ctrl+J/K move between parts, Ctrl+H/L stay in sidebar (not Ctrl+L -> composer).
    w.press(Key::B, CTRL);
    assert_eq!(w.mode(), Mode::Sidebar);
    assert_eq!(w.acrux(|a| a.sidebar.section), Section::Agents);
    w.press(Key::J, CTRL);
    assert_eq!(w.acrux(|a| a.sidebar.section), Section::Workspace);
    w.press(Key::J, CTRL);
    assert_eq!(w.acrux(|a| a.sidebar.section), Section::Sessions);
    w.press(Key::K, CTRL);
    assert_ne!(w.acrux(|a| a.sidebar.section), Section::Sessions);
    w.press(Key::H, CTRL);
    assert_eq!(w.mode(), Mode::Sidebar);
    w.press(Key::L, CTRL);
    assert_eq!(w.mode(), Mode::Sidebar);

    // Inspector mode: Ctrl+J/K move to the card below/above (stopping at ends); Ctrl+H/L stay put.
    w.press(Key::I, CTRL);
    assert_eq!(w.mode(), Mode::Inspector);
    assert_eq!(w.acrux(|a| a.inspector.section), Card::Sessions);
    w.press(Key::J, CTRL);
    assert_eq!(w.acrux(|a| a.inspector.section), Card::Limits);
    w.press(Key::J, CTRL);
    assert_eq!(w.acrux(|a| a.inspector.section), Card::Remote);
    w.press(Key::J, CTRL);
    assert_eq!(w.acrux(|a| a.inspector.section), Card::Remote);
    w.press(Key::K, CTRL);
    assert_eq!(w.acrux(|a| a.inspector.section), Card::Limits);
    w.press(Key::H, CTRL);
    w.press(Key::L, CTRL);
    assert_eq!((w.mode(), w.acrux(|a| a.inspector.section)), (Mode::Inspector, Card::Limits));

    // Outside sidebar/inspector, Ctrl+L still enters Composer mode.
    w.press(Key::M, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Conversation);
    w.press(Key::L, CTRL);
    assert_eq!(w.mode(), Mode::Composer);
}

#[test]
fn editor_mode_shows_guide_popup_and_cycles_multiple_editors() {
    let mut w = Window::new();
    // Entering Editor mode with Ctrl+Shift+E opens an editor tab and shows both guide cards
    // ("Editor mode" + "Change mode").
    w.press(Key::E, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Editor);
    let first_id = w.acrux(|a| a.focused().unwrap().id);
    assert!(w.acrux(|a| a.mode_card));
    assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);

    // With only one editor tab open, Ctrl+Shift+E again leaves back to Composer.
    w.press(Key::E, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Composer);

    // Open a second editor tab with F4 (on top of the existing one).
    w.press(Key::E, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Editor);
    w.key(Key::F4);
    assert_eq!(w.mode(), Mode::Editor);
    let second_id = w.acrux(|a| a.focused().unwrap().id);
    assert_ne!(second_id, first_id);

    // With multiple editor tabs open, Ctrl+Shift+E cycles through them and keeps the popup shown.
    w.press(Key::E, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Editor);
    assert_eq!(w.acrux(|a| a.focused().unwrap().id), first_id);
    assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);

    w.press(Key::E, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Editor);
    assert_eq!(w.acrux(|a| a.focused().unwrap().id), second_id);

    // Terminal mode shortcut (Ctrl+Shift+J) leaves Editor mode directly to a terminal tab,
    // showing the Terminal mode popup and cycling when multiple terminal tabs are open.
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Terminal);
    let first_term = w.acrux(|a| a.focused().unwrap().id);
    assert!(w.acrux(|a| a.mode_card));
    assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);

    // With only one terminal tab open, Ctrl+Shift+J leaves back to Composer.
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Composer);

    // Open a second terminal tab (F5 from Composer opens a terminal tab).
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Terminal);
    w.press(Key::Space, CTRL_SHIFT);
    w.key(Key::F5);
    assert_eq!(w.mode(), Mode::Terminal);
    let second_term = w.acrux(|a| a.focused().unwrap().id);
    assert_ne!(second_term, first_term);

    // With multiple terminal tabs open, Ctrl+Shift+J cycles through them.
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Terminal);
    assert_eq!(w.acrux(|a| a.focused().unwrap().id), first_term);
    assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);

    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Terminal);
    assert_eq!(w.acrux(|a| a.focused().unwrap().id), second_term);

    // And Ctrl+Shift+E jumps back to an editor tab from Terminal mode.
    w.press(Key::E, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Editor);
}

#[test]
fn files_mode_cycles_file_tabs_without_visiting_non_file_tabs() {
    let mut w = Window::new();
    // Entering Files mode with Ctrl+Shift+F opens a files tab and shows both guide cards.
    w.press(Key::F, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Files);
    let first_files = w.acrux(|a| a.focused().unwrap().id);
    assert!(w.acrux(|a| a.mode_card));
    assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);

    // With only one files tab open, Ctrl+Shift+F again leaves back to Composer (matching Editor & Terminal).
    w.press(Key::F, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Composer);

    // Open a second files tab separated by a non-file (terminal) tab.
    w.press(Key::F, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Files);
    w.key(Key::F5);
    assert_eq!(w.mode(), Mode::Terminal);
    w.press(Key::Space, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Composer);
    w.press(Key::F, Modifiers::ALT);
    assert_eq!(w.mode(), Mode::Files);
    let second_files = w.acrux(|a| a.focused().unwrap().id);
    assert_ne!(second_files, first_files);

    // With multiple files tabs open, Ctrl+Shift+F cycles directly between them without visiting
    // any non-file tabs (agent or terminal) and keeps the mode guide shown.
    w.press(Key::F, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Files);
    assert_eq!(w.acrux(|a| a.focused().unwrap().id), first_files);
    assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);

    w.press(Key::F, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Files);
    assert_eq!(w.acrux(|a| a.focused().unwrap().id), second_files);
    assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);
}

#[test]
fn git_mode_switches_and_cycles_git_tabs() {
    let mut w = Window::new();
    w.press(Key::H, Modifiers::ALT);
    assert_eq!(w.mode(), Mode::Git);
    let first_git = w.acrux(|a| a.focused().unwrap().id);
    assert!(w.acrux(|a| a.tabs.iter().any(|t| t.git().is_some())));
    assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);

    // Alt+G still opens a separate top-level Git tab.
    w.press(Key::G, Modifiers::ALT);
    assert_eq!(w.mode(), Mode::Git);
    let second_git = w.acrux(|a| a.focused().unwrap().id);
    assert_ne!(second_git, first_git);

    // With two Git tabs open, Alt+H cycles between them without leaving Git mode.
    w.press(Key::H, Modifiers::ALT);
    assert_eq!(w.mode(), Mode::Git);
    let next = w.acrux(|a| a.focused().unwrap().id);
    assert!(next == first_git || next == second_git);
    assert_ne!(next, second_git);
    assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);

    // Alt+H enters Git mode from Composer too.
    w.press(Key::Space, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Composer);
    w.press(Key::H, Modifiers::ALT);
    assert_eq!(w.mode(), Mode::Git);
    assert_eq!(acrux::ui::commands::find("/git-mode").map(|c| c.group), Some(acrux::ui::commands::Group::Switch));
}

#[test]
fn tool_tabs_keep_their_mode_active_unless_in_another_mode() {
    let mut w = Window::new();
    let click_body = |w: &mut Window| {
        // Click open space inside the body (below the demo file list so it does not open a file).
        let pos = egui::pos2(500.0, 820.0);
        w.run(vec![
            Event::PointerMoved(pos),
            Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ]);
        w.run(Vec::new());
    };

    for (enter_key, expected) in [
        (Key::J, Mode::Terminal),
        (Key::F, Mode::Files),
        (Key::E, Mode::Editor),
    ] {
        w.press(enter_key, CTRL_SHIFT);
        assert_eq!(w.mode(), expected);
        assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2, "{expected:?} shows its guide card");

        // Clicking inside the tab keeps the tool mode and its guide card active.
        click_body(&mut w);
        assert_eq!(w.mode(), expected);
        assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2, "{expected:?} keeps guide after mouse click");

        // Entering Sidebar, Inspector, Tabs or Settings switches to that mode, and leaving
        // returns straight to the tool tab's mode with its guide card and focus intact.
        for (other_key, other_mode) in [
            (Key::B, Mode::Sidebar),
            (Key::I, Mode::Inspector),
            (Key::Space, Mode::Tabs),
            (Key::Comma, Mode::Settings),
        ] {
            w.press(other_key, CTRL);
            assert_eq!(w.mode(), other_mode, "from {expected:?} to {other_mode:?}");
            w.key(Key::Escape);
            assert_eq!(w.mode(), expected, "back to {expected:?} from {other_mode:?}");
            assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2, "{expected:?} guide restored after {other_mode:?}");
        }

        // Terminal and Editor keep egui keyboard focus automatically while their mode is active.
        if matches!(expected, Mode::Terminal | Mode::Editor) {
            assert!(w.ctx.memory(|m| m.focused().is_some()), "{expected:?} keeps egui focus");
        }
    }
}

#[test]
fn alt_shift_m_toggles_guide_fit_live_without_changing_saved_default() {
    use acrux::ui::fx::GuideFit;
    let mut w = Window::new();
    let alt_shift = Modifiers { alt: true, shift: true, ..Modifiers::NONE };

    // Starts with the saved default (Morph) and no override.
    assert_eq!(w.acrux(|a| (a.prefs.guide_fit, a.guide_fit())), (GuideFit::Morph, GuideFit::Morph));
    assert_eq!(acrux::ui::mode::guide_fit(&w.ctx), GuideFit::Morph);

    // Works inside Terminal mode too (where most keys go to the shell).
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Terminal);
    w.press(Key::M, alt_shift);
    assert_eq!(w.mode(), Mode::Terminal);
    assert_eq!(w.acrux(|a| (a.prefs.guide_fit, a.guide_fit())), (GuideFit::Morph, GuideFit::Shrink));
    assert_eq!(acrux::ui::mode::guide_fit(&w.ctx), GuideFit::Shrink);

    // Pressing again toggles back to Morph.
    w.press(Key::M, alt_shift);
    assert_eq!(w.acrux(|a| (a.prefs.guide_fit, a.guide_fit())), (GuideFit::Morph, GuideFit::Morph));
    assert_eq!(acrux::ui::mode::guide_fit(&w.ctx), GuideFit::Morph);

    // Changing the saved default applies when no override is set.
    w.acrux(|a| {
        a.prefs.guide_fit = GuideFit::Shrink;
        a.guide_fit_override = None;
    });
    w.run(Vec::new());
    assert_eq!(acrux::ui::mode::guide_fit(&w.ctx), GuideFit::Shrink);
    w.press(Key::M, alt_shift);
    assert_eq!(w.acrux(|a| (a.prefs.guide_fit, a.guide_fit())), (GuideFit::Shrink, GuideFit::Morph));
}

#[test]
fn shrink_window_terminal_mode_lays_guide_in_two_columns() {
    let mut w = Window::new();
    let alt_shift = Modifiers { alt: true, shift: true, ..Modifiers::NONE };

    // Enter Terminal mode in Morph (1-column detail card).
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Terminal);
    let morph_cards = acrux::ui::mode::guide_cards(&w.ctx);
    assert_eq!(morph_cards.len(), 2);
    let morph_detail = morph_cards[0];

    // Switch to Shrink window mode: Terminal mode guide takes 2 columns (wider and shorter).
    w.press(Key::M, alt_shift);
    assert_eq!(w.mode(), Mode::Terminal);
    let shrink_cards = acrux::ui::mode::guide_cards(&w.ctx);
    assert_eq!(shrink_cards.len(), 2);
    let shrink_detail = shrink_cards[0];
    assert!(
        shrink_detail.width() > morph_detail.width() + 80.0,
        "expected 2-column detail card to be wider: shrink={} morph={}",
        shrink_detail.width(),
        morph_detail.width()
    );
    assert!(
        shrink_detail.height() < morph_detail.height() * 0.7,
        "expected 2-column detail card to be shorter: shrink={} morph={}",
        shrink_detail.height(),
        morph_detail.height()
    );

    // Other modes stay single-column in Shrink mode.
    w.press(Key::E, CTRL_SHIFT);
    assert_eq!(w.mode(), Mode::Editor);
    let editor_shrink = acrux::ui::mode::guide_cards(&w.ctx)[0];
    w.press(Key::M, alt_shift);
    let editor_morph = acrux::ui::mode::guide_cards(&w.ctx)[0];
    assert!((editor_shrink.width() - editor_morph.width()).abs() < 1.0);
}

#[test]
fn tiny_tool_panes_recover_the_guide_when_resized() {
    let mut w = Window::new();
    for (key, mode) in [(Key::E, Mode::Editor), (Key::F, Mode::Files), (Key::J, Mode::Terminal)] {
        w.press(key, CTRL_SHIFT);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(320.0, 200.0));
        for _ in 0..3 {
            w.time += 0.5;
            let input = RawInput { screen_rect: Some(screen), time: Some(w.time), ..Default::default() };
            w.ctx.run_ui(input, |ui| w.app.frame_ui(ui)).textures_delta.clear();
        }
        assert_eq!(w.mode(), mode);
        assert!(acrux::ui::mode::guide_cards(&w.ctx).is_empty());
        w.run(Vec::new());
        w.run(Vec::new());
        assert_eq!(acrux::ui::mode::guide_cards(&w.ctx).len(), 2);
    }
}

#[test]
fn dirty_editor_blocks_single_and_bulk_close_before_any_tab_is_removed() {
    let window = Window::new();
    window.acrux(|a| {
        a.open_editor(None, None);
        let index = a.active;
        a.tabs[index].editor_mut().unwrap().active_mut().draft.push('x');
        let ids = |app: &acrux::ui::Acrux| app.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
        let original = ids(a);
        a.close_tab(index);
        assert_eq!(ids(a), original);
        a.close_others(0);
        assert_eq!(ids(a), original);
        a.close_to_right(0);
        assert_eq!(ids(a), original);
    });
}

#[cfg(unix)]
#[test]
fn invalid_filename_cannot_select_a_different_tab_or_change_recent_files() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let invalid = dir.path().join(std::ffi::OsStr::from_bytes(b"file-\xff "));
    let valid = dir.path().join("file-� ");
    std::fs::write(&valid, "other file").unwrap();
    if let Err(error) = std::fs::write(&invalid, "intended file") {
        // APFS can reject the bytes. Still pass the original OsString to open_editor.
        assert!(cfg!(target_os = "macos") && error.raw_os_error() == Some(92), "{error}");
    }
    Window::new().acrux(|a| {
        a.open_editor(Some(valid.clone()), None);
        assert_eq!(a.prefs.recent_files[0], valid.to_str().unwrap());
        a.open_editor(None, None);
        let before = (a.active, a.tabs.len(), a.prefs.recent_files.clone());
        a.open_editor(Some(invalid), None);
        assert_eq!((a.active, a.tabs.len(), a.prefs.recent_files.clone()), before);
        assert!(a.toast.as_ref().unwrap().0.contains("UTF-8"));
    });
}
