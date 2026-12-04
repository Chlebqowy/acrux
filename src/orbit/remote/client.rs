//! Driving the agent behind another Orbit bridge (a phone's Termux bridge or another PC's).

use anyhow::{Context, Result};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use super::link::PairLink;
use super::tls;
use crate::orbit::acp::protocol::ToolUpdatePayload;
use crate::orbit::acp::{
    AcpEvent, ModeOption, ModelOption, PermissionOption, PermissionRequest, PlanEntry, PlanStatus,
    RawDirection, RawLogEntry, SessionSummary, ToolCallKind, ToolCallStatus,
};

pub struct PeerClient {
    tx: mpsc::UnboundedSender<Value>,
    events: mpsc::UnboundedSender<AcpEvent>,
    task: tokio::task::AbortHandle,
    /// The agent asked of the peer: `agy`, `claude`, `codex` or `local`.
    backend: &'static str,
}

impl PeerClient {
    pub async fn connect(link: &PairLink, backend: &'static str, events: mpsc::UnboundedSender<AcpEvent>) -> Result<Self> {
        if !link.invite.is_empty() && link.token.is_empty() {
            anyhow::bail!("That is an invitation for Orbit on a phone; Acrux needs a link with a token.");
        }
        let base = link.url.trim().trim_end_matches('/');
        let base = match base.split_once("://") {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("wss") => format!("wss://{rest}"),
            Some((_, rest)) => format!("ws://{rest}"),
            None => format!("ws://{base}"),
        };
        let mut request = format!("{base}/ws").into_client_request().context("Not a bridge address")?;
        if !link.token.is_empty() {
            let value = format!("Bearer {}", link.token).parse().context("The token has characters a header can't carry")?;
            request.headers_mut().insert("Authorization", value);
        }
        let pin = (!link.fingerprint.is_empty()).then_some(link.fingerprint.as_str());
        let socket = tokio::time::timeout(std::time::Duration::from_secs(10), tls::connect(request, pin))
            .await
            .context("The bridge did not answer")??;
        let (tx, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(socket, rx, tx.clone(), events.clone(), backend, base));
        Ok(Self { tx, events, task: task.abort_handle(), backend })
    }

    fn send(&self, message: Value) -> Result<()> {
        self.tx.send(message).map_err(|_| anyhow::anyhow!("The bridge connection is closed"))
    }

    pub fn session_new(&self, cwd: &str) -> Result<()> {
        // This computer's folders mean nothing over there: the peer picks its own.
        let _ = cwd;
        self.send(json!({ "type": "session:new", "backend": self.backend }))
    }

    pub fn session_prompt(&self, session_id: &str, text: &str) -> Result<()> {
        self.send(json!({ "type": "session:prompt", "sessionId": session_id, "text": text, "backend": self.backend }))
    }

    pub fn session_cancel(&self, session_id: &str) -> Result<()> {
        self.send(json!({ "type": "session:cancel", "sessionId": session_id }))
    }

    pub fn session_set_mode(&self, session_id: &str, mode_id: &str) -> Result<()> {
        self.send(json!({ "type": "session:set_mode", "sessionId": session_id, "modeId": mode_id, "backend": self.backend }))
    }

    pub fn session_set_model(&self, session_id: &str, model_id: &str) -> Result<()> {
        self.send(json!({ "type": "session:set_model", "sessionId": session_id, "modelId": model_id, "backend": self.backend }))
    }

    pub fn respond_permission(&self, rpc_id: Value, option_id: Option<&str>) -> Result<()> {
        self.send(json!({
            "type": "permission:respond",
            "rpcId": rpc_id,
            "optionId": option_id,
            "cancelled": option_id.is_none()
        }))
    }

    pub fn shutdown(&self) {
        self.task.abort();
        let _ = self.events.send(AcpEvent::Disconnected("Closed the peer connection".to_string()));
    }
}

