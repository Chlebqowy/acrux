#![allow(dead_code)]
use crate::orbit::acp::{PlanStatus, ToolCallStatus};
use crate::orbit::backend::BackendKind;
use crate::orbit::state::{AppState, StreamItem};
use anyhow::Result;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PausedPaneSnapshot {
    pub label: String,
    pub backend: BackendKind,
    pub cwd: String,
    pub session_id: Option<String>,
    pub model: String,
    pub mode: String,
    pub effort: String,
    pub draft_input: String,
    pub steps: Vec<(String, String)>,
    pub tools: Vec<(String, String, String)>,
    pub subagents: Vec<(String, String, String)>,
    pub recent_messages: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PausedWorkspaceState {
    pub saved_at: String,
    pub handoff_path: String,
    pub panes: Vec<PausedPaneSnapshot>,
}

pub fn paused_state_path() -> Option<PathBuf> {
    crate::state_dir().map(|d| d.join("paused-state.json"))
}

pub fn handoffs_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".gemini").join("handoffs"))
}

/// Find the most recently modified `.md` handoff file in `~/.gemini/handoffs/`.
pub fn find_latest_handoff() -> Option<PathBuf> {
    let dir = handoffs_dir()?;
    let entries = fs::read_dir(dir).ok()?;
    let mut best: Option<(PathBuf, std::time::SystemTime)> = None;
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) == Some("md") && p.is_file() {
            let mtime = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            if best.as_ref().map(|(_, t)| mtime > *t).unwrap_or(true) {
                best = Some((p, mtime));
            }
        }
    }
    best.map(|(p, _)| p)
}

fn write_snapshot(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or_else(|| anyhow::anyhow!("Missing checkpoint directory"))?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

/// Save the paused panes in the state directory and write a Markdown handoff.
pub fn save_paused_state(state: &AppState) -> Result<PausedWorkspaceState> {
    let now = Local::now();
    let saved_at = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let prefix = now.format("%Y-%m-%d-%H%M%S-").to_string();

    let mut panes = vec![snapshot_primary(state)];
    if let Some(sec) = &state.split_pane {
        panes.push(PausedPaneSnapshot {
            label: "Pane 2".to_string(),
            backend: sec.backend,
            cwd: sec.cwd.clone(),
            session_id: sec.session_id.clone(),
            model: sec.current_model.clone(),
            mode: sec.current_mode.clone(),
            effort: state.current_effort().to_string(),
            draft_input: sec.input_lines.join("\n"),
            steps: sec
                .plan
                .iter()
                .map(|p| (p.content.clone(), plan_status_str(p.status).to_string()))
                .collect(),
            tools: sec
                .tools
                .iter()
                .map(|t| (t.title.clone(), t.status.label().to_string(), t.raw_input.clone()))
                .collect(),
            subagents: sec
                .subagents
                .iter()
                .map(|s| (s.name.clone(), s.role.clone(), s.status.label().to_string()))
                .collect(),
            recent_messages: extract_recent_messages(&sec.items),
        });
    }

    let path = paused_state_path().ok_or_else(|| anyhow::anyhow!("Missing state directory"))?;
    let dir = handoffs_dir().ok_or_else(|| anyhow::anyhow!("Missing handoff directory"))?;
    save_checkpoint(&path, &dir, &prefix, saved_at, panes)
}

fn save_checkpoint(
    path: &Path,
    dir: &Path,
    prefix: &str,
    saved_at: String,
    panes: Vec<PausedPaneSnapshot>,
) -> Result<PausedWorkspaceState> {
    fs::create_dir_all(dir)?;
    // A second pause in the same second must not replace the previous checkpoint's handoff.
    let mut handoff = tempfile::Builder::new()
        .prefix(prefix)
        .suffix("-acrux-paused.md")
        .tempfile_in(dir)?;
    handoff.write_all(render_pause_handoff_md(&saved_at, &panes).as_bytes())?;
    handoff.as_file().sync_all()?;
    let snapshot = PausedWorkspaceState {
        saved_at,
        handoff_path: handoff.path().to_string_lossy().into_owned(),
        panes,
    };
    let bytes = serde_json::to_vec_pretty(&snapshot)?;
    let (_, handoff_path) = handoff.keep()?;
    if let Err(error) = write_snapshot(path, &bytes) {
        let _ = fs::remove_file(handoff_path);
        return Err(error);
    }
    Ok(snapshot)
}

pub fn load_paused_state() -> Option<PausedWorkspaceState> {
    let path = paused_state_path()?;
    let txt = fs::read_to_string(path).ok()?;
    serde_json::from_str(&txt).ok()
}

pub fn clear_paused_state_file() {
    if let Some(path) = paused_state_path() {
        let _ = fs::remove_file(path);
    }
}

fn snapshot_primary(state: &AppState) -> PausedPaneSnapshot {
    PausedPaneSnapshot {
        label: "Pane 1".to_string(),
        backend: state.backend,
        cwd: state.cwd.clone(),
        session_id: state.session_id.clone(),
        model: state.current_model.clone(),
        mode: state.current_mode.clone(),
        effort: state.current_effort().to_string(),
        draft_input: state.input_lines.join("\n"),
        steps: state
            .plan
            .iter()
            .map(|p| (p.content.clone(), plan_status_str(p.status).to_string()))
            .collect(),
        tools: state
            .tools
            .iter()
            .map(|t| (t.title.clone(), t.status.label().to_string(), t.raw_input.clone()))
            .collect(),
        subagents: state
            .subagents
            .iter()
            .map(|s| (s.name.clone(), s.role.clone(), s.status.label().to_string()))
            .collect(),
        recent_messages: extract_recent_messages(&state.items),
    }
}

fn extract_recent_messages(items: &[StreamItem]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for item in items.iter().rev().take(8).rev() {
        match item {
            StreamItem::User { text, .. } => out.push(("user".to_string(), text.clone())),
            StreamItem::Assistant { markdown, .. } if !markdown.trim().is_empty() => {
                let snippet: String = markdown.chars().take(600).collect();
                out.push(("assistant".to_string(), snippet));
            }
            _ => {}
        }
    }
    out
}

fn plan_status_str(s: PlanStatus) -> &'static str {
    s.as_str()
}

