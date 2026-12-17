#![allow(dead_code)]
use crate::orbit::acp::ToolCallKind;
use crate::orbit::backend::BackendKind;
use crate::orbit::state::{AppState, StreamItem, ToolCallRecord};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// One tool/skill/sub-agent call used inside a saved assistant message (1:1 with Orbit mobile
/// `orbit-proto/src/sync.rs:CloudToolCall` and `bridge/server.mjs:sanitizeCloudToolCalls`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CloudToolCall {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default = "default_tool_status")]
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_text: Option<String>,
}

fn default_tool_status() -> String {
    "completed".to_string()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CloudMessage {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<CloudToolCall>,
    pub timestamp: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CloudConversation {
    #[serde(default = "default_version")]
    pub version: u32,
    pub id: String,
    pub title: String,
    #[serde(default = "default_backend")]
    pub backend: String,
    pub cwd: String,
    pub source_host: String,
    pub location_id: String,
    pub location_name: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub messages: Vec<CloudMessage>,
    /// Messages still waiting to be sent (absent in older files).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<String>,
}

impl Default for CloudConversation {
    fn default() -> Self {
        Self {
            version: default_version(),
            id: String::new(),
            title: String::new(),
            backend: default_backend(),
            cwd: String::new(),
            source_host: String::new(),
            location_id: String::new(),
            location_name: String::new(),
            created_at: 0,
            updated_at: 0,
            messages: Vec::new(),
            queued: Vec::new(),
        }
    }
}

fn default_version() -> u32 {
    1
}

fn default_backend() -> String {
    "agy".to_string()
}

pub fn cloud_root() -> Option<PathBuf> {
    crate::storage::cloud_dir(".orbit-cloud", "cloud")
}

/// The default cloud location.
pub const PRIMARY: &str = "primary";

/// One cloud store: a private Git repository and its local checkout (Orbit mobile's
/// `CloudLocation`; folders as the bridge lays them out, so both share them).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CloudLocation {
    pub id: String,
    pub name: String,
    pub repo_url: String,
    pub branch: String,
    /// Checkout folder override (empty: the default one).
    pub local_path: String,
    pub enabled: bool,
    /// Background sync; `None` follows the global auto-sync switch.
    pub auto_sync: Option<bool>,
}

impl Default for CloudLocation {
    fn default() -> Self {
        Self {
            id: PRIMARY.into(),
            name: "Primary".into(),
            repo_url: String::new(),
            branch: "main".into(),
            local_path: String::new(),
            enabled: true,
            auto_sync: None,
        }
    }
}

impl CloudLocation {
    /// The checkout folder.
    pub fn root(&self) -> Option<PathBuf> {
        let custom = self.local_path.trim();
        if !custom.is_empty() {
            let path = match custom.strip_prefix("~/") {
                Some(rest) => crate::storage::home()?.join(rest),
                None => PathBuf::from(custom),
            };
            if let Some(home) = crate::storage::home() {
                if let Ok(relative) = path.strip_prefix(home.join(".orbit-cloud")) {
                    return cloud_root().map(|root| root.join(relative));
                }
                if let Ok(relative) = path.strip_prefix(home.join(".orbit-cloud-locations")) {
                    return crate::storage::cloud_dir(".orbit-cloud-locations", "cloud-locations")
                        .map(|root| root.join(relative));
                }
            }
            return Some(path);
        }
        if self.id == PRIMARY {
            cloud_root()
        } else {
            crate::storage::cloud_dir(".orbit-cloud-locations", "cloud-locations")
                .map(|dir| dir.join(safe_id(&self.id)))
        }
    }

    pub fn auto(&self, global: bool) -> bool {
        self.enabled && !self.repo_url.trim().is_empty() && self.auto_sync.unwrap_or(global)
    }

    fn branch(&self) -> &str {
        match self.branch.trim() {
            "" => "main",
            b => b,
        }
    }
}

/// A saved conversation and the location it was found in.
#[derive(Debug, Clone)]
pub struct Stored {
    pub conversation: CloudConversation,
    pub location_id: String,
    pub location_name: String,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn safe_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(96)
        .collect();
    if cleaned.is_empty() {
        format!("conv-{}", now_ms())
    } else {
        cleaned
    }
}

fn host_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "pc".to_string())
}

