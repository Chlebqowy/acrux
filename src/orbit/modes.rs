//! Orbit's unified per-agent mode model and auto-approval rules.
//!
//! Ported 1:1 from `agy-pocket/bridge/server.mjs` (`STANDARD_ORBIT_MODES`, `normalizeOrbitMode`,
//! `mapClaudePermissionMode`, `mapAgyAcpMode`, `isAutoApproveMode`, `isAcpQuestionPermission`,
//! `pickAutoAllowOption`) and `agy-pocket/android-egui/src/composer.rs` (`STD_MODES`,
//! `CODEX_MODES`, `LOCAL_MODES`).
//!
//! Modes by backend:
//! - `agy` & `claude` expose `auto`, `manual`, `accept-edits`, `plan`. In `auto`, Claude launches
//!   with `bypassPermissions` (as root, `default` + host approvals), while `agy` runs in `default`
//!   (always available, no OS terminal sandbox required) and Acrux approves every non-question
//!   permission request immediately. In `manual`, both run in `default` and every request shows an
//!   approval card. `accept-edits` and `plan` use each agent's own mode.
//! - `codex` exposes `suggest`, `auto-edit`, `full-auto` (mapped to `--sandbox read-only` /
//!   `workspace-write` / `danger-full-access`).
//! - `local` exposes `code` (`coder` CLI) and `chat` (Ollama).
//! - `kimi` (`kimi acp`) exposes `auto`, `manual` (ACP `default`), `yolo`, `plan`. Acrux only
//!   auto-approves in `auto`: `yolo` still asks about sensitive actions. The direct Moonshot
//!   API has the single mode `chat`.

use serde_json::Value;

use crate::orbit::acp::{ModeOption, PermissionOption, PermissionRequest};
use crate::orbit::backend::BackendKind;
use crate::orbit::question;

pub fn standard_orbit_modes() -> Vec<ModeOption> {
    vec![
        ModeOption {
            id: "auto".to_string(),
            name: "Auto".to_string(),
            description: "Approve tool requests automatically".to_string(),
        },
        ModeOption {
            id: "manual".to_string(),
            name: "Manual".to_string(),
            description: "Ask before edits and commands".to_string(),
        },
        ModeOption {
            id: "accept-edits".to_string(),
            name: "Accept edits".to_string(),
            description: "Auto-approve file edits".to_string(),
        },
        ModeOption {
            id: "plan".to_string(),
            name: "Plan".to_string(),
            description: "Read-only planning mode".to_string(),
        },
    ]
}

pub fn codex_orbit_modes() -> Vec<ModeOption> {
    vec![
        ModeOption {
            id: "suggest".to_string(),
            name: "Suggest".to_string(),
            description: "Inspect code without writes".to_string(),
        },
        ModeOption {
            id: "approval-only".to_string(),
            name: "Approval only".to_string(),
            description: "Ask before edits and untrusted commands".to_string(),
        },
        ModeOption {
            id: "auto-edit".to_string(),
            name: "Auto edit".to_string(),
            description: "Edit files inside workspace".to_string(),
        },
        ModeOption {
            id: "full-auto".to_string(),
            name: "Full auto".to_string(),
            description: "Unrestricted execution & web search".to_string(),
        },
    ]
}

pub fn kimi_orbit_modes() -> Vec<ModeOption> {
    vec![
        ModeOption {
            id: "auto".to_string(),
            name: "Auto".to_string(),
            description: "Run unattended, including sensitive operations".to_string(),
        },
        ModeOption {
            id: "manual".to_string(),
            name: "Manual".to_string(),
            description: "Ask before edits and commands".to_string(),
        },
        ModeOption {
            id: "yolo".to_string(),
            name: "YOLO".to_string(),
            description: "Approve routine operations automatically".to_string(),
        },
        ModeOption {
            id: "plan".to_string(),
            name: "Plan".to_string(),
            description: "Read-only planning mode".to_string(),
        },
    ]
}

pub fn local_orbit_modes() -> Vec<ModeOption> {
    vec![
        ModeOption {
            id: "code".to_string(),
            name: "Code".to_string(),
            description: "Local coder that reads, edits and runs, asking first".to_string(),
        },
        ModeOption {
            id: "chat".to_string(),
            name: "Chat".to_string(),
            description: "Streaming multi-turn Ollama chat".to_string(),
        },
    ]
}

