//! Live usage of one conversation: tokens in / out, cache reads, how full the context window is,
//! streaming speed and what the last turn cost. The exact counts come from the transcript the
//! agent's own CLI keeps ([`Transcript`] reads what was appended since the last look); between
//! two looks `AppState` adds its own estimates. The wording is Orbit mobile's (`usage.rs`,
//! `describe_usage`).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use super::acp::AcpEvent;
use super::backend::{BackendKind, ResumeMode};
use super::history;
use super::state::AppState;
use super::usage::format_tokens;
use crate::telemetry::data::{Call, Usage, codex::Counters};

/// Everything known about a conversation's usage; zero or `None` means not known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionUsage {
    /// Prompt tokens that weren't read from the cache, over the whole conversation.
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub turns: u32,
    /// Prompt of the last call. The sum over a turn says nothing about how full the window is.
    pub context_tokens: u64,
    pub context_window: u64,
    pub model: String,
    /// The last turn at list prices (its subagents not included).
    pub turn_cost: Option<f64>,
    pub tokens_per_sec: Option<f32>,
}

/// The window of `model` when neither the agent nor its transcript says; 0 when unknown.
pub fn context_window(backend: BackendKind, model: &str) -> u64 {
    let model = model.to_ascii_lowercase();
    match backend {
        BackendKind::Claude => {
            let small = ["haiku-4", "sonnet-4-5", "sonnet-4-2", "opus-4-5", "opus-4-1", "opus-4-2", "claude-3"];
            if !model.contains("[1m]") && small.iter().any(|old| model.contains(old)) { 200_000 } else { 1_000_000 }
        }
        BackendKind::Agy if model.contains("gemini") => 1_000_000,
        BackendKind::Agy if model.contains("claude") => 200_000,
        _ => 0,
    }
}

/// Reads one conversation's transcript, only ever the part appended since the last [`Self::read`].
pub struct Transcript {
    backend: BackendKind,
    id: String,
    path: Option<PathBuf>,
    offset: u64,
    /// Claude repeats a response's usage on every content block, agy can repeat a step.
    calls: HashMap<String, Call>,
    codex_total: Counters,
    /// Cost of the running turn; `None` once it used a model without a known price.
    turn_cost: Option<f64>,
    usage: SessionUsage,
}

impl Transcript {
    pub fn new(backend: BackendKind, id: &str) -> Self {
        Self {
            backend,
            id: id.to_owned(),
            path: None,
            offset: 0,
            calls: HashMap::new(),
            codex_total: Counters::default(),
            turn_cost: Some(0.0),
            usage: SessionUsage::default(),
        }
    }

    pub fn is_for(&self, backend: BackendKind, id: &str) -> bool {
        self.backend == backend && self.id == id
    }

