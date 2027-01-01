//! What a linked bridge says about itself (`bridge:hello`, session rows, `models:list`,
//! `local:status`), and how a peer tab shows it. Mirrors Orbit mobile's `connection.rs`
//! (`ServerEvent::Hello`, `models_for`).

use std::collections::HashMap;

use serde_json::Value;

use crate::orbit::acp::{ModeOption, ModelOption};
use crate::orbit::agents::AgentAvailability;
use crate::orbit::backend::BackendKind;
use crate::orbit::modes;
use crate::orbit::state::{AppState, ConnectionState, QueuedPrompt, StreamItem};
use crate::orbit::usage::LimitsSnapshot;

const AGENTS: [(BackendKind, &str); 5] = [
    (BackendKind::Agy, "agyAvailable"),
    (BackendKind::Claude, "claudeAvailable"),
    (BackendKind::Codex, "codexAvailable"),
    (BackendKind::Kimi, "kimiAvailable"),
    (BackendKind::Local, "localAvailable"),
];

/// One conversation's settings on the peer.
#[derive(Debug, Clone, Default)]
pub struct PeerSettings {
    modes: Vec<ModeOption>,
    mode: String,
    models: Vec<ModelOption>,
    model: String,
    effort: String,
}

/// What the linked computer reported.
#[derive(Debug, Clone, Default)]
pub struct PeerInfo {
    filename_colors: Value,
    available: HashMap<BackendKind, bool>,
    models: HashMap<BackendKind, Vec<ModelOption>>,
    sessions: HashMap<String, PeerSettings>,
    workspace: String,
    /// CLI versions, and the bridge's own.
    versions: HashMap<BackendKind, String>,
    bridge: String,
    limits: Value,
    /// It answers `image:read` and `image:upload`.
    pub(crate) images: bool,
    /// The host lists the session `flow` feature (`/pause`, `/resend`, `/rollover` act there).
    pub(crate) flow: bool,
    /// A pause checkpoint waits on the host.
    pub(crate) flow_paused: bool,
}

#[derive(Debug, Clone)]
pub enum PeerChange {
    StartupReady,
    Hello(Box<PeerInfo>),
    Sessions(HashMap<String, PeerSettings>),
    Models(BackendKind, Vec<ModelOption>),
    Local(bool),
    /// A conversation's waiting messages: text, and the id it can be edited by.
    Queue(String, Vec<(String, Option<String>)>),
    /// `usage:limits`, by agent.
    Limits(Value),
    Versions(HashMap<BackendKind, String>, String),
    /// A conversation moved to another folder.
    Cwd(String, String),
    /// A prompt started over there (a queued one, or another device's).
    Prompt(String),
    Notice(String),
    /// `flow:state`: whether the host's work is paused.
    FlowPaused(bool),
}

/// `versionInfo`: each agent's version, and the bridge's.
fn versions(info: &Value) -> (HashMap<BackendKind, String>, String) {
    let agents = AGENTS.iter()
        .filter_map(|&(kind, _)| Some((kind, info["agents"][kind.short_label()]["version"].as_str()?.to_owned())))
        .collect();
    let bridge = match (info["bridgeVersion"].as_str(), info["bridgeCompat"].as_u64()) {
        (Some(version), Some(compat)) => format!("v{version} · P{compat}"),
        (Some(version), None) => format!("v{version}"),
        _ => String::new(),
    };
    (agents, bridge)
}

