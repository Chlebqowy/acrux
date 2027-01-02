use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::acp::{ModeOption, ModelOption, SessionSummary};
use super::backend::BackendKind;
use super::session_meta::SessionMeta;
use super::state::AppState;

static META_CACHE: Mutex<Option<(PathBuf, Option<SystemTime>, SessionMeta)>> = Mutex::new(None);
type StoreCacheEntry = (PathBuf, Option<SystemTime>, u64, Arc<SessionFile>);
static STORE_CACHE: Mutex<Option<StoreCacheEntry>> = Mutex::new(None);

const SESSIONS: &str = "sessions.json";
const METADATA: &str = "session-meta.json";
const BACKUP: &str = "sessions.metadata-v0.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct StoredEvent {
    pub ts: i64,
    pub update: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SessionFile {
    version: u32,
    saved_at: i64,
    sessions: Vec<Value>,
}

impl Default for SessionFile {
    fn default() -> Self {
        Self { version: 1, saved_at: 0, sessions: Vec::new() }
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn directory() -> io::Result<PathBuf> {
    crate::state_dir().ok_or_else(|| io::Error::other("no home folder"))
}

fn read(path: &Path) -> io::Result<Option<Value>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn atomic_write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let out = options.open(&tmp)?;
    let mut writer = io::BufWriter::new(out);
    serde_json::to_writer_pretty(&mut writer, value).map_err(io::Error::other)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    let out = writer.into_inner().map_err(io::IntoInnerError::into_error)?;
    out.sync_all()?;
    drop(out);
    fs::rename(tmp, path)
}

fn load_locked(dir: &Path) -> io::Result<(File, SessionFile, SessionMeta)> {
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("sessions.lock"))?;
    lock.lock()?;
    let path = dir.join(SESSIONS);
    let meta_path = dir.join(METADATA);
    let existing_meta =
        read(&meta_path)?.map(serde_json::from_value).transpose().map_err(io::Error::other)?;
    let needs_metadata = existing_meta.is_none();
    let mut meta = existing_meta.unwrap_or_default();
    // The file lock excludes writers. Reuse an unshared cache entry without cloning
    // the whole history, and leave the cache empty if a subsequent write fails.
    if !needs_metadata && let Ok(mut cache) = STORE_CACHE.lock()
        && let Some((cached, time, size, _)) = cache.as_ref()
        && cached == &path && (*time, *size) == file_stamp(&path)
        && let Some((_, _, _, store)) = cache.take()
    {
        return Ok((lock, Arc::unwrap_or_clone(store), meta));
    }
    let mut store = SessionFile::default();
    match read(&path)? {
        Some(value) if value.is_array() => {
            store.sessions = serde_json::from_value(value).map_err(io::Error::other)?;
        }
        Some(value) if value.get("sessions").is_some() => {
            store = serde_json::from_value(value).map_err(io::Error::other)?;
            if store.version != 1 {
                return Err(io::Error::other(format!(
                    "unsupported session file version {}",
                    store.version
                )));
            }
        }
        Some(value)
            if value.get("titles").is_some()
                || value.get("removed").is_some()
                || value.as_object().is_some_and(|fields| fields.is_empty()) =>
        {
            meta = serde_json::from_value(value.clone()).map_err(io::Error::other)?;
            let backup = dir.join(BACKUP);
            if !backup.exists() {
                atomic_write(&backup, &value)?;
            }
            atomic_write(&meta_path, &meta)?;
            atomic_write(&path, &store)?;
        }
        Some(_) => return Err(io::Error::other("unrecognized session file")),
        None => {}
    }
    if needs_metadata && !meta_path.exists() {
        atomic_write(&meta_path, &meta)?;
    }
    Ok((lock, store, meta))
}

fn file_stamp(path: &Path) -> (Option<SystemTime>, u64) {
    fs::metadata(path)
        .map(|m| (m.modified().ok(), m.len()))
        .unwrap_or((None, 0))
}

fn cache_store(path: &Path, store: &Arc<SessionFile>) {
    let (mtime, len) = file_stamp(path);
    if let Ok(mut guard) = STORE_CACHE.lock() {
        *guard = Some((path.to_path_buf(), mtime, len, Arc::clone(store)));
    }
}