    /// The usage so far and whether it changed; `None` while the agent has counted nothing yet.
    pub fn read(&mut self) -> Option<(SessionUsage, bool)> {
        if self.path.is_none() {
            self.path = history::transcript_path(self.backend, &self.id);
        }
        let mut file = std::fs::File::open(self.path.as_ref()?).ok()?;
        if file.metadata().ok()?.len() < self.offset {
            // Rewritten by the agent: start over.
            *self = Self { path: self.path.take(), ..Self::new(self.backend, &self.id) };
        }
        let before = self.usage.clone();
        file.seek(SeekFrom::Start(self.offset)).ok()?;
        let mut reader = BufReader::new(file);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            // The agent is still writing this line; it is read whole next time.
            if line.last() != Some(&b'\n') {
                break;
            }
            self.offset += line.len() as u64;
            if let Ok(row) = serde_json::from_slice::<Value>(&line) {
                self.row(&row);
            }
            line.clear();
        }
        (self.usage.context_tokens > 0).then(|| (self.usage.clone(), self.usage != before))
    }

    fn row(&mut self, row: &Value) {
        match self.backend {
            BackendKind::Claude => self.claude_row(row),
            BackendKind::Codex => self.codex_row(row),
            BackendKind::Agy => self.agy_row(row),
            BackendKind::Local | BackendKind::Kimi => {}
        }
    }

    fn claude_row(&mut self, row: &Value) {
        if row["isSidechain"] == true {
            return;
        }
        let message = &row["message"];
        match row["type"].as_str() {
            Some("user") if row["isMeta"] != true && row["isCompactSummary"] != true => {
                let content = &message["content"];
                let blocks = content.as_array().map_or(&[][..], Vec::as_slice);
                let text = content.as_str().or_else(|| blocks.iter().find_map(|block| block["text"].as_str()));
                if !blocks.iter().any(|block| block["type"] == "tool_result")
                    && !text.is_some_and(|text| history::is_injected(text) || text.starts_with("[Request interrupted"))
                {
                    self.start_turn();
                }
            }
            Some("assistant") => {
                let Ok(usage) = Usage::deserialize(&message["usage"]) else { return };
                let model = message["model"].as_str().unwrap_or_default();
                if !model.is_empty() && !model.starts_with('<') {
                    self.add(message["id"].as_str().unwrap_or_default(), model, usage.call());
                }
            }
            _ => {}
        }
    }

    fn agy_row(&mut self, row: &Value) {
        match row["type"].as_str() {
            Some("USER_INPUT") => self.start_turn(),
            Some("PLANNER_RESPONSE") => {
                let count = |key: &str| row[key].as_u64().unwrap_or(0);
                let call = Call {
                    input: count("input_tokens"),
                    read: count("cache_read_tokens"),
                    output: count("output_tokens"),
                    ..Call::default()
                };
                let step = row["step_index"].as_u64().map(|step| step.to_string()).unwrap_or_default();
                if call.prompt() + call.output > 0 {
                    self.add(&step, row["model"].as_str().unwrap_or_default(), call);
                }
            }
            _ => {}
        }
    }

    fn codex_row(&mut self, row: &Value) {
        let p = &row["payload"];
        match (row["type"].as_str(), p["type"].as_str()) {
            (Some("turn_context"), _) => {
                if let Some(model) = p["model"].as_str() {
                    model.clone_into(&mut self.usage.model);
                }
            }
            (Some("event_msg"), Some("task_started")) => self.start_turn(),
            (Some("event_msg"), Some("token_count")) => {
                let info = &p["info"];
                let Ok(total) = Counters::deserialize(&info["total_token_usage"]) else { return };
                let last = Counters::deserialize(&info["last_token_usage"]).ok();
                if let Some(window) = info["model_context_window"].as_u64() {
                    self.usage.context_window = window;
                }
                // The same totals are repeated whenever only the rate limits changed.
                if total == self.codex_total {
                    return;
                }
                let added = total.delta(self.codex_total).or(last);
                self.codex_total = total;
                if let Some(added) = added {
                    let model = self.usage.model.clone();
                    self.add("", &model, added.call(0));
                }
                if let Some(last) = last {
                    self.usage.context_tokens = last.call(0).prompt();
                }
            }
            _ => {}
        }
    }

    fn start_turn(&mut self) {
        self.usage.turns += 1;
        self.turn_cost = Some(0.0);
    }

    /// Count one API call; a later row with the same `id` replaces what the earlier one counted.
    fn add(&mut self, id: &str, model: &str, mut call: Call) {
        call.price_it(model);
        let before = self.calls.get(id).copied();
        if before.is_some_and(|seen| seen.output >= call.output) {
            return;
        }
        let before = before.unwrap_or_default();
        let (now, seen) = (call.tokens(), before.tokens());
        let added = |kind: usize| now[kind].saturating_sub(seen[kind]);
        self.usage.input += added(0) + added(1);
        self.usage.cache_read += added(2);
        self.usage.output += added(3);
        self.usage.context_tokens = call.prompt();
        model.clone_into(&mut self.usage.model);
        self.turn_cost = self.turn_cost.filter(|_| call.priced).map(|sum| sum + call.total_cost() - before.total_cost());
        self.usage.turn_cost = self.turn_cost;
        if !id.is_empty() {
            self.calls.insert(id.to_owned(), call);
        }
    }
}

/// What Claude Code itself reports while it runs: the window of the model in use, and the cost
/// with subagents included.
pub(super) struct ClaudeMeter {
    /// `total_cost_usd` at the last result. It counts the whole session, earlier processes too,
    /// so after a resume the first result only sets the base.
    cost_base: Option<f64>,
    model: String,
}

impl ClaudeMeter {
    pub fn new(resume: &ResumeMode) -> Self {
        Self { cost_base: matches!(resume, ResumeMode::Fresh).then_some(0.0), model: String::new() }
    }

