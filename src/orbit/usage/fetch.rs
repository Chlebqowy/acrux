//! Live usage/quota fetching and persisted rate-window state, ported 1:1 from Orbit's
//! `bridge/server.mjs` (`scanUsageLimits`, `fetchAgyUsage`, `fetchClaudeOAuthUsage`,
//! `scanCodexRateLimits`, `noteClaudeRateLimit`, `noteLimitError`, `calibrateAgyCapOnLimit`).

use super::parse::{
    AgyExhausted, agy_exhausted_window, clean_limit_message, is_limit_error, parse_reset_time,
    weighted_tokens,
};
use super::{AgentLimits, LimitsSnapshot, now_ms};
use crate::orbit::backend::BackendKind;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

const AGY_DEFAULT_CAP_5H: u64 = 15_000_000;
const AGY_DEFAULT_CAP_7D: u64 = 120_000_000;
const CAP_MIN_5H: u64 = 500_000;
const CAP_MAX_5H: u64 = 500_000_000;
const CAP_MIN_7D: u64 = 2_000_000;
const CAP_MAX_7D: u64 = 2_000_000_000;

const FIVE_HOURS_MS: f64 = 5.0 * 3_600_000.0;
const SEVEN_DAYS_MS: f64 = 7.0 * 86_400_000.0;
const EXTERNAL_POLL_MS: f64 = 5.0 * 60_000.0;
const STALE_POLL_MS: f64 = 60_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowKind {
    FiveHour,
    SevenDay,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RateWindowEntry {
    pct: Option<f64>,
    resets_at: Option<f64>,
    at: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct BackendWindows {
    five_hour: Option<RateWindowEntry>,
    seven_day: Option<RateWindowEntry>,
    /// The last full reading had a weekly window and no 5-hour one.
    no_five_hour: bool,
}

impl BackendWindows {
    fn get(&self, kind: WindowKind) -> Option<&RateWindowEntry> {
        match kind {
            WindowKind::FiveHour => self.five_hour.as_ref(),
            WindowKind::SevenDay => self.seven_day.as_ref(),
        }
    }

    fn set(&mut self, kind: WindowKind, entry: RateWindowEntry) {
        match kind {
            WindowKind::FiveHour => {
                self.five_hour = Some(entry);
                self.no_five_hour = false;
            }
            WindowKind::SevenDay => self.seven_day = Some(entry),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LimitRecord {
    resets_at: Option<f64>,
    message: String,
    at: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CalibratedAgy {
    cap5h: Option<u64>,
    cap7d: Option<u64>,
    updated_at: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PersistedState {
    rate_windows: HashMap<String, BackendWindows>,
    limit_state: HashMap<String, Option<LimitRecord>>,
    calibrated_caps: HashMap<String, CalibratedAgy>,
}

/// Stateful per-agent usage tracker (lives on the background limits task in `core.rs`).
pub struct UsageTracker {
    agy_bin: String,
    agy_available: bool,
    state_path: PathBuf,
    rate_windows: HashMap<BackendKind, BackendWindows>,
    limit_state: HashMap<BackendKind, LimitRecord>,
    calibrated_agy: CalibratedAgy,
    claude_fetched_at: f64,
    agy_fetched_at: f64,
}

impl UsageTracker {
    pub fn new(agy_bin: String, agy_available: bool) -> Self {
        let state_path = crate::state_dir()
            .map(|d| d.join("usage-limits.json"))
            .unwrap_or_default();
        let mut tracker = Self {
            agy_bin,
            agy_available,
            state_path,
            rate_windows: HashMap::new(),
            limit_state: HashMap::new(),
            calibrated_agy: CalibratedAgy::default(),
            claude_fetched_at: 0.0,
            agy_fetched_at: 0.0,
        };
        tracker.load_state();
        tracker
    }

    fn load_state(&mut self) {
        let Ok(raw) = fs::read_to_string(&self.state_path) else {
            return;
        };
        let Ok(parsed) = serde_json::from_str::<PersistedState>(&raw) else {
            return;
        };
        let now = now_ms();
        for (name, bw) in parsed.rate_windows {
            let Some(backend) = backend_from_key(&name) else { continue };
            let mut clean = BackendWindows { no_five_hour: bw.no_five_hour, ..Default::default() };
            for (kind, entry, max_age) in [
                (WindowKind::FiveHour, bw.five_hour, FIVE_HOURS_MS),
                (WindowKind::SevenDay, bw.seven_day, SEVEN_DAYS_MS),
            ] {
                let Some(w) = entry else { continue };
                let resets_at = w.resets_at.filter(|r| r.is_finite() && *r > 0.0);
                if resets_at.is_some_and(|r| r <= now) {
                    continue;
                }
                if resets_at.is_none() && (!w.at.is_finite() || now - w.at > max_age) {
                    continue;
                }
                clean.set(
                    kind,
                    RateWindowEntry {
                        pct: w.pct.filter(|p| p.is_finite()).map(|p| p.clamp(0.0, 1.0)),
                        resets_at,
                        at: if w.at.is_finite() { w.at } else { now },
                    },
                );
            }
            self.rate_windows.insert(backend, clean);
        }
        for (name, rec) in parsed.limit_state {
            let Some(backend) = backend_from_key(&name) else { continue };
            let Some(l) = rec else { continue };
            let resets_at = l.resets_at.filter(|r| r.is_finite() && *r > 0.0);
            if resets_at.is_some_and(|r| r <= now) {
                continue;
            }
            if resets_at.is_none() && (!l.at.is_finite() || now - l.at > FIVE_HOURS_MS) {
                continue;
            }
            self.limit_state.insert(
                backend,
                LimitRecord {
                    resets_at,
                    message: l.message,
                    at: if l.at.is_finite() { l.at } else { now },
                },
            );
        }
        if let Some(cal) = parsed.calibrated_caps.get("agy") {
            if let Some(c5) = cal.cap5h.filter(|c| (CAP_MIN_5H..=CAP_MAX_5H).contains(c)) {
                self.calibrated_agy.cap5h = Some(c5);
            }
            if let Some(c7) = cal.cap7d.filter(|c| (CAP_MIN_7D..=CAP_MAX_7D).contains(c)) {
                self.calibrated_agy.cap7d = Some(c7);
            }
            self.calibrated_agy.updated_at = cal.updated_at.filter(|t| t.is_finite());
        }
    }

    fn save_state(&self) {
        if self.state_path.as_os_str().is_empty() {
            return;
        }
        let Some(parent) = self.state_path.parent() else { return };
        let _ = fs::create_dir_all(parent);
        let mut persisted = PersistedState::default();
        for (&backend, bw) in &self.rate_windows {
            persisted.rate_windows.insert(backend_key(backend).to_owned(), bw.clone());
        }
        for (&backend, lim) in &self.limit_state {
            persisted.limit_state.insert(backend_key(backend).to_owned(), Some(lim.clone()));
        }
        persisted
            .calibrated_caps
            .insert("agy".to_owned(), self.calibrated_agy.clone());
        let Ok(json) = serde_json::to_string_pretty(&persisted) else {
            return;
        };
        let tmp = self.state_path.with_extension("json.tmp");
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(&tmp, &self.state_path);
        }
    }

    fn note_rate_window(
        &mut self,
        backend: BackendKind,
        kind: WindowKind,
        pct: Option<f64>,
        resets_at: Option<f64>,
        only_raise: bool,
    ) {
        let now = now_ms();
        let entry = self.rate_windows.entry(backend).or_default();
        let prev = entry.get(kind).cloned().unwrap_or_default();
        let valid_reset = resets_at.filter(|r| r.is_finite() && *r > 0.0);
        let new_window = valid_reset
            .zip(prev.resets_at.filter(|r| r.is_finite()))
            .is_some_and(|(next, old)| next > old + 60_000.0);

        let next_pct = if let Some(p) = pct.filter(|v| v.is_finite()) {
            let clamped = p.clamp(0.0, 1.0);
            Some(if only_raise && !new_window {
                prev.pct.map_or(clamped, |old| old.max(clamped))
            } else {
                clamped
            })
        } else if new_window {
            None
        } else {
            prev.pct.filter(|v| v.is_finite())
        };

        entry.set(
            kind,
            RateWindowEntry {
                pct: next_pct,
                resets_at: valid_reset.or(prev.resets_at.filter(|r| r.is_finite() && *r > 0.0)),
                at: now,
            },
        );
        self.save_state();
    }

    /// Call after noting one source's full reading: a weekly window without a 5-hour one means
    /// the plan has no 5-hour limit.
    fn note_missing_5h(&mut self, backend: BackendKind, kinds: impl Iterator<Item = WindowKind>) {
        let kinds: Vec<_> = kinds.collect();
        if kinds.contains(&WindowKind::SevenDay) && !kinds.contains(&WindowKind::FiveHour) {
            let entry = self.rate_windows.entry(backend).or_default();
            entry.five_hour = None;
            entry.no_five_hour = true;
            self.save_state();
        }
    }

    /// Claude Code `rate_limit_event.rate_limit_info` (1:1 with `noteClaudeRateLimit`).
    pub fn note_claude_rate_limit(&mut self, info: &Value) {
        let Some(obj) = info.as_object() else { return };
        let rate_type = obj.get("rateLimitType").and_then(Value::as_str).unwrap_or("");
        let is_sub_bucket = rate_type.starts_with("seven_day_");
        let kind = if rate_type.starts_with("seven_day") {
            Some(WindowKind::SevenDay)
        } else if rate_type == "five_hour" {
            Some(WindowKind::FiveHour)
        } else {
            None
        };
        let status = obj.get("status").and_then(Value::as_str).unwrap_or("");
        let resets_at = obj
            .get("resetsAt")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|s| if s > 1e12 { s } else { s * 1000.0 });
        if let Some(kind) = kind {
            let pct = obj
                .get("utilization")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .or_else(|| (status == "rejected").then_some(1.0));
            self.note_rate_window(
                BackendKind::Claude,
                kind,
                pct,
                resets_at,
                is_sub_bucket && status != "rejected",
            );
        }
        let using_overage = obj.get("isUsingOverage").and_then(Value::as_bool).unwrap_or(false);
        if status == "rejected" && !using_overage {
            self.limit_state.insert(
                BackendKind::Claude,
                LimitRecord {
                    resets_at,
                    message: "Claude usage limit reached".to_owned(),
                    at: now_ms(),
                },
            );
            self.save_state();
        } else if matches!(status, "allowed" | "allowed_warning")
            && self.limit_state.remove(&BackendKind::Claude).is_some()
        {
            self.save_state();
        }
    }

    /// Marks an agent as limited when an error looks like a quota/rate-limit error.
    pub fn note_limit_error(&mut self, backend: BackendKind, text: &str) -> bool {
        if backend == BackendKind::Local || !is_limit_error(text) {
            return false;
        }
        let now = now_ms();
        let resets_at = parse_reset_time(text, now);
        self.limit_state.insert(
            backend,
            LimitRecord {
                resets_at,
                message: clean_limit_message(text),
                at: now,
            },
        );
        if backend == BackendKind::Agy {
            self.calibrate_agy_cap_on_limit(resets_at, now);
        }
        self.save_state();
        true
    }

    /// Clears a latched limit error for `backend` once a turn succeeds cleanly.
    pub fn clear_limit_error(&mut self, backend: BackendKind) -> bool {
        if self.limit_state.remove(&backend).is_some() {
            self.save_state();
            return true;
        }
        false
    }

    fn calibrate_agy_cap_on_limit(&mut self, resets_at: Option<f64>, now: f64) {
        let tok = scan_agy_transcripts(now - FIVE_HOURS_MS, now - SEVEN_DAYS_MS);
        let is_7d = resets_at.is_some_and(|r| r - now > 12.0 * 3_600_000.0);
        let blend = |prev: Option<u64>, observed: u64, lo: u64, hi: u64| -> u64 {
            let clamped = observed.clamp(lo, hi) as f64;
            match prev {
                Some(p) if p > 0 => ((p as f64) * 0.35 + clamped * 0.65).round() as u64,
                _ => clamped.round() as u64,
            }
        };
        if is_7d && tok.tokens_7d >= CAP_MIN_7D {
            self.calibrated_agy.cap7d =
                Some(blend(self.calibrated_agy.cap7d, tok.tokens_7d, CAP_MIN_7D, CAP_MAX_7D));
            self.calibrated_agy.updated_at = Some(now);
            self.save_state();
        } else if !is_7d && tok.tokens_5h >= CAP_MIN_5H {
            self.calibrated_agy.cap5h =
                Some(blend(self.calibrated_agy.cap5h, tok.tokens_5h, CAP_MIN_5H, CAP_MAX_5H));
            self.calibrated_agy.updated_at = Some(now);
            self.save_state();
        }
    }

    fn window_stale(&self, backend: BackendKind, now: f64) -> bool {
        let Some(bw) = self.rate_windows.get(&backend) else {
            return true;
        };
        let short = (!bw.no_five_hour).then_some(bw.five_hour.as_ref());
        short.into_iter().chain([bw.seven_day.as_ref()]).any(|w| {
            let Some(w) = w else { return true };
            let missing_pct = w.pct.is_none_or(|p| !p.is_finite());
            let expired = w.resets_at.is_some_and(|r| r.is_finite() && r <= now);
            missing_pct || expired
        })
    }

    fn note_codex(&mut self) {
        let readings = scan_codex_rate_limits();
        for &(kind, pct, resets_at) in &readings {
            self.note_rate_window(BackendKind::Codex, kind, Some(pct), resets_at, false);
        }
        self.note_missing_5h(BackendKind::Codex, readings.iter().map(|r| r.0));
    }

    /// Scans local transcripts, Codex rollouts, and (throttled) Claude OAuth + `agy usage --json`.
    /// Blocking; call from `tokio::task::spawn_blocking`.
    pub fn scan(&mut self, force: bool, agy_cap_5h_cfg: u64, agy_cap_7d_cfg: u64) -> LimitsSnapshot {
        let now = now_ms();
        let cutoff_5h = now - FIVE_HOURS_MS;
        let cutoff_7d = now - SEVEN_DAYS_MS;

        let agy_tok = scan_agy_transcripts(cutoff_5h, cutoff_7d);
        let claude_tok = scan_claude_transcripts(cutoff_5h, cutoff_7d);
        self.note_codex();

        let claude_due = force
            || now - self.claude_fetched_at >= EXTERNAL_POLL_MS
            || (self.window_stale(BackendKind::Claude, now) && now - self.claude_fetched_at >= STALE_POLL_MS);
        let agy_due = self.agy_available
            && (force
                || now - self.agy_fetched_at >= EXTERNAL_POLL_MS
                || (self.window_stale(BackendKind::Agy, now) && now - self.agy_fetched_at >= STALE_POLL_MS));

        // Run the two external fetches in parallel when both are due.
        let agy_bin = self.agy_bin.clone();
        let (claude_res, agy_res) = std::thread::scope(|s| {
            let c_handle = claude_due.then(|| s.spawn(fetch_claude_oauth_usage));
            let a_handle = agy_due.then(|| s.spawn(|| fetch_agy_usage(&agy_bin)));
            let c = c_handle.and_then(|h| h.join().ok()).unwrap_or_default();
            let a = a_handle.and_then(|h| h.join().ok()).unwrap_or_default();
            (c, a)
        });
        if claude_due {
            self.claude_fetched_at = now;
            for &(kind, pct, resets_at) in &claude_res {
                self.note_rate_window(BackendKind::Claude, kind, pct, resets_at, false);
            }
            self.note_missing_5h(BackendKind::Claude, claude_res.iter().map(|r| r.0));
        }
        if agy_due {
            self.agy_fetched_at = now;
            for &(kind, pct, resets_at) in &agy_res {
                self.note_rate_window(BackendKind::Agy, kind, Some(pct), resets_at, false);
            }
            self.note_missing_5h(BackendKind::Agy, agy_res.iter().map(|r| r.0));
        }

        self.build_snapshot(now, agy_tok, claude_tok, agy_cap_5h_cfg, agy_cap_7d_cfg)
    }

    /// Rebuilds the snapshot immediately from in-memory state + local transcripts (no external I/O).
    pub fn snapshot_fast(&mut self, agy_cap_5h_cfg: u64, agy_cap_7d_cfg: u64) -> LimitsSnapshot {
        let now = now_ms();
        let agy_tok = scan_agy_transcripts(now - FIVE_HOURS_MS, now - SEVEN_DAYS_MS);
        let claude_tok = scan_claude_transcripts(now - FIVE_HOURS_MS, now - SEVEN_DAYS_MS);
        self.note_codex();
        self.build_snapshot(now, agy_tok, claude_tok, agy_cap_5h_cfg, agy_cap_7d_cfg)
    }

    fn build_snapshot(
        &mut self,
        now: f64,
        agy_tok: TranscriptTokens,
        claude_tok: TranscriptTokens,
        agy_cap_5h_cfg: u64,
        agy_cap_7d_cfg: u64,
    ) -> LimitsSnapshot {
        // For agy, softly cap uncalibrated transcript estimates at 95% until calibrated or limited.
        let default_5h = if agy_cap_5h_cfg > 0 && agy_cap_5h_cfg != 25_000_000 {
            agy_cap_5h_cfg
        } else {
            AGY_DEFAULT_CAP_5H
        };
        let default_7d = if agy_cap_7d_cfg > 0 && agy_cap_7d_cfg != 200_000_000 {
            agy_cap_7d_cfg
        } else {
            AGY_DEFAULT_CAP_7D
        };
        let agy_cap_5h = self.calibrated_agy.cap5h.unwrap_or(default_5h).max(1);
        let agy_cap_7d = self.calibrated_agy.cap7d.unwrap_or(default_7d).max(1);
        let agy_soft_max = if self.limit_state.contains_key(&BackendKind::Agy) {
            1.0
        } else {
            0.95
        };
        let raw_5h = (agy_tok.tokens_5h as f64 / agy_cap_5h as f64).clamp(0.0, 1.0);
        let raw_7d = (agy_tok.tokens_7d as f64 / agy_cap_7d as f64).clamp(0.0, 1.0);
        let agy_pct_5h = if self.calibrated_agy.cap5h.is_some() {
            raw_5h
        } else {
            raw_5h.min(agy_soft_max)
        };
        let agy_pct_7d = if self.calibrated_agy.cap7d.is_some() {
            raw_7d
        } else {
            raw_7d.min(agy_soft_max)
        };

        let agy_calibrated = self.calibrated_agy.cap5h.is_some() || self.calibrated_agy.cap7d.is_some();
        let agy = self.build_backend(
            BackendKind::Agy,
            now,
            Some(agy_pct_5h),
            Some(agy_pct_7d),
            agy_tok.tokens_5h,
            agy_tok.tokens_7d,
            agy_calibrated,
        );
        // Claude and Codex quotas are never fabricated from local token counts:
        // report exact values when their CLIs/OAuth emit them, otherwise None (N/A in UI).
        let claude = self.build_backend(
            BackendKind::Claude,
            now,
            None,
            None,
            claude_tok.tokens_5h,
            claude_tok.tokens_7d,
            false,
        );
        let codex = self.build_backend(BackendKind::Codex, now, None, None, 0, 0, false);
        let kimi = self.build_backend(BackendKind::Kimi, now, None, None, 0, 0, false);

        LimitsSnapshot {
            agy,
            claude,
            codex,
            kimi,
            local: LimitsSnapshot::default().local,
            updated_at: now,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_backend(
        &mut self,
        backend: BackendKind,
        now: f64,
        est_5h: Option<f64>,
        est_7d: Option<f64>,
        tokens_5h: u64,
        tokens_7d: u64,
        calibrated: bool,
    ) -> AgentLimits {
        let mut cleared = false;
        if let Some(lim) = self.limit_state.get(&backend) {
            let expired = lim.resets_at.is_some_and(|r| r <= now)
                || (lim.resets_at.is_none() && now - lim.at > FIVE_HOURS_MS);
            if expired {
                self.limit_state.remove(&backend);
                cleared = true;
            }
        }
        if cleared {
            self.save_state();
        }

        let bw = self.rate_windows.get(&backend);
        // Codex only logs limits when it runs: a window whose reset has passed with no newer
        // reading has simply reset to 0%.
        let lapsed = |w: Option<&RateWindowEntry>| -> Option<RateWindowEntry> {
            let w = w?;
            if backend == BackendKind::Codex && w.resets_at.is_some_and(|r| r.is_finite() && r <= now) {
                Some(RateWindowEntry { pct: Some(0.0), resets_at: None, at: now })
            } else {
                Some(w.clone())
            }
        };
        let fresh_pct = |w: Option<&RateWindowEntry>, max_age: f64| -> Option<f64> {
            let w = w?;
            let p = w.pct.filter(|v| v.is_finite())?;
            let fresh = match w.resets_at.filter(|r| r.is_finite() && *r > 0.0) {
                Some(r) => r > now,
                None => w.at.is_finite() && now - w.at <= max_age,
            };
            fresh.then(|| p.clamp(0.0, 1.0))
        };
        let fresh_reset = |w: Option<&RateWindowEntry>| -> Option<f64> {
            w?.resets_at.filter(|r| r.is_finite() && *r > now)
        };

        let w5 = lapsed(bw.and_then(|b| b.five_hour.as_ref()));
        let w7 = lapsed(bw.and_then(|b| b.seven_day.as_ref()));
        let f5 = fresh_pct(w5.as_ref(), FIVE_HOURS_MS);
        let f7 = fresh_pct(w7.as_ref(), SEVEN_DAYS_MS);

        let lim = self.limit_state.get(&backend);
        let agy_ex = if backend == BackendKind::Agy {
            lim.map_or(AgyExhausted::None, |l| agy_exhausted_window(&l.message))
        } else {
            AgyExhausted::None
        };
        let full_5h = agy_ex == AgyExhausted::FiveHour;
        let full_7d = agy_ex == AgyExhausted::SevenDay;
        let unknown_window = agy_ex == AgyExhausted::UnknownWindow;

        let no_5h = !full_5h && bw.is_some_and(|b| b.no_five_hour);
        let pct_5h = if full_5h {
            Some(1.0)
        } else if no_5h {
            None
        } else {
            f5.or(if unknown_window { None } else { est_5h.map(|v| v.clamp(0.0, 1.0)) })
        };
        let pct_7d = if full_7d {
            Some(1.0)
        } else {
            f7.or(if unknown_window { None } else { est_7d.map(|v| v.clamp(0.0, 1.0)) })
        };
        let exact_5h = full_5h || f5.is_some();
        let exact_7d = full_7d || f7.is_some();
        let has_approx = (pct_5h.is_some() && !exact_5h) || (pct_7d.is_some() && !exact_7d);

        AgentLimits {
            pct_5h,
            pct_7d,
            tokens_5h,
            tokens_7d,
            exact: !has_approx && (exact_5h || exact_7d),
            exact_5h: Some(exact_5h),
            exact_7d: Some(exact_7d),
            calibrated,
            resets_5h_at: fresh_reset(bw.and_then(|b| b.five_hour.as_ref())),
            resets_7d_at: fresh_reset(bw.and_then(|b| b.seven_day.as_ref())),
            limit_hit: lim.is_some(),
            limit_resets_at: lim.and_then(|l| l.resets_at),
            limit_message: lim.map(|l| l.message.clone()).filter(|m| !m.is_empty()),
            no_limits: false,
            no_5h,
        }
    }
}

fn backend_key(backend: BackendKind) -> &'static str {
    match backend {
        BackendKind::Agy => "agy",
        BackendKind::Claude => "claude",
        BackendKind::Codex => "codex",
        BackendKind::Kimi => "kimi",
        BackendKind::Local => "local",
    }
}

fn backend_from_key(s: &str) -> Option<BackendKind> {
    match s {
        "agy" => Some(BackendKind::Agy),
        "claude" => Some(BackendKind::Claude),
        "codex" => Some(BackendKind::Codex),
        "kimi" => Some(BackendKind::Kimi),
        "local" => Some(BackendKind::Local),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct TranscriptTokens {
    tokens_5h: u64,
    tokens_7d: u64,
}

/// Scans `~/.claude/projects/**/*.jsonl` (deduped by `message.id`, weighted tokens).
fn scan_claude_transcripts(cutoff_5h: f64, cutoff_7d: f64) -> TranscriptTokens {
    let Some(home) = crate::storage::home() else {
        return TranscriptTokens::default();
    };
    let root = home.join(".claude").join("projects");
    if !root.is_dir() {
        return TranscriptTokens::default();
    }
    let mut files = Vec::new();
    collect_recent_jsonl(&root, &mut files, 7 * 86_400);

    let mut by_id: HashMap<String, (u64, f64)> = HashMap::new();
    let mut loose_5h = 0u64;
    let mut loose_7d = 0u64;

    for path in files {
        let Ok(f) = File::open(&path) else { continue };
        let reader = BufReader::new(f);
        for line in reader.lines().map_while(Result::ok) {
            if !line.contains("\"usage\"") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let model = v.pointer("/message/model").and_then(Value::as_str).unwrap_or("");
            if model == "<synthetic>" {
                continue;
            }
            let Some(ts_ms) = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(parse_rfc3339_ms)
            else {
                continue;
            };
            if ts_ms < cutoff_7d {
                continue;
            }
            let Some(u) = v.pointer("/message/usage") else {
                continue;
            };
            let w = weighted_tokens(
                u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
                u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
                u.get("cache_creation_input_tokens").and_then(Value::as_u64).unwrap_or(0),
                u.get("cache_read_input_tokens").and_then(Value::as_u64).unwrap_or(0),
                model,
            );
            if w == 0 {
                continue;
            }
            if let Some(mid) = v.pointer("/message/id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                match by_id.get_mut(mid) {
                    Some(prev) if w > prev.0 || (w == prev.0 && ts_ms > prev.1) => {
                        *prev = (w, ts_ms);
                    }
                    None => {
                        by_id.insert(mid.to_owned(), (w, ts_ms));
                    }
                    _ => {}
                }
            } else {
                loose_7d = loose_7d.saturating_add(w);
                if ts_ms >= cutoff_5h {
                    loose_5h = loose_5h.saturating_add(w);
                }
            }
        }
    }

    let mut sum_5h = loose_5h;
    let mut sum_7d = loose_7d;
    for (w, ts_ms) in by_id.into_values() {
        sum_7d = sum_7d.saturating_add(w);
        if ts_ms >= cutoff_5h {
            sum_5h = sum_5h.saturating_add(w);
        }
    }
    TranscriptTokens { tokens_5h: sum_5h, tokens_7d: sum_7d }
}

/// Scans `~/.gemini/antigravity-cli/brain/*/.system_generated/logs/transcript.jsonl`.
fn scan_agy_transcripts(cutoff_5h: f64, cutoff_7d: f64) -> TranscriptTokens {
    let Some(home) = crate::storage::home() else {
        return TranscriptTokens::default();
    };
    let root = home.join(".gemini").join("antigravity-cli").join("brain");
    let Ok(entries) = fs::read_dir(&root) else {
        return TranscriptTokens::default();
    };
    let mut sum_5h = 0u64;
    let mut sum_7d = 0u64;

    for entry in entries.flatten() {
        let p = entry
            .path()
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        if !p.is_file() || !is_modified_within(&p, 7 * 86_400) {
            continue;
        }
        let Ok(f) = File::open(&p) else { continue };
        let reader = BufReader::new(f);
        let mut by_step: HashMap<i64, (u64, f64)> = HashMap::new();
        let mut loose: Vec<(u64, f64)> = Vec::new();
        for line in reader.lines().map_while(Result::ok) {
            if !line.contains("PLANNER_RESPONSE") && !line.contains("output_tokens") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let Some(ts_ms) = v
                .get("created_at")
                .or_else(|| v.get("timestamp"))
                .and_then(Value::as_str)
                .and_then(parse_rfc3339_ms)
            else {
                continue;
            };
            if ts_ms < cutoff_7d {
                continue;
            }
            let inp = v.get("input_tokens").and_then(Value::as_u64).unwrap_or_else(|| find_u64(&v, "input_tokens"));
            let out = v.get("output_tokens").and_then(Value::as_u64).unwrap_or_else(|| find_u64(&v, "output_tokens"));
            let cache_create = v
                .get("cache_creation_tokens")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| find_u64(&v, "cache_creation_tokens"));
            let cache_read = v
                .get("cache_read_tokens")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| find_u64(&v, "cache_read_tokens"));
            let model = v.get("model").and_then(Value::as_str).unwrap_or("");
            let w = weighted_tokens(inp, out, cache_create, cache_read, model);
            if w == 0 {
                continue;
            }
            if let Some(step) = v.get("step_index").and_then(Value::as_i64) {
                match by_step.get_mut(&step) {
                    Some(prev) if w > prev.0 => *prev = (w, ts_ms),
                    None => {
                        by_step.insert(step, (w, ts_ms));
                    }
                    _ => {}
                }
            } else {
                loose.push((w, ts_ms));
            }
        }
        for (w, ts_ms) in by_step.into_values().chain(loose) {
            sum_7d = sum_7d.saturating_add(w);
            if ts_ms >= cutoff_5h {
                sum_5h = sum_5h.saturating_add(w);
            }
        }
    }
    TranscriptTokens { tokens_5h: sum_5h, tokens_7d: sum_7d }
}

/// Latest Codex rate-limit snapshot from `~/.codex/sessions/**/*.jsonl`
/// (ported 1:1 from `scanCodexRateLimits` in `bridge/server.mjs`).
fn scan_codex_rate_limits() -> Vec<(WindowKind, f64, Option<f64>)> {
    let Some(home) = std::env::var_os("CODEX_HOME").map(PathBuf::from)
        .filter(|p| p.is_absolute()).or_else(|| crate::storage::home().map(|p| p.join(".codex"))) else {
        return Vec::new();
    };
    let root = home.join("sessions");
    if !root.is_dir() {
        return Vec::new();
    }
    let mut files = Vec::new();
    collect_recent_jsonl(&root, &mut files, 8 * 86_400);
    files.sort_by(|a, b| {
        let ma = fs::metadata(a).and_then(|m| m.modified()).ok();
        let mb = fs::metadata(b).and_then(|m| m.modified()).ok();
        mb.cmp(&ma)
    });
    for file in files.into_iter().take(6) {
        let Ok(raw) = fs::read_to_string(&file) else {
            continue;
        };
        let parsed = parse_codex_rollout_rate_limits(&raw);
        if !parsed.is_empty() {
            return parsed;
        }
    }
    Vec::new()
}

fn parse_codex_rollout_rate_limits(raw: &str) -> Vec<(WindowKind, f64, Option<f64>)> {
    for line in raw.lines().rev() {
        if !line.contains("rate_limits") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(rl) = v
            .pointer("/payload/rate_limits")
            .or_else(|| v.get("rate_limits"))
            .or_else(|| v.pointer("/msg/rate_limits"))
            .and_then(Value::as_object)
        else {
            continue;
        };
        let line_ts = v
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_ms)
            .unwrap_or_else(now_ms);
        let mut out = Vec::new();
        for key in ["primary", "secondary"] {
            let Some(w) = rl.get(key).and_then(Value::as_object) else {
                continue;
            };
            let Some(used_pct) = w.get("used_percent").and_then(Value::as_f64).filter(|n| n.is_finite()) else {
                continue;
            };
            let minutes = w.get("window_minutes").and_then(Value::as_f64).unwrap_or(0.0);
            let kind = if minutes > 0.0 && minutes <= 24.0 * 60.0 {
                WindowKind::FiveHour
            } else {
                WindowKind::SevenDay
            };
            let resets_at = if let Some(ra) = w.get("resets_at").and_then(Value::as_f64).filter(|n| n.is_finite()) {
                Some(if ra > 1e12 { ra } else { ra * 1000.0 })
            } else {
                w.get("resets_in_seconds")
                    .and_then(Value::as_f64)
                    .filter(|n| n.is_finite())
                    .map(|secs| line_ts + secs * 1000.0)
            };
            out.push((kind, (used_pct / 100.0).clamp(0.0, 1.0), resets_at));
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

/// Exact agy quota from `agy usage --json` (1:1 with `fetchAgyUsage` in `bridge/server.mjs`).
fn fetch_agy_usage(agy_bin: &str) -> Vec<(WindowKind, f64, Option<f64>)> {
    let mut cmd = agy_command(agy_bin);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    hide_window(&mut cmd);
    let Ok(mut child) = cmd.spawn() else {
        return Vec::new();
    };
    let Some(stdout) = run_with_timeout(&mut child, Duration::from_secs(40)) else {
        return Vec::new();
    };
    parse_agy_usage_json(&stdout)
}

fn agy_command(agy_bin: &str) -> Command {
    #[cfg(windows)]
    {
        let lower = agy_bin.to_ascii_lowercase();
        if lower.ends_with(".cmd") || lower.ends_with(".bat") {
            let mut cmd = Command::new("cmd");
            cmd.args(["/C", agy_bin, "usage", "--json"]);
            return cmd;
        }
    }
    let mut cmd = Command::new(agy_bin);
    cmd.args(["usage", "--json"]);
    cmd
}

fn parse_agy_usage_json(stdout: &str) -> Vec<(WindowKind, f64, Option<f64>)> {
    let v = serde_json::from_str::<Value>(stdout.trim())
        .ok()
        .or_else(|| {
            stdout
                .lines()
                .find(|l| l.trim_start().starts_with('{'))
                .and_then(|l| serde_json::from_str::<Value>(l).ok())
        });
    let Some(v) = v else {
        return Vec::new();
    };
    let Some(groups) = v.pointer("/command/data/groups").and_then(Value::as_array) else {
        return Vec::new();
    };
    // Several model groups have their own quota; show the most-used one per window.
    let mut best_5h: Option<(f64, Option<f64>)> = None;
    let mut best_7d: Option<(f64, Option<f64>)> = None;
    for g in groups {
        let Some(buckets) = g.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for b in buckets {
            // A disabled bucket doesn't apply right now (it reports itself as untouched).
            if b.get("disabled").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let Some(window) = b.get("window").and_then(Value::as_str) else {
                continue;
            };
            let Some(rem) = b
                .get("remaining_fraction")
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
            else {
                continue;
            };
            let used = (1.0 - rem).clamp(0.0, 1.0);
            let reset = b
                .get("reset_time")
                .and_then(Value::as_str)
                .and_then(parse_rfc3339_ms)
                .filter(|t| *t > 0.0);
            let slot = match window {
                "5h" => &mut best_5h,
                "weekly" => &mut best_7d,
                _ => continue,
            };
            if slot.is_none_or(|(prev, _)| used > prev) {
                *slot = Some((used, reset));
            }
        }
    }
    let mut out = Vec::new();
    if let Some((used, reset)) = best_5h {
        out.push((WindowKind::FiveHour, used, reset));
    }
    if let Some((used, reset)) = best_7d {
        out.push((WindowKind::SevenDay, used, reset));
    }
    out
}

/// Polls Claude Code's OAuth usage endpoint with the CLI's own credentials
/// (1:1 with `fetchClaudeOAuthUsage` in `bridge/server.mjs`).
fn fetch_claude_oauth_usage() -> Vec<(WindowKind, Option<f64>, Option<f64>)> {
    let Some(token) = read_claude_oauth_token() else {
        return Vec::new();
    };
    let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = Command::new(curl_bin);
    // Pass Authorization via stdin config (`-K -`) so the token never appears in argv.
    cmd.args([
        "-sS",
        "--fail",
        "--max-time",
        "15",
        "-K",
        "-",
        "https://api.anthropic.com/api/oauth/usage",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    hide_window(&mut cmd);
    let Ok(mut child) = cmd.spawn() else {
        return Vec::new();
    };
    if let Some(mut stdin) = child.stdin.take() {
        let escaped = token.replace('\\', "\\\\").replace('"', "\\\"");
        let cfg = format!(
            "header = \"Authorization: Bearer {escaped}\"\nheader = \"anthropic-beta: oauth-2025-04-20\"\n"
        );
        let _ = stdin.write_all(cfg.as_bytes());
    }
    let Some(stdout) = run_with_timeout(&mut child, Duration::from_secs(18)) else {
        return Vec::new();
    };
    parse_claude_oauth_json(&stdout)
}

fn read_claude_oauth_token() -> Option<String> {
    let cfg_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| crate::storage::home().map(|h| h.join(".claude")))?;
    let raw = fs::read_to_string(cfg_dir.join(".credentials.json")).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    v.pointer("/claudeAiOauth/accessToken")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn parse_claude_oauth_json(body: &str) -> Vec<(WindowKind, Option<f64>, Option<f64>)> {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (key, kind) in [("five_hour", WindowKind::FiveHour), ("seven_day", WindowKind::SevenDay)] {
        let Some(w) = v.get(key).and_then(Value::as_object) else {
            continue;
        };
        let u = w
            .get("utilization_precise")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .or_else(|| w.get("utilization").and_then(Value::as_f64).filter(|n| n.is_finite()));
        let pct = u.map(|n| (n / 100.0).clamp(0.0, 1.0));
        let reset = w
            .get("resets_at")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_ms);
        out.push((kind, pct, reset));
    }
    out
}

fn run_with_timeout(child: &mut std::process::Child, timeout: Duration) -> Option<String> {
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = std::io::Read::read_to_string(&mut BufReader::new(stdout), &mut buf);
        buf
    });
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let text = reader.join().ok()?;
                return status.success().then_some(text);
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = reader.join();
                return None;
            }
        }
    }
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        std::os::windows::process::CommandExt::creation_flags(cmd, 0x0800_0000);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

fn parse_rfc3339_ms(s: &str) -> Option<f64> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc).timestamp_millis() as f64)
}

fn find_u64(v: &Value, key: &str) -> u64 {
    if let Some(n) = v.get(key).and_then(Value::as_u64) {
        return n;
    }
    if let Some(obj) = v.as_object() {
        for val in obj.values() {
            if val.is_object() {
                let n = find_u64(val, key);
                if n > 0 {
                    return n;
                }
            }
        }
    }
    0
}

fn collect_recent_jsonl(dir: &Path, out: &mut Vec<PathBuf>, max_age_secs: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_recent_jsonl(&p, out, max_age_secs);
        } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl")
            && is_modified_within(&p, max_age_secs)
        {
            out.push(p);
        }
    }
}

