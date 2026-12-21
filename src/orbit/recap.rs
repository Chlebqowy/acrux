//! The numbers of the yearly Codex Recap, counted from this computer's Codex sessions the way
//! Codex 0.179 counts them (codex-rs/tui/src/recap/{history,tools}.rs, Apache-2.0, Copyright 2025
//! OpenAI). Copied from Naron's bridge (`bridge/recap.mjs`). Nothing is fetched or written.

use crate::ui::recap::{Model, Stats};
use base64::Engine;
use chrono::{DateTime, Datelike, Local, NaiveDate, Utc};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const SOURCES: [&str; 4] = ["cli", "vscode", "atlas", "chatgpt"];

/// Every session file once: active before archived, plain before compressed.
fn files(codex: &Path) -> Vec<PathBuf> {
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut pending = vec![codex.join("archived_sessions"), codex.join("sessions")];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() && name.starts_with("rollout-") {
                let plain = name.strip_suffix(".zst").unwrap_or(&name);
                if !plain.ends_with(".jsonl") {
                    continue;
                }
                let better = |known: &PathBuf| known.extension().is_some_and(|e| e == "zst") && plain == name;
                if found.get(plain).is_none_or(better) {
                    found.insert(plain.to_owned(), entry.path());
                }
            }
        }
    }
    found.into_values().collect()
}

/// The signed-in ChatGPT user and account; sessions of another one don't count.
fn account(codex: &Path) -> (Option<String>, Option<String>) {
    let read = || -> Option<(Option<String>, Option<String>)> {
        let auth: Value = serde_json::from_slice(&std::fs::read(codex.join("auth.json")).ok()?).ok()?;
        let claims = auth["tokens"]["id_token"].as_str()?.split('.').nth(1)?;
        let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(claims.trim_end_matches('=')).ok()?;
        let claims: Value = serde_json::from_slice(&claims).ok()?;
        let user = claims["https://api.openai.com/auth"]["chatgpt_user_id"].as_str().map(str::to_owned);
        Some((user, auth["tokens"]["account_id"].as_str().map(str::to_owned)))
    };
    read().unwrap_or_default()
}

fn set(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false)) && value.as_str() != Some("")
}

fn counts(meta: &Value, who: &(Option<String>, Option<String>)) -> bool {
    let source = meta["source"].as_str().or_else(|| meta["source"]["custom"].as_str());
    let own = source.is_some_and(|s| SOURCES.contains(&s))
        && !["parent_thread_id", "agent_nickname", "attached_thread"].iter().any(|key| set(&meta[*key]))
        && meta["thread_source"].as_str().is_none_or(|s| s == "user");
    let same = |key: &str, mine: &Option<String>| match (meta[key].as_str(), mine) {
        (Some(theirs), Some(mine)) => theirs == mine,
        _ => true,
    };
    own && (!set(&meta["account_scoped"]) || (same("creator_user_id", &who.0) && same("creator_account_id", &who.1)))
}

#[derive(Default)]
struct Thread {
    id: String,
    prompts: HashMap<String, (DateTime<Utc>, String)>,
    models: HashMap<String, String>,
    turn: String,
    goals: HashSet<String>,
    longest_goal: u64,
    agents: HashSet<String>,
    calls: HashSet<String>,
    images: HashSet<String>,
    unkeyed: u64,
    seen_tokens: u64,
    tokens: u64,
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn image_made(image: &Value) -> bool {
    !set(&image["failure"])
        && match image["status"].as_str() {
            Some("completed") => true,
            Some("generating") => (set(&image["savedPath"]) || set(&image["saved_path"])) && set(&image["result"]),
            _ => false,
        }
}

impl Thread {
    fn call(&mut self, id: &Value) {
        self.calls.insert(text(id));
    }

    fn image(&mut self, id: &Value, made: bool) {
        if made { &mut self.images } else { &mut self.calls }.insert(text(id));
    }