pub(super) fn change(msg: &Value) -> Option<PeerChange> {
    Some(match msg["type"].as_str()? {
        "acp:queue" => {
            let ids = &msg["queuedEditIds"];
            let items = msg["queued"].as_array()?.iter().enumerate()
                .map(|(i, v)| (v.as_str().unwrap_or_default().to_owned(), ids[i].as_str().map(str::to_owned)))
                .collect();
            PeerChange::Queue(msg["sessionId"].as_str()?.to_owned(), items)
        }
        "usage:limits" => PeerChange::Limits(msg["limits"].clone()),
        "flow:state" => PeerChange::FlowPaused(msg["paused"].as_bool()?),
        "bridge:versions" => {
            let (agents, bridge) = versions(&msg["versionInfo"]);
            PeerChange::Versions(agents, bridge)
        }
        "session:cwd_updated" => {
            PeerChange::Cwd(msg["session"]["id"].as_str()?.to_owned(), msg["cwd"].as_str()?.to_owned())
        }
        _ => return None,
    })
}

fn text<'a>(value: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter().find_map(|key| value[*key].as_str()).unwrap_or_default()
}

fn models(list: &Value) -> Vec<ModelOption> {
    list.as_array().into_iter().flatten().filter_map(|m| {
        let id = text(m, &["id", "modelId"]);
        (!id.is_empty()).then(|| ModelOption {
            id: id.to_owned(),
            name: match text(m, &["name", "label"]) {
                "" => id,
                name => name,
            }.to_owned(),
            description: text(m, &["description"]).to_owned(),
            efforts: m["efforts"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
            restricted: m["restricted"].as_bool().unwrap_or(false),
            images: m["images"].as_bool(),
        })
    }).collect()
}

/// The settings of every session row that carries any.
pub(super) fn settings<'a>(sessions: impl IntoIterator<Item = &'a Value>) -> HashMap<String, PeerSettings> {
    sessions.into_iter().filter_map(|row| {
        let settings = PeerSettings {
            modes: row["availableModes"].as_array().into_iter().flatten().filter_map(|m| {
                Some(ModeOption {
                    id: m["id"].as_str()?.to_owned(),
                    name: text(m, &["name", "id"]).to_owned(),
                    description: text(m, &["description"]).to_owned(),
                })
            }).collect(),
            mode: text(row, &["mode", "modeId"]).to_owned(),
            models: models(&row["availableModels"]),
            model: text(row, &["model", "modelId"]).to_owned(),
            effort: text(row, &["effort"]).to_owned(),
        };
        let empty = settings.mode.is_empty() && settings.model.is_empty() && settings.effort.is_empty()
            && settings.modes.is_empty() && settings.models.is_empty();
        (!empty).then(|| Some((row["id"].as_str()?.to_owned(), settings)))?
    }).collect()
}

/// `bridge:hello`.
pub(super) fn parse(msg: &Value) -> PeerInfo {
    let sessions = msg["sessions"].as_array();
    let (versions, bridge) = versions(&msg["versionInfo"]);
    // An older Acrux host only reports `agyAvailable`: what it can drive is its shared tab's agent.
    let full = AGENTS.iter().skip(1).any(|(_, key)| msg[*key].is_boolean());
    let shared = sessions.and_then(|rows| rows.first())
        .and_then(|row| row["backend"].as_str())
        .and_then(BackendKind::parse);
    let available = AGENTS.iter().map(|&(kind, key)| {
        (kind, if full { msg[key].as_bool().unwrap_or(false) } else { shared == Some(kind) })
    }).collect();
    PeerInfo {
        filename_colors: msg["filenameColors"].clone(),
        available: if full || shared.is_some() { available } else { HashMap::new() },
        models: AGENTS.iter()
            .map(|&(kind, _)| (kind, models(&msg["availableModelsByBackend"][kind.short_label()])))
            .filter(|(_, list)| !list.is_empty())
            .collect(),
        sessions: settings(sessions.into_iter().flatten()),
        workspace: text(msg, &["workspaceRoot"]).to_owned(),
        versions,
        bridge,
        limits: msg["usageLimits"].clone(),
        images: msg["features"].as_array().is_some_and(|f| f.iter().any(|f| f == "images")),
        flow: msg["features"].as_array().is_some_and(|list| list.iter().any(|f| f == "flow")),
        flow_paused: msg["flowPaused"].as_bool().unwrap_or(false),
    }
}