fn run_git(dir: &Path, args: &[&str]) -> (bool, String) {
    let (code, text) = git_status(dir, args);
    (code == Some(0), text)
}

fn git_status(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let mut cmd = Command::new("git");
    cmd.args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.output() {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).to_string();
            let err = String::from_utf8_lossy(&out.stderr);
            if !err.trim().is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&err);
            }
            (out.status.code(), text.trim().to_string())
        }
        Err(e) => (None, format!("git error: {e}")),
    }
}

fn cloud_tool_from_record(rec: &ToolCallRecord) -> CloudToolCall {
    CloudToolCall {
        id: rec.id.clone(),
        title: if rec.title.is_empty() { "Tool call".to_string() } else { rec.title.clone() },
        kind: (rec.kind != ToolCallKind::Other).then(|| rec.kind.as_str().to_string()),
        status: rec.status.as_str().to_string(),
        input: (!rec.raw_input.is_empty()).then(|| rec.raw_input.clone()),
        output: (!rec.raw_output.is_empty()).then(|| rec.raw_output.clone()),
        parent_id: rec.parent_id.clone().filter(|s| !s.is_empty()),
        agent_text: rec.agent_text.clone().filter(|s| !s.is_empty()),
    }
}

pub fn save_current_conversation(
    state: &AppState,
    explicit_title: Option<&str>,
    location: &CloudLocation,
) -> Result<CloudConversation, String> {
    let dir = location.root().ok_or_else(|| "Could not locate home directory".to_string())?.join("conversations");
    fs::create_dir_all(&dir).map_err(|e| format!("mkdir failed: {e}"))?;

    let now = now_ms();
    let raw_id = state
        .session_id
        .as_deref()
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("pc-{}", now));
    let id = safe_id(&raw_id);
    let backend_str = match state.backend {
        BackendKind::Agy => "agy",
        BackendKind::Claude => "claude",
        BackendKind::Codex => "codex",
        BackendKind::Kimi => "kimi",
        BackendKind::Local => "local",
    };

    let mut messages: Vec<CloudMessage> = Vec::new();
    let mut inferred_title: Option<String> = None;
    fn ensure_assistant<'a>(messages: &'a mut Vec<CloudMessage>, backend: &str, now: u64) -> &'a mut CloudMessage {
        let reuse = messages.last().is_some_and(|m| m.role == "assistant");
        if !reuse {
            messages.push(CloudMessage {
                role: "assistant".to_string(),
                backend: Some(backend.to_string()),
                text: String::new(),
                thinking: None,
                tool_calls: Vec::new(),
                timestamp: now,
            });
        }
        messages.last_mut().expect("just ensured")
    }

    for item in &state.items {
        match item {
            StreamItem::User { text, .. } => {
                if inferred_title.is_none() && !text.trim().is_empty() {
                    inferred_title = Some(text.trim().chars().take(64).collect());
                }
                messages.push(CloudMessage {
                    role: "user".to_string(),
                    backend: None,
                    text: text.clone(),
                    thinking: None,
                    tool_calls: Vec::new(),
                    timestamp: now,
                });
            }
            StreamItem::Assistant {
                thought, markdown, ..
            } => {
                let msg = ensure_assistant(&mut messages, backend_str, now);
                if !markdown.is_empty() {
                    if !msg.text.is_empty() {
                        msg.text.push_str("\n\n");
                    }
                    msg.text.push_str(markdown);
                }
                if !thought.trim().is_empty() {
                    match msg.thinking.as_mut() {
                        Some(prev) => {
                            if !prev.is_empty() {
                                prev.push('\n');
                            }
                            prev.push_str(thought);
                        }
                        None => msg.thinking = Some(thought.to_string()),
                    }
                }
            }
            StreamItem::ToolInline { tool_call_id } => {
                if let Some(rec) = state.tools.iter().find(|t| t.id == *tool_call_id) {
                    let msg = ensure_assistant(&mut messages, backend_str, now);
                    if !msg.tool_calls.iter().any(|t| t.id == rec.id) {
                        msg.tool_calls.push(cloud_tool_from_record(rec));
                    }
                }
            }
            StreamItem::SystemNote { text, .. } => {
                messages.push(CloudMessage {
                    role: "system".to_string(),
                    backend: None,
                    text: text.clone(),
                    thinking: None,
                    tool_calls: Vec::new(),
                    timestamp: now,
                });
            }
        }
    }
    messages.retain(|m| {
        m.role != "assistant"
            || !m.text.is_empty()
            || m.thinking.as_deref().is_some_and(|t| !t.is_empty())
            || !m.tool_calls.is_empty()
    });
    if messages.len() > 500 {
        messages.drain(..messages.len() - 500);
    }

    let raw_title = explicit_title
        .filter(|t| !t.trim().is_empty())
        .map(|t| t.trim().to_string())
        .or(inferred_title)
        .unwrap_or_else(|| {
            let ws = state.workspace_short_name();
            if ws.is_empty() {
                "Untitled conversation".to_string()
            } else {
                format!("{ws} session")
            }
        });
    let title: String = raw_title.chars().take(120).collect();

    let location_id = if location.id.trim().is_empty() {
        PRIMARY.to_string()
    } else {
        safe_id(location.id.trim())
    };
    let location_name = match location.name.trim() {
        "" if location_id == PRIMARY => "Primary".to_string(),
        "" => location_id.clone(),
        name => name.to_string(),
    };

    let path = dir.join(format!("{id}.json"));
    let created_at = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<CloudConversation>(&s).ok())
        .map(|c| c.created_at)
        .filter(|&ts| ts > 0)
        .unwrap_or(now);

    let conv = CloudConversation {
        version: 1,
        id,
        title,
        backend: backend_str.to_string(),
        cwd: state.cwd.clone(),
        source_host: host_name(),
        location_id,
        location_name,
        created_at,
        updated_at: now,
        messages,
        queued: state.queued_prompts.iter().map(|q| q.text.clone()).collect(),
    };

    let json = serde_json::to_string_pretty(&conv).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("write failed: {e}"))?;
    Ok(conv)
}