    fn response(&mut self, p: &Value) {
        let id = if set(&p["call_id"]) { &p["call_id"] } else { &p["id"] };
        match p["type"].as_str() {
            Some("image_generation_call") if set(&p["id"]) => self.image(&p["id"], p["status"] == "completed"),
            Some("image_generation_call") => {}
            _ if set(id) => self.call(id),
            Some("tool_search_call") if p["execution"] == "server" => self.unkeyed += 1,
            _ => {}
        }
    }

    fn item(&mut self, p: &Value, time: DateTime<Utc>) {
        let item = &p["item"];
        let id = &item["id"];
        let is = |key: &str, name: &str| item[key].as_str().is_some_and(|v| v.replace('_', "").eq_ignore_ascii_case(name));
        match item["type"].as_str().unwrap_or_default() {
            "UserMessage" => {
                let blank = |part: &Value| part["type"] == "text" && part["text"].as_str().unwrap_or_default().trim().is_empty();
                if item["content"].as_array().is_some_and(|parts| !parts.iter().all(blank)) {
                    self.prompts.entry(format!("item:{}", text(id))).or_insert_with(|| (time, text(&p["turn_id"])));
                }
            }
            "SubAgentActivity" if item["kind"] == "started" => {
                self.agents.insert(text(&item["agent_thread_id"]));
            }
            "CollabAgentToolCall" => {
                if is("tool", "spawnagent") {
                    self.agents.extend(item["receiver_thread_ids"].as_array().into_iter().flatten().map(text));
                }
                self.call(id);
            }
            "ImageGeneration" => self.image(id, item["status"] == "completed"),
            "Extension" if item["kind"] == "image_gen.generation" => self.image(id, image_made(item)),
            "Extension" if item["kind"] == "web.search" => self.call(id),
            "CommandExecution" if is("source", "usershell") => {}
            "CommandExecution" | "McpToolCall" | "FileChange" | "WebSearch" | "DynamicToolCall" | "ImageView" => self.call(id),
            _ => {}
        }
    }

    fn event(&mut self, p: &Value, time: DateTime<Utc>) {
        match p["type"].as_str().unwrap_or_default() {
            "thread_goal_updated" if p["goal"]["status"] == "complete" => {
                let goal = &p["goal"];
                let either = |a: &str, b: &str| if goal[a].is_null() { goal[b].clone() } else { goal[a].clone() };
                self.goals.insert(either("created_at", "createdAt").to_string());
                self.longest_goal = self.longest_goal.max(either("time_used_seconds", "timeUsedSeconds").as_u64().unwrap_or(0));
            }
            "sub_agent_activity" if p["kind"] == "started" => {
                self.agents.insert(text(&p["agent_thread_id"]));
            }
            "image_generation_end" => self.image(&p["call_id"], image_made(p)),
            "mcp_tool_call_end" | "patch_apply_end" | "web_search_end" => self.call(&p["call_id"]),
            "user_message" => {
                let lists = ["images", "file_ids", "local_images", "audio", "audio_references", "local_audio"];
                let attached = lists.iter().any(|key| p[*key].as_array().is_some_and(|list| !list.is_empty()));
                if attached || !p["message"].as_str().unwrap_or_default().trim().is_empty() {
                    self.prompts.insert(format!("legacy:{}", self.prompts.len()), (time, self.turn.clone()));
                }
            }
            "item_completed" => self.item(p, time),
            _ => {}
        }
    }

