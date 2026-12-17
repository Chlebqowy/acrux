//! Headless release endurance probe. Uses the same demo shell as tests/tabs.rs.
//! ACRUX_DEMO_TABS=claude,editor,terminal,files cargo run --release --example endurance -- 7200
use acrux::orbit::state::StreamItem;
use acrux::ui::tabs::{self, TabCmd};
use acrux::{setup, ui::Shell};
use egui::{Pos2, RawInput, Rect, vec2};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() {
    let seconds: u64 = std::env::args().nth(1).expect("duration in seconds").parse().unwrap();
    assert!((1..=7200).contains(&seconds));
    let ctx = egui::Context::default();
    let shell = Shell::with_demo(Some("populated".into()));
    let mut app = setup::build_with(setup::config(), shell.clone());
    let start = Instant::now();
    let mut frame = |small: bool| {
        let size = if small { vec2(720.0, 480.0) } else { vec2(1440.0, 900.0) };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(start.elapsed().as_secs_f64()),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.frame_ui(ui));
        let _ = ctx.tessellate(out.shapes, out.pixels_per_point);
        out.textures_delta.clear();
        assert!(app.shown_errors().is_empty(), "UI error at {:?}", start.elapsed());
    };
    frame(false);
    let (base, original) = shell.with(&ctx, |a| {
        (a.tabs.len(), a.tabs[0].agent().unwrap().snapshot.lock().unwrap().clone())
    });
    assert!((1..=9).contains(&base));
    println!("elapsed_ms,phase,tabs,frames,p50_us,p95_us,max_us");
    let mut cycle = 0;
    let mut samples = Vec::new();
    let mut last = start;
    let mut count = base;
    let mut tick: usize = 0;
    loop {
        let elapsed = start.elapsed().as_secs();
        let phase = if elapsed < 10 {
            "baseline"
        } else if elapsed >= seconds + 10 {
            "recovery"
        } else if (elapsed - 10) % 60 < 40 {
            "active"
        } else {
            "idle"
        };
        let active = phase == "active";
        let target = if active { [10, 25, 50][cycle % 3] } else { base };
        let before = Instant::now();
        shell.with(&ctx, |a| {
            if count != target {
                tabs::run(a, TabCmd::Select(base - 1));
                for _ in count..target {
                    tabs::run(a, TabCmd::New(None));
                }
                for i in (target..count).rev() {
                    a.close_tab(i);
                }
                if !active {
                    cycle += 1;
                    *a.tabs[0].agent().unwrap().snapshot.lock().unwrap() = original.clone();
                }
                count = target;
                assert_eq!(a.tabs.len(), count);
            }
            if active && tick.is_multiple_of(4) {
                let mut state = original.as_ref().clone();
                let item = state
                    .items
                    .iter_mut()
                    .rev()
                    .find(|i| matches!(i, StreamItem::Assistant { .. }))
                    .unwrap();
                if let StreamItem::Assistant { markdown, streaming, .. } = item {
                    Arc::make_mut(markdown)
                        .push_str(&format!("\n{tick} {}", "🦀 é مرحبا ".repeat(tick % 128)));
                    *streaming = true;
                }
                *a.tabs[0].agent().unwrap().snapshot.lock().unwrap() = Arc::new(state);
            }
            let index = if active && !tick.is_multiple_of(4) { (tick / 4) % count } else { 0 };
            if a.active != index {
                tabs::run(a, TabCmd::Select(index));
            }
            assert_eq!(a.active, index);
        });
        frame(active && (tick / 20) % 2 == 1);
        samples.push(before.elapsed().as_micros());
        tick += 1;
        if last.elapsed() >= Duration::from_secs(5) {
            samples.sort_unstable();
            let n = samples.len();
            println!(
                "{},{phase},{count},{n},{},{},{}",
                start.elapsed().as_millis(),
                samples[n / 2],
                samples[n * 95 / 100],
                samples[n - 1]
            );
            samples.clear();
            last = Instant::now();
        }
        if elapsed >= seconds + 70 {
            break;
        }
        let interval = Duration::from_millis(if active { 50 } else { 500 });
        std::thread::sleep(interval.saturating_sub(before.elapsed()));
    }
}
