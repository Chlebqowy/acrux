//! Hosted `cloud:*` and `sync:*` Orbit bridge handlers, ported 1:1 from
//! `agy-pocket/bridge/server.mjs` and backed by Acrux's [`crate::orbit::cloud`] and
//! [`crate::orbit::sync`].

use crate::orbit::cloud::{
    self, CloudConversation, CloudLocation, CloudMessage, CloudToolCall, PRIMARY,
};
use crate::orbit::config::AppConfig;
use crate::orbit::sync::{self, BranchDirection, SetupAgent, SetupJob};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Result of handling a `cloud:*` or `sync:*` message.
pub struct SyncReply {
    pub reply: Value,
    /// Optional broadcast payload (used by `sync:all` -> `sync:auto_report`).
    pub broadcast: Option<Value>,
}

/// Returns true if `msg_type` belongs to this module.
pub fn is_sync_or_cloud(msg_type: &str) -> bool {
    matches!(
        msg_type,
        "cloud:init"
            | "cloud:status"
            | "cloud:sync"
            | "cloud:list"
            | "cloud:save"
            | "cloud:load"
            | "sync:status"
            | "sync:pull"
            | "sync:push"
            | "sync:merge_branch"
            | "sync:configure"
            | "sync:all"
    )
}

/// Runs a `cloud:*` or `sync:*` handler synchronously (intended for `spawn_blocking`).
pub fn handle_blocking(msg: &Value, workspace: &Path) -> Result<SyncReply, String> {
    let mut cfg = AppConfig::load();
    handle_with_config(msg, workspace, &mut cfg, true)
}