    fn token_count(&mut self, info: &Value, in_year: bool) {
        let usage = &info["total_token_usage"];
        if !usage.is_object() {
            return;
        }
        let number = |key: &str| usage[key].as_u64().unwrap_or(0);
        let total = number("total_tokens");
        // Codex fills the counter when the context window overflows; nothing was used.
        let filled = info["model_context_window"].as_u64() == Some(total) && number("input_tokens") == 0 && number("output_tokens") == 0;
        if in_year && !filled {
            self.tokens += total.saturating_sub(self.seen_tokens);
        }
        self.seen_tokens = total;
    }
}

/// Whether a line can be left unread, by the type at its start: most lines are text and output.
fn skip(line: &str) -> bool {
    let Some((head, payload)) = line.split_once(r#","payload":{"#) else { return false };
    let Some(outer) = head.rsplit_once(r#""type":""#).map(|(_, kind)| kind.trim_end_matches('"')) else { return false };
    if head.trim_start_matches('{').contains('{') {
        return false;
    }
    let inner = payload.strip_prefix(r#""type":""#).and_then(|rest| rest.split_once('"')).map(|(kind, _)| kind);
    match (outer, inner) {
        ("compacted" | "world_state" | "retained_context", _) => true,
        ("response_item", Some(kind)) => !(kind.ends_with("_call") || kind == "function_call"),
        ("event_msg", Some(kind)) => !matches!(
            kind,
            "token_count" | "task_started" | "turn_started" | "user_message" | "item_completed" | "thread_goal_updated"
                | "sub_agent_activity" | "image_generation_end" | "mcp_tool_call_end" | "patch_apply_end" | "web_search_end"
        ),
        _ => false,
    }
}

fn thread(file: &Path, year: i32, now: DateTime<Utc>, who: &(Option<String>, Option<String>)) -> Option<Thread> {
    let raw = std::fs::File::open(file).ok()?;
    let input: Box<dyn Read> = if file.extension().is_some_and(|e| e == "zst") {
        Box::new(ruzstd::decoding::StreamingDecoder::new(BufReader::new(raw)).ok()?)
    } else {
        Box::new(raw)
    };
    let mut input = BufReader::with_capacity(1 << 18, input);
    let mut thread = Thread::default();
    let mut meta: Option<Value> = None;
    let mut own_tokens = 0;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if input.read_until(b'\n', &mut bytes).ok()? == 0 {
            break;
        }
        let Ok(line) = std::str::from_utf8(&bytes) else { continue };
        if meta.is_some() && skip(line) {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(line) else { continue };
        let p = &record["payload"];
        let outer = record["type"].as_str().unwrap_or_default();
        if outer == "session_meta" {
            // Forks can carry their parent's header after their own.
            if meta.is_none() {
                if !counts(p, who) {
                    return None;
                }
                thread.id = text(&p["id"]);
                meta = Some(p.clone());
            }
            continue;
        }
        let Some(time) = record["timestamp"].as_str().and_then(|t| t.parse::<DateTime<Utc>>().ok()) else { continue };
        let recorded = time.with_timezone(&Local).year();
        if meta.is_none() || time > now || recorded > year {
            continue;
        }
        let in_year = recorded == year;
        match (outer, p["type"].as_str().unwrap_or_default()) {
            ("turn_context", _) => {
                if set(&p["turn_id"]) {
                    thread.turn = text(&p["turn_id"]);
                }
                thread.models.entry(thread.turn.clone()).or_insert_with(|| text(&p["model"]));
            }
            ("token_usage_record", _) if in_year => own_tokens += p["usage"]["total_tokens"].as_u64().unwrap_or(0),
            ("response_item", _) if in_year => thread.response(p),
            ("event_msg", "task_started" | "turn_started") => thread.turn = text(&p["turn_id"]),
            ("event_msg", "token_count") => thread.token_count(&p["info"], in_year),
            ("event_msg", _) if in_year => thread.event(p, time),
            _ => {}
        }
    }
    // A reverted session repeats its start; count only what this file added.
    if set(&meta?["history_base"]) {
        thread.tokens = own_tokens;
    }
    Some(thread)
}

/// Every session of the year, read on a few threads.
fn threads(codex: &Path, year: i32, now: DateTime<Utc>) -> Vec<Thread> {
    let (files, who) = (files(codex), account(codex));
    let (next, found) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let read = || {
        while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            if let Some(thread) = thread(file, year, now, &who) {
                found.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(thread);
            }
        }
    };
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().min(8));
    std::thread::scope(|scope| {
        for _ in 1..workers {
            let _ = std::thread::Builder::new().spawn_scoped(scope, read);
        }
        read();
    });
    found.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The totals of `year`; `None` below Codex's own minimum for a recap.
pub fn stats(codex: &Path, year: i32, now: DateTime<Utc>) -> Option<Stats> {
    let mut stats = Stats { year, ..Default::default() };
    let mut days: BTreeSet<NaiveDate> = BTreeSet::new();
    let mut models: HashMap<String, (u64, DateTime<Utc>)> = HashMap::new();
    let mut activity: HashMap<String, (BTreeSet<NaiveDate>, u64)> = HashMap::new();
    for thread in threads(codex, year, now) {
        let mine = activity.entry(thread.id).or_default();
        mine.1 += thread.prompts.len() as u64;
        stats.prompts += thread.prompts.len() as u64;
        for (time, turn) in thread.prompts.values() {
            let day = time.with_timezone(&Local).date_naive();
            days.insert(day);
            mine.0.insert(day);
            stats.weekdays[day.weekday().num_days_from_monday() as usize] += 1;
            let model: String = thread.models.get(turn).into_iter().flat_map(|m| m.chars()).filter(char::is_ascii_graphic).take(60).collect();
            if !model.is_empty() {
                let known = models.entry(model).or_insert((0, *time));
                *known = (known.0 + 1, known.1.min(*time));
            }
        }
        stats.goals += thread.goals.len() as u64;
        stats.longest_goal = stats.longest_goal.max(thread.longest_goal);
        stats.images += thread.images.len() as u64;
        stats.agents += thread.agents.len() as u64;
        stats.tools += thread.calls.union(&thread.images).count() as u64 + thread.unkeyed;
        stats.tokens += thread.tokens;
    }
    activity.retain(|_, (_, prompts)| *prompts > 0);
    stats.conversations = activity.len() as u64;
    stats.days = days.len() as u64;
    if stats.prompts < 5 || stats.conversations < 3 || stats.days < 2 {
        return None;
    }
    let mut run = 0;
    for day in &days {
        run = if day.pred_opt().is_some_and(|before| days.contains(&before)) { run + 1 } else { 1 };
        stats.streak = stats.streak.max(run);
    }
    let longest = activity.values().map(|(days, prompts)| (days.len() as u64, *prompts)).max();
    (stats.longest_days, stats.longest_prompts) = longest.unwrap_or_default();
    let mut models: Vec<_> = models.into_iter().map(|(name, (prompts, first))| (std::cmp::Reverse(prompts), first, name)).collect();
    models.sort_unstable();
    stats.models = models.into_iter().take(2).map(|(prompts, _, name)| Model { name, prompts: prompts.0 }).collect();
    Some(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session(codex: &Path, id: &str, day: &str, meta: Value, records: &[Value]) {
        let mut head = json!({"id": id, "source": "cli", "thread_source": "user"});
        head.as_object_mut().unwrap().extend(meta.as_object().unwrap().clone());
        let line = |(i, r): (usize, &Value)| {
            // The order of the keys as Codex writes them, which `skip` relies on.
            let kind = r["payload"]["type"].as_str().map_or(String::new(), |k| format!(r#""type":"{k}","#));
            let body = r["payload"].to_string();
            format!(r#"{{"timestamp":"{day}T12:00:00.000Z","ordinal":{i},"type":{},"payload":{{{kind}{}}}"#, r["type"], &body[1..])
        };
        let head = json!({"type": "session_meta", "payload": head});
        let lines: Vec<String> = std::iter::once(&head).chain(records).enumerate().map(line).collect();
        let dir = codex.join("sessions/2026");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("rollout-{day}T12-00-00-{id}.jsonl")), lines.join("\n")).unwrap();
    }

    fn item(item: Value) -> Value {
        json!({"type": "event_msg", "payload": {"type": "item_completed", "turn_id": "t", "item": item}})
    }

    fn prompt(id: &str) -> Value {
        item(json!({"type": "UserMessage", "id": id, "content": [{"type": "text", "text": "hello"}]}))
    }

    fn used(total: u64, input: u64) -> Value {
        let usage = json!({"input_tokens": input, "output_tokens": input, "total_tokens": total});
        json!({"type": "event_msg", "payload": {"type": "token_count", "info": {"total_token_usage": usage, "model_context_window": 900}}})
    }

    #[test]
    fn a_year_is_counted_like_codex_counts_it() {
        let home = tempfile::tempdir().unwrap();
        let codex = home.path();
        let now = "2026-12-22T12:00:00Z".parse().unwrap();
        assert!(stats(codex, 2026, now).is_none(), "no sessions");
        let model = |name: &str| json!({"type": "turn_context", "payload": {"turn_id": "t", "model": name}});
        session(codex, "a", "2026-03-02", json!({}), &[
            model("model-a"), prompt("1"), prompt("1"), prompt("2"),
            json!({"type": "response_item", "payload": {"type": "function_call", "call_id": "c1"}}),
            json!({"type": "response_item", "payload": {"type": "message", "id": "m"}}),
            item(json!({"type": "CommandExecution", "id": "c1"})), item(json!({"type": "CommandExecution", "id": "x", "source": "userShell"})),
            item(json!({"type": "Extension", "kind": "web.search", "id": "w"})), item(json!({"type": "Extension", "kind": "clock.sleep", "id": "s"})),
            item(json!({"type": "Extension", "kind": "image_gen.generation", "id": "i", "status": "completed", "failure": null})),
            item(json!({"type": "SubAgentActivity", "kind": "started", "agent_thread_id": "sub"})),
            json!({"type": "event_msg", "payload": {"type": "thread_goal_updated", "goal": {"status": "complete", "created_at": 5, "time_used_seconds": 3700}}}),
            used(100, 1), used(100, 1), used(250, 1), used(900, 0), used(1000, 1),
        ]);
        let revert = [model("model-b"), prompt("3"), used(5000, 1), json!({"type": "token_usage_record", "payload": {"usage": {"total_tokens": 40}}})];
        session(codex, "a", "2026-03-03", json!({"history_base": {"x": 1}}), &revert);
        session(codex, "b", "2026-03-04", json!({}), &[json!({"type": "event_msg", "payload": {"type": "user_message", "message": "old style"}})]);
        session(codex, "c", "2026-05-06", json!({}), &[prompt("4")]);
        session(codex, "d", "2026-05-07", json!({"source": "exec"}), &[prompt("5")]);
        session(codex, "e", "2026-05-07", json!({"parent_thread_id": "a"}), &[prompt("6")]);
        let expected = Stats {
            year: 2026,
            prompts: 5,
            conversations: 3,
            days: 4,
            streak: 3,
            weekdays: [2, 1, 2, 0, 0, 0, 0],
            longest_days: 2,
            longest_prompts: 3,
            models: vec![Model { name: "model-a".into(), prompts: 2 }, Model { name: "model-b".into(), prompts: 1 }],
            goals: 1,
            longest_goal: 3700,
            images: 1,
            tools: 3,
            agents: 1,
            tokens: 390,
        };
        assert_eq!(stats(codex, 2026, now), Some(expected));
        assert!(stats(codex, 2025, now).is_none());
    }

    #[test]
    fn another_accounts_sessions_do_not_count() {
        let who = (Some("me".to_owned()), Some("acc".to_owned()));
        let meta = |user: &str| json!({"source": "vscode", "account_scoped": true, "creator_user_id": user, "creator_account_id": "acc"});
        assert!(counts(&meta("me"), &who));
        assert!(!counts(&meta("someone"), &who));
        assert!(counts(&json!({"source": "cli"}), &who), "older sessions are shared");
    }
}