impl Drop for PeerClient {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn log(events: &mpsc::UnboundedSender<AcpEvent>, direction: RawDirection, payload: &str) {
    let _ = events.send(AcpEvent::RawLog(RawLogEntry {
        timestamp: chrono::Local::now().format("%H:%M:%S%.3f").to_string(),
        direction,
        payload: payload.to_owned(),
    }));
}

/// The chat being driven, as the peer describes it.
fn ready(session: &Value, models: &Value, events: &mpsc::UnboundedSender<AcpEvent>) -> Option<String> {
    let id = session.get("id")?.as_str()?.to_owned();
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let list = |v: Option<&Value>| v.and_then(Value::as_array).filter(|a| !a.is_empty()).cloned();
    let modes = list(session.get("availableModes"))
        .unwrap_or_default()
        .iter()
        .map(|m| ModeOption { id: text(m, "id"), name: text(m, "name"), description: text(m, "description") })
        .collect();
    let models = list(session.get("availableModels"))
        .or_else(|| list(Some(models)))
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let id = m.get("modelId").or_else(|| m.get("id")).and_then(Value::as_str).unwrap_or_default().to_owned();
            ModelOption { id, name: text(m, "name"), description: text(m, "description") }
        })
        .collect();
    let _ = events.send(AcpEvent::SessionReady {
        session_id: id.clone(),
        modes,
        current_mode: session.get("mode").and_then(Value::as_str).map(str::to_owned),
        models,
        current_model: session.get("model").and_then(Value::as_str).map(str::to_owned),
    });
    Some(id)
}

async fn run(
    mut socket: tls::Socket,
    mut outgoing: mpsc::UnboundedReceiver<Value>,
    tx: mpsc::UnboundedSender<Value>,
    events: mpsc::UnboundedSender<AcpEvent>,
    backend: &'static str,
    address: String,
) {
    let _ = events.send(AcpEvent::Connected { agent_name: format!("Peer ({address})"), agent_version: "Orbit bridge".to_string() });
    let mut session = String::new();
    let mut models = Value::Null;
    let ours = |s: &Value| s.get("backend").and_then(Value::as_str).unwrap_or("agy") == backend;
    let reason = loop {
        tokio::select! {
            Some(message) = outgoing.recv() => {
                let text = message.to_string();
                log(&events, RawDirection::Tx, &text);
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break "Could not send to the bridge".to_string();
                }
            }
            incoming = socket.next() => {
                let text = match incoming {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(_))) | None => break "The bridge closed the connection".to_string(),
                    Some(Err(e)) => break e.to_string(),
                    Some(Ok(_)) => continue,
                };
                log(&events, RawDirection::Rx, &text);
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                match v.get("type").and_then(Value::as_str).unwrap_or_default() {
                    "bridge:hello" => {
                        models = v["availableModelsByBackend"][backend].clone();
                        let all = v.get("sessions").and_then(Value::as_array).cloned().unwrap_or_default();
                        let latest = all.iter().filter(|s| ours(s)).max_by_key(|s| s["updatedAt"].as_f64().unwrap_or(0.0) as i64);
                        match latest.and_then(|s| ready(s, &models, &events)) {
                            Some(id) => session = id,
                            None => {
                                let _ = tx.send(json!({ "type": "session:new", "backend": backend }));
                            }
                        }
                        let list = all.iter().filter(|s| ours(s)).filter_map(|s| Some(SessionSummary {
                            id: s.get("id")?.as_str()?.to_string(),
                            title: s["title"].as_str().unwrap_or("Remote session").to_string(),
                            cwd: s["cwd"].as_str().unwrap_or_default().to_string(),
                            updated_at: "peer".to_string(),
                        })).collect();
                        let _ = events.send(AcpEvent::SessionList(list));
                    }
                    "session:created" => {
                        if let Some(id) = ready(&v["session"], &models, &events) {
                            session = id;
                        }
                    }
                    // Another chat of the peer's is not ours to show.
                    _ if v.get("sessionId").or_else(|| v.pointer("/permission/sessionId")).and_then(Value::as_str).is_some_and(|id| id != session) => {}
                    _ => dispatch(&v, &events),
                }
            }
        }
    };
    let _ = events.send(AcpEvent::Disconnected(reason));
}