fn handle_with_config(
    msg: &Value,
    workspace: &Path,
    cfg: &mut AppConfig,
    persist_config: bool,
) -> Result<SyncReply, String> {
    let kind = msg.get("type").and_then(Value::as_str).unwrap_or_default();
    match kind {
        "cloud:list" => {
            let filter = msg.get("locationId").and_then(Value::as_str).unwrap_or_default();
            Ok(SyncReply {
                reply: json!({
                    "type": "cloud:list",
                    "ok": true,
                    "conversations": list_cloud_summaries(cfg, filter),
                }),
                broadcast: None,
            })
        }
        "cloud:init" => {
            let loc = resolve_location(msg, cfg);
            let (ok, log) = cloud::init_location(&loc);
            let root = loc.root().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let extra = std::slice::from_ref(&loc);
            Ok(SyncReply {
                reply: json!({
                    "type": "cloud:inited",
                    "ok": ok,
                    "location": {
                        "id": loc.id,
                        "name": loc.name,
                        "rootDir": root,
                        "branch": effective_branch(&loc.branch),
                        "repoUrl": loc.repo_url,
                    },
                    "log": log,
                    "conversations": list_cloud_summaries_with(cfg, extra, ""),
                }),
                broadcast: None,
            })
        }
        "cloud:status" | "cloud:sync" => {
            let action = kind.split_once(':').map_or("sync", |(_, a)| a);
            let loc = resolve_location(msg, cfg);
            let (ok, log) = if action == "status" {
                cloud::status_location(&loc)
            } else {
                cloud::sync_location(&loc)
            };
            let extra = std::slice::from_ref(&loc);
            Ok(SyncReply {
                reply: json!({
                    "type": "cloud:result",
                    "action": action,
                    "ok": ok,
                    "log": log,
                    "conversations": list_cloud_summaries_with(cfg, extra, ""),
                }),
                broadcast: None,
            })
        }
        "cloud:save" => {
            let loc = resolve_location(msg, cfg);
            let (ok, conv, log) = save_cloud_conversation(msg, workspace, &loc)?;
            let extra = std::slice::from_ref(&loc);
            Ok(SyncReply {
                reply: json!({
                    "type": "cloud:saved",
                    "ok": ok,
                    "conversation": conv,
                    "conversations": list_cloud_summaries_with(cfg, extra, ""),
                    "log": log,
                }),
                broadcast: None,
            })
        }
        "cloud:load" => {
            let id = msg.get("id").and_then(Value::as_str).unwrap_or_default();
            let conv = load_cloud_conversation(msg, cfg)
                .ok_or_else(|| format!("Cloud conversation '{id}' not found"))?;
            Ok(SyncReply {
                reply: json!({
                    "type": "cloud:loaded",
                    "ok": true,
                    "conversation": conv,
                }),
                broadcast: None,
            })
        }
        "sync:status" | "sync:pull" | "sync:push" => {
            let action = kind.split_once(':').map_or("status", |(_, a)| a);
            let effective = apply_setup_overrides(cfg, msg);
            let job = match action {
                "pull" => SetupJob::Pull,
                "push" => SetupJob::Push,
                _ => SetupJob::Status,
            };
            let rep = sync::config_sync(&effective, job);
            Ok(SyncReply {
                reply: json!({
                    "type": "sync:result",
                    "action": action,
                    "ok": rep.ok,
                    "summary": rep.summary,
                    "log": rep.details,
                    "details": rep.details,
                }),
                broadcast: None,
            })
        }
        "sync:merge_branch" => {
            let mut effective = apply_setup_overrides(cfg, msg);
            let other_branch = msg
                .get("otherBranch")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned();
            if let Some(base_br) = msg
                .get("baseBranch")
                .or_else(|| msg.get("branch"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                match effective.setup_base_agent {
                    SetupAgent::Claude => effective.claude_branch = base_br.to_owned(),
                    SetupAgent::Gemini => effective.gemini_branch = base_br.to_owned(),
                    SetupAgent::Codex => effective.codex_branch = base_br.to_owned(),
                }
            }
            effective.setup_merge_branch = other_branch.clone();
            let dir_str = msg
                .get("direction")
                .and_then(Value::as_str)
                .unwrap_or("bidirectional");
            let direction = match dir_str {
                "into_base" | "intoBase" | "pull" => BranchDirection::IntoBase,
                "to_other" | "toOther" | "push" => BranchDirection::ToOther,
                _ => BranchDirection::Both,
            };
            let rep = sync::config_sync(&effective, SetupJob::Merge(direction));
            Ok(SyncReply {
                reply: json!({
                    "type": "sync:branch_result",
                    "direction": dir_str,
                    "otherBranch": other_branch,
                    "ok": rep.ok,
                    "summary": rep.summary,
                    "log": rep.details,
                    "details": rep.details,
                }),
                broadcast: None,
            })
        }
        "sync:configure" => {
            apply_configure_patch(cfg, msg);
            if persist_config {
                cfg.save();
            }
            let defaults = effective_sync_defaults(cfg);
            Ok(SyncReply {
                reply: json!({
                    "type": "sync:configured",
                    "ok": true,
                    "syncDefaults": defaults,
                    "config": defaults,
                }),
                broadcast: None,
            })
        }
        "sync:all" => {
            let rep = sync::sync_all(cfg);
            let convs = list_cloud_summaries(cfg, "");
            let broadcast = json!({
                "type": "sync:auto_report",
                "ok": rep.ok,
                "summary": rep.summary,
                "details": rep.details,
                "conversations": convs,
            });
            let reply = json!({
                "type": "sync:all_result",
                "ok": rep.ok,
                "summary": rep.summary,
                "details": rep.details,
                "conversations": convs,
            });
            Ok(SyncReply { reply, broadcast: Some(broadcast) })
        }
        _ => Err(format!("Unknown sync/cloud message type: {kind}")),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn safe_cloud_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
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

fn effective_branch(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() { "main" } else { trimmed }
}

fn resolve_location(msg: &Value, cfg: &AppConfig) -> CloudLocation {
    let raw_id = msg
        .get("locationId")
        .or_else(|| msg.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(PRIMARY);
    let loc_id = if raw_id == PRIMARY {
        PRIMARY.to_owned()
    } else {
        safe_cloud_id(raw_id)
    };

    let mut loc = cfg
        .locations()
        .into_iter()
        .find(|l| l.id == loc_id)
        .unwrap_or_else(|| CloudLocation {
            id: loc_id.clone(),
            name: if loc_id == PRIMARY { "Primary".to_owned() } else { loc_id.clone() },
            ..CloudLocation::default()
        });

    if let Some(name) = msg.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        loc.name = name.to_owned();
    }
    if let Some(repo) = msg.get("repoUrl").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        loc.repo_url = repo.to_owned();
    }
    if let Some(branch) = msg.get("branch").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        loc.branch = branch.to_owned();
    }
    if let Some(path) = msg.get("localPath").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        loc.local_path = path.to_owned();
    }
    loc
}