/// Takes the agents a `usage:limits` map mentions.
fn merge_limits(into: &mut LimitsSnapshot, limits: &Value) {
    let slots = [("agy", &mut into.agy), ("claude", &mut into.claude), ("codex", &mut into.codex), ("kimi", &mut into.kimi), ("local", &mut into.local)];
    for (key, slot) in slots {
        if limits[key].is_object() {
            *slot = super::diagnostics::agent_limits_from_json(&limits[key]);
        }
    }
}

/// A `models:list` broadcast.
pub(super) fn model_list(msg: &Value) -> Option<PeerChange> {
    let backend = msg["backend"].as_str().and_then(BackendKind::parse)?;
    let list = models(&msg["models"]);
    (!list.is_empty()).then_some(PeerChange::Models(backend, list))
}

impl AppState {
    /// An agent's state on the computer this tab drives: the peer's, else this one's.
    pub fn availability(&self, kind: BackendKind) -> Option<AgentAvailability> {
        if !self.remote_peer {
            return self.agent_registry.get(kind).map(|a| a.availability);
        }
        self.peer.available.get(&kind)
            .map(|&on| if on { AgentAvailability::Ready } else { AgentAvailability::NotInstalled })
    }

    pub(crate) fn apply_peer_change(&mut self, change: PeerChange) {
        if !self.remote_peer {
            return;
        }
        match change {
            // These leave the conversation's settings as they are.
            PeerChange::StartupReady => return,
            PeerChange::Queue(id, items) => {
                if self.session_id.as_deref() == Some(id.as_str()) {
                    self.queued_prompts = items.into_iter().enumerate()
                        .map(|(i, (text, edit))| QueuedPrompt {
                            steered: edit.is_none(),
                            id: edit.unwrap_or_else(|| format!("peer_held_{i}")),
                            text,
                        })
                        .collect();
                }
                return;
            }
            PeerChange::Limits(limits) => return merge_limits(&mut self.limits, &limits),
            PeerChange::Versions(agents, bridge) => {
                self.peer.versions = agents;
                self.peer.bridge = bridge;
                return;
            }
            PeerChange::Cwd(id, cwd) => {
                if let Some(row) = self.sessions.iter_mut().find(|row| row.id == id) {
                    row.cwd.clone_from(&cwd);
                }
                if self.session_id.as_deref() == Some(id.as_str()) {
                    self.cwd = cwd;
                    self.set_toast(format!("Workspace: {}", self.workspace_short_name()));
                }
                return;
            }
            PeerChange::Prompt(text) => {
                // Already shown if this tab sent it.
                let shown = matches!(self.items.last(), Some(StreamItem::User { text: last, .. }) if *last == text);
                if !shown {
                    self.push_user_message(text);
                }
                return;
            }
            PeerChange::Notice(message) => return self.set_toast(message),
            PeerChange::FlowPaused(paused) => {
                self.peer.flow_paused = paused;
                return;
            }
            PeerChange::Hello(info) => {
                crate::filename_colors::remember(&self.peer_url, &info.filename_colors);
                merge_limits(&mut self.limits, &info.limits);
                self.peer = *info;
                self.connection = ConnectionState::Connected;
                if self.session_id.is_none() {
                    if self.peer.available.get(&self.backend) == Some(&false)
                        && let Some(&(kind, _)) = AGENTS.iter().find(|(kind, _)| self.peer.available.get(kind) == Some(&true))
                    {
                        self.set_backend(kind);
                    }
                    self.agent_name = self.backend.label().to_owned();
                    self.cwd.clone_from(if self.peer_workspace.is_empty() { &self.peer.workspace } else { &self.peer_workspace });
                }
            }
            PeerChange::Sessions(rows) => self.peer.sessions.extend(rows),
            PeerChange::Models(backend, list) => {
                self.peer.models.insert(backend, list);
            }
            PeerChange::Local(on) => {
                self.peer.available.insert(BackendKind::Local, on);
            }
        }
        self.apply_peer_settings();
    }

