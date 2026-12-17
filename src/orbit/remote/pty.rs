//! Hosted command execution (`cmd:exec`) and persistent PTY sessions (`/ws/tui`), ported 1:1
//! from `agy-pocket/bridge/server.mjs` (`runCapturedCommand`, `wssTui`, `spawnPty`).
//!
//! Uses `portable-pty` so shells, editors, and agent TUIs work across Windows (ConPTY), Linux,
//! and macOS without a Python helper.

use super::diagnostics::RemoteBins;
use super::files;
use crate::orbit::agents::find_on_path;
use base64::Engine as _;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::{Mutex, broadcast};
use tokio::task::JoinHandle;

const MAX_STDOUT: usize = 32_000;
const MAX_STDERR: usize = 16_000;
const DEFAULT_TIMEOUT_MS: u64 = 60_000;
const MAX_TIMEOUT_MS: u64 = 600_000;

const PTY_SCROLLBACK_BYTES: usize = 256 * 1024;
const PTY_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Handles `cmd:exec` from a WebSocket client (`runCapturedCommand` in `server.mjs`).
pub async fn run_captured_command(msg: &Value, workspace: &Path, bins: &RemoteBins) -> Value {
    let kind = if msg.get("kind").and_then(Value::as_str) == Some("agy") {
        "agy"
    } else {
        "shell"
    };
    let command = msg.get("command").and_then(Value::as_str).unwrap_or_default();
    let args: Vec<String> = msg
        .get("args")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let raw_cwd = msg.get("cwd").and_then(Value::as_str).unwrap_or_default();
    let candidate = files::resolve_dir(raw_cwd, workspace);
    let resolved_cwd = if candidate.is_dir() {
        candidate
    } else if workspace.is_dir() {
        workspace.to_owned()
    } else {
        crate::storage::home().unwrap_or_else(|| PathBuf::from("."))
    };
    let timeout_ms = msg
        .get("timeoutMs")
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)))
        .filter(|&ms| ms > 0)
        .unwrap_or(DEFAULT_TIMEOUT_MS)
        .clamp(100, MAX_TIMEOUT_MS);

    let started = Instant::now();
    let mut cmd = build_exec_command(kind, command, &args, &bins.agy);
    cmd.current_dir(&resolved_cwd)
        .env("DISABLE_AUTOUPDATER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            return json!({
                "type": "cmd:result",
                "result": {
                    "stdout": "",
                    "stderr": err.to_string(),
                    "exitCode": 1,
                    "timedOut": false,
                    "durationMs": started.elapsed().as_millis() as u64,
                    "cwd": resolved_cwd.to_string_lossy(),
                }
            });
        }
    };

    let (mut out_buf, mut err_buf) = (Vec::new(), Vec::new());
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let timeout = Duration::from_millis(timeout_ms);

    let finished = tokio::time::timeout(timeout, async {
        tokio::join!(
            read_tail(stdout, &mut out_buf, MAX_STDOUT),
            read_tail(stderr, &mut err_buf, MAX_STDERR),
        );
        child.wait().await
    })
    .await;

    let mut stdout_str = String::from_utf8_lossy(&out_buf).into_owned();
    let mut stderr_str = String::from_utf8_lossy(&err_buf).into_owned();
    let (exit_code, timed_out) = match finished {
        Ok(Ok(status)) => (status.code().unwrap_or(0), false),
        Ok(Err(err)) => {
            stderr_str.push_str(&err.to_string());
            (1, false)
        }
        Err(_) => {
            let _ = child.start_kill();
            let secs = (timeout_ms as f64 / 1000.0).round() as u64;
            stderr_str.push_str(&format!("\n[Timed out after {secs}s]"));
            (124, true)
        }
    };

    truncate_utf8_tail(&mut stdout_str, MAX_STDOUT);
    truncate_utf8_tail(&mut stderr_str, MAX_STDERR);

    json!({
        "type": "cmd:result",
        "result": {
            "stdout": stdout_str,
            "stderr": stderr_str,
            "exitCode": exit_code,
            "timedOut": timed_out,
            "durationMs": started.elapsed().as_millis() as u64,
            "cwd": resolved_cwd.to_string_lossy(),
        }
    })
}

