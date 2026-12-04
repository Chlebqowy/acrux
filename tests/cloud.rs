//! The sidebar's Cloud section, headless: heading, buttons and the demo's saved conversations.

use acrux::prelude::*;
use acrux::ui::Shell;
use egui::{Pos2, RawInput, Rect, vec2};

fn painted(size: egui::Vec2) -> Vec<String> {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let mut app = acrux::setup::build_with(config, Shell::with_demo(Some("empty".to_owned())));
    let ctx = egui::Context::default();
    let mut texts = Vec::new();
    for frame in 0..4 {
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let input = RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) * 0.4),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
        output.textures_delta.clear();
        texts = output
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
    }
    assert!(app.shown_errors().is_empty());
    texts
}

#[test]
fn lists_saved_conversations() {
    let texts = painted(vec2(1440.0, 900.0));
    for wanted in ["Save", "Fix the bridge reconnect", "Usage view layout"] {
        assert!(texts.iter().any(|t| t.contains(wanted)), "{wanted} not painted: {texts:?}");
    }
    assert!(texts.iter().any(|t| t.to_lowercase().starts_with("cloud")), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("use of")), "id clash: {texts:?}");
}

#[test]
fn survives_a_small_window() {
    painted(vec2(720.0, 480.0));
}