fn load_cached(dir: &Path) -> io::Result<(Arc<SessionFile>, SessionMeta)> {
    let path = dir.join(SESSIONS);
    let (mtime, len) = file_stamp(&path);
    if let Ok(guard) = STORE_CACHE.lock()
        && let Some((cached_path, cached_mtime, cached_len, cached_store)) = guard.as_ref()
        && *cached_path == path
        && *cached_mtime == mtime
        && *cached_len == len
    {
        return Ok((Arc::clone(cached_store), metadata_at(dir)));
    }
    let (_lock, store, meta) = load_locked(dir)?;
    let store = Arc::new(store);
    cache_store(&path, &store);
    Ok((store, meta))
}

fn save(path: &Path, store: &mut SessionFile) -> io::Result<()> {
    store.saved_at = now();
    store
        .sessions
        .sort_by_key(|row| std::cmp::Reverse(row["updatedAt"].as_i64().unwrap_or_default()));
    atomic_write(path, store)?;
    cache_store(path, &Arc::new(std::mem::take(store)));
    Ok(())
}

fn metadata_at(dir: &Path) -> SessionMeta {
    let path = dir.join(METADATA);
    let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
    if let Ok(guard) = META_CACHE.lock()
        && let Some((cached_path, cached_mtime, cached_meta)) = guard.as_ref()
        && *cached_path == path
        && *cached_mtime == mtime
    {
        return cached_meta.clone();
    }
    // Atomic replacements make this read safe without locking or reading all transcripts.
    let meta = match read(&path) {
        Ok(Some(value)) => serde_json::from_value(value).unwrap_or_default(),
        _ => SessionMeta::load_from(&dir.join(SESSIONS)),
    };
    if let Ok(mut guard) = META_CACHE.lock() {
        *guard = Some((path, mtime, meta.clone()));
    }
    meta
}

pub(super) fn metadata() -> SessionMeta {
    let Ok(dir) = directory() else { return SessionMeta::default() };
    metadata_at(&dir)
}

pub(super) fn edit_metadata<T>(
    edit: impl FnOnce(&mut SessionMeta) -> Result<T, String>,
) -> Result<T, String> {
    let dir = directory().map_err(|error| error.to_string())?;
    let (_lock, mut store, mut meta) = load_locked(&dir).map_err(|error| error.to_string())?;
    let result = edit(&mut meta)?;
    let meta_path = dir.join(METADATA);
    atomic_write(&meta_path, &meta).map_err(|error| error.to_string())?;
    let mtime = fs::metadata(&meta_path).and_then(|m| m.modified()).ok();
    if let Ok(mut guard) = META_CACHE.lock() {
        *guard = Some((meta_path, mtime, meta.clone()));
    }
    for row in &mut store.sessions {
        if let Some(summary) = summary(row)
            && let Some(title) = meta.titles.get(&summary.key())
        {
            row["title"] = json!(title);
            row["customTitle"] = json!(true);
        }
    }
    store.sessions.retain(|row| summary(row).is_none_or(|row| !meta.removed.contains(&row.key())));
    save(&dir.join(SESSIONS), &mut store).map_err(|error| error.to_string())?;
    Ok(result)
}

