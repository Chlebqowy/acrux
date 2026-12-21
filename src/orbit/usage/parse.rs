//! Parsing helpers ported 1:1 from Orbit's `bridge/server.mjs`:
//! quota token weighting, limit error detection, reset-time extraction, and agy exhausted window parsing.

use chrono::{DateTime, Local, TimeZone};

/// Relative compute/quota weight for a model ID (1.0 = Pro / Sonnet baseline).
pub fn model_quota_weight(model: &str) -> f64 {
    let m = model.to_ascii_lowercase();
    if m.is_empty() {
        return 1.0;
    }
    if m.contains("opus") || m.contains("ultra") {
        return 3.5;
    }
    if m.contains("haiku")
        || m.contains("flash")
        || m.contains("mini")
        || m.contains("lite")
        || m.contains("hydrogen")
        || m.contains("helium")
    {
        return 0.35;
    }
    if m.contains("xhigh") || has_word(&m, "max") {
        return 1.25;
    }
    if m.contains("medium") {
        return 0.85;
    }
    if has_word(&m, "low") || m.contains("-low") {
        return 0.6;
    }
    1.0
}

/// Input-equivalent weighted tokens for quota estimation:
/// output tokens cost ~5x input, cache creation ~1.25x, cache reads ~0.1x, scaled by model tier.
pub fn weighted_tokens(input: u64, output: u64, cache_create: u64, cache_read: u64, model: &str) -> u64 {
    let base = (input as f64)
        + (output as f64) * 5.0
        + (cache_create as f64) * 1.25
        + (cache_read as f64) * 0.1;
    (base * model_quota_weight(model)).round().max(0.0) as u64
}

/// Mirrors `LIMIT_ERROR_RE` in `bridge/server.mjs`:
/// `/usage limit|limit reached|hit your (?:usage )?limit|rate.?limit(?:ed)?|quota|resource.?exhausted|too many requests|\b429\b|out of credits/i`
pub fn is_limit_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("usage limit")
        || lower.contains("limit reached")
        || lower.contains("hit your limit")
        || lower.contains("hit your usage limit")
        || lower.contains("rate limit")
        || lower.contains("rate-limit")
        || lower.contains("rate_limit")
        || lower.contains("ratelimit")
        || lower.contains("quota")
        || lower.contains("resource exhausted")
        || lower.contains("resource_exhausted")
        || lower.contains("resource-exhausted")
        || lower.contains("resourceexhausted")
        || lower.contains("too many requests")
        || lower.contains("out of credits")
        || has_word(&lower, "429")
}

/// Strips a trailing `|<epoch>` suffix (e.g. Claude's `|1741234567`) and returns the first line, capped to 200 chars.
pub fn clean_limit_message(text: &str) -> String {
    let stripped = strip_pipe_epoch(text);
    stripped
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(200)
        .collect()
}

fn strip_pipe_epoch(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'|' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let len = end - start;
            let boundary = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
            if (10..=13).contains(&len) && boundary {
                let mut out = String::with_capacity(text.len());
                out.push_str(&text[..i]);
                out.push_str(&text[end..]);
                return out;
            }
        }
        i += 1;
    }
    text.to_owned()
}

/// Best-effort reset time from a CLI's limit error text. Returns epoch ms or `None`.
/// Ported 1:1 from `parseResetTime` in `bridge/server.mjs`.
pub fn parse_reset_time(text: &str, now_ms: f64) -> Option<f64> {
    if let Some(ms) = parse_pipe_epoch(text) {
        return Some(ms);
    }
    if let Some(ms) = parse_iso_timestamp(text) {
        return Some(ms);
    }
    if let Some(ms) = parse_retry_seconds(text, now_ms) {
        return Some(ms);
    }
    if let Some(ms) = parse_relative_duration(text, now_ms) {
        return Some(ms);
    }
    parse_clock_time(text, now_ms)
}

fn parse_pipe_epoch(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'|' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let len = end - start;
            let boundary = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
            if (10..=13).contains(&len) && boundary {
                let n: f64 = text[start..end].parse().ok()?;
                return Some(if len == 13 { n } else { n * 1000.0 });
            }
        }
    }
    None
}

fn parse_iso_timestamp(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    for i in 0..bytes.len().saturating_sub(15) {
        if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            continue;
        }
        if bytes[i..i + 4].iter().all(u8::is_ascii_digit)
            && bytes[i + 4] == b'-'
            && bytes[i + 5..i + 7].iter().all(u8::is_ascii_digit)
            && bytes[i + 7] == b'-'
            && bytes[i + 8..i + 10].iter().all(u8::is_ascii_digit)
            && bytes[i + 10] == b'T'
            && bytes[i + 11..i + 13].iter().all(u8::is_ascii_digit)
            && bytes[i + 13] == b':'
            && bytes[i + 14..i + 16].iter().all(u8::is_ascii_digit)
        {
            let mut end = i + 16;
            while end < bytes.len() {
                let c = bytes[end];
                if c.is_ascii_digit() || matches!(c, b':' | b'.' | b'Z' | b'+' | b'-') {
                    end += 1;
                } else {
                    break;
                }
            }
            let candidate = text[i..end].trim_end_matches('.');
            if let Ok(dt) = DateTime::parse_from_rfc3339(candidate) {
                return Some(dt.timestamp_millis() as f64);
            }
            // Also try appending Z if seconds/tz were omitted.
            let with_tz = if candidate.len() == 16 {
                format!("{candidate}:00Z")
            } else {
                format!("{candidate}Z")
            };
            if let Ok(dt) = DateTime::parse_from_rfc3339(&with_tz) {
                return Some(dt.timestamp_millis() as f64);
            }
        }
    }
    None
}

