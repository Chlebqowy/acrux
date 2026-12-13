use tokio::sync::{mpsc, oneshot};

use super::acp::{AcpEvent, transcript};
use super::backend::BackendKind;
use super::session_store::{self, StoredEvent};
use super::state::{AppState, QueuedPrompt, StreamItem};

enum PersistJob {
    Append {
        snap: session_store::SessionMetaSnapshot,
        id: String,
        events: Vec<StoredEvent>,
    },
    SaveQueue {
        job: session_store::QueueSave,
        reply: Option<oneshot::Sender<Result<(), String>>>,
    },
    NameFromPrompt {
        backend: BackendKind,
        id: String,
        title: String,
    },
    SetModelTitle {
        backend: BackendKind,
        id: String,
        title: String,
    },
    Barrier(oneshot::Sender<()>),
}

/// Ordered background persistence worker for a tab's [`Core`].
///
/// All journal, queue, and title writes run off the `Core::run` event loop in FIFO order so
/// user commands (`Cmd::Submit`, queueing, etc.) are never delayed by disk I/O or lock contention.
pub(super) struct PersistWorker {
    tx: mpsc::UnboundedSender<PersistJob>,
    handle: tokio::task::JoinHandle<()>,
}

impl PersistWorker {
    pub(super) fn spawn() -> (Self, mpsc::UnboundedReceiver<String>) {
        let (tx, mut rx) = mpsc::unbounded_channel::<PersistJob>();
        let (err_tx, err_rx) = mpsc::unbounded_channel::<String>();
        let handle = tokio::spawn(async move {
            while let Some(job) = rx.recv().await {
                match job {
                    PersistJob::Append { snap, id, events } => {
                        let res = tokio::task::spawn_blocking(move || {
                            session_store::append_snapshot(&snap, &id, &events, false)
                        })
                        .await;
                        match res {
                            Ok(Ok(())) => {}
                            Ok(Err(error)) => {
                                let _ = err_tx.send(format!("Couldn't save session history: {error}"));
                            }
                            Err(error) => {
                                let _ = err_tx.send(format!("Couldn't save session history: {error}"));
                            }
                        }
                    }
                    PersistJob::SaveQueue { job, reply } => {
                        let res = tokio::task::spawn_blocking(move || {
                            session_store::save_queued(&job)
                        })
                        .await;
                        let outcome = match res {
                            Ok(Ok(())) => Ok(()),
                            Ok(Err(error)) => Err(error.to_string()),
                            Err(error) => Err(error.to_string()),
                        };
                        if let Some(reply) = reply {
                            let _ = reply.send(outcome);
                        } else if let Err(error) = outcome {
                            let _ = err_tx.send(format!("Couldn't save queued messages: {error}"));
                        }
                    }
                    PersistJob::NameFromPrompt { backend, id, title } => {
                        let res = tokio::task::spawn_blocking(move || {
                            super::session_meta::name_from_prompt(backend, &id, &title)
                        })
                        .await;
                        match res {
                            Ok(Ok(())) => {}
                            Ok(Err(error)) => {
                                let _ = err_tx.send(error);
                            }
                            Err(error) => {
                                let _ = err_tx.send(format!("Couldn't save the session title: {error}"));
                            }
                        }
                    }
                    PersistJob::SetModelTitle { backend, id, title } => {
                        let res = tokio::task::spawn_blocking(move || {
                            super::session_meta::rename(backend, &id, &title).map(|_| ())
                        })
                        .await;
                        match res {
                            Ok(Ok(())) => {}
                            Ok(Err(error)) => {
                                let _ = err_tx.send(error);
                            }
                            Err(error) => {
                                let _ = err_tx.send(format!("Couldn't save the session title: {error}"));
                            }
                        }
                    }
                    PersistJob::Barrier(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        (Self { tx, handle }, err_rx)
    }

    /// Moves any pending journal events onto the background writer without blocking.
    pub(super) fn enqueue_flush(&self, state: &mut AppState) {
        let Some(id) = state.session_id.clone() else { return };
        if state.remote_peer || is_placeholder_id(&id) {
            return;
        }
        let pending = match &mut state.session_journal {
            Some(journal) if !journal.pending.is_empty() => std::mem::take(&mut journal.pending),
            _ => return,
        };
        let snap = session_store::SessionMetaSnapshot::from_state(state, &id);
        let _ = self.tx.send(PersistJob::Append { snap, id, events: pending });
    }

    /// Moves a dirty queue snapshot onto the background writer without blocking.
    pub(super) fn enqueue_queue(&self, state: &mut AppState) {
        let Some(job) = queue_job(state) else { return };
        let _ = self.tx.send(PersistJob::SaveQueue { job, reply: None });
    }

    /// Saves a dirty queue snapshot in FIFO order and waits for the result (used for rollback on
    /// queue edits).
    pub(super) async fn save_queue_and_wait(&self, state: &mut AppState) -> bool {
        let Some(job) = queue_job(state) else { return true };
        let (reply_tx, reply_rx) = oneshot::channel();
        if self.tx.send(PersistJob::SaveQueue { job, reply: Some(reply_tx) }).is_err() {
            state.set_toast("Couldn't save queued messages: persistence worker stopped".to_string());
            return false;
        }
        match reply_rx.await {
            Ok(Ok(())) => true,
            Ok(Err(error)) => {
                state.set_toast(format!("Couldn't save queued messages: {error}"));
                false
            }
            Err(_) => {
                state.set_toast("Couldn't save queued messages: persistence worker dropped".to_string());
                false
            }
        }
    }

    /// Persists a session's auto-derived title off the event loop without blocking.
    pub(super) fn enqueue_name_from_prompt(&self, backend: BackendKind, id: String, title: String) {
        let _ = self.tx.send(PersistJob::NameFromPrompt { backend, id, title });
    }

    /// Persists a model-generated title off the event loop, replacing any provisional prompt title.
    pub(super) fn enqueue_model_title(&self, backend: BackendKind, id: String, title: String) {
        let _ = self.tx.send(PersistJob::SetModelTitle { backend, id, title });
    }

    /// Waits until all previously enqueued writes have completed (used before reading/switching
    /// sessions on disk).
    pub(super) async fn barrier(&self) {
        let (done_tx, done_rx) = oneshot::channel();
        if self.tx.send(PersistJob::Barrier(done_tx)).is_ok() {
            let _ = done_rx.await;
        }
    }

    /// Closes the channel and waits for all queued disk writes to finish (called on shutdown).
    pub(super) async fn finish(self) {
        drop(self.tx);
        let _ = self.handle.await;
    }
}

#[derive(Clone, Default)]
pub(super) struct Journal {
    pub(super) pending_title: Option<String>,
    pending: Vec<StoredEvent>,
    restored: Option<(BackendKind, String)>,
    queue_restored: Option<(BackendKind, String)>,
    /// The queue changed since it was last written; written by [`flush_queue_async`] after the UI
    /// has been refreshed, so queueing a message never waits on the disk.
    queue_dirty: bool,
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

/// Marks the queue for saving; the write itself happens in [`flush_queue_async`] (or
/// [`persist_queue_now`] on shutdown).
pub(super) fn persist_queue(state: &mut AppState) {
    if let Some(journal) = &mut state.session_journal {
        journal.queue_dirty = true;
    }
}

fn queue_job(state: &mut AppState) -> Option<session_store::QueueSave> {
    if state.remote_peer || !state.session_journal.as_ref()?.queue_dirty {
        return None;
    }
    let id = real_session_id(state)?.to_owned();
    state.session_journal.as_mut()?.queue_dirty = false;
    let title = state
        .sessions
        .iter()
        .find(|row| row.matches(state.backend, Some(&id)))
        .map(|row| row.title.clone());
    Some(session_store::QueueSave {
        backend: state.backend,
        cwd: state.cwd.clone(),
        title,
        id,
        queued: state.queued_prompts.iter().map(|q| q.text.clone()).collect(),
    })
}

/// Writes a pending queue save on the blocking pool so the engine keeps serving commands.
pub(super) async fn flush_queue_async(state: &mut AppState) -> bool {
    let Some(job) = queue_job(state) else { return true };
    let error = match tokio::task::spawn_blocking(move || session_store::save_queued(&job)).await {
        Ok(Ok(())) => return true,
        Ok(Err(error)) => error.to_string(),
        Err(error) => error.to_string(),
    };
    state.set_toast(format!("Couldn't save queued messages: {error}"));
    false
}

/// Blocking variant for shutdown.
pub(super) fn persist_queue_now(state: &mut AppState) {
    let Some(job) = queue_job(state) else { return };
    if let Err(error) = session_store::save_queued(&job) {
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
            return false;
        }
    };
    if let Some(journal) = state.session_journal.as_mut() {
        journal.queue_restored = Some((state.backend, id.to_owned()));
    }
    merge_restored_queue(&mut state.queued_prompts, saved)
}

fn merge_restored_queue(queue: &mut Vec<QueuedPrompt>, saved: Vec<String>) -> bool {
    let mut existing = std::collections::HashMap::<&str, usize>::new();
    for prompt in &*queue {
        *existing.entry(&prompt.text).or_default() += 1;
    }
    let missing: Vec<_> = saved.into_iter().filter(|text| {
        if let Some(count) = existing.get_mut(text.as_str()).filter(|count| **count > 0) {
            *count -= 1;
            return false;
        }
        true
    }).collect();
    let added = !missing.is_empty();
    queue.extend(missing.into_iter().map(|text| QueuedPrompt {
        id: super::engine::next_queue_id(), text, steered: false,
    }));
    added
}

pub(super) fn reset(state: &mut AppState) {
    flush(state);
    state.session_journal = state.session_journal.as_ref().map(|_| Journal::default());
    state.reset_title_state();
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

fn decode_history(saved: Vec<StoredEvent>) -> Vec<(AcpEvent, i64)> {
    saved.into_iter()
        .filter_map(|event| Some((transcript::decode(&event.update)?, event.ts)))
        .collect()
}

fn replay_saved(state: &mut AppState, decoded: Vec<(AcpEvent, i64)>) {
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
}

/// Non-blocking transcript + queue restore for Tokio tasks: reads `sessions.json` once and
/// falls back to the native CLI transcript (Claude, Codex, or Antigravity) on the blocking pool,
/// then finishes backfilling before a live append can make the transcript appear populated.
pub(super) async fn restore_async(state: &mut AppState, id: &str) {
    if state.remote_peer || is_placeholder_id(id) {
        return;
    }
    let Some(journal) = &state.session_journal else {
        let backend = state.backend;
        let native_id = id.to_owned();
        if let Ok(native) =
            tokio::task::spawn_blocking(move || super::history::load(backend, &native_id)).await
        {
            super::history::apply(state, native);
        }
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
    let backend = state.backend;
    let id_owned = id.to_owned();
    let loaded = tokio::task::spawn_blocking(move || {
        let saved = session_store::load_session(backend, &id_owned)
            .map(|(events, queue)| (decode_history(events), queue));
        let native = if saved.as_ref().is_ok_and(|(events, _)| !events.is_empty()) {
            Vec::new()
        } else {
            super::history::load(backend, &id_owned)
        };
        (saved, native)
    })
    .await;

    let (saved, native) = match loaded {
        Ok(pair) => pair,
        Err(error) => {
            state.set_toast(format!("Couldn't read session history: {error}"));
            return;
        }
    };
    let decoded = match saved {
        Ok((events, queue)) => {
            if let Some(journal) = state.session_journal.as_mut() {
                journal.queue_restored = Some((state.backend, id.to_owned()));
            }
            merge_restored_queue(&mut state.queued_prompts, queue);
            events
        }
        Err(error) => {
            state.set_toast(format!("Couldn't read session history: {error}"));
            Vec::new()
        }
    };
    if decoded.is_empty() && native.is_empty() {
        return;
    }

    state.items.clear();
    state.tools.clear();
    state.plan.clear();
    state.subagents.clear();
    state.reset_usage();
    state.turn_started_at = None;
    state.fixed_turn_elapsed_secs = None;
    if !decoded.is_empty() {
        replay_saved(state, decoded);
    } else {
        let events: Vec<_> = native
            .iter()
            .filter_map(|event| Some(StoredEvent { ts: 0, update: transcript::encode(event)? }))
            .collect();
        if !events.is_empty() {
            let snap = session_store::SessionMetaSnapshot::from_state(state, id);
            let id_owned = id.to_owned();
            let result = tokio::task::spawn_blocking(move || {
                session_store::append_snapshot(&snap, &id_owned, &events, true)
            })
            .await
            .map_err(std::io::Error::other)
            .flatten();
            if let Err(error) = result {
                state.set_toast(format!("Couldn't backfill session history: {error}"));
            }
        }
        super::history::apply(state, native);
    }
    if let Some(journal) = state.session_journal.as_mut() {
        journal.restored = Some((state.backend, id.to_owned()));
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
    let decoded = decode_history(saved);
    restore_queue(state, id);
    if decoded.is_empty() && native.is_empty() {
        return;
    }

    state.items.clear();
    state.tools.clear();
    state.plan.clear();
    state.subagents.clear();
    state.reset_usage();
    state.turn_started_at = None;
    state.fixed_turn_elapsed_secs = None;
    if !decoded.is_empty() {
        replay_saved(state, decoded);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::config::AppConfig;

    #[test]
    fn first_prompt_follows_the_real_session_id() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.session_journal = Some(Journal::default());
        state.session_id = Some("codex-live".into());
        assert_eq!(state.name_session_from_prompt(Some("Fix the sidebar")), None);
        assert_eq!(state.name_session_from_prompt(Some("Second prompt")), None);
        state.handle_acp_event(AcpEvent::SessionReady {
            session_id: "real-id".into(),
            modes: vec![],
            current_mode: None,
            models: vec![],
            current_model: None,
        });
        state.sessions[0].title = "[Acrux runtime] You are running inside Acrux".into();
        let (id, title) = state.name_session_from_prompt(None).unwrap();
        assert_eq!(id, "real-id");
        assert_eq!(title, "Fix the sidebar");
        assert_eq!(state.name_session_from_prompt(Some("Later")), None);

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("metadata.json");
        let mut meta = crate::orbit::session_meta::SessionMeta::default();
        meta.rename(state.backend, &id, &title).unwrap();
        meta.save_to(&file).unwrap();
        state.sessions[0].title = "Codex session".into();
        crate::orbit::session_meta::SessionMeta::load_from(&file).apply_all(&mut state.sessions);
        assert_eq!(state.sessions[0].title, "Fix the sidebar");
    }

    #[test]
    fn unknown_stored_events_do_not_count_as_replayable_history() {
        let unknown = StoredEvent {
            ts: 1,
            update: serde_json::json!({"sessionUpdate": "future_kind"}),
        };
        assert!(decode_history(vec![unknown]).is_empty());
    }

    #[test]
    fn pending_queue_survives_placeholder_until_id_arrives() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.session_journal = Some(Journal::default());
        state.session_id = Some("codex-live".into());
        merge_restored_queue(&mut state.queued_prompts, vec!["later".into()]);
        persist_queue(&mut state);
        assert!(queue_job(&mut state).is_none());
        state.session_id = Some("real-id".into());
        let job = queue_job(&mut state).unwrap();
        assert_eq!(job.id, "real-id");
        assert_eq!(job.queued, ["later"]);
        assert!(queue_job(&mut state).is_none());
    }

    #[tokio::test]
    async fn persist_worker_barrier_and_finish_complete_without_blocking() {
        let (worker, mut err_rx) = PersistWorker::spawn();
        let mut state = AppState::new(".".to_string(), AppConfig::default());
        state.session_journal = Some(Journal::default());
        // Placeholder session ID avoids touching the user's real state dir.
        state.session_id = Some("live".to_string());
        record(&mut state, &AcpEvent::UserMessageChunk("hello".to_string()));
        persist_queue(&mut state);
        worker.enqueue_flush(&mut state);
        worker.enqueue_queue(&mut state);
        worker.barrier().await;
        assert!(worker.save_queue_and_wait(&mut state).await);
        worker.finish().await;
        assert!(err_rx.try_recv().is_err());
    }
}
