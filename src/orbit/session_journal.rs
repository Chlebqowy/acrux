use super::acp::{AcpEvent, transcript};
use super::backend::BackendKind;
use super::session_store::{self, StoredEvent};
use super::state::{AppState, QueuedPrompt, StreamItem};

#[derive(Clone, Default)]
pub(super) struct Journal {
    pending: Vec<StoredEvent>,
    restored: Option<(BackendKind, String)>,
    queue_restored: Option<(BackendKind, String)>,
}

pub(crate) fn is_placeholder_id(id: &str) -> bool {
    matches!(id, "claude-live" | "codex-live" | "--last" | "live" | "")
}

fn real_session_id(state: &AppState) -> Option<&str> {
    if let Some(id) = state.session_id.as_deref()
        && !is_placeholder_id(id)
    {
        return Some(id);
    }
    if let Some(id) = state.opening_session_id.as_deref()
        && !is_placeholder_id(id)
    {
        return Some(id);
    }
    state
        .session_journal
        .as_ref()
        .and_then(|journal| journal.restored.as_ref().or(journal.queue_restored.as_ref()))
        .filter(|(backend, _)| *backend == state.backend)
        .map(|(_, id)| id.as_str())
        .filter(|id| !is_placeholder_id(id))
}

pub(super) fn persist_queue(state: &mut AppState) {
    if state.remote_peer || state.session_journal.is_none() {
        return;
    }
    let Some(id) = real_session_id(state).map(str::to_owned) else { return };
    let queued: Vec<String> = state.queued_prompts.iter().map(|q| q.text.clone()).collect();
    if let Err(error) = session_store::save_queued(state, &id, &queued) {
        state.set_toast(format!("Couldn't save queued messages: {error}"));
    }
}

pub(super) fn restore_queue(state: &mut AppState, id: &str) -> bool {
    if state.remote_peer || is_placeholder_id(id) {
        return false;
    }
    let Some(journal) = &state.session_journal else { return false };
    if journal
        .queue_restored
        .as_ref()
        .is_some_and(|(backend, saved)| *backend == state.backend && saved == id)
    {
        return false;
    }
    let saved = match session_store::queued(state.backend, id) {
        Ok(saved) => saved,
        Err(error) => {
            state.set_toast(format!("Couldn't read queued messages: {error}"));
            Vec::new()
        }
    };
    if let Some(journal) = state.session_journal.as_mut() {
        journal.queue_restored = Some((state.backend, id.to_owned()));
    }
    if saved.is_empty() {
        return false;
    }
    let mut added = false;
    for text in saved {
        if !state.queued_prompts.iter().any(|q| q.text == text) {
            state.queued_prompts.push(QueuedPrompt {
                id: super::engine::next_queue_id(),
                text,
                steered: false,
            });
            added = true;
        }
    }
    added
}

pub(super) fn reset(state: &mut AppState) {
    flush(state);
    state.session_journal = state.session_journal.as_ref().map(|_| Journal::default());
}

pub(super) fn record(state: &mut AppState, event: &AcpEvent) {
    if !state.remote_peer
        && let Some(journal) = &mut state.session_journal
        && let Some(update) = transcript::encode(event)
    {
        journal.pending.push(StoredEvent { ts: chrono::Utc::now().timestamp_millis(), update });
    }
}

pub(super) fn flush(state: &mut AppState) {
    let Some(journal) = &state.session_journal else { return };
    let Some(id) = state.session_id.as_deref() else { return };
    if state.remote_peer || is_placeholder_id(id) || journal.pending.is_empty() {
        return;
    }
    match session_store::append(state, id, &journal.pending, false) {
        Ok(()) => {
            if let Some(journal) = &mut state.session_journal {
                journal.pending.clear();
            }
        }
        Err(error) => state.set_toast(format!("Couldn't save session history: {error}")),
    }
}

/// Non-blocking journal flush for Tokio tasks: moves the file lock, JSON serialization and
/// `sync_all` off the async executor onto `spawn_blocking`.
pub(super) async fn flush_async(state: &mut AppState) {
    let Some(id) = state.session_id.clone() else { return };
    if state.remote_peer || is_placeholder_id(&id) {
        return;
    }
    let pending = match &mut state.session_journal {
        Some(journal) if !journal.pending.is_empty() => std::mem::take(&mut journal.pending),
        _ => return,
    };
    let snap = session_store::SessionMetaSnapshot::from_state(state, &id);
    let res = tokio::task::spawn_blocking(move || {
        let r = session_store::append_snapshot(&snap, &id, &pending, false);
        (r, pending)
    })
    .await;
    match res {
        Ok((Ok(()), _)) => {}
        Ok((Err(error), mut returned)) => {
            if let Some(journal) = &mut state.session_journal {
                returned.append(&mut journal.pending);
                journal.pending = returned;
            }
            state.set_toast(format!("Couldn't save session history: {error}"));
        }
        Err(error) => state.set_toast(format!("Couldn't save session history: {error}")),
    }
}

/// Display one transcript while the native backend restores its own model context.
pub(super) fn restore(state: &mut AppState, id: &str, native: Vec<AcpEvent>) {
    if state.remote_peer {
        return;
    }
    let Some(journal) = &state.session_journal else {
        super::history::apply(state, native);
        return;
    };
    if !state.items.is_empty()
        && journal
            .restored
            .as_ref()
            .is_some_and(|(backend, saved)| *backend == state.backend && saved == id)
    {
        return;
    }
    let saved = match session_store::events(state.backend, id) {
        Ok(saved) => saved,
        Err(error) => {
            state.set_toast(format!("Couldn't read session history: {error}"));
            Vec::new()
        }
    };
    let mut decoded = saved
        .into_iter()
        .filter_map(|event| Some((transcript::decode(&event.update)?, event.ts)))
        .peekable();
    restore_queue(state, id);
    if decoded.peek().is_none() && native.is_empty() {
        return;
    }

    state.items.clear();
    state.tools.clear();
    state.plan.clear();
    state.subagents.clear();
    state.turn_started_at = None;
    state.fixed_turn_elapsed_secs = None;
    if decoded.peek().is_some() {
        for (event, ts) in decoded {
            let is_user = matches!(event, AcpEvent::UserMessageChunk(_));
            state.handle_acp_event(event);
            if is_user
                && ts > 0
                && let Some(time) = chrono::DateTime::from_timestamp_millis(ts)
                && let Some(StreamItem::User { timestamp, .. }) = state.items.last_mut()
            {
                *timestamp = time.with_timezone(&chrono::Local).format("%H:%M").to_string();
            }
        }
        super::history::apply(state, Vec::new());
    } else {
        let events: Vec<_> = native
            .iter()
            .filter_map(|event| Some(StoredEvent { ts: 0, update: transcript::encode(event)? }))
            .collect();
        if !events.is_empty()
            && let Err(error) = session_store::append(state, id, &events, true)
        {
            state.set_toast(format!("Couldn't backfill session history: {error}"));
        }
        super::history::apply(state, native);
    }
    if let Some(journal) = state.session_journal.as_mut() {
        journal.restored = Some((state.backend, id.to_owned()));
    }
}