    /// Folders to choose from: this computer's recent ones, or those the peer's conversations use.
    pub fn folders(&self) -> Vec<String> {
        if !self.remote_peer {
            return self.workspaces.clone();
        }
        let mut folders: Vec<String> = Vec::new();
        for folder in [&self.cwd, &self.peer.workspace].into_iter().chain(self.sessions.iter().map(|s| &s.cwd)) {
            if !folder.is_empty() && !folders.contains(folder) {
                folders.push(folder.clone());
            }
        }
        folders
    }

    /// The linked bridge's version (`None`), or an agent's there.
    pub fn peer_versions(&self, kind: Option<BackendKind>) -> Option<&str> {
        match kind {
            Some(kind) => self.peer.versions.get(&kind).map(String::as_str),
            None => Some(self.peer.bridge.as_str()).filter(|v| !v.is_empty()),
        }
    }

    /// Work is paused: on a flow peer, over there; else by this computer's own checkpoint.
    pub fn is_paused(&self) -> bool {
        if self.remote_peer && self.peer.flow {
            return self.peer.flow_paused;
        }
        self.paused || crate::orbit::checkpoint::load_paused_state().is_some()
    }

    pub(super) fn remember_peer_effort(&mut self, id: &str, effort: &str) {
        if let Some(row) = self.peer.sessions.get_mut(id) {
            row.effort = effort.to_owned();
        }
    }

    /// Shows the open conversation's modes, models and effort as the peer has them.
    pub(crate) fn apply_peer_settings(&mut self) {
        let row = self.session_id.as_ref().and_then(|id| self.peer.sessions.get(id)).cloned().unwrap_or_default();
        let shared = self.peer.models.get(&self.backend);
        // Agy's own session list is the more exact one.
        self.models = match shared {
            Some(list) if self.backend != BackendKind::Agy || row.models.is_empty() => list.clone(),
            _ => row.models,
        };
        self.modes = if row.modes.is_empty() { modes::modes_for(self.backend) } else { row.modes };
        self.current_mode = if row.mode.is_empty() {
            modes::default_mode_for(self.backend).to_owned()
        } else {
            modes::normalize_mode(self.backend, &row.mode).to_owned()
        };
        if !row.model.is_empty() {
            self.current_model = row.model;
        } else if !self.models.iter().any(|m| m.id == self.current_model) {
            self.current_model = self.models.first().map(|m| m.id.clone()).unwrap_or_default();
        }
        if let Some(index) = self.effort_levels.iter().position(|e| e.eq_ignore_ascii_case(&row.effort)) {
            self.effort_idx = index;
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_linked_computers_kimi_models_and_version_show() {
        let hello = json!({
            "agyAvailable": true, "claudeAvailable": false, "codexAvailable": false,
            "kimiAvailable": true, "localAvailable": false,
            "availableModelsByBackend": { "kimi": [{ "id": "kimi-k2", "name": "Kimi K2" }] },
            "versionInfo": { "agents": { "kimi": { "installed": true, "version": "1.2.3" } } },
        });
        let info = parse(&hello);
        assert_eq!(info.available.get(&BackendKind::Kimi), Some(&true));
        assert_eq!(info.models[&BackendKind::Kimi][0].name, "Kimi K2");
        assert_eq!(info.versions.get(&BackendKind::Kimi).map(String::as_str), Some("1.2.3"));
    }

    #[test]
    fn a_host_with_the_session_flow_is_recognised_and_its_pause_state_followed() {
        let with = parse(&json!({ "features": ["flow"], "flowPaused": true }));
        assert!(with.flow && with.flow_paused);
        let without = parse(&json!({ "agyAvailable": true }));
        assert!(!without.flow && !without.flow_paused);
        assert!(matches!(change(&json!({ "type": "flow:state", "paused": false, "autoresume": true })), Some(PeerChange::FlowPaused(false))));
    }
}
