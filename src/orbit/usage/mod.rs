//! Unified per-agent quota & rate-limit tracking, ported from Orbit mobile
//! (`agy-pocket/android-egui/src/usage.rs` and `agy-pocket/bridge/server.mjs`).
//!
//! * `agy`: exact quota via `agy usage --json`; falls back to weighted local transcripts
//!   auto-calibrated whenever a real limit error is observed (`exact: false`, `~`).
//! * `claude`: `rate_limit_event` from stream-json + OAuth `/api/oauth/usage` poll (both windows).
//!   Never fabricated from transcripts when missing (`None` -> `N/A`).
//! * `codex`: `~/.codex/sessions` rollout `rate_limits` (`used_percent`, lapsed reset -> `0%`).
//!   `None` (`N/A`) when unavailable.
//! * `kimi`: monthly membership quota, shown only when the agent reports an exact reading.
//! * `local`: `no_limits: true`.

mod fetch;
mod parse;

pub use fetch::UsageTracker;
pub use parse::{is_limit_error, parse_reset_time};

use crate::orbit::backend::BackendKind;
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Warning threshold (90% of either window, matching Orbit mobile `USAGE_WARN_AT`).
pub const USAGE_WARN_AT: f64 = 0.9;
/// Cadence for background refreshes while any displayed quota is approximate (`~`) or expired.
pub const AUTO_REFRESH_INTERVAL: Duration = Duration::from_secs(15);
/// Idle cadence when all quotas are exact and fresh.
pub const IDLE_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// Minimum gap before re-refreshing on an expired reset timestamp.
pub const SWITCH_REFRESH_DEBOUNCE: Duration = Duration::from_secs(3);

/// Commands sent to the background [`UsageTracker`] loop.
#[derive(Debug, Clone)]
pub enum UsageCommand {
    /// Scan limits now (`force = true` bypasses the 5-minute external fetch throttle).
    Refresh { force: bool },
    /// Claude Code `rate_limit_event.rate_limit_info` JSON object.
    ClaudeRateLimit(Value),
    /// A backend reported an error that may indicate a rate/usage limit hit.
    LimitError { backend: BackendKind, text: String },
    /// A turn completed normally (clears stale limit errors and refreshes local readings).
    TurnSucceeded { backend: BackendKind },
}

/// Rate-limit windows for one agent backend (1:1 with Orbit's `orbit_proto::types::Limits`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentLimits {
    pub pct_5h: Option<f64>,
    pub pct_7d: Option<f64>,
    pub tokens_5h: u64,
    pub tokens_7d: u64,
    pub exact: bool,
    pub exact_5h: Option<bool>,
    pub exact_7d: Option<bool>,
    pub calibrated: bool,
    /// Epoch milliseconds when the 5-hour window resets.
    pub resets_5h_at: Option<f64>,
    /// Epoch milliseconds when the 7-day window resets.
    pub resets_7d_at: Option<f64>,
    pub limit_hit: bool,
    /// Epoch milliseconds when an observed limit error resets.
    pub limit_resets_at: Option<f64>,
    pub limit_message: Option<String>,
    pub no_limits: bool,
    /// The plan has a weekly limit but no 5-hour one.
    pub no_5h: bool,
}

impl AgentLimits {
    /// Whether the 5-hour window figure is an exact CLI/API reading.
    pub fn is_5h_exact(&self) -> bool {
        self.exact_5h.unwrap_or(self.exact)
    }

    /// Whether the 7-day window figure is an exact CLI/API reading.
    pub fn is_7d_exact(&self) -> bool {
        self.exact_7d.unwrap_or(self.exact)
    }

    /// Whether any displayed percentage is an approximate (`~`) estimate.
    pub fn has_approx(&self) -> bool {
        if self.no_limits {
            return false;
        }
        (self.pct_5h.is_some() && !self.is_5h_exact()) || (self.pct_7d.is_some() && !self.is_7d_exact())
    }