/// Every conversation of these locations, newest first.
pub fn list_conversations(locations: &[CloudLocation]) -> Vec<Stored> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for location in locations {
        let Some(root) = location.root() else { continue };
        if seen.contains(&root) {
            continue;
        }
        let entries = fs::read_dir(root.join("conversations"));
        seen.push(root);
        for entry in entries.into_iter().flatten().flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&p)
                && let Ok(mut conversation) = serde_json::from_str::<CloudConversation>(&raw)
            {
                if conversation.location_id.is_empty() {
                    conversation.location_id = location.id.clone();
                }
                if conversation.location_name.is_empty() {
                    conversation.location_name = location.name.clone();
                }
                out.push(Stored {
                    conversation,
                    location_id: location.id.clone(),
                    location_name: location.name.clone(),
                });
            }
        }
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.conversation.updated_at));
    out
}

/// By id or id prefix (empty: the newest).
pub fn load_conversation(id_or_prefix: &str, locations: &[CloudLocation]) -> Option<CloudConversation> {
    let list: Vec<CloudConversation> = list_conversations(locations).into_iter().map(|s| s.conversation).collect();
    let q = id_or_prefix.trim().to_ascii_lowercase();
    if q.is_empty() {
        return list.into_iter().next();
    }
    list.iter()
        .find(|c| c.id.eq_ignore_ascii_case(&q))
        .or_else(|| list.iter().find(|c| c.id.to_ascii_lowercase().starts_with(&q)))
        .cloned()
}

