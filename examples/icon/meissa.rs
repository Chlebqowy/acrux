//! Meissa's mark (see `../icon.rs --meissa`): Acrux's sun made lighter and dimmer. A small
//! blue-white star with thin diffraction spikes, inside a faint ring (λ Orionis, Meissa, sits in
//! a ring of dust), and one small companion on the ring where Acrux has its planet.

use acrux::ui::paint::{Gradient, fade, gradient_circle};
use acrux::ui::style::Tokens;
use egui::{Color32, Painter, Pos2, Stroke, vec2};

pub fn paint_mark(painter: &Painter, center: Pos2, size: f32, t: &Tokens) {
    let u = size / 32.0;
    let white = Color32::from_rgb(0xf2, 0xf6, 0xff);
    let blend = |a: Color32, b: Color32, k: f32| a.lerp_to_gamma(b, k);

    // The ring: a soft wide band with a thin brighter line in it.
    for (w, a) in [(3.4, 0.10), (2.0, 0.16)] {
        painter.circle_stroke(center, 12.0 * u, Stroke::new(w * u, fade(t.ramp[2], a)));
    }
    painter.circle_stroke(center, 12.0 * u, Stroke::new(0.45 * u, fade(t.ramp[1], 0.55)));

    // Glow, then the star itself.
    gradient_circle(painter, center, 8.0 * u, &Gradient::even(135.0, &[fade(t.ramp[0], 0.20), fade(t.ramp[3], 0.0)]));
    // Thin spikes that fade out (long vertical, short horizontal), clear of the core.
    let spike = blend(t.ramp[0], white, 0.7);
    for (dir, len) in [(vec2(0.0, -1.0), 6.5), (vec2(0.0, 1.0), 6.5), (vec2(-1.0, 0.0), 4.2), (vec2(1.0, 0.0), 4.2)] {
        let steps = 8;
        for i in 0..steps {
            let k0 = i as f32 / steps as f32;
            let k1 = (i + 1) as f32 / steps as f32;
            let r0 = 3.6 + len * k0;
            let r1 = 3.6 + len * k1;
            let w = 0.75 * (1.0 - k0 * 0.8);
            painter.line_segment([center + dir * r0 * u, center + dir * r1 * u], Stroke::new(w * u, fade(spike, 0.8 * (1.0 - k0))));
        }
    }
    let core = blend(t.ramp[0], white, 0.55);
    gradient_circle(painter, center, 3.3 * u, &Gradient::even(135.0, &[core, blend(t.ramp[2], white, 0.3)]));

    // The companion, on the ring.
    painter.circle_filled(center + vec2(8.49, -8.49) * u, 1.25 * u, fade(t.text, 0.85));
}
