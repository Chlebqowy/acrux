//! Decorative only. No hit target or agent requests.
use super::{Fx, Pet};
use crate::ui::style::Tokens;
use egui::{Pos2, Rect, Shape, Stroke, Ui, vec2};

const SCALE: f32 = 2.;
pub(super) const SIZE: f32 = 80. * SCALE;

pub(crate) fn draw(ui: &Ui, pet: &Pet, t: &Tokens, area: Rect) {
    if area.width() < SIZE || area.height() < SIZE || !ui.is_rect_visible(area) {
        return;
    }
    let fx = Fx::of(ui.ctx());
    let time = fx.deco() as f32;
    let [energy, curiosity, confidence, playfulness, ..] =
        pet.scores.map(|n| n.min(100) as f32 / 100.);
    let phase = time * (1. + energy * 1.8);
    let center = area.center();
    let offset = |x, y| vec2(x, y) * SCALE;
    let c =
        center + offset((phase * 0.55).sin() * playfulness * 3., phase.sin() * (2. + energy * 2.));
    let p = ui.painter_at(area);
    if ui.input(|i| i.focused && i.viewport().minimized != Some(true)) {
        fx.animate(ui.ctx());
    }
    for i in 0..10 {
        p.circle_filled(c, (19. + i as f32 * 1.6) * SCALE, t.accent.gamma_multiply(0.035));
    }
    for i in 0..5 {
        let theta = phase * 0.4 + i as f32 * 2.51;
        let q = c + offset(theta.cos() * 27., theta.sin() * 24.);
        let r = 1.8 + theta.sin();
        p.line_segment([q - offset(r, 0.), q + offset(r, 0.)], Stroke::new(SCALE, t.accent));
        p.line_segment([q - offset(0., r), q + offset(0., r)], Stroke::new(SCALE, t.accent));
    }
    // A triangle fan preserves the concave valleys between the five points.
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c - offset(0., 5.), t.text);
    for i in 0..=80u32 {
        let tilt = 0.15 * playfulness * (phase * 0.7).sin();
        let angle = i as f32 * std::f32::consts::TAU / 80.;
        let r = 18. + 5.5 * (angle * 5.).cos();
        mesh.colored_vertex(c + offset((angle + tilt).sin(), -(angle + tilt).cos()) * r, t.accent);
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(mesh));

    // Brief glances and a soft blink instead of tracking the pointer.
    let look = offset((time * (0.6 + curiosity)).sin().powi(5) * 2., (phase * 0.5).sin() * 0.7);
    let interval = 5.5 - 1.6 * energy;
    let openness = ((time % interval - interval + 0.3).abs() * 9.).min(1.);
    let h = 0.55 + openness * (2.2 + confidence);
    for side in [-1., 1.] {
        let eye: Pos2 = c + look + offset(side * 5.7, 1.);
        p.add(Shape::ellipse_filled(eye, offset(2., h), t.bg));
        if h > 2. {
            p.circle_filled(eye - offset(0.55, 1.), 0.78 * SCALE, t.text);
        }
        p.add(Shape::ellipse_filled(
            c + offset(side * 9., 4.),
            offset(2., 1.),
            t.text.gamma_multiply(0.45),
        ));
    }
    let mouth = c + look * 0.5 + offset(0., 4.);
    p.add(Shape::line(
        vec![mouth - offset(1.7, 0.), mouth + offset(0., 1.1), mouth + offset(1.7, 0.)],
        Stroke::new(1.2 * SCALE, t.bg),
    ));
}

/// Yield the corner to transcript content without changing scroll position or wrapping.
pub(crate) fn in_chat(ui: &Ui, pet: &Pet, t: &Tokens, area: Rect) {
    let slot = Rect::from_center_size(
        area.right_bottom() - egui::Vec2::splat(SIZE / 2.),
        egui::Vec2::splat(SIZE),
    );
    let footprint = slot.shrink(10. * SCALE);
    if !area.contains_rect(slot)
        || crate::ui::mode::guide_cards(ui.ctx()).iter().any(|g| g.intersects(footprint))
    {
        return;
    }
    let occupied = ui.ctx().graphics(|g| {
        g.get(ui.layer_id()).is_some_and(|list| {
            list.all_entries().any(|entry| {
                if !matches!(entry.shape, Shape::Text(_) | Shape::Rect(_))
                    || !entry.clip_rect.intersects(footprint)
                {
                    return false;
                }
                let bounds = entry.shape.visual_bounding_rect();
                // The chat's background spans the entire stage.
                !bounds.contains_rect(area.shrink(2.))
                    && bounds.intersect(entry.clip_rect).intersects(footprint)
            })
        })
    });
    if !occupied {
        draw(ui, pet, t, slot);
    }
}