pub fn modes_for(backend: BackendKind) -> Vec<ModeOption> {
    match backend {
        BackendKind::Agy | BackendKind::Claude => standard_orbit_modes(),
        BackendKind::Codex => codex_orbit_modes(),
        BackendKind::Kimi => kimi_orbit_modes(),
        BackendKind::Local => local_orbit_modes(),
    }
}

pub fn default_mode_for(backend: BackendKind) -> &'static str {
    match backend {
        BackendKind::Agy | BackendKind::Claude => "auto",
        BackendKind::Codex => "auto-edit",
        BackendKind::Kimi => "manual",
        BackendKind::Local => "chat",
    }
}

/// Normalize an Agy / Claude mode onto Orbit's standard four modes (`server.mjs` `normalizeOrbitMode`).
pub fn normalize_orbit_mode(mode: &str) -> &'static str {
    match mode.trim() {
        "accept-edits" | "acceptEdits" => "accept-edits",
        "plan" => "plan",
        "manual" => "manual",
        _ => "auto",
    }
}

/// Normalize any saved, CLI or remote mode ID onto the backend's canonical Orbit mode ID.
pub fn normalize_mode(backend: BackendKind, mode: &str) -> &'static str {
    let trimmed = mode.trim();
    match backend {
        BackendKind::Agy | BackendKind::Claude => {
            if trimmed.eq_ignore_ascii_case("accept-edits") || trimmed.eq_ignore_ascii_case("acceptEdits") {
                "accept-edits"
            } else if trimmed.eq_ignore_ascii_case("plan") {
                "plan"
            } else if trimmed.eq_ignore_ascii_case("manual") || trimmed.eq_ignore_ascii_case("ask") {
                "manual"
            } else {
                "auto"
            }
        }
        BackendKind::Codex => match trimmed.to_ascii_lowercase().as_str() {
            "approval-only" => "approval-only",
            "suggest" | "read-only" => "suggest",
            "full-auto" | "danger-full-access" => "full-auto",
            _ => "auto-edit",
        },
        BackendKind::Kimi => match trimmed.to_ascii_lowercase().as_str() {
            "auto" => "auto",
            "yolo" => "yolo",
            "plan" => "plan",
            // The direct API's only mode.
            "chat" => "chat",
            _ => "manual",
        },
        BackendKind::Local => match trimmed.to_ascii_lowercase().as_str() {
            "code" | "coder-verify" => "code",
            _ => "chat",
        },
    }
}

pub fn mode_label(backend: BackendKind, mode: &str) -> String {
    let norm = normalize_mode(backend, mode);
    modes_for(backend)
        .into_iter()
        .find(|m| m.id == norm)
        .map(|m| m.name)
        .unwrap_or_else(|| if norm == "chat" { "Chat".to_string() } else { norm.to_string() })
}

/// Orbit mode -> `agy acp` `session/set_mode` `modeId` (`server.mjs` `mapAgyAcpMode`).
/// Both `auto` and `manual` run `agy` in `default` (always available, no OS terminal sandbox
/// required); in `auto`, Acrux immediately approves every non-question permission request.
pub fn map_agy_acp_mode(mode: &str) -> &'static str {
    match normalize_orbit_mode(mode) {
        "plan" => "plan",
        "accept-edits" => "accept-edits",
        _ => "default",
    }
}

/// Orbit mode -> `kimi acp` `session/set_mode` `modeId` (`default`, `plan`, `auto`, `yolo`).
pub fn map_kimi_acp_mode(mode: &str) -> &'static str {
    match normalize_mode(BackendKind::Kimi, mode) {
        "auto" => "auto",
        "yolo" => "yolo",
        "plan" => "plan",
        _ => "default",
    }
}

#[cfg(unix)]
fn is_root() -> bool {
    // Same guard as `server.mjs`: Claude refuses `bypassPermissions` when running as root.
    std::env::var("EUID")
        .or_else(|_| std::env::var("UID"))
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        == Some(0)
}

#[cfg(not(unix))]
fn is_root() -> bool {
    false
}

/// Orbit mode -> Claude Code `--permission-mode` / `set_permission_mode` value
/// (`server.mjs` `mapClaudePermissionMode`).
pub fn map_claude_permission_mode(mode: &str) -> &'static str {
    match normalize_orbit_mode(mode) {
        "plan" => "plan",
        "accept-edits" => "acceptEdits",
        "manual" => "default",
        _ => {
            if is_root() {
                "default"
            } else {
                "bypassPermissions"
            }
        }
    }
}

