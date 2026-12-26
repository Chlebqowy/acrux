use std::io::BufRead;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::acp::protocol::ToolUpdatePayload;
use super::acp::{AcpEvent, PlanEntry, PlanStatus, ToolCallKind, ToolCallStatus};
use super::backend::{BackendKind, classify_claude_tool};
use super::state::{AppState, StreamItem};

/// Claude and Codex resume their model context themselves. Their CLIs only stream
/// new output, so load the saved conversation (messages, thinking, and used tools/skills)
/// separately as `AcpEvent`s and replay them into the tab the same way as live streaming.
pub(super) fn load(backend: BackendKind, id: &str) -> Vec<AcpEvent> {
    let Some(path) = transcript_path(backend, id) else {
        return Vec::new();
    };
    let Some(file) = std::fs::File::open(&path).ok() else {
        return Vec::new();
    };
    let subagents_dir = (backend == BackendKind::Claude)
        .then(|| path.parent().map(|dir| dir.join(id).join("subagents")))
        .flatten()
        .filter(|dir| dir.is_dir());
    load_from_reader_with_subagents(backend, std::io::BufReader::new(file), subagents_dir.as_deref())
}

/// Where the agent's own CLI keeps the conversation `id`.
pub(super) fn transcript_path(backend: BackendKind, id: &str) -> Option<PathBuf> {
    if id.is_empty()
        || !id.bytes().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
    {
        return None;
    }
    let home = crate::storage::home()?;
    match backend {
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
        BackendKind::Agy => {
            let p = home
                .join(".gemini")
                .join("antigravity-cli")
                .join("brain")
                .join(id)
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl");
            p.is_file().then_some(p)
        }
        BackendKind::Local | BackendKind::Kimi => None,
    }
}

/// Replays loaded history events through `AppState::handle_acp_event` and finalizes every
/// historical assistant turn and tool call so nothing remains stuck streaming or running.
pub(super) fn apply(state: &mut AppState, events: Vec<AcpEvent>) {
    for ev in events {
        state.handle_acp_event(ev);
    }
    for item in &mut state.items {
        if let StreamItem::Assistant { streaming, .. } = item {
            *streaming = false;
        }
    }
    for tool in &mut state.tools {
        if tool.status.is_active() {
            tool.status = ToolCallStatus::Completed;
            if tool.duration_ms.is_none() {
                tool.duration_ms = Some(0);
            }
        }
    }
    state.turn_active = false;
}

#[cfg(test)]
pub(super) fn load_from_reader<R: BufRead>(backend: BackendKind, reader: R) -> Vec<AcpEvent> {
    load_from_reader_with_subagents(backend, reader, None)
}

pub(super) fn load_from_reader_with_subagents<R: BufRead>(
    backend: BackendKind,
    reader: R,
    subagents_dir: Option<&Path>,
) -> Vec<AcpEvent> {
    let mut events = Vec::new();
    let mut loaded_agents = std::collections::BTreeSet::new();
    let mut agy_pending_tools = std::collections::VecDeque::new();
    for line in reader.lines().map_while(Result::ok) {
        let Ok(row) = serde_json::from_str::<Value>(&line) else { continue };
        match backend {
            BackendKind::Claude => {
                parse_claude_row(&row, None, subagents_dir, &mut loaded_agents, &mut events)
            }
            BackendKind::Codex => parse_codex_row(&row, &mut events),
            BackendKind::Agy => parse_agy_row(&row, &mut agy_pending_tools, &mut events),
            BackendKind::Local | BackendKind::Kimi => {}
        }
    }
    events
}

fn load_claude_subagent_file(
    subagents_dir: &Path,
    agent_id: &str,
    parent_tool_id: &str,
    loaded_agents: &mut std::collections::BTreeSet<String>,
    out: &mut Vec<AcpEvent>,
) {
    if agent_id.is_empty()
        || !agent_id
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
        || !loaded_agents.insert(agent_id.to_string())
    {
        return;
    }
    let path = subagents_dir.join(format!("agent-{agent_id}.jsonl"));
    let Ok(file) = std::fs::File::open(path) else { return };
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
        let Ok(row) = serde_json::from_str::<Value>(&line) else { continue };
        parse_claude_row(&row, Some(parent_tool_id), None, loaded_agents, out);
    }
}

