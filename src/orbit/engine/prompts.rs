//! Queue edits, delivery tracking and prompt submission.
use super::*;

static NEXT_QUEUE_ID: AtomicU64 = AtomicU64::new(1);
static QUEUE_ID_PREFIX: std::sync::LazyLock<u64> = std::sync::LazyLock::new(|| {
    getrandom::u64().unwrap_or_else(|_| chrono::Utc::now().timestamp_micros().unsigned_abs())
});

pub(crate) fn next_queue_id() -> String {
    format!("q_{:x}_{}", *QUEUE_ID_PREFIX, NEXT_QUEUE_ID.fetch_add(1, Ordering::Relaxed))
}

pub(super) fn queue_edit_ids(state: &AppState) -> Vec<Option<String>> {
    state.queued_prompts.iter().map(|q| (!q.steered).then(|| q.id.clone())).collect()
}

pub(crate) async fn broadcast_queue(state: &AppState, remote_srv: &Option<RemoteServer>) {
    if let Some(srv) = remote_srv.as_ref() {
        let queued = state.queued_prompts.iter().map(|q| q.text.clone()).collect();
        srv.update_queue(state.session_id.as_deref().unwrap_or("live"), queued, queue_edit_ids(state)).await;
    }
}

pub(crate) async fn edit_queued_prompt(
    id: &str, text: String, state: &mut AppState, remote_srv: &Option<RemoteServer>,
) -> Result<(), &'static str> {
    edit_queued_prompt_with_persist(id, text, state, remote_srv, None).await
}

pub(in crate::orbit) async fn edit_queued_prompt_with_persist(
    id: &str,
    text: String,
    state: &mut AppState,
    remote_srv: &Option<RemoteServer>,
    persist: Option<&crate::orbit::session_journal::PersistWorker>,
) -> Result<(), &'static str> {
    if text.trim().is_empty() {
        return Err("Message cannot be blank");
    }
    let Some(index) = state.queued_prompts.iter().position(|q| q.id == id && !q.steered) else {
        return Err("Message is no longer editable");
    };
    let original = std::mem::replace(&mut state.queued_prompts[index].text, text);
    crate::orbit::session_journal::persist_queue(state);
    let saved = match persist {
        Some(worker) => worker.save_queue_and_wait(state).await,
        None => crate::orbit::session_journal::flush_queue_async(state).await,
    };
    if !saved {
        state.queued_prompts[index].text = original;
        crate::orbit::session_journal::persist_queue(state);
        return Err("Couldn't save queued message");
    }
    broadcast_queue(state, remote_srv).await;
    Ok(())
}

/// Queues a prompt sent while a turn is running (1:1 with `agy-pocket/bridge/server.mjs` `_enqueue`).
/// Claude takes a steered message in after its current step without stopping; other agents wait
/// until the current turn finishes and then drain the queue in FIFO order.
pub(crate) async fn enqueue_prompt(
    text: String,
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    let id = next_queue_id();
    let mut steered = false;
    let all_steered = state.queued_prompts.iter().all(|q| q.steered);
    if state.turn_active
        && state.backend == BackendKind::Claude
        && all_steered
        && let Some(AgentClient::Claude(c)) = client.as_ref()
        && c.replays_user_messages()
        && c.send_steered_message(&id, &text).is_ok()
    {
        steered = true;
    }
    state.queued_prompts.push(QueuedPrompt { id, text, steered });
    crate::orbit::session_journal::persist_queue(state);
    broadcast_queue(state, remote_srv).await;
}

/// Claude echoed a steered message (`isReplay: true`): move it from the queue into the transcript.
pub(crate) async fn deliver_queued_prompt(
    id: &str,
    state: &mut AppState,
    remote_srv: &Option<RemoteServer>,
) {
    let Some(pos) = state.queued_prompts.iter().position(|q| q.id == id) else {
        return;
    };
    let item = state.queued_prompts.remove(pos);
    state.push_user_message(item.text.clone());
    crate::orbit::session_journal::record(state, &AcpEvent::UserMessageChunk(item.text.clone()));
    crate::orbit::session_journal::persist_queue(state);
    broadcast_queue(state, remote_srv).await;
    if let Some(srv) = remote_srv.as_ref() {
        srv.push_history(json!({
            "sessionUpdate": "user_message",
            "content": { "type": "text", "text": item.text }
        }))
        .await;
        srv.broadcast_json(json!({
            "type": "acp:prompt_started",
            "sessionId": state.session_id.as_deref().unwrap_or("live"),
            "text": item.text
        }));
    }
}