/// Orbit mode -> Codex CLI `--sandbox` value (`server.mjs` `_sendCodexPrompt` `modeMap`).
pub fn map_codex_sandbox_mode(mode: &str) -> &'static str {
    match mode.trim().to_ascii_lowercase().as_str() {
        "approval-only" | "suggest" | "read-only" => "read-only",
        "full-auto" | "danger-full-access" => "danger-full-access",
        _ => "workspace-write",
    }
}

/// The model the `coder` CLI runs, whichever chat model is selected.
pub const LOCAL_CODER_MODEL: &str = "coder";

/// Whether Local LLM should run the `coder` CLI instead of Ollama `/api/chat`
/// (`server.mjs` `_sendLocalPrompt`).
pub fn is_local_code_mode(mode: &str, model: &str) -> bool {
    matches!(mode.trim().to_ascii_lowercase().as_str(), "code" | "coder-verify")
        || matches!(model.trim().to_ascii_lowercase().as_str(), "coder" | "qwen2.5-coder-14b")
}

/// Orbit mode in which non-question tool requests are approved without asking
/// (`server.mjs` `isAutoApproveMode`).
pub fn is_auto_approve_mode(mode: &str) -> bool {
    let m = mode.trim().to_ascii_lowercase();
    m.is_empty()
        || matches!(
            m.as_str(),
            "auto" | "full-auto" | "yolo" | "bypass" | "bypasspermissions" | "danger-full-access"
        )
}

/// [`is_auto_approve_mode`] for one agent: Kimi's `yolo` only asks about sensitive actions, so
/// whatever it does ask stays with the user.
pub fn auto_approves(backend: BackendKind, mode: &str) -> bool {
    match backend {
        BackendKind::Kimi => normalize_mode(backend, mode) == "auto",
        _ => is_auto_approve_mode(mode),
    }
}

/// True when a permission request is actually an interactive user question
/// (`server.mjs` `isAcpQuestionPermission`).
pub fn is_question_permission(req: &PermissionRequest) -> bool {
    if !question::questions(req).is_empty() || question::is_choice(req) {
        return true;
    }
    let title = req.title.trim();
    let call_id = req.tool_call_id.trim();
    if title.eq_ignore_ascii_case("ask_question")
        || title.eq_ignore_ascii_case("askuserquestion")
        || call_id.eq_ignore_ascii_case("ask_question")
        || call_id.eq_ignore_ascii_case("askuserquestion")
    {
        return true;
    }
    serde_json::from_str::<Value>(&req.raw_input)
        .ok()
        .and_then(|v| v.get("questions").map(Value::is_array))
        .unwrap_or(false)
}

