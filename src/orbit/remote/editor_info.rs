//! `editor:config` and `file:baseline` of Orbit's bridge (`agy-pocket/bridge/server.mjs`): what a
//! phone's visual editor needs from this computer, its micro settings and bindings and a file as
//! git's HEAD has it (the diff gutter). Paths resolve like the other `file:*` messages.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::files::{resolve_dir, resolve_file};

/// Largest baseline (the bridge's `maxBuffer`).
const MAX_BASELINE: usize = 2 * 1024 * 1024;

/// `editor:config {settings, bindings}`: the text of each file, or null.
pub fn config() -> Value {
    use crate::ui::editor::config::raw_text;
    json!({ "type": "editor:config", "settings": raw_text("settings.json"), "bindings": raw_text("bindings.json") })
}

/// `file:baseline {path, content}`: `content` is null when the file is untracked, outside a
/// repository, binary or too large. Blocking (runs `git`), so call it from `spawn_blocking`.
pub fn baseline(msg: &Value, workspace: &Path) -> Value {
    let text = |key: &str| msg.get(key).and_then(Value::as_str).unwrap_or_default();
    let cwd = resolve_dir(text("cwd"), workspace);
    let full = resolve_file(text("path"), &cwd);
    let content = full.as_deref().and_then(git_head);
    json!({ "type": "file:baseline", "path": full.map_or_else(String::new, |p| p.to_string_lossy().into_owned()), "content": content })
}

fn git_head(file: &Path) -> Option<String> {
    let dir = file.parent().filter(|d| !d.as_os_str().is_empty()).map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let name = file.file_name()?.to_string_lossy().into_owned();
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(&dir).arg("show").arg(format!("HEAD:./{name}"))
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        let _ = stdout.by_ref().take(MAX_BASELINE as u64 + 1).read_to_end(&mut data);
        data
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let data = reader.join().ok()?;
    if !status?.success() || data.len() > MAX_BASELINE || data.contains(&0) {
        return None;
    }
    String::from_utf8(data).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_has_both_keys() {
        let out = config();
        assert_eq!(out["type"], "editor:config");
        assert!(out.get("settings").is_some() && out.get("bindings").is_some());
    }

    #[test]
    fn baseline_is_null_outside_git_and_for_nothing() {
        let dir = std::env::temp_dir().join(format!("acrux-baseline-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let out = baseline(&json!({ "type": "file:baseline", "path": "a.txt", "cwd": dir }), Path::new("."));
        assert!(out["content"].is_null());
        assert!(out["path"].as_str().unwrap().ends_with("a.txt"));
        let none = baseline(&json!({ "type": "file:baseline", "path": "" }), &dir);
        assert_eq!((none["path"].as_str(), none["content"].is_null()), (Some(""), true));
        let _ = std::fs::remove_dir_all(dir);
    }
}
