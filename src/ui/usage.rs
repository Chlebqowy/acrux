//! Usage colour ramp and the `.usage-notice` warning/limit banner above the composer,
//! copied 1:1 from Orbit mobile (`agy-pocket/android-egui/src/usage.rs` and `composer.rs`).

use std::collections::HashMap;

use egui::{Color32, Id, Rect, Sense, Ui, Vec2, pos2, vec2};

use super::composer::Look;
use super::fonts::{Family, TextStyle, Weight};
use super::fx::{self, Ease, Env, Floating, Fx, Motion};
use super::icons::{Icon, paint_icon};
use super::style::{R_SM, S2, S3, Tokens};
use crate::orbit::state::AppState;
use crate::orbit::usage::{UsageLevel, UsageNotice};

const TEXT_XS: f32 = 12.0;

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb(((rgb >> 16) & 0xff) as u8, ((rgb >> 8) & 0xff) as u8, (rgb & 0xff) as u8)
}

/// Colour stops of the usage ramp: (fraction used, dark theme, light theme).
/// Copied 1:1 from Orbit mobile `android-egui/src/usage.rs`.
const USAGE_RAMP: [(f32, Color32, Color32); 5] = [
    (0.0, hex(0x5ad08a), hex(0x1c7a45)),
    (0.5, hex(0xa6d85a), hex(0x5f8a12)),
    (0.7, hex(0xefd84a), hex(0x9a7d00)),
    (0.85, hex(0xf09a3e), hex(0xb35a00)),
    (1.0, hex(0xef6b5b), hex(0xbd382b)),
];

