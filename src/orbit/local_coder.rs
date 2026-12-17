//! The local coder: one `coder agent --json-stream --review` run per message (it plans first and
//! reviews its work). The prompt and the earlier
//! conversation go in over stdin; tool calls, approval requests, status and the answer come back
//! as JSON lines. Close stdin on completion and terminate the process on cancellation.

use crate::orbit::acp::protocol::ToolUpdatePayload;
use crate::orbit::acp::{
    AcpEvent, PermissionOption, PermissionRequest, RawDirection, RawLogEntry, ToolCallKind,
    ToolCallStatus,
};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

/// Answers to approval requests, shared with the client that receives the user's choice.
#[derive(Default)]
pub struct Approvals {
    /// The running turn's waiting request: its id, its tool and where the answer goes.
    waiting: Mutex<Option<(String, String, mpsc::UnboundedSender<bool>)>>,
    /// Tools the user allowed for the rest of this conversation.
    always: Mutex<HashSet<String>>,
}

impl Approvals {
    pub fn respond(&self, rpc_id: &Value, option_id: Option<&str>) -> bool {
        let Ok(mut waiting) = self.waiting.lock() else { return false };
        if waiting.as_ref().is_none_or(|(id, ..)| Some(id.as_str()) != rpc_id.as_str()) {
            return false;
        }
        let Some((_, tool, reply)) = waiting.take() else { return false };
        if reply.send(matches!(option_id, Some("allow_once" | "allow_always"))).is_err() {
            return false;
        }
        if option_id == Some("allow_always")
            && let Ok(mut always) = self.always.lock()
        {
            always.insert(tool);
        }
        true
    }

    pub fn forget(&self) {
        if let Ok(mut always) = self.always.lock() {
            always.clear();
        }
    }
}

/// `coder`, without a console window.
pub fn coder_command() -> Command {
    let mut cmd = Command::new(if cfg!(target_os = "windows") { "coder.cmd" } else { "coder" });
    cmd.envs(crate::orbit::credit::env(crate::orbit::backend::BackendKind::Local));
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    cmd
}

fn tool_kind(tool: &str) -> ToolCallKind {
    match tool {
        "read_file" => ToolCallKind::Read,
        "search" => ToolCallKind::Search,
        "write_file" | "edit_file" => ToolCallKind::Edit,
        "run_command" => ToolCallKind::Execute,
        _ => ToolCallKind::Other,
    }
}

fn status_text(state: &str) -> &'static str {
    match state {
        "starting" => "Starting local coder…",
        "reviewing" => "Reviewing its work…",
        "planning" => "Planning…",
        _ => "Thinking…",
    }
}

fn option(id: &str, name: &str) -> PermissionOption {
    PermissionOption { option_id: id.to_string(), name: name.to_string(), kind: id.to_string() }
}

/// The tool card of a `tool` event.
fn tool_payload(event: &Value, id: &str, cwd: &str) -> ToolUpdatePayload {
    let text = |key: &str| event[key].as_str().unwrap_or_default();
    let tool = text("tool");
    let kind = tool_kind(tool);
    let path = event["path"].as_str();
    let raw_input = match path {
        Some(path) => json!({ "file_path": path }),
        None => json!({ "command": text("summary") }),
    };
    ToolUpdatePayload {
        tool_call_id: id.to_string(),
        title: Some(tool.to_string()),
        kind: Some(kind),
        status: Some(ToolCallStatus::InProgress),
        raw_input: Some(raw_input.to_string()),
        raw_output: None,
        diff_preview: event["diff"].as_str().map(ToString::to_string),
        locations: path
            .map(|p| std::path::Path::new(cwd).join(p).to_string_lossy().into_owned())
            .into_iter()
            .collect(),
        parent_id: None,
    }
}