fn render_pause_handoff_md(saved_at: &str, panes: &[PausedPaneSnapshot]) -> String {
    let mut md = format!("# agytui Paused Workspace Snapshot\n\nSaved at: `{saved_at}`\n\n");
    for pane in panes {
        md.push_str(&format!(
            "## {} — {} (`{}`)\n- Workspace: `{}`\n- Model: `{}` · Mode: `{}` · Effort: `{}`\n",
            pane.label,
            pane.backend.label(),
            pane.session_id.as_deref().unwrap_or("none"),
            pane.cwd,
            pane.model,
            pane.mode,
            pane.effort
        ));
        if !pane.steps.is_empty() {
            md.push_str("\n### Steps\n");
            for (content, status) in &pane.steps {
                let box_mark = match status.as_str() {
                    "completed" => "[x]",
                    "in_progress" => "[-]",
                    _ => "[ ]",
                };
                md.push_str(&format!("- {box_mark} {content}\n"));
            }
        }
        if !pane.subagents.is_empty() {
            md.push_str("\n### Subagents & Background Tasks (halted on pause)\n");
            for (name, role, status) in &pane.subagents {
                md.push_str(&format!("- `{name}` ({role}) — was `{status}`\n"));
            }
        }
        if !pane.tools.is_empty() {
            md.push_str("\n### Recent Tool Calls\n");
            for (title, status, _) in pane.tools.iter().rev().take(6).rev() {
                md.push_str(&format!("- `{title}` — {status}\n"));
            }
        }
        if !pane.recent_messages.is_empty() {
            md.push_str("\n### Recent Conversation Context\n");
            for (role, text) in &pane.recent_messages {
                md.push_str(&format!("**{role}:** {text}\n\n"));
            }
        }
        md.push('\n');
    }
    md
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPaneLayout {
    pub backend: BackendKind,
    pub cwd: String,
    pub session_id: Option<String>,
    pub model: String,
    pub mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LastWorkspaceLayout {
    pub primary: SavedPaneLayout,
    pub secondary: Option<SavedPaneLayout>,
}

pub fn last_layout_path() -> Option<PathBuf> {
    crate::state_dir().map(|d| d.join("last-session.json"))
}

pub fn save_last_layout(state: &AppState) {
    let Some(path) = last_layout_path() else {
        return;
    };
    let layout = LastWorkspaceLayout {
        primary: SavedPaneLayout {
            backend: state.backend,
            cwd: state.cwd.clone(),
            session_id: state.session_id.clone(),
            model: state.current_model.clone(),
            mode: state.current_mode.clone(),
        },
        secondary: state.split_pane.as_ref().map(|sec| SavedPaneLayout {
            backend: sec.backend,
            cwd: sec.cwd.clone(),
            session_id: sec.session_id.clone(),
            model: sec.current_model.clone(),
            mode: sec.current_mode.clone(),
        }),
    };
    if let Ok(txt) = serde_json::to_string_pretty(&layout) {
        let _ = write_snapshot(&path, txt.as_bytes());
    }
}

pub fn load_last_layout() -> Option<LastWorkspaceLayout> {
    let path = last_layout_path()?;
    let txt = fs::read_to_string(path).ok()?;
    serde_json::from_str(&txt).ok()
}

pub fn mark_all_active_halted(
    tools: &mut [crate::orbit::state::ToolCallRecord],
    subagents: &mut [crate::orbit::state::SubagentTask],
) {
    for t in tools.iter_mut() {
        if matches!(t.status, ToolCallStatus::InProgress | ToolCallStatus::Pending) {
            t.status = ToolCallStatus::Failed;
        }
    }
    for s in subagents.iter_mut() {
        if matches!(s.status, ToolCallStatus::InProgress | ToolCallStatus::Pending) {
            s.status = ToolCallStatus::Failed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_checkpoint_leaves_only_the_previous_handoff() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("handoffs");
        let path = root.path().join("paused.json");
        let first = save_checkpoint(&path, &dir, "same-", "first".into(), vec![]).unwrap();
        assert!(save_checkpoint(&path.join("bad"), &dir, "same-", "second".into(), vec![]).is_err());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        assert!(fs::read_to_string(first.handoff_path).unwrap().contains("first"));
    }

    #[test]
    fn snapshots_replace_existing_files_and_report_invalid_destinations() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("nested/paused-state.json");
        write_snapshot(&path, b"first").unwrap();
        write_snapshot(&path, b"next").unwrap();
        assert!(write_snapshot(&path.join("child"), b"invalid").is_err());
        assert_eq!(fs::read(path).unwrap(), b"next");
    }
}
