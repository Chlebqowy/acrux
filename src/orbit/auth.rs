//! CLI sign-in over pipes (`auth:status`, `auth:start`, `auth:input`, `auth:cancel`), ported
//! 1:1 from `agy-pocket/bridge/server.mjs`, and the piped runner for installers. Used by the
//! hosted bridge and by Settings > Accounts. Only the agents' own CLIs run: they keep their
//! tokens themselves.

use crate::orbit::agents::find_on_path;
use crate::orbit::remote::diagnostics::{RemoteBins, strip_terminal_escapes};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicI8, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::{Mutex, broadcast, mpsc};

/// Cached CLI probe results: -1 = unknown, 0 = false, 1 = true.
#[derive(Clone, Default)]
pub struct AuthCache {
    claude: Arc<AtomicI8>,
    codex: Arc<AtomicI8>,
}

impl AuthCache {
    pub fn new() -> Self {
        Self {
            claude: Arc::new(AtomicI8::new(-1)),
            codex: Arc::new(AtomicI8::new(-1)),
        }
    }

    fn get(slot: &AtomicI8) -> Option<bool> {
        match slot.load(Ordering::Relaxed) {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        }
    }

    fn set(slot: &AtomicI8, value: bool) {
        slot.store(if value { 1 } else { 0 }, Ordering::Relaxed);
    }
}