fn list_cloud_summaries(cfg: &AppConfig, filter_location_id: &str) -> Vec<Value> {
    list_cloud_summaries_with(cfg, &[], filter_location_id)
}

fn list_cloud_summaries_with(
    cfg: &AppConfig,
    extra: &[CloudLocation],
    filter_location_id: &str,
) -> Vec<Value> {
    let mut locs: Vec<CloudLocation> = extra.to_vec();
    locs.extend(cfg.locations());
    let filter = filter_location_id.trim();
    let filter_safe = (!filter.is_empty()).then(|| safe_cloud_id(filter));
    cloud::list_conversations(&locs)
        .into_iter()
        .filter(|s| filter_safe.as_deref().is_none_or(|f| s.location_id == f))
        .map(|s| {
            let c = s.conversation;
            let backend = match c.backend.as_str() {
                "agy" | "claude" | "codex" | "local" => c.backend,
                _ => "agy".to_owned(),
            };
            json!({
                "id": c.id,
                "title": if c.title.is_empty() { "Untitled conversation" } else { &c.title },
                "backend": backend,
                "cwd": c.cwd,
                "sourceHost": c.source_host,
                "locationId": s.location_id,
                "locationName": s.location_name,
                "createdAt": c.created_at,
                "updatedAt": c.updated_at,
                "messageCount": c.messages.len(),
            })
        })
        .collect()
}

fn save_cloud_conversation(
    msg: &Value,
    workspace: &Path,
    loc: &CloudLocation,
) -> Result<(bool, CloudConversation, String), String> {
    let root = loc.root().ok_or_else(|| "Could not locate cloud directory".to_owned())?;
    let conv_dir = root.join("conversations");
    fs::create_dir_all(&conv_dir).map_err(|e| format!("mkdir failed: {e}"))?;

    let raw_id = msg
        .get("id")
        .or_else(|| msg.get("sessionId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let safe_id = safe_cloud_id(raw_id);
    let file_path = conv_dir.join(format!("{safe_id}.json"));
    let now = now_ms();
    let created_at = fs::read_to_string(&file_path)
        .ok()
        .and_then(|s| serde_json::from_str::<CloudConversation>(&s).ok())
        .map(|c| c.created_at)
        .filter(|&ts| ts > 0)
        .unwrap_or(now);

    let title: String = msg
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled conversation")
        .chars()
        .take(120)
        .collect();
    let backend = match msg.get("backend").and_then(Value::as_str).unwrap_or("agy") {
        b @ ("agy" | "claude" | "codex" | "local") => b.to_owned(),
        _ => "agy".to_owned(),
    };
    let cwd = msg
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| workspace.to_string_lossy().into_owned());

    let raw_messages = msg.get("messages").and_then(Value::as_array);
    let mut messages: Vec<CloudMessage> = raw_messages
        .into_iter()
        .flatten()
        .map(|m| {
            let tool_calls: Vec<CloudToolCall> = m
                .get("toolCalls")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|tc| serde_json::from_value::<CloudToolCall>(tc.clone()).ok())
                .collect();
            CloudMessage {
                role: m.get("role").and_then(Value::as_str).unwrap_or("assistant").to_owned(),
                backend: m.get("backend").and_then(Value::as_str).map(str::to_owned),
                text: m.get("text").and_then(Value::as_str).unwrap_or_default().to_owned(),
                thinking: m
                    .get("thinking")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                tool_calls,
                timestamp: m
                    .get("timestamp")
                    .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)))
                    .filter(|&ts| ts > 0)
                    .unwrap_or(now),
            }
        })
        .collect();
    if messages.len() > 500 {
        messages.drain(..messages.len() - 500);
    }

    let source_host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "pc".to_owned());
    let conv = CloudConversation {
        version: 1,
        id: safe_id.clone(),
        title,
        backend,
        cwd,
        source_host,
        location_id: loc.id.clone(),
        location_name: loc.name.clone(),
        created_at,
        updated_at: now,
        messages,
        queued: msg
            .get("queued")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .map(str::to_owned)
            .collect(),
    };

    let text = serde_json::to_string_pretty(&conv).map_err(|e| e.to_string())?;
    fs::write(&file_path, text).map_err(|e| format!("write failed: {e}"))?;

    let auto_push = msg.get("autoPush").and_then(Value::as_bool).unwrap_or(false);
    if auto_push && !loc.repo_url.trim().is_empty() {
        let (ok, log) = cloud::sync_location(loc);
        return Ok((ok, conv, log));
    }
    Ok((true, conv, format!("Saved cloud conversation {safe_id} ({})", loc.name)))
}