fn parse_retry_seconds(text: &str, now_ms: f64) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while let Some(pos) = lower[i..].find("retry") {
        let mut p = i + pos + 5;
        if lower[p..].starts_with("delay") {
            p += 5;
        } else if lower[p..].starts_with(" after") {
            p += 6;
        }
        while p < bytes.len() && matches!(bytes[p], b' ' | b'\t' | b'"' | b'\'' | b':' | b'=') {
            p += 1;
        }
        let num_start = p;
        let mut seen_dot = false;
        while p < bytes.len() && (bytes[p].is_ascii_digit() || (!seen_dot && bytes[p] == b'.')) {
            if bytes[p] == b'.' {
                seen_dot = true;
            }
            p += 1;
        }
        if p > num_start {
            let num_str = &lower[num_start..p];
            let mut u = p;
            while u < bytes.len() && bytes[u].is_ascii_whitespace() {
                u += 1;
            }
            let rest = &lower[u..];
            let has_sec = ["seconds", "second", "secs", "sec", "s"].iter().any(|unit| {
                rest.starts_with(unit)
                    && !rest.as_bytes().get(unit.len()).is_some_and(u8::is_ascii_alphanumeric)
            });
            if has_sec
                && let Ok(secs) = num_str.parse::<f64>()
                && secs.is_finite()
                && secs > 0.0
            {
                let reset = now_ms + secs * 1000.0;
                if reset.is_finite() {
                    return Some(reset);
                }
            }
        }
        i = i + pos + 5;
    }
    None
}

fn parse_relative_duration(text: &str, now_ms: f64) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    let triggers = [
        "resets in ",
        "reset in ",
        "try again in ",
        "available again in ",
        "retry in ",
    ];
    for trig in triggers {
        let Some(pos) = lower.find(trig) else { continue };
        let mut rest = lower[pos + trig.len()..].trim_start();
        let mut total_ms = 0.0f64;
        loop {
            let trimmed = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
            let trimmed = trimmed
                .strip_prefix("and")
                .filter(|r| r.starts_with(char::is_whitespace))
                .map(str::trim_start)
                .unwrap_or(trimmed);
            let digits_end = trimmed.bytes().take_while(u8::is_ascii_digit).count();
            if digits_end == 0 {
                break;
            }
            let val: f64 = trimmed[..digits_end].parse().ok()?;
            let after_num = trimmed[digits_end..].trim_start();
            let unit_end = after_num.bytes().take_while(u8::is_ascii_alphabetic).count();
            let unit = &after_num[..unit_end];
            let mult = match unit {
                "d" | "day" | "days" => 86_400_000.0,
                "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000.0,
                "m" | "min" | "mins" | "minute" | "minutes" => 60_000.0,
                "s" | "sec" | "secs" | "second" | "seconds" => 1_000.0,
                _ => break,
            };
            total_ms += val * mult;
            rest = &after_num[unit_end..];
        }
        let reset = now_ms + total_ms;
        if total_ms > 0.0 && reset.is_finite() {
            return Some(reset);
        }
    }
    None
}

fn parse_clock_time(text: &str, now_ms: f64) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    for trig in ["resets at ", "reset at ", "resets ", "reset "] {
        let Some(pos) = lower.find(trig) else { continue };
        let rest = lower[pos + trig.len()..].trim_start();
        let h_end = rest.bytes().take_while(u8::is_ascii_digit).count();
        if h_end == 0 || h_end > 2 {
            continue;
        }
        let mut hour: u32 = rest[..h_end].parse().ok()?;
        if hour > 23 {
            continue;
        }
        let mut tail = &rest[h_end..];
        let mut min: u32 = 0;
        let mut has_min = false;
        if let Some(after_colon) = tail.strip_prefix(':') {
            let m_end = after_colon.bytes().take_while(u8::is_ascii_digit).count();
            if m_end == 2 {
                min = after_colon[..2].parse().ok()?;
                if min > 59 {
                    continue;
                }
                has_min = true;
                tail = &after_colon[2..];
            }
        }
        let tail_trim = tail.trim_start();
        let ampm = if tail_trim.starts_with("am")
            && !tail_trim.as_bytes().get(2).is_some_and(u8::is_ascii_alphanumeric)
        {
            Some(false)
        } else if tail_trim.starts_with("pm")
            && !tail_trim.as_bytes().get(2).is_some_and(u8::is_ascii_alphanumeric)
        {
            Some(true)
        } else {
            None
        };
        if !has_min && ampm.is_none() {
            continue;
        }
        if let Some(is_pm) = ampm {
            hour = (hour % 12) + if is_pm { 12 } else { 0 };
        }
        let now_dt = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(now_ms as i64)?
            .with_timezone(&Local);
        let date = now_dt.date_naive();
        let naive = date.and_hms_opt(hour, min, 0)?;
        let candidate = Local
            .from_local_datetime(&naive)
            .earliest()
            .or_else(|| Local.from_local_datetime(&naive).latest())?;
        let mut ms = candidate.timestamp_millis() as f64;
        if ms <= now_ms {
            ms += 86_400_000.0;
        }
        return Some(ms);
    }
    None
}

