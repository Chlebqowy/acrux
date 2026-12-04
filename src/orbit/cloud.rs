#![allow(dead_code)]
use crate::orbit::backend::BackendKind;
use crate::orbit::state::{AppState, StreamItem};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudMessage {
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(default)]
    pub timestamp: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudConversation {
    #[serde(default = "default_version")]
    pub version: u32,
    pub id: String,
    pub title: String,
    #[serde(default = "default_backend")]
    pub backend: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub source_host: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub messages: Vec<CloudMessage>,
}

fn default_version() -> u32 {
    1
}

fn default_backend() -> String {
    "agy".to_string()
}

pub fn cloud_root() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".orbit-cloud"))
}

/// The location that lives in `~/.orbit-cloud`.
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
            return Some(match custom.strip_prefix("~/") {
                Some(rest) => dirs::home_dir()?.join(rest),
                None => PathBuf::from(custom),
            });
        }
        if self.id == PRIMARY {
            cloud_root()
        } else {
            dirs::home_dir().map(|h| h.join(".orbit-cloud-locations").join(safe_id(&self.id)))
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
            (out.status.success(), text.trim().to_string())
        }
        Err(e) => (false, format!("git error: {e}")),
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
        BackendKind::Local => "local",
    };

    let mut messages = Vec::new();
    let mut inferred_title: Option<String> = None;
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
                    timestamp: now,
                });
            }
            StreamItem::Assistant {
                thought, markdown, ..
            } => {
                messages.push(CloudMessage {
                    role: "assistant".to_string(),
                    backend: Some(backend_str.to_string()),
                    text: markdown.clone(),
                    thinking: if thought.trim().is_empty() {
                        None
                    } else {
                        Some(thought.clone())
                    },
                    timestamp: now,
                });
            }
            StreamItem::SystemNote { text, .. } => {
                messages.push(CloudMessage {
                    role: "system".to_string(),
                    backend: None,
                    text: text.clone(),
                    thinking: None,
                    timestamp: now,
                });
            }
            _ => {}
        }
    }

    let title = explicit_title
        .filter(|t| !t.trim().is_empty())
        .map(|t| t.trim().to_string())
        .or(inferred_title)
        .unwrap_or_else(|| format!("{} session", state.workspace_short_name()));

    let path = dir.join(format!("{id}.json"));
    let created_at = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<CloudConversation>(&s).ok())
        .map(|c| c.created_at)
        .unwrap_or(now);

    let conv = CloudConversation {
        version: 1,
        id,
        title,
        backend: backend_str.to_string(),
        cwd: state.cwd.clone(),
        source_host: host_name(),
        created_at,
        updated_at: now,
        messages,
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
                && let Ok(conversation) = serde_json::from_str::<CloudConversation>(&raw)
            {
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

/// Makes the checkout a Git repository with `origin` set (cloning into an empty folder).
fn ensure_repo(location: &CloudLocation, logs: &mut Vec<String>) -> Result<PathBuf, String> {
    let root = location.root().ok_or_else(|| "Could not locate home directory".to_string())?;
    fs::create_dir_all(&root).map_err(|e| format!("mkdir failed: {e}"))?;
    let (repo, br) = (location.repo_url.trim(), location.branch());
    if !root.join(".git").exists() {
        let empty = fs::read_dir(&root).map(|mut i| i.next().is_none()).unwrap_or(false);
        let target = root.to_string_lossy().to_string();
        let parent = root.parent().unwrap_or(&root).to_path_buf();
        let cloned = empty
            && !repo.is_empty()
            && (run_git(&parent, &["clone", "--branch", br, repo, &target]).0
                || run_git(&parent, &["clone", repo, &target]).0);
        if !cloned {
            let (ok, out) = run_git(&root, &["init", "-b", br]);
            if !ok {
                return Err(out);
            }
            logs.push(format!("Initialized {target} (branch: {br})"));
        }
    }
    if !repo.is_empty() {
        let (ok, current) = run_git(&root, &["remote", "get-url", "origin"]);
        if !ok {
            run_git(&root, &["remote", "add", "origin", repo]);
        } else if current != repo {
            run_git(&root, &["remote", "set-url", "origin", repo]);
        }
    }
    fs::create_dir_all(root.join("conversations")).map_err(|e| format!("mkdir failed: {e}"))?;
    Ok(root)
}

fn commit(root: &Path, paths: &[&str], message: &str, logs: &mut Vec<String>) {
    let mut add = vec!["add"];
    add.extend(paths);
    run_git(root, &add);
    if !run_git(root, &["diff", "--cached", "--quiet"]).0 {
        let (_, out) = run_git(root, &["commit", "-m", message]);
        logs.push(out);
    }
}

fn finish(ok: bool, mut logs: Vec<String>, done: &str) -> (bool, String) {
    logs.retain(|l| !l.is_empty());
    if logs.is_empty() {
        logs.push(done.to_string());
    }
    (ok, logs.join("\n"))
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
    commit(&root, &["conversations"], &format!("orbit cloud sync ({})", host_name()), &mut logs);
    let br = location.branch();
    // A new, empty remote has no branch to pull yet.
    if run_git(&root, &["ls-remote", "--exit-code", "--heads", "origin", br]).0 {
        logs.push(run_git(&root, &["pull", "--rebase", "--autostash", "origin", br]).1);
    }
    let (ok, out) = run_git(&root, &["push", "-u", "origin", &format!("HEAD:{br}")]);
    logs.push(out);
    finish(ok, logs, if ok { "Cloud conversations synced." } else { "Cloud sync failed." })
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
            "# Orbit Cloud Conversations ({})\n\nSynced Orbit conversation snapshots are stored in `conversations/`.\n",
            location.name
        );
        if let Err(e) = fs::write(&readme, text) {
            return (false, format!("write failed: {e}"));
        }
    }
    let keep = root.join("conversations/.gitkeep");
    if !keep.exists() {
        let _ = fs::write(keep, "");
    }
    commit(&root, &["README.md", "conversations"], &format!("Initialize Orbit cloud conversations ({})", location.name), &mut logs);
    let mut ok = true;
    if !location.repo_url.trim().is_empty() {
        let (pushed, out) = run_git(&root, &["push", "-u", "origin", &format!("HEAD:{}", location.branch())]);
        ok = pushed;
        logs.push(out);
    }
    finish(ok, logs, "Cloud repository ready.")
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
        assert_eq!(list_conversations(&[a, b]).len(), 2);
        let _ = fs::remove_dir_all(dir);
    }
}
