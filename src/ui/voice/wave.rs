//! The voice on screen: sheets of glowing silk threads in the agent's colours, woven through a
//! bright core. What you say runs outwards from the core, swells the sheets as it passes and, on
//! louder syllables, throws sparks. App-independent; Acrux keeps the same file
//! (`src/ui/voice/wave.rs`): change both.

use super::mix;
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, pos2};
use std::collections::VecDeque;

/// Seconds the voice takes from the middle to an edge.
const TRAVEL: f32 = 0.42;
/// Seconds a spark lives.
const SPARK: f32 = 1.3;
/// Seconds between the moments that may throw sparks.
const SPARK_STEP: f64 = 0.04;
/// Threads in each colour's sheet of silk.
const THREADS: usize = 7;

/// Drawn this much behind the microphone, so there is always a next level to glide to.
const LAG: f64 = 0.04;
/// The voice counts as speech above this.
const SPEECH: f32 = 0.3;

/// The loudness of the last moments, measured against the room and the speaker.
#[derive(Debug, Clone, Default)]
pub struct Wave {
    /// (time, level), oldest first.
    levels: VecDeque<(f64, f32)>,
    /// The room's own noise and the loudest voice lately, as the microphone reports them.
    room: Option<(f32, f32)>,
    /// When someone last spoke.
    spoke: Option<f64>,
}

impl Wave {
    pub fn push(&mut self, time: f64, level: f32) {
        let level = level.clamp(0.0, 1.0);
        let (before, last) = self.levels.back().copied().unwrap_or((time - 0.05, 0.0));
        let passed = (time - before).clamp(0.0, 0.5) as f32;
        let ease = |seconds: f32| 1.0 - (-passed / seconds).exp();
        // Quiet and loud microphones and voices all fill the same height.
        let (mut floor, mut peak) = self.room.unwrap_or((level, level));
        floor += (level - floor) * ease(if level < floor { 0.08 } else { 6.0 });
        peak += (level - peak) * ease(if level > peak { 0.03 } else { 5.0 });
        self.room = Some((floor, peak));
        let level = ((level - floor - 0.03) / (peak - floor - 0.03).max(0.2)).clamp(0.0, 1.0).powf(0.8);
        if level > SPEECH {
            self.spoke = Some(time);
        }
        // Rises at once and falls within a syllable.
        self.levels.push_back((time, if level > last { level } else { last + (level - last) * ease(0.07) }));
        while self.levels.front().is_some_and(|&(t, _)| time - t > f64::from(SPARK) + 0.2) {
            self.levels.pop_front();
        }
    }

    /// Seconds since someone last spoke, once someone has.
    pub fn quiet(&self, time: f64) -> Option<f64> {
        self.spoke.map(|at| time - at)
    }

    /// The level at `time`, 0 when nothing was heard for a moment.
    pub fn at(&self, time: f64) -> f32 {
        let next = self.levels.partition_point(|&(t, _)| t <= time);
        let Some(&(t0, l0)) = next.checked_sub(1).and_then(|i| self.levels.get(i)) else { return 0.0 };
        match self.levels.get(next) {
            Some(&(t1, l1)) if t1 > t0 => l0 + (l1 - l0) * ((time - t0) / (t1 - t0)) as f32,
            _ => l0 * (1.0 - ((time - t0) as f32 / 0.3).clamp(0.0, 1.0)),
        }
    }

    /// A calm made-up voice, while a reply is read aloud (engines don't report loudness).
    pub fn speaking(time: f64) -> Self {
        let level = |t: f64| (0.45 + 0.3 * (t * 7.3).sin() + 0.2 * (t * 12.7 + 1.0).sin()).clamp(0.05, 1.0) as f32;
        let steps = 24;
        let levels = (0..=steps).rev().map(|i| time - f64::from(TRAVEL) * f64::from(i) / f64::from(steps)).map(|t| (t, level(t)));
        Self { levels: levels.collect(), ..Self::default() }
    }
}

pub struct Look {
    pub colours: [Color32; 3],
    /// Light themes: plain blending instead of glow.
    pub light: bool,
    /// Overall opacity.
    pub strength: f32,
    /// The clock of the slow drift; keep it fixed for reduced motion (the voice still shows).
    pub drift: f64,
}

