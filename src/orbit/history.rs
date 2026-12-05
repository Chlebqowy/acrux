use std::io::BufRead;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::backend::BackendKind;
use super::state::StreamItem;

/// Claude and Codex resume their model context themselves. Their CLIs only stream
/// new output, so load the saved conversation separately for the tab's display.
pub(super) fn load(backend: BackendKind, id: &str) -> Vec<StreamItem> {
    if id.is_empty()
        || !id.bytes().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
    {
        return Vec::new();
    }
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    let path = match backend {
        BackendKind::Claude => {
            std::fs::read_dir(home.join(".claude/projects")).ok().and_then(|projects| {
                let name = format!("{id}.jsonl");
                projects
                    .flatten()
                    .map(|project| project.path().join(&name))
                    .find(|path| path.is_file())
            })
        }
        BackendKind::Codex => {
            codex_rollout(&home.join(".codex/sessions"), &format!("-{id}.jsonl"), 3)
        }
        BackendKind::Agy | BackendKind::Local => None,
    };
    let Some(file) = path.and_then(|path| std::fs::File::open(path).ok()) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
        let Ok(row) = serde_json::from_str::<Value>(&line) else { continue };
        let row_kind = row.get("type").and_then(Value::as_str);
        let message = match backend {
            BackendKind::Claude if matches!(row_kind, Some("user" | "assistant")) => {
                row.get("message")
            }
            BackendKind::Codex if row_kind == Some("response_item") => row
                .get("payload")
                .filter(|payload| payload.get("type").and_then(Value::as_str) == Some("message")),
            _ => None,
        };
        let Some(message) = message else { continue };
        if row.get("isMeta").and_then(Value::as_bool) == Some(true)
            || row.get("isSidechain").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let role = message.get("role").and_then(Value::as_str);
        let text = match message.get("content") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(blocks)) => blocks
                .iter()
                .filter_map(|block| {
                    matches!(block.get("type")?.as_str()?, "text" | "input_text" | "output_text")
                        .then(|| block.get("text")?.as_str())
                        .flatten()
                })
                .collect::<Vec<_>>()
                .join("\n\n"),
            _ => continue,
        };
        if text.trim().is_empty() {
            continue;
        }
        match role {
            Some("user") if !is_injected(&text) => {
                items.push(StreamItem::User { text, timestamp: String::new(), delivered: true })
            }
            Some("assistant") => items.push(StreamItem::Assistant {
                markdown: text,
                thought: String::new(),
                thought_expanded: false,
                thought_seconds: None,
                streaming: false,
                elapsed_secs: None,
            }),
            _ => {}
        }
    }
    items
}

fn codex_rollout(dir: &Path, suffix: &str, depth: usize) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let kind = entry.file_type().ok()?;
        if depth > 0 && kind.is_dir() {
            codex_rollout(&entry.path(), suffix, depth - 1)
        } else if kind.is_file() && entry.file_name().to_str()?.ends_with(suffix) {
            Some(entry.path())
        } else {
            None
        }
    })
}

pub(super) fn is_injected(text: &str) -> bool {
    let text = text.trim_start();
    [
        "# AGENTS.md",
        "<environment_context>",
        "<system-reminder>",
        "<local-command-",
        "<command-name>",
        "<task-notification>",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
}
