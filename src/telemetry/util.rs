//! Formatting, statistics, colours and small widgets shared by every screen.

use egui::{Color32, RichText, Ui};
use jiff::{Timestamp, tz::TimeZone};

// ---------------------------------------------------------------- formatting

/// 1234567 -> "1,234,567"
pub fn fmt_int(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if n < 0 {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn fmt_u(n: u64) -> String {
    fmt_int(n.min(i64::MAX as u64) as i64)
}

/// Number with thousands separators and `dec` decimals; "–" for NaN/None.
pub fn fmt_num(x: f64, dec: usize) -> String {
    if !x.is_finite() {
        return "–".into();
    }
    let s = format!("{:.*}", dec, x.abs());
    let (int_part, frac) = match s.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (s.as_str(), None),
    };
    let mut out = fmt_int(int_part.parse::<i64>().unwrap_or(0));
    if x < 0.0 && s.chars().any(|c| c != '0' && c != '.') {
        out.insert(0, '-');
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

pub fn fmt_opt(x: Option<f64>, dec: usize) -> String {
    x.map(|v| fmt_num(v, dec)).unwrap_or_else(|| "–".into())
}

pub fn fmt_robux(x: f64) -> String {
    if !x.is_finite() {
        return "–".into();
    }
    let dec = if x.fract().abs() < 1e-9 || x.abs() >= 1000.0 {
        0
    } else {
        1
    };
    format!("R$ {}", fmt_num(x, dec))
}

pub fn fmt_robux_opt(x: Option<f64>) -> String {
    x.map(fmt_robux).unwrap_or_else(|| "–".into())
}

/// Fraction -> "12.3%"
pub fn fmt_pct(frac: f64) -> String {
    if !frac.is_finite() {
        return "–".into();
    }
    let p = frac * 100.0;
    if p != 0.0 && p.abs() < 0.1 {
        format!("{p:.2}%")
    } else {
        format!("{p:.1}%")
    }
}

pub fn ratio(a: f64, b: f64) -> f64 {
    if b == 0.0 { f64::NAN } else { a / b }
}

/// Compact token counts: 1.23M, 45.6k.
pub fn fmt_tokens(n: u64) -> String {
    let x = n as f64;
    if x >= 1e9 {
        format!("{:.2}B", x / 1e9)
    } else if x >= 1e6 {
        format!("{:.2}M", x / 1e6)
    } else if x >= 1e4 {
        format!("{:.1}k", x / 1e3)
    } else {
        fmt_u(n)
    }
}

pub fn fmt_usd(x: f64) -> String {
    if !x.is_finite() {
        "–".into()
    } else if x >= 100.0 {
        format!("${}", fmt_num(x, 0))
    } else if x >= 0.995 || x == 0.0 {
        format!("${x:.2}")
    } else {
        format!("${x:.3}")
    }
}

/// Seconds -> "2d 4h", "1h 05m", "12m 30s", "45s".
pub fn fmt_dur(secs: f64) -> String {
    if !secs.is_finite() {
        return "–".into();
    }
    let s = secs.max(0.0).round() as i64;
    let (d, h, m, sec) = (s / 86400, (s % 86400) / 3600, (s % 3600) / 60, s % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {sec:02}s")
    } else {
        format!("{sec}s")
    }
}

pub fn fmt_ts(ts: i64, tz: &TimeZone) -> String {
    match Timestamp::from_second(ts) {
        Ok(t) => t
            .to_zoned(tz.clone())
            .strftime("%Y-%m-%d %H:%M")
            .to_string(),
        Err(_) => "–".into(),
    }
}

pub fn fmt_date(ts: i64, tz: &TimeZone) -> String {
    match Timestamp::from_second(ts) {
        Ok(t) => t.to_zoned(tz.clone()).strftime("%Y-%m-%d").to_string(),
        Err(_) => "–".into(),
    }
}

// ---------------------------------------------------------------- statistics

pub fn mean(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        None
    } else {
        Some(v.iter().sum::<f64>() / v.len() as f64)
    }
}

/// Population standard deviation (σ): the data is the whole population of the time window,
/// not a sample of it.
pub fn std_pop(v: &[f64]) -> Option<f64> {
    let m = mean(v)?;
    Some((v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / v.len() as f64).sqrt())
}

/// Quantile of an ascending-sorted slice, linear interpolation (same as numpy's default).
pub fn quantile(sorted: &[f64], q: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let pos = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    Some(sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64))
}

pub fn median(sorted: &[f64]) -> Option<f64> {
    quantile(sorted, 0.5)
}

/// Gini coefficient of an ascending-sorted, non-negative slice (0 = everyone equal, 1 = one has all).
pub fn gini(sorted: &[f64]) -> Option<f64> {
    let n = sorted.len() as f64;
    let total: f64 = sorted.iter().sum();
    if sorted.is_empty() || total <= 0.0 {
        return None;
    }
    let weighted: f64 = sorted
        .iter()
        .enumerate()
        .map(|(i, x)| (i as f64 + 1.0) * x)
        .sum();
    Some((2.0 * weighted) / (n * total) - (n + 1.0) / n)
}

/// Share of the total held by the top `frac` (0..1) of a descending-sorted slice (at least one item).
pub fn top_share(desc: &[f64], frac: f64) -> Option<f64> {
    let total: f64 = desc.iter().sum();
    if desc.is_empty() || total <= 0.0 {
        return None;
    }
    let k = ((desc.len() as f64 * frac).ceil() as usize).clamp(1, desc.len());
    Some(desc[..k].iter().sum::<f64>() / total)
}

pub fn sorted(mut v: Vec<f64>) -> Vec<f64> {
    v.sort_by(|a, b| a.total_cmp(b));
    v
}

// ---------------------------------------------------------------- colours
// Categorical palette (validated set from the dataviz reference). Slots are assigned in fixed
// order and never cycled; anything past the last slot folds into "Other" (neutral).

const LIGHT: [[u8; 3]; 8] = [
    [0x2a, 0x78, 0xd6],
    [0xeb, 0x68, 0x34],
    [0x1b, 0xaf, 0x7a],
    [0xed, 0xa1, 0x00],
    [0xe8, 0x7b, 0xa4],
    [0x00, 0x83, 0x00],
    [0x62, 0x50, 0xd6],
    [0xe3, 0x49, 0x48],
];
const DARK: [[u8; 3]; 8] = [
    [0x39, 0x87, 0xe5],
    [0xd9, 0x59, 0x26],
    [0x19, 0x9e, 0x70],
    [0xc9, 0x85, 0x00],
    [0xd5, 0x51, 0x81],
    [0x0c, 0xa3, 0x0c],
    [0x90, 0x85, 0xe9],
    [0xe6, 0x67, 0x67],
];
pub const SLOTS: usize = 8;

/// Chart colours handed in by the host each frame (see `Telemetry::ui`).
#[derive(Clone)]
pub struct SeriesColors {
    pub series: std::sync::Arc<Vec<Color32>>,
    pub neutral: Color32,
    pub warning: Color32,
    pub critical: Color32,
}

pub fn series_id() -> egui::Id {
    egui::Id::unique("telemetry-ui-series-colors")
}

fn theme_colors(ui: &Ui) -> Option<SeriesColors> {
    ui.ctx().data(|d| d.get_temp::<SeriesColors>(series_id()))
}

/// Number of distinct series colours (charts fold anything past this into "Other").
pub fn slots(ui: &Ui) -> usize {
    theme_colors(ui).map_or(SLOTS, |t| t.series.len())
}

/// Colour of a categorical slot: the chezmoi theme's colours when that theme is active,
/// else the built-in palette.
pub fn series(ui: &Ui, slot: usize) -> Color32 {
    if let Some(t) = theme_colors(ui) {
        return t.series[slot.min(t.series.len() - 1)];
    }
    let c = if ui.visuals().dark_mode { DARK } else { LIGHT }[slot.min(SLOTS - 1)];
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn neutral(ui: &Ui) -> Color32 {
    if let Some(t) = theme_colors(ui) {
        return t.neutral;
    }
    if ui.visuals().dark_mode {
        Color32::from_rgb(0x7a, 0x79, 0x73)
    } else {
        Color32::from_rgb(0xa3, 0xa1, 0x9a)
    }
}

pub fn critical(ui: &Ui) -> Color32 {
    if let Some(t) = theme_colors(ui) {
        return t.critical;
    }
    ui.visuals().error_fg_color
}

pub fn warning(ui: &Ui) -> Color32 {
    if let Some(t) = theme_colors(ui) {
        return t.warning;
    }
    ui.visuals().warn_fg_color
}

// ---------------------------------------------------------------- widgets

/// Big-number tiles in a wrapping row.
pub fn tiles(ui: &mut Ui, items: &[(&str, String, String)]) {
    // A wrapped layout doesn't wrap whole frames, so break into rows by the available width
    // (tiles are ~150-190 points wide).
    let per_row = ((ui.available_width() / 200.0).floor() as usize).max(1);
    for row in items.chunks(per_row) {
        ui.horizontal(|ui| {
            for (label, value, sub) in row {
                egui::Frame::group(ui.style())
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_min_width(150.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(*label).weak());
                            ui.label(RichText::new(value).size(24.0).strong());
                            if !sub.is_empty() {
                                ui.label(RichText::new(sub).weak());
                            }
                        });
                    });
            }
        });
    }
}

