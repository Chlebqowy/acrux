//! `/pause`, `/unpause`, `/resend` and `/rollover` on a peer tab whose host lists the `flow`
//! feature: the linked computer does the work (its own checkpoint, handoff and conversation)
//! through `flow:*` messages (`remote/flow.rs` is the hosting side). A host without the feature
//! keeps today's behaviour. Acrux sends no `flow:options`: this computer's Autoresume is not
//! pushed onto the other one.

use serde_json::json;

use super::flow::FlowAction;
use crate::orbit::backend::AgentClient;
use crate::orbit::state::AppState;

/// Sends `action` to the linked computer when this tab drives one that supports the flow.
/// `false`: not a flow peer, so the caller does what it always did. A request that can't go
/// (no conversation, link closed) is also answered here, with a toast.
pub(crate) fn send(action: FlowAction, state: &mut AppState, client: &Option<AgentClient>) -> bool {
    if !(state.remote_peer && state.peer.flow) {
        return false;
    }
    let Some(AgentClient::RemotePhone(peer)) = client else { return false };
    let id = state.session_id.clone().filter(|id| id != "live");
    let message = match (action, id) {
        (FlowAction::Pause, id) => json!({ "type": "flow:pause", "sessionId": id }),
        (FlowAction::Unpause, _) => json!({ "type": "flow:unpause" }),
        (FlowAction::Resend, Some(id)) => json!({ "type": "flow:resend", "sessionId": id }),
        (FlowAction::Rollover, Some(id)) => json!({ "type": "flow:rollover", "sessionId": id }),
        (FlowAction::Resend | FlowAction::Rollover, None) => {
            state.set_toast("Select a conversation first");
            return true;
        }
    };
    match peer.send_json(message) {
        Ok(()) => state.set_toast(format!("Asked the linked computer to {}", action.name())),
        Err(_) => state.set_toast("The linked computer is disconnected"),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::config::AppConfig;

    #[test]
    fn only_a_flow_peer_takes_over() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        assert!(!send(FlowAction::Pause, &mut state, &None));
        state.remote_peer = true;
        assert!(!send(FlowAction::Pause, &mut state, &None), "a host without the feature keeps today's behaviour");
        state.peer.flow = true;
        assert!(!send(FlowAction::Pause, &mut state, &None), "no link, nothing to send over");
    }
}
