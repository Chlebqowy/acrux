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
    /// Whether it takes images, if known.
    pub images: Option<bool>,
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
    /// Pinned to the top of the session list.
    pub pinned: bool,
}

impl SessionSummary {
    /// Merge a scan into the last known list. Discovery can omit rows it couldn't read or
    /// that fell outside its scan limit.
    pub(crate) fn merge_into(saved: &mut Vec<Self>, discovered: &[Self]) {
        for row in discovered {
            match saved.iter_mut().find(|old| old.matches(row.backend, Some(&row.id))) {
                Some(old) if row.updated_ms >= old.updated_ms => {
                    let pinned = old.pinned || row.pinned;
                    old.clone_from(row);
                    old.pinned = pinned;
                }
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
            pinned: false,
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
            "pending" | "idle" | "waiting" => Self::Pending,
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
    Skipped,
    Failed,
}

impl PlanStatus {
    pub fn from_str_opt(s: Option<&str>) -> Self {
        match s.unwrap_or_default().to_ascii_lowercase().as_str() {
            "completed" | "done" | "success" => Self::Completed,
            "in_progress" | "running" => Self::InProgress,
            "skipped" => Self::Skipped,
            "failed" | "error" | "cancelled" => Self::Failed,
            _ => Self::Pending,
        }
    }

    /// Canonical lowercase ACP/Orbit plan status wire string.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Pending => "○",
            Self::InProgress => "●",
            Self::Completed => "✓",
            Self::Skipped => "–",
            Self::Failed => "×",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanEntry {
    pub content: String,
    pub status: PlanStatus,
}

/// Extracts plan checklist entries from a tool call's title/name and raw JSON input string
/// (`agy`'s `update_steps`, Claude's `TodoWrite`, or Codex's `update_plan`).
pub fn parse_plan_from_tool(title: Option<&str>, raw_input: Option<&str>) -> Option<Vec<PlanEntry>> {
    let raw = raw_input?.trim();
    if raw.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(raw).ok()?;
    parse_plan_from_tool_value(title, Some(&val))
}

/// Extracts plan checklist entries from a tool call's title/name and JSON `Value` input.
pub fn parse_plan_from_tool_value(
    title: Option<&str>,
    raw_input: Option<&Value>,
) -> Option<Vec<PlanEntry>> {
    let name = title?.trim().to_ascii_lowercase();
    let val = raw_input?;
    let parsed_str;
    let obj = match val {
        Value::Object(map) => map,
        Value::String(s) => {
            parsed_str = serde_json::from_str::<Value>(s).ok()?;
            parsed_str.as_object()?
        }
        _ => return None,
    };

    let key = if name == "update_steps"
        || name == "run update_steps"
        || name == "update steps"
        || name.ends_with(" update_steps")
    {
        "steps"
    } else if name == "todowrite" || name == "run todowrite" {
        "todos"
    } else if name == "update_plan" || name == "run update_plan" {
        "plan"
    } else {
        return None;
    };

    let arr = obj.get(key)?.as_array()?;
    let entries: Vec<PlanEntry> = arr
        .iter()
        .filter_map(|item| {
            let content = item
                .get("title")
                .or_else(|| item.get("content"))
                .or_else(|| item.get("step"))
                .and_then(Value::as_str)?
                .trim();
            if content.is_empty() {
                return None;
            }
            let status = PlanStatus::from_str_opt(item.get("status").and_then(Value::as_str));
            Some(PlanEntry {
                content: content.to_owned(),
                status,
            })
        })
        .collect();
    (!entries.is_empty()).then_some(entries)
}

#[derive(Debug, Clone)]
pub struct PermissionOption {
    pub option_id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone)]
pub struct PermissionRequest {
    /// Unique across workers, including agents that restart their RPC counter on every turn.
    pub card_id: u64,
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
    pub fn next_card_id() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }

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

#[cfg(test)]
mod plan_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_agy_update_steps_all_statuses() {
        let raw = json!({
            "steps": [
                { "title": "Inspect ACP stream", "status": "done" },
                { "title": "Wire plan updates", "status": "in_progress" },
                { "title": "Skip old shim", "status": "skipped" },
                { "title": "Broken probe", "status": "failed" },
                { "title": "Verify build", "status": "pending" }
            ]
        });
        let entries = parse_plan_from_tool_value(Some("Run update_steps"), Some(&raw)).unwrap();
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0], PlanEntry { content: "Inspect ACP stream".into(), status: PlanStatus::Completed });
        assert_eq!(entries[1], PlanEntry { content: "Wire plan updates".into(), status: PlanStatus::InProgress });
        assert_eq!(entries[2], PlanEntry { content: "Skip old shim".into(), status: PlanStatus::Skipped });
        assert_eq!(entries[3], PlanEntry { content: "Broken probe".into(), status: PlanStatus::Failed });
        assert_eq!(entries[4], PlanEntry { content: "Verify build".into(), status: PlanStatus::Pending });

        // Also parses JSON-stringified rawInput (as stored in sessions.json).
        let as_str = serde_json::to_string_pretty(&raw).unwrap();
        let from_str = parse_plan_from_tool(Some("update_steps"), Some(&as_str)).unwrap();
        assert_eq!(from_str, entries);
    }

    #[test]
    fn parses_todowrite_and_codex_update_plan_and_ignores_other_tools() {
        let todo = json!({
            "todos": [{ "content": "Run tests", "status": "completed" }]
        });
        let parsed = parse_plan_from_tool_value(Some("TodoWrite"), Some(&todo)).unwrap();
        assert_eq!(parsed, vec![PlanEntry { content: "Run tests".into(), status: PlanStatus::Completed }]);

        let codex = json!({
            "plan": [{ "step": "Patch parser", "status": "in_progress" }]
        });
        let parsed = parse_plan_from_tool_value(Some("update_plan"), Some(&codex)).unwrap();
        assert_eq!(parsed, vec![PlanEntry { content: "Patch parser".into(), status: PlanStatus::InProgress }]);

        let other = json!({ "steps": [{ "title": "Nope", "status": "pending" }] });
        assert!(parse_plan_from_tool_value(Some("read_file"), Some(&other)).is_none());
    }
}