    /// Whether any known reset timestamp has passed so the snapshot is stale and needs a refresh.
    pub fn has_expired_reset(&self, now_ms: f64) -> bool {
        let expired = |t: Option<f64>| t.is_some_and(|at| at > 0.0 && at <= now_ms);
        expired(self.resets_5h_at) || expired(self.resets_7d_at) || (self.limit_hit && expired(self.limit_resets_at))
    }

    pub fn is_5h_exhausted(&self) -> bool {
        self.pct_5h.is_some_and(|p| p >= 0.995)
    }

    pub fn is_7d_exhausted(&self) -> bool {
        self.pct_7d.is_some_and(|p| p >= 0.995)
    }

    pub fn is_exhausted(&self) -> bool {
        self.limit_hit || self.is_5h_exhausted() || self.is_7d_exhausted()
    }
}

/// Snapshot of rate-limit windows across every agent backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitsSnapshot {
    pub agy: AgentLimits,
    pub claude: AgentLimits,
    pub codex: AgentLimits,
    pub kimi: AgentLimits,
    pub local: AgentLimits,
    /// Epoch milliseconds when this snapshot was built.
    pub updated_at: f64,
}

impl Default for LimitsSnapshot {
    fn default() -> Self {
        Self {
            agy: AgentLimits::default(),
            claude: AgentLimits::default(),
            codex: AgentLimits::default(),
            kimi: AgentLimits::default(),
            local: AgentLimits {
                pct_5h: Some(0.0),
                pct_7d: Some(0.0),
                exact: true,
                exact_5h: Some(true),
                exact_7d: Some(true),
                no_limits: true,
                ..Default::default()
            },
            updated_at: 0.0,
        }
    }
}

impl LimitsSnapshot {
    pub fn for_backend(&self, backend: BackendKind) -> &AgentLimits {
        match backend {
            BackendKind::Agy => &self.agy,
            BackendKind::Claude => &self.claude,
            BackendKind::Codex => &self.codex,
            BackendKind::Kimi => &self.kimi,
            BackendKind::Local => &self.local,
        }
    }