/// Active login process handle for one backend (`agy`, `claude`, `codex`).
struct ActiveAuth {
    input_tx: mpsc::UnboundedSender<String>,
    cancel_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl ActiveAuth {
    fn send_input(&self, text: String) -> bool {
        self.input_tx.send(text).is_ok()
    }

    fn kill(&mut self) {
        if let Some(tx) = self.cancel_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Manages auth status probes and active login processes for one [`RemoteServer`].
#[derive(Clone)]
pub struct AuthManager {
    cache: AuthCache,
    active: Arc<Mutex<HashMap<String, ActiveAuth>>>,
}

impl Default for AuthManager {
    fn default() -> Self {
        Self {
            cache: AuthCache::new(),
            active: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl AuthManager {
    /// Fast, non-blocking auth status check using env vars, credential files, and cached probes.
    pub fn status(&self) -> Value {
        let home = crate::storage::home().unwrap_or_default();
        check_auth_status_at(
            &home,
            AuthCache::get(&self.cache.claude),
            AuthCache::get(&self.cache.codex),
        )
    }

    /// Probes `claude auth status` and `codex login status` concurrently, updates the cache,
    /// and returns the refreshed auth status object.
    pub async fn refresh_status(&self, bins: &RemoteBins) -> Value {
        let (claude_ok, codex_ok) = tokio::join!(
            probe_claude_auth(&bins.claude),
            probe_codex_auth(&bins.codex),
        );
        if let Some(v) = claude_ok {
            AuthCache::set(&self.cache.claude, v);
        }
        if let Some(v) = codex_ok {
            AuthCache::set(&self.cache.codex, v);
        }
        self.status()
    }

    /// Starts an authentication flow for `agy`, `claude`, or `codex`, streaming progress via
    /// `broadcast_tx` (`auth:started`, `auth:log`, `auth:url`, `auth:device_code`, `auth:done`).
    pub async fn start(
        &self,
        backend_raw: &str,
        mode: &str,
        workspace: &Path,
        bins: Arc<RemoteBins>,
        broadcast_tx: broadcast::Sender<String>,
    ) -> Value {
        let backend = normalize_backend(backend_raw);
        self.cancel(backend).await;

        let codex_device = backend == "codex" && mode != "browser";
        let (program, args) = auth_command_spec(backend, codex_device, &bins);
        let cwd = workspace.to_owned();
        let manager = self.clone();
        self.launch(backend.to_owned(), program, args, cwd, bins, broadcast_tx, codex_device, manager).await;

        json!({ "type": "auth:accepted", "backend": backend })
    }

    /// Boxed because the Codex retry launches again from inside the spawned task.
    #[allow(clippy::too_many_arguments)]
    fn launch(
        &self,
        backend: String,
        program: String,
        args: Vec<String>,
        cwd: std::path::PathBuf,
        bins: Arc<RemoteBins>,
        broadcast_tx: broadcast::Sender<String>,
        allow_codex_fallback: bool,
        manager: AuthManager,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
        let is_codex_device = backend == "codex" && args.iter().any(|a| a == "--device-auth");
        let cmd_display = format!("{program} {}", args.join(" "));
        send_broadcast(
            &broadcast_tx,
            json!({ "type": "auth:started", "backend": backend, "command": cmd_display }),
        );

        let (input_tx, mut input_rx) = mpsc::unbounded_channel::<String>();
        let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
        {
            let mut guard = self.active.lock().await;
            if let Some(mut prev) = guard.remove(&backend) {
                prev.kill();
            }
            guard.insert(backend.clone(), ActiveAuth { input_tx, cancel_tx: Some(cancel_tx) });
        }

        tokio::spawn(async move {
            let mut cmd = cli_command(&program, &args);
            if cwd.is_dir() {
                cmd.current_dir(&cwd);
            }
            cmd.env("BROWSER", "echo")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);

            let mut child = match cmd.spawn() {
                Ok(child) => child,
                Err(err) => {
                    manager.active.lock().await.remove(&backend);
                    send_broadcast(
                        &broadcast_tx,
                        json!({ "type": "auth:log", "backend": backend, "text": format!("\nFailed to start auth: {err}\n") }),
                    );
                    let auth_status = manager.refresh_status(&bins).await;
                    send_broadcast(
                        &broadcast_tx,
                        json!({ "type": "auth:done", "backend": backend, "ok": false, "authStatus": auth_status }),
                    );
                    return;
                }
            };

            let mut stdin = child.stdin.take();
            let mut stdout = child.stdout.take();
            let mut stderr = child.stderr.take();
            let mut scanner = OutputScanner::new(backend.clone(), is_codex_device, broadcast_tx.clone());

            let (chunk_tx, mut chunk_rx) = mpsc::unbounded_channel::<String>();
            if let Some(mut out) = stdout.take() {
                let tx = chunk_tx.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    while let Ok(n @ 1..) = out.read(&mut buf).await {
                        let _ = tx.send(String::from_utf8_lossy(&buf[..n]).into_owned());
                    }
                });
            }
            if let Some(mut err) = stderr.take() {
                let tx = chunk_tx.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    while let Ok(n @ 1..) = err.read(&mut buf).await {
                        let _ = tx.send(String::from_utf8_lossy(&buf[..n]).into_owned());
                    }
                });
            }
            drop(chunk_tx);

            let mut exit_code: Option<i32> = None;
            let mut cancelled = false;

            loop {
                tokio::select! {
                    biased;
                    _ = &mut cancel_rx => {
                        cancelled = true;
                        let _ = child.start_kill();
                        break;
                    }
                    Some(text) = input_rx.recv() => {
                        if let Some(w) = stdin.as_mut() {
                            let line = format!("{text}\n");
                            let _ = w.write_all(line.as_bytes()).await;
                            let _ = w.flush().await;
                        }
                    }
                    chunk = chunk_rx.recv() => {
                        match chunk {
                            Some(text) => scanner.push(&text),
                            None => {
                                if let Ok(status) = child.wait().await {
                                    exit_code = Some(status.code().unwrap_or(1));
                                }
                                break;
                            }
                        }
                    }
                }
            }

            if !cancelled && exit_code.is_none() {
                exit_code = child.wait().await.ok().map(|s| s.code().unwrap_or(1));
            }
            manager.active.lock().await.remove(&backend);

            if cancelled {
                return;
            }

            let code = exit_code.unwrap_or(1);
            if allow_codex_fallback && is_codex_device && code != 0 && scanner.device_auth_unsupported() {
                send_broadcast(
                    &broadcast_tx,
                    json!({
                        "type": "auth:log",
                        "backend": backend,
                        "text": "\nDevice auth flag not supported by this Codex CLI; retrying with browser login…\n",
                    }),
                );
                let fallback_prog = bins.codex.clone();
                let fallback_args = vec!["login".to_owned()];
                manager.launch(
                    backend,
                    fallback_prog,
                    fallback_args,
                    cwd,
                    bins,
                    broadcast_tx,
                    false,
                    manager.clone(),
                )
                .await;
                return;
            }

            let auth_status = manager.refresh_status(&bins).await;
            send_broadcast(
                &broadcast_tx,
                json!({
                    "type": "auth:done",
                    "backend": backend,
                    "ok": code == 0,
                    "exitCode": code,
                    "authStatus": auth_status,
                }),
            );
        });
        })
    }

    pub async fn send_input(&self, backend_raw: &str, text: String) -> Result<Value, String> {
        let backend = normalize_backend(backend_raw);
        let guard = self.active.lock().await;
        if let Some(entry) = guard.get(backend)
            && entry.send_input(text)
        {
            return Ok(json!({ "type": "auth:input_ack", "ok": true }));
        }
        Err(format!("No active {backend} auth session awaiting input"))
    }

    pub async fn cancel(&self, backend_raw: &str) -> Value {
        let backend = normalize_backend(backend_raw);
        if let Some(mut entry) = self.active.lock().await.remove(backend) {
            entry.kill();
        }
        json!({ "type": "auth:cancelled", "backend": backend })
    }

    pub async fn kill_all(&self) {
        let mut guard = self.active.lock().await;
        for (_, mut entry) in guard.drain() {
            entry.kill();
        }
    }
}

