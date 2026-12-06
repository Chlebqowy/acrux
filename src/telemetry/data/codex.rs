use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::{Call, ClaudeData, Provider, Recording, collect_files, parse_ts};

#[derive(Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Counters {
    input_tokens: u64,
    cached_input_tokens: u64,
    output_tokens: u64,
    reasoning_output_tokens: u64,
}

impl Counters {
    pub fn delta(self, previous: Self) -> Option<Self> {
        Some(Self {
            input_tokens: self.input_tokens.checked_sub(previous.input_tokens)?,
            cached_input_tokens: self
                .cached_input_tokens
                .checked_sub(previous.cached_input_tokens)?,
            output_tokens: self.output_tokens.checked_sub(previous.output_tokens)?,
            reasoning_output_tokens: self
                .reasoning_output_tokens
                .checked_sub(previous.reasoning_output_tokens)?,
        })
    }

    pub fn call(self, t: i64) -> Call {
        let read = self.cached_input_tokens.min(self.input_tokens);
        Call {
            t,
            input: self.input_tokens - read,
            read,
            output: self.output_tokens,
            thinking: self.reasoning_output_tokens.min(self.output_tokens),
            ..Call::default()
        }
    }
}

pub(super) fn load(
    roots: &[PathBuf],
    data: &mut ClaudeData,
    sessions: &mut HashMap<(Provider, String), u32>,
    models: &mut HashMap<String, u16>,
) {
    let mut seen = HashSet::new();
    for root in roots {
        let files = collect_files(
            root,
            |path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(".jsonl"))
            },
            &mut data.bad_files,
        );
        for path in files {
            if let Some(recording) = read(&path, data) {
                recording.insert(Provider::Codex, data, sessions, models, &mut seen);
            }
        }
    }
}

fn read(path: &Path, data: &mut ClaudeData) -> Option<Recording> {
    let Ok(file) = File::open(path) else {
        data.bad_files += 1;
        return None;
    };
    data.files += 1;
    let mut recording = Recording {
        id: String::new(),
        parent: None,
        project: String::new(),
        title: String::new(),
        subagent: false,
        calls: Vec::new(),
    };
    let mut previous = Counters::default();
    let mut model = String::new();
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else {
            data.bad_lines += 1;
            break;
        };
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            data.bad_lines += usize::from(!line.trim().is_empty());
            continue;
        };
        let p = &event["payload"];
        match event["type"].as_str() {
            Some("session_meta") => {
                if let Some(id) = p["id"].as_str() {
                    recording.id = id.into();
                }
                recording.project = p["cwd"].as_str().unwrap_or_default().into();
                recording.subagent = p["source"].get("subagent").is_some();
                recording.parent = p["source"]["subagent"]["thread_spawn"]["parent_thread_id"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned);
                if let Some(name) = p["agent_nickname"].as_str() {
                    recording.title = name.into();
                }
            }
            Some("turn_context") => {
                if let Some(name) = p["model"].as_str() {
                    model = name.into();
                }
            }
            Some("event_msg") => match p["type"].as_str() {
                Some("user_message") if recording.title.is_empty() => {
                    let msg = p["message"].as_str().unwrap_or_default();
                    recording.title = msg
                        .lines()
                        .find(|line| !line.trim().is_empty())
                        .unwrap_or_default()
                        .trim()
                        .chars()
                        .take(120)
                        .collect();
                }
                Some("token_count") => {
                    let info = &p["info"];
                    let Ok(total) = Counters::deserialize(&info["total_token_usage"]) else {
                        continue;
                    };
                    if total == previous {
                        continue;
                    }
                    // Resumed sessions can restart cumulative counters. The last call is
                    // the only attributable usage at a discontinuity.
                    let delta = total
                        .delta(previous)
                        .or_else(|| Counters::deserialize(&info["last_token_usage"]).ok());
                    previous = total;
                    if let Some(call) = delta
                        .zip(event["timestamp"].as_str().and_then(parse_ts))
                        .map(|(counts, t)| counts.call(t))
                        .filter(|call| call.input > 0 || call.read > 0 || call.output > 0)
                    {
                        let name =
                            p["model"].as_str().filter(|name| !name.is_empty()).unwrap_or(&model);
                        let name = if name.is_empty() { "Unknown Codex model" } else { name };
                        recording.calls.push((name.into(), call));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    (!recording.id.is_empty()).then_some(recording)
}
