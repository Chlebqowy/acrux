use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::Value;

use super::{Call, ClaudeData, Provider, Recording, collect_files, parse_ts};

pub(super) fn load(
    root: &Path,
    data: &mut ClaudeData,
    sessions: &mut HashMap<(Provider, String), u32>,
    models: &mut HashMap<String, u16>,
) {
    let files = collect_files(
        root,
        |path| {
            let in_chats = path
                .ancestors()
                .skip(1)
                .take_while(|dir| *dir != root)
                .any(|dir| dir.file_name().is_some_and(|name| name == "chats"));
            in_chats
                && path.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
                    name.starts_with("session-")
                        && (name.ends_with(".json") || name.ends_with(".jsonl"))
                })
        },
        &mut data.bad_files,
    );
    // If both formats exist after migration, the JSONL recording is the newer copy.
    let mut seen = HashSet::new();
    for path in files.iter().rev() {
        if let Some(recording) = read(path, data) {
            recording.insert(Provider::Gemini, data, sessions, models, &mut seen);
        }
    }
}

fn read(path: &Path, data: &mut ClaudeData) -> Option<Recording> {
    let Ok(file) = File::open(path) else {
        data.bad_files += 1;
        return None;
    };
    data.files += 1;
    let project = path
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == "chats"))
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let mut recording = Recording {
        id: String::new(),
        parent: None,
        project,
        title: String::new(),
        subagent: false,
        calls: Vec::new(),
    };
    let mut messages = HashMap::new();
    let reader = BufReader::new(file);
    if path.extension().is_some_and(|ext| ext == "json") {
        match serde_json::from_reader(reader) {
            Ok(value) => apply(&value, &mut recording, &mut messages),
            Err(_) => data.bad_lines += 1,
        }
    } else {
        for line in reader.lines() {
            let Ok(line) = line else {
                data.bad_lines += 1;
                break;
            };
            match serde_json::from_str::<Value>(&line) {
                Ok(value) => apply(&value, &mut recording, &mut messages),
                Err(_) => data.bad_lines += usize::from(!line.trim().is_empty()),
            }
        }
    }
    recording.calls = messages.into_values().collect();
    recording.calls.sort_by_key(|(_, call)| call.t);
    (!recording.id.is_empty()).then_some(recording)
}

fn apply(value: &Value, recording: &mut Recording, messages: &mut HashMap<String, (String, Call)>) {
    let meta = value.get("$set").unwrap_or(value);
    if let Some(id) = meta["sessionId"].as_str() {
        recording.id = id.into();
    }
    if let Some(title) = meta["summary"].as_str().filter(|title| !title.is_empty()) {
        recording.title = title.chars().take(120).collect();
    }
    if let Some(kind) = meta["kind"].as_str() {
        recording.subagent = kind == "subagent";
    }
    if let Some(rows) = meta["messages"].as_array() {
        for row in rows {
            message(row, recording, messages);
        }
    } else {
        message(value, recording, messages);
    }
}

fn message(
    value: &Value,
    recording: &mut Recording,
    messages: &mut HashMap<String, (String, Call)>,
) {
    if value["type"] == "user" && recording.title.is_empty() {
        let content = &value["content"];
        let text = content
            .as_str()
            .or_else(|| content.as_array()?.iter().find_map(|part| part["text"].as_str()));
        if let Some(text) = text {
            recording.title = text
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or_default()
                .trim()
                .chars()
                .take(120)
                .collect();
        }
    }
    if value["type"] != "gemini" || !value["tokens"].is_object() {
        return;
    }
    let Some((id, t)) = value["id"].as_str().zip(value["timestamp"].as_str().and_then(parse_ts))
    else {
        return;
    };
    let tokens = &value["tokens"];
    let count = |key| tokens[key].as_u64().unwrap_or(0);
    let read = count("cached").min(count("input"));
    let thinking = count("thoughts");
    let call = Call {
        t,
        input: (count("input") - read).saturating_add(count("tool")),
        read,
        output: count("output").saturating_add(thinking),
        thinking,
        ..Call::default()
    };
    let model = value["model"].as_str().unwrap_or("Unknown Gemini model");
    if call.input > 0 || call.read > 0 || call.output > 0 {
        messages.insert(id.into(), (model.into(), call));
    }
}
