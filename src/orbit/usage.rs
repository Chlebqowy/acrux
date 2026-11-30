#![allow(dead_code)]
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Debug, Clone, Default)]
pub struct WindowLimitStats {
    pub tokens_5h: u64,
    pub tokens_7d: u64,
    pub cap_5h: u64,
    pub cap_7d: u64,
    /// Optional provider-reported utilization (0.0..=1.0) if explicitly supplied.
    pub exact_pct_5h: Option<f64>,
    pub exact_pct_7d: Option<f64>,
    /// Human-readable local reset time when available.
    pub resets_5h: Option<String>,
    pub resets_7d: Option<String>,
}

impl WindowLimitStats {
    pub fn pct_5h(&self) -> f64 {
        if let Some(p) = self.exact_pct_5h {
            return p.clamp(0.0, 1.0);
        }
        if self.cap_5h == 0 {
            0.0
        } else {
            (self.tokens_5h as f64 / self.cap_5h as f64).clamp(0.0, 1.0)
        }
    }

    pub fn pct_7d(&self) -> f64 {
        if let Some(p) = self.exact_pct_7d {
            return p.clamp(0.0, 1.0);
        }
        if self.cap_7d == 0 {
            0.0
        } else {
            (self.tokens_7d as f64 / self.cap_7d as f64).clamp(0.0, 1.0)
        }
    }

    pub fn is_5h_exhausted(&self) -> bool {
        self.pct_5h() >= 0.995
    }

    pub fn is_7d_exhausted(&self) -> bool {
        self.pct_7d() >= 0.995
    }

    pub fn is_exhausted(&self) -> bool {
        self.is_5h_exhausted() || self.is_7d_exhausted()
    }
}

#[derive(Debug, Clone)]
pub struct LimitsSnapshot {
    pub agy: WindowLimitStats,
    pub claude: WindowLimitStats,
}

impl Default for LimitsSnapshot {
    fn default() -> Self {
        Self {
            agy: WindowLimitStats {
                tokens_5h: 0,
                tokens_7d: 0,
                cap_5h: 25_000_000,
                cap_7d: 200_000_000,
                exact_pct_5h: None,
                exact_pct_7d: None,
                resets_5h: None,
                resets_7d: None,
            },
            claude: WindowLimitStats {
                tokens_5h: 0,
                tokens_7d: 0,
                cap_5h: 19_200_000,
                cap_7d: 150_000_000,
                exact_pct_5h: None,
                exact_pct_7d: None,
                resets_5h: None,
                resets_7d: None,
            },
        }
    }
}

/// Scan local Antigravity and Claude Code transcript logs to estimate 5-hour and 7-day
/// utilization without calling undocumented third-party APIs. Runs on a blocking background thread.
pub fn scan_limits(
    agy_cap_5h: u64,
    agy_cap_7d: u64,
    claude_cap_5h: u64,
    claude_cap_7d: u64,
) -> LimitsSnapshot {
    let now = Utc::now();
    let cutoff_5h = now - Duration::hours(5);
    let cutoff_7d = now - Duration::days(7);

    let (agy_5h, agy_7d) = scan_agy_transcripts(cutoff_5h, cutoff_7d);
    let (claude_5h, claude_7d) = scan_claude_transcripts(cutoff_5h, cutoff_7d);

    LimitsSnapshot {
        agy: WindowLimitStats {
            tokens_5h: agy_5h,
            tokens_7d: agy_7d,
            cap_5h: agy_cap_5h.max(1),
            cap_7d: agy_cap_7d.max(1),
            exact_pct_5h: None,
            exact_pct_7d: None,
            resets_5h: None,
            resets_7d: None,
        },
        claude: WindowLimitStats {
            tokens_5h: claude_5h,
            tokens_7d: claude_7d,
            cap_5h: claude_cap_5h.max(1),
            cap_7d: claude_cap_7d.max(1),
            exact_pct_5h: None,
            exact_pct_7d: None,
            resets_5h: None,
            resets_7d: None,
        },
    }
}

