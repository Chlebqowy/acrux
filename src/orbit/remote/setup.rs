//! Agent installs and updates (`setup:*`), the local model probe (`local:status`) and this
//! computer's pairing details (`bridge:pairing_info`), ported from
//! `agy-pocket/bridge/server.mjs`. The bridge's Termux-only installers are left out.

use super::auth::{cli_command, run_piped};
use super::diagnostics::{self, RemoteBins, VersionCache};
use crate::orbit::agents::find_on_path;
use crate::orbit::backend::BackendKind;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast;

const KIMI_PACKAGE: &str = "@moonshot-ai/kimi-code@latest";

/// The command one `setup:*` message runs, or why it can't.
fn plan(msg: &Value, bins: &RemoteBins) -> Result<(&'static str, String, Vec<String>), &'static str> {
    let npm = |target, package: &str| {
        Ok((target, "npm".to_owned(), vec!["install".to_owned(), "-g".to_owned(), package.to_owned()]))
    };
    // `--force`, as Settings installs it (`ui::system`).
    let kimi = || {
        let args = ["install", "-g", "--force", KIMI_PACKAGE].map(str::to_owned).to_vec();
        Ok(("kimi", "npm".to_owned(), args))
    };
    match msg["type"].as_str().unwrap_or_default() {
        "setup:install_codex" => npm("codex", "@openai/codex"),
        "setup:install_claude" => npm("claude", "@anthropic-ai/claude-code"),
        "setup:install_kimi" => kimi(),
        // The official installer (`ui::system`), as the bridge runs one on Linux and macOS.
        "setup:install_agy" => match crate::ui::system::install_command(BackendKind::Agy, false) {
            Some(command) if cfg!(unix) => Ok(("agy", "sh".to_owned(), vec!["-c".to_owned(), command.to_owned()])),
            _ => Err("Install Antigravity from its official page on this computer."),
        },
        "setup:update" => match msg["target"].as_str() {
            Some("codex") => npm("codex", "@openai/codex@latest"),
            Some("kimi") => kimi(),
            Some("claude") => Ok(("claude", bins.claude.clone(), vec!["update".to_owned()])),
            Some("agy") => Ok(("agy", bins.agy.clone(), vec!["update".to_owned()])),
            _ => Err("Unknown update target"),
        },
        _ => Err("Unknown setup request"),
    }
}

/// Starts the install or update and answers at once. Progress goes to every client as
/// `setup:started`, `setup:log`, `setup:done` and fresh `bridge:versions`.
pub fn start(msg: &Value, bins: Arc<RemoteBins>, versions: VersionCache, everyone: broadcast::Sender<String>) -> Value {
    let (target, program, args) = match plan(msg, &bins) {
        Ok(plan) => plan,
        Err(message) => return json!({ "type": "bridge:error", "message": message }),
    };
    let update = msg["type"] == "setup:update";
    let _ = everyone.send(json!({ "type": "setup:started", "target": target, "update": update }).to_string());
    tokio::spawn(async move {
        let code = run_piped(cli_command(&program, &args), &everyone).await;
        let bin = match target {
            "claude" => bins.claude.clone(),
            "codex" => bins.codex.clone(),
            "kimi" => bins.kimi.clone(),
            _ => bins.agy.clone(),
        };
        let available = find_on_path(&bin).is_some();
        let mut done = json!({ "type": "setup:done", "target": target, "ok": code == 0 && available, "exitCode": code });
        done[format!("{target}Available")] = json!(available);
        let _ = everyone.send(done.to_string());
        let version_info = diagnostics::collect_version_info(&bins, true, &versions).await;
        let _ = everyone.send(json!({ "type": "bridge:versions", "versionInfo": version_info }).to_string());
    });
    json!({ "type": "setup:accepted" })
}

/// Ollama's installed models, or `None` when it doesn't answer.
async fn ollama_models(url: &str) -> Option<Vec<String>> {
    let address = url.trim().trim_start_matches("http://").trim_end_matches('/');
    let mut stream = TcpStream::connect(address).await.ok()?;
    // HTTP/1.0, so the body arrives whole rather than chunked.
    let request = format!("GET /api/tags HTTP/1.0\r\nHost: {address}\r\n\r\n");
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut response = Vec::new();
    stream.take(1 << 20).read_to_end(&mut response).await.ok()?;
    let response = String::from_utf8_lossy(&response);
    let (head, body) = response.split_once("\r\n\r\n")?;
    if !head.lines().next()?.contains(" 200") {
        return None;
    }
    let tags: Value = serde_json::from_str(body).ok()?;
    Some(tags["models"].as_array()?.iter().filter_map(|m| m["name"].as_str().map(str::to_owned)).collect())
}

/// The `local:status` event.
pub async fn local_status(ollama_url: &str) -> Value {
    let tags = tokio::time::timeout(Duration::from_millis(1500), ollama_models(ollama_url)).await.ok().flatten();
    let up = tags.is_some();
    let coder = find_on_path("coder").is_some();
    let zimage = find_on_path("zimg").is_some();
    let available = zimage || up || coder || find_on_path("ollama").is_some();
    let model = |id: &str, name: String| json!({ "id": id, "name": name });
    let mut models: Vec<Value> =
        tags.unwrap_or_default().iter().map(|m| model(m, format!("{m} (Ollama)"))).collect();
    let coder_model = || model("coder", "Qwen2.5-Coder 14B (coder)".to_owned());
    if coder && !models.iter().any(|m| m["id"] == "coder") {
        models.push(coder_model());
    }
    if zimage {
        models.push(json!({"id":"zimage", "name":"Z-Image Turbo (image generation)", "images":false}));
    }
    if models.is_empty() && available {
        models = vec![model("gemma4:12b", "Gemma 4 12B (Ollama)".to_owned()), coder_model()];
    }
    let error = (!available).then(|| {
        json!({
            "message": "No Ollama, coder or zimg was found on this PC.",
            "hint": "Start Ollama (`ollama serve`) or ensure `coder` is on PATH on your PC.",
        })
    });
    json!({
        "type": "local:status",
        "available": available,
        "ollamaUp": up,
        "coderAvailable": coder,
        "models": models,
        "error": error,
    })
}

/// The bridge's `getPairingInfo`, for a server listening at `url`. The link only invites: no
/// token leaves here.
pub fn pairing_info(url: &str, port: u16, fingerprint: &str, label: &str, link: &str) -> Value {
    let ip = url.trim_start_matches("https://").rsplit_once(':').map_or("", |(ip, _)| ip);
    json!({
        "host": "0.0.0.0",
        "port": port,
        "isLan": true,
        "ips": [ip],
        "token": "",
        "fingerprint": fingerprint,
        "kind": "pc",
        "label": label,
        "primaryUrl": url,
        "pairingUri": link,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_cover_kimi_and_the_agy_installer() {
        let bins = RemoteBins::default();
        let kimi = plan(&json!({ "type": "setup:install_kimi" }), &bins).unwrap();
        assert_eq!((kimi.0, kimi.1.as_str(), kimi.2.last().map(String::as_str)), ("kimi", "npm", Some(KIMI_PACKAGE)));
        assert_eq!(plan(&json!({ "type": "setup:update", "target": "kimi" }), &bins).unwrap().0, "kimi");
        assert!(plan(&json!({ "type": "setup:update", "target": "nope" }), &bins).is_err());
        #[cfg(unix)]
        {
            let agy = plan(&json!({ "type": "setup:install_agy" }), &bins);
            assert_eq!(cfg!(any(target_os = "linux", target_os = "macos")), agy.is_ok());
        }
    }
}