fn is_modified_within(p: &Path, max_age_secs: u64) -> bool {
    let Ok(meta) = fs::metadata(p) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    let Ok(elapsed) = SystemTime::now().duration_since(mtime) else {
        return true;
    };
    elapsed.as_secs() <= max_age_secs
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_agy_usage_json_taking_most_used_group() {
        let sample = r#"{"command":{"data":{"groups":[
            {"name":"Gemini","buckets":[
                {"window":"weekly","remaining_fraction":0.13,"reset_time":"2026-12-09T08:24:05Z"},
                {"window":"5h","remaining_fraction":0.91,"reset_time":"2026-12-05T18:27:05Z"}
            ]},
            {"name":"3P","buckets":[
                {"window":"weekly","remaining_fraction":1.0,"reset_time":"1970-01-01T00:00:00Z"},
                {"window":"5h","remaining_fraction":0.60,"reset_time":"2026-12-05T19:00:00Z"}
            ]}
        ]}}}"#;
        let parsed = parse_agy_usage_json(sample);
        assert_eq!(parsed.len(), 2);
        let (k5, p5, r5) = parsed[0];
        assert_eq!(k5, WindowKind::FiveHour);
        assert!((p5 - 0.40).abs() < 1e-6);
        assert!(r5.is_some());
        let (k7, p7, r7) = parsed[1];
        assert_eq!(k7, WindowKind::SevenDay);
        assert!((p7 - 0.87).abs() < 1e-6);
        assert!(r7.is_some());
    }

    #[test]
    fn parses_claude_oauth_usage_json() {
        let sample = r#"{"five_hour":{"utilization":42,"utilization_precise":42.5,"resets_at":"2026-12-05T19:00:00Z"},"seven_day":{"utilization":15,"resets_at":"2026-12-10T00:00:00Z"}}"#;
        let parsed = parse_claude_oauth_json(sample);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, WindowKind::FiveHour);
        assert!((parsed[0].1.unwrap() - 0.425).abs() < 1e-6);
        assert!(parsed[0].2.is_some());
        assert_eq!(parsed[1].0, WindowKind::SevenDay);
        assert!((parsed[1].1.unwrap() - 0.15).abs() < 1e-6);
    }

    #[test]
    fn parses_codex_rollout_rate_limits_from_latest_line() {
        let raw = r#"{"timestamp":"2026-12-05T10:00:00Z","payload":{"rate_limits":{"primary":{"used_percent":12,"window_minutes":300,"resets_at":1796500000}}}}
{"timestamp":"2026-12-05T11:00:00Z","payload":{"rate_limits":{"primary":{"used_percent":38,"window_minutes":300,"resets_at":1796503600},"secondary":{"used_percent":21,"window_minutes":10080,"resets_at":1797000000}}}}"#;
        let parsed = parse_codex_rollout_rate_limits(raw);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, WindowKind::FiveHour);
        assert!((parsed[0].1 - 0.38).abs() < 1e-6);
        assert_eq!(parsed[0].2, Some(1_796_503_600_000.0));
        assert_eq!(parsed[1].0, WindowKind::SevenDay);
        assert!((parsed[1].1 - 0.21).abs() < 1e-6);
    }

    #[test]
    fn claude_rate_limit_event_updates_windows_and_limit_state() {
        let mut tracker = UsageTracker {
            agy_bin: "agy".into(),
            agy_available: false,
            state_path: PathBuf::new(),
            rate_windows: HashMap::new(),
            limit_state: HashMap::new(),
            calibrated_agy: CalibratedAgy::default(),
            claude_fetched_at: 0.0,
            agy_fetched_at: 0.0,
        };
        let future_sec = (now_ms() / 1000.0) + 3600.0;
        tracker.note_claude_rate_limit(&json!({
            "rateLimitType": "five_hour",
            "utilization": 0.94,
            "resetsAt": future_sec,
            "status": "allowed_warning"
        }));
        let snap = tracker.build_snapshot(now_ms(), TranscriptTokens::default(), TranscriptTokens::default(), 0, 0);
        assert!((snap.claude.pct_5h.unwrap() - 0.94).abs() < 1e-6);
        assert!(snap.claude.is_5h_exact());
        assert!(!snap.claude.limit_hit);

        tracker.note_claude_rate_limit(&json!({
            "rateLimitType": "five_hour",
            "resetsAt": future_sec,
            "status": "rejected",
            "isUsingOverage": false
        }));
        let snap2 = tracker.build_snapshot(now_ms(), TranscriptTokens::default(), TranscriptTokens::default(), 0, 0);
        assert!(snap2.claude.limit_hit);
        assert_eq!(snap2.claude.pct_5h, Some(1.0));
    }

    #[test]
    fn codex_lapsed_window_resets_to_zero() {
        let mut tracker = UsageTracker {
            agy_bin: "agy".into(),
            agy_available: false,
            state_path: PathBuf::new(),
            rate_windows: HashMap::new(),
            limit_state: HashMap::new(),
            calibrated_agy: CalibratedAgy::default(),
            claude_fetched_at: 0.0,
            agy_fetched_at: 0.0,
        };
        let past = now_ms() - 60_000.0;
        tracker.note_rate_window(BackendKind::Codex, WindowKind::FiveHour, Some(0.85), Some(past), false);
        let snap = tracker.build_snapshot(now_ms(), TranscriptTokens::default(), TranscriptTokens::default(), 0, 0);
        assert_eq!(snap.codex.pct_5h, Some(0.0));
        assert!(snap.codex.is_5h_exact());
    }

    #[test]
    fn empty_profile_has_no_codex_rate_windows() {
        if crate::test_profile::isolated(|cmd, home| { cmd.env("PATH", home); }) { return; }
        assert!(scan_codex_rate_limits().is_empty());
        let snapshot = UsageTracker::new("agy".into(), true).scan(true, 0, 0);
        assert!(snapshot.codex.pct_5h.is_none());
        assert!(snapshot.codex.pct_7d.is_none());
    }

    #[test]
    fn live_scan_smoke() {
        if std::env::var_os("ACRUX_LIVE_USAGE").is_none()
            && crate::test_profile::isolated(|cmd, home| {
                let dir = home.join(".codex/sessions");
                fs::create_dir_all(&dir).unwrap();
                let reset = (now_ms() / 1000.0) as u64 + 3600;
                let sample = json!({"timestamp":chrono::Utc::now().to_rfc3339(),"payload":{"rate_limits":{
                    "primary":{"used_percent":38,"window_minutes":300,"resets_at":reset},
                    "secondary":{"used_percent":21,"window_minutes":10080,"resets_at":reset}
                }}});
                fs::write(dir.join("rollout-sample.jsonl"), sample.to_string()).unwrap();
                cmd.env("PATH", home);
            })
        {
            return;
        }
        let mut tracker = UsageTracker::new("agy".into(), true);
        let snap = tracker.scan(true, 0, 0);
        assert!(snap.updated_at > 0.0);
        if std::env::var_os("ACRUX_LIVE_USAGE").is_none() {
            assert_eq!(snap.codex.pct_5h, Some(0.38));
            assert_eq!(snap.codex.pct_7d, Some(0.21));
            assert!(snap.codex.is_5h_exact());
        }
        for agent in [&snap.agy, &snap.claude, &snap.codex] {
            for pct in [agent.pct_5h, agent.pct_7d].into_iter().flatten() {
                assert!(pct.is_finite() && pct >= 0.0);
            }
        }
        println!("AGY:    {:?}", snap.agy);
        println!("CLAUDE: {:?}", snap.claude);
        println!("CODEX:  {:?}", snap.codex);
    }
}