    /// Mirrors `limitsNeedsFastRefresh` from `bridge/server.mjs`.
    pub fn needs_fast_refresh(&self, now_ms: f64) -> bool {
        for lim in [&self.agy, &self.claude, &self.codex, &self.kimi] {
            if lim.no_limits {
                continue;
            }
            if lim.has_approx() || lim.has_expired_reset(now_ms) {
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageLevel {
    Warn,
    Limit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageNotice {
    pub level: UsageLevel,
    pub key: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsageView {
    pub pill: Option<String>,
    pub tooltip: String,
    pub notice: Option<UsageNotice>,
    /// The blended fullness across quota windows, `0..=1` (`1.0` at the limit); `None` when unknown.
    pub fraction: Option<f64>,
    /// Whether the displayed quota includes any approximate (`~`) estimate.
    pub has_approx: bool,
}

/// Current wall-clock time as epoch milliseconds.
pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// One figure for the two quota windows: the fuller one leads and the other pulls it down by up
/// to 30 %, less the closer the fuller one is to its limit (at 100 % it is exactly 1).
pub fn blend_windows(a: f64, b: f64) -> f64 {
    let (hi, lo) = (a.max(b).clamp(0.0, 1.0), a.min(b).clamp(0.0, 1.0));
    let pull = 0.3 * (1.0 - hi.powi(3));
    hi + (lo - hi) * pull
}

pub fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_duration_ms(ms: f64) -> String {
    let mins = (ms / 60_000.0).round().max(1.0) as u64;
    if mins < 60 {
        return format!("{mins} min");
    }
    let h = mins / 60;
    let m = mins % 60;
    if h < 24 {
        if m > 0 { format!("{h} h {m} min") } else { format!("{h} h") }
    } else {
        let d = h / 24;
        let rem = h % 24;
        if rem > 0 { format!("{d} d {rem} h") } else { format!("{d} d") }
    }
}

pub fn pct(x: f64) -> u32 {
    (x * 100.0).round().clamp(0.0, 100.0) as u32
}

/// Local clock text for [`format_reset`]: `HH:MM`, prefixed with weekday when not today.
pub fn format_clock(at_ms: f64, now_ms: f64) -> String {
    let at_i = at_ms.round() as i64;
    let now_i = now_ms.round() as i64;
    if let (Some(at_utc), Some(now_utc)) = (
        DateTime::<Utc>::from_timestamp_millis(at_i),
        DateTime::<Utc>::from_timestamp_millis(now_i),
    ) {
        let at_loc = at_utc.with_timezone(&Local);
        let now_loc = now_utc.with_timezone(&Local);
        if at_loc.date_naive() == now_loc.date_naive() {
            return at_loc.format("%H:%M").to_string();
        }
        return at_loc.format("%a %H:%M").to_string();
    }
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let day = |ms: i64| ms.div_euclid(86_400_000);
    let mins = at_i.rem_euclid(86_400_000) / 60_000;
    let time = format!("{:02}:{:02}", mins / 60, mins % 60);
    if day(at_i) == day(now_i) {
        time
    } else {
        format!("{} {time}", DAYS[(day(at_i) + 4).rem_euclid(7) as usize])
    }
}

/// `"15:40 (in 1 h 12 min)"`, with the weekday when it isn't today (copied from Orbit mobile).
pub fn format_reset(at_ms: f64, now_ms: f64) -> String {
    format!("{} (in {})", format_clock(at_ms, now_ms), format_duration_ms(at_ms - now_ms))
}

/// Resolves the effective `(pct, is_exact)` for each window, dropping non-exact percentages for
/// Claude (matches Orbit mobile `effective_windows`).
pub fn effective_windows(backend: BackendKind, lim: &AgentLimits) -> ((Option<f64>, bool), (Option<f64>, bool)) {
    let e5 = lim.is_5h_exact();
    let e7 = lim.is_7d_exact();
    let exact_only = matches!(backend, BackendKind::Claude | BackendKind::Kimi);
    let p5 = lim.pct_5h.filter(|v| v.is_finite()).filter(|_| !exact_only || e5);
    let p7 = lim.pct_7d.filter(|v| v.is_finite()).filter(|_| !exact_only || e7);
    ((p5, e5), (p7, e7))
}

/// What the 5-hour row shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShortWindow {
    pub pct: Option<f64>,
    pub exact: bool,
    /// Epoch milliseconds when quota is usable again on this row.
    pub resets_at: Option<f64>,
    /// There is no 5-hour limit to show.
    pub unlimited: bool,
}

impl ShortWindow {
    pub fn label(&self) -> String {
        if self.unlimited { "No limit".to_owned() } else { format_window(self.pct, self.exact) }
    }
}

/// A full weekly window leaves no usable 5-hour quota, so the 5-hour row then reads full and
/// resets when the week does.
pub fn display_5h_window(lim: &AgentLimits, short: (Option<f64>, bool), weekly: Option<f64>) -> ShortWindow {
    if weekly.is_some_and(|used| pct(used) == 100) {
        ShortWindow { pct: Some(1.0), exact: true, resets_at: lim.resets_7d_at, unlimited: false }
    } else if lim.no_5h {
        ShortWindow { pct: None, exact: true, resets_at: None, unlimited: true }
    } else {
        ShortWindow { pct: short.0, exact: short.1, resets_at: lim.resets_5h_at, unlimited: false }
    }
}

pub fn format_window(pct_val: Option<f64>, exact: bool) -> String {
    match pct_val {
        Some(v) => {
            let approx = if exact { "" } else { "~" };
            format!("{approx}{}%", pct(v))
        }
        None => "N/A".to_owned(),
    }
}

/// Direct port of Orbit mobile's `describe_usage` (`agy-pocket/android-egui/src/usage.rs`),
/// producing the summary, tooltip, blended fraction, and Warn/Limit [`UsageNotice`].
pub fn describe_limits(
    backend: BackendKind,
    agent_name: &str,
    limits: Option<&AgentLimits>,
    now_ms: f64,
) -> UsageView {
    let mut parts = Vec::new();
    let mut tips = Vec::new();
    let mut notice = None;
    let mut fraction = None;
    let mut has_approx = false;

    if let Some(lim) = limits
        && !lim.no_limits
    {
        let ((p5, e5), (p7, e7)) = effective_windows(backend, lim);
        let fresh = |reset: Option<f64>| reset.is_none_or(|at| at <= 0.0 || at > now_ms);
        let p5 = p5.filter(|_| fresh(lim.resets_5h_at));
        let p7 = p7.filter(|_| fresh(lim.resets_7d_at));
        let reported_limit = lim.limit_hit && fresh(lim.limit_resets_at);
        let full_5h = e5 && p5.is_some_and(|p| p >= 1.0);
        let full_7d = e7 && p7.is_some_and(|p| p >= 1.0);
        let limited = reported_limit || full_5h || full_7d;
        has_approx = (p5.is_some() && !e5) || (p7.is_some() && !e7);
        let has_na = (p5.is_none() && !lim.no_5h) || p7.is_none();

        let short = display_5h_window(lim, (p5, e5), p7);
        let w5 = short.label();
        let w7 = format_window(p7, e7);
        let long_label = if backend == BackendKind::Kimi { "monthly" } else { "7d" };
        let long_name = if backend == BackendKind::Kimi { "monthly" } else { "7-day" };
        if p5.is_none() && p7.is_none() {
            parts.push(if limited { "Limit reached".into() } else { "Quota N/A".into() });
        } else {
            parts.push(format!("5h {w5} · {long_label} {w7}"));
        }

        let reset5 = short
            .resets_at
            .filter(|v| *v > now_ms)
            .map(|at| format!(", resets {}", format_reset(at, now_ms)))
            .unwrap_or_default();
        let reset7 = lim
            .resets_7d_at
            .filter(|v| *v > now_ms)
            .map(|at| format!(", resets {}", format_reset(at, now_ms)))
            .unwrap_or_default();
        tips.push(format!("5-hour window: {w5}{reset5}"));
        tips.push(format!("{} window: {w7}{reset7}", if backend == BackendKind::Kimi { "Monthly" } else { "7-day" }));
        if backend == BackendKind::Kimi {
            tips.push("Kimi membership usage is monthly, not a 7-day window.".into());
        }

        let tok5 = lim.tokens_5h;
        let tok7 = lim.tokens_7d;
        if has_approx {
            let cal = if lim.calibrated { ", calibrated" } else { "" };
            tips.push(format!(
                "Estimated from local transcripts (5h {}, 7d {} weighted tokens{cal}): {agent_name} didn't report its quota.",
                format_tokens(tok5),
                format_tokens(tok7),
            ));
        } else if has_na {
            if tok5 > 0 || tok7 > 0 {
                tips.push(format!(
                    "Local transcripts: 5h {}, 7d {} weighted tokens.",
                    format_tokens(tok5),
                    format_tokens(tok7),
                ));
            }
            if matches!(backend, BackendKind::Claude | BackendKind::Kimi) {
                tips.push(format!("{agent_name} quota isn't available locally until it reports a rate limit."));
            } else {
                tips.push(format!("{agent_name} doesn't report its quota locally yet."));
            }
        }

        fraction = if limited {
            Some(1.0)
        } else {
            match (p5, p7) {
                (Some(a), Some(b)) => Some(blend_windows(a, b)),
                (Some(a), None) | (None, Some(a)) => Some(a.clamp(0.0, 1.0)),
                (None, None) => None,
            }
        };

        if limited {
            let reset_at = [
                lim.limit_resets_at.filter(|_| reported_limit),
                lim.resets_5h_at.filter(|_| full_5h),
                lim.resets_7d_at.filter(|_| full_7d),
            ]
            .into_iter()
            .flatten()
            .filter(|at| *at > now_ms)
            .reduce(f64::max);
            let key = format!(
                "limit-{}-{}",
                backend.short_label(),
                reset_at.map_or_else(|| "unknown".to_owned(), |v| (v as u64).to_string())
            );
            let body = if let Some(at) = reset_at {
                format!("It resets at {}.", format_reset(at, now_ms))
            } else if let Some(msg) = lim.limit_message.as_deref().filter(|m| !m.is_empty()) {
                format!("The reset time wasn't reported: {msg}")
            } else {
                "The reset time wasn't reported.".into()
            };
            notice = Some(UsageNotice {
                level: UsageLevel::Limit,
                key,
                title: format!("{agent_name} usage limit reached"),
                body,
            });
        } else {
            let candidate = match (p5, p7) {
                (Some(a), Some(b)) if b >= a => Some((long_label, b, e7, lim.resets_7d_at, long_name)),
                (Some(a), _) => Some(("5h", a, e5, lim.resets_5h_at, "5-hour")),
                (None, Some(b)) => Some((long_label, b, e7, lim.resets_7d_at, long_name)),
                (None, None) => None,
            };
            if let Some((worst, worst_pct, worst_exact, reset_at, window_name)) = candidate
                && worst_pct >= USAGE_WARN_AT
            {
                let reset_at = reset_at.filter(|v| *v > now_ms);
                let key = format!(
                    "warn-{}-{worst}-{}",
                    backend.short_label(),
                    reset_at.map(|v| v as u64).unwrap_or((worst_pct * 20.0).floor() as u64)
                );
                let body = if let Some(at) = reset_at {
                    format!("The window resets at {}.", format_reset(at, now_ms))
                } else if worst_exact {
                    "Close to the limit.".into()
                } else {
                    "Estimated from local transcripts, the real limit may differ.".into()
                };
                let approx = if worst_exact { "" } else { "~" };
                notice = Some(UsageNotice {
                    level: UsageLevel::Warn,
                    key,
                    title: format!("{agent_name} {window_name} usage at {approx}{}%", pct(worst_pct)),
                    body,
                });
            }
        }
    }

    tips.push(if has_approx {
        "Auto-updates while approximate · Click Refresh to update.".into()
    } else {
        "Click Refresh to update.".into()
    });
    UsageView {
        pill: (!parts.is_empty()).then(|| parts.join(" · ")),
        tooltip: tips.join("\n"),
        notice,
        fraction,
        has_approx,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_exact_windows_and_warning_notice() {
        let limits = AgentLimits {
            pct_5h: Some(0.92),
            pct_7d: Some(0.41),
            exact: true,
            resets_5h_at: Some(3_600_000.0),
            ..Default::default()
        };
        let view = describe_limits(BackendKind::Claude, "Claude Code", Some(&limits), 0.0);
        assert_eq!(view.pill.as_deref(), Some("5h 92% · 7d 41%"));
        assert!(!view.has_approx);
        let notice = view.notice.as_ref().unwrap();
        assert_eq!(notice.level, UsageLevel::Warn);
        assert!(notice.title.contains("92%"));
        assert!(notice.body.contains("in 1 h"));
        let f = view.fraction.unwrap();
        assert!(f < 0.92 && f > 0.85, "{f}");
        assert_eq!(blend_windows(1.0, 0.0), 1.0);
        assert_eq!(blend_windows(0.4, 0.4), 0.4);
    }

    #[test]
    fn weekly_quota_displayed_as_full_also_displays_full_short_quota() {
        let short = (Some(0.42), true);
        let lim = AgentLimits { resets_5h_at: Some(1.0), resets_7d_at: Some(2.0), ..Default::default() };
        assert_eq!(display_5h_window(&lim, short, Some(0.994)).resets_at, Some(1.0));
        let full = display_5h_window(&lim, short, Some(0.995));
        assert_eq!((full.pct, full.resets_at), (Some(1.0), Some(2.0)));
        let none = AgentLimits { no_5h: true, ..Default::default() };
        assert_eq!(display_5h_window(&none, (None, false), Some(0.5)).label(), "No limit");

        let limits = AgentLimits {
            pct_7d: Some(1.0),
            ..Default::default()
        };
        let view = describe_limits(BackendKind::Agy, "Antigravity", Some(&limits), 0.0);
        assert_eq!(view.pill.as_deref(), Some("5h 100% · 7d ~100%"));
        assert!(view.tooltip.contains("5-hour window: 100%"));
        assert_eq!(limits.pct_5h, None);
    }

    #[test]
    fn claude_without_exact_quota_shows_na() {
        let approx = AgentLimits {
            pct_5h: Some(0.04),
            pct_7d: Some(0.95),
            tokens_5h: 80_000,
            tokens_7d: 2_400_000,
            exact: false,
            ..Default::default()
        };
        let view = describe_limits(BackendKind::Claude, "Claude Code", Some(&approx), 0.0);
        assert_eq!(view.pill.as_deref(), Some("Quota N/A"));
        assert_eq!(view.fraction, None);
        assert!(view.notice.is_none());
        assert!(!view.has_approx);
        assert!(view.tooltip.contains("5-hour window: N/A"));
    }

    #[test]
    fn kimi_uses_a_monthly_window_and_rejects_estimates() {
        let approximate = AgentLimits {
            pct_5h: Some(0.2),
            pct_7d: Some(0.4),
            ..Default::default()
        };
        let view = describe_limits(BackendKind::Kimi, "Kimi Code", Some(&approximate), 0.0);
        assert_eq!(view.pill.as_deref(), Some("Quota N/A"));
        assert!(view.tooltip.contains("Monthly window: N/A"));
        assert!(view.tooltip.contains("monthly, not a 7-day window"));

        let exact = AgentLimits {
            pct_7d: Some(0.4),
            exact: true,
            ..Default::default()
        };
        let view = describe_limits(BackendKind::Kimi, "Kimi Code", Some(&exact), 0.0);
        assert_eq!(view.pill.as_deref(), Some("5h N/A · monthly 40%"));
    }

    #[test]
    fn codex_limit_hit_produces_limit_notice() {
        let lim = AgentLimits {
            pct_5h: Some(1.0),
            pct_7d: Some(0.35),
            exact: true,
            limit_hit: true,
            limit_resets_at: Some(7_200_000.0),
            ..Default::default()
        };
        let view = describe_limits(BackendKind::Codex, "Codex", Some(&lim), 0.0);
        let notice = view.notice.as_ref().unwrap();
        assert_eq!(notice.level, UsageLevel::Limit);
        assert_eq!(notice.title, "Codex usage limit reached");
        assert!(notice.body.contains("in 2 h"));
        assert_eq!(view.fraction, Some(1.0));
    }

    #[test]
    fn agy_approx_estimate_marks_approx_and_calibrated() {
        let approx = AgentLimits {
            pct_5h: Some(0.18),
            pct_7d: Some(0.06),
            tokens_5h: 2_700_000,
            tokens_7d: 7_200_000,
            exact: false,
            calibrated: true,
            ..Default::default()
        };
        let view = describe_limits(BackendKind::Agy, "Antigravity", Some(&approx), 0.0);
        assert_eq!(view.pill.as_deref(), Some("5h ~18% · 7d ~6%"));
        assert!(view.has_approx);
        assert!(view.tooltip.contains("calibrated"));
    }
}
