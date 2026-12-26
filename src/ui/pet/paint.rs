//! The star spirit's vector drawing, shared by the chat and its profile.
use super::live::{Antic, Mood, Pose};
use super::{Fx, Pet};
use crate::ui::style::Tokens;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2, vec2};
use std::f32::consts::{PI, TAU};

const SCALE: f32 = 2.;
pub(super) const SIZE: f32 = 80. * SCALE;
/// Side of the square that can be clicked and dragged: the body without its glow.
pub(super) const BODY: f32 = 46. * SCALE;

pub(super) fn draw(ui: &Ui, pet: &Pet, t: &Tokens, area: Rect, pose: &Pose) {
    if area.width() < SIZE || area.height() < SIZE || !ui.is_rect_visible(area) {
        return;
    }
    let fx = Fx::of(ui.ctx());
    let time = fx.deco() as f32;
    let [energy, curiosity, confidence, playfulness, ..] =
        pet.scores.map(|n| n.min(100) as f32 / 100.);
    let Pose { mood, phase, orbit, progress, .. } = *pose;
    let offset = |x: f32, y: f32| vec2(x, y) * SCALE;
    let p = ui.painter_at(area);
    if ui.input(|i| i.focused && i.viewport().minimized != Some(true)) {
        fx.animate(ui.ctx());
    }

    // The body's motion: up, tilt, and squash around its centre.
    let mut lift = 0.;
    let mut tilt = 0.15 * playfulness * (phase * 0.7).sin() + pose.swing;
    let mut squash = vec2(1., 1.);
    if fx.full() {
        let fade = 1. - progress;
        match mood {
            Mood::Happy => {
                lift += (progress * PI * 4.).sin().abs() * 8. * fade;
                tilt += smooth((progress * 2.).min(1.)) * TAU;
            }
            Mood::Petted => {
                let wiggle = (progress * PI * 8.).sin() * fade;
                tilt += wiggle * 0.2;
                squash = vec2(1. + 0.06 * wiggle.abs(), 1. - 0.08 * wiggle.abs());
            }
            Mood::Waiting => lift += (phase * 1.6).sin().max(0.) * 4.,
            Mood::Working => tilt += 0.12,
            Mood::Asleep => {
                let breath = (phase * 1.5).sin() * 0.03;
                squash = vec2(1. - breath, 1. + breath);
            }
            _ => {}
        }
        match pose.antic {
            Some((Antic::Spin, x)) => tilt += smooth(x) * TAU,
            Some((Antic::Hop, x)) => lift += (x * PI * 2.).sin().abs() * 7.,
            Some((Antic::Stretch, x)) => {
                let s = (x * PI).sin() * 0.14;
                squash = vec2(1. - s, 1. + s);
            }
            Some((Antic::Sneeze, x)) => {
                let s = if x < 0.4 { x / 0.4 * 0.1 } else { -0.12 * (1. - x) };
                squash = vec2(1. - s, 1. + s);
            }
            None => {}
        }
    }
    let calm = 1. - 0.7 * pose.droop;
    let c = area.center()
        + offset(
            (phase * 0.55).sin() * playfulness * 3. * calm,
            phase.sin() * (2. + energy * 2.) * calm + 6. * pose.droop - lift,
        );
    let (sin, cos) = tilt.sin_cos();
    let at = |x: f32, y: f32| {
        let q = vec2(x * squash.x, y * squash.y);
        c + offset(q.x * cos - q.y * sin, q.x * sin + q.y * cos)
    };

    // A lit body with a dark face in every theme: light themes have dark text and accents.
    let (light, ink) =
        if luminance(t.text) > luminance(t.bg) { (t.text, t.bg) } else { (t.bg, t.text) };
    let day = light == t.bg;
    let rim = if day { vivid(t.accent) } else { t.accent };

    let glow = 0.035 * (1. + 0.35 * pose.spirits - 0.4 * pose.droop);
    for i in 0..10 {
        p.circle_filled(c, (19. + i as f32 * 1.6) * SCALE, rim.gamma_multiply(glow));
    }
    for i in 0..5 {
        let theta = orbit * 0.4 + i as f32 * 2.51;
        spark(&p, c + offset(theta.cos() * 27., theta.sin() * 24.), 1.8 + theta.sin(), rim);
    }
    // A triangle fan preserves the concave valleys between the five points.
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(at(0., -5.), light);
    for i in 0..=80u32 {
        let angle = i as f32 * TAU / 80.;
        let r = 18. + 5.5 * (angle * 5.).cos();
        mesh.colored_vertex(at(angle.sin() * r, -angle.cos() * r), rim);
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(mesh));
    if day {
        // A bright body needs an edge on a bright sky.
        let edge = (0..80).map(|i| {
            let angle = i as f32 * TAU / 80.;
            let r = 18. + 5.5 * (angle * 5.).cos();
            at(angle.sin() * r, -angle.cos() * r)
        });
        p.add(Shape::closed_line(edge.collect(), Stroke::new(0.6 * SCALE, t.accent)));
    }

    // Glances around unless something has its attention.
    let look = pose.look.map_or_else(
        || vec2((time * (0.6 + curiosity)).sin().powi(5) * 2., (phase * 0.5).sin() * 0.7),
        |to| vec2(to.x * 2.2, to.y * 1.6),
    );
    let look = if mood == Mood::Asleep { Vec2::ZERO } else { look };
    let interval = 5.5 - 1.6 * energy;
    let blink = ((time % interval - interval + 0.3).abs() * 9.).min(1.);
    let sneezing = matches!(pose.antic, Some((Antic::Sneeze, x)) if x > 0.2 && x < 0.7);
    let wide = if matches!(mood, Mood::Waiting | Mood::Held) { 0.8 } else { 0. };
    let h = 0.55 + blink * (2.2 + confidence + wide) * (1. - 0.45 * pose.droop);
    let line = Stroke::new(1.2 * SCALE, ink);
    for side in [-1., 1.] {
        let (x, y) = (look.x + side * 5.7, look.y + 1.);
        match mood {
            // Closed in delight, or in sleep.
            Mood::Happy | Mood::Petted => curve(&p, &at, (x, y), 2.2, -1.8, line),
            Mood::Asleep => curve(&p, &at, (x, y), 2.2, 1.1, line),
            _ if sneezing => curve(&p, &at, (x, y), 2.2, -0.6, line),
            _ => {
                let eye = at(x, y);
                p.add(Shape::ellipse_filled(eye, offset(2., h), ink));
                if h > 2. {
                    p.circle_filled(eye - offset(0.55, 1.), 0.78 * SCALE, light);
                }
            }
        }
        let blush = if mood == Mood::Petted { 0.8 } else { 0.45 };
        p.add(Shape::ellipse_filled(
            at(side * 9., 4.),
            offset(2., 1.),
            light.gamma_multiply(blush),
        ));
    }
    let (mx, my) = (look.x * 0.5, look.y * 0.5 + 4.);
    match mood {
        Mood::Held => {
            p.circle_filled(at(mx, my + 1.), 1.3 * SCALE, ink);
        }
        Mood::Sad => curve(&p, &at, (mx, my + 1.2), 1.7, -1.1, line),
        Mood::Happy | Mood::Petted => curve(&p, &at, (mx, my), 2.2, 1.8, line),
        _ => curve(&p, &at, (mx, my), 1.7, 1.1 + 0.7 * pose.spirits, line),
    }

    match mood {
        Mood::Petted => {
            for i in 0..3 {
                let x = if fx.full() { (progress * 2. + i as f32 / 3.).fract() } else { 0.5 };
                let q = c + offset((i as f32 - 1.) * 13. + (x * 6.).sin() * 2., -18. - x * 14.);
                heart(&p, q, 2.6 * SCALE, rim.gamma_multiply((x * PI).sin()));
            }
        }
        Mood::Asleep => {
            for i in 0..2 {
                let x = if fx.full() { (time * 0.3 + i as f32 / 2.).fract() } else { 0.4 };
                p.text(
                    c + offset(13. + x * 8., -14. - x * 14.),
                    Align2::CENTER_CENTER,
                    "z",
                    FontId::proportional((5. + x * 3.) * SCALE),
                    rim.gamma_multiply((x * PI).sin()),
                );
            }
        }
        _ => {}
    }
    if let Some((Antic::Sneeze, x)) = pose.antic
        && x > 0.4
    {
        let x = (x - 0.4) / 0.6;
        for i in 0..6 {
            let (dy, dx) = (0.5 + (i as f32 - 2.5) * 0.28).sin_cos();
            let q = c + look * SCALE + offset(dx, dy) * (10. + x * 24.);
            spark(&p, q, 1.6, rim.gamma_multiply(1. - x));
        }
    }
}

