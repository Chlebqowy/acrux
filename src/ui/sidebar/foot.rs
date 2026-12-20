//! The sidebar footer (Orbit's drawer foot: the theme cycle, the bridge button,
//! settings) and the folded rail shown while the sidebar is hidden.

use egui::{Rect, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::{AGENTS, Act, View};
use crate::ui::icons::{Icon, paint_icon, paint_acrux_mark};
use crate::orbit::config::ThemeMode;
use crate::ui::paint::{Gradient, fade, gradient_rect};
use crate::ui::style::Tokens;

use crate::ui::widgets::{Btn, icon_button, interact, sm_button};

pub const FOOT_H: f32 = 54.0;
pub const BTN_H: f32 = 34.0;

/// Top edge of the footer in the sidebar `rect`.
pub fn top(rect: Rect) -> f32 {
    rect.bottom() - FOOT_H
}

/// Theme, the phone bridge, settings.
pub fn draw(ui: &mut Ui, rect: Rect, v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let cy = rect.top() + (FOOT_H - 1.0) / 2.0;
    let theme = Rect::from_center_size(pos2(rect.left() + BTN_H / 2.0, cy), vec2(BTN_H, BTN_H));
    if !v.manual {
        acts.extend(theme_button(ui, theme, v.t, v.theme).map(Act::CycleTheme));
    }
    let settings = Rect::from_center_size(pos2(rect.right() - BTN_H / 2.0, cy), vec2(BTN_H, BTN_H));
    if !v.manual && settings_button(ui, settings, v.t) {
        acts.push(Act::Settings);
    }
    // The phone bridge (Ctrl+Shift+L), hosted by the focused tab (Orbit mobile's .btn-secondary.btn-sm.foot-grow).
    let (left, right) = if v.manual { (rect.left(), rect.right()) } else { (theme.right() + 4.0, settings.left() - 4.0) };
    let bridge = Rect::from_min_max(pos2(left, cy - 18.0), pos2(right, cy + 18.0));
    let s = v.state.as_deref();
    let on = s.is_some_and(|s| s.remote_url.is_some());
    let (kind, label, hint) = match s {
        Some(s) if on => (
            Btn::Primary,
            format!("Phone · {}", s.remote_clients),
            {
                let address = s.remote_url.as_deref().filter(|_| !v.hide_host_address);
                let label = address.map_or_else(|| "Bridge on".to_owned(), |url| format!("Bridge on {url}"));
                format!("{label} · {} connected. Click to stop (Ctrl+Shift+L)", s.remote_clients)
            },
        ),
        Some(s) if s.remote_peer && !s.peer_url.is_empty() => {
            let address = s.peer_url.split_once("://").and_then(|(_, rest)| {
                rest.split(['/', '?', '#']).next().and_then(|host| host.rsplit('@').next())
            });
            let label = address.filter(|_| !v.hide_peer_address)
                .map_or_else(|| "Naron peer".to_owned(), |host| format!("Naron peer · {host}"));
            (Btn::Secondary, "Naron peer".to_owned(), format!("{label}. Click to host this tab (Ctrl+Shift+L)"))
        }
        Some(_) => (Btn::Secondary, "Link phone".to_owned(), "Host the bridge for Naron on your phone (Ctrl+Shift+L)".to_owned()),
        None => (Btn::Secondary, "Link phone".to_owned(), "Open an agent tab first".to_owned()),
    };
    let r = sm_button(ui, bridge, kind, Some((Icon::Phone, 14.0)), &label, s.is_some(), t);
    let r = if s.is_some() { r.tip(hint) } else { r.disabled_tip(hint) };
    if r.clicked() {
        acts.push(Act::ToggleRemote);
    }
}

/// The folded sidebar: mark, show button, the agents.
pub fn rail(ui: &mut Ui, rect: Rect, v: &View<'_>) -> Vec<Act> {
    let t = v.t;
    let mut acts = Vec::new();
    let x = rect.center().x - 0.5;
    if v.manual {
        paint_icon(ui.painter(), Icon::Spark, pos2(x, rect.top() + 32.0), 18.0, t.accent_strong);
    } else {
        paint_acrux_mark(ui.painter(), pos2(x, rect.top() + 32.0), 28.0, t);
    }
    let show = Rect::from_center_size(pos2(x, rect.top() + 72.0), vec2(36.0, 36.0));
    if icon_button(ui, show, "Show sidebar (Ctrl+Shift+B)", Icon::Sidebar, 17.0, true, t).clicked() {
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
            gradient_rect(p, rect, t.surface.ctrl_radius, &wt.fill_grad());
            wt.on_fill
        } else {
            let a = if r.hovered() { 0.20 } else { 0.08 };
            gradient_rect(p, rect, t.surface.ctrl_radius, &Gradient::even(120.0, &[fade(wt.ramp[0], a), fade(wt.ramp[1], a * 0.6)]));
            wt.accent_strong
        };
        paint_icon(p, Icon::agent(kind), rect.center(), 16.0, fg);
        let hint = if selected { kind.label().to_owned() } else { format!("Switch to {}", kind.label()) };
        if r.tip(hint).clicked() && !selected {
            acts.push(Act::Agent(kind));
        }
    }
    if v.manual {
        return acts;
    }
    let bottom = Rect::from_center_size(pos2(x, rect.bottom() - 30.0), vec2(36.0, 36.0));
    if settings_button(ui, bottom, t) {
        acts.push(Act::Settings);
    }
    acts.extend(theme_button(ui, bottom.translate(vec2(0.0, -42.0)), t, v.theme).map(Act::CycleTheme));
    acts
}

pub fn settings_button(ui: &Ui, rect: Rect, t: &Tokens) -> bool {
    icon_button(ui, rect, "Settings (Ctrl+,)", Icon::Settings, 17.0, true, t).clicked()
}

/// Orbit's theme cycle (sun in light themes, moon in dark ones): click for the next theme,
/// right-click for the previous one. Returns the step to take.
pub fn theme_button(ui: &Ui, rect: Rect, t: &Tokens, theme: ThemeMode) -> Option<i32> {
    let icon = if t.dark { Icon::Moon } else { Icon::Sun };
    let label = format!("Theme: {} (click for the next, right-click for the previous, Ctrl+T)", theme.label());
    let r = icon_button(ui, rect, &label, icon, 17.0, true, t);
    if r.clicked() {
        Some(1)
    } else {
        r.secondary_clicked().then_some(-1)
    }
}