fn starts_with_word(haystack: &str, word: &str) -> bool {
    let Some(rest) = haystack.strip_prefix(word) else {
        return false;
    };
    rest.is_empty() || !rest.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_deny_option(o: &PermissionOption) -> bool {
    let k = o.kind.to_ascii_lowercase();
    let id = o.option_id.to_ascii_lowercase();
    let n = o.name.trim().to_ascii_lowercase();
    k.contains("reject")
        || k.contains("deny")
        || k.contains("cancel")
        || id.contains("reject")
        || id.contains("deny")
        || id.contains("cancel")
        || n.starts_with("deny")
        || n.starts_with("reject")
        || n.starts_with("cancel")
        || starts_with_word(&n, "no")
        || n.starts_with("abort")
        || n.starts_with("stop")
}

/// Pick the positive allow/approve option from an ACP `session/request_permission` options list
/// (`server.mjs` `pickAutoAllowOption`).
pub fn pick_auto_allow_option(options: &[PermissionOption]) -> Option<&PermissionOption> {
    if options.is_empty() {
        return None;
    }
    if let Some(o) = options.iter().find(|o| o.kind == "allow_once") {
        return Some(o);
    }
    if let Some(o) = options.iter().find(|o| o.kind == "allow_always") {
        return Some(o);
    }
    if let Some(o) = options.iter().find(|o| {
        if is_deny_option(o) {
            return false;
        }
        let k = o.kind.to_ascii_lowercase();
        ["allow", "approve", "proceed", "accept", "trust"]
            .iter()
            .any(|p| k.starts_with(p))
    }) {
        return Some(o);
    }
    if let Some(o) = options.iter().find(|o| {
        if is_deny_option(o) {
            return false;
        }
        let id = o.option_id.to_ascii_lowercase();
        ["allow", "approve", "proceed", "accept", "trust"]
            .iter()
            .any(|p| id.contains(p))
    }) {
        return Some(o);
    }
    options.iter().find(|o| {
        if is_deny_option(o) {
            return false;
        }
        let n = o.name.trim().to_ascii_lowercase();
        n.starts_with("allow")
            || n.starts_with("approve")
            || n.starts_with("proceed")
            || starts_with_word(&n, "yes")
            || starts_with_word(&n, "run")
            || n.starts_with("accept")
            || n.starts_with("trust")
            || n.starts_with("continue")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::acp::ToolCallKind;
    use serde_json::json;

    fn opt(id: &str, name: &str, kind: &str) -> PermissionOption {
        PermissionOption {
            option_id: id.to_string(),
            name: name.to_string(),
            kind: kind.to_string(),
        }
    }

    fn perm(title: &str, raw_input: &str, options: Vec<PermissionOption>) -> PermissionRequest {
        PermissionRequest {
            card_id: PermissionRequest::next_card_id(),
            rpc_id: json!(1),
            session_id: "s1".to_string(),
            tool_call_id: title.to_string(),
            title: title.to_string(),
            kind: ToolCallKind::Execute,
            summary: String::new(),
            raw_input: raw_input.to_string(),
            options,
        }
    }

    #[test]
    fn normalizes_and_maps_modes_like_orbit_bridge() {
        assert_eq!(normalize_mode(BackendKind::Agy, "default"), "auto");
        assert_eq!(normalize_mode(BackendKind::Agy, "acceptEdits"), "accept-edits");
        assert_eq!(normalize_mode(BackendKind::Agy, "manual"), "manual");
        assert_eq!(normalize_mode(BackendKind::Agy, "plan"), "plan");

        assert_eq!(map_agy_acp_mode("auto"), "default");
        assert_eq!(map_agy_acp_mode("manual"), "default");
        assert_eq!(map_agy_acp_mode("accept-edits"), "accept-edits");
        assert_eq!(map_agy_acp_mode("plan"), "plan");

        assert_eq!(map_claude_permission_mode("plan"), "plan");
        assert_eq!(map_claude_permission_mode("accept-edits"), "acceptEdits");
        assert_eq!(map_claude_permission_mode("manual"), "default");
        assert_eq!(
            map_claude_permission_mode("auto"),
            if is_root() { "default" } else { "bypassPermissions" }
        );

        assert_eq!(normalize_mode(BackendKind::Codex, "read-only"), "suggest");
        assert_eq!(normalize_mode(BackendKind::Codex, "workspace-write"), "auto-edit");
        assert_eq!(normalize_mode(BackendKind::Codex, "danger-full-access"), "full-auto");
        assert_eq!(normalize_mode(BackendKind::Codex, "approval-only"), "approval-only");
        assert_eq!(map_codex_sandbox_mode("approval-only"), "read-only");
        assert_eq!(map_codex_sandbox_mode("suggest"), "read-only");
        assert_eq!(map_codex_sandbox_mode("auto-edit"), "workspace-write");
        assert_eq!(map_codex_sandbox_mode("full-auto"), "danger-full-access");

        assert_eq!(normalize_mode(BackendKind::Local, "coder-verify"), "code");
        assert_eq!(normalize_mode(BackendKind::Local, "chat"), "chat");
        assert!(is_local_code_mode("code", "gemma4:12b"));
        assert!(is_local_code_mode("chat", "coder"));
        assert!(!is_local_code_mode("chat", "gemma4:12b"));
    }

    #[test]
    fn auto_allow_picks_allow_option_and_skips_denies_and_questions() {
        let opts = vec![
            opt("reject_once", "Deny", "reject_once"),
            opt("allow_always", "Always allow", "allow_always"),
            opt("allow_once", "Allow once", "allow_once"),
        ];
        assert_eq!(pick_auto_allow_option(&opts).map(|o| o.option_id.as_str()), Some("allow_once"));

        let fallback = vec![
            opt("no", "No, stop", "other"),
            opt("yes_run", "Run command", "other"),
        ];
        assert_eq!(pick_auto_allow_option(&fallback).map(|o| o.option_id.as_str()), Some("yes_run"));

        let only_deny = vec![opt("cancel", "Cancel", "reject_once")];
        assert!(pick_auto_allow_option(&only_deny).is_none());

        assert!(is_question_permission(&perm("ask_question", "{}", opts.clone())));
        assert!(is_question_permission(&perm("AskUserQuestion", "{}", opts.clone())));
        assert!(is_question_permission(&perm("Tool", r#"{"questions":[{"question":"?"}]}"#, opts.clone())));
        assert!(!is_question_permission(&perm("Bash", r#"{"command":"ls"}"#, opts)));
    }
}