/// Never retarget an existing checkout. A push includes the entire ancestry of HEAD.
fn ensure_repo(location: &CloudLocation, logs: &mut Vec<String>) -> Result<PathBuf, String> {
    let root = location.root().ok_or_else(|| "Could not locate home directory".to_string())?;
    fs::create_dir_all(&root).map_err(|e| format!("mkdir failed: {e}"))?;
    let (repo, br) = (location.repo_url.trim(), location.branch());
    if !run_git(&root, &["check-ref-format", "--branch", br]).0 || repo.starts_with('-') {
        return Err("Invalid cloud repository or branch".into());
    }
    if !root.join(".git").try_exists().map_err(|e| e.to_string())? {
        let target = root.to_str().ok_or("Unsupported checkout path")?;
        let (ok, heads) = if repo.is_empty() {
            (true, String::new())
        } else {
            run_git(&root, &["ls-remote", "--heads", repo])
        };
        if !ok {
            return Err(heads);
        }
        if heads.is_empty() {
            let (ok, out) = run_git(&root, &["init", "-b", br]);
            if !ok { return Err(out); }
            if !repo.is_empty() {
                let (ok, out) = run_git(&root, &["remote", "add", "origin", repo]);
                if !ok { return Err(out); }
            }
            logs.push(format!("Initialized {target} (branch: {br})"));
        } else {
            let parent = root.parent().ok_or("Missing checkout parent")?;
            let (ok, out) = run_git(parent, &["clone", "--branch", br, "--", repo, target]);
            if !ok { return Err(out); }
        }
    }
    if !repo.is_empty() {
        for args in [
            &["remote", "get-url", "--all", "origin"][..],
            &["remote", "get-url", "--push", "--all", "origin"][..],
        ] {
            let (ok, url) = run_git(&root, args);
            if !ok || url != repo {
                return Err("Cloud checkout belongs to another repository. Choose a separate folder.".into());
            }
        }
        let (ok, branch) = run_git(&root, &["symbolic-ref", "--quiet", "HEAD"]);
        if !ok || branch != format!("refs/heads/{br}") {
            return Err(format!("Cloud checkout must be on branch {br}"));
        }
    }
    fs::create_dir_all(root.join("conversations")).map_err(|e| format!("mkdir failed: {e}"))?;
    Ok(root)
}

fn commit(root: &Path, paths: &[&str], message: &str, logs: &mut Vec<String>) -> bool {
    let mut add = vec!["add"];
    add.extend(paths);
    let (ok, out) = run_git(root, &add);
    if !ok {
        logs.push(out);
        return false;
    }
    let mut diff = vec!["diff", "--cached", "--quiet", "--"];
    diff.extend(paths);
    match git_status(root, &diff) {
        (Some(0), _) => true,
        (Some(1), _) => {
            let mut args = vec!["commit", "--only", "-m", message, "--"];
            args.extend(paths);
            let (ok, out) = run_git(root, &args);
            logs.push(out);
            ok
        }
        (_, err) => {
            logs.push(err);
            false
        }
    }
}

fn finish(ok: bool, mut logs: Vec<String>, done: &str) -> (bool, String) {
    logs.retain(|l| !l.is_empty());
    if !ok || logs.is_empty() {
        logs.push(done.to_string());
    }
    (ok, logs.join("\n"))
}

fn push(root: &Path, branch: &str, mut logs: Vec<String>, success: &str) -> (bool, String) {
    let (ok, out) = run_git(root, &["push", "-u", "origin", &format!("HEAD:{branch}")]);
    logs.push(out);
    finish(ok, logs, if ok { success } else { "Cloud push failed." })
}

/// Commit, pull (rebase) and push one location.
pub fn sync_location(location: &CloudLocation) -> (bool, String) {
    if location.repo_url.trim().is_empty() {
        return (false, format!("Set a Git repository URL for \"{}\" in Settings > Sync first.", location.name));
    }
    let mut logs = Vec::new();
    let root = match ensure_repo(location, &mut logs) {
        Ok(root) => root,
        Err(e) => return (false, e),
    };
    if !commit(&root, &["conversations"], &format!("orbit cloud sync ({})", host_name()), &mut logs) {
        return finish(false, logs, "Cloud commit failed.");
    }
    let br = location.branch();
    // A new, empty remote has no branch to pull yet.
    match git_status(&root, &["ls-remote", "--exit-code", "--heads", "origin", br]) {
        (Some(0), _) => {
            let (ok, out) = run_git(&root, &["pull", "--rebase", "--autostash", "origin", br]);
            logs.push(out);
            if !ok {
                return finish(false, logs, "Cloud pull failed.");
            }
        }
        (Some(2), _) => {}
        (_, err) => {
            logs.push(err);
            return finish(false, logs, "Cloud branch lookup failed.");
        }
    }
    push(&root, br, logs, "Cloud conversations synced.")
}