fn summary(row: &Value) -> Option<SessionSummary> {
    let backend = BackendKind::parse(row.get("backend")?.as_str()?)?;
    let native_key = match backend {
        BackendKind::Claude => "claudeSessionId",
        BackendKind::Codex => "codexThreadId",
        _ => "id",
    };
    let id = row
        .get(native_key)
        .and_then(Value::as_str)
        .or_else(|| row.get("id").and_then(Value::as_str))?;
    let updated_ms = row["updatedAt"].as_i64().unwrap_or_default();
    let updated_at = chrono::DateTime::from_timestamp_millis(updated_ms)
        .map(|time| time.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    Some(SessionSummary {
        backend,
        id: id.to_owned(),
        title: row["title"].as_str().unwrap_or("Session").to_owned(),
        cwd: row["cwd"].as_str().unwrap_or_default().to_owned(),
        updated_ms,
        updated_at,
        pinned: row["pinned"].as_bool().unwrap_or(false),
    })
}

pub(super) fn catalog() -> io::Result<Vec<SessionSummary>> {
    let (store, meta) = load_cached(&directory()?)?;
    Ok(store
        .sessions
        .iter()
        .filter_map(summary)
        .filter(|row| !meta.removed.contains(&row.key()))
        .collect())
}

pub(super) fn load_session(
    backend: BackendKind,
    id: &str,
) -> io::Result<(Vec<StoredEvent>, Vec<String>)> {
    let (store, meta) = load_cached(&directory()?)?;
    let key = format!("{}:{id}", backend.short_label());
    if meta.removed.contains(&key) {
        return Ok((Vec::new(), Vec::new()));
    }
    let Some(row) = store.sessions.iter().find(|row| matches_session(row, backend, id)) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let events = row["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|event| serde_json::from_value(event.clone()).ok())
        .collect();
    let queued = row["queued"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
        .collect();
    Ok((events, queued))
}

pub(super) fn events(backend: BackendKind, id: &str) -> io::Result<Vec<StoredEvent>> {
    let (store, meta) = load_cached(&directory()?)?;
    let key = format!("{}:{id}", backend.short_label());
    if meta.removed.contains(&key) {
        return Ok(Vec::new());
    }
    let Some(row) = store.sessions.iter().find(|row| matches_session(row, backend, id)) else {
        return Ok(Vec::new());
    };
    Ok(row["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|event| serde_json::from_value(event.clone()).ok())
        .collect())
}

pub(super) fn local_context(id: &str) -> Option<(String, Vec<Value>)> {
    let (store, meta) = load_cached(&directory().ok()?).ok()?;
    if meta.removed.contains(&format!("local:{id}")) {
        return None;
    }
    let row = store.sessions.iter().find(|row| matches_session(row, BackendKind::Local, id))?;
    Some((row["model"].as_str()?.to_owned(), row["localHistory"].as_array()?.clone()))
}

pub(super) fn local_messages(events: &[Value]) -> Vec<Value> {
    let mut messages: Vec<(bool, String)> = Vec::new();
    for event in events {
        let update = &event["update"];
        let is_user = match update["sessionUpdate"].as_str() {
            Some("user_message" | "user_message_chunk") => true,
            Some("agent_message_chunk") => false,
            _ => continue,
        };
        let Some(text) = update.pointer("/content/text").and_then(Value::as_str) else { continue };
        if !is_user && let Some((false, last)) = messages.last_mut() {
            last.push_str(text);
        } else {
            messages.push((is_user, text.to_owned()));
        }
    }
    let start = messages.len().saturating_sub(60);
    messages.into_iter().skip(start).map(|(is_user, text)| {
        json!({ "role": if is_user { "user" } else { "assistant" }, "content": text })
    }).collect()
}

fn matches_session(row: &Value, backend: BackendKind, id: &str) -> bool {
    summary(row).is_some_and(|row| row.matches(backend, Some(id)))
}

pub(super) fn queued(backend: BackendKind, id: &str) -> io::Result<Vec<String>> {
    queued_at(&directory()?, backend, id)
}

fn queued_at(dir: &Path, backend: BackendKind, id: &str) -> io::Result<Vec<String>> {
    let (store, meta) = load_cached(dir)?;
    let key = format!("{}:{id}", backend.short_label());
    if meta.removed.contains(&key) {
        return Ok(Vec::new());
    }
    let Some(row) = store.sessions.iter().find(|row| matches_session(row, backend, id)) else {
        return Ok(Vec::new());
    };
    Ok(row["queued"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
        .collect())
}

/// Owned inputs of a queue save, so the disk write can run off the engine task.
pub(super) struct QueueSave {
    pub backend: BackendKind,
    pub cwd: String,
    pub title: Option<String>,
    pub id: String,
    pub queued: Vec<String>,
}

pub(super) fn save_queued(job: &QueueSave) -> io::Result<()> {
    save_queued_at(&directory()?, job)
}

fn save_queued_at(dir: &Path, job: &QueueSave) -> io::Result<()> {
    let QueueSave { backend, cwd, title, id, queued } = job;
    let (id, backend) = (id.as_str(), *backend);
    let (_lock, mut store, meta) = load_locked(dir)?;
    let key = format!("{}:{id}", backend.short_label());
    if meta.removed.contains(&key) {
        return Ok(());
    }
    let index = store.sessions.iter().position(|row| matches_session(row, backend, id));
    if queued.is_empty() {
        let Some(index) = index else { return Ok(()) };
        let changed = store.sessions[index]
            .as_object_mut()
            .and_then(|fields| fields.remove("queued"))
            .is_some();
        if !changed {
            return Ok(());
        }
        return save(&dir.join(SESSIONS), &mut store);
    }
    let time = now();
    let custom_title = meta.titles.get(&key);
    let title = custom_title
        .map(String::as_str)
        .or(title.as_deref())
        .unwrap_or("Session");
    let row = if let Some(index) = index {
        &mut store.sessions[index]
    } else {
        let mut row = json!({
            "id": id, "backend": backend, "title": title, "customTitle": custom_title.is_some(),
            "cwd": cwd, "createdAt": time, "events": [], "usage": null,
        });
        match backend {
            BackendKind::Claude => row["claudeSessionId"] = json!(id),
            BackendKind::Codex => row["codexThreadId"] = json!(id),
            _ => {}
        }
        store.sessions.push(row);
        store.sessions.last_mut().expect("session just inserted")
    };
    row["updatedAt"] = json!(time);
    row["queued"] = json!(queued);
    save(&dir.join(SESSIONS), &mut store)
}

/// Lightweight owned snapshot of session metadata for background `spawn_blocking` flushes.
pub(super) struct SessionMetaSnapshot {
    pub backend: BackendKind,
    pub cwd: String,
    pub title: Option<String>,
    pub current_model: String,
    pub current_mode: String,
    pub effort: String,
    pub modes: Vec<ModeOption>,
    pub models: Vec<ModelOption>,
}

impl SessionMetaSnapshot {
    pub(super) fn from_state(state: &AppState, id: &str) -> Self {
        let title = state
            .sessions
            .iter()
            .find(|row| row.matches(state.backend, Some(id)))
            .map(|row| row.title.clone());
        Self {
            backend: state.backend,
            cwd: state.cwd.clone(),
            title,
            current_model: state.current_model.clone(),
            current_mode: state.current_mode.clone(),
            effort: state.current_effort().to_owned(),
            modes: state.modes.clone(),
            models: state.models.clone(),
        }
    }
}

pub(super) fn append(
    state: &AppState,
    id: &str,
    events: &[StoredEvent],
    backfill: bool,
) -> io::Result<()> {
    let snap = SessionMetaSnapshot::from_state(state, id);
    append_snapshot(&snap, id, events, backfill)
}

pub(super) fn append_snapshot(
    snap: &SessionMetaSnapshot,
    id: &str,
    events: &[StoredEvent],
    backfill: bool,
) -> io::Result<()> {
    append_snapshot_at(&directory()?, snap, id, events, backfill)
}

#[cfg(test)]
fn append_at(
    dir: &Path,
    state: &AppState,
    id: &str,
    events: &[StoredEvent],
    backfill: bool,
) -> io::Result<()> {
    let snap = SessionMetaSnapshot::from_state(state, id);
    append_snapshot_at(dir, &snap, id, events, backfill)
}

fn append_snapshot_at(
    dir: &Path,
    state: &SessionMetaSnapshot,
    id: &str,
    events: &[StoredEvent],
    backfill: bool,
) -> io::Result<()> {
    let (_lock, mut store, meta) = load_locked(dir)?;
    let key = format!("{}:{id}", state.backend.short_label());
    if meta.removed.contains(&key) {
        return Ok(());
    }
    let time = now();
    let custom_title = meta.titles.get(&key);
    let title = custom_title
        .map(String::as_str)
        .or(state.title.as_deref())
        .unwrap_or("Session");
    let index = store.sessions.iter().position(|row| matches_session(row, state.backend, id));
    if backfill
        && index.is_some_and(|i| {
            store.sessions[i]["events"].as_array().is_some_and(|events| !events.is_empty())
        })
    {
        return Ok(());
    }
    let row = if let Some(index) = index {
        &mut store.sessions[index]
    } else {
        let mut row = json!({
            "id": id, "backend": state.backend, "title": title, "customTitle": custom_title.is_some(),
            "cwd": state.cwd, "createdAt": time, "events": [], "usage": null,
        });
        match state.backend {
            BackendKind::Claude => row["claudeSessionId"] = json!(id),
            BackendKind::Codex => row["codexThreadId"] = json!(id),
            _ => {}
        }
        store.sessions.push(row);
        store.sessions.last_mut().expect("session just inserted")
    };
    if row["customTitle"] != true || custom_title.is_some() {
        row["title"] = json!(title);
        row["customTitle"] = json!(custom_title.is_some());
    }
    row["cwd"] = json!(state.cwd);
    row["model"] = json!(state.current_model);
    row["mode"] = json!(state.current_mode);
    row["effort"] = json!(state.effort);
    row["availableModes"] = json!(
        state
            .modes
            .iter()
            .map(|mode| {
                json!({ "id": mode.id, "name": mode.name, "description": mode.description })
            })
            .collect::<Vec<_>>()
    );
    row["availableModels"] = json!(
        state
            .models
            .iter()
            .map(|model| {
                json!({ "id": model.id, "name": model.name, "description": model.description })
            })
            .collect::<Vec<_>>()
    );
    row["updatedAt"] = json!(time);
    if !row["events"].is_array() {
        row["events"] = json!([]);
    }
    let saved = row["events"].as_array_mut().expect("events array");
    for event in events {
        let kind = event.update["sessionUpdate"].as_str();
        if matches!(kind, Some("agent_message_chunk" | "agent_thought_chunk"))
            && let Some(previous) = saved.last_mut()
            && previous["update"]["sessionUpdate"].as_str() == kind
            && let Some(right) = event.update["content"]["text"].as_str()
            && let Some(Value::String(left)) = previous.pointer_mut("/update/content/text")
        {
            left.push_str(right);
        } else {
            saved.push(json!(event));
        }
    }
    if state.backend == BackendKind::Local {
        row["localHistory"] = json!(local_messages(saved));
    }
    save(&dir.join(SESSIONS), &mut store)
}

/// Only visible conversation text, using the same filtering as local model history.
pub(crate) fn saved_chat(backend: BackendKind, id: &str) -> io::Result<Vec<Value>> {
    let (store, meta) = load_cached(&directory()?)?;
    if meta.removed.contains(&format!("{}:{id}", backend.short_label())) {
        return Ok(Vec::new());
    }
    let Some(row) = store.sessions.iter().find(|r| matches_session(r, backend, id)) else {
        return Ok(Vec::new());
    };
    if row["queued"].as_array().is_some_and(|q| !q.is_empty()) {
        return Err(io::Error::other("Wait for queued messages to finish"));
    }
    Ok(row["events"].as_array().map_or_else(Vec::new, |events| local_messages(events)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::acp::{
        AcpEvent, ToolCallKind, ToolCallStatus, protocol::ToolUpdatePayload, transcript,
    };
    use crate::orbit::config::AppConfig;

    fn scratch(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "acrux-session-storage-{}-{}-{name}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
        ))
    }

    #[test]
    fn migrates_metadata_and_keeps_a_backup() {
        let dir = scratch("migration");
        fs::create_dir_all(&dir).unwrap();
        let legacy =
            json!({ "titles": { "claude:first": "Keep me" }, "removed": ["claude:removed"] });
        fs::write(dir.join(SESSIONS), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let (lock, store, meta) = load_locked(&dir).unwrap();
        assert_eq!(store.version, 1);
        assert!(store.sessions.is_empty());
        assert_eq!(meta.titles["claude:first"], "Keep me");
        assert!(meta.removed.contains("claude:removed"));
        assert_eq!(read(&dir.join(BACKUP)).unwrap(), Some(legacy));
        drop(lock);
        let (lock, _, loaded) = load_locked(&dir).unwrap();
        assert_eq!(loaded, meta);
        drop(lock);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn local_context_uses_only_chat_messages() {
        let events = [
            json!({ "update": { "sessionUpdate": "user_message", "content": { "text": "Hi" } } }),
            json!({ "update": { "sessionUpdate": "agent_message_chunk", "content": { "text": "Hello" } } }),
            json!({ "update": { "sessionUpdate": "agent_thought_chunk", "content": { "text": "Thinking" } } }),
            json!({ "update": { "sessionUpdate": "agent_message_chunk", "content": { "text": " there" } } }),
        ];
        assert_eq!(
            local_messages(&events),
            [
                json!({ "role": "user", "content": "Hi" }),
                json!({ "role": "assistant", "content": "Hello there" }),
            ]
        );
    }

    #[test]
    fn writes_orbit_events_and_ignores_an_interrupted_replacement() {
        let dir = scratch("roundtrip");
        let mut state = AppState::new("workspace".into(), AppConfig::default());
        state.backend = BackendKind::Codex;
        let native = [
            AcpEvent::UserMessageChunk("Run the skill".into()),
            AcpEvent::AgentThoughtChunk("Planning".into()),
            AcpEvent::ToolCall(ToolUpdatePayload {
                tool_call_id: "skill".into(),
                title: Some("Skill".into()),
                kind: Some(ToolCallKind::Read),
                status: Some(ToolCallStatus::Completed),
                raw_input: Some("{\"name\":\"example\"}".into()),
                raw_output: Some("Done".into()),
                diff_preview: Some("--- a.rs".into()),
                locations: vec!["C:\\work\\a.rs:12".into()],
                parent_id: Some("agent".into()),
            }),
            AcpEvent::SubagentMessage { parent_id: "agent".into(), text: "Done".into() },
            AcpEvent::AgentMessageChunk("OK".into()),
        ];
        let events: Vec<_> = native
            .iter()
            .map(|event| StoredEvent { ts: 1, update: transcript::encode(event).unwrap() })
            .collect();

        append_at(&dir, &state, "one", &events, true).unwrap();
        append_at(&dir, &state, "one", &events, true).unwrap();
        fs::write(dir.join("sessions.json.tmp"), b"{").unwrap();
        let (lock, store, _) = load_locked(&dir).unwrap();
        let row = &store.sessions[0];
        assert_eq!(row["codexThreadId"], "one");
        assert_eq!(row["events"].as_array().unwrap().len(), events.len());
        let replay = native
            .iter()
            .enumerate()
            .map(|(index, event)| {
                let decoded = transcript::decode(&row["events"][index]["update"]).unwrap();
                assert_eq!(transcript::encode(&decoded), transcript::encode(event));
                decoded
            })
            .collect();
        crate::orbit::history::apply(&mut state, replay);
        assert!(state.tools.iter().any(|call| call.title == "Skill" && call.raw_output == "Done"));
        assert!(!state.turn_active);
        drop(lock);
        append_at(&dir, &state, "two", &events, false).unwrap();
        let (lock, store, _) = load_locked(&dir).unwrap();
        assert_eq!(store.sessions.len(), 2);
        drop(lock);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saves_restores_and_clears_queued_prompts_per_session() {
        let dir = scratch("queued");
        let mut state = AppState::new("workspace".into(), AppConfig::default());
        state.backend = BackendKind::Claude;

        // Saving empty when no row exists does not create a stray session.
        let job = |queued: &[String]| QueueSave {
            backend: state.backend,
            cwd: state.cwd.clone(),
            title: None,
            id: "s1".into(),
            queued: queued.to_vec(),
        };
        save_queued_at(&dir, &job(&[])).unwrap();
        assert!(queued_at(&dir, BackendKind::Claude, "s1").unwrap().is_empty());

        let prompts = vec!["first follow-up".to_owned(), "second follow-up".to_owned()];
        save_queued_at(&dir, &job(&prompts)).unwrap();
        assert_eq!(queued_at(&dir, BackendKind::Claude, "s1").unwrap(), prompts);

        // Appending events keeps the queued prompts intact.
        append_at(&dir, &state, "s1", &[], false).unwrap();
        assert_eq!(queued_at(&dir, BackendKind::Claude, "s1").unwrap(), prompts);

        // Clearing removes the queued field cleanly.
        save_queued_at(&dir, &job(&[])).unwrap();
        assert!(queued_at(&dir, BackendKind::Claude, "s1").unwrap().is_empty());
        let (lock, store, _) = load_locked(&dir).unwrap();
        assert!(store.sessions[0].get("queued").is_none());
        drop(lock);
        fs::remove_dir_all(dir).unwrap();
    }
}
