//! The app tab's look: the terminal tab's `.tui-toolbar` and `.tui-window` (Orbit mobile's
//! `terminal.rs`, shared through `terminal::view`), with the app's own window inside the frame.

use std::time::Duration;

use apphost::{FULLSCREEN_CHORD, RELEASE_CHORD};
use egui::{Id, Rect, Ui, pos2};

use super::super::tip::Tip;
use super::{AppAction, AppTab, Fullscreen, Phase};
use crate::ui::fx::{self, Fx};
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::terminal::view::{GAP, empty_hint, toolbar};
use crate::ui::tui_key::{KEY_H, KeyLook, TuiKey};

/// How often a starting app is looked for, a drifting one resettled, and a shown one checked.
const WAITING: Duration = Duration::from_millis(250);
pub(super) const SETTLE: Duration = Duration::from_millis(120);
pub(super) const SHOWN: Duration = Duration::from_secs(1);

/// Draws the tab in the body area. `covered`: a menu or dialog is open over the body, so the
/// app's window (always on top of egui) steps aside.
pub fn show(ui: &mut Ui, app: &mut AppTab, t: &Tokens, frost: Option<fx::Frost>, tab_id: u64, covered: bool) -> Vec<AppAction> {
    let mut actions = Vec::new();
    let area = ui.available_rect_before_wrap();
    let base_id = Id::unique(("acrux-app-tab", tab_id));
    let phase = app.phase();
    let name = app.name();

    // 1. `.tui-toolbar`: the app's name, and what can be done with it on the right.
    let shown = phase == Phase::Shown;
    let restart = TuiKey::new(if shown { "Restart" } else { "Start again" }, KeyLook::Tone(t.warning));
    let give_back = TuiKey::new("Give back", KeyLook::Tone(t.accent));
    let fullscreen = TuiKey::new("Fullscreen", KeyLook::Tone(t.accent));
    let close = TuiKey::new("Close tab", KeyLook::Tone(t.accent));
    let restartable = app.restartable() && matches!(phase, Phase::Shown | Phase::Closed | Phase::Failed(_));
    let stuck = !app.restartable() && matches!(phase, Phase::Closed | Phase::Failed(_));
    let release_hint = format!("{RELEASE_CHORD} releases input");
    let release = TuiKey::new(&release_hint, KeyLook::Tone(t.accent));
    let captured = app.input_capture.active && !covered;
    let fullscreen_available = app.can_fullscreen() && !covered;
    if fullscreen_available && Fullscreen::toggle_requested(ui, app) {
        actions.push(AppAction::Fullscreen);
    }
    let can_fullscreen = fullscreen_available && !captured;
    let spacing = 6.0;
    let mut right_w = 0.0;
    for (key, on) in [(&release, captured), (&fullscreen, can_fullscreen), (&give_back, shown), (&restart, restartable), (&close, stuck)] {
        if on {
            right_w += key.width(ui) + if right_w > 0.0 { spacing } else { 0.0 };
        }
    }
    let hover = app.command_line().unwrap_or_else(|| "A window that was already open".to_owned());
    toolbar(
        ui,
        base_id,
        right_w,
        |ui| {
            TuiKey::new(&name, KeyLook::Agent).icon(Icon::Laptop, 13.0).static_label().show(ui, t).tip(hover);
        },
        |ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            if captured {
                release.static_label().show(ui, t);
            }
            if can_fullscreen
                && fullscreen.show(ui, t).tip(format!("Fill the Acrux window ({FULLSCREEN_CHORD})")).clicked()
            {
                actions.push(AppAction::Fullscreen);
            }
            if shown && give_back.show(ui, t).tip("Hand the window back to the desktop and close this tab").clicked() {
                app.release();
                actions.push(AppAction::CloseTab);
            }
            if restartable && restart.show(ui, t).tip("Close the app and start it again").clicked() {
                app.restart();
                actions.push(AppAction::Toast(format!("Restarting {name}")));
            }
            if stuck && close.show(ui, t).clicked() {
                actions.push(AppAction::CloseTab);
            }
        },
    );

    // 2. `.tui-window`: the app's window sits inside it, clear of the mode guide.
    let top = area.top() + KEY_H + GAP;
    let win = Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), area.bottom().max(top)));
    fx::work_surface(ui.painter(), win, t.work.background, t.fx.border, frost, Fx::of(ui.ctx()));
    let host = clear_of(win.shrink(1.0 + 8.0), crate::ui::mode::guide_rect(ui.ctx()));
    let ctx = ui.ctx().clone();
    let parent = crate::window::parent(&ctx);
    let place = (!covered && host.width() >= 1.0 && host.height() >= 1.0).then(|| place(&ctx, host));
    if app.update(parent, place) {
        ctx.request_repaint();
    }
    // Clicks on Acrux outside the app frame take the keyboard back; clicks on the frame's
    // thin inner margin focus the hosted app instead.
    if app.visible() && !app.cursor_inside() && ui.input(|i| i.pointer.any_pressed()) {
        let pos = ui.input(|i| i.pointer.interact_pos());
        if pos.is_some_and(|p| win.contains(p)) {
            app.focus();
        } else {
            apphost::unfocus(parent);
        }
    }

    let hint = match app.phase() {
        Phase::Idle | Phase::Waiting => {
            ctx.request_repaint_after(WAITING);
            Some(format!("Starting {name}…"))
        }
        Phase::Shown => {
            ctx.request_repaint_after(if !covered && app.settling() { SETTLE } else { SHOWN });
            covered.then(|| format!("{name} steps aside while a menu is open."))
        }
        Phase::Closed if app.restartable() => Some(format!("{name} closed. Start again to reopen it.")),
        Phase::Closed => Some(format!("{name} closed.")),
        Phase::Failed(why) => Some(why),
        Phase::Demo => Some(format!("{name} runs here: its own window sits inside this tab.")),
    };
    if let Some(hint) = hint {
        let colour = if matches!(app.phase(), Phase::Failed(_)) { t.danger } else { t.muted };
        empty_hint(ui, win, &hint, colour);
    }
    actions
}

