//! Limits: Antigravity, Claude and Codex 5 h / 7 d windows and Kimi's monthly window, backed by Orbit mobile's usage
//! fetching (`orbit::usage`) and colour ramp (`ui::usage::usage_colour`), with reset countdowns,
//! exact / `~` / `N/A` states, limit-hit badges, tooltips, and manual refresh.

use egui::{Rect, Sense, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::card::{self, Head, put, put_right};
use super::{Act, Row, Section, View};
use crate::orbit::backend::BackendKind;
use crate::orbit::usage::{
    AgentLimits, describe_limits, display_5h_window, effective_windows, format_reset, format_window,
    now_ms,
};
use crate::ui::fx;
use crate::ui::icons::Icon;
use crate::ui::paint::{Gradient, gradient_rect, mix};
use crate::ui::typography::{CONTROL, Ink, KICKER, META, TAG};
use crate::ui::usage::usage_colour;
use crate::ui::widgets::{self, Btn};

pub fn limits_card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let now = now_ms();
    let active_backend = v.state.as_deref().map(|s| s.backend);
    let active_limit_hit = active_backend
        .is_some_and(|b| v.limits.for_backend(b).limit_hit);
    let head = Head {
        section: Section::Limits,
        icon: Icon::Clock,
        title: "Limits",
        meta: if active_limit_hit { "Limit".into() } else { "5h · 7d".into() },
        meta_ink: if active_limit_hit { Ink::Danger } else { Ink::Muted },
        progress: None,
    };
    card::card(ui, v, acts, head, |ui, acts| {
        let agents = [
            (BackendKind::Agy, "Antigravity", v.agent_ink[0], &v.limits.agy),
            (BackendKind::Claude, "Claude", v.agent_ink[1], &v.limits.claude),
            (BackendKind::Codex, "Codex", v.agent_ink[2], &v.limits.codex),
            (BackendKind::Kimi, "Kimi", v.agent_ink[3], &v.limits.kimi),
        ];
        for (i, (kind, name, ink, lim)) in agents.into_iter().enumerate() {
            if i > 0 {
                ui.add_space(4.0);
            }
            agent_limits(ui, v, kind, name, ink, lim, now);
        }
        ui.add_space(4.0);
        let (rect, _) = card::row(ui, 28.0, Sense::hover());
        let label = "Refresh";
        let w = widgets::button_width(ui, Some(13.0), label);
        let btn = Rect::from_min_size(rect.min, vec2(w, rect.height()));
        v.ring(ui, Row::RefreshLimits, btn, v.t.surface.ctrl_radius);
        if widgets::button(ui, btn, Btn::Ghost, v.t.surface.ctrl_radius, Some((Icon::Refresh, 13.0)), label, true, v.t)
            .tip("Fetch fresh usage limits now")
            .clicked()
        {
            acts.push(Act::Select(Section::Limits, 1));
            acts.push(Act::RefreshUsage);
        }
    });
}