/// A steady number from 0 to 1 for `seed`.
fn random(seed: u64) -> f32 {
    let mut z = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

/// `colour` at `amount`: on dark themes mostly added to what is behind it.
fn light(colour: Color32, amount: f32, look: &Look) -> Color32 {
    let c = colour.gamma_multiply((amount * look.strength).clamp(0.0, 1.0));
    if look.light { c } else { Color32::from_rgba_premultiplied(c.r(), c.g(), c.b(), c.a() / 4) }
}

/// A soft ellipse, brightest in the middle.
fn glow(mesh: &mut Mesh, centre: Pos2, radius: egui::Vec2, colour: Color32) {
    const SIDES: u32 = 28;
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(centre, colour);
    for (ring, shade) in [(0.45, colour.gamma_multiply(0.38)), (1.0, Color32::TRANSPARENT)] {
        for i in 0..SIDES {
            let (sin, cos) = (i as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
            mesh.colored_vertex(centre + egui::vec2(cos * radius.x, sin * radius.y) * ring, shade);
        }
    }
    for i in 0..SIDES {
        let (a, b) = (base + 1 + i, base + 1 + (i + 1) % SIDES);
        mesh.add_triangle(base, a, b);
        mesh.add_triangle(a, a + SIDES, b);
        mesh.add_triangle(b, a + SIDES, b + SIDES);
    }
}

/// Paints the voice over `rect`, spreading from `centre`.
pub fn paint(painter: &Painter, rect: Rect, centre: Pos2, wave: &Wave, time: f64, look: &Look) {
    if !rect.is_positive() || look.strength <= 0.0 {
        return;
    }
    let mut mesh = Mesh::default();
    let time = time - LAG;
    let now = wave.at(time);
    let room = (centre.y - rect.top()).min(rect.bottom() - centre.y).max(1.0);
    let reach = |side: f32| if side < 0.0 { centre.x - rect.left() } else { rect.right() - centre.x }.max(1.0);
    let phase = |speed: f32| (look.drift * f64::from(speed)).rem_euclid(std::f64::consts::TAU) as f32;

    // The air around the core lights up with the voice.
    let wide = rect.width() * (0.16 + 0.24 * now);
    glow(&mut mesh, centre, egui::vec2(wide, room * (0.7 + 0.3 * now)), light(look.colours[1], 0.10 + 0.34 * now, look));

    // The sheets: every thread of one is the same curve at another height, so they meet in knots
    // that wander and open into folds between them.
    let steps = (rect.width() / 6.0).ceil().clamp(16.0, 140.0) as usize;
    let columns: Vec<(f32, f32, f32, f32)> = (0..=steps)
        .map(|step| {
            let x = rect.left() + rect.width() * step as f32 / steps as f32;
            let side = (x - centre.x) / reach(x - centre.x);
            let far = side.abs().min(1.0);
            // All of it answers at once; the detail then runs outwards.
            let level = wave.at(time - f64::from(far * TRAVEL)).max(0.55 * now);
            (x, side, level, (1.0 - far * far).max(0.0).powf(1.1))
        })
        .collect();
    for (sheet, colour) in look.colours.into_iter().enumerate() {
        let k = sheet as f32;
        let other = look.colours[(sheet + 1) % 3];
        let (run, turn) = (phase(3.4 - 0.7 * k), phase(0.7 + 0.23 * k));
        for thread in 0..THREADS {
            let height = 1.0 - 2.0 * thread as f32 / (THREADS - 1) as f32;
            let edge = height.abs();
            let mut previous: Option<u32> = None;
            for &(x, side, level, envelope) in &columns {
                let away = (x - centre.x).hypot(18.0);
                let fold = (away / (30.0 + 11.0 * k) - run + k * 2.1).sin();
                let twist = ((x - centre.x) / (64.0 + 17.0 * k) + turn + k * 1.9 + height * 0.55).cos();
                let amp = room * envelope * (0.07 + 0.90 * level);
                let y = centre.y + amp * (0.52 * fold + 0.48 * height * twist);
                // Threads catch the light where the sheet turns towards you.
                let shine = 0.35 + 0.65 * (1.0 - twist.abs());
                let amount = envelope * (0.20 + 0.72 * level) * shine * (1.0 - 0.45 * edge);
                let c = light(mix(colour, other, 0.5 + 0.5 * side), amount, look);
                let half = 0.9 + 0.7 * level;
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos2(x, y - half), Color32::TRANSPARENT);
                mesh.colored_vertex(pos2(x, y), c);
                mesh.colored_vertex(pos2(x, y + half), Color32::TRANSPARENT);
                if let Some(p) = previous {
                    for row in 0..2 {
                        mesh.add_triangle(p + row, p + row + 1, base + row);
                        mesh.add_triangle(p + row + 1, base + row + 1, base + row);
                    }
                }
                previous = Some(base);
            }
        }
    }

    // Sparks, each from the moment it was said.
    let last = (time / SPARK_STEP) as i64;
    for moment in last - (f64::from(SPARK) / SPARK_STEP) as i64..=last {
        let born = moment as f64 * SPARK_STEP;
        let level = wave.at(born);
        let age = (time - born) as f32 / SPARK;
        if level < 0.28 || !(0.0..1.0).contains(&age) {
            continue;
        }
        for one in 0..2u64 {
            let r = |n: u64| random((moment as u64).wrapping_mul(16).wrapping_add(one * 8 + n));
            if r(0) > level {
                continue;
            }
            let side = if one == 0 { -1.0 } else { 1.0 };
            let far = (1.0 - (1.0 - age).powf(1.8)) * (0.25 + 0.70 * r(1));
            let up = (2.0 * r(2) - 1.0) * (0.15 + 0.80 * age) * (0.4 + 0.6 * level);
            let at = pos2(centre.x + side * far * reach(side), centre.y + up * room * 0.95);
            let bright = level * (1.0 - age).powf(1.4) * (age * 9.0).min(1.0);
            let tint = mix(look.colours[(r(3) * 2.99) as usize], Color32::WHITE, if look.light { 0.0 } else { 0.45 });
            let size = 1.6 + 2.6 * r(4) * level;
            glow(&mut mesh, at, egui::Vec2::splat(size), light(tint, bright, look));
        }
    }

    // The core: a small hot point that flares sideways.
    let hot = if look.light { look.colours[0] } else { mix(look.colours[1], Color32::WHITE, 0.72) };
    glow(&mut mesh, centre, egui::vec2(14.0 + 70.0 * now, 2.0 + 2.5 * now), light(hot, 0.35 + 0.5 * now, look));
    glow(&mut mesh, centre, egui::Vec2::splat(5.0 + 11.0 * now), light(hot, 0.55 + 0.45 * now, look));
    painter.with_clip_rect(rect.intersect(painter.clip_rect())).add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_rise_at_once_fall_softly_and_fade_out() {
        let mut w = Wave::default();
        assert_eq!(w.at(1.0), 0.0);
        w.push(1.0, 0.2);
        assert_eq!((w.at(1.0), w.quiet(1.0)), (0.0, None), "the room itself is silence");
        w.push(1.05, 0.9);
        assert!(w.at(1.05) > 0.9 && (0.4..0.6).contains(&w.at(1.025)));
        w.push(1.1, 0.2);
        assert!((0.2..0.8).contains(&w.at(1.1)), "falls softly");
        assert!((w.quiet(1.55).unwrap() - 0.45).abs() < 0.06);
        assert_eq!(w.at(2.5), 0.0, "silence");
        w.push(9.0, 0.5);
        assert_eq!(w.levels.len(), 1, "old levels go");
        // A quiet microphone moves the wave as much as a loud one, and steady noise doesn't.
        let mut quiet = Wave::default();
        for i in 0..200 {
            quiet.push(f64::from(i) * 0.05, if i % 8 < 4 { 0.32 } else { 0.1 });
        }
        assert!(quiet.at(193.0 * 0.05 + 0.1) > 0.7);
        let mut fan = Wave::default();
        for i in 0..200 {
            fan.push(f64::from(i) * 0.05, if i % 2 == 0 { 0.52 } else { 0.5 });
        }
        assert!(fan.at(9.95) < 0.1 && fan.quiet(9.95).is_none());
        assert!(Wave::speaking(5.0).at(4.7) > 0.0);
        assert!((0..100).map(random).all(|r| (0.0..1.0).contains(&r)));
    }
}