fn build_exec_command(kind: &str, command: &str, args: &[String], agy_bin: &str) -> Command {
    let mut cmd;
    if kind == "agy" {
        let bin = find_on_path(agy_bin)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| agy_bin.to_owned());
        #[cfg(windows)]
        {
            let lower = bin.to_ascii_lowercase();
            if lower.ends_with(".cmd") || lower.ends_with(".bat") {
                cmd = Command::new("cmd");
                cmd.arg("/C").arg(&bin).args(args);
            } else {
                cmd = Command::new(&bin);
                cmd.args(args);
            }
            cmd.creation_flags(0x0800_0000);
        }
        #[cfg(not(windows))]
        {
            cmd = Command::new(&bin);
            cmd.args(args);
        }
    } else {
        #[cfg(windows)]
        {
            cmd = Command::new("powershell.exe");
            let script = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; {command}");
            cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
            cmd.creation_flags(0x0800_0000);
        }
        #[cfg(not(windows))]
        {
            let bash = std::env::var("PREFIX")
                .map(|p| format!("{p}/bin/bash"))
                .unwrap_or_else(|_| "bash".to_owned());
            cmd = Command::new(bash);
            cmd.args(["-lc", command]);
        }
    }
    cmd
}

async fn read_tail(pipe: Option<impl AsyncRead + Unpin>, into: &mut Vec<u8>, keep: usize) {
    let Some(mut pipe) = pipe else { return };
    let mut chunk = [0u8; 8192];
    while let Ok(n @ 1..) = pipe.read(&mut chunk).await {
        into.extend_from_slice(&chunk[..n]);
        if into.len() > keep {
            into.drain(..into.len() - keep);
        }
    }
}

fn truncate_utf8_tail(s: &mut String, max_bytes: usize) {
    if s.len() <= max_bytes {
        return;
    }
    let mut start = s.len() - max_bytes;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    s.drain(..start);
}

/// Sanitizes the optional `editor` query param (1:1 with `sanitizeEditorCmd` in `server.mjs`).
pub fn sanitize_editor_cmd(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("auto") || s.len() > 80 {
        return String::new();
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'+' | b' ' | b'-'))
    {
        return String::new();
    }
    s.to_owned()
}

/// Validates the optional `shellId` query param (`^[a-z0-9-]{1,64}$` in `server.mjs`).
pub fn is_valid_shell_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Parsed `/ws/tui` connection request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuiRequest {
    pub key: String,
    pub sig: String,
    pub kind: String,
    pub backend: String,
    pub cwd: PathBuf,
    pub file: String,
    pub editor: String,
    pub cols: u16,
    pub rows: u16,
    pub fresh: bool,
    /// A shell in Bash instead of the host's default shell.
    pub bash: bool,
}

impl TuiRequest {
    pub fn from_query(query: &str, workspace: &Path) -> Result<Self, &'static str> {
        let params = parse_query(query);
        let get = |k: &str| params.get(k).map(String::as_str).unwrap_or_default();

        let raw_cwd = get("cwd");
        let cwd = files::resolve_dir(raw_cwd, workspace);
        let cols = get("cols").parse::<u16>().unwrap_or(80).clamp(1, 500);
        let rows = get("rows").parse::<u16>().unwrap_or(28).clamp(1, 200);
        // Orbit's bridge starts agy for anything unknown; here an unknown agent is an error.
        let backend = match get("backend") {
            "" | "agy" => "agy",
            "claude" => "claude",
            "codex" => "codex",
            "kimi" => "kimi",
            _ => "",
        }
        .to_owned();
        let cmd_kind = get("cmd");
        let file = get("file").to_owned();
        let editor = sanitize_editor_cmd(get("editor"));
        let kind = if cmd_kind == "shell" {
            "shell"
        } else if (cmd_kind == "editor" || cmd_kind == "micro") && !file.is_empty() {
            "editor"
        } else {
            "agent"
        }
        .to_owned();
        if kind == "agent" && backend.is_empty() {
            return Err("Unknown agent");
        }
        let fresh = get("fresh") == "1";

