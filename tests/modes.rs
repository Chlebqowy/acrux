//! Headless: choosing a mode reaches the tab's engine, and the approval prompt can be answered.

use std::time::Duration;

use acrux::prelude::*;
use acrux::ui::Shell;
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

#[test]
fn mode_menu_switches_the_mode_and_a_prompt_is_answered() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = Shell::with_demo(Some("permission".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut run = |events: Vec<Event>| {
        for events in [events, Vec::new(), Vec::new()] {
            time += 0.4;
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
            let input = RawInput { screen_rect: Some(screen), events, time: Some(time), ..Default::default() };
            ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
            // The engine runs on its own task: let it publish.
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(app.shown_errors().is_empty());
    };
    let state = || shell.with(&ctx, |a| a.active_state().expect("an agent tab"));

    run(Vec::new());
    assert!(state().pending_permission.is_some());
    run(vec![press(Key::N, Modifiers::ALT)]);
    assert!(state().pending_permission.is_none());

    let before = state().current_mode.clone();
    run(vec![press(Key::O, Modifiers { ctrl: true, command: true, ..Modifiers::NONE })]);
    run(vec![press(Key::ArrowDown, Modifiers::NONE)]);
    run(vec![press(Key::Enter, Modifiers::NONE)]);
    assert_ne!(state().current_mode, before);
}