/// The same hue at full brightness: light themes darken their accent for text.
fn vivid(c: Color32) -> Color32 {
    let mut hsva = egui::ecolor::Hsva::from(c);
    hsva.v = 1.;
    hsva.s = hsva.s.min(0.8);
    hsva.into()
}

fn luminance(c: Color32) -> f32 {
    0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())
}

fn smooth(x: f32) -> f32 {
    x * x * (3. - 2. * x)
}

fn spark(p: &Painter, at: Pos2, r: f32, color: Color32) {
    let (r, stroke) = (r * SCALE, Stroke::new(SCALE, color));
    p.line_segment([at - vec2(r, 0.), at + vec2(r, 0.)], stroke);
    p.line_segment([at - vec2(0., r), at + vec2(0., r)], stroke);
}

/// A shallow arc through the body's own coordinates; positive `bend` hangs down (a smile).
fn curve(
    p: &Painter,
    at: &impl Fn(f32, f32) -> Pos2,
    (x, y): (f32, f32),
    half: f32,
    bend: f32,
    stroke: Stroke,
) {
    let points = (0..=8).map(|i| {
        let u = i as f32 / 4. - 1.;
        at(x + u * half, y + bend * (1. - u * u))
    });
    p.add(Shape::line(points.collect(), stroke));
}

fn heart(p: &Painter, c: Pos2, r: f32, color: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, color);
    for i in 0..=32u32 {
        let (sin, cos) = (i as f32 * TAU / 32.).sin_cos();
        let y = 13. * cos
            - 5. * (2. * cos * cos - 1.)
            - 2. * (4. * cos.powi(3) - 3. * cos)
            - (8. * cos.powi(4) - 8. * cos * cos + 1.);
        mesh.colored_vertex(c + vec2(16. * sin.powi(3), -y) * (r / 16.), color);
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}