fn scan_claude_transcripts(cutoff_5h: DateTime<Utc>, cutoff_7d: DateTime<Utc>) -> (u64, u64) {
    let Some(home) = dirs::home_dir() else {
        return (0, 0);
    };
    let root = home.join(".claude").join("projects");
    if !root.is_dir() {
        return (0, 0);
    }

    let mut files = Vec::new();
    collect_recent_jsonl(&root, &mut files, 7 * 86400);

    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut sum_5h = 0u64;
    let mut sum_7d = 0u64;

    for path in files {
        let Ok(f) = File::open(&path) else {
            continue;
        };
        let reader = BufReader::new(f);
        for line in reader.lines().map_while(Result::ok) {
            if !line.contains("\"usage\"") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let Some(ts_str) = v.get("timestamp").and_then(Value::as_str) else {
                continue;
            };
            let Ok(ts) = DateTime::parse_from_rfc3339(ts_str) else {
                continue;
            };
            let ts_utc = ts.with_timezone(&Utc);
            if ts_utc < cutoff_7d {
                continue;
            }
            if let Some(mid) = v.pointer("/message/id").and_then(Value::as_str)
                && !seen_ids.insert(mid.to_string()) {
                    continue;
                }
            let Some(u) = v.pointer("/message/usage") else {
                continue;
            };
            let inp = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            let out = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
            let cache_create = u
                .get("cache_creation_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            // Weight cache reads lightly (10%) like subscription quota metering
            let cache_read = u
                .get("cache_read_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                / 10;
            let weighted = inp + out + cache_create + cache_read;
            sum_7d = sum_7d.saturating_add(weighted);
            if ts_utc >= cutoff_5h {
                sum_5h = sum_5h.saturating_add(weighted);
            }
        }
    }

    (sum_5h, sum_7d)
}

fn scan_agy_transcripts(cutoff_5h: DateTime<Utc>, cutoff_7d: DateTime<Utc>) -> (u64, u64) {
    let Some(home) = dirs::home_dir() else {
        return (0, 0);
    };
    let root = home.join(".gemini").join("antigravity-cli").join("brain");
    let Ok(entries) = fs::read_dir(&root) else {
        return (0, 0);
    };

    let mut sum_5h = 0u64;
    let mut sum_7d = 0u64;

    for entry in entries.flatten() {
        let p = entry
            .path()
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        if !p.is_file() {
            continue;
        }
        if !is_modified_within(&p, 7 * 86400) {
            continue;
        }
        let Ok(f) = File::open(&p) else {
            continue;
        };
        let reader = BufReader::new(f);
        for line in reader.lines().map_while(Result::ok) {
            if !line.contains("PLANNER_RESPONSE") && !line.contains("output_tokens") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let ts_opt = v
                .get("created_at")
                .or_else(|| v.get("timestamp"))
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc));
            let Some(ts_utc) = ts_opt else {
                continue;
            };
            if ts_utc < cutoff_7d {
                continue;
            }
            let inp = find_u64(&v, "input_tokens");
            let out = find_u64(&v, "output_tokens");
            let cache_read = find_u64(&v, "cache_read_tokens") / 10;
            let weighted = inp + out + cache_read;
            sum_7d = sum_7d.saturating_add(weighted);
            if ts_utc >= cutoff_5h {
                sum_5h = sum_5h.saturating_add(weighted);
            }
        }
    }

    (sum_5h, sum_7d)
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

fn collect_recent_jsonl(dir: &PathBuf, out: &mut Vec<PathBuf>, max_age_secs: u64) {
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

fn is_modified_within(p: &PathBuf, max_age_secs: u64) -> bool {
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

    #[test]
    fn computes_window_percentages_locally() {
        let stats = WindowLimitStats {
            tokens_5h: 5_000_000,
            tokens_7d: 50_000_000,
            cap_5h: 20_000_000,
            cap_7d: 100_000_000,
            ..Default::default()
        };
        assert!((stats.pct_5h() - 0.25).abs() < 1e-6);
        assert!((stats.pct_7d() - 0.50).abs() < 1e-6);
        assert!(!stats.is_exhausted());
    }
}