/// A "label | value | note" grid. Returns the rows as tab-separated text for copying.
pub fn stat_grid(ui: &mut Ui, id: &str, rows: &[(String, String, String)]) -> String {
    let mut text = String::new();
    egui::Grid::new(id)
        .num_columns(3)
        .striped(true)
        .spacing([28.0, 6.0])
        .show(ui, |ui| {
            for (label, value, note) in rows {
                ui.label(label);
                ui.label(RichText::new(value).strong().monospace());
                ui.label(RichText::new(note).weak());
                ui.end_row();
                text.push_str(&format!("{label}\t{value}\t{note}\n"));
            }
        });
    text
}

pub fn row(label: &str, value: String, note: &str) -> (String, String, String) {
    (label.to_string(), value, note.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sort {
    pub col: usize,
    pub desc: bool,
}

impl Sort {
    pub const fn new(col: usize, desc: bool) -> Self {
        Self { col, desc }
    }

    /// Clickable column header; first click sorts descending.
    pub fn header(&mut self, ui: &mut Ui, label: &str, col: usize) {
        let arrow = if self.col == col {
            if self.desc { " ▼" } else { " ▲" }
        } else {
            ""
        };
        let resp = ui
            .add(egui::Button::new(RichText::new(format!("{label}{arrow}")).strong()).frame(false));
        if resp.clicked() {
            if self.col == col {
                self.desc = !self.desc;
            } else {
                self.col = col;
                self.desc = true;
            }
        }
    }

    pub fn apply(&self, ord: std::cmp::Ordering) -> std::cmp::Ordering {
        if self.desc { ord.reverse() } else { ord }
    }
}

/// Minimal CSV field quoting.
pub fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn save_csv(
    default_name: &str,
    header: &[&str],
    rows: impl Iterator<Item = Vec<String>>,
) -> Option<String> {
    let path = rfd::FileDialog::new()
        .set_file_name(default_name)
        .add_filter("CSV", &["csv"])
        .save_file()?;
    let mut out = header
        .iter()
        .map(|h| csv_field(h))
        .collect::<Vec<_>>()
        .join(",");
    out.push('\n');
    for r in rows {
        out.push_str(&r.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    match std::fs::write(&path, out) {
        Ok(()) => Some(format!("Saved {}", path.display())),
        Err(e) => Some(format!("Could not save {}: {e}", path.display())),
    }
}

/// Axis formatter for category axes drawn at integer positions 0..labels.len().
pub fn category_label(labels: &[String], value: f64) -> String {
    let i = value.round();
    if (value - i).abs() > 1e-6 || i < 0.0 {
        return String::new();
    }
    labels.get(i as usize).cloned().unwrap_or_default()
}

/// Solid bar with a thin plot-background edge (separates stacked segments and neighbours).
pub fn solid(bar: egui_plot::Bar, ui: &Ui, color: Color32) -> egui_plot::Bar {
    bar.fill(color)
        .stroke(egui::Stroke::new(1.5, ui.visuals().extreme_bg_color))
}

/// (series name if hovering near a data point, position) for plot hover labels.
pub fn hover_parts<'a>(
    h: &egui_plot::HoverPosition<'a>,
) -> (Option<&'a str>, egui_plot::PlotPoint) {
    match h {
        egui_plot::HoverPosition::NearDataPoint {
            plot_name,
            position,
            ..
        } => (Some(plot_name), *position),
        egui_plot::HoverPosition::Elsewhere { position } => (None, *position),
    }
}

/// Nice round step (1, 2, 5 x 10^k) at or above `x`.
pub fn nice_step(x: f64) -> f64 {
    if x <= 1.0 {
        return 1.0;
    }
    let p = 10f64.powf(x.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if m * p >= x {
            return m * p;
        }
    }
    10.0 * p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(fmt_int(1234567), "1,234,567");
        assert_eq!(fmt_int(-1000), "-1,000");
        assert_eq!(fmt_int(999), "999");
        assert_eq!(fmt_num(1234.5, 1), "1,234.5");
        assert_eq!(fmt_num(-0.25, 2), "-0.25");
        assert_eq!(fmt_dur(3725.0), "1h 02m");
        assert_eq!(fmt_tokens(1_234_567), "1.23M");
    }

    #[test]
    fn stats() {
        let v = sorted(vec![49.0, 129.0, 49.0, 399.0]);
        assert_eq!(median(&v), Some(89.0));
        assert!((mean(&v).unwrap() - 156.5).abs() < 1e-9);
        let s = std_pop(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]).unwrap();
        assert!((s - 2.0).abs() < 1e-12);
        assert_eq!(gini(&[1.0, 1.0, 1.0]), Some(0.0));
        assert!((gini(&[0.0, 0.0, 0.0, 10.0]).unwrap() - 0.75).abs() < 1e-12);
        assert_eq!(top_share(&[50.0, 30.0, 20.0], 0.1), Some(0.5));
        assert_eq!(quantile(&[1.0, 2.0, 3.0, 4.0, 5.0], 0.9), Some(4.6));
    }
}
