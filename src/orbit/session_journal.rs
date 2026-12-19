use tokio::sync::{mpsc, oneshot};

use super::acp::{AcpEvent, transcript};
use super::backend::BackendKind;
use super::session_store::{self, StoredEvent};
use super::state::{AppState, QueuedPrompt, StreamItem};

pub(super) enum PersistStatus {
    Unsaved(String),
    Recovered,
    TitleFailed(String),
}

impl PersistStatus {
    pub(super) fn apply(self, state: &mut AppState) {
        match self {
            Self::Unsaved(error) => state.persistence_error = Some(error),
            Self::Recovered => state.persistence_error = None,
            Self::TitleFailed(error) => state.error_banner = Some(error),
        }
    }
}

enum PersistJob {
    Write {
        data: std::sync::Arc<Write>,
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
    Barrier(oneshot::Sender<Result<(), String>>),
}

enum Write {
    Append(session_store::SessionMetaSnapshot, String, Vec<StoredEvent>),
    Queue(session_store::QueueSave),
}

impl Write {
    fn persist(&self) -> Result<(), String> {
        match self {
            Self::Append(snap, id, events) => session_store::append_snapshot(snap, id, events, false)
                .map_err(|e| format!("Couldn't save session history: {e}")),
            Self::Queue(job) => session_store::save_queued(job)
                .map_err(|e| format!("Couldn't save queued messages: {e}")),
        }
    }
}

type Backlog = std::collections::VecDeque<std::sync::Arc<Write>>;

/// Merge adjacent asynchronous writes only. A queue edit awaiting confirmation must
/// remain individually reversible, and a barrier cannot be crossed.
fn coalesce(pending: &mut Backlog, mut next: std::sync::Arc<Write>) {
    use std::sync::Arc;
    match (pending.back_mut().and_then(Arc::get_mut), Arc::get_mut(&mut next)) {
        (Some(Write::Append(previous, id, events)), Some(Write::Append(latest, key, more)))
            if previous.backend == latest.backend && id == key =>
        {
            events.append(more);
            std::mem::swap(previous, latest);
        }
        (Some(Write::Queue(previous)), Some(Write::Queue(latest)))
            if previous.backend == latest.backend && previous.id == latest.id =>
        {
            std::mem::swap(previous, latest);
        }
        _ => pending.push_back(next),
    }
}

async fn drain_pending(pending: &mut Backlog) -> Result<(), String> {
    while let Some(data) = pending.front().cloned() {
        tokio::task::spawn_blocking(move || data.persist()).await.map_err(|e| e.to_string())??;
        pending.pop_front();
    }
    Ok(())
}

/// Ordered background persistence worker for a tab's [`Core`].
///
/// All journal, queue, and title writes run off the `Core::run` event loop in FIFO order so
/// user commands (`Cmd::Submit`, queueing, etc.) are never delayed by disk I/O or lock contention.
pub(super) struct PersistWorker {
    tx: mpsc::UnboundedSender<PersistJob>,
    handle: tokio::task::JoinHandle<Result<(), String>>,
}

impl PersistWorker {
    pub(super) fn spawn() -> (Self, mpsc::UnboundedReceiver<PersistStatus>) {
        let (tx, mut rx) = mpsc::unbounded_channel::<PersistJob>();
        let (status_tx, status_rx) = mpsc::unbounded_channel();
        let handle = tokio::spawn(async move {
            let mut pending = Backlog::new();
            let mut retry = tokio::time::interval(std::time::Duration::from_secs(2));
            retry.tick().await;
            let mut deferred = None;
            loop {
                let job = if let Some(job) = deferred.take() { job } else { tokio::select! {
                    next = rx.recv() => match next {
                        Some(job) => job,
                        None => return drain_pending(&mut pending).await,
                    },
                    _ = retry.tick(), if !pending.is_empty() => {
                        if drain_pending(&mut pending).await.is_ok() {
                            let _ = status_tx.send(PersistStatus::Recovered);
                        }
                        continue;
                    }
                }};
                match job {
                    PersistJob::Write { data, reply } => {
                        let retrying = !pending.is_empty();
                        if reply.is_some() {
                            pending.push_back(data);
                        } else {
                            coalesce(&mut pending, data);
                            for _ in 1..64 {
                                match rx.try_recv() {
                                    Ok(PersistJob::Write { data, reply: None }) => coalesce(&mut pending, data),
                                    Ok(other) => {
                                        deferred = Some(other);
                                        break;
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        let outcome = drain_pending(&mut pending).await;
                        if let Some(reply) = reply {
                            // Synchronous edits are rolled back by their caller on failure.
                            if outcome.is_err() { pending.pop_back(); }
                            let _ = reply.send(outcome);
                        } else if let Err(error) = outcome {
                            let _ = status_tx.send(PersistStatus::Unsaved(error));
                        }
                        if retrying && pending.is_empty() {
                            let _ = status_tx.send(PersistStatus::Recovered);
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
                                let _ = status_tx.send(PersistStatus::TitleFailed(error));
                            }
                            Err(error) => {
                                let _ = status_tx.send(PersistStatus::TitleFailed(format!("Couldn't save the session title: {error}")));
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
                                let _ = status_tx.send(PersistStatus::TitleFailed(error));
                            }
                            Err(error) => {
                                let _ = status_tx.send(PersistStatus::TitleFailed(format!("Couldn't save the session title: {error}")));
                            }
                        }
                    }
                    PersistJob::Barrier(done) => {
                        let retrying = !pending.is_empty();
                        let result = drain_pending(&mut pending).await;
                        if retrying && result.is_ok() { let _ = status_tx.send(PersistStatus::Recovered); }
                        let _ = done.send(result);
                    }
                }
            }
        });
        (Self { tx, handle }, status_rx)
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
        let job = PersistJob::Write { data: Write::Append(snap, id, pending).into(), reply: None };
        if let Err(mpsc::error::SendError(PersistJob::Write { data, .. })) = self.tx.send(job) {
            if let Some(Write::Append(_, _, events)) = std::sync::Arc::into_inner(data)
                && let Some(journal) = state.session_journal.as_mut()
            {
                journal.pending = events;
            }
            state.persistence_error = Some("History writer stopped. Changes remain unsaved.".into());
        }
    }

    /// Moves a dirty queue snapshot onto the background writer without blocking.
    pub(super) fn enqueue_queue(&self, state: &mut AppState) {
        let Some(job) = queue_job(state) else { return };
        if self.tx.send(PersistJob::Write { data: Write::Queue(job).into(), reply: None }).is_err() {
            persist_queue(state);
            state.persistence_error = Some("Queue writer stopped. Changes remain unsaved.".into());
        }
    }

    /// Saves a dirty queue snapshot in FIFO order and waits for the result (used for rollback on
    /// queue edits).
    pub(super) async fn save_queue_and_wait(&self, state: &mut AppState) -> bool {
        let Some(job) = queue_job(state) else { return true };
        let (reply_tx, reply_rx) = oneshot::channel();
        if self.tx.send(PersistJob::Write { data: Write::Queue(job).into(), reply: Some(reply_tx) }).is_err() {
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
    pub(super) async fn barrier(&self) -> Result<(), String> {
        let (done_tx, done_rx) = oneshot::channel();
        self.tx.send(PersistJob::Barrier(done_tx)).map_err(|_| "Persistence stopped")?;
        done_rx.await.map_err(|_| "Persistence stopped")?
    }

    pub(super) async fn finish(self) -> Result<(), String> {
        drop(self.tx);
        self.handle.await.map_err(|e| e.to_string())?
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

/// Marks the queue for the next ordered write, including the final shutdown flush.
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
            .map(|(events, queue)| {
                let mut decoded = decode_history(events);
                if !decoded.is_empty() && !super::direct_chat::is_direct_session(&id_owned) {
                    super::message_breaks::restore(backend, &id_owned, &mut decoded);
                }
                (decoded, queue)
            });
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

    #[test]
    fn slow_writer_combines_only_adjacent_batches_of_the_same_session() {
        let state = AppState::new(".".into(), AppConfig::default());
        let mut pending = Backlog::new();
        let append = |id: &str, ts| Write::Append(
            session_store::SessionMetaSnapshot::from_state(&state, id),
            id.into(), vec![StoredEvent { ts, update: serde_json::Value::Null }],
        ).into();
        for ts in 0..100 { coalesce(&mut pending, append("a", ts)); }
        coalesce(&mut pending, append("b", 100));
        coalesce(&mut pending, append("a", 101));
        assert_eq!(pending.len(), 3);
        let Write::Append(_, _, events) = pending[0].as_ref() else { panic!() };
        assert!(events.iter().map(|event| event.ts).eq(0..100));
    }

    #[tokio::test]
    async fn persist_worker_barrier_and_finish_complete_without_blocking() {
        if crate::test_profile::isolated(|_, _| {}) { return; }
        let (worker, mut status_rx) = PersistWorker::spawn();
        let mut state = AppState::new(".".to_string(), AppConfig::default());
        state.session_journal = Some(Journal::default());
        let id = "test-worker";
        state.session_id = Some(id.into());
        let dir = crate::state_dir().unwrap();
        assert!(dir.starts_with(std::env::var_os("ACRUX_TEST_HOME").unwrap()));
        let blocked = dir.join("sessions.json.tmp");
        std::fs::create_dir_all(&blocked).unwrap();
        record(&mut state, &AcpEvent::UserMessageChunk("hello".into()));
        state.queued_prompts.push(QueuedPrompt { id: "q".into(), text: "waiting".into(), steered: false });
        persist_queue(&mut state);
        worker.enqueue_flush(&mut state);
        worker.enqueue_queue(&mut state);
        assert!(worker.barrier().await.is_err());
        let mut displayed = AppState::new(".".to_string(), AppConfig::default());
        status_rx.try_recv().unwrap().apply(&mut displayed);
        displayed.reset_conversation();
        assert!(displayed.persistence_error.is_some());
        displayed.error_banner = Some("Agent disconnected".into());
        std::fs::remove_dir(blocked).unwrap();
        record(&mut state, &AcpEvent::AgentMessageChunk("reply".into()));
        worker.enqueue_flush(&mut state);
        worker.barrier().await.unwrap();
        worker.finish().await.unwrap();
        while let Ok(status) = status_rx.try_recv() {
            status.apply(&mut displayed);
        }
        assert!(displayed.persistence_error.is_none());
        assert_eq!(displayed.error_banner.as_deref(), Some("Agent disconnected"));
        let events = session_store::events(state.backend, id).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].update["content"]["text"], "hello");
        assert_eq!(events[1].update["content"]["text"], "reply");
        assert_eq!(session_store::queued(state.backend, id).unwrap(), ["waiting"]);
    }
}
