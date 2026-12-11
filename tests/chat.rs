//! The two message kinds and the folds, headless.

use acrux::prelude::*;
use acrux::ui::Shell;
use egui::{Pos2, RawInput, Rect, Shape, vec2};

fn texts(shape: &Shape, out: &mut Vec<String>) {
    match shape {
        Shape::Text(t) => out.push(t.galley.text().to_owned()),
        Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, out)),
        _ => {}
    }
}

#[test]
fn a_reply_folds_its_own_tool_calls() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let mut app = acrux::setup::build_with(config, Shell::with_demo(Some("populated".to_owned())));
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 3000.0));
    let mut painted = Vec::new();
    for i in 0..4 {
        let input = RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(i) * 0.5),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
        output.textures_delta.clear();
        painted.clear();
        output.shapes.iter().for_each(|c| texts(&c.shape, &mut painted));
    }
    assert!(app.shown_errors().is_empty());
    for label in ["2 tools used", "2 files (1 modified)"] {
        assert!(painted.iter().any(|t| t == label), "{label}: {painted:?}");
    }
}