fn load_cloud_conversation(msg: &Value, cfg: &AppConfig) -> Option<CloudConversation> {
    let raw_id = msg.get("id").and_then(Value::as_str).unwrap_or_default();
    if raw_id.trim().is_empty() {
        return None;
    }
    let safe_id = safe_cloud_id(raw_id);
    let mut locs = Vec::new();
    let has_loc_hint = msg
        .get("locationId")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
        || msg
            .get("localPath")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
    if has_loc_hint {
        locs.push(resolve_location(msg, cfg));
    }
    locs.extend(cfg.locations());

    for loc in locs {
        let Some(root) = loc.root() else { continue };
        let path = root.join("conversations").join(format!("{safe_id}.json"));
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(mut parsed) = serde_json::from_str::<CloudConversation>(&raw)
        {
            parsed.location_id = loc.id;
            parsed.location_name = loc.name;
            return Some(parsed);
        }
    }
    None
}

fn parse_setup_agent(raw: &str) -> Option<SetupAgent> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "claude" => Some(SetupAgent::Claude),
        "gemini" => Some(SetupAgent::Gemini),
        "codex" => Some(SetupAgent::Codex),
        _ => None,
    }
}

fn apply_targets(cfg: &mut AppConfig, targets: &Value) {
    let Some(map) = targets.as_object() else { return };
    for (name, spec) in map {
        let Some(agent) = parse_setup_agent(name) else { continue };
        let enabled = spec.get("enabled").and_then(Value::as_bool);
        let branch = spec
            .get("branch")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match agent {
            SetupAgent::Claude => {
                if let Some(en) = enabled {
                    cfg.sync_claude = en;
                }
                if let Some(br) = branch {
                    cfg.claude_branch = br.to_owned();
                }
            }
            SetupAgent::Gemini => {
                if let Some(en) = enabled {
                    cfg.sync_gemini = en;
                }
                if let Some(br) = branch {
                    cfg.gemini_branch = br.to_owned();
                }
            }
            SetupAgent::Codex => {
                if let Some(en) = enabled {
                    cfg.sync_codex = en;
                }
                if let Some(br) = branch {
                    cfg.codex_branch = br.to_owned();
                }
            }
        }
    }
}

fn apply_setup_overrides(base_cfg: &AppConfig, msg: &Value) -> AppConfig {
    let mut cfg = base_cfg.clone();
    if let Some(url) = msg.get("repoUrl").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        cfg.setup_repo_url = url.to_owned();
    }
    if let Some(br) = msg.get("branch").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        cfg.claude_branch = br.to_owned();
    }
    if let Some(br) = msg.get("geminiBranch").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        cfg.gemini_branch = br.to_owned();
    }
    if let Some(sync_gemini) = msg.get("syncGemini").and_then(Value::as_bool) {
        cfg.sync_gemini = sync_gemini;
    }
    if let Some(agent) = msg.get("baseAgent").and_then(Value::as_str).and_then(parse_setup_agent) {
        cfg.setup_base_agent = agent;
    }
    if let Some(targets) = msg.get("targets") {
        apply_targets(&mut cfg, targets);
    }
    cfg
}