/// Mobile's "Initialize repo": the folder, a README, a first commit and a push.
pub fn init_location(location: &CloudLocation) -> (bool, String) {
    let mut logs = Vec::new();
    let root = match ensure_repo(location, &mut logs) {
        Ok(root) => root,
        Err(e) => return (false, e),
    };
    let readme = root.join("README.md");
    if !readme.exists() {
        let text = format!(
            "# Naron Cloud Conversations ({})\n\nSynced Naron conversation snapshots are stored in `conversations/`.\n",
            location.name
        );
        if let Err(e) = fs::write(&readme, text) {
            return (false, format!("write failed: {e}"));
        }
    }
    let keep = root.join("conversations/.gitkeep");
    if !keep.exists() && let Err(e) = fs::write(keep, "") {
        return (false, format!("write failed: {e}"));
    }
    if !commit(&root, &["README.md", "conversations"], &format!("Initialize Naron cloud conversations ({})", location.name), &mut logs) {
        return finish(false, logs, "Cloud commit failed.");
    }
    if location.repo_url.trim().is_empty() {
        finish(true, logs, "Cloud repository ready.")
    } else {
        push(&root, location.branch(), logs, "Cloud repository ready.")
    }
}

pub fn status_location(location: &CloudLocation) -> (bool, String) {
    let Some(root) = location.root() else { return (false, "Could not locate home directory".to_string()) };
    let count = list_conversations(std::slice::from_ref(location)).len();
    let mut text = format!(
        "[{}] {}\nFolder: {}\nSaved conversations: {count}",
        location.name,
        if location.repo_url.is_empty() { "(no repository)" } else { &location.repo_url },
        root.display()
    );
    if root.join(".git").exists() {
        text.push('\n');
        text.push_str(&run_git(&root, &["status", "-sb"]).1);
    }
    (true, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_commit_leaves_unrelated_files_staged() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(run_git(root, &["init"]).0);
        fs::write(root.join("private.txt"), "local").unwrap();
        assert!(run_git(root, &["add", "private.txt"]).0);
        fs::create_dir(root.join("conversations")).unwrap();
        fs::write(root.join("conversations/test.json"), "{}").unwrap();
        let mut logs = Vec::new();
        assert!(commit(root, &["conversations"], "sync", &mut logs), "{logs:?}");
        assert_eq!(run_git(root, &["diff", "--cached", "--name-only"]).1, "private.txt");
        assert!(!run_git(root, &["show", "HEAD:private.txt"]).0);
    }

    #[test]
    fn failed_push_keeps_error_after_earlier_success() {
        let dir = tempfile::tempdir().unwrap();
        assert!(run_git(dir.path(), &["init"]).0);
        let (ok, log) = push(dir.path(), "main", vec!["Initialized".into()], "Ready");
        assert!(!ok && log.starts_with("Initialized") && log.ends_with("Cloud push failed."), "{log}");
    }

    #[test]
    fn cloud_init_reports_failed_staging() {
        let dir = tempfile::tempdir().unwrap();
        let loc = CloudLocation {
            local_path: dir.path().to_string_lossy().into(),
            ..CloudLocation::default()
        };
        assert!(run_git(dir.path(), &["init"]).0);
        fs::write(dir.path().join(".git/index.lock"), "").unwrap();
        let (ok, log) = init_location(&loc);
        assert!(!ok && log.contains("index.lock"), "{log}");
    }

    /// Two checkouts of one bare repository: what one saves, the other gets.
    #[test]
    fn locations_sync_through_a_repository() {
        let dir = std::env::temp_dir().join(format!("acrux-cloud-{}-{}", std::process::id(), now_ms()));
        let bare = dir.join("bare.git");
        fs::create_dir_all(&bare).unwrap();
        assert!(run_git(&bare, &["init", "--bare", "-b", "main"]).0);
        let at = |name: &str| CloudLocation {
            id: name.into(),
            name: name.into(),
            repo_url: bare.to_string_lossy().into(),
            local_path: dir.join(name).to_string_lossy().into(),
            ..CloudLocation::default()
        };
        let (a, b) = (at("a"), at("b"));
        let (ok, log) = init_location(&a);
        assert!(ok, "{log}");
        fs::write(dir.join("a/conversations/one.json"), r#"{"id":"one","title":"Hi"}"#).unwrap();
        let (ok, log) = sync_location(&a);
        assert!(ok, "{log}");
        let (ok, log) = sync_location(&b);
        assert!(ok, "{log}");
        assert_eq!(load_conversation("on", std::slice::from_ref(&b)).unwrap().title, "Hi");
        let mut changed = at("a");
        changed.repo_url = dir.join("other.git").to_string_lossy().into();
        assert!(!sync_location(&changed).0);
        let root = dir.join("a");
        assert_eq!(run_git(&root, &["remote", "get-url", "origin"]).1, a.repo_url);
        changed.repo_url.clone_from(&a.repo_url);
        changed.branch = "other".into();
        assert!(!init_location(&changed).0);
        assert!(run_git(&root, &["checkout", "--detach"]).0);
        assert!(!sync_location(&a).0);
        assert_eq!(list_conversations(&[a, b]).len(), 2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cloud_conversation_matches_mobile_schema_and_persists_used_tools() {
        use crate::orbit::acp::protocol::ToolUpdatePayload;
        use crate::orbit::acp::{AcpEvent, ToolCallKind, ToolCallStatus};
        use crate::orbit::config::AppConfig;

        let dir = std::env::temp_dir().join(format!("acrux-cloud-schema-{}-{}", std::process::id(), now_ms()));
        let loc = CloudLocation {
            id: PRIMARY.into(),
            name: "Primary".into(),
            local_path: dir.to_string_lossy().into(),
            ..CloudLocation::default()
        };

        let mut state = AppState::new("/work/acrux".into(), AppConfig::default());
        state.backend = BackendKind::Claude;
        state.session_id = Some("sess-1".into());
        state.handle_acp_event(AcpEvent::UserMessageChunk("Check main.rs".into()));
        state.handle_acp_event(AcpEvent::AgentThoughtChunk("Inspecting".into()));
        state.handle_acp_event(AcpEvent::ToolCall(ToolUpdatePayload {
            tool_call_id: "t1".into(),
            title: Some("Read".into()),
            kind: Some(ToolCallKind::Read),
            status: Some(ToolCallStatus::Completed),
            raw_input: Some(r#"{"file_path":"src/main.rs"}"#.into()),
            raw_output: Some("fn main() {}".into()),
            diff_preview: None,
            locations: vec!["src/main.rs".into()],
            parent_id: None,
        }));
        state.handle_acp_event(AcpEvent::ToolCall(ToolUpdatePayload {
            tool_call_id: "ag1".into(),
            title: Some("Agent".into()),
            kind: Some(ToolCallKind::Agent),
            status: Some(ToolCallStatus::Completed),
            raw_input: Some(r#"{"description":"Explore"}"#.into()),
            raw_output: None,
            diff_preview: None,
            locations: Vec::new(),
            parent_id: None,
        }));
        state.handle_acp_event(AcpEvent::SubagentMessage {
            parent_id: "ag1".into(),
            text: "Found entry point".into(),
        });
        state.handle_acp_event(AcpEvent::AgentMessageChunk("Done.".into()));

        state.queued_prompts.push(crate::orbit::state::QueuedPrompt { id: "q1".into(), text: "then test it".into(), steered: false });
        let saved = save_current_conversation(&state, None, &loc).unwrap();
        let raw = fs::read_to_string(dir.join("conversations/sess-1.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();

        assert_eq!(v["version"], 1);
        assert_eq!(v["queued"], serde_json::json!(["then test it"]));
        assert_eq!(v["locationId"], "primary");
        assert_eq!(v["locationName"], "Primary");
        assert_eq!(v["messages"].as_array().unwrap().len(), 2);
        assert!(v["messages"][0].get("toolCalls").is_none(), "user message omits empty toolCalls");
        let calls = v["messages"][1]["toolCalls"].as_array().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0]["id"], "t1");
        assert_eq!(calls[0]["kind"], "read");
        assert_eq!(calls[0]["status"], "completed");
        assert_eq!(calls[1]["agentText"], "Found entry point");

        let mut restored = AppState::new("/work/acrux".into(), AppConfig::default());
        crate::orbit::engine::show_cloud_conversation(&mut restored, &saved);
        assert_eq!(restored.tools.len(), 2);
        assert_eq!(restored.tools[0].locations, vec!["src/main.rs"]);
        assert_eq!(restored.tools[1].agent_text.as_deref(), Some("Found entry point"));
        assert!(restored.items.iter().any(|i| matches!(i, StreamItem::ToolInline { tool_call_id } if tool_call_id == "t1")));
        assert!(restored.items.iter().any(|i| matches!(i, StreamItem::Assistant { markdown, thought, streaming: false, .. } if markdown.as_str() == "Done." && thought.as_str() == "Inspecting")));

        let _ = fs::remove_dir_all(dir);
    }
}
