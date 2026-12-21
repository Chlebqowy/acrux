//! Installed CLI versions for Settings → About (Orbit's "Refresh detected CLI versions"):
//! `agy`, `claude`, `codex`, `kimi`, `micro` and the local-model tools (`ollama`, `coder`) are asked for `--version` on a background thread.

use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The tools probed, as `(label, binary)`.
pub const TOOLS: [(&str, &str); 7] = [
    ("Antigravity (agy)", "agy"),
    ("Claude Code", "claude"),
    ("Codex", "codex"),
    ("Kimi Code CLI", "kimi"),
    ("Micro editor", "micro"),
    ("Ollama", "ollama"),
    ("Coder", "coder"),
];

/// The version of the tool with this binary name, once probed.
pub fn of(bin: &str) -> Option<String> {
    let i = TOOLS.iter().position(|(_, b)| *b == bin)?;
    result()?.get(i).cloned().flatten()
}

/// The Local LLM row's text, as Orbit's bridge words it: `ollama 0.5.1 · coder 2.0` (`None`: neither).
pub fn local() -> Option<String> {
    let parts: Vec<String> = ["ollama", "coder"].iter().filter_map(|bin| of(bin).map(|v| format!("{bin} {v}"))).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// `None` until the first probe finishes. Each entry is the version, or `None` if not installed.
static FOUND: Mutex<Option<Vec<Option<String>>>> = Mutex::new(None);
static RUNNING: Mutex<bool> = Mutex::new(false);

pub fn result() -> Option<Vec<Option<String>>> {
    FOUND.lock().ok()?.clone()
}

pub fn running() -> bool {
    RUNNING.lock().is_ok_and(|r| *r)
}

/// Starts a probe unless one is already running.
pub fn refresh(ctx: &egui::Context) {
    {
        let Ok(mut running) = RUNNING.lock() else { return };
        if *running {
            return;
        }
        *running = true;
    }
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new().name("acrux-cli-versions".into()).spawn(move || {
        let versions = TOOLS.iter().map(|(_, bin)| probe(bin)).collect();
        if let Ok(mut found) = FOUND.lock() {
            *found = Some(versions);
        }
        if let Ok(mut running) = RUNNING.lock() {
            *running = false;
        }
        ctx.request_repaint();
    });
    if spawned.is_err() && let Ok(mut running) = RUNNING.lock() {
        *running = false;
    }
}

pub(crate) fn probe(bin: &str) -> Option<String> {
    let path = crate::orbit::agents::find_on_path(bin)?;
    let mut cmd = Command::new(path);
    cmd.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().ok()?;
    let start = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            return Some("Installed".to_owned());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Installed");
    Some(line.chars().take(60).collect())
}
