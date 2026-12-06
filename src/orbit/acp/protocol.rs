#![allow(dead_code)]
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: Value,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcNotification {
    pub jsonrpc: String,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(default)]
    pub data: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct ModeOption {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Default)]
pub struct ModelOption {
    pub id: String,
    pub name: String,
    pub description: String,
    pub efforts: Vec<String>,
    /// True for restricted models (e.g. verified organizations only).
    pub restricted: bool,
}

#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub backend: crate::orbit::backend::BackendKind,
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub updated_at: String,
    /// Unix milliseconds for sorting the merged, cross-agent list.
    pub updated_ms: i64,
}

impl SessionSummary {
    /// Merge a scan into the last known list. Discovery can omit rows it couldn't read or
    /// that fell outside its scan limit.
    pub(crate) fn merge_into(saved: &mut Vec<Self>, discovered: &[Self]) {
        for row in discovered {
            match saved.iter_mut().find(|old| old.matches(row.backend, Some(&row.id))) {
                Some(old) if row.updated_ms >= old.updated_ms => old.clone_from(row),
                Some(_) => {}
                None => saved.push(row.clone()),
            }
        }
    }

    pub fn key(&self) -> String {
        format!("{}:{}", self.backend.short_label(), self.id)
    }

    pub fn matches(&self, backend: crate::orbit::backend::BackendKind, id: Option<&str>) -> bool {
        self.backend == backend && id == Some(self.id.as_str())
    }
}

#[cfg(test)]
mod session_tests {
    use super::SessionSummary;
    use crate::orbit::backend::BackendKind;

    fn summary(backend: BackendKind, id: &str, updated_ms: i64) -> SessionSummary {
        SessionSummary {
            backend,
            id: id.into(),
            title: id.into(),
            cwd: String::new(),
            updated_at: String::new(),
            updated_ms,
        }
    }

    #[test]
    fn partial_session_refresh_merges_newer_rows_and_keeps_missing_ones() {
        let mut saved = vec![
            summary(BackendKind::Codex, "same-id", 10),
            summary(BackendKind::Claude, "same-id", 20),
        ];
        SessionSummary::merge_into(&mut saved, &[]);
        SessionSummary::merge_into(&mut saved, &[
            summary(BackendKind::Codex, "same-id", 30),
            summary(BackendKind::Agy, "new", 40),
            summary(BackendKind::Codex, "same-id", 5),
        ]);
        assert_eq!(saved.len(), 3);
        assert_eq!(saved[0].updated_ms, 30);
        assert_eq!(saved[1].updated_ms, 20);
        assert_eq!(saved[2].id, "new");
    }
}

#[derive(Debug, Clone)]
pub struct SlashCommandInfo {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCallKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    Agent,
    Other,
}

impl ToolCallKind {
    pub fn from_str_opt(s: Option<&str>) -> Self {
        match s.unwrap_or_default().to_ascii_lowercase().as_str() {
            "read" => Self::Read,
            "edit" | "write" => Self::Edit,
            "delete" => Self::Delete,
            "move" => Self::Move,
            "search" => Self::Search,
            "execute" | "shell" | "command" => Self::Execute,
            "think" => Self::Think,
            "fetch" | "web" => Self::Fetch,
            "agent" | "subagent" | "sub-agent" => Self::Agent,
            _ => Self::Other,
        }
    }

    /// Canonical lowercase ACP kind wire string (matches [`Self::from_str_opt`] and mobile).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::Delete => "delete",
            Self::Move => "move",
            Self::Search => "search",
            Self::Execute => "execute",
            Self::Think => "think",
            Self::Fetch => "fetch",
            Self::Agent => "agent",
            Self::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::Delete => "delete",
            Self::Move => "move",
            Self::Search => "search",
            Self::Execute => "exec",
            Self::Think => "think",
            Self::Fetch => "fetch",
            Self::Agent => "agent",
            Self::Other => "tool",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCallStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
}

impl ToolCallStatus {
    pub fn from_str_opt(s: Option<&str>) -> Self {
        match s.unwrap_or_default().to_ascii_lowercase().as_str() {
            "pending" => Self::Pending,
            "in_progress" | "running" => Self::InProgress,
            "completed" | "done" | "success" => Self::Completed,
            "failed" | "error" | "denied" | "cancelled" => Self::Failed,
            _ => Self::InProgress,
        }
    }

    /// Canonical lowercase ACP status wire string (matches [`Self::from_str_opt`] and mobile).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Pending | Self::InProgress)
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Pending => "○",
            Self::InProgress => "●",
            Self::Completed => "✓",
            Self::Failed => "×",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::InProgress => "Running",
            Self::Completed => "Done",
            Self::Failed => "Failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStatus {
    Pending,
    InProgress,
    Completed,
}

impl PlanStatus {
    pub fn from_str_opt(s: Option<&str>) -> Self {
        match s.unwrap_or_default().to_ascii_lowercase().as_str() {
            "completed" | "done" => Self::Completed,
            "in_progress" | "running" => Self::InProgress,
            _ => Self::Pending,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Pending => "○",
            Self::InProgress => "●",
            Self::Completed => "✓",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlanEntry {
    pub content: String,
    pub status: PlanStatus,
}

#[derive(Debug, Clone)]
pub struct PermissionOption {
    pub option_id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone)]
pub struct PermissionRequest {
    pub rpc_id: Value,
    pub session_id: String,
    pub tool_call_id: String,
    pub title: String,
    pub kind: ToolCallKind,
    pub summary: String,
    pub raw_input: String,
    pub options: Vec<PermissionOption>,
}

impl PermissionRequest {
    pub fn find_option(&self, preferred_kinds: &[&str]) -> Option<&PermissionOption> {
        for wanted in preferred_kinds {
            if let Some(opt) = self
                .options
                .iter()
                .find(|o| o.kind.eq_ignore_ascii_case(wanted))
            {
                return Some(opt);
            }
        }
        None
    }
}

#[derive(Debug, Clone)]
pub struct ToolUpdatePayload {
    pub tool_call_id: String,
    pub title: Option<String>,
    pub kind: Option<ToolCallKind>,
    pub status: Option<ToolCallStatus>,
    pub raw_input: Option<String>,
    pub raw_output: Option<String>,
    pub diff_preview: Option<String>,
    pub locations: Vec<String>,
    pub parent_id: Option<String>,
}

/// Extract text from an ACP content block or array of content blocks.
pub fn extract_content_text(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    if let Some(obj) = v.as_object() {
        if let Some(text) = obj.get("text").and_then(Value::as_str) {
            return text.to_string();
        }
        if let Some(inner) = obj.get("content") {
            return extract_content_text(inner);
        }
        if obj.get("type").and_then(Value::as_str) == Some("diff") {
            let path = obj.get("path").and_then(Value::as_str).unwrap_or("file");
            let old_text = obj.get("oldText").and_then(Value::as_str).unwrap_or("");
            let new_text = obj.get("newText").and_then(Value::as_str).unwrap_or("");
            return format_simple_diff(path, old_text, new_text);
        }
    }
    if let Some(arr) = v.as_array() {
        let parts: Vec<String> = arr
            .iter()
            .map(extract_content_text)
            .filter(|s| !s.is_empty())
            .collect();
        return parts.join("\n");
    }
    String::new()
}

pub fn format_simple_diff(path: &str, old_text: &str, new_text: &str) -> String {
    let mut out = format!("--- {path}\n+++ {path}\n");
    for line in old_text.lines().take(20) {
        out.push('-');
        out.push_str(line);
        out.push('\n');
    }
    for line in new_text.lines().take(20) {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    out
}

pub fn pretty_json_compact(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}