/// Starts the next queued prompt after a turn ends (`server.mjs` `_drainQueue`).
pub(crate) async fn drain_queued_prompt(
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    // A peer drains its own queue.
    if state.remote_peer || state.turn_active || state.queued_prompts.is_empty() {
        return;
    }
    let next = state.queued_prompts.remove(0);
    crate::orbit::session_journal::persist_queue(state);
    broadcast_queue(state, remote_srv).await;
    dispatch_prompt_now(next.text, state, client, remote_srv).await;
}

/// Drops all queued prompts (Stop / Halt). Marks Claude for restart if it already held a steered
/// message (`server.mjs` `_clearQueue`).
pub(crate) async fn clear_queued_prompts(
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) -> bool {
    if state.queued_prompts.is_empty() {
        return false;
    }
    let had_steered = state.queued_prompts.iter().any(|q| q.steered);
    state.queued_prompts.clear();
    if had_steered
        && let Some(AgentClient::Claude(c)) = client.as_ref()
    {
        c.mark_restart_after_turn();
    }
    crate::orbit::session_journal::persist_queue(state);
    broadcast_queue(state, remote_srv).await;
    had_steered
}

pub(crate) async fn send_prompt_to_active_backend(
    text: String,
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    if state.remote_peer && (state.session_id.is_none() || state.connection != ConnectionState::Connected) {
        state.push_user_message(text);
        state.mark_last_user_undelivered();
        state.turn_active = false;
        state.error_banner = Some("Open a connected peer session before sending".into());
        return;
    }
    if state.remote_peer && state.session_id.is_some() {
        if state.turn_active || !state.queued_prompts.is_empty() {
            peer_ops::queue_prompt(state, client, &text);
        } else {
            dispatch_prompt_now(text, state, client, remote_srv).await;
        }
        return;
    }
    if state.turn_active
        || (state.connection == ConnectionState::Connecting
            && state.session_id.is_none()
            && client.is_some())
    {
        enqueue_prompt(text, state, client, remote_srv).await;
        return;
    }
    if !state.queued_prompts.is_empty() {
        enqueue_prompt(text, state, client, remote_srv).await;
        drain_queued_prompt(state, client, remote_srv).await;
        return;
    }
    dispatch_prompt_now(text, state, client, remote_srv).await;
}

