#![allow(dead_code)]
use crate::orbit::backend::BackendKind;
use crate::orbit::state::{AppState, StreamItem};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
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

pub fn cloud_conversations_dir() -> Option<PathBuf> {
    cloud_root().map(|r| r.join("conversations"))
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

fn run_git(dir: &PathBuf, args: &[&str]) -> (bool, String) {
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

pub fn save_current_conversation(state: &AppState, explicit_title: Option<&str>) -> Result<CloudConversation, String> {
    let dir = cloud_conversations_dir().ok_or_else(|| "Could not locate home directory".to_string())?;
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

pub fn list_conversations() -> Vec<CloudConversation> {
    let Some(dir) = cloud_conversations_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&p)
            && let Ok(conv) = serde_json::from_str::<CloudConversation>(&raw) {
                out.push(conv);
            }
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
    out
}

pub fn load_conversation(id_or_prefix: &str) -> Option<CloudConversation> {
    let list = list_conversations();
    let q = id_or_prefix.trim();
    if q.is_empty() {
        return list.into_iter().next();
    }
    list.iter()
        .find(|c| c.id.eq_ignore_ascii_case(q))
        .or_else(|| {
            list.iter()
                .find(|c| c.id.to_ascii_lowercase().starts_with(&q.to_ascii_lowercase()))
        })
        .cloned()
}

pub fn sync_cloud_repo(repo_url: &str, branch: &str) -> (bool, String) {
    let Some(root) = cloud_root() else {
        return (false, "Could not locate home directory".to_string());
    };
    let repo = repo_url.trim();
    if repo.is_empty() {
        return (
            false,
            "Configure a private Git repo first: /cloud repo <https://...git> [branch]".to_string(),
        );
    }
    let br = if branch.trim().is_empty() {
        "main"
    } else {
        branch.trim()
    };
    let _ = fs::create_dir_all(&root);
    let mut logs = Vec::new();

    if !root.join(".git").exists() {
        let is_empty = fs::read_dir(&root).map(|mut i| i.next().is_none()).unwrap_or(false);
        if is_empty {
            if let Some(home) = dirs::home_dir() {
                let (ok, out) = run_git(&home, &["clone", "--branch", br, repo, &root.to_string_lossy()]);
                if !out.is_empty() {
                    logs.push(out);
                }
                if !ok {
                    let (ok2, out2) = run_git(&home, &["clone", repo, &root.to_string_lossy()]);
                    if !out2.is_empty() {
                        logs.push(out2);
                    }
                    if !ok2 {
                        let _ = run_git(&root, &["init", "-b", br]);
                        let _ = run_git(&root, &["remote", "add", "origin", repo]);
                    }
                }
            }
        } else {
            let _ = run_git(&root, &["init", "-b", br]);
            let _ = run_git(&root, &["remote", "add", "origin", repo]);
        }
    } else {
        let (ok, cur) = run_git(&root, &["remote", "get-url", "origin"]);
        if !ok {
            let _ = run_git(&root, &["remote", "add", "origin", repo]);
        } else if cur != repo {
            let _ = run_git(&root, &["remote", "set-url", "origin", repo]);
        }
    }

    let _ = fs::create_dir_all(root.join("conversations"));
    let _ = run_git(&root, &["add", "conversations"]);
    let (clean, _) = run_git(&root, &["diff", "--cached", "--quiet"]);
    if !clean {
        let msg = format!("orbit cloud sync ({})", host_name());
        let (_, out) = run_git(&root, &["commit", "-m", &msg]);
        if !out.is_empty() {
            logs.push(out);
        }
    }

    let (_, pull_out) = run_git(&root, &["pull", "--rebase", "--autostash", "origin", br]);
    if !pull_out.is_empty() {
        logs.push(pull_out);
    }

    let refspec = format!("HEAD:{br}");
    let (push_ok, push_out) = run_git(&root, &["push", "-u", "origin", &refspec]);
    if !push_out.is_empty() {
        logs.push(push_out);
    }

    let summary = if logs.is_empty() {
        if push_ok {
            "Cloud conversations synced.".to_string()
        } else {
            "Cloud sync failed.".to_string()
        }
    } else {
        logs.join("\n")
    };
    (push_ok, summary)
}