    /// An `assistant` message; subagents fill their own windows.
    pub fn assistant(&mut self, msg: &Value) -> Option<AcpEvent> {
        if msg["parent_tool_use_id"].as_str().is_some_and(|id| !id.is_empty()) {
            return None;
        }
        let used_tokens = Usage::deserialize(&msg["message"]["usage"]).ok()?.call().prompt();
        if used_tokens == 0 {
            return None;
        }
        msg["message"]["model"].as_str().unwrap_or_default().clone_into(&mut self.model);
        Some(AcpEvent::UsageUpdated { used_tokens, max_tokens: 0, turn_cost: None, tokens_per_sec: None })
    }

    /// The `result` that ends a turn.
    pub fn result(&mut self, msg: &Value) -> AcpEvent {
        let total = msg["total_cost_usd"].as_f64();
        let turn_cost = total.zip(self.cost_base).map(|(now, base)| if now >= base { now - base } else { now });
        self.cost_base = total.or(self.cost_base);
        // Listed as `claude-…` or, with the long window chosen by hand, `claude-…[1m]`.
        let max_tokens = msg["modelUsage"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, _)| name.trim_end_matches("[1m]") == self.model)
            .find_map(|(_, usage)| usage["contextWindow"].as_u64())
            .unwrap_or(0);
        AcpEvent::UsageUpdated { used_tokens: 0, max_tokens, turn_cost, tokens_per_sec: None }
    }
}

/// The `usage` of an Orbit bridge's `session:usage` message.
pub(super) fn from_bridge(usage: &Value) -> SessionUsage {
    let count = |key: &str| usage[key].as_u64().unwrap_or(0);
    let total = |sum: &str, turn: &str| usage[sum].as_u64().unwrap_or_else(|| count(turn));
    SessionUsage {
        input: total("totalInputTokens", "inputTokens"),
        output: total("totalOutputTokens", "outputTokens"),
        cache_read: total("totalCacheReadTokens", "cacheReadTokens"),
        turns: count("turns") as u32,
        context_tokens: count("contextTokens"),
        context_window: count("contextWindow"),
        model: String::new(),
        turn_cost: usage["costUsd"].as_f64(),
        tokens_per_sec: usage["tokensPerSec"].as_f64().map(|tps| tps as f32),
    }
}

/// Speed of the streamed text (about four characters a token). Only time between chunks that
/// follow each other closely counts, so tool calls and thinking pauses don't slow it down.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StreamRate {
    last: Option<Instant>,
    chars: usize,
    time: Duration,
}

impl StreamRate {
    const PAUSE: Duration = Duration::from_millis(1500);
    const ENOUGH: Duration = Duration::from_millis(500);

    /// Tokens per second, once enough was streamed to tell.
    pub fn chunk(&mut self, text: &str, now: Instant) -> Option<f32> {
        // A chunk's text was written in the gap before it.
        let gap = self.last.map(|last| now.saturating_duration_since(last)).filter(|gap| *gap < Self::PAUSE);
        if let Some(gap) = gap {
            self.time += gap;
            self.chars += text.chars().count();
        }
        self.last = Some(now);
        (self.time >= Self::ENOUGH).then_some(self.chars as f32 / 4.0 / self.time.as_secs_f32())
    }
}

/// A conversation's usage as text, ready to show.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageText {
    pub total: Option<TokenReadout>,
    pub context: Option<TokenReadout>,
    pub speed: Option<String>,
    pub tooltip: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenReadout {
    pub label: String,
    pub tokens: u64,
}

