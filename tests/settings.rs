//! The Settings window, headless: every tab draws at the minimum and default window sizes, and
//! it opens and closes over an agent tab and the usage view.

use acrux::prelude::*;
use acrux::ui::menus::SettingsTab;
use acrux::ui::{Overlay, Shell};
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2, vec2};

#[test]
fn every_tab_draws_and_escape_closes() {
    for (size, tabs) in [(vec2(320.0, 200.0), "claude"), (vec2(720.0, 480.0), "claude"), (vec2(1440.0, 900.0), "claude"), (vec2(1440.0, 900.0), "usage")] {
        run(size, tabs);
    }
}

fn run(size: Vec2, tabs: &str) {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = Shell::with_demo(Some("empty".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut run = |events: Vec<Event>| {
        let mut clashes = Vec::new();
        for (i, events) in [events, Vec::new(), Vec::new()].into_iter().enumerate() {
            time += if i == 0 { 0.05 } else { 0.4 };
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            let input = RawInput { screen_rect: Some(screen), events, time: Some(time), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
            output.textures_delta.clear();
            clashes = output.shapes.iter().filter_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text().contains("use of") => Some(t.galley.text().to_owned()),
                _ => None,
            }).collect();
        }
        assert!(app.shown_errors().is_empty());
        assert!(clashes.is_empty(), "id clashes: {clashes:?}");
    };
    let overlay = || shell.with(&ctx, |a| a.overlay.clone());
    run(Vec::new());
    if tabs == "usage" {
        shell.with(&ctx, |a| a.open_usage(&ctx));
        run(Vec::new());
    }
    run(vec![Event::Key {
        key: Key::Comma,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers { ctrl: true, command: true, ..Modifiers::NONE },
    }]);
    assert_eq!(overlay(), Overlay::Settings, "{tabs}");
    for tab in SettingsTab::ALL {
        shell.with(&ctx, |a| a.menus.tab = tab);
        run(Vec::new());
    }
    // Ctrl+Tab and Ctrl+Shift+Tab walk the Settings tabs.
    shell.with(&ctx, |a| a.menus.tab = SettingsTab::General);
    run(vec![Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers { ctrl: true, command: true, ..Modifiers::NONE },
    }]);
    assert_eq!(shell.with(&ctx, |a| a.menus.tab), SettingsTab::Keys, "{tabs}");
    run(vec![Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE },
    }]);
    assert_eq!(shell.with(&ctx, |a| a.menus.tab), SettingsTab::General, "{tabs}");
    run(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    assert_eq!(overlay(), Overlay::None, "{tabs}");
}

#[test]
fn wheel_scrolls_the_tab_body() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = Shell::with_demo(Some("empty".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    // Text positions after the frames settle.
    let mut run = |events: Vec<Event>| {
        let mut texts = Vec::new();
        for events in std::iter::once(events).chain(std::iter::repeat_n(Vec::new(), 20)) {
            time += 0.1;
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(720.0, 480.0));
            let input = RawInput { screen_rect: Some(screen), events, time: Some(time), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
            output.textures_delta.clear();
            texts = output.shapes.iter().filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(format!("{}@{:.0},{:.0}", t.galley.text(), t.pos.x, t.pos.y)),
                _ => None,
            }).collect();
        }
        texts
    };
    run(Vec::new());
    shell.with(&ctx, |a| a.overlay = Overlay::Settings);
    shell.with(&ctx, |a| a.menus.tab = SettingsTab::Keys);
    run(Vec::new());
    let before = run(vec![Event::PointerMoved(Pos2::new(450.0, 240.0))]);
    let after = run(vec![Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -200.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    }]);
    assert_ne!(before, after, "the wheel did not move anything");
}

#[test]
fn compact_settings_follow_selection_and_scroll_to_actions() {
    for size in [vec2(320.0, 200.0), vec2(267.0, 167.0)] {
        check_compact_actions(size);
    }
}

fn check_compact_actions(size: Vec2) {
    let shell = Shell::with_demo(Some("empty".into()));
    let mut app = acrux::setup::build_with(acrux::setup::config(), shell.clone());
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    let mut run = |events: Vec<Event>, frames: usize| {
        let mut visible = Vec::new();
        for events in std::iter::once(events).chain(std::iter::repeat_n(Vec::new(), frames)) {
            let input = RawInput { screen_rect: Some(screen), events, predicted_dt: 0.25, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
            output.textures_delta.clear();
            assert!(!output.shapes.iter().any(|s| matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == "Unaligned")), "{size:?}");
            visible = output.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if screen.intersect(s.clip_rect).contains_rect(t.visual_bounding_rect()) =>
                    Some(t.galley.text().to_owned()),
                _ => None,
            }).collect();
        }
        visible
    };
    run(vec![], 2);
    run(vec![Event::Key {
        key: Key::Comma, physical_key: None, pressed: true, repeat: false,
        modifiers: Modifiers { ctrl: true, command: true, ..Modifiers::NONE },
    }], 4);
    for tab in [SettingsTab::About, SettingsTab::Accounts, SettingsTab::Look] {
        shell.with(&ctx, |a| a.menus.tab = tab);
        let visible = run(vec![], 4);
        assert!(visible.iter().any(|s| s == tab.label()), "{tab:?}: {visible:?}");
    }
    let visible = run(vec![Event::PointerMoved(Pos2::new(size.x / 2.0, size.y - 36.0)), Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -9000.0),
        phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    }], 12);
    for label in ["Cancel", "Save settings"] {
        assert!(visible.iter().any(|s| s == label), "{label}: {visible:?}");
    }
}
