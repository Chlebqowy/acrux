//! What a peer tab asks of the linked computer (Orbit mobile's `request.rs` messages).

use serde_json::{Value, json};

use super::RemotePhoneClient;
use crate::orbit::agents::AgentAvailability;
use crate::orbit::backend::{AgentClient, BackendKind};
use crate::orbit::state::AppState;

fn peer(client: &Option<AgentClient>) -> Option<&RemotePhoneClient> {
    match client {
        Some(AgentClient::RemotePhone(peer)) => Some(peer),
        _ => None,
    }
}

const DISCONNECTED: &str = "The linked computer is disconnected";

/// Sends `message`; a closed link shows as a toast.
fn send(state: &mut AppState, client: &Option<AgentClient>, message: Value) -> bool {
    let sent = peer(client).is_some_and(|peer| peer.send_json(message).is_ok());
    if !sent {
        state.set_toast(DISCONNECTED);
    }
    sent
}

/// Another agent picked on a peer tab: a new session with it there, as Orbit does.
pub(crate) fn switch_agent(state: &mut AppState, client: &Option<AgentClient>, target: BackendKind) {
    if state.availability(target) == Some(AgentAvailability::NotInstalled) {
        state.set_toast(format!("{} is unavailable on the linked computer", target.label()));
    } else if peer(client).is_some_and(|peer| peer.session_new_for(target, &state.cwd, "", "", "").is_ok()) {
        state.set_toast(format!("Starting {} on the linked computer", target.label()));
    } else {
        state.set_toast(DISCONNECTED);
    }
}

/// The effort chosen on this tab, for the peer's conversation.
pub(crate) fn set_effort(state: &mut AppState, client: &Option<AgentClient>) {
    let Some(id) = state.session_id.clone() else { return };
    let effort = state.current_effort().to_ascii_lowercase();
    if send(state, client, json!({ "type": "session:set_effort", "sessionId": id, "effort": effort })) {
        state.remember_peer_effort(&id, &effort);
    }
}

/// Moves the peer's conversation to `path` (as typed: the peer resolves it). Without a
/// conversation it is where the next one starts.
pub(crate) fn set_cwd(state: &mut AppState, client: &Option<AgentClient>, path: String) {
    let Some(id) = state.session_id.clone() else {
        state.peer_workspace.clone_from(&path);
        state.cwd = path;
        return;
    };
    let backend = state.backend.short_label();
    send(state, client, json!({
        "type": "session:set_cwd", "sessionId": id, "cwd": path, "createNew": false, "backend": backend,
    }));
}

pub(crate) fn edit_queued(state: &mut AppState, client: &Option<AgentClient>, queue_id: &str, text: &str) {
    if text.trim().is_empty() {
        state.set_toast("Message cannot be blank");
        return;
    }
    let id = state.session_id.clone().unwrap_or_default();
    send(state, client, json!({ "type": "session:edit_queued", "sessionId": id, "queueId": queue_id, "text": text }));
}

/// `usage:refresh` / `versions:refresh`.
pub(crate) fn refresh(state: &mut AppState, client: &Option<AgentClient>, what: &str) {
    send(state, client, json!({ "type": what }));
}

/// A prompt sent while the peer's turn runs: its queue takes it and reports back (`acp:queue`).
pub(crate) fn queue_prompt(state: &mut AppState, client: &Option<AgentClient>, text: &str) {
    let id = state.session_id.clone().unwrap_or_default();
    send(state, client, json!({ "type": "session:prompt", "sessionId": id, "text": text }));
}
