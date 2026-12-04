//! Linking with Orbit (phone ↔ PC), speaking Orbit's current bridge protocol: HTTPS/WSS with a
//! pinned certificate, the invitation → matching code → confirm pairing of `orbit-proto`, and
//! its message shapes.
//!
//! * `server`: this computer, driven by Orbit on a phone.
//! * `client`: this computer driving the agent behind another Orbit bridge.
//! * `link`: `orbit://pair?…` links. `tls`: certificate identity and pinning.
//! * `devices`: the phones that were let in. `mirror`: engine state ↔ protocol.

pub mod client;
pub mod devices;
pub mod link;
pub mod mirror;
pub mod server;
pub mod tls;

pub use client::PeerClient;
pub use server::{RemoteServer, ServerConfig};

use serde_json::Value;

/// What a linked phone asks of the tab that shares itself.
#[derive(Debug, Clone, PartialEq)]
pub enum RemoteCommand {
    ClientCountChanged(usize),
    Prompt { text: String },
    NewSession { cwd: Option<String> },
    Cancel,
    SetMode { mode_id: String },
    SetModel { model_id: String },
    PermissionRespond { rpc_id: Value, option_id: Option<String>, cancelled: bool },
    /// A phone used the invitation and shows `code`; the person here has to confirm it.
    PairRequest { code: String },
    /// That request is over (accepted, declined, gone or timed out).
    PairEnded { linked: bool },
    /// The invitation was used up: the link to hand out now.
    LinkChanged(String),
}

/// What a phone sees of the shared tab.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RemoteSnapshot {
    pub host: String,
    pub cwd: String,
    pub title: String,
    /// `agy`, `claude`, `codex` or `local`.
    pub backend: String,
    pub model_id: String,
    pub mode_id: String,
    /// The agent has a session and can take prompts.
    pub ready: bool,
    pub turn_active: bool,
    pub modes: Vec<Value>,
    pub models: Vec<Value>,
    /// Orbit `Permission` objects without `sessionId` (the server fills it in).
    pub permissions: Vec<Value>,
    /// ACP `update` objects, oldest first.
    pub history: Vec<Value>,
}