fn parse_claude_row(
    row: &Value,
    forced_parent_id: Option<&str>,
    subagents_dir: Option<&Path>,
    loaded_agents: &mut std::collections::BTreeSet<String>,
    out: &mut Vec<AcpEvent>,
) {
    if row.get("isMeta").and_then(Value::as_bool) == Some(true) {
        return;
    }
    let Some(row_kind) = row.get("type").and_then(Value::as_str) else { return };
    if !matches!(row_kind, "user" | "assistant") {
        return;
    }
    let Some(message) = row.get("message") else { return };
    let is_sidechain = row.get("isSidechain").and_then(Value::as_bool) == Some(true);
    let parent_id = forced_parent_id.map(ToString::to_string).or_else(|| {
        row.get("parent_tool_use_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    });

    match row_kind {
        "assistant" => {
            if is_sidechain && parent_id.is_none() {
                return;
            }
            match message.get("content") {
                Some(Value::String(text)) if !text.trim().is_empty() => {
                    if let Some(pid) = parent_id {
                        out.push(AcpEvent::SubagentMessage { parent_id: pid, text: text.clone() });
                    } else {
                        let (_, clean) = crate::orbit::title::strip_leading_tag(text);
                        let clean = crate::orbit::companion::strip(clean);
                        if !clean.is_empty() {
                            out.push(AcpEvent::AgentMessageChunk(clean.into_owned()));
                        }
                    }
                }
                Some(Value::Array(blocks)) => {
                    for b in blocks {
                        match b.get("type").and_then(Value::as_str).unwrap_or_default() {
                            "thinking" if parent_id.is_none() => {
                                if let Some(t) = b.get("thinking").and_then(Value::as_str)
                                    && !t.trim().is_empty()
                                {
                                    out.push(AcpEvent::AgentThoughtChunk(t.to_string()));
                                }
                            }
                            "text" => {
                                if let Some(t) = b.get("text").and_then(Value::as_str)
                                    && !t.trim().is_empty()
                                {
                                    if let Some(pid) = &parent_id {
                                        out.push(AcpEvent::SubagentMessage {
                                            parent_id: pid.clone(),
                                            text: t.to_string(),
                                        });
                                    } else {
                                        let (_, clean) = crate::orbit::title::strip_leading_tag(t);
                                        let clean = crate::orbit::companion::strip(clean);
                                        if !clean.is_empty() {
                                            out.push(AcpEvent::AgentMessageChunk(clean.into_owned()));
                                        }
                                    }
                                }
                            }
                            "tool_use" => {
                                let id = b.get("id").and_then(Value::as_str).unwrap_or_default();
                                let name = b.get("name").and_then(Value::as_str).unwrap_or_default();
                                if id.is_empty() && name.is_empty() {
                                    continue;
                                }
                                let tool_call_id = if id.is_empty() {
                                    format!("tool-{}", out.len() + 1)
                                } else {
                                    id.to_string()
                                };
                                let name = if name.is_empty() { "Tool" } else { name };
                                let input_val = b.get("input").cloned().unwrap_or(Value::Null);

                                if name == "TodoWrite"
                                    && let Some(todos) =
                                        input_val.get("todos").and_then(Value::as_array)
                                {
                                    let entries: Vec<PlanEntry> = todos
                                        .iter()
                                        .filter_map(|t| {
                                            let content = t.get("content")?.as_str()?.to_string();
                                            let status = PlanStatus::from_str_opt(
                                                t.get("status").and_then(Value::as_str),
                                            );
                                            Some(PlanEntry { content, status })
                                        })
                                        .collect();
                                    out.push(AcpEvent::PlanUpdate(entries));
                                }

                                let locations = extract_json_locations(&input_val);
                                let kind = classify_claude_tool(name);
                                let raw_input = if input_val.is_null() {
                                    None
                                } else {
                                    serde_json::to_string(&input_val).ok()
                                };
                                out.push(AcpEvent::ToolCall(ToolUpdatePayload {
                                    tool_call_id,
                                    title: Some(name.to_string()),
                                    kind: Some(kind),
                                    status: Some(ToolCallStatus::InProgress),
                                    raw_input,
                                    raw_output: None,
                                    diff_preview: None,
                                    locations,
                                    parent_id: parent_id.clone(),
                                }));
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        "user" => match message.get("content") {
            Some(Value::String(text)) => {
                let clean = crate::orbit::title::strip_injected_instruction(text);
                if !is_sidechain && parent_id.is_none() && !clean.trim().is_empty() && !is_injected(clean) {
                    out.push(AcpEvent::UserMessageChunk(super::images::restore(clean)));
                }
            }
            Some(Value::Array(blocks)) => {
                let result_agent_id = row
                    .pointer("/toolUseResult/agentId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                let mut user_texts = Vec::new();
                for b in blocks {
                    match b.get("type").and_then(Value::as_str).unwrap_or_default() {
                        "tool_result" => {
                            let Some(id) = b
                                .get("tool_use_id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            else {
                                continue;
                            };
                            if let (Some(dir), Some(agent_id)) = (subagents_dir, result_agent_id) {
                                load_claude_subagent_file(dir, agent_id, id, loaded_agents, out);
                            }
                            let is_err = b.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                            let output = b.get("content").map(extract_content_blocks).unwrap_or_default();
                            out.push(AcpEvent::ToolCallUpdate(ToolUpdatePayload {
                                tool_call_id: id.to_string(),
                                title: None,
                                kind: None,
                                status: Some(if is_err {
                                    ToolCallStatus::Failed
                                } else {
                                    ToolCallStatus::Completed
                                }),
                                raw_input: None,
                                raw_output: (!output.is_empty()).then_some(output),
                                diff_preview: None,
                                locations: Vec::new(),
                                parent_id: None,
                            }));
                        }
                        "text" | "input_text" if !is_sidechain && parent_id.is_none() => {
                            if let Some(t) = b.get("text").and_then(Value::as_str)
                                && !t.trim().is_empty()
                            {
                                user_texts.push(t);
                            }
                        }
                        _ => {}
                    }
                }
                if !user_texts.is_empty() {
                    let joined = user_texts.join("\n\n");
                    let clean = crate::orbit::title::strip_injected_instruction(&joined);
                    if !clean.trim().is_empty() && !is_injected(clean) {
                        out.push(AcpEvent::UserMessageChunk(super::images::restore(clean)));
                    }
                }
            }
            _ => {}
        },
        _ => {}
    }
}

fn parse_codex_row(row: &Value, out: &mut Vec<AcpEvent>) {
    if row.get("type").and_then(Value::as_str) != Some("response_item") {
        return;
    }
    let Some(payload) = row.get("payload") else { return };
    let Some(ptype) = payload.get("type").and_then(Value::as_str) else { return };

    match ptype {
        "message" => {
            let role = payload.get("role").and_then(Value::as_str);
            let text = match payload.get("content") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(blocks)) => blocks
                    .iter()
                    .filter_map(|block| {
                        matches!(block.get("type")?.as_str()?, "text" | "input_text" | "output_text")
                            .then(|| block.get("text")?.as_str())
                            .flatten()
                            // Codex's own labels around an attached image.
                            .filter(|text| !text.starts_with("<image name=") && *text != "</image>")
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                _ => return,
            };
            if text.trim().is_empty() {
                return;
            }
            match role {
                Some("user") => {
                    let clean = crate::orbit::title::strip_injected_instruction(&text);
                    if !clean.trim().is_empty() && !is_injected(clean) {
                        out.push(AcpEvent::UserMessageChunk(super::images::restore(clean)));
                    }
                }
                Some("assistant") => {
                    let (_, clean) = crate::orbit::title::strip_leading_tag(&text);
                    let clean = crate::orbit::companion::strip(clean);
                    if !clean.is_empty() {
                        let mut message = clean.into_owned();
                        if let Some(AcpEvent::AgentMessageChunk(previous)) = out.last() {
                            super::message_breaks::separate(previous, &mut message);
                        }
                        out.push(AcpEvent::AgentMessageChunk(message));
                    }
                }
                _ => {}
            }
        }
        "reasoning" => {
            let text = extract_codex_reasoning(payload);
            if !text.trim().is_empty() {
                out.push(AcpEvent::AgentThoughtChunk(text));
            }
        }
        "custom_tool_call" | "function_call" => {
            let id = payload
                .get("call_id")
                .or_else(|| payload.get("id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("codex-tool-{}", out.len() + 1));
            let name = payload
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("tool");
            let raw_input_val = if ptype == "custom_tool_call" {
                payload.get("input")
            } else {
                payload.get("arguments")
            };
            let raw_input = raw_input_val.and_then(value_to_nonempty_string);

            if name == "update_plan"
                && let Some(entries) = raw_input.as_deref().and_then(parse_codex_plan)
            {
                out.push(AcpEvent::PlanUpdate(entries));
            }

            let locations = extract_codex_locations(name, raw_input.as_deref());
            let diff_preview = name
                .to_ascii_lowercase()
                .contains("patch")
                .then(|| raw_input.as_ref().filter(|s| s.contains('\n')).cloned())
                .flatten();
            let status = codex_call_status(payload.get("status").and_then(Value::as_str));
            out.push(AcpEvent::ToolCall(ToolUpdatePayload {
                tool_call_id: id,
                title: Some(name.to_string()),
                kind: Some(classify_codex_tool(name)),
                status: Some(status),
                raw_input,
                raw_output: None,
                diff_preview,
                locations,
                parent_id: None,
            }));
        }
        "custom_tool_call_output" | "function_call_output" => {
            let Some(id) = payload
                .get("call_id")
                .or_else(|| payload.get("id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                return;
            };
            let output = payload.get("output").map(extract_content_blocks).unwrap_or_default();
            let status = if codex_output_failed(&output) {
                ToolCallStatus::Failed
            } else {
                ToolCallStatus::Completed
            };
            out.push(AcpEvent::ToolCallUpdate(ToolUpdatePayload {
                tool_call_id: id.to_string(),
                title: None,
                kind: None,
                status: Some(status),
                raw_input: None,
                raw_output: (!output.is_empty()).then_some(output),
                diff_preview: None,
                locations: Vec::new(),
                parent_id: None,
            }));
        }
        "local_shell_call" => {
            let id = payload
                .get("call_id")
                .or_else(|| payload.get("id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("codex-shell-{}", out.len() + 1));
            let cmd = payload.pointer("/action/command").and_then(|c| match c {
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                Value::Array(arr) => {
                    let joined = arr.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
                    (!joined.is_empty()).then_some(joined)
                }
                _ => None,
            });
            let status = codex_call_status(payload.get("status").and_then(Value::as_str));
            out.push(AcpEvent::ToolCall(ToolUpdatePayload {
                tool_call_id: id,
                title: Some("shell".to_string()),
                kind: Some(ToolCallKind::Execute),
                status: Some(status),
                raw_input: cmd,
                raw_output: None,
                diff_preview: None,
                locations: Vec::new(),
                parent_id: None,
            }));
        }
        "web_search_call" => {
            let id = payload
                .get("call_id")
                .or_else(|| payload.get("id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("codex-search-{}", out.len() + 1));
            let query = payload
                .pointer("/action/query")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let status = codex_call_status(payload.get("status").and_then(Value::as_str));
            out.push(AcpEvent::ToolCall(ToolUpdatePayload {
                tool_call_id: id,
                title: Some("Web search".to_string()),
                kind: Some(ToolCallKind::Fetch),
                status: Some(status),
                raw_input: query,
                raw_output: None,
                diff_preview: None,
                locations: Vec::new(),
                parent_id: None,
            }));
        }
        _ => {}
    }
}

fn extract_content_blocks(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter_map(|b| match b {
                    Value::String(s) => Some(s.as_str()),
                    Value::Object(_) => b.get("text").and_then(Value::as_str),
                    _ => None,
                })
                .collect();
            if texts.is_empty() {
                v.to_string()
            } else {
                texts.join("")
            }
        }
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn value_to_nonempty_string(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Null => return None,
        other => serde_json::to_string(other).ok()?,
    };
    (!s.is_empty()).then_some(s)
}

fn extract_json_locations(v: &Value) -> Vec<String> {
    let mut locations = Vec::new();
    for key in ["file_path", "path", "Path", "TargetFile", "AbsolutePath", "notebook_path"] {
        if let Some(p) = v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()) {
            locations.push(p.to_string());
            break;
        }
    }
    locations
}

fn extract_codex_reasoning(payload: &Value) -> String {
    for key in ["summary", "content"] {
        if let Some(arr) = payload.get(key).and_then(Value::as_array) {
            let parts: Vec<&str> = arr
                .iter()
                .filter_map(|item| {
                    item.as_str()
                        .or_else(|| item.get("text").and_then(Value::as_str))
                        .filter(|s| !s.trim().is_empty())
                })
                .collect();
            if !parts.is_empty() {
                return parts.join("\n");
            }
        }
    }
    payload.get("text").and_then(Value::as_str).unwrap_or_default().to_string()
}

fn classify_codex_tool(name: &str) -> ToolCallKind {
    let lower = name.to_ascii_lowercase();
    if matches!(lower.as_str(), "exec" | "shell" | "exec_command" | "shell_command" | "bash" | "powershell")
        || lower.contains("exec")
        || lower.contains("shell")
    {
        ToolCallKind::Execute
    } else if lower.contains("patch") || lower.contains("edit") || lower.contains("write") {
        ToolCallKind::Edit
    } else if lower.contains("read") || lower.contains("view") {
        ToolCallKind::Read
    } else if lower.contains("grep") || lower.contains("glob") || lower.contains("search") || lower.contains("find") {
        ToolCallKind::Search
    } else if lower.contains("fetch") || lower.contains("web") {
        ToolCallKind::Fetch
    } else if lower.contains("agent") {
        ToolCallKind::Agent
    } else {
        ToolCallKind::Other
    }
}

fn extract_codex_locations(name: &str, raw_input: Option<&str>) -> Vec<String> {
    let Some(input) = raw_input else { return Vec::new() };
    if let Ok(v) = serde_json::from_str::<Value>(input) {
        let locs = extract_json_locations(&v);
        if !locs.is_empty() {
            return locs;
        }
    }
    if name.to_ascii_lowercase().contains("patch") {
        let mut locs = Vec::new();
        for line in input.lines() {
            for prefix in ["*** Update File: ", "*** Add File: ", "*** Delete File: "] {
                if let Some(path) = line.strip_prefix(prefix).map(str::trim).filter(|s| !s.is_empty()) {
                    locs.push(path.to_string());
                }
            }
        }
        return locs;
    }
    Vec::new()
}

fn parse_codex_plan(args: &str) -> Option<Vec<PlanEntry>> {
    let v: Value = serde_json::from_str(args).ok()?;
    let arr = v.get("plan").and_then(Value::as_array)?;
    let entries: Vec<PlanEntry> = arr
        .iter()
        .filter_map(|item| {
            let content = item
                .get("step")
                .or_else(|| item.get("content"))
                .and_then(Value::as_str)?
                .to_string();
            let status = PlanStatus::from_str_opt(item.get("status").and_then(Value::as_str));
            Some(PlanEntry { content, status })
        })
        .collect();
    (!entries.is_empty()).then_some(entries)
}

fn codex_call_status(raw: Option<&str>) -> ToolCallStatus {
    match raw {
        Some(s) if !s.is_empty() => ToolCallStatus::from_str_opt(Some(s)),
        _ => ToolCallStatus::InProgress,
    }
}

fn codex_output_failed(output: &str) -> bool {
    let trimmed = output.trim_start();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed)
        && let Some(code) = v.pointer("/metadata/exit_code").or_else(|| v.get("exit_code")).and_then(Value::as_i64)
    {
        return code != 0;
    }
    trimmed
        .lines()
        .take_while(|line| line.trim() != "Output:")
        .find_map(|line| {
            let code = line.strip_prefix("Process exited with code ")
                .or_else(|| line.strip_prefix("Exit code: "))?;
            code.split_whitespace().next()?.parse::<i64>().ok()
        })
        .is_some_and(|code| code != 0)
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

fn parse_agy_row(
    row: &Value,
    pending_tools: &mut std::collections::VecDeque<String>,
    out: &mut Vec<AcpEvent>,
) {
    let Some(kind) = row.get("type").and_then(Value::as_str) else { return };
    match kind {
        "USER_INPUT" => {
            let Some(raw) = row.get("content").and_then(Value::as_str) else { return };
            let text = strip_user_request_tags(raw);
            if !text.is_empty() && !is_injected(text) {
                out.push(AcpEvent::UserMessageChunk(super::images::restore(text)));
            }
        }
        "PLANNER_RESPONSE" => {
            if let Some(thinking) = row.get("thinking").and_then(Value::as_str)
                && !thinking.trim().is_empty()
            {
                out.push(AcpEvent::AgentThoughtChunk(thinking.to_string()));
            }
            if let Some(calls) = row.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    let name = call
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Tool");
                    let tool_call_id = format!("agy-tool-{}", out.len() + 1);
                    let args_val = call.get("args").cloned().unwrap_or(Value::Null);
                    let locations = extract_json_locations(&args_val);
                    let raw_input = (!args_val.is_null())
                        .then(|| serde_json::to_string(&args_val).ok())
                        .flatten();
                    pending_tools.push_back(tool_call_id.clone());
                    out.push(AcpEvent::ToolCall(ToolUpdatePayload {
                        tool_call_id,
                        title: Some(name.to_string()),
                        kind: Some(classify_claude_tool(name)),
                        status: Some(ToolCallStatus::InProgress),
                        raw_input,
                        raw_output: None,
                        diff_preview: None,
                        locations,
                        parent_id: None,
                    }));
                }
            }
            if let Some(content) = row.get("content").and_then(Value::as_str)
                && !content.trim().is_empty()
            {
                out.push(AcpEvent::AgentMessageChunk(content.to_string()));
            }
        }
        "GENERIC" => {
            if let Some(tool_call_id) = pending_tools.pop_front() {
                let raw_output = row
                    .get("content")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string);
                out.push(AcpEvent::ToolCallUpdate(ToolUpdatePayload {
                    tool_call_id,
                    title: None,
                    kind: None,
                    status: Some(ToolCallStatus::Completed),
                    raw_input: None,
                    raw_output,
                    diff_preview: None,
                    locations: Vec::new(),
                    parent_id: None,
                }));
            }
        }
        _ => {}
    }
}

fn strip_user_request_tags(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find("<USER_REQUEST>") {
        let after = &trimmed[start + "<USER_REQUEST>".len()..];
        let inner = match after.find("</USER_REQUEST>") {
            Some(end) => &after[..end],
            None => after,
        };
        return inner.trim();
    }
    trimmed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::config::AppConfig;

    #[test]
    fn codex_exit_status_uses_metadata_before_command_output() {
        assert!(super::codex_output_failed("Chunk ID: abc\nProcess exited with code 1\nOutput:\n"));
        assert!(super::codex_output_failed("Exit code: 2\nWall time: 0.1 seconds"));
        assert!(!super::codex_output_failed("Exit code: 0\nOutput:\nProcess exited with code 1"));
        assert!(!super::codex_output_failed("Output:\nExit code: 2"));
    }

    #[test]
    fn a_companion_comment_and_its_request_stay_out_of_reopened_conversations() {
        use crate::orbit::companion::build_instruction;
        let ask = serde_json::json!(format!("{}\n\nFix it", build_instruction("Pip", "shy.", "")));
        let reply = serde_json::json!("Fixed.\n\n<pet-comment>Phew!</pet-comment>");
        let claude = format!(
            r#"{{"type":"user","message":{{"role":"user","content":{ask}}}}}
{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":{reply}}}]}}}}"#
        );
        let codex = format!(
            r#"{{"type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":{ask}}}]}}}}
{{"type":"response_item","payload":{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":{reply}}}]}}}}"#
        );
        for (backend, log) in [(BackendKind::Claude, claude), (BackendKind::Codex, codex)] {
            let mut state = AppState::new(".".into(), AppConfig::default());
            state.backend = backend;
            apply(&mut state, load_from_reader(backend, log.as_bytes()));
            let texts: Vec<_> = state.items.iter().filter_map(|item| match item {
                StreamItem::User { text, .. } => Some(text.trim()),
                StreamItem::Assistant { markdown, .. } => Some(markdown.trim()),
                _ => None,
            }).collect();
            assert_eq!(texts, ["Fix it", "Fixed."], "{backend:?}");
            assert!(state.companion_comment.is_none());
        }
    }

    #[test]
    fn claude_jsonl_loads_thinking_used_tools_skills_subagents_and_skips_declared_blobs() {
        let jsonl = [
            r#"{"type":"api-request-blob","message":{"role":"system","content":[{"type":"tool_addition","name":"UnusedTool"}]}}"#,
            r#"{"type":"user","isSidechain":false,"message":{"role":"user","content":"Inspect src/main.rs with my skill"}}"#,
            r#"{"type":"assistant","isSidechain":false,"message":{"role":"assistant","content":[{"type":"thinking","thinking":"Let me invoke the skill and read the file."},{"type":"tool_use","id":"t_skill","name":"Skill","input":{"skill":"localcoder"}},{"type":"tool_use","id":"t_read","name":"Read","input":{"file_path":"src/main.rs"}},{"type":"tool_use","id":"t_todo","name":"TodoWrite","input":{"todos":[{"content":"Check entry","status":"completed"}]}},{"type":"tool_use","id":"t_agent","name":"Agent","input":{"description":"Explore","subagent_type":"research"}}]}}"#,
            r#"{"type":"user","isSidechain":false,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t_skill","content":"Skill loaded"},{"type":"tool_result","tool_use_id":"t_read","content":[{"type":"text","text":"fn main() {}"}]}]}}"#,
            r#"{"type":"assistant","isSidechain":true,"parent_tool_use_id":"t_agent","message":{"role":"assistant","content":[{"type":"tool_use","id":"t_child","name":"Grep","input":{"pattern":"main"}},{"type":"text","text":"Found main in src/main.rs"}]}}"#,
            r#"{"type":"user","isSidechain":true,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t_child","content":"src/main.rs:1"}]}}"#,
            r#"{"type":"user","isSidechain":false,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t_agent","content":"Subagent done"}]}}"#,
            r#"{"type":"assistant","isSidechain":false,"message":{"role":"assistant","content":[{"type":"text","text":"Everything looks good."}]}}"#,
        ]
        .join("\n");

        let events = load_from_reader(BackendKind::Claude, jsonl.as_bytes());
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.backend = BackendKind::Claude;
        apply(&mut state, events);

        assert_eq!(state.tools.len(), 5, "only the 5 used tools (no declared/unused tools)");
        assert_eq!(state.tools[0].title, "Skill");
        assert_eq!(state.tools[0].status, ToolCallStatus::Completed);
        assert_eq!(state.tools[0].raw_output, "Skill loaded");
        assert_eq!(state.tools[1].title, "Read");
        assert_eq!(state.tools[1].kind, ToolCallKind::Read);
        assert_eq!(state.tools[1].locations, vec!["src/main.rs"]);
        assert_eq!(state.tools[1].raw_output, "fn main() {}");
        assert_eq!(state.tools[3].id, "t_agent");
        assert!(state.tools[3].is_sub_agent());
        assert_eq!(state.tools[3].agent_text.as_deref(), Some("Found main in src/main.rs"));
        assert_eq!(state.tools[4].parent_id.as_deref(), Some("t_agent"));
        assert_eq!(state.tools[4].status, ToolCallStatus::Completed);
        assert_eq!(state.plan.len(), 1);
        assert_eq!(state.plan[0].content, "Check entry");
        assert!(state.items.iter().any(|i| matches!(i, StreamItem::Assistant { thought, streaming: false, .. } if thought.contains("invoke the skill"))));
        assert!(state.items.iter().any(|i| matches!(i, StreamItem::Assistant { markdown, streaming: false, .. } if markdown.as_str() == "Everything looks good.")));
    }

    #[test]
    fn codex_jsonl_loads_reasoning_used_tools_and_skips_additional_tools() {
        let jsonl = [
            r#"{"type":"response_item","payload":{"type":"additional_tools","role":"developer","tools":[{"name":"unused_tool"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"system prompt"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Check git status"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"Running git status first."}]}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call","call_id":"call_1","name":"exec","status":"completed","input":"git status"}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"call_1","output":[{"type":"input_text","text":"On branch main\n"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call","call_id":"call_2","name":"apply_patch","status":"completed","input":"*** Begin Patch\n*** Update File: src/lib.rs\n*** End Patch"}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"call_2","output":"Success"}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Updated src/lib.rs."}]}}"#,
        ]
        .join("\n");

        let events = load_from_reader(BackendKind::Codex, jsonl.as_bytes());
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.backend = BackendKind::Codex;
        apply(&mut state, events);

        assert_eq!(state.tools.len(), 2, "only the 2 used tools (additional_tools ignored)");
        assert_eq!(state.tools[0].title, "exec");
        assert_eq!(state.tools[0].kind, ToolCallKind::Execute);
        assert_eq!(state.tools[0].raw_input, "git status");
        assert_eq!(state.tools[0].raw_output, "On branch main\n");
        assert_eq!(state.tools[1].title, "apply_patch");
        assert_eq!(state.tools[1].kind, ToolCallKind::Edit);
        assert_eq!(state.tools[1].locations, vec!["src/lib.rs"]);
        assert!(state.tools[1].diff_preview.is_some());
        assert!(state.items.iter().any(|i| matches!(i, StreamItem::User { text, .. } if text == "Check git status")));
        assert!(state.items.iter().any(|i| matches!(i, StreamItem::Assistant { thought, .. } if thought.as_str() == "Running git status first.")));
        assert!(state.items.iter().any(|i| matches!(i, StreamItem::Assistant { markdown, streaming: false, .. } if markdown.as_str() == "Updated src/lib.rs.")));
    }

    #[test]
    fn claude_jsonl_loads_nested_tools_from_subagent_sidecar_file() {
        let dir = std::env::temp_dir().join(format!("acrux-subagent-hist-{}", std::process::id()));
        let sub_dir = dir.join("subagents");
        std::fs::create_dir_all(&sub_dir).unwrap();
        let sub_jsonl = [
            r#"{"type":"user","isSidechain":true,"agentId":"abc123","message":{"role":"user","content":"Find main"}}"#,
            r#"{"type":"assistant","isSidechain":true,"agentId":"abc123","message":{"role":"assistant","content":[{"type":"tool_use","id":"sub_t1","name":"Read","input":{"file_path":"src/main.rs"}}]}}"#,
            r#"{"type":"user","isSidechain":true,"agentId":"abc123","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"sub_t1","content":"fn main() {}"}]}}"#,
            r#"{"type":"assistant","isSidechain":true,"agentId":"abc123","message":{"role":"assistant","content":[{"type":"text","text":"Located main.rs"}]}}"#,
        ]
        .join("\n");
        std::fs::write(sub_dir.join("agent-abc123.jsonl"), sub_jsonl).unwrap();

        let main_jsonl = [
            r#"{"type":"user","isSidechain":false,"message":{"role":"user","content":"Delegate search"}}"#,
            r#"{"type":"assistant","isSidechain":false,"message":{"role":"assistant","content":[{"type":"tool_use","id":"t_agent","name":"Agent","input":{"description":"Find entry"}}]}}"#,
            r#"{"type":"user","isSidechain":false,"toolUseResult":{"agentId":"abc123","status":"completed"},"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t_agent","content":"Done"}]}}"#,
            r#"{"type":"assistant","isSidechain":false,"message":{"role":"assistant","content":[{"type":"text","text":"All set."}]}}"#,
        ]
        .join("\n");

        let events =
            load_from_reader_with_subagents(BackendKind::Claude, main_jsonl.as_bytes(), Some(&sub_dir));
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.backend = BackendKind::Claude;
        apply(&mut state, events);

        assert_eq!(state.tools.len(), 2);
        assert_eq!(state.tools[0].id, "t_agent");
        assert_eq!(state.tools[0].agent_text.as_deref(), Some("Located main.rs"));
        assert_eq!(state.tools[1].id, "sub_t1");
        assert_eq!(state.tools[1].parent_id.as_deref(), Some("t_agent"));
        assert_eq!(state.tools[1].locations, vec!["src/main.rs"]);
        assert_eq!(state.tools[1].status, ToolCallStatus::Completed);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn agy_jsonl_loads_user_thought_tools_and_reply() {
        let jsonl = [
            r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"<USER_REQUEST>\nCheck the build\n</USER_REQUEST>"}"#,
            r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","thinking":"Running cargo check.","tool_calls":[{"name":"run_command","args":{"CommandLine":"cargo check"}}]}"#,
            r#"{"step_index":2,"source":"MODEL","type":"GENERIC","status":"DONE","content":"Command exited with code 0."}"#,
            r#"{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Build succeeded."}"#,
        ]
        .join("\n");

        let events = load_from_reader(BackendKind::Agy, jsonl.as_bytes());
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.backend = BackendKind::Agy;
        apply(&mut state, events);

        assert_eq!(state.tools.len(), 1);
        assert_eq!(state.tools[0].title, "run_command");
        assert_eq!(state.tools[0].raw_output, "Command exited with code 0.");
        assert_eq!(state.tools[0].status, ToolCallStatus::Completed);
        assert!(state.items.iter().any(|i| matches!(i, StreamItem::User { text, .. } if text == "Check the build")));
        assert!(state.items.iter().any(|i| matches!(i, StreamItem::Assistant { thought, .. } if thought.as_str() == "Running cargo check.")));
        assert!(state.items.iter().any(|i| matches!(i, StreamItem::Assistant { markdown, streaming: false, .. } if markdown.as_str() == "Build succeeded.")));
    }
}
