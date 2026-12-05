//! In-app notification cards: bottom-right placement, configurable auto-decay, and hover/focus
//! pause.

use acrux::orbit::backend::BackendKind;
use acrux::orbit::notify::{Event, Kind};
use acrux::prelude::*;
use acrux::ui::Shell;
use acrux::ui::notices::Notice;
use egui::{Event as EguiEvent, Pos2, RawInput, Rect, ViewportId, vec2};

struct Harness {
    app: App,
    shell: Shell,
    ctx: egui::Context,
    time: f64,
}

impl Harness {
    fn new(timeout_secs: u32) -> Self {
        let mut config = acrux::setup::config();
        config.app.log_errors = false;
        let shell = Shell::with_demo(Some("populated".to_owned()));
        let app = acrux::setup::build_with(config, shell.clone());
        let ctx = egui::Context::default();
        let mut h = Self { app, shell, ctx, time: 0.0 };
        h.shell.with(&h.ctx, |a| {
            a.prefs.notify_in_app = true;
            a.prefs.notify_timeout_secs = timeout_secs;
        });
        h.step(0.1, Vec::new(), true);
        h
    }

    fn push_notice(&mut self, summary: &str) -> u64 {
        let now = self.time;
        self.shell.with(&self.ctx, |a| {
            let focused = a.tabs.get(a.focused_index()).map(|t| t.id);
            let tab = a.tabs.iter().find(|t| Some(t.id) != focused).expect("another tab").id;
            let id = a.notices.list.last().map_or(1, |n| n.id + 1);
            a.notices.list.push(Notice {
                id,
                tab,
                event: Event {
                    kind: Kind::Finished,
                    agent: BackendKind::Claude,
                    place: "acrux".to_owned(),
                    summary: summary.to_owned(),
                    request: None,
                },
                born: now,
            });
            id
        })
    }

    fn step(&mut self, dt: f64, events: Vec<EguiEvent>, focused: bool) -> Vec<(String, Rect)> {
        self.time += dt;
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0));
        let mut input = RawInput { screen_rect: Some(screen), events, time: Some(self.time), ..Default::default() };
        input.viewports.entry(ViewportId::ROOT).or_default().focused = Some(focused);
        let mut output = self.ctx.run_ui(input, |ui| self.app.frame_ui(ui));
        output.textures_delta.clear();
        assert!(self.app.shown_errors().is_empty(), "{:?}", self.app.shown_errors());
        let mut out = Vec::new();
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), Rect::from_min_size(t.pos, t.galley.size()))),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        for c in &output.shapes {
            collect(&c.shape, &mut out);
        }
        out
    }

    fn count(&self) -> usize {
        self.shell.with(&self.ctx, |a| a.notices.list.len())
    }
}

#[test]
fn cards_appear_in_the_bottom_right_of_the_body() {
    let mut h = Harness::new(10);
    h.push_notice("Bottom right placement check");
    h.step(0.05, Vec::new(), true);
    let texts = h.step(0.3, Vec::new(), true);
    let body = h
        .app
        .layout()
        .items
        .iter()
        .find(|item| item.component.is_some_and(|n| n.as_str() == "body"))
        .expect("body rect")
        .area;
    let (_, rect) = texts
        .iter()
        .find(|(text, _)| text.contains("Bottom right placement check"))
        .expect("notice summary painted");
    assert!(
        rect.center().x > body.center().x,
        "expected card in right half of body ({body:?}), got text at {rect:?}"
    );
    assert!(
        rect.center().y > body.center().y,
        "expected card in bottom half of body ({body:?}), got text at {rect:?}"
    );
}

#[test]
fn cards_decay_after_timeout_and_never_when_zero() {
    let mut h = Harness::new(5);
    h.push_notice("Auto decay test");
    h.step(0.1, Vec::new(), true);
    assert_eq!(h.count(), 1);
    // Still present before timeout elapses.
    h.step(4.5, Vec::new(), true);
    assert_eq!(h.count(), 1);
    // Past timeout: triggers fade-out (220 ms), then unmounts.
    h.step(0.6, Vec::new(), true);
    h.step(0.3, Vec::new(), true);
    assert_eq!(h.count(), 0);

    // Timeout 0 ("Never") keeps the card indefinitely.
    let mut never = Harness::new(0);
    never.push_notice("Persistent notice");
    never.step(0.1, Vec::new(), true);
    never.step(120.0, Vec::new(), true);
    never.step(1.0, Vec::new(), true);
    assert_eq!(never.count(), 1);
}

#[test]
fn hover_and_unfocused_window_pause_decay() {
    let mut h = Harness::new(5);
    h.push_notice("Hover pauses decay");
    h.step(0.05, Vec::new(), true);
    let texts = h.step(0.3, Vec::new(), true);
    let (_, rect) = texts
        .iter()
        .find(|(text, _)| text.contains("Hover pauses decay"))
        .expect("notice summary painted");
    // Unfocused window: timer waits.
    h.step(10.0, Vec::new(), false);
    h.step(1.0, Vec::new(), false);
    assert_eq!(h.count(), 1);
    // Focused + hovering over the card: timer resets and keeps waiting.
    h.step(1.0, vec![EguiEvent::PointerMoved(rect.center())], true);
    h.step(4.0, vec![EguiEvent::PointerMoved(rect.center())], true);
    h.step(4.0, vec![EguiEvent::PointerMoved(rect.center())], true);
    assert_eq!(h.count(), 1);
    // Move pointer away: now it decays after 5 s + fade-out.
    h.step(0.1, vec![EguiEvent::PointerMoved(Pos2::new(5.0, 5.0))], true);
    h.step(5.2, Vec::new(), true);
    h.step(0.3, Vec::new(), true);
    assert_eq!(h.count(), 0);
}
