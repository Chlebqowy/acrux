//! `config_host:push` / `config_host:pull` of Orbit's bridge (`agy-pocket/bridge/config-host.mjs`):
//! a phone keeps its portable settings JSON (`naron-settings.json`) on a branch of its own in a
//! Git repository, through this computer's Git and credentials. The phone strips its bridge
//! tokens and API keys before it sends the document, as the bridge assumes; like the bridge,
//! this only checks that it is JSON of at most 256 KB, and refuses `main`/`master`.

use std::path::Path;

use serde_json::{Value, json};

use crate::orbit::config::AppConfig;
use crate::orbit::config_host::{checkout_in, git};

const FILE: &str = "naron-settings.json";
const MAX_BYTES: usize = 256 * 1024;
const DEFAULT_BRANCH: &str = "naron-config";

pub fn is_config_host(kind: &str) -> bool {
    matches!(kind, "config_host:push" | "config_host:pull")
}

/// The `config_host:result` reply. Blocking (runs `git`), so call it from `spawn_blocking`.
pub fn handle(msg: &Value) -> Value {
    let text = |key: &str| msg.get(key).and_then(Value::as_str);
    let push = text("type") == Some("config_host:push");
    let repo = text("repoUrl").map(str::trim).filter(|s| !s.is_empty()).map_or_else(
        || AppConfig::load().setup_repo_url.trim().to_owned(),
        str::to_owned,
    );
    let branch = text("branch").filter(|b| !b.trim().is_empty()).unwrap_or(DEFAULT_BRANCH);
    let done = if push { upload(&repo, branch, text("content").unwrap_or_default()).map(|m| (m, None)) } else { download(&repo, branch) };
    let mut reply = json!({ "type": "config_host:result", "action": if push { "push" } else { "pull" } });
    match done {
        Ok((message, content)) => {
            reply["ok"] = json!(true);
            reply["message"] = json!(message);
            if let Some(content) = content {
                reply["content"] = json!(content);
            }
        }
        Err(message) => {
            reply["ok"] = json!(false);
            reply["message"] = json!(message);
        }
    }
    reply
}

fn upload(repo: &str, branch: &str, content: &str) -> Result<String, String> {
    if content.trim().is_empty() {
        return Err("No portable settings payload provided.".to_owned());
    }
    if content.len() > MAX_BYTES {
        return Err("Settings payload is too large to upload.".to_owned());
    }
    let parsed: Value = serde_json::from_str(content).map_err(|e| format!("Invalid settings JSON: {e}"))?;
    let dir = checkout_in("naron-config-repo", DEFAULT_BRANCH, repo, branch)?;
    let formatted = format!("{}\n", serde_json::to_string_pretty(&parsed).map_err(|e| e.to_string())?);
    std::fs::write(dir.join(FILE), formatted).map_err(|e| e.to_string())?;
    git(&dir, &["add", "-A"])?;
    if git(&dir, &["status", "--porcelain"])?.is_empty() {
        return Ok("The repository already has this config.".to_owned());
    }
    identify(&dir)?;
    git(&dir, &["commit", "-q", "-m", "Naron config"])?;
    let branch = branch.trim();
    git(&dir, &["push", "-q", "origin", &format!("HEAD:{branch}")])?;
    Ok(format!("Uploaded to branch {branch}."))
}

fn download(repo: &str, branch: &str) -> Result<(String, Option<String>), String> {
    let dir = checkout_in("naron-config-repo", DEFAULT_BRANCH, repo, branch)?;
    let file = dir.join(FILE);
    if !file.is_file() {
        return Err("That branch holds no Naron config yet: upload first.".to_owned());
    }
    let content = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    serde_json::from_str::<Value>(&content).map_err(|e| format!("Invalid {FILE}: {e}"))?;
    Ok(("Downloaded and applied.".to_owned(), Some(content)))
}

/// A commit needs a name and an email: use Naron's only where Git has none.
fn identify(dir: &Path) -> Result<(), String> {
    for (key, fallback) in [("user.name", "Naron"), ("user.email", "naron@local")] {
        if git(dir, &["config", "--get", key]).map_or(true, |value| value.is_empty()) {
            git(dir, &["config", key, fallback])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_main_master_and_bad_payloads() {
        let push = |branch: &str, content: &str| {
            handle(&json!({ "type": "config_host:push", "repoUrl": "/nonexistent/repo", "branch": branch, "content": content }))
        };
        for branch in ["main", "master", "-x", "a b", "a..b", "a@{1}"] {
            let out = push(branch, "{}");
            assert_eq!((out["ok"].as_bool(), out["action"].as_str()), (Some(false), Some("push")));
            assert!(out["message"].as_str().unwrap().contains("branch of its own"), "{branch}");
        }
        assert_eq!(push("naron-config", "  ")["message"], "No portable settings payload provided.");
        assert!(push("naron-config", "{oops")["message"].as_str().unwrap().starts_with("Invalid settings JSON"));
        let big = format!("\"{}\"", "a".repeat(MAX_BYTES));
        assert_eq!(push("naron-config", &big)["message"], "Settings payload is too large to upload.");
        let pull = handle(&json!({ "type": "config_host:pull", "repoUrl": "/x", "branch": "master" }));
        assert_eq!((pull["ok"].as_bool(), pull.get("content")), (Some(false), None));
    }
}
