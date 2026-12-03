//! The sidebar footer (Orbit's drawer foot: the theme cycle, agent colours, the bridge button,
//! usage) and the folded rail shown while the sidebar is hidden.

use egui::{Rect, Ui, pos2, vec2};

use super::{AGENTS, Act, View};
use crate::ui::icons::{Icon, paint_icon, paint_acrux_mark};
use crate::ui::paint::{Gradient, fade, gradient_rect};

use crate::ui::widgets::{Btn, R_CTRL, button, icon_button, interact};

const FOOT_H: f32 = 54.0;
const BTN_H: f32 = 34.0;

/// Top edge of the footer in the sidebar `rect`.
pub fn top(rect: Rect) -> f32 {
    rect.bottom() - FOOT_H
}

/// Theme, agent colours, the phone bridge, usage, settings.
pub fn draw(ui: &mut Ui, rect: Rect, v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let cy = rect.top() + (FOOT_H - 1.0) / 2.0;
    let theme = Rect::from_center_size(pos2(rect.left() + BTN_H / 2.0, cy), vec2(BTN_H, BTN_H));
    theme_button(ui, theme, v, acts);
    let colours = theme.translate(vec2(BTN_H + 2.0, 0.0));
    let allowed = v.theme.agent_colors();
    let label = match (allowed, v.per_agent) {
        (false, _) => format!("{} keeps one accent colour for every agent", v.theme.label()),
        (true, true) => "Colours follow the agent (click for Acrux gold)".to_owned(),
        (true, false) => "Acrux gold everywhere (click to follow the agent)".to_owned(),
    };
    if icon_button(ui, colours, &label, Icon::Palette, 17.0, allowed, t).clicked() {
        acts.push(Act::ToggleColors);
    }
    let settings = Rect::from_center_size(pos2(rect.right() - BTN_H / 2.0, cy), vec2(BTN_H, BTN_H));
    settings_button(ui, settings, v, acts);
    let usage = settings.translate(vec2(-(BTN_H + 2.0), 0.0));
    if icon_button(ui, usage, "Usage", Icon::Chart, 17.0, true, t).clicked() {
        acts.push(Act::Usage);
    }
    // The phone bridge (Ctrl+Shift+L), hosted by the focused tab.
    let bridge = Rect::from_min_max(pos2(colours.right() + 6.0, usage.top()), pos2(usage.left() - 6.0, usage.bottom()));
    let s = v.state.as_deref();
    let on = s.is_some_and(|s| s.remote_url.is_some());
    let (kind, label, hint) = match s {
        Some(s) if on => (
            Btn::Primary,
            format!("Phone · {}", s.remote_clients),
            format!("Bridge on {} · {} connected. Click to stop (Ctrl+Shift+L)", s.remote_url.as_deref().unwrap_or(""), s.remote_clients),
        ),
        Some(_) => (Btn::Secondary, "Link phone".to_owned(), "Host the bridge for Orbit on your phone (Ctrl+Shift+L)".to_owned()),
        None => (Btn::Secondary, "Link phone".to_owned(), "Open an agent tab first".to_owned()),
    };
    let r = button(ui, bridge, kind, R_CTRL, Some((Icon::Phone, 14.0)), &label, s.is_some(), t);
    let r = if s.is_some() { r.on_hover_text(hint) } else { r.on_disabled_hover_text(hint) };
    if r.clicked() {
        acts.push(Act::ToggleRemote);
    }
}

/// The folded sidebar: mark, show button, the agents, usage.
pub fn rail(ui: &mut Ui, rect: Rect, v: &View<'_>) -> Vec<Act> {
    let t = v.t;
    let mut acts = Vec::new();
    let x = rect.center().x - 0.5;
    paint_acrux_mark(ui.painter(), pos2(x, rect.top() + 32.0), 28.0, t);
    let show = Rect::from_center_size(pos2(x, rect.top() + 72.0), vec2(36.0, 36.0));
    if icon_button(ui, show, "Show sidebar (Ctrl+B)", Icon::Sidebar, 17.0, true, t).clicked() {
        acts.push(Act::Collapse);
    }
    let s = v.state.as_deref();
    for (i, kind) in AGENTS.into_iter().enumerate() {
        let rect = Rect::from_center_size(pos2(x, rect.top() + 122.0 + i as f32 * 42.0), vec2(36.0, 36.0));
        let wt = v.world(kind);
        let selected = s.is_some_and(|s| s.backend == kind);
        let r = interact(ui, rect, ("rail", kind.short_label()), kind.label(), true, Some(selected));
        let p = ui.painter();
        let fg = if selected {
            gradient_rect(p, rect, R_CTRL, &wt.fill_grad());
            wt.on_fill
        } else {
            let a = if r.hovered() { 0.20 } else { 0.08 };
            gradient_rect(p, rect, R_CTRL, &Gradient::even(120.0, &[fade(wt.ramp[0], a), fade(wt.ramp[1], a * 0.6)]));
            wt.accent_strong
        };
        paint_icon(p, Icon::agent(kind), rect.center(), 16.0, fg);
        let hint = if selected { kind.label().to_owned() } else { format!("Switch to {}", kind.label()) };
        if r.on_hover_text(hint).clicked() && !selected {
            acts.push(Act::Agent(kind));
        }
    }
    let usage = Rect::from_center_size(pos2(x, rect.bottom() - 30.0), vec2(36.0, 36.0));
    if icon_button(ui, usage, "Usage", Icon::Chart, 17.0, true, t).clicked() {
        acts.push(Act::Usage);
    }
    theme_button(ui, usage.translate(vec2(0.0, -42.0)), v, &mut acts);
    settings_button(ui, usage.translate(vec2(0.0, -84.0)), v, &mut acts);
    let keys = usage.translate(vec2(0.0, -126.0));
    if icon_button(ui, keys, "Commands & keys (F1)", Icon::Slash, 16.0, true, t).clicked() {
        acts.push(Act::OpenMenu);
    }
    acts
}

fn settings_button(ui: &Ui, rect: Rect, v: &View<'_>, acts: &mut Vec<Act>) {
    if icon_button(ui, rect, "Settings (Ctrl+,)", Icon::Settings, 17.0, true, v.t).clicked() {
        acts.push(Act::Settings);
    }
}

/// Orbit's theme cycle (sun in light themes, moon in dark ones): click for the next theme,
/// right-click for the previous one.
fn theme_button(ui: &Ui, rect: Rect, v: &View<'_>, acts: &mut Vec<Act>) {
    let icon = if v.t.dark { Icon::Moon } else { Icon::Sun };
    let label = format!("Theme: {} (click for the next, right-click for the previous, Ctrl+T)", v.theme.label());
    let r = icon_button(ui, rect, &label, icon, 17.0, true, v.t);
    if r.clicked() {
        acts.push(Act::CycleTheme(1));
    } else if r.secondary_clicked() {
        acts.push(Act::CycleTheme(-1));
    }
}
