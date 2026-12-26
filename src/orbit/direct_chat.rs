//! A direct API session as an agent client: Orbit mobile's `android-egui/src/direct_chat.rs`,
//! speaking Acrux's `AcpEvent`s. Transcripts, titles and the session list are the engine's own
//! (`session_journal` / `session_store`), so only the messages sent to the API are kept here.

use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;
use tokio::sync::mpsc;

use crate::orbit::acp::{AcpEvent, ModeOption, ModelOption};
use crate::orbit::backend::{BackendKind, ResumeMode};
use crate::orbit::direct_api::{ApiEvent, ApiMessage, ApiRequest, stream_chat};
use crate::orbit::direct_settings::{self, DirectApiSettings};
use crate::orbit::direct_usage;
use crate::ui::tos::ApiProvider;

const PREFIX: &str = "direct-";

pub(crate) fn is_direct_session(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// Whether `resume` belongs to the API: a direct session, or a new one while the API is on.
/// A CLI conversation stays with its CLI.
pub(crate) fn wants(backend: BackendKind, resume: &ResumeMode) -> bool {
    match resume {
        ResumeMode::ResumeId(id) => is_direct_session(id),
        _ => direct_settings::ready(backend),
    }
}

#[derive(Default)]
struct Chat {
    id: String,
    model: String,
    /// The folder the chat works in: the project its usage is counted under.
    project: String,
    messages: Vec<ApiMessage>,
}

impl Chat {
    /// Snapshot attribution while building the request. The next selection may
    /// change before this turn finishes streaming.
    fn usage_turn(&self, backend: BackendKind) -> direct_usage::Turn {
        direct_usage::Turn {
            provider: backend.short_label().to_owned(),
            model: self.model.clone(),
            project: self.project.clone(),
            session: self.id.clone(),
            ..Default::default()
        }
    }
}

fn lock(chat: &Mutex<Chat>) -> MutexGuard<'_, Chat> {
    chat.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct DirectClient {
    backend: BackendKind,
    chat: Arc<Mutex<Chat>>,
    events: mpsc::UnboundedSender<AcpEvent>,
    task: Mutex<Option<tokio::task::AbortHandle>>,
}

fn new_id(backend: BackendKind) -> String {
    format!("{PREFIX}{}-{}", backend.short_label(), chrono::Utc::now().timestamp_micros())
}

/// The saved conversation, as the API takes it.
fn saved_messages(backend: BackendKind, id: &str) -> Vec<ApiMessage> {
    let Ok((events, _)) = crate::orbit::session_store::load_session(backend, id) else {
        return Vec::new();
    };
    let events: Vec<Value> = events.iter().filter_map(|e| serde_json::to_value(e).ok()).collect();
    crate::orbit::session_store::local_messages(&events)
        .iter()
        .map(|m| ApiMessage {
            role: m["role"].as_str().unwrap_or("user").to_owned(),
            text: m["content"].as_str().unwrap_or_default().to_owned(),
        })
        // The history is capped: it has to open with the user's turn.
        .skip_while(|m| m.role != "user")
        .collect()
}

/// The presets and whatever "Test & fetch models" found.
fn models(provider: ApiProvider, settings: &DirectApiSettings) -> Vec<ModelOption> {
    let entry = settings.entry(provider);
    let current = entry.effective_model(provider);
    let presets = provider.preset_models().iter().map(|&(id, name)| (id.to_owned(), name.to_owned()));
    let fetched = entry.cached_models.iter().map(|m| (m.id.clone(), m.name.clone()));
    let mut out: Vec<ModelOption> = Vec::new();
    for (id, name) in presets.chain(fetched).chain([(current.clone(), current)]) {
        if !id.is_empty() && !out.iter().any(|m| m.id == id) {
            let description = "Direct API".to_owned();
            // The chats are text only.
            out.push(ModelOption { id, name, description, images: Some(false), ..ModelOption::default() });
        }
    }
    out
}

fn modes() -> Vec<ModeOption> {
    vec![ModeOption {
        id: "chat".to_owned(),
        name: "Chat".to_owned(),
        description: "Direct API: replies only, no tools or file access".to_owned(),
    }]
}

impl DirectClient {
    pub(crate) fn start(
        backend: BackendKind,
        resume: &ResumeMode,
        model: Option<&str>,
        cwd: &str,
        events: mpsc::UnboundedSender<AcpEvent>,
    ) -> Self {
        let provider = ApiProvider::from_backend(backend);
        let settings = DirectApiSettings::load();
        let models = models(provider, &settings);
        // A model picked for a CLI means nothing to the API.
        let model = model
            .filter(|m| models.iter().any(|row| row.id == *m))
            .map_or_else(|| settings.entry(provider).effective_model(provider), str::to_owned);
        let (id, messages) = match resume {
            ResumeMode::ResumeId(id) => (id.clone(), saved_messages(backend, id)),
            _ => (new_id(backend), Vec::new()),
        };
        let _ = events.send(AcpEvent::Connected {
            agent_name: provider.label().to_owned(),
            agent_version: "Direct HTTPS".to_owned(),
        });
        let _ = events.send(AcpEvent::SessionReady {
            session_id: id.clone(),
            modes: modes(),
            current_mode: Some("chat".to_owned()),
            models,
            current_model: Some(model.clone()),
        });
        Self {
            backend,
            chat: Arc::new(Mutex::new(Chat { id, model, project: cwd.to_owned(), messages })),
            events,
            task: Mutex::new(None),
        }
    }

    fn ready_event(&self) {
        let chat = lock(&self.chat);
        let _ = self.events.send(AcpEvent::SessionReady {
            session_id: chat.id.clone(),
            modes: Vec::new(),
            current_mode: None,
            models: Vec::new(),
            current_model: Some(chat.model.clone()),
        });
    }

    pub fn reset_session(&self) {
        self.cancel();
        {
            let mut chat = lock(&self.chat);
            chat.id = new_id(self.backend);
            chat.messages.clear();
        }
        self.ready_event();
    }

    pub fn load_chat(&self, id: &str) {
        if !is_direct_session(id) {
            return;
        }
        self.cancel();
        {
            let mut chat = lock(&self.chat);
            chat.messages = saved_messages(self.backend, id);
            id.clone_into(&mut chat.id);
        }
        self.ready_event();
    }

    pub fn set_model(&self, model: &str) {
        model.clone_into(&mut lock(&self.chat).model);
    }

    pub fn cancel(&self) {
        if let Ok(mut task) = self.task.lock()
            && let Some(handle) = task.take()
        {
            handle.abort();
        }
    }

    /// Sends the conversation. The key is read from disk each time, so turning the API off or
    /// changing the key applies at once.
    pub fn send_prompt(&self, text: &str) -> anyhow::Result<()> {
        self.cancel();
        let provider = ApiProvider::from_backend(self.backend);
        let settings = DirectApiSettings::load();
        let entry = settings.entry(provider);
        if !entry.is_ready(provider) {
            anyhow::bail!("{} is off. Enable it in Settings > Accounts.", provider.label());
        }
        let stored_text = crate::orbit::title::strip_injected_instruction(text).to_owned();
        let (request, turn) = {
            let mut chat = lock(&self.chat);
            let mut wire_messages = chat.messages.clone();
            wire_messages.push(ApiMessage { role: "user".to_owned(), text: text.to_owned() });
            chat.messages.push(ApiMessage { role: "user".to_owned(), text: stored_text });
            let turn = chat.usage_turn(self.backend);
            let request = ApiRequest {
                provider,
                api_key: entry.api_key.clone(),
                base_url: entry.effective_base_url(provider),
                model: turn.model.clone(),
                messages: wire_messages,
            };
            (request, turn)
        };
        let (chat, events) = (self.chat.clone(), self.events.clone());
        let handle = tokio::spawn(async move {
            // Kept as it arrives, so a stopped reply stays part of the conversation.
            let mut replied = false;
            let mut emit = |event| match event {
                ApiEvent::AgentChunk(piece) => {
                    let mut chat = lock(&chat);
                    if !std::mem::replace(&mut replied, true) {
                        chat.messages.push(ApiMessage { role: "assistant".to_owned(), text: String::new() });
                    }
                    if let Some(reply) = chat.messages.last_mut() {
                        reply.text.push_str(&piece);
                    }
                    let _ = events.send(AcpEvent::AgentMessageChunk(piece));
                }
                ApiEvent::ThoughtChunk(piece) => {
                    let _ = events.send(AcpEvent::AgentThoughtChunk(piece));
                }
            };
            match stream_chat(&request, &mut emit).await {
                Ok(usage) => {
                    direct_usage::record(turn, usage);
                    {
                        let mut chat = lock(&chat);
                        if let Some(reply) = chat.messages.last_mut()
                            && reply.role == "assistant"
                        {
                            let (_, clean) = crate::orbit::title::strip_leading_tag(&reply.text);
                            let clean = crate::orbit::companion::strip(clean);
                            if clean.len() != reply.text.len() {
                                reply.text = clean.into_owned();
                            }
                        }
                    }
                    let _ = events.send(AcpEvent::UsageUpdated {
                        used_tokens: usage.input_tokens + usage.output_tokens,
                        max_tokens: 0,
                        turn_cost: None,
                        tokens_per_sec: None,
                    });
                    let _ = events.send(AcpEvent::PromptFinished { stop_reason: "end_turn".to_owned() });
                }
                Err(message) => {
                    let context = provider.label().to_owned();
                    let _ = events.send(AcpEvent::RpcError { context, message });
                }
            }
        });
        if let Ok(mut task) = self.task.lock() {
            *task = Some(handle.abort_handle());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_flight_usage_follows_the_request_after_a_model_change() {
        let mut chat = Chat {
            id: "original".into(),
            model: "first".into(),
            project: "/work".into(),
            ..Default::default()
        };
        let turn = chat.usage_turn(BackendKind::Claude);
        chat.model = "second".into();
        chat.id = "next".into();
        assert_eq!(turn.model, "first");
        assert_eq!(turn.session, "original");
        assert_eq!(turn.project, "/work");
        assert_eq!(chat.usage_turn(BackendKind::Claude).model, "second");
    }
}
