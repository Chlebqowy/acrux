//! Usage and Limits. Deck's ◉ Usage (cost or estimate, the context bar with warning at 65 % and
//! danger at 85 %, in / out / cache tokens, turns and tools) and ◎ Limits (agy and Claude, 5 h and
//! 7 d windows, warning at 70 %, danger at 90 %, reset times); look from Orbit mobile (big
//! Display figure, 6 px pill meters, KICKER labels, glass stat tiles).

use egui::{Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::card::{self, Head, Level, meter, put, put_right};
use super::{Act, Section, View};
use crate::orbit::usage::WindowLimitStats;
use crate::ui::icons::Icon;
use crate::ui::typography::{CONTROL, Ink, KICKER, META, NUMBER, TAG};

/// Deck's `fmt_tokens`: 940, 12.4k, 1.2M.
pub fn tokens(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.1}k", n as f64 / 1e3).replace(".0k", "k"),
        _ => format!("{:.1}M", n as f64 / 1e6).replace(".0M", "M"),
    }
}

pub fn usage_card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let s = v.state.as_deref();
    // Deck: the agent's cost, else an estimate from the token counts.
    let cost = s.map(|s| match s.cost_usd {
        Some(c) => format!("${c:.2}"),
        None => format!("~${:.2}", s.input_tokens as f64 * 1.25e-6 + s.output_tokens as f64 * 5e-6),
    });
    let head = Head { section: Section::Usage, icon: Icon::Chart, title: "Usage", meta: cost.unwrap_or_default(), meta_ink: Ink::Primary, progress: None };
    card::card(ui, v, acts, head, |ui, _| {
        let Some(s) = s else {
            card::empty(ui, "No session", v.t);
            return;
        };
        let t = v.t;
        let pct = if s.max_tokens == 0 { 0.0 } else { (s.used_tokens as f64 / s.max_tokens as f64) as f32 };
        let level = Level::of(pct, 0.65, 0.85);
        // 37%   74.8k of 200k context
        let (rect, _) = card::row(ui, 30.0, Sense::hover());
        let p = ui.painter();
        let big = NUMBER.galley(ui, &format!("{:.0}%", pct * 100.0), t.ink(level.ink().unwrap_or(Ink::Primary)));
        let big_w = big.size().x;
        put(p, big, rect.left(), rect.center().y);
        let of = META.galley(ui, &format!("{} of {} context", tokens(s.used_tokens), tokens(s.max_tokens)), t.ink(Ink::Muted));
        put(p, of, rect.left() + big_w + 8.0, rect.center().y + 3.0);
        let (bar, _) = card::row(ui, 6.0, Sense::hover());
        meter(ui, bar, pct, level, t, v.fx);
        ui.add_space(4.0);
        // IN · OUT · CACHE tiles
        let (row, _) = card::row(ui, 44.0, Sense::hover());
        let gap = 6.0;
        let w = (row.width() - 2.0 * gap) / 3.0;
        for (i, (label, value)) in [("IN", s.input_tokens), ("OUT", s.output_tokens), ("CACHE", s.cached_tokens)].into_iter().enumerate() {
            let tile = egui::Rect::from_min_size(pos2(row.left() + i as f32 * (w + gap), row.top()), vec2(w, row.height()));
            let p = ui.painter();
            p.rect(tile, 8.0, t.hover, Stroke::new(1.0, t.fx.border), StrokeKind::Inside);
            put(p, KICKER.galley(ui, label, t.ink(Ink::Muted)), tile.left() + 8.0, tile.top() + 13.0);
            put(p, CONTROL.galley(ui, &tokens(value), t.ink(Ink::Primary)), tile.left() + 8.0, tile.bottom() - 13.0);
        }
        let tools = s.tools.len();
        let foot = format!("{} turn{} · {tools} tool{}", s.turn_count, if s.turn_count == 1 { "" } else { "s" }, if tools == 1 { "" } else { "s" });
        let (rect, _) = card::row(ui, 16.0, Sense::hover());
        put(ui.painter(), META.galley(ui, &foot, t.ink(Ink::Muted)), rect.left(), rect.center().y);
    });
}

pub fn limits_card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let s = v.state.as_deref();
    let head = Head { section: Section::Limits, icon: Icon::Clock, title: "Limits", meta: "5h · 7d".into(), meta_ink: Ink::Muted, progress: None };
    card::card(ui, v, acts, head, |ui, _| {
        let Some(s) = s else {
            card::empty(ui, "No session", v.t);
            return;
        };
        agent_limits(ui, v, "Antigravity", v.agent_ink[0], &s.limits.agy);
        ui.add_space(4.0);
        agent_limits(ui, v, "Claude", v.agent_ink[1], &s.limits.claude);
    });
}

/// One agent: its name in its colour, then the 5 h and 7 d windows.
fn agent_limits(ui: &mut Ui, v: &View<'_>, name: &str, ink: egui::Color32, w: &WindowLimitStats) {
    let (rect, _) = card::row(ui, 20.0, Sense::hover());
    let p = ui.painter();
    p.circle_filled(pos2(rect.left() + 3.0, rect.center().y), 3.0, ink);
    put(p, CONTROL.galley(ui, name, ink), rect.left() + 12.0, rect.center().y);
    window(ui, v, "5H", w.pct_5h() as f32, w.resets_5h.as_deref());
    window(ui, v, "7D", w.pct_7d() as f32, w.resets_7d.as_deref());
}

/// `5H [meter] 85%` and, when known, "resets 19:30" under it.
fn window(ui: &mut Ui, v: &View<'_>, span: &str, pct: f32, reset: Option<&str>) {
    let t = v.t;
    let level = Level::of(pct, 0.70, 0.90);
    let (rect, _) = card::row(ui, 18.0, Sense::hover());
    let cy = rect.center().y;
    let p = ui.painter();
    put(p, KICKER.galley(ui, span, t.ink(Ink::Muted)), rect.left() + 12.0, cy);
    let pct_x = put_right(p, TAG.galley(ui, &format!("{:.0}%", pct * 100.0), t.ink(level.ink().unwrap_or(Ink::Secondary))), rect.right(), cy);
    let bar = egui::Rect::from_min_max(pos2(rect.left() + 40.0, cy - 3.0), pos2(pct_x - 8.0, cy + 3.0));
    meter(ui, bar, pct, level, t, v.fx);
    if let Some(r) = reset.filter(|r| !r.is_empty()) {
        let (rect, _) = card::row(ui, 14.0, Sense::hover());
        put(ui.painter(), META.galley(ui, &format!("resets {r}"), t.ink(Ink::Muted)), rect.left() + 40.0, rect.center().y);
    }
}