/// `host` without the part the mode guide covers: cut below it or beside it, whichever keeps
/// more of the window.
fn clear_of(host: Rect, guide: Option<Rect>) -> Rect {
    let Some(guide) = guide.filter(|g| g.intersects(host)) else { return host };
    let below = Rect::from_min_max(pos2(host.left(), (guide.bottom() + GAP).min(host.bottom())), host.max);
    let beside = Rect::from_min_max(host.min, pos2((guide.left() - GAP).max(host.left()), host.bottom()));
    if below.area() >= beside.area() { below } else { beside }
}

/// `rect` in the window's physical pixels, and on the screen in points (macOS docking).
pub(super) fn place(ctx: &egui::Context, rect: Rect) -> apphost::Place {
    let ppp = ctx.pixels_per_point();
    let px = |v: f32| (v * ppp).round() as i32;
    let left = px(rect.left());
    let top = px(rect.top());
    let right = px(rect.right());
    let bottom = px(rect.bottom());
    let client = [left, top, (right - left).max(1), (bottom - top).max(1)];
    let screen = ctx
        .input(|i| i.viewport().inner_rect)
        .map(|inner| [inner.left() + rect.left(), inner.top() + rect.top(), rect.width(), rect.height()]);
    apphost::Place { client, screen }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn keeps_clear_of_the_guide() {
        let host = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0));
        assert_eq!(clear_of(host, None), host);
        // A short, wide card: the window starts below it.
        let wide = Rect::from_min_max(pos2(400.0, 0.0), pos2(1000.0, 100.0));
        assert_eq!(clear_of(host, Some(wide)).top(), 100.0 + GAP);
        // A tall, narrow card: the window ends beside it.
        let tall = Rect::from_min_max(pos2(900.0, 0.0), pos2(1000.0, 700.0));
        assert_eq!(clear_of(host, Some(tall)).right(), 900.0 - GAP);
    }
}