/// The colour for `fraction` of a quota used: green, lime, yellow, orange, red, smoothly eased.
pub fn usage_colour(dark: bool, fraction: f32) -> Color32 {
    let f = fraction.clamp(0.0, 1.0);
    let pick = |s: &(f32, Color32, Color32)| if dark { s.1 } else { s.2 };
    let i = USAGE_RAMP
        .iter()
        .rposition(|s| s.0 <= f)
        .unwrap_or(0)
        .min(USAGE_RAMP.len() - 2);
    let (a, b) = (&USAGE_RAMP[i], &USAGE_RAMP[i + 1]);
    let t = ((f - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    fx::mix(pick(a), pick(b), t * t * (3.0 - 2.0 * t))
}

/// UI state for the `.usage-notice` banner (mirrors mobile `Composer::{dismissed_notice, last_notice}`).
#[derive(Debug, Default)]
pub struct UsageNoticeState {
    dismissed: String,
    last: Option<UsageNotice>,
    last_fraction: Option<f64>,
    popup_levels: HashMap<u64, UsageLevel>,
}

impl UsageNoticeState {
    /// Remember the last severity observed in each focused tab across tab switches.
    pub(crate) fn popup(&mut self, tab: u64, notice: Option<UsageNotice>) -> Option<String> {
        let Some(notice) = notice else {
            self.popup_levels.remove(&tab);
            return None;
        };
        let previous = self.popup_levels.insert(tab, notice.level);
        (previous != Some(notice.level)).then(|| format!("{}\n{}", notice.title, notice.body))
    }

    /// Notice currently visible (filtered by dismissed key; `Limit` cannot be dismissed).
    fn active(&self, s: &AppState) -> (Option<UsageNotice>, Option<f64>) {
        let view = s.usage_view();
        let shown = view.notice.filter(|n| n.level == UsageLevel::Limit || n.key != self.dismissed);
        (shown, view.fraction)
    }

    /// Vertical space reserved above the composer for the notice (`0.0` when hidden).
    pub fn space(&self, ui: &Ui, s: &AppState, width: f32) -> f32 {
        let (shown, _) = self.active(s);
        let notice = shown.as_ref().or(self.last.as_ref());
        let p = fx::presence(ui.ctx(), Id::unique("composer-usage-notice"), shown.is_some(), Motion::Float);
        if !p.mounted {
            return 0.0;
        }
        let Some(n) = notice else { return 0.0 };
        measure_height(ui, n, width) + S2
    }

    /// Draws the `.usage-notice` banner immediately above `composer_top` inside `area`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, ui: &mut Ui, area: Rect, composer_top: f32, width: f32, s: &AppState, t: &Tokens, look: &Look) {
        let ctx = ui.ctx().clone();
        let (shown, fraction) = self.active(s);
        if let Some(n) = &shown {
            self.last = Some(n.clone());
            self.last_fraction = fraction;
        }
        let p = fx::presence(&ctx, Id::unique("composer-usage-notice"), shown.is_some(), Motion::Float);
        if !p.mounted {
            self.last = None;
            self.last_fraction = None;
            return;
        }
        let Some(notice) = self.last.clone() else {
            return;
        };
        let target_frac = self.last_fraction.or(fraction).unwrap_or(if notice.level == UsageLevel::Limit { 1.0 } else { 0.9 }) as f32;
        let eased = fx::tween(&ctx, Id::unique("composer-usage-fraction"), target_frac, 0.6, Ease::STANDARD);
        let tone = usage_colour(t.dark, eased);

        let w = width.min(area.width());
        let h = measure_height(ui, &notice, w);
        let left = area.center().x - w / 2.0;
        let top = composer_top - S2 - h;
        let rect = Rect::from_min_size(pos2(left, top), vec2(w, h));
        let env = Env {
            t: &t.fx,
            frost: look.frost,
            busy: s.turn_active,
            launching: s.launching(),
            fx: Fx::at(look.clock, Fx::mode(&ctx)),
        };

        let limit = notice.level == UsageLevel::Limit;
        let close_w = if limit { 0.0 } else { 26.0 + S2 };
        let body_w = (w - 2.0 - 2.0 * S3 - 15.0 - S2 - close_w).max(40.0);
        let lh = TEXT_XS * 1.45;
        let title = TextStyle::new(Family::Sans, Weight::W700, TEXT_XS)
            .line_height(1.45)
            .galley_wrapped(ui, &notice.title, tone, body_w);
        let body = TextStyle::new(Family::Sans, Weight::W400, TEXT_XS)
            .line_height(1.45)
            .galley_wrapped(ui, &notice.body, t.text, body_w);

        let mut dismissed = false;
        let tr = p.transform(rect);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        child.multiply_opacity(p.opacity);
        child.with_visual_transform(tr, |ui| {
            let painter = ui.painter().clone();
            fx::floating(&painter, rect, Floating::UsageNotice { tone }, &env);
            let inner = rect.shrink2(vec2(1.0 + S3, 1.0 + S2));
            paint_icon(
                &painter,
                Icon::Alert,
                pos2(inner.left() + 7.5, inner.top() + 1.0 + 7.5 + (lh - 15.0).max(0.0) / 2.0 - 1.0),
                15.0,
                tone,
            );
            let tx = inner.left() + 15.0 + S2;
            painter.galley(pos2(tx, inner.top()), title.clone(), tone);
            painter.galley(pos2(tx, inner.top() + title.size().y.max(lh)), body.clone(), t.text);
            if !limit {
                let close = Rect::from_min_size(pos2(inner.right() - 26.0, inner.top()), Vec2::splat(26.0));
                let resp = ui.interact(close, Id::unique("usage-notice-close"), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Dismiss usage warning"));
                if resp.hovered() {
                    painter.rect_filled(close, R_SM, t.raised);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let icon_col = if resp.hovered() { t.text } else { t.muted };
                paint_icon(&painter, Icon::Close, close.center(), 13.0, icon_col);
                if resp.clicked() && !p.exiting {
                    dismissed = true;
                }
            }
        });
        if dismissed {
            self.dismissed = notice.key;
            ctx.request_repaint();
        }
    }
}

fn measure_height(ui: &Ui, n: &UsageNotice, w: f32) -> f32 {
    let limit = n.level == UsageLevel::Limit;
    let close_w = if limit { 0.0 } else { 26.0 + S2 };
    let body_w = (w - 2.0 - 2.0 * S3 - 15.0 - S2 - close_w).max(40.0);
    let lh = TEXT_XS * 1.45;
    let title = TextStyle::new(Family::Sans, Weight::W700, TEXT_XS)
        .line_height(1.45)
        .galley_wrapped(ui, &n.title, Color32::WHITE, body_w);
    let body = TextStyle::new(Family::Sans, Weight::W400, TEXT_XS)
        .line_height(1.45)
        .galley_wrapped(ui, &n.body, Color32::WHITE, body_w);
    2.0 + 2.0 * S2 + title.size().y.max(lh) + body.size().y.max(lh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_reports_severity_transitions_per_tab() {
        let notice = |level, body: &str| Some(UsageNotice {
            level,
            key: body.into(),
            title: "Usage".into(),
            body: body.into(),
        });
        let mut state = UsageNoticeState::default();
        let warn = || notice(UsageLevel::Warn, "Close to the limit.");
        assert_eq!(state.popup(1, None), None);
        assert_eq!(state.popup(1, warn()).as_deref(), Some("Usage\nClose to the limit."));
        assert!(state.popup(2, warn()).is_some());
        assert_eq!(state.popup(1, notice(UsageLevel::Warn, "The window resets soon.")), None);
        assert!(state.popup(1, notice(UsageLevel::Limit, "The limit was reached.")).is_some());
        assert_eq!(state.popup(1, notice(UsageLevel::Limit, "The reset time changed.")), None);
        assert_eq!(state.popup(1, None), None);
        assert!(state.popup(1, warn()).is_some());
    }

    #[test]
    fn usage_colour_runs_from_green_to_red_smoothly() {
        assert_eq!(usage_colour(true, 0.0), USAGE_RAMP[0].1);
        assert_eq!(usage_colour(true, 0.5), USAGE_RAMP[1].1);
        assert_eq!(usage_colour(true, 0.7), USAGE_RAMP[2].1);
        assert_eq!(usage_colour(true, 1.0), USAGE_RAMP[4].1);
        assert_eq!(usage_colour(false, 0.0), USAGE_RAMP[0].2);
    }
}
