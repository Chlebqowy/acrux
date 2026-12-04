//! Engine state → what linked phones are sent.

use serde_json::{Value, json};

use super::{RemoteServer, RemoteSnapshot};
use crate::orbit::acp::{AcpEvent, PermissionRequest, PlanEntry, PlanStatus};
use crate::orbit::backend::BackendKind;
use crate::orbit::state::{AppState, ConnectionState, StreamItem, ToolCallRecord};

pub fn backend_id(backend: BackendKind) -> &'static str {
    match backend {
        BackendKind::Agy => "agy",
        BackendKind::Claude => "claude",
        BackendKind::Codex => "codex",
        BackendKind::Local => "local",
    }
}

fn chunk(kind: &str, text: &str) -> Value {
    json!({ "sessionUpdate": kind, "content": { "type": "text", "text": text } })
}

fn tool(tc: &ToolCallRecord) -> Value {
    json!({
        "sessionUpdate": "tool_call", "toolCallId": tc.id, "title": tc.title,
        "kind": tc.kind.label().to_ascii_lowercase(), "status": tc.status.label().to_ascii_lowercase(),
        "rawInput": tc.raw_input, "rawOutput": tc.raw_output
    })
}

fn plan(entries: &[PlanEntry]) -> Value {
    json!({
        "sessionUpdate": "plan",
        "entries": entries.iter().map(|e| json!({
            "content": e.content,
            "status": match e.status {
                PlanStatus::Completed => "completed",
                PlanStatus::InProgress => "in_progress",
                PlanStatus::Pending => "pending",
            }
        })).collect::<Vec<_>>()
    })
}

fn permission(p: &PermissionRequest) -> Value {
    json!({
        "rpcId": p.rpc_id,
        "toolCall": { "toolCallId": p.tool_call_id, "title": p.title, "kind": p.kind.label(), "rawInput": p.raw_input },
        "options": p.options.iter().map(|o| json!({ "optionId": o.option_id, "name": o.name, "kind": o.kind })).collect::<Vec<_>>()
    })
}

pub fn snapshot(state: &AppState) -> RemoteSnapshot {
    let mut history = Vec::new();
    for item in &state.items {
        match item {
            StreamItem::User { text, .. } => history.push(chunk("user_message", text)),
            StreamItem::Assistant { thought, markdown, .. } => {
                if !thought.is_empty() {
                    history.push(chunk("agent_thought_chunk", thought));
                }
                if !markdown.is_empty() {
                    history.push(chunk("agent_message_chunk", markdown));
                }
            }
            StreamItem::ToolInline { tool_call_id } => {
                if let Some(tc) = state.tools.iter().find(|t| &t.id == tool_call_id) {
                    history.push(tool(tc));
                }
            }
            StreamItem::SystemNote { .. } => {}
        }
    }
    if !state.plan.is_empty() {
        history.push(plan(&state.plan));
    }
    RemoteSnapshot {
        host: super::server::host_name(),
        cwd: state.cwd.clone(),
        title: state.workspace_short_name(),
        backend: backend_id(state.backend).to_owned(),
        model_id: state.current_model.clone(),
        mode_id: state.current_mode.clone(),
        ready: state.connection == ConnectionState::Connected && state.session_id.is_some(),
        turn_active: state.turn_active,
        modes: state.modes.iter().map(|m| json!({ "id": m.id, "name": m.name, "description": m.description })).collect(),
        models: state.models.iter().map(|m| json!({ "id": m.id, "name": m.name, "description": m.description })).collect(),
        permissions: state.pending_permission.iter().map(permission).collect(),
        history,
    }
}

/// Streams a live agent event to linked phones. Permissions travel with the snapshot.
pub fn mirror_event(ev: &AcpEvent, server: &RemoteServer) {
    let update = |update: Value| server.emit("acp:update", json!({ "update": update }));
    let tool_update = |kind: &str, tc: &crate::orbit::acp::protocol::ToolUpdatePayload| {
        let mut u = json!({ "sessionUpdate": kind, "toolCallId": tc.tool_call_id });
        if let Some(title) = &tc.title {
            u["title"] = title.clone().into();
        }
        if let Some(status) = tc.status {
            u["status"] = status.label().to_ascii_lowercase().into();
        }
        if let Some(output) = &tc.raw_output {
            u["rawOutput"] = output.clone().into();
        }
        u
    };
    match ev {
        AcpEvent::AgentMessageChunk(text) => update(chunk("agent_message_chunk", text)),
        AcpEvent::AgentThoughtChunk(text) => update(chunk("agent_thought_chunk", text)),
        AcpEvent::ToolCall(tc) => update(tool_update("tool_call", tc)),
        AcpEvent::ToolCallUpdate(tc) => update(tool_update("tool_call_update", tc)),
        AcpEvent::PlanUpdate(entries) => update(plan(entries)),
        AcpEvent::PromptFinished { stop_reason } => {
            server.emit("acp:prompt_finished", json!({ "stopReason": stop_reason }));
        }
        _ => {}
    }
}
