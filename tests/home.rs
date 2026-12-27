//! The home screen of a fresh agent (`ui::home`).

use acrux::prelude::*;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, pos2, vec2};

fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) -> Vec<(String, Pos2)> {
    fn walk(shape: &Shape, out: &mut Vec<(String, Pos2)>) {
        match shape {
            Shape::Text(t) => out.push((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
            Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
    let input = RawInput { screen_rect: Some(screen), events, ..Default::default() };
    let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
    output.textures_delta.clear();
    let mut out = Vec::new();
    output.shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

fn click(pos: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    vec![Event::PointerMoved(pos), button(true), button(false)]
}

#[test]
fn a_fresh_agent_shows_the_home_screen_and_sends_a_suggestion() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = acrux::ui::Shell::with_demo(Some("empty".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let mut texts = Vec::new();
    for _ in 0..4 {
        texts = frame(&ctx, &mut app, Vec::new());
    }
    let find = |label: &str| texts.iter().find(|(t, _)| t == label).map(|(_, p)| *p);
    for label in ["Map this repo", "Run the tests", "Review my diff", "Plan a feature"] {
        assert!(find(label).is_some(), "{label} missing: {texts:?}");
    }
    assert!(app.shown_errors().is_empty());

    let card = find("Run the tests").unwrap_or(pos2(0.0, 0.0));
    frame(&ctx, &mut app, vec![Event::PointerMoved(card)]);
    frame(&ctx, &mut app, click(card));
    let sent = |shell: &acrux::ui::Shell| {
        shell.with(&ctx, |a| {
            let state = a.focused().and_then(|tab| tab.state());
            state.is_some_and(|s| s.prompt_history.iter().any(|p| p.starts_with("Find and run the test suite")))
        })
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !sent(&shell) && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(sent(&shell), "the suggestion was not sent");
}

/// Acrux's own news comes after the agent's: closing a card brings the next one, and the star
/// spirit's opens `/pet` and is not shown again.
#[test]
fn the_star_spirit_is_announced_until_it_is_met() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = acrux::ui::Shell::with_demo(Some("empty".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let mut texts = Vec::new();
    let find = |texts: &[(String, Pos2)], label: &str| texts.iter().find(|(t, _)| t == label).map(|(_, p)| *p);
    for _ in 0..8 {
        for _ in 0..4 {
            texts = frame(&ctx, &mut app, Vec::new());
        }
        if find(&texts, "Meet it").is_some() {
            break;
        }
        let close = find(&texts, "Not now").expect("an agent's card to close");
        frame(&ctx, &mut app, vec![Event::PointerMoved(close)]);
        frame(&ctx, &mut app, click(close));
    }
    let meet = find(&texts, "Meet it").expect("the star spirit's card");
    frame(&ctx, &mut app, vec![Event::PointerMoved(meet)]);
    frame(&ctx, &mut app, click(meet));
    for _ in 0..4 {
        texts = frame(&ctx, &mut app, Vec::new());
    }
    assert!(shell.with(&ctx, |a| a.prefs.pet.is_some() && a.prefs.dismissed_news.iter().any(|id| id == "acrux:pet")));
    assert!(find(&texts, "Meet it").is_none(), "still announced: {texts:?}");
}