pub fn normalize_backend(raw: &str) -> &'static str {
    match raw {
        "claude" => "claude",
        "codex" => "codex",
        _ => "agy",
    }
}

fn auth_command_spec(backend: &str, codex_device: bool, bins: &RemoteBins) -> (String, Vec<String>) {
    match backend {
        "claude" => (bins.claude.clone(), vec!["auth".to_owned(), "login".to_owned()]),
        "codex" => {
            let args = if codex_device {
                vec!["login".to_owned(), "--device-auth".to_owned()]
            } else {
                vec!["login".to_owned()]
            };
            (bins.codex.clone(), args)
        }
        _ => (bins.agy.clone(), vec!["acp".to_owned(), "--login".to_owned()]),
    }
}

pub(crate) fn cli_command(bin: &str, args: &[String]) -> Command {
    let resolved = find_on_path(bin)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| bin.to_owned());
    let mut cmd;
    #[cfg(windows)]
    {
        let lower = resolved.to_ascii_lowercase();
        if lower.ends_with(".cmd") || lower.ends_with(".bat") {
            cmd = Command::new("cmd");
            cmd.arg("/C").arg(&resolved).args(args);
        } else {
            cmd = Command::new(&resolved);
            cmd.args(args);
        }
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    {
        cmd = Command::new(&resolved);
        cmd.args(args);
    }
    cmd
}

/// Runs an installer without a terminal, handing its output to `tx` as `setup:log` events.
/// Returns the exit code.
pub(crate) async fn run_piped(mut cmd: Command, tx: &broadcast::Sender<String>) -> i32 {
    cmd.env("DISABLE_AUTOUPDATER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    match cmd.spawn() {
        Ok(mut child) => {
            tokio::join!(forward(child.stdout.take(), tx), forward(child.stderr.take(), tx));
            child.wait().await.ok().and_then(|s| s.code()).unwrap_or(1)
        }
        Err(err) => {
            send_broadcast(tx, json!({ "type": "setup:log", "text": format!("\nCould not run the setup: {err}\n") }));
            1
        }
    }
}

async fn forward(pipe: Option<impl AsyncRead + Unpin>, tx: &broadcast::Sender<String>) {
    let Some(mut pipe) = pipe else { return };
    let mut buf = [0u8; 4096];
    while let Ok(n @ 1..) = pipe.read(&mut buf).await {
        let text = strip_terminal_escapes(&String::from_utf8_lossy(&buf[..n]));
        send_broadcast(tx, json!({ "type": "setup:log", "text": text }));
    }
}

fn send_broadcast(tx: &broadcast::Sender<String>, payload: Value) {
    let _ = tx.send(payload.to_string());
}

fn check_auth_status_at(home: &Path, claude_cache: Option<bool>, codex_cache: Option<bool>) -> Value {
    let agy = std::env::var("GEMINI_API_KEY").is_ok_and(|v| !v.is_empty())
        || home.join(".gemini").join("antigravity-cli").exists();
    let claude = std::env::var("ANTHROPIC_API_KEY").is_ok_and(|v| !v.is_empty())
        || std::env::var("CLAUDE_CODE_OAUTH_TOKEN").is_ok_and(|v| !v.is_empty())
        || home.join(".claude").join(".credentials.json").exists()
        || claude_cache == Some(true);
    let codex = std::env::var("OPENAI_API_KEY").is_ok_and(|v| !v.is_empty())
        || codex_cache.unwrap_or_else(|| home.join(".codex").join("auth.json").exists());
    json!({
        "agy": agy,
        "claude": claude,
        "codex": codex,
        "local": true,
    })
}