fn apply_configure_patch(cfg: &mut AppConfig, msg: &Value) {
    if let Some(v) = msg.get("autoSyncCloud").and_then(Value::as_bool) {
        cfg.auto_sync_cloud = v;
    }
    if let Some(v) = msg.get("autoSyncAgentSetup").and_then(Value::as_bool) {
        cfg.auto_sync_agent_setup = v;
    }
    if let Some(v) = msg.get("cloudRepoUrl").and_then(Value::as_str) {
        cfg.cloud_repo_url = v.trim().to_owned();
    }
    if let Some(v) = msg.get("cloudBranch").and_then(Value::as_str) {
        cfg.cloud_branch = effective_branch(v).to_owned();
    }
    if let Some(arr) = msg.get("cloudLocations").and_then(Value::as_array) {
        let locs: Vec<CloudLocation> = arr
            .iter()
            .filter_map(|item| serde_json::from_value::<CloudLocation>(item.clone()).ok())
            .collect();
        let active = msg
            .get("activeCloudLocationId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(
                if cfg.active_cloud_location.is_empty() {
                    PRIMARY
                } else {
                    cfg.active_cloud_location.as_str()
                }
            )
            .to_owned();
        if !locs.is_empty() {
            cfg.set_locations(locs, &active);
        } else {
            cfg.cloud_locations.clear();
            cfg.active_cloud_location = active;
        }
    } else if let Some(active) = msg.get("activeCloudLocationId").and_then(Value::as_str) {
        let trimmed = active.trim();
        cfg.active_cloud_location = if trimmed.is_empty() { PRIMARY.to_owned() } else { trimmed.to_owned() };
    }
    if let Some(v) = msg.get("setupRepoUrl").and_then(Value::as_str) {
        cfg.setup_repo_url = v.trim().to_owned();
    }
    if let Some(v) = msg.get("claudeBranch").and_then(Value::as_str) {
        cfg.claude_branch = effective_branch(v).to_owned();
    }
    if let Some(v) = msg.get("geminiBranch").and_then(Value::as_str) {
        let t = v.trim();
        cfg.gemini_branch = if t.is_empty() { "gemini".to_owned() } else { t.to_owned() };
    }
    if let Some(v) = msg.get("syncGemini").and_then(Value::as_bool) {
        cfg.sync_gemini = v;
    }
    if let Some(agent) = msg.get("setupBaseAgent").and_then(Value::as_str).and_then(parse_setup_agent) {
        cfg.setup_base_agent = agent;
    }
    if let Some(targets) = msg.get("setupTargets") {
        apply_targets(cfg, targets);
    }
}

