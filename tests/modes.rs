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
    // A busy computer can take longer than the frames above to publish the change.
    for _ in 0..50 {
        if state().current_mode != before {
            break;
        }
        run(Vec::new());
    }
    assert_ne!(state().current_mode, before);
}

#[test]
fn a_question_is_answered_from_its_card() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = Shell::with_demo(Some("question".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    // Returns where each painted text is.
    let mut run = |events: Vec<Event>| {
        let mut texts = Vec::new();
        for events in [events, Vec::new(), Vec::new()] {
            time += 0.4;
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
            let input = RawInput { screen_rect: Some(screen), events, time: Some(time), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
            output.textures_delta.clear();
            texts = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                    _ => None,
                })
                .collect();
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(app.shown_errors().is_empty());
        texts
    };
    let pending = || shell.with(&ctx, |a| a.active_state().expect("an agent tab").pending_permission.is_some());
    let click = |pos: Pos2| {
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        vec![Event::PointerMoved(pos), button(true), button(false)]
    };
    let at = |texts: &[(String, Pos2)], label: &str| texts.iter().find(|(t, _)| t == label).expect(label).1;

    run(Vec::new());
    let texts = run(Vec::new());
    at(&texts, "QUESTION");
    // "Allow" can't answer a question that has no picks.
    run(vec![press(Key::Y, Modifiers::ALT)]);
    assert!(pending());
    let texts = run(click(at(&texts, "SQLite")));
    let texts = run(click(at(&texts, "Clippy")));
    run(click(at(&texts, "Send answers")));
    assert!(!pending());
}

#[test]
fn pending_cards_keep_the_guide_clear_and_preserve_long_drafts() {
    for (demo, title) in [("question", "QUESTION"), ("permission", "APPROVAL REQUIRED")] {
        let shell = Shell::with_demo(Some(demo.into()));
        let mut app = acrux::setup::build_with(acrux::setup::config(), shell.clone());
        let ctx = egui::Context::default();
        let draft = "unsubmitted draft\n".repeat(12);
        for size in [vec2(320.0, 200.0), vec2(960.0, 640.0)] {
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            let mut visible = false;
            for frame in 0..6 {
                let input = RawInput { screen_rect: Some(screen), predicted_dt: 0.4, ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
                output.textures_delta.clear();
                if frame == 0 {
                    shell.with(&ctx, |a| a.tabs[a.active].draft.clone_from(&draft));
                }
                visible = output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t)
                    if t.galley.text() == title && screen.intersect(s.clip_rect).contains(t.visual_bounding_rect().center())));
            }
            assert!(visible, "{demo} at {size:?}");
            assert!(acrux::ui::mode::guide_cards(&ctx).is_empty());
            assert!(app.shown_errors().is_empty());
            assert_eq!(shell.with(&ctx, |a| a.focused().unwrap().draft.clone()), draft);
            if size.x == 320.0 {
                let action = if demo == "question" { "Skip" } else { "Deny" };
                let mut events = vec![Event::PointerMoved(Pos2::new(156.0, 100.0)), Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -900.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: Modifiers::NONE,
                }];
                let mut reached = false;
                for _ in 0..12 {
                    let input = RawInput { screen_rect: Some(screen), events: std::mem::take(&mut events),
                        predicted_dt: 0.1, ..Default::default() };
                    let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
                    output.textures_delta.clear();
                    reached |= output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t)
                        if t.galley.text() == action && screen.intersect(s.clip_rect).contains_rect(t.visual_bounding_rect())));
                }
                assert!(reached, "cannot scroll to {action}");
            }
        }
    }
}
