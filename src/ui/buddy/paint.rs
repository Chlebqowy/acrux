use super::*;
use egui::{Pos2, Shape, Stroke};

pub(crate) fn draw(ui: &mut egui::Ui, a: &mut Acrux, area: Rect, top: f32) {
    let Some(b) = a.prefs.buddy.as_ref().filter(|b| b.visible) else { return };
    if !matches!(a.overlay, crate::ui::Overlay::None)
        || top - area.top() < 80.
        || area.width() < 90.
    {
        return;
    }
    let t = &a.tokens;
    let fx = Fx::of(ui.ctx());
    let time = if fx.full() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        fx.time as f32
    } else {
        0.
    };
    let phase = time * (1. + b.scores[0] as f32 * 0.018);
    let center = egui::pos2(area.right() - 42., top - 42.);
    let c = center + vec2(0., phase.sin() * 3.);
    let p =
        ui.painter().with_clip_rect(Rect::from_min_max(area.min, egui::pos2(area.right(), top)));
    for i in 0..10 {
        p.circle_filled(c, 19. + i as f32 * 1.6, t.accent.gamma_multiply(0.035));
    }
    for i in 0..5 {
        let theta = phase * 0.4 + i as f32 * 2.51;
        let q = c + vec2(theta.cos() * 27., theta.sin() * 24.);
        let r = 1.8 + theta.sin();
        p.line_segment([q - vec2(r, 0.), q + vec2(r, 0.)], Stroke::new(1., t.accent));
        p.line_segment([q - vec2(0., r), q + vec2(0., r)], Stroke::new(1., t.accent));
    }
    // A triangle fan preserves the concave valleys between the five points.
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c - vec2(0., 5.), t.text);
    for i in 0..=80u32 {
        let angle = i as f32 * std::f32::consts::TAU / 80.;
        let r = 17. + 4.8 * (angle * 5.).cos();
        mesh.colored_vertex(c + vec2(angle.sin(), -angle.cos()) * r, t.accent);
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(mesh));
    let look =
        ui.ctx().pointer_hover_pos().map_or(egui::Vec2::ZERO, |q| (q - c).normalized() * 1.7);
    let blink = (time % 4.3 - 3.9).abs() < 0.09;
    for side in [-1., 1.] {
        let eye: Pos2 = c + look + vec2(side * 5., 1.);
        p.add(Shape::ellipse_filled(eye, vec2(1.7, if blink { 0.6 } else { 3. }), t.bg));
        if !blink {
            p.circle_filled(eye - vec2(0.4, 1.), 0.65, t.text);
        }
    }
}