/// `None` while the conversation has used nothing.
pub fn describe(state: &AppState) -> Option<UsageText> {
    let (input, output) = (state.input_tokens, state.output_tokens);
    let tokens = input.saturating_add(output);
    let mut tips = Vec::new();
    let total = (tokens > 0).then(|| {
        let approx = if state.usage_exact { "" } else { "~" };
        let mut tip = format!("This conversation: {approx}{} in / {approx}{} out", format_tokens(input), format_tokens(output));
        if state.cached_tokens > 0 {
            tip.push_str(&format!(" (+{} cache reads)", format_tokens(state.cached_tokens)));
        }
        if state.turn_count > 0 {
            tip.push_str(&format!(" over {} turn{}", state.turn_count, if state.turn_count == 1 { "" } else { "s" }));
        }
        tips.push(tip);
        TokenReadout { label: format!("{approx}{} tok", format_tokens(tokens)), tokens }
    });
    let context = (state.used_tokens > 0).then(|| {
        let tokens = state.used_tokens;
        let window = state.context_window();
        let label = if window > 0 {
            let pct = (state.context_ratio() as f32 * 100.0).round() as u32;
            tips.push(format!("Context window: {pct}% ({} of {})", format_tokens(tokens), format_tokens(window)));
            format!("ctx {pct}%")
        } else {
            tips.push(format!("Context used: {} tokens", format_tokens(tokens)));
            "ctx".into()
        };
        TokenReadout { label, tokens }
    });
    let speed = state.tokens_per_sec.filter(|tps| tps.is_finite() && *tps > 0.0).map(|tps| format!("{tps:.1} tok/s"));
    if let Some(cost) = state.cost_usd.filter(|cost| cost.is_finite() && *cost > 0.0) {
        tips.push(format!("Last turn cost: ${cost:.3}"));
    }
    (total.is_some() || context.is_some() || speed.is_some())
        .then(|| UsageText { total, context, speed, tooltip: tips.join("\n") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn claude(id: &str, input: u64, write: u64, read: u64, output: u64) -> String {
        json!({"type": "assistant", "message": {"id": id, "model": "claude-opus-5-5", "usage": {
            "input_tokens": input, "cache_creation_input_tokens": write,
            "cache_read_input_tokens": read, "output_tokens": output}}})
        .to_string()
    }

    #[test]
    fn claude_transcript_is_read_as_it_grows() {
        let path = std::env::temp_dir().join(format!("acrux-usage-{}.jsonl", std::process::id()));
        let mut file = std::fs::File::create(&path).unwrap();
        let mut t = Transcript { path: Some(path.clone()), ..Transcript::new(BackendKind::Claude, "s") };
        assert!(t.read().is_none());
        writeln!(file, "{}", json!({"type": "user", "message": {"content": "hi"}})).unwrap();
        // One response on two lines, the second with the final output count.
        writeln!(file, "{}", claude("a", 10, 100, 1000, 5)).unwrap();
        writeln!(file, "{}", claude("a", 10, 100, 1000, 50)).unwrap();
        writeln!(file, "{}", json!({"type": "user", "message": {"content": [{"type": "tool_result"}]}})).unwrap();
        writeln!(file, "{}", claude("sub", 9, 9, 9, 9).replacen('{', r#"{"isSidechain":true,"#, 1)).unwrap();
        let second = claude("b", 20, 0, 1100, 30);
        write!(file, "{}", &second[..40]).unwrap();
        let (usage, changed) = t.read().unwrap();
        assert!(changed);
        assert_eq!((usage.input, usage.cache_read, usage.output, usage.turns), (110, 1000, 50, 1));
        assert_eq!(usage.context_tokens, 1110);
        let cost = (10.0 * 4.0 + 100.0 * 5.0 + 1000.0 * 0.2 + 50.0 * 20.0) / 1e6;
        assert!((usage.turn_cost.unwrap() - cost).abs() < 1e-12);
        assert!(!t.read().unwrap().1);

        writeln!(file, "{}", &second[40..]).unwrap();
        writeln!(file, "{}", json!({"type": "user", "message": {"content": "more"}})).unwrap();
        let (usage, changed) = t.read().unwrap();
        assert!(changed);
        assert_eq!((usage.input, usage.cache_read, usage.output, usage.turns), (130, 2100, 80, 2));
        assert_eq!(usage.context_tokens, 1120);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn codex_context_is_the_last_call_not_the_running_total() {
        let mut t = Transcript::new(BackendKind::Codex, "s");
        let count = |input: u64, cached: u64, output: u64, last: u64| {
            json!({"type": "event_msg", "payload": {"type": "token_count", "info": {
                "total_token_usage": {"input_tokens": input, "cached_input_tokens": cached, "output_tokens": output},
                "last_token_usage": {"input_tokens": last, "cached_input_tokens": 0, "output_tokens": 1},
                "model_context_window": 475_000}}})
        };
        t.row(&json!({"type": "event_msg", "payload": {"type": "task_started"}}));
        t.row(&count(1000, 0, 10, 1000));
        t.row(&count(1000, 0, 10, 1000));
        t.row(&count(2100, 900, 30, 1100));
        let u = &t.usage;
        assert_eq!((u.input, u.cache_read, u.output, u.turns), (1200, 900, 30, 1));
        assert_eq!((u.context_tokens, u.context_window), (1100, 475_000));
        assert_eq!(u.turn_cost, None, "no price for an unknown model");
    }

    #[test]
    fn claude_cost_is_the_difference_between_results() {
        let result = |cost: f64| {
            json!({"total_cost_usd": cost, "modelUsage": {
                "claude-haiku-4-5": {"contextWindow": 200_000}, "claude-opus-4-6[1m]": {"contextWindow": 1_000_000}}})
        };
        let read = |event: AcpEvent| match event {
            AcpEvent::UsageUpdated { max_tokens, turn_cost, .. } => (max_tokens, turn_cost),
            other => panic!("{other:?}"),
        };
        let mut fresh = ClaudeMeter::new(&ResumeMode::Fresh);
        let msg = json!({"message": {"model": "claude-opus-4-6", "usage": {
            "input_tokens": 1, "cache_creation_input_tokens": 2, "cache_read_input_tokens": 3}}});
        assert!(matches!(fresh.assistant(&msg), Some(AcpEvent::UsageUpdated { used_tokens: 6, .. })));
        assert_eq!(read(fresh.result(&result(0.5))), (1_000_000, Some(0.5)));
        assert_eq!(read(fresh.result(&result(0.75))).1, Some(0.25));
        let mut resumed = ClaudeMeter::new(&ResumeMode::ResumeId("s".into()));
        assert_eq!(read(resumed.result(&result(3.0))), (0, None));
        assert_eq!(read(resumed.result(&result(3.5))).1, Some(0.5));
        let sub = json!({"parent_tool_use_id": "t", "message": {"usage": {"input_tokens": 9}}});
        assert!(resumed.assistant(&sub).is_none());
    }

    #[test]
    fn speed_ignores_pauses() {
        let mut rate = StreamRate::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let text = "x".repeat(40);
        assert_eq!(rate.chunk(&text, at(0)), None);
        assert_eq!(rate.chunk(&text, at(250)), None);
        assert_eq!(rate.chunk(&text, at(500)), Some(40.0));
        assert_eq!(rate.chunk(&text, at(60_000)), Some(40.0));
    }

    #[test]
    fn wording_follows_orbit() {
        let mut s = AppState::new(String::new(), Default::default());
        assert_eq!(describe(&s), None);
        s.apply_usage(SessionUsage {
            input: 62_400,
            output: 12_400,
            cache_read: 38_200,
            turns: 4,
            context_tokens: 74_000,
            context_window: 200_000,
            turn_cost: Some(0.18),
            tokens_per_sec: Some(42.06),
            ..SessionUsage::default()
        });
        let text = describe(&s).unwrap();
        assert_eq!(text.total, Some(TokenReadout { label: "74.8k tok".into(), tokens: 74_800 }));
        assert_eq!(text.context, Some(TokenReadout { label: "ctx 37%".into(), tokens: 74_000 }));
        assert_eq!(text.speed.as_deref(), Some("42.1 tok/s"));
        assert_eq!(
            text.tooltip,
            "This conversation: 62.4k in / 12.4k out (+38.2k cache reads) over 4 turns\n\
             Context window: 37% (74.0k of 200.0k)\nLast turn cost: $0.180"
        );
        s.reset_usage();
        assert_eq!(describe(&s), None);
    }

    #[test]
    fn context_readout_keeps_raw_count_without_a_window() {
        let mut s = AppState::new(String::new(), Default::default());
        s.backend = BackendKind::Local;
        s.used_tokens = 74_000;
        assert_eq!(s.context_window(), 0);
        let text = describe(&s).unwrap();
        assert_eq!(text.context, Some(TokenReadout { label: "ctx".into(), tokens: 74_000 }));
        assert_eq!(text.tooltip, "Context used: 74.0k tokens");
    }

    /// Also cross-check any transcripts explicitly supplied by session ID.
    #[test]
    fn print_real() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.jsonl");
        let mut reader = Transcript { path: Some(path.clone()), ..Transcript::new(BackendKind::Claude, "s") };
        std::fs::write(&path, format!("{}\n{}\n", claude("a", 12, 0, 0, 3), claude("b", 20, 0, 0, 9))).unwrap();
        assert_eq!(reader.read().unwrap().0.input, 32);
        std::fs::write(&path, format!("{}\n", claude("c", 1, 0, 0, 2))).unwrap();
        let (usage, changed) = reader.read().unwrap();
        assert!(changed);
        assert_eq!((usage.input, usage.output), (1, 2));
        for var in ["CLAUDE", "CODEX", "AGY"] {
            let Ok(id) = std::env::var(format!("ACRUX_USAGE_{var}")) else { continue };
            let backend = BackendKind::parse(&var.to_lowercase()).unwrap();
            let start = Instant::now();
            println!("{var} {:?} in {:?}", Transcript::new(backend, &id).read(), start.elapsed());
        }
    }
}