        let shell_id = (kind == "shell").then(|| params.get("shellId")).flatten();
        if let Some(id) = shell_id
            && !is_valid_shell_id(id)
        {
            return Err("Invalid shell session ID");
        }

        let bash = kind == "shell" && get("shell") == "bash";
        let key = if kind == "shell" {
            let key = match shell_id {
                Some(id) => format!("shell:{id}"),
                None => "shell".to_owned(),
            };
            if bash { format!("{key}+bash") } else { key }
        } else if kind == "editor" {
            "editor".to_owned()
        } else {
            format!("tui:{backend}")
        };

        let sig = json!({
            "kind": kind,
            "backend": if kind == "agent" { backend.as_str() } else { "" },
            "file": file,
            "editor": editor,
            "cwd": if kind == "agent" { cwd.to_string_lossy().into_owned() } else { String::new() },
        })
        .to_string();

        Ok(Self { key, sig, kind, backend, cwd, file, editor, cols, rows, fresh, bash })
    }
}

pub(super) fn parse_query(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(url_decode(k), url_decode(v));
    }
    map
}

fn url_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                    && let Ok(byte) = u8::from_str_radix(hex, 16)
                {
                    out.push(byte);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

/// Registry of persistent PTY sessions owned by one [`RemoteServer`].
#[derive(Clone, Default)]
pub struct PtyRegistry {
    sessions: Arc<Mutex<HashMap<String, Arc<PtySession>>>>,
}

impl PtyRegistry {
    pub async fn attach(
        &self,
        req: &TuiRequest,
        bins: &RemoteBins,
    ) -> Result<(Arc<PtySession>, bool), String> {
        let mut guard = self.sessions.lock().await;
        if let Some(existing) = guard.get(&req.key) {
            if req.fresh || existing.exited.load(Ordering::Relaxed) || existing.sig != req.sig {
                if let Some(old) = guard.remove(&req.key) {
                    old.kill();
                }
            } else {
                existing.cancel_idle_reap().await;
                existing.clients.fetch_add(1, Ordering::Relaxed);
                return Ok((Arc::clone(existing), true));
            }
        }
        let session = Arc::new(PtySession::spawn(req, bins)?);
        session.clients.fetch_add(1, Ordering::Relaxed);
        guard.insert(req.key.clone(), Arc::clone(&session));
        Ok((session, false))
    }

    pub async fn kill_key(&self, key: &str, session: &Arc<PtySession>) {
        let mut guard = self.sessions.lock().await;
        if guard.get(key).is_some_and(|s| Arc::ptr_eq(s, session)) {
            guard.remove(key);
        }
        session.kill();
    }

    pub async fn detach(&self, key: String, session: Arc<PtySession>) {
        let remaining = session.clients.fetch_sub(1, Ordering::Relaxed).saturating_sub(1);
        if remaining > 0 {
            return;
        }
        if session.exited.load(Ordering::Relaxed) {
            self.kill_key(&key, &session).await;
            return;
        }
        let registry = self.clone();
        let sess = Arc::clone(&session);
        let handle = tokio::spawn(async move {
            tokio::time::sleep(PTY_IDLE_TIMEOUT).await;
            if sess.clients.load(Ordering::Relaxed) == 0 {
                registry.kill_key(&key, &sess).await;
            }
        });
        session.set_idle_reap(handle).await;
    }

    pub async fn kill_all(&self) {
        let drained: Vec<_> = {
            let mut guard = self.sessions.lock().await;
            guard.drain().map(|(_, s)| s).collect()
        };
        for session in drained {
            session.kill();
        }
    }
}

/// One persistent PTY channel (`shell`, `editor`, or `tui:<backend>`).
pub struct PtySession {
    pub key: String,
    pub sig: String,
    pub meta: Value,
    scrollback: Arc<std::sync::Mutex<VecDeque<u8>>>,
    broadcast_tx: broadcast::Sender<String>,
    exited: Arc<AtomicBool>,
    clients: AtomicUsize,
    idle_reap: Mutex<Option<JoinHandle<()>>>,
    inner: PtyInner,
}

#[cfg(not(target_os = "android"))]
struct PtyInner {
    io: Arc<std::sync::Mutex<Option<PtyIo>>>,
    killer: std::sync::Mutex<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
}

/// The host side of the PTY, dropped when the child ends: ConPTY gives the reader no EOF while
/// the master is open.
#[cfg(not(target_os = "android"))]
struct PtyIo {
    writer: Box<dyn std::io::Write + Send>,
    master: Box<dyn portable_pty::MasterPty + Send>,
}

#[cfg(target_os = "android")]
struct PtyInner;

impl PtySession {
    #[cfg(not(target_os = "android"))]
    fn spawn(req: &TuiRequest, bins: &RemoteBins) -> Result<Self, String> {
        use portable_pty::{CommandBuilder, PtySize, native_pty_system};
        use std::io::Read;

        let (program, args, label, resolved_file) = build_pty_launch(req, bins)?;
        let pty_system = native_pty_system();
        let size = PtySize { rows: req.rows, cols: req.cols, pixel_width: 0, pixel_height: 0 };
        let pair = pty_system
            .openpty(size)
            .map_err(|e| format!("Failed to open PTY: {e}"))?;

        let mut cmd = CommandBuilder::new(&program);
        cmd.args(&args);
        if req.cwd.is_dir() {
            cmd.cwd(&req.cwd);
        } else if let Some(home) = crate::storage::home() {
            cmd.cwd(home);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("DISABLE_AUTOUPDATER", "1");
        if req.kind == "shell" {
            cmd.env("ORBIT_APP_SHELL", "1");
        } else {
            cmd.env("ORBIT_NO_GREETING", "1");
        }

        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Failed to start {label}: {e}"))?;
        drop(pair.slave);

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Failed to read PTY: {e}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("Failed to write PTY: {e}"))?;

        let killer = child.clone_killer();
        let io = Arc::new(std::sync::Mutex::new(Some(PtyIo { writer, master: pair.master })));
        let io_ref = Arc::clone(&io);
        let waiter = std::thread::Builder::new()
            .name(format!("acrux-remote-pty-wait-{}", req.key))
            .spawn(move || {
                let code = child.wait().ok().map(|s| s.exit_code() as i32);
                // Take first, drop unlocked: closing the console can wait for the reader.
                let closed = io_ref.lock().ok().and_then(|mut io| io.take());
                drop(closed);
                code
            })
            .map_err(|e| format!("Failed to start PTY wait thread: {e}"))?;
        let scrollback = Arc::new(std::sync::Mutex::new(VecDeque::with_capacity(8192)));
        let exited = Arc::new(AtomicBool::new(false));
        let (broadcast_tx, _) = broadcast::channel::<String>(256);

        let scroll_ref = Arc::clone(&scrollback);
        let exited_ref = Arc::clone(&exited);
        let tx_ref = broadcast_tx.clone();
        let thread_name = format!("acrux-remote-pty-{}", req.key);

        std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let bytes = &buf[..n];
                            crate::terminal_log::record(bytes);
                            if let Ok(mut q) = scroll_ref.lock() {
                                q.extend(bytes);
                                while q.len() > PTY_SCROLLBACK_BYTES {
                                    q.pop_front();
                                }
                            }
                            let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
                            let _ = tx_ref.send(json!({ "type": "tui:output", "data": encoded }).to_string());
                        }
                        Err(_) => break,
                    }
                }
                exited_ref.store(true, Ordering::Relaxed);
                let code = waiter.join().ok().flatten();
                let _ = tx_ref.send(json!({ "type": "tui:exit", "code": code }).to_string());
            })
            .map_err(|e| format!("Failed to start PTY reader thread: {e}"))?;

        let mut meta = json!({
            "kind": req.kind,
            "label": label,
        });
        if req.kind == "editor" {
            meta["editor"] = json!(label);
        }
        if let Some(f) = resolved_file {
            meta["file"] = json!(f);
        }

        Ok(Self {
            key: req.key.clone(),
            sig: req.sig.clone(),
            meta,
            scrollback,
            broadcast_tx,
            exited,
            clients: AtomicUsize::new(0),
            idle_reap: Mutex::new(None),
            inner: PtyInner { io, killer: std::sync::Mutex::new(killer) },
        })
    }

    #[cfg(target_os = "android")]
    fn spawn(_req: &TuiRequest, _bins: &RemoteBins) -> Result<Self, String> {
        Err("PTY tabs are not available on Android preview.".to_owned())
    }

    pub fn meta_event(&self, reattached: bool) -> Value {
        let mut obj = self.meta.clone();
        if let Some(map) = obj.as_object_mut() {
            map.insert("type".to_owned(), json!("tui:meta"));
            map.insert("key".to_owned(), json!(self.key));
            map.insert("reattached".to_owned(), json!(reattached));
        }
        obj
    }

    pub fn replay_event(&self) -> Option<Value> {
        let bytes: Vec<u8> = self.scrollback.lock().ok()?.iter().copied().collect();
        if bytes.is_empty() {
            return None;
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Some(json!({ "type": "tui:output", "data": encoded, "replay": true }))
    }

    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.broadcast_tx.subscribe()
    }

    pub fn write_input(&self, data: &str) {
        #[cfg(not(target_os = "android"))]
        if !data.is_empty()
            && let Ok(mut io) = self.inner.io.lock()
            && let Some(io) = io.as_mut()
        {
            use std::io::Write;
            let _ = io.writer.write_all(data.as_bytes());
            let _ = io.writer.flush();
        }
        #[cfg(target_os = "android")]
        let _ = data;
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        #[cfg(not(target_os = "android"))]
        if let Ok(io) = self.inner.io.lock()
            && let Some(io) = io.as_ref()
        {
            let _ = io.master.resize(portable_pty::PtySize {
                rows: rows.clamp(1, 200),
                cols: cols.clamp(1, 500),
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        #[cfg(target_os = "android")]
        let _ = (cols, rows);
    }

    pub fn kill(&self) {
        self.exited.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.idle_reap.try_lock()
            && let Some(h) = guard.take()
        {
            h.abort();
        }
        #[cfg(not(target_os = "android"))]
        if let Ok(mut killer) = self.inner.killer.lock() {
            let _ = killer.kill();
        }
    }

    async fn cancel_idle_reap(&self) {
        if let Some(h) = self.idle_reap.lock().await.take() {
            h.abort();
        }
    }

    async fn set_idle_reap(&self, handle: JoinHandle<()>) {
        let mut guard = self.idle_reap.lock().await;
        if let Some(prev) = guard.replace(handle) {
            prev.abort();
        }
    }
}

#[cfg(not(target_os = "android"))]
fn build_pty_launch(
    req: &TuiRequest,
    bins: &RemoteBins,
) -> Result<(String, Vec<String>, String, Option<String>), String> {
    if req.kind == "shell" {
        use crate::ui::terminal::pty::Shell;
        let shell = if req.bash { Shell::Bash } else { Shell::Default };
        let (program, args) = shell.program().ok_or_else(|| "No such shell found on host".to_owned())?;
        let label = crate::ui::terminal::pty::shell_short_name(&program);
        return Ok((program, args, label, None));
    }

    if req.kind == "editor" {
        let resolved_file = files::resolve_file(&req.file, &req.cwd)
            .ok_or_else(|| format!("Invalid file path: {}", req.file))?
            .to_string_lossy()
            .into_owned();
        let chosen = pick_editor(&req.editor)?;
        let mut parts = chosen.split_whitespace();
        let bin = parts.next().ok_or_else(|| "No terminal editor found".to_owned())?;
        let mut args: Vec<String> = parts.map(str::to_owned).collect();
        args.push(resolved_file.clone());
        let label = crate::ui::terminal::pty::shell_short_name(bin);
        let (program, final_args) = resolve_program(bin, args);
        return Ok((program, final_args, label, Some(resolved_file)));
    }

    let raw_bin = match req.backend.as_str() {
        "claude" => &bins.claude,
        "codex" => &bins.codex,
        "kimi" => &bins.kimi,
        _ => &bins.agy,
    };
    let (program, args) = resolve_program(raw_bin, Vec::new());
    Ok((program, args, raw_bin.clone(), None))
}

#[cfg(not(target_os = "android"))]
fn pick_editor(requested: &str) -> Result<String, String> {
    if !requested.is_empty()
        && let Some(first) = requested.split_whitespace().next()
        && find_on_path(first).is_some()
    {
        return Ok(requested.to_owned());
    }
    for env_key in ["VISUAL", "EDITOR"] {
        if let Ok(val) = std::env::var(env_key) {
            let cleaned = sanitize_editor_cmd(&val);
            if !cleaned.is_empty()
                && let Some(first) = cleaned.split_whitespace().next()
                && find_on_path(first).is_some()
            {
                return Ok(cleaned);
            }
        }
    }
    for cand in ["micro", "nano", "nvim", "vim", "vi"] {
        if find_on_path(cand).is_some() {
            return Ok(cand.to_owned());
        }
    }
    Err("No terminal editor (micro, nano, nvim, vim, vi) found on PATH".to_owned())
}

#[cfg(not(target_os = "android"))]
fn resolve_program(bin: &str, args: Vec<String>) -> (String, Vec<String>) {
    let resolved = find_on_path(bin)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| bin.to_owned());
    #[cfg(windows)]
    {
        let lower = resolved.to_ascii_lowercase();
        if lower.ends_with(".cmd") || lower.ends_with(".bat") {
            let mut cmd_args = vec!["/C".to_owned(), resolved];
            cmd_args.extend(args);
            return ("cmd.exe".to_owned(), cmd_args);
        }
    }
    (resolved, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_shell_id_and_editor_cmd() {
        assert!(is_valid_shell_id("abc-123"));
        assert!(!is_valid_shell_id(""));
        assert!(!is_valid_shell_id("UPPER"));
        assert!(!is_valid_shell_id("../bad"));
        assert!(!is_valid_shell_id(&"a".repeat(65)));

        assert_eq!(sanitize_editor_cmd("micro"), "micro");
        assert_eq!(sanitize_editor_cmd("auto"), "");
        assert_eq!(sanitize_editor_cmd("vim; rm -rf /"), "");
        assert_eq!(sanitize_editor_cmd("nvim -u NONE"), "nvim -u NONE");
    }

    #[test]
    fn parses_tui_query_keys_and_signatures() {
        let ws = std::env::temp_dir();
        let shell = TuiRequest::from_query("cmd=shell&shellId=tab-1&cols=120&rows=40", &ws).unwrap();
        assert_eq!(shell.key, "shell:tab-1");
        assert_eq!(shell.kind, "shell");
        assert_eq!((shell.cols, shell.rows), (120, 40));
        let bash = TuiRequest::from_query("cmd=shell&shellId=tab-1&shell=bash", &ws).unwrap();
        assert_eq!((bash.key.as_str(), bash.bash, shell.bash), ("shell:tab-1+bash", true, false));

        let agent = TuiRequest::from_query("backend=claude&fresh=1", &ws).unwrap();
        assert_eq!(agent.key, "tui:claude");
        assert_eq!(agent.kind, "agent");
        assert!(agent.fresh);

        let editor = TuiRequest::from_query("cmd=editor&file=src%2Fmain.rs&editor=micro", &ws).unwrap();
        assert_eq!(editor.key, "editor");
        assert_eq!(editor.file, "src/main.rs");
        assert_eq!(editor.editor, "micro");

        assert!(TuiRequest::from_query("cmd=shell&shellId=BAD_ID", &ws).is_err());

        // Kimi has its own TUI; an unknown agent is refused instead of starting agy.
        assert_eq!(TuiRequest::from_query("backend=kimi", &ws).unwrap().key, "tui:kimi");
        assert_eq!(TuiRequest::from_query("", &ws).unwrap().key, "tui:agy");
        assert!(TuiRequest::from_query("backend=gemini", &ws).is_err());
        assert!(TuiRequest::from_query("backend=gemini&cmd=shell", &ws).is_ok());
    }

    #[tokio::test]
    async fn cmd_exec_runs_shell_and_enforces_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let bins = RemoteBins::default();
        let out = run_captured_command(
            &json!({ "type": "cmd:exec", "kind": "shell", "command": "echo acrux-cmd-ok" }),
            dir.path(),
            &bins,
        )
        .await;
        assert_eq!(out["type"], "cmd:result");
        assert_eq!(out["result"]["exitCode"], 0);
        assert_eq!(out["result"]["timedOut"], false);
        assert!(out["result"]["stdout"].as_str().unwrap().contains("acrux-cmd-ok"));

        let slow = if cfg!(windows) { "Start-Sleep -Seconds 5" } else { "sleep 5" };
        let timed = run_captured_command(
            &json!({ "type": "cmd:exec", "kind": "shell", "command": slow, "timeoutMs": 300 }),
            dir.path(),
            &bins,
        )
        .await;
        assert_eq!(timed["result"]["exitCode"], 124);
        assert_eq!(timed["result"]["timedOut"], true);
    }

    #[cfg(not(target_os = "android"))]
    #[tokio::test]
    async fn pty_registry_spawns_reattaches_and_kills() {
        let dir = tempfile::tempdir().unwrap();
        let registry = PtyRegistry::default();
        let bins = RemoteBins::default();
        let req = TuiRequest::from_query("cmd=shell&shellId=test-1&cols=80&rows=24", dir.path()).unwrap();

        let (sess, reattached) = registry.attach(&req, &bins).await.unwrap();
        assert!(!reattached);
        assert_eq!(sess.meta_event(false)["type"], "tui:meta");
        let mut rx = sess.subscribe();

        if cfg!(windows) {
            sess.write_input("\x1b[1;1R");
        }
        sess.write_input(if cfg!(windows) { "echo ('pty-' + 'hello')\r\n" } else { "printf 'pty-%s\\n' hello\r" });
        let mut output = Vec::new();
        let saw_output = tokio::time::timeout(Duration::from_secs(60), async {
            while let Ok(msg) = rx.recv().await {
                if let Ok(v) = serde_json::from_str::<Value>(&msg)
                    && v["type"] == "tui:output"
                    && let Some(b64) = v["data"].as_str()
                    && let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64)
                {
                    output.extend(bytes);
                    if String::from_utf8_lossy(&output).contains("pty-hello") { return true; }
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        assert!(saw_output, "expected PTY output to contain pty-hello");

        // Detach and reattach should replay scrollback.
        registry.detach(req.key.clone(), Arc::clone(&sess)).await;
        let (sess2, reattached2) = registry.attach(&req, &bins).await.unwrap();
        assert!(reattached2);
        assert!(Arc::ptr_eq(&sess, &sess2));
        assert!(sess2.replay_event().is_some());

        registry.kill_all().await;
        tokio::time::timeout(Duration::from_secs(10), async {
            while let Ok(msg) = rx.recv().await {
                if msg.contains("tui:exit") { return; }
            }
            panic!("PTY closed without an exit event");
        }).await.expect("child did not exit");
    }
}