async fn probe_claude_auth(bin: &str) -> Option<bool> {
    find_on_path(bin)?;
    let mut cmd = cli_command(bin, &["auth".to_owned(), "status".to_owned()]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let child = cmd.spawn().ok()?;
    let out = tokio::time::timeout(Duration::from_secs(15), child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let parsed: Value = serde_json::from_str(text.trim()).ok()?;
    parsed.get("loggedIn").and_then(Value::as_bool)
}

async fn probe_codex_auth(bin: &str) -> Option<bool> {
    find_on_path(bin)?;
    let mut cmd = cli_command(bin, &["login".to_owned(), "status".to_owned()]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = cmd.spawn().ok()?;
    let out = tokio::time::timeout(Duration::from_secs(15), child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .to_ascii_lowercase();
    let code = out.status.code()?;
    Some(code == 0 && !combined.contains("not logged in"))
}

/// Scans streamed auth CLI output for OSC 8 URLs, plain URLs, and Codex device codes
/// (1:1 port of `emitCleanText` / `emitUrl` in `agy-pocket/bridge/server.mjs`).
struct OutputScanner {
    backend: String,
    is_codex_device: bool,
    broadcast_tx: broadcast::Sender<String>,
    seen_urls: HashSet<String>,
    url_scan: String,
    device_scan: String,
    device_code_sent: bool,
    combined: String,
}

impl OutputScanner {
    fn new(backend: String, is_codex_device: bool, broadcast_tx: broadcast::Sender<String>) -> Self {
        Self {
            backend,
            is_codex_device,
            broadcast_tx,
            seen_urls: HashSet::new(),
            url_scan: String::new(),
            device_scan: String::new(),
            device_code_sent: false,
            combined: String::new(),
        }
    }

    fn push(&mut self, raw: &str) {
        for url in extract_osc8_urls(raw) {
            self.emit_url(&url);
        }
        let clean = strip_terminal_escapes(raw);
        append_capped(&mut self.combined, &clean, 4000);
        if !clean.is_empty() {
            send_broadcast(
                &self.broadcast_tx,
                json!({ "type": "auth:log", "backend": self.backend, "text": clean }),
            );
        }
        if self.is_codex_device && !self.device_code_sent {
            append_capped(&mut self.device_scan, &clean, 4000);
            if let Some(code) = find_device_code(&self.device_scan) {
                self.device_code_sent = true;
                send_broadcast(
                    &self.broadcast_tx,
                    json!({ "type": "auth:device_code", "backend": self.backend, "code": code }),
                );
            }
        }
        append_capped(&mut self.url_scan, &clean, 8000);
        let (urls, consumed) = extract_completed_urls(&self.url_scan);
        for url in urls {
            self.emit_url(&url);
        }
        if consumed > 0 {
            self.url_scan.drain(..consumed);
        }
    }

    fn emit_url(&mut self, raw: &str) {
        let trimmed = raw.trim_end_matches(['.', ',', ';', ':']);
        if !is_http_host_url(trimmed) || !self.seen_urls.insert(trimmed.to_owned()) {
            return;
        }
        let kind = classify_auth_url(trimmed, self.is_codex_device);
        send_broadcast(
            &self.broadcast_tx,
            json!({ "type": "auth:url", "backend": self.backend, "url": trimmed, "kind": kind }),
        );
    }

    fn device_auth_unsupported(&self) -> bool {
        let lower = self.combined.to_ascii_lowercase();
        (lower.contains("unexpected argument") && lower.contains("--device-auth"))
            || ((lower.contains("unknown option") || lower.contains("unknown flag"))
                && lower.contains("--device-auth"))
    }
}

fn append_capped(dst: &mut String, chunk: &str, max_bytes: usize) {
    dst.push_str(chunk);
    if dst.len() > max_bytes {
        let mut start = dst.len() - max_bytes;
        while !dst.is_char_boundary(start) {
            start += 1;
        }
        dst.drain(..start);
    }
}

fn is_http_host_url(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    let Some(rest) = rest else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !host.is_empty() && host.contains('.') && !host.chars().any(char::is_whitespace)
}

pub fn classify_auth_url(url: &str, is_codex_device: bool) -> &'static str {
    let lower = url.to_ascii_lowercase();
    if is_codex_device || lower.contains("/codex/device") {
        "device"
    } else if lower.contains("redirect_uri=http%3a%2f%2flocalhost")
        || lower.contains("redirect_uri=https%3a%2f%2flocalhost")
        || lower.contains("redirect_uri=http%3a%2f%2f127.0.0.1")
        || lower.contains("redirect_uri=https%3a%2f%2f127.0.0.1")
    {
        "auto"
    } else {
        "manual"
    }
}

fn extract_osc8_urls(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some(idx) = rest.find("\x1b]8;") {
        rest = &rest[idx + 4..];
        let Some(semi) = rest.find(';') else { break };
        rest = &rest[semi + 1..];
        let end = rest
            .find('\x07')
            .into_iter()
            .chain(rest.find("\x1b\\"))
            .min();
        let Some(end) = end else { break };
        let candidate = &rest[..end];
        if candidate.starts_with("http://") || candidate.starts_with("https://") {
            out.push(candidate.to_owned());
        }
        rest = &rest[end + 1..];
    }
    out
}

fn extract_completed_urls(text: &str) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    let mut last_end = 0;
    let mut offset = 0;
    while offset < text.len() {
        let slice = &text[offset..];
        let next_https = slice.find("https://");
        let next_http = slice.find("http://");
        let rel = match (next_https, next_http) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => break,
        };
        let start = offset + rel;
        let tail = &text[start..];
        let stop = tail.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'));
        let Some(len) = stop else {
            // URL has not terminated yet; keep it in the buffer for the next chunk.
            break;
        };
        out.push(tail[..len].to_owned());
        last_end = start + len;
        offset = last_end;
    }
    (out, last_end)
}

pub fn find_device_code(text: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        let Some((left, right)) = trimmed.split_once('-') else { continue };
        let valid_part = |p: &str| {
            (4..=5).contains(&p.len())
                && p.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        };
        if valid_part(left)
            && valid_part(right)
            && trimmed.bytes().any(|b| b.is_ascii_uppercase())
        {
            return Some(trimmed.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_urls_and_extracts_device_codes() {
        assert_eq!(classify_auth_url("https://auth.openai.com/codex/device", false), "device");
        assert_eq!(
            classify_auth_url("https://accounts.google.com/o/oauth2?redirect_uri=http%3A%2F%2Flocalhost%3A8085", false),
            "auto"
        );
        assert_eq!(classify_auth_url("https://claude.ai/oauth/authorize?code=1", false), "manual");

        assert_eq!(find_device_code("Enter code:\n  ABCD-1234  \n"), Some("ABCD-1234".to_owned()));
        assert_eq!(find_device_code("1234-5678\n"), None); // must contain an uppercase letter
        assert_eq!(find_device_code("too-long-code-here"), None);
    }

    #[test]
    fn scanner_handles_split_urls_osc8_and_device_codes() {
        let (tx, mut rx) = broadcast::channel(32);
        let mut scanner = OutputScanner::new("codex".to_owned(), true, tx);
        scanner.push("Open \x1b]8;;https://auth.openai.com/codex/device\x07link\x1b]8;;\x07\n");
        scanner.push("Or visit https://example.com/lo");
        scanner.push("gin?x=1.\n   WXYZ-9876\n");

        let mut events = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            events.push(serde_json::from_str::<Value>(&msg).unwrap());
        }
        assert!(events.iter().any(|e| e["type"] == "auth:url"
            && e["url"] == "https://auth.openai.com/codex/device"
            && e["kind"] == "device"));
        assert!(events.iter().any(|e| e["type"] == "auth:url"
            && e["url"] == "https://example.com/login?x=1"));
        assert!(events.iter().any(|e| e["type"] == "auth:device_code" && e["code"] == "WXYZ-9876"));
    }

    #[test]
    fn auth_status_checks_credential_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".claude")).unwrap();
        std::fs::write(dir.path().join(".claude").join(".credentials.json"), "{}").unwrap();
        let status = check_auth_status_at(dir.path(), None, Some(false));
        assert_eq!(status["claude"], true);
        assert_eq!(status["codex"], false);
        assert_eq!(status["local"], true);
    }

    #[tokio::test]
    async fn auth_input_and_cancel_handle_missing_session() {
        let mgr = AuthManager::default();
        assert!(mgr.send_input("claude", "code".to_owned()).await.is_err());
        let cancelled = mgr.cancel("claude").await;
        assert_eq!(cancelled["type"], "auth:cancelled");
        assert_eq!(cancelled["backend"], "claude");
    }
}
