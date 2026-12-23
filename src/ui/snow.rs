//! Optional Christmas snowfall overlay and its seasonal prompt state machine.
//! Copied 1:1 between Naron (`android-egui/src/snow.rs`) and Acrux (`src/ui/snow.rs`).
//!
//! Decorations season runs 1 December through 6 January (Epiphany / Twelfth Night, when
//! Christmas decorations traditionally come down). On first open during the season the app
//! offers snow; once the season ends, snow left on brings one offer to turn it off.

use egui::{Color32, Painter, Pos2, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnowPrompt {
    Enable,
    Disable,
}

/// Whether `(year, month, day)` falls in the Christmas-decorations season (1 Dec – 6 Jan).
pub fn in_season((_, month, day): (i64, u32, u32)) -> bool {
    month == 12 || (month == 1 && day <= 6)
}

/// Which seasonal prompt is due, if any. Manual toggles in Settings mark both offered flags
/// so they never trigger a popup afterwards.
pub fn due_prompt(
    season: bool,
    snow: bool,
    season_offered: bool,
    offseason_offered: bool,
) -> Option<SnowPrompt> {
    if season {
        (!season_offered).then_some(SnowPrompt::Enable)
    } else if snow && !offseason_offered {
        Some(SnowPrompt::Disable)
    } else {
        None
    }
}

/// Local-free UTC calendar date from `SystemTime` (civil-from-days, Howard Hinnant's algorithm).
pub fn today_ymd() -> (i64, u32, u32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    civil_from_days(secs.div_euclid(86_400))
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn hash(i: usize, salt: usize) -> f32 {
    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((salt as u64) << 32);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    ((x >> 40) as f32) / (1u32 << 24) as f32
}

/// Draws soft snowflakes across `rect` using an overlay painter; `motion` freezes the fall.
pub fn paint(painter: &Painter, rect: Rect, t: f32, motion: bool) {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let p = painter.with_clip_rect(rect);
    let (w, h) = (rect.width(), rect.height());
    let clock = if motion { t.max(0.0) } else { 18.0 };
    let count = ((w * h / 14_000.0) as usize).clamp(45, 130);
    for i in 0..count {
        let r = 1.1 + 2.0 * hash(i, 1);
        let speed = 16.0 + 26.0 * hash(i, 2);
        let y = (hash(i, 3) * (h + 16.0) + clock * speed).rem_euclid(h + 16.0) - 8.0;
        let phase = hash(i, 7) * std::f32::consts::TAU;
        let sway = (clock * (0.5 + 0.7 * hash(i, 4)) + phase).sin() * (10.0 + 16.0 * hash(i, 5));
        let x = rect.left() + (hash(i, 8) * w + sway + clock * 6.0).rem_euclid(w);
        let alpha: f32 = 0.32 + 0.46 * hash(i, 6);
        let a = (alpha * 255.0).round() as u8;
        let pos = Pos2::new(x, rect.top() + y);
        p.circle_filled(pos, r * 2.3, Color32::from_rgba_unmultiplied(235, 245, 255, (a as f32 * 0.16) as u8));
        p.circle_filled(pos, r, Color32::from_rgba_unmultiplied(248, 252, 255, a));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_and_season_boundaries() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_358), (2023, 1, 1));
        assert!(in_season((2026, 12, 1)));
        assert!(in_season((2026, 12, 31)));
        assert!(in_season((2027, 1, 6)));
        assert!(!in_season((2027, 1, 7)));
        assert!(!in_season((2026, 11, 30)));
    }

    #[test]
    fn seasonal_prompt_sequence() {
        assert_eq!(due_prompt(true, false, false, false), Some(SnowPrompt::Enable));
        assert_eq!(due_prompt(true, true, true, false), None);
        assert_eq!(due_prompt(false, true, true, false), Some(SnowPrompt::Disable));
        assert_eq!(due_prompt(false, false, true, false), None);
        assert_eq!(due_prompt(false, true, true, true), None);
    }
}
