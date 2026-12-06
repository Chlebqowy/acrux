use serde_json::{Value, json};

use super::client::parse_tool_payload;
use super::protocol::extract_content_text;
use super::{AcpEvent, PlanEntry, PlanStatus};

/// The update objects stored by Orbit's bridge in each session's events array.
pub(crate) fn encode(event: &AcpEvent) -> Option<Value> {
    let update = match event {
        AcpEvent::UserMessageChunk(text) => text_update("user_message", text),
        AcpEvent::AgentMessageChunk(text) => text_update("agent_message_chunk", text),
        AcpEvent::AgentThoughtChunk(text) => text_update("agent_thought_chunk", text),
        AcpEvent::ToolCall(call) | AcpEvent::ToolCallUpdate(call) => {
            let kind = if matches!(event, AcpEvent::ToolCall(_)) {
                "tool_call"
            } else {
                "tool_call_update"
            };
            let locations: Vec<_> = call
                .locations
                .iter()
                .map(|location| {
                    if let Some((path, line)) = location.rsplit_once(':')
                        && let Ok(line) = line.parse::<u64>()
                    {
                        return json!({ "path": path, "line": line });
                    }
                    json!({ "path": location })
                })
                .collect();
            let mut update = json!({
                "sessionUpdate": kind,
                "toolCallId": call.tool_call_id,
                "title": call.title,
                "kind": call.kind.map(|kind| kind.as_str()),
                "status": call.status.map(|status| status.as_str()),
                "rawInput": call.raw_input,
                "rawOutput": call.raw_output,
                "content": call.diff_preview.as_ref().map(|diff| vec![json!({
                    "type": "content", "content": { "type": "text", "text": diff },
                })]),
                "locations": locations,
                "parentToolCallId": call.parent_id,
            });
            if let Some(fields) = update.as_object_mut() {
                fields.retain(|_, value| !value.is_null());
            }
            update
        }
        AcpEvent::SubagentMessage { parent_id, text } => json!({
            "sessionUpdate": "subagent_message",
            "parentToolCallId": parent_id,
            "content": { "type": "text", "text": text },
        }),
        AcpEvent::PlanUpdate(entries) => json!({
            "sessionUpdate": "plan",
            "entries": entries.iter().map(|entry| json!({
                "content": entry.content,
                "status": match entry.status {
                    PlanStatus::Completed => "completed",
                    PlanStatus::InProgress => "in_progress",
                    PlanStatus::Pending => "pending",
                },
            })).collect::<Vec<_>>(),
        }),
        AcpEvent::FilesChanged(files) => json!({
            "sessionUpdate": "files_changed",
            "files": files,
        }),
        _ => return None,
    };
    Some(update)
}

fn text_update(kind: &str, text: &str) -> Value {
    json!({ "sessionUpdate": kind, "content": { "type": "text", "text": text } })
}

pub(crate) fn decode(update: &Value) -> Option<AcpEvent> {
    let kind = update.get("sessionUpdate")?.as_str()?;
    let text = || update.get("content").map(extract_content_text).filter(|text| !text.is_empty());
    Some(match kind {
        "user_message" | "user_message_chunk" => AcpEvent::UserMessageChunk(text()?),
        "agent_message_chunk" => AcpEvent::AgentMessageChunk(text()?),
        "agent_thought_chunk" => AcpEvent::AgentThoughtChunk(text()?),
        "tool_call" => AcpEvent::ToolCall(parse_tool_payload(update)),
        "tool_call_update" => AcpEvent::ToolCallUpdate(parse_tool_payload(update)),
        "subagent_message" => AcpEvent::SubagentMessage {
            parent_id: update
                .get("parentToolCallId")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())?
                .to_owned(),
            text: text()?,
        },
        "plan" => AcpEvent::PlanUpdate(
            update
                .get("entries")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let content = entry.get("content")?.as_str()?;
                    if content.is_empty() {
                        return None;
                    }
                    Some(PlanEntry {
                        content: content.to_owned(),
                        status: PlanStatus::from_str_opt(
                            entry.get("status").and_then(Value::as_str),
                        ),
                    })
                })
                .collect(),
        ),
        "files_changed" => {
            let files: Vec<String> = update
                .get("files")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            if files.is_empty() {
                return None;
            }
            AcpEvent::FilesChanged(files)
        }
        _ => return None,
    })
}