/// Runs one turn and returns the answer. `history` is the conversation before `prompt`.
pub async fn run_coder_agent(
    cwd: &str,
    prompt: &str,
    history: &[Value],
    approvals: &Arc<Approvals>,
    tx: &mpsc::UnboundedSender<AcpEvent>,
) -> Result<String> {
    let mut child = coder_command()
        .args(["agent", "--json-stream", "--review"])
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not start `coder`")?;
    let mut stdin = child.stdin.take().context("coder has no stdin")?;
    let stdout = child.stdout.take().context("coder has no stdout")?;
    let stderr = child.stderr.take().context("coder has no stderr")?;
    let errors = tokio::spawn(async move {
        let mut bytes = Vec::new();
        super::shell_run::read_tail(Some(stderr), &mut bytes, 16_384).await;
        String::from_utf8_lossy(&bytes).trim().to_string()
    });

    let request = json!({ "prompt": prompt, "history": history, "exit_on_eof": true });
    stdin.write_all(format!("{request}\n").as_bytes()).await?;
    stdin.flush().await?;

    let run = chrono::Utc::now().timestamp_millis();
    let mut lines = BufReader::new(stdout).lines();
    let mut result = None;
    let mut tool_title = String::new();
    while let Some(line) = lines.next_line().await? {
        let _ = tx.send(AcpEvent::RawLog(RawLogEntry {
            timestamp: chrono::Local::now().format("%H:%M:%S%.3f").to_string(),
            direction: RawDirection::Rx,
            payload: line.clone(),
        }));
        let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
        let number = event["id"].as_u64().unwrap_or(0);
        let id = format!("local-{run}-{number}");
        let text = |key: &str| event[key].as_str().unwrap_or_default().to_string();
        match event["event"].as_str().unwrap_or_default() {
            "status" => {
                let _ = tx.send(AcpEvent::LocalStatus(status_text(&text("state")).to_string()));
            }
            "thought" => {
                let _ = tx.send(AcpEvent::AgentThoughtChunk(text("text")));
            }
            "tool" => {
                tool_title = text("tool");
                let _ = tx.send(AcpEvent::LocalStatus(String::new()));
                let _ = tx.send(AcpEvent::ToolCall(tool_payload(&event, &id, cwd)));
            }
            "permission" => {
                let tool = text("tool");
                let allowed = if approvals.always.lock().is_ok_and(|a| a.contains(&tool)) {
                    true
                } else {
                    let (reply, mut answer) = mpsc::unbounded_channel();
                    if let Ok(mut waiting) = approvals.waiting.lock() {
                        *waiting = Some((id.clone(), tool, reply));
                    }
                    let summary = text("summary");
                    let _ = tx.send(AcpEvent::LocalStatus(String::new()));
                    let _ = tx.send(AcpEvent::PermissionRequested(PermissionRequest {
                        card_id: PermissionRequest::next_card_id(),
                        rpc_id: Value::String(id.clone()),
                        session_id: "local-live".to_string(),
                        tool_call_id: id,
                        title: tool_title.clone(),
                        kind: tool_kind(&tool_title),
                        raw_input: json!({ "command": summary }).to_string(),
                        summary,
                        options: vec![
                            option("allow_once", "Allow once"),
                            option("allow_always", "Always allow"),
                            option("reject_once", "Deny"),
                        ],
                    }));
                    answer.recv().await.unwrap_or(false)
                };
                let reply = json!({ "id": number, "allow": allowed });
                stdin.write_all(format!("{reply}\n").as_bytes()).await?;
                stdin.flush().await?;
            }
            "result" => {
                let ok = event["ok"].as_bool().unwrap_or(false);
                let _ = tx.send(AcpEvent::ToolCallUpdate(ToolUpdatePayload {
                    tool_call_id: id,
                    title: None,
                    kind: None,
                    status: Some(if ok { ToolCallStatus::Completed } else { ToolCallStatus::Failed }),
                    raw_input: None,
                    raw_output: Some(text("output")),
                    diff_preview: None,
                    locations: Vec::new(),
                    parent_id: None,
                }));
            }
            "answer" => {
                result = Some(text("content"));
                break;
            }
            _ => {}
        }
    }

    drop(stdin);
    drop(lines);
    let status = reap(&mut child).await?;
    if let Some(answer) = result {
        errors.abort();
        return Ok(answer);
    }
    let errors = tokio::time::timeout(std::time::Duration::from_secs(1), errors)
        .await.ok().and_then(Result::ok).unwrap_or_default();
    let tail: Vec<&str> = errors.lines().rev().take(6).collect();
    if tail.is_empty() {
        anyhow::bail!("coder ended without an answer ({status})");
    }
    anyhow::bail!("{}", tail.into_iter().rev().collect::<Vec<_>>().join("\n"))
}

async fn reap(child: &mut tokio::process::Child) -> std::io::Result<std::process::ExitStatus> {
    match tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await {
        Ok(status) => status,
        Err(_) => {
            child.start_kill()?;
            child.wait().await
        }
    }
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn non_cooperative_coder_is_reaped() {
    let mut child = Command::new("sleep").arg("60").kill_on_drop(true).spawn().unwrap();
    assert!(!reap(&mut child).await.unwrap().success());
    assert!(child.id().is_none());
}