/// Builds the `syncDefaults` JSON matching `getEffectiveSyncDefaults` in `server.mjs`.
pub fn effective_sync_defaults(cfg: &AppConfig) -> Value {
    let base = match cfg.setup_base_agent {
        SetupAgent::Claude => "claude",
        SetupAgent::Gemini => "gemini",
        SetupAgent::Codex => "codex",
    };
    json!({
        "autoSyncCloud": cfg.auto_sync_cloud,
        "autoSyncAgentSetup": cfg.auto_sync_agent_setup,
        "cloudRepoUrl": cfg.cloud_repo_url,
        "cloudBranch": effective_branch(&cfg.cloud_branch),
        "cloudLocations": cfg.cloud_locations,
        "activeCloudLocationId": if cfg.active_cloud_location.is_empty() { PRIMARY } else { &cfg.active_cloud_location },
        "setupRepoUrl": cfg.setup_repo_url,
        "claudeBranch": SetupAgent::Claude.branch(cfg),
        "geminiBranch": SetupAgent::Gemini.branch(cfg),
        "setupBaseAgent": base,
        "setupTargets": {
            "claude": { "enabled": cfg.sync_claude || cfg.setup_base_agent == SetupAgent::Claude, "branch": SetupAgent::Claude.branch(cfg) },
            "gemini": { "enabled": cfg.sync_gemini || cfg.setup_base_agent == SetupAgent::Gemini, "branch": SetupAgent::Gemini.branch(cfg) },
            "codex": { "enabled": cfg.sync_codex || cfg.setup_base_agent == SetupAgent::Codex, "branch": SetupAgent::Codex.branch(cfg) },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_save_list_load_and_init_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("cloud-store");
        let mut cfg = AppConfig::default();
        cfg.set_locations(
            vec![CloudLocation {
                id: PRIMARY.to_owned(),
                name: "Primary".to_owned(),
                local_path: store.to_string_lossy().into_owned(),
                ..CloudLocation::default()
            }],
            PRIMARY,
        );

        let inited = handle_with_config(
            &json!({ "type": "cloud:init", "locationId": "primary", "localPath": store }),
            dir.path(),
            &mut cfg,
            false,
        )
        .unwrap();
        assert_eq!(inited.reply["type"], "cloud:inited");
        assert_eq!(inited.reply["ok"], true);
        assert!(store.join(".git").exists());

        let saved = handle_with_config(
            &json!({
                "type": "cloud:save",
                "id": "conv-1",
                "title": "Bridge Test",
                "backend": "claude",
                "locationId": "primary",
                "messages": [{ "role": "user", "text": "hello", "timestamp": 1234 }]
            }),
            dir.path(),
            &mut cfg,
            false,
        )
        .unwrap();
        assert_eq!(saved.reply["type"], "cloud:saved");
        assert_eq!(saved.reply["ok"], true);
        assert_eq!(saved.reply["conversation"]["title"], "Bridge Test");

        let listed = handle_with_config(&json!({ "type": "cloud:list" }), dir.path(), &mut cfg, false).unwrap();
        assert_eq!(listed.reply["type"], "cloud:list");
        assert_eq!(listed.reply["conversations"].as_array().unwrap().len(), 1);
        assert_eq!(listed.reply["conversations"][0]["id"], "conv-1");

        let loaded = handle_with_config(
            &json!({ "type": "cloud:load", "id": "conv-1" }),
            dir.path(),
            &mut cfg,
            false,
        )
        .unwrap();
        assert_eq!(loaded.reply["type"], "cloud:loaded");
        assert_eq!(loaded.reply["conversation"]["messages"][0]["text"], "hello");

        let status = handle_with_config(
            &json!({ "type": "cloud:status", "locationId": "primary" }),
            dir.path(),
            &mut cfg,
            false,
        )
        .unwrap();
        assert_eq!(status.reply["type"], "cloud:result");
        assert_eq!(status.reply["action"], "status");
        assert_eq!(status.reply["ok"], true);

        let missing = handle_with_config(
            &json!({ "type": "cloud:load", "id": "missing" }),
            dir.path(),
            &mut cfg,
            false,
        );
        assert!(missing.is_err());
    }

    #[test]
    fn sync_configure_and_status_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = AppConfig::default();
        let out = handle_with_config(
            &json!({
                "type": "sync:configure",
                "autoSyncCloud": false,
                "setupRepoUrl": "https://example.invalid/setup.git",
                "setupBaseAgent": "codex",
                "setupTargets": {
                    "codex": { "enabled": true, "branch": "codex-pc" },
                    "gemini": { "enabled": false }
                }
            }),
            dir.path(),
            &mut cfg,
            false,
        )
        .unwrap();
        assert_eq!(out.reply["type"], "sync:configured");
        assert_eq!(out.reply["ok"], true);
        assert_eq!(out.reply["syncDefaults"]["autoSyncCloud"], false);
        assert_eq!(out.reply["syncDefaults"]["setupBaseAgent"], "codex");
        assert_eq!(out.reply["syncDefaults"]["setupTargets"]["codex"]["branch"], "codex-pc");
        assert_eq!(out.reply["syncDefaults"]["setupTargets"]["gemini"]["enabled"], false);

        let st = handle_with_config(&json!({ "type": "sync:status" }), dir.path(), &mut cfg, false).unwrap();
        assert_eq!(st.reply["type"], "sync:result");
        assert_eq!(st.reply["action"], "status");
        assert_eq!(st.reply["ok"], true);
    }
}
