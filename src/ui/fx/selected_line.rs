//! Selection treatments shared by file rows, source lines and terminal cells.
//!
//! Copied from Orbit mobile (`android-egui/src/fx/selected_line.rs`); takes the agent colours
//! instead of mobile's `Palette`.

use super::Fx;
use crate::ui::paint::{self as theme, Gradient, fade};
use egui::{Color32, Rect, Stroke, StrokeKind, pos2, vec2};

/// Paints the active row, with a shimmer and focus halo in Full effects mode.
/// Uses active theme + agent colours; Full mode animates a subtle orbital shimmer + a halo on the
/// cursor (`cursor_x`, or the row centre for rows without a cursor), Fast mode draws a crisp
/// static tinted band with left accent rail.
pub fn paint_selected_line(painter: &egui::Painter, rect: Rect, agent: [Color32; 3], fx: Fx, cursor_x: Option<f32>) {
    let radius = 6.0;
    let a0 = agent[0];
    let a1 = agent[1];
    let a2 = agent[2];

    if fx.full() {
        // 1. Base agent-tinted horizontal aura band
        let base_grad = Gradient::new(90.0, &[(0.0, fade(a0, 0.16)), (0.45, fade(a1, 0.08)), (1.0, fade(a2, 0.03))]);
        theme::gradient_rect(painter, rect, radius, &base_grad);

        // Let the entire gradient leave the row before the cycle wraps.
        let phase = (fx.time / 5.5).rem_euclid(1.0) as f32;
        let sweep_w = (rect.width() * 0.42).clamp(64.0, 220.0);
        let sweep_cx = rect.left() - sweep_w * 0.5 + phase * (rect.width() + sweep_w);
        let sweep = Rect::from_center_size(pos2(sweep_cx, rect.center().y), vec2(sweep_w, rect.height()));
        if sweep.intersects(rect) {
            let shimmer = Gradient::new(
                90.0,
                &[(0.0, Color32::TRANSPARENT), (0.5, fade(a2, 0.13)), (1.0, Color32::TRANSPARENT)],
            );
            let clip = painter.clip_rect().intersect(rect);
            theme::gradient_rect(&painter.with_clip_rect(clip), sweep, radius, &shimmer);
        }

        // 3. Soft halo on the cursor. It is clipped at the row edge rather than shrunk, so its
        // peak stays on the cursor instead of being pushed inwards.
        let halo_w = 56.0;
        let cx = cursor_x.unwrap_or(rect.center().x).clamp(rect.left(), rect.right());
        let halo = Rect::from_center_size(pos2(cx, rect.center().y), vec2(halo_w, rect.height()));
        if halo.intersect(rect).width() > 2.0 {
            let halo_grad = Gradient::new(
                90.0,
                &[(0.0, Color32::TRANSPARENT), (0.5, fade(a0, 0.18)), (1.0, Color32::TRANSPARENT)],
            );
            let clip = painter.clip_rect().intersect(rect);
            theme::gradient_rect(&painter.with_clip_rect(clip), halo, radius, &halo_grad);
        }

        // 4. Subtle top & bottom luminous hairline
        let pulse = 0.72 + 0.28 * ((fx.time as f32) * 2.1).sin();
        let top_line = Rect::from_min_size(pos2(rect.left() + 6.0, rect.top()), vec2((rect.width() - 12.0).max(0.0), 1.0));
        let bot_line = Rect::from_min_size(pos2(rect.left() + 6.0, rect.bottom() - 1.0), vec2((rect.width() - 12.0).max(0.0), 1.0));
        let edge_grad = Gradient::new(
            90.0,
            &[(0.0, fade(a0, 0.34 * pulse)), (0.55, fade(a1, 0.20 * pulse)), (1.0, Color32::TRANSPARENT)],
        );
        theme::gradient_rect(painter, top_line, 0.0, &edge_grad);
        theme::gradient_rect(painter, bot_line, 0.0, &edge_grad);
    } else {
        // Fast mode: crisp static tinted band + hairline border, zero animation cost.
        painter.rect(rect, radius, fade(a0, 0.11), Stroke::new(1.0, fade(a1, 0.22)), StrokeKind::Inside);
    }

    // Left accent rail marks the selected row in both effects modes.
    let rail = Rect::from_min_size(pos2(rect.left() + 1.0, rect.top() + 3.0), vec2(2.5, (rect.height() - 6.0).max(4.0)));
    let rail_grad = Gradient::new(180.0, &[(0.0, a0), (1.0, a1)]);
    theme::gradient_rect(painter, rail, 1.25, &rail_grad);
}

/// Subtle static tint for previously active rows.
pub fn paint_inactive_line(painter: &egui::Painter, rect: Rect, agent: [Color32; 3]) {
    let a0 = agent[0];
    let a1 = agent[1];
    painter.rect(rect, 6.0, fade(a0, 0.10), Stroke::new(1.0, fade(a1, 0.19)), StrokeKind::Inside);
    let rail = Rect::from_min_size(pos2(rect.left() + 1.0, rect.top() + 3.0), vec2(2.0, (rect.height() - 6.0).max(4.0)));
    painter.rect_filled(rail, 1.0, fade(a0, 0.55));
}