/// Which agy quota window a limit message says is exhausted (matches `server.mjs` lines 1740-1745).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgyExhausted {
    None,
    FiveHour,
    SevenDay,
    UnknownWindow,
}

pub fn agy_exhausted_window(message: &str) -> AgyExhausted {
    let lower = message.to_ascii_lowercase();
    let exhausted = lower.contains("usage limit reached")
        || lower.contains("usage limit exceeded")
        || lower.contains("hit your limit")
        || lower.contains("hit your usage limit")
        || lower.contains("out of credits")
        || ((lower.contains("quota"))
            && (lower.contains("exhausted") || lower.contains("exceeded") || lower.contains("reached")));
    if !exhausted {
        return AgyExhausted::None;
    }
    let short_window = contains_window_phrase(&lower, &["5h", "5 h", "5-h", "5_h", "5 hour", "5-hour", "5_hour", "five hour", "five-hour"]);
    let long_window = contains_window_phrase(&lower, &["7d", "7 d", "7-d", "7_d", "7 day", "7-day", "7_day", "seven day", "seven-day"])
        || has_word(&lower, "weekly");
    match (short_window, long_window) {
        (true, false) => AgyExhausted::FiveHour,
        (false, true) => AgyExhausted::SevenDay,
        _ => AgyExhausted::UnknownWindow,
    }
}

fn contains_window_phrase(lower: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| has_phrase(lower, p))
}

fn has_word(lower: &str, word: &str) -> bool {
    has_phrase(lower, word)
}

fn has_phrase(lower: &str, phrase: &str) -> bool {
    let bytes = lower.as_bytes();
    let plen = phrase.len();
    let mut start = 0;
    while let Some(idx) = lower[start..].find(phrase) {
        let pos = start + idx;
        let left_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
        let end = pos + plen;
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_weights_and_weighted_tokens_match_bridge() {
        assert_eq!(model_quota_weight("claude-opus-4-6"), 3.5);
        assert_eq!(model_quota_weight("gemini-4-hydrogen"), 0.35);
        assert_eq!(model_quota_weight("gemini-helium-xhigh"), 0.35);
        assert_eq!(model_quota_weight("claude-sonnet-4-6"), 1.0);
        assert_eq!(weighted_tokens(1000, 200, 400, 1000, "sonnet"), 2600);
    }

    #[test]
    fn limit_error_detection_and_reset_parsing() {
        assert!(is_limit_error("HTTP 429 Too Many Requests"));
        assert!(is_limit_error("You hit your usage limit for the 5-hour window"));
        assert!(!is_limit_error("Network connection reset by peer"));

        let now = 1_700_000_000_000.0;
        assert_eq!(parse_reset_time("Limit reached|1700003600", now), Some(1_700_003_600_000.0));
        assert_eq!(clean_limit_message("Limit reached|1700003600\nmore details"), "Limit reached");
        assert_eq!(
            parse_reset_time("Rate limited, retry after 45s", now),
            Some(now + 45_000.0)
        );
        assert_eq!(
            parse_reset_time("Quota exhausted, resets in 1h 30m", now),
            Some(now + 5_400_000.0)
        );
        let iso = parse_reset_time("Resets at 2026-12-05T18:27:05Z", now).unwrap();
        assert_eq!(iso, 1_796_495_225_000.0);
        assert_eq!(parse_reset_time("Resets at 2026-12-05T18:27:05Z.", now), Some(iso));
        assert_eq!(parse_reset_time(&format!("Resets in {}d", "9".repeat(400)), now), None);
        assert_eq!(parse_reset_time(&format!("Retry after {}s", "9".repeat(307)), now), None);
    }

    #[test]
    fn agy_exhausted_window_classifies_short_and_long() {
        assert_eq!(
            agy_exhausted_window("Usage limit reached for 5-hour window"),
            AgyExhausted::FiveHour
        );
        assert_eq!(
            agy_exhausted_window("Weekly quota exhausted"),
            AgyExhausted::SevenDay
        );
        assert_eq!(
            agy_exhausted_window("Usage limit reached"),
            AgyExhausted::UnknownWindow
        );
        assert_eq!(agy_exhausted_window("Temporary network error"), AgyExhausted::None);
    }
}