fn dispatch(msg: &Value, tx: &mpsc::UnboundedSender<AcpEvent>) {
    match msg.get("type").and_then(Value::as_str).unwrap_or_default() {
        "acp:update" => {
            let Some(u) = msg.get("update") else {
                return;
            };
            match u
                .get("sessionUpdate")
                .and_then(Value::as_str)
                .unwrap_or_default()
            {
                "agent_message_chunk" => {
                    if let Some(t) = u.pointer("/content/text").and_then(Value::as_str) {
                        let _ = tx.send(AcpEvent::AgentMessageChunk(t.to_string()));
                    }
                }
                "agent_thought_chunk" => {
                    if let Some(t) = u.pointer("/content/text").and_then(Value::as_str) {
                        let _ = tx.send(AcpEvent::AgentThoughtChunk(t.to_string()));
                    }
                }
                "tool_call" | "tool_call_update" => {
                    let id = u
                        .get("toolCallId")
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_string();
                    let title = u
                        .get("title")
                        .and_then(Value::as_str)
                        .map(ToString::to_string);
                    let status = u
                        .get("status")
                        .and_then(Value::as_str)
                        .map(|s| ToolCallStatus::from_str_opt(Some(s)));
                    let payload = ToolUpdatePayload {
                        tool_call_id: id,
                        title,
                        kind: Some(ToolCallKind::Other),
                        status,
                        raw_input: None,
                        raw_output: u
                            .get("rawOutput")
                            .and_then(Value::as_str)
                            .map(ToString::to_string),
                        diff_preview: None,
                        locations: Vec::new(),
                    };
                    if u.get("sessionUpdate").and_then(Value::as_str) == Some("tool_call") {
                        let _ = tx.send(AcpEvent::ToolCall(payload));
                    } else {
                        let _ = tx.send(AcpEvent::ToolCallUpdate(payload));
                    }
                }
                "plan" => {
                    if let Some(arr) = u.get("entries").and_then(Value::as_array) {
                        let entries = arr
                            .iter()
                            .filter_map(|e| {
                                let content = e.get("content")?.as_str()?.to_string();
                                let status = PlanStatus::from_str_opt(
                                    e.get("status").and_then(Value::as_str),
                                );
                                Some(PlanEntry { content, status })
                            })
                            .collect();
                        let _ = tx.send(AcpEvent::PlanUpdate(entries));
                    }
                }
                _ => {}
            }
        }
        "acp:permission_request" => {
            if let Some(p) = msg.get("permission") {
                let rpc_id = p.get("rpcId").cloned().unwrap_or(Value::Null);
                let title = p
                    .pointer("/toolCall/title")
                    .and_then(Value::as_str)
                    .unwrap_or("Remote tool")
                    .to_string();
                let options = p
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|o| {
                                Some(PermissionOption {
                                    option_id: o.get("optionId")?.as_str()?.to_string(),
                                    name: o.get("name")?.as_str()?.to_string(),
                                    kind: o
                                        .get("kind")
                                        .and_then(Value::as_str)
                                        .unwrap_or("allow_once")
                                        .to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let _ = tx.send(AcpEvent::PermissionRequested(PermissionRequest {
                    rpc_id,
                    session_id: p
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    tool_call_id: title.clone(),
                    title: title.clone(),
                    kind: ToolCallKind::Other,
                    summary: title,
                    raw_input: String::new(),
                    options,
                }));
            }
        }
        "acp:prompt_finished" => {
            let stop_reason = msg
                .get("stopReason")
                .and_then(Value::as_str)
                .unwrap_or("end_turn")
                .to_string();
            let _ = tx.send(AcpEvent::PromptFinished { stop_reason });
        }
        "bridge:error" => {
            let err = msg
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Bridge error")
                .to_string();
            let _ = tx.send(AcpEvent::RpcError {
                context: "peer".to_string(),
                message: err,
            });
        }
        _ => {}
    }
}
