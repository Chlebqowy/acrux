//! `flow:*` requests from a phone (`remote/flow.rs`), answered by the PC's own `/pause`,
//! `/unpause`, `/resend` and `/rollover`: the same functions with the same checks and scope (the
//! conversation this server shares), plus the one-line outcome the phone toasts.

use super::*;
use crate::orbit::remote::{FlowAction, FlowOutcome};

pub(crate) async fn run(
    action: FlowAction,
    session_id: &str,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
) -> FlowOutcome {
    let refuse = |state: &AppState, message: &str| FlowOutcome::refused(message, state.paused);
    if state.remote_peer {
        return refuse(state, "This tab shows another computer's conversation");
    }
    // Resend and rollover name a conversation: it has to be the one this server shows.
    let shown = state.session_id.as_deref().unwrap_or("live").to_owned();
    if matches!(action, FlowAction::Resend | FlowAction::Rollover) && !session_id.is_empty() && session_id != shown {
        return refuse(state, "That isn't the conversation this computer shows");
    }
    match action {
        FlowAction::Pause => {
            if state.paused || load_paused_state().is_some() {
                return refuse(state, "Already paused");
            }
            pause_all_work(state, client).await;
            if state.paused {
                let saved = state.paused_handoff_path.as_deref().map(|p| format!(" (handoff: {p})")).unwrap_or_default();
                FlowOutcome { ok: true, message: format!("Paused all work{saved}"), count: None, paused: true }
            } else {
                let why = state.error_banner.clone().unwrap_or_else(|| "Couldn't save the pause checkpoint".to_owned());
                FlowOutcome::refused(why, false)
            }
        }
        FlowAction::Unpause => {
            if !state.paused && load_paused_state().is_none() {
                return refuse(state, "No saved pause checkpoint found");
            }
            resume_paused_work(state, client, remote_srv, bins, acp_tx).await;
            FlowOutcome { ok: !state.paused, message: "Resumed the paused work".to_owned(), count: None, paused: state.paused }
        }
        FlowAction::Resend => {
            let count = state.unseen_user_messages().len();
            if count == 0 {
                return refuse(state, "No unseen messages to send");
            }
            if state.turn_active {
                return refuse(state, "A turn is running; wait for it to end");
            }
            if client.is_none() {
                return refuse(state, "Acrux is offline; reconnect first");
            }
            resend_unseen_messages(state, client, remote_srv).await;
            if state.turn_active {
                FlowOutcome { ok: true, message: format!("Sent {count} unseen message(s) again"), count: Some(count), paused: state.paused }
            } else {
                let why = state.error_banner.clone().unwrap_or_else(|| "Couldn't send the messages again".to_owned());
                FlowOutcome { ok: false, message: why, count: Some(0), paused: state.paused }
            }
        }
        FlowAction::Rollover => {
            if start_rollover_macro(state, client, remote_srv).await {
                state.flow_rollover_from = Some(shown);
                FlowOutcome { ok: true, message: "Rollover: writing the handoff…".to_owned(), count: None, paused: state.paused }
            } else {
                let why = state.error_banner.clone().unwrap_or_else(|| "Rollover needs an idle session with an empty queue".to_owned());
                refuse(state, &why)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::config::AppConfig;

    async fn ask(action: FlowAction, id: &str, state: &mut AppState) -> FlowOutcome {
        let bins = BinPaths::defaults("http://localhost:11434");
        let (acp_tx, _rx) = mpsc::unbounded_channel();
        run(action, id, state, &mut None, &None, &bins, &acp_tx).await
    }

    #[tokio::test]
    async fn phone_requests_obey_the_same_checks_as_the_commands() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        let nothing = ask(FlowAction::Resend, "", &mut state).await;
        assert_eq!((nothing.ok, nothing.message.as_str()), (false, "No unseen messages to send"));
        // A busy conversation can't roll over, and nothing is armed.
        state.turn_active = true;
        let busy = ask(FlowAction::Rollover, "", &mut state).await;
        assert!(!busy.ok && state.flow_rollover_from.is_none());
        assert!(matches!(state.rollover, RolloverPhase::Idle));
        // Another conversation's id is refused.
        state.session_id = Some("mine".into());
        let other = ask(FlowAction::Rollover, "someone-else", &mut state).await;
        assert!(!other.ok && other.message.contains("isn't the conversation"));
        // A tab showing another computer's conversation isn't ours to pause.
        state.remote_peer = true;
        assert!(!ask(FlowAction::Pause, "", &mut state).await.ok);
    }
}
