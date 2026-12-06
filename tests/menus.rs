//! The floating menus, headless: they open from `/` and their shortcuts, take their keys before
//! the composer, and close again.

use acrux::prelude::*;
use acrux::ui::{Overlay, Shell};
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

#[test]
fn menus_open_from_slash_and_shortcuts_and_close() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = Shell::with_demo(Some("empty".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut run = |events: Vec<Event>| {
        // A few frames, so entry and exit animations finish.
        for (i, events) in [events, Vec::new(), Vec::new()].into_iter().enumerate() {
            time += if i == 0 { 0.05 } else { 0.4 };
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
            let input = RawInput { screen_rect: Some(screen), events, time: Some(time), ..Default::default() };
            ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
        }
        assert!(app.shown_errors().is_empty());
    };
    let state = || shell.with(&ctx, |a| (a.overlay.clone(), a.focused().unwrap().draft.clone()));
    let enter = || vec![press(Key::Enter, Modifiers::NONE)];
    let escape = || vec![press(Key::Escape, Modifiers::NONE)];

    run(Vec::new());
    run(vec![Event::Text("/setti".to_owned())]);
    run(enter());
    assert_eq!(state(), (Overlay::Settings, String::new()));
    run(escape());
    assert_eq!(state().0, Overlay::None);

    run(vec![press(Key::Comma, Modifiers { ctrl: true, command: true, ..Modifiers::NONE })]);
    assert_eq!(state().0, Overlay::Settings);
    run(escape());

    run(vec![press(Key::M, Modifiers { ctrl: true, command: true, ..Modifiers::NONE })]);
    assert!(matches!(state().0, Overlay::Picker { .. }));
    run(enter());
    assert_eq!(state().0, Overlay::None);
    assert!(shell.with(&ctx, |a| a.toast.is_some()));

    // The skills menu opens when the agent has skills (this depends on the machine), else says so.
    let keys = Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE };
    run(vec![press(Key::S, keys)]);
    if matches!(state().0, Overlay::Skills { .. }) {
        run(enter());
        assert!(!state().1.is_empty());
        shell.with(&ctx, |a| {
            let i = a.focused_index();
            a.tabs[i].draft.clear();
        });
        run(Vec::new());
    }
    assert_eq!(state().0, Overlay::None);

    // A command without a menu is completed, then left for the composer to send.
    run(vec![Event::Text("/cle".to_owned())]);
    run(enter());
    assert_eq!(state(), (Overlay::None, "/clear ".to_owned()));
}

#[test]
fn enter_in_workspace_selector_selects_workspace() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = Shell::with_demo(Some("empty".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut run = |events: Vec<Event>| {
        for (i, events) in [events, Vec::new(), Vec::new()].into_iter().enumerate() {
            time += if i == 0 { 0.05 } else { 0.4 };
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
            let input = RawInput { screen_rect: Some(screen), events, time: Some(time), ..Default::default() };
            ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
        }
        assert!(app.shown_errors().is_empty());
    };
    let overlay = || shell.with(&ctx, |a| a.overlay.clone());

    run(Vec::new());
    // Open the workspace selector with Ctrl+Shift+O.
    let ctrl_shift = Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE };
    run(vec![press(Key::O, ctrl_shift)]);
    assert_eq!(overlay(), Overlay::Workspace);

    // Browse into a subfolder with ArrowRight, then press Enter to select it as the workspace.
    run(vec![press(Key::ArrowRight, Modifiers::NONE)]);
    assert_eq!(overlay(), Overlay::Workspace);
    run(vec![press(Key::Enter, Modifiers::NONE)]);
    assert_eq!(overlay(), Overlay::None);
}
