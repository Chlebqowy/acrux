//! The time-range bar every screen uses: presets, a custom from/to range, UTC or local time,
//! and buttons that step the range back or forward by its own length.

use egui::{RichText, Ui};
use egui_extras::DatePickerButton;
use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::util::fmt_ts;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    All,
    Last24h,
    Last7d,
    Last14d,
    Last30d,
    Last90d,
    Custom,
}

impl Preset {
    const LIST: [Preset; 7] = [
        Preset::All,
        Preset::Last24h,
        Preset::Last7d,
        Preset::Last14d,
        Preset::Last30d,
        Preset::Last90d,
        Preset::Custom,
    ];

    fn label(self) -> &'static str {
        match self {
            Preset::All => "All data",
            Preset::Last24h => "Last 24 hours",
            Preset::Last7d => "Last 7 days",
            Preset::Last14d => "Last 14 days",
            Preset::Last30d => "Last 30 days",
            Preset::Last90d => "Last 90 days",
            Preset::Custom => "Custom range",
        }
    }

    fn secs(self) -> i64 {
        let day = 86_400;
        match self {
            Preset::Last24h => day,
            Preset::Last7d => 7 * day,
            Preset::Last14d => 14 * day,
            Preset::Last30d => 30 * day,
            Preset::Last90d => 90 * day,
            _ => 0,
        }
    }
}

/// Wall-clock minute in the filter's time zone.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Civil {
    date: Date,
    hour: i8,
    minute: i8,
}

#[derive(Clone, PartialEq, Debug)]
pub struct TimeFilter {
    pub preset: Preset,
    pub utc: bool,
    /// "Last N days" counts back from now instead of from the newest data point.
    pub from_now: bool,
    from: Civil,
    /// Inclusive: the range runs to the end of this minute.
    to: Civil,
    salt: String,
}

fn to_civil(ts: i64, tz: &TimeZone) -> Civil {
    let z = Timestamp::from_second(ts)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone());
    Civil {
        date: z.date(),
        hour: z.hour(),
        minute: z.minute(),
    }
}

fn from_civil(c: Civil, tz: &TimeZone) -> i64 {
    c.date
        .at(c.hour, c.minute, 0, 0)
        .to_zoned(tz.clone())
        .map(|z| z.timestamp().as_second())
        .unwrap_or(0)
}

impl TimeFilter {
    pub fn new(salt: &str, utc: bool) -> Self {
        let tz = if utc {
            TimeZone::UTC
        } else {
            TimeZone::system()
        };
        let now = Timestamp::now().as_second();
        Self {
            preset: Preset::All,
            utc,
            from_now: false,
            from: to_civil(now - 7 * 86_400, &tz),
            to: to_civil(now, &tz),
            salt: salt.to_string(),
        }
    }

    pub fn tz(&self) -> TimeZone {
        if self.utc {
            TimeZone::UTC
        } else {
            TimeZone::system()
        }
    }

    /// Resolved range `[from, to)` in unix seconds. `bounds` = (first, last) second in the data.
    pub fn range(&self, bounds: (i64, i64)) -> (i64, i64) {
        let (lo, hi) = bounds;
        match self.preset {
            Preset::All => (lo, hi + 1),
            Preset::Custom => {
                let tz = self.tz();
                let a = from_civil(self.from, &tz);
                let b = from_civil(self.to, &tz) + 60;
                (a.min(b), a.max(b))
            }
            p => {
                let end = if self.from_now {
                    Timestamp::now().as_second()
                } else {
                    hi + 1
                };
                (end - p.secs(), end)
            }
        }
    }

    /// Switch to a custom range `[from, to)` (used by clicking a chart bucket).
    pub fn set_custom(&mut self, from: i64, to: i64) {
        let tz = self.tz();
        self.preset = Preset::Custom;
        self.from = to_civil(from, &tz);
        self.to = to_civil((to - 1).max(from), &tz);
    }

    /// Draws the bar. Returns true when the range changed.
    pub fn ui(&mut self, ui: &mut Ui, bounds: (i64, i64)) -> bool {
        let before = self.clone();
        let current = self.range(bounds);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Time range").strong());
            let mut preset = self.preset;
            egui::ComboBox::from_id_salt(format!("{}-preset", self.salt))
                .selected_text(preset.label())
                .show_ui(ui, |ui| {
                    for p in Preset::LIST {
                        ui.selectable_value(&mut preset, p, p.label());
                    }
                });
            if preset != self.preset {
                if preset == Preset::Custom {
                    self.set_custom(current.0, current.1);
                }
                self.preset = preset;
            }

            if self.preset == Preset::Custom {
                ui.separator();
                ui.label("From");
                civil_editor(ui, &mut self.from, &format!("{}-from", self.salt));
                ui.label("to");
                civil_editor(ui, &mut self.to, &format!("{}-to", self.salt));
            }

            let (a, b) = current;
            let len = (b - a).max(60);
            if ui.small_button("‹ Earlier").on_hover_text("Previous period of the same length").clicked() {
                self.set_custom(a - len, b - len);
            }
            if ui.small_button("Later ›").on_hover_text("Next period of the same length").clicked() {
                self.set_custom(a + len, b + len);
            }

            ui.separator();
            let was_utc = self.utc;
            ui.checkbox(&mut self.utc, "UTC").on_hover_text(
                "Show and enter times in UTC (matches the Creator Dashboard). Off = this computer's local time.",
            );
            if was_utc != self.utc && self.preset == Preset::Custom {
                // Keep the same instants when switching zone.
                let old_tz = if was_utc { TimeZone::UTC } else { TimeZone::system() };
                let (fa, fb) = (from_civil(self.from, &old_tz), from_civil(self.to, &old_tz));
                let tz = self.tz();
                self.from = to_civil(fa, &tz);
                self.to = to_civil(fb, &tz);
            }
            if !matches!(self.preset, Preset::All | Preset::Custom) {
                ui.checkbox(&mut self.from_now, "from now").on_hover_text(
                    "Off: count back from the newest data point (useful for old exports). On: count back from now.",
                );
            }

            let tz = self.tz();
            let (a, b) = self.range(bounds);
            ui.label(
                RichText::new(format!(
                    "{} to {}  ({:.1} days)",
                    fmt_ts(a, &tz),
                    fmt_ts(b, &tz),
                    (b - a) as f64 / 86_400.0
                ))
                .weak(),
            );
        });

        *self != before
    }
}

fn civil_editor(ui: &mut Ui, c: &mut Civil, salt: &str) {
    ui.add(
        DatePickerButton::new(&mut c.date)
            .id_salt(salt)
            .calendar_week(false),
    );
    ui.add(
        egui::DragValue::new(&mut c.hour)
            .range(0..=23)
            .custom_formatter(|v, _| format!("{v:02}")),
    );
    ui.label(":");
    ui.add(
        egui::DragValue::new(&mut c.minute)
            .range(0..=59)
            .custom_formatter(|v, _| format!("{v:02}")),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_roundtrip_covers_range() {
        let mut f = TimeFilter::new("t", true);
        f.set_custom(1_793_750_400, 1_793_750_430 + 86_400);
        let (a, b) = f.range((0, 0));
        assert_eq!(a, 1_793_750_400);
        assert!(b >= 1_793_750_430 + 86_400 && b - (1_793_750_430 + 86_400) < 60);
    }

    #[test]
    fn last_days_from_data_end() {
        let mut f = TimeFilter::new("t", true);
        f.preset = Preset::Last7d;
        assert_eq!(f.range((0, 999_999)), (1_000_000 - 7 * 86_400, 1_000_000));
    }
}