/// One agent: its name in its colour, then the 5 h and 7 d windows with reset times and tooltip.
fn agent_limits(
    ui: &mut Ui,
    v: &View<'_>,
    kind: BackendKind,
    name: &str,
    ink: egui::Color32,
    lim: &AgentLimits,
    now: f64,
) {
    let view = describe_limits(kind, kind.label(), Some(lim), now);
    let (short, (p7, e7)) = effective_windows(kind, lim);
    let short = display_5h_window(lim, short, p7);

    let block = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let (rect, _) = card::row(ui, 20.0, Sense::hover());
        let p = ui.painter();
        p.circle_filled(pos2(rect.left() + 3.0, rect.center().y), 3.0, ink);
        put(p, CONTROL.galley(ui, name, ink), rect.left() + 12.0, rect.center().y);
        if lim.limit_hit {
            put_right(p, TAG.galley(ui, "Limit reached", v.t.ink(Ink::Danger)), rect.right(), rect.center().y);
        }
        window(ui, v, "5H", short.pct, short.label(), short.resets_at.filter(|r| *r > now), now);
        window(ui, v, if kind == BackendKind::Kimi { "MO" } else { "7D" }, p7, format_window(p7, e7), lim.resets_7d_at.filter(|r| *r > now), now);
        if lim.limit_hit {
            let has_window_reset = lim.resets_5h_at.is_some_and(|r| r > now)
                || lim.resets_7d_at.is_some_and(|r| r > now);
            let detail = if let Some(at) = lim.limit_resets_at.filter(|r| *r > now && !has_window_reset) {
                Some(format!("resets {}", format_reset(at, now)))
            } else if !has_window_reset {
                lim.limit_message.clone()
            } else {
                None
            };
            if let Some(detail) = detail.filter(|d| !d.is_empty()) {
                let (rect, _) = card::row(ui, 14.0, Sense::hover());
                let max_w = (rect.width() - 12.0).max(40.0);
                put(
                    ui.painter(),
                    META.galley_ellipsized(ui, &detail, v.t.ink(Ink::Danger), max_w),
                    rect.left() + 12.0,
                    rect.center().y,
                );
            }
        }
    });
    let _ = block.response.tip(view.tooltip);
}

/// `5H [meter] 85%` (or `~18%` / `N/A`) and, when known, `resets 19:30 (in 1 h 12 min)` under it.
fn window(
    ui: &mut Ui,
    v: &View<'_>,
    span: &str,
    pct: Option<f64>,
    label: String,
    reset_at: Option<f64>,
    now: f64,
) {
    let t = v.t;
    let (rect, _) = card::row(ui, 18.0, Sense::hover());
    let cy = rect.center().y;
    let p = ui.painter();
    put(p, KICKER.galley(ui, span, t.ink(Ink::Muted)), rect.left() + 12.0, cy);
    let label_col = match pct {
        Some(f) if f >= 0.70 => usage_colour(t.dark, f as f32),
        Some(_) => t.ink(Ink::Secondary),
        None => t.ink(Ink::Muted),
    };
    let pct_x = put_right(p, TAG.galley(ui, &label, label_col), rect.right(), cy);
    let bar = Rect::from_min_max(pos2(rect.left() + 40.0, cy - 3.0), pos2(pct_x - 8.0, cy + 3.0));
    usage_meter(ui, bar, pct.map(|f| f as f32), t, v.fx);
    if let Some(at) = reset_at {
        let (rect, _) = card::row(ui, 14.0, Sense::hover());
        let max_w = (rect.width() - 40.0).max(40.0);
        let text = format!("resets {}", format_reset(at, now));
        put(
            ui.painter(),
            META.galley_ellipsized(ui, &text, t.ink(Ink::Muted), max_w),
            rect.left() + 40.0,
            rect.center().y,
        );
    }
}

/// 6 px pill meter coloured by mobile's smooth usage ramp (empty raised track when `None`).
pub(super) fn usage_meter(ui: &Ui, track: Rect, pct: Option<f32>, t: &crate::ui::style::Tokens, clock: fx::Fx) {
    let p = ui.painter();
    let r = track.height() / 2.0;
    p.rect_filled(track, r, t.raised);
    let Some(pct) = pct.filter(|v| *v > 0.0) else {
        return;
    };
    let clamped = pct.clamp(0.0, 1.0);
    let w = (track.width() * clamped).max(track.height()).min(track.width());
    let fill = Rect::from_min_size(track.min, vec2(w, track.height()));
    let c = usage_colour(t.dark, clamped);
    if clamped >= 0.90 {
        fx::glow_warn(p, fill, r, c, clock);
    }
    let lead = usage_colour(t.dark, (clamped - 0.18).max(0.0));
    let g = Gradient::even(90.0, &[mix(lead, 0.5, c), c]);
    gradient_rect(p, fill, r, &g);
}