pub(crate) async fn dispatch_prompt_now(
    text: String,
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    state.push_user_message(text.clone());
    if let Some(srv) = remote_srv.as_ref() {
        srv.push_history(json!({
            "sessionUpdate": "user_message",
            "content": { "type": "text", "text": text }
        }))
        .await;
        srv.broadcast_json(json!({
            "type": "acp:prompt_started",
            "sessionId": state.session_id.as_deref().unwrap_or("live"),
            "text": text
        }));
    }
    if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
        let overlay = state.overlay_override.take();
        let (runtime, instructions) = overlay.as_ref()
            .map(|(enabled, text)| (*enabled, text.trim()))
            .unwrap_or((state.config.runtime_note, state.config.custom_instructions.trim()));
        let from_phone = state.title_override.is_some();
        let (auto_title, custom_prompt) = state.title_override.take().unwrap_or_else(|| {
            let prompt = state.config.title_prompt.trim();
            (
                state.config.auto_title,
                (!prompt.is_empty()).then(|| prompt.to_owned()),
            )
        });
        if let AgentClient::RemotePhone(peer) = c {
            if let Err(e) = peer.session_prompt_with_title(
                sid,
                &text,
                auto_title,
                custom_prompt.as_deref(),
                (runtime, instructions),
            ) {
                state.mark_last_user_undelivered();
                state.error_banner = Some(format!("Failed to send prompt: {e}"));
                state.turn_active = false;
            }
            return;
        }
        // Inject the lightweight in-memory `[Acrux runtime]` note once on the first turn of a
        // fresh local session without mutating the user's visible/persisted message.
        let first = !state.runtime_context_sent && state.items.len() <= 1;
        let use_inline_note = runtime && !state.remote_peer
            && !state.runtime_context_sent
            && !c.skips_inline_note()
            && state.items.len() <= 1;
        state.runtime_context_sent = true;
        // The local coder must reply with one JSON object, so it can't put a title first.
        let want_model_title = auto_title
            && !state.remote_peer
            && !state.runs_local_coder()
            && !state.model_title_requested
            && !state.manual_title_set
            && state.items.len() <= 1
            && (state.provisional_title || state.current_session_is_placeholder());
        let mut prefixes = Vec::new();
        if !state.remote_peer && matches!(state.rollover, RolloverPhase::Idle)
            && let Some(notes) = crate::orbit::memory::recall(&state.cwd, &text).await
        {
            prefixes.push(notes);
        }
        if use_inline_note {
            prefixes.push(crate::orbit::runtime_env::runtime_note());
        }
        if want_model_title {
            state.model_title_requested = true;
            state.title_filter_armed = true;
            prefixes.push(crate::orbit::title::build_instruction(
                custom_prompt.as_deref().unwrap_or(""),
            ));
        }
        // The companion's comment belongs to messages written here. A `/command` must stay first,
        // the local coder answers in JSON, and a rollover's own prompts are not a conversation.
        let comment = (!from_phone
            && !state.runs_local_coder()
            && matches!(state.rollover, RolloverPhase::Idle)
            && !text.trim_start().starts_with(['/', '!']))
        .then(crate::orbit::companion::take)
        .flatten();
        prefixes.extend(comment.clone());
        if first && !instructions.is_empty() {
            prefixes.push(instructions.to_owned());
        }
        let wire_text = if prefixes.is_empty() {
            text.clone()
        } else {
            format!("{}\n\n{text}", prefixes.join("\n\n"))
        };
        let _ = c.set_effort(sid, turn_effort(state)).await;
        if let Err(e) = c.session_prompt(sid, &wire_text).await {
            state.title_filter_armed = false;
            if let Some(comment) = comment {
                crate::orbit::companion::offer(comment);
            }
            state.mark_last_user_undelivered();
            state.error_banner = Some(format!("Failed to send prompt: {e}"));
            state.turn_active = false;
        } else {
            crate::orbit::session_journal::record(state, &AcpEvent::UserMessageChunk(text));
        }
    } else {
        state.mark_last_user_undelivered();
        state.set_toast("Offline preview — message not seen by agent (/reconnect)");
        state.turn_active = false;
    }
}

pub(crate) async fn resend_unseen_messages(
    state: &mut AppState,
    client: &Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
) {
    // A linked computer that has the session flow resends its own unseen messages.
    if crate::orbit::remote::peer_flow::send(crate::orbit::remote::FlowAction::Resend, state, client) {
        return;
    }
    let unseen = state.unseen_user_messages();
    if unseen.is_empty() {
        state.set_toast("No unseen messages to send");
        return;
    }
    let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.clone()) else {
        state.set_toast("Still offline — run /reconnect then press Alt+Enter");
        return;
    };

    let indices: Vec<usize> = unseen.iter().map(|(i, _)| *i).collect();
    let combined = unseen
        .iter()
        .map(|(_, t)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");

    state.set_user_delivered(&indices, true);
    state.turn_active = true;
    state.randomize_thinking_anim();
    state.turn_started_at = Some(std::time::Instant::now());
    state.fixed_turn_elapsed_secs = None;
    state.stream_auto_follow = true;
    state.error_banner = None;

    if let Some(srv) = remote_srv.as_ref() {
        srv.broadcast_json(json!({
            "type": "acp:prompt_started",
            "sessionId": sid,
            "text": combined
        }));
    }

    let _ = c.set_effort(&sid, turn_effort(state)).await;
    if let Err(e) = c.session_prompt(&sid, &combined).await {
        state.set_user_delivered(&indices, false);
        state.error_banner = Some(format!("Failed to resend: {e}"));
        state.turn_active = false;
    } else {
        crate::orbit::session_journal::record(state, &AcpEvent::UserMessageChunk(combined));
        let n = indices.len();
        state.set_toast(format!(
            "Sent {} unseen message{}",
            n,
            if n == 1 { "" } else { "s" }
        ));
    }
}
