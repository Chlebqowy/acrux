//! Diagnostics, version probing, terminal logging, and usage-limit JSON formatting for the
//! hosted Orbit bridge (`agy-pocket/bridge/server.mjs`: `logs:read`, `logs:set_terminal`,
//! `versions:refresh`, `usage:refresh`).

use crate::orbit::agents::find_on_path;
use crate::orbit::usage::{AgentLimits, LimitsSnapshot};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const BRIDGE_LOG_MAX: usize = 60_000;
const VERSION_CACHE_TTL: Duration = Duration::from_secs(300);

/// CLI binary names configured on the host, passed into [`RemoteServer`].
#[derive(Debug, Clone)]
pub struct RemoteBins {
    pub agy: String,
    pub claude: String,
    pub codex: String,
    pub kimi: String,
    pub micro: String,
    pub ollama: String,
    pub coder: String,
}

impl Default for RemoteBins {
    fn default() -> Self {
        Self {
            agy: "agy".to_owned(),
            claude: "claude".to_owned(),
            codex: "codex".to_owned(),
            kimi: kimi_bin(),
            micro: "micro".to_owned(),
            ollama: "ollama".to_owned(),
            coder: if cfg!(windows) { "coder.cmd" } else { "coder" }.to_owned(),
        }
    }
}

/// Kimi Code's binary: `$KIMI_BIN` or `kimi` (`config.kimiBin` of Orbit's bridge).
fn kimi_bin() -> String {
    std::env::var("KIMI_BIN").ok().filter(|b| !b.trim().is_empty()).unwrap_or_else(|| "kimi".to_owned())
}

/// Shared cache for `collect_version_info` (matches `cachedVersionInfo` / `cachedVersionAt`).
#[derive(Clone, Default)]
pub struct VersionCache {
    inner: Arc<Mutex<Option<(Instant, Value)>>>,
}

impl VersionCache {
    pub async fn cached(&self) -> Option<Value> {
        self.inner.lock().await.as_ref().map(|(_, v)| v.clone())
    }

    async fn fresh(&self) -> Option<Value> {
        let guard = self.inner.lock().await;
        let (at, val) = guard.as_ref()?;
        (at.elapsed() < VERSION_CACHE_TTL).then(|| val.clone())
    }

    async fn store(&self, val: Value) {
        *self.inner.lock().await = Some((Instant::now(), val));
    }
}

/// Persists the terminal-log toggle via `crate::terminal_log` and returns `logs:terminal_state`.
pub fn set_terminal_log(enabled: bool) -> Value {
    crate::terminal_log::set_enabled(enabled);
    let _ = crate::event_log::append(
        "remote",
        if enabled { "terminal log on" } else { "terminal log off" },
    );
    json!({
        "type": "logs:terminal_state",
        "terminalLogEnabled": crate::terminal_log::enabled(),
    })
}

/// Strips ANSI CSI, OSC, and 2-byte escape sequences and normalizes bare `\r` to `\n`,
/// matching `terminalLog` in `agy-pocket/bridge/server.mjs`.
pub fn strip_terminal_escapes(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'[' => {
                    // CSI: ESC [ [0-9;?]* [ -/]* [@-~]
                    i += 2;
                    while i < bytes.len() && !(0x40..=0x7E).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                    continue;
                }
                b']' => {
                    // OSC: ESC ] ... (BEL | ESC \)
                    i += 2;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                b'(' | b')' => {
                    i = (i + 3).min(bytes.len());
                    continue;
                }
                b'=' | b'>' | b'7' | b'8' | b'D' | b'E' | b'H' | b'M' => {
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        if bytes[i] == b'\r' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                out.push('\r');
                out.push('\n');
                i += 2;
            } else {
                out.push('\n');
                i += 1;
            }
            continue;
        }
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Reads the trailing `max_bytes` of a UTF-8 file, aligning to a char boundary.
pub fn read_tail(path: &Path, max_bytes: usize) -> String {
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let start = bytes.len().saturating_sub(max_bytes);
    let mut slice = &bytes[start..];
    // If we cut in the middle of a multi-byte UTF-8 sequence, skip continuation bytes (10xxxxxx).
    while let Some(&first) = slice.first() {
        if (first & 0xC0) == 0x80 {
            slice = &slice[1..];
        } else {
            break;
        }
    }
    String::from_utf8_lossy(slice).into_owned()
}

/// Builds the `logs:content` response matching `agy-pocket/bridge/server.mjs`.
pub fn read_logs(version_info: Option<&Value>) -> Value {
    let events_path = crate::event_log::path().unwrap_or_default();
    let state_dir = crate::state_dir().unwrap_or_default();
    read_logs_from(&events_path, &state_dir, crate::terminal_log::enabled(), version_info)
}

fn read_logs_from(
    events_path: &Path,
    state_dir: &Path,
    terminal_enabled: bool,
    version_info: Option<&Value>,
) -> Value {
    json!({
        "type": "logs:content",
        "path": events_path.to_string_lossy(),
        "text": read_tail(events_path, BRIDGE_LOG_MAX),
        "terminal": crate::terminal_log::read(state_dir),
        "crashes": crate::crash::read(state_dir),
        "terminalLogEnabled": terminal_enabled,
        "versionInfo": version_info.cloned().unwrap_or(Value::Null),
    })
}

/// Extracts a semver-like version token (or cleaned first line up to 48 chars),
/// ported 1:1 from `extractVersionString` in `agy-pocket/bridge/server.mjs`.
pub fn extract_version_string(raw: &str) -> Option<String> {
    let clean = strip_terminal_escapes(raw);
    let clean = clean.trim();
    if clean.is_empty() {
        return None;
    }
    if let Some(semver) = find_semver(clean) {
        return Some(semver);
    }
    let first_line = clean.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(first_line.chars().take(48).collect())
}

fn find_semver(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut i = 0;
    while i < bytes.len() {
        let at_boundary = i == 0 || !is_word(bytes[i - 1]);
        if at_boundary {
            let mut start = i;
            if bytes[start] == b'v' && start + 1 < bytes.len() && bytes[start + 1].is_ascii_digit() {
                start += 1;
            }
            if start < bytes.len() && bytes[start].is_ascii_digit() {
                let mut j = start;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'.' && j + 1 < bytes.len() && bytes[j + 1].is_ascii_digit() {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        j += 1;
                    }
                    // Optional .patch
                    if j < bytes.len() && bytes[j] == b'.' && j + 1 < bytes.len() && bytes[j + 1].is_ascii_digit() {
                        j += 1;
                        while j < bytes.len() && bytes[j].is_ascii_digit() {
                            j += 1;
                        }
                    }
                    // Optional -prerelease
                    if j < bytes.len() && bytes[j] == b'-' {
                        let dash = j;
                        j += 1;
                        while j < bytes.len()
                            && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'.' || bytes[j] == b'-')
                        {
                            j += 1;
                        }
                        if j == dash + 1 {
                            j = dash;
                        }
                    }
                    let end_boundary = j == bytes.len() || !is_word(bytes[j]);
                    if end_boundary {
                        return Some(text[start..j].to_owned());
                    }
                }
            }
        }
        i += 1;
    }
    None
}

async fn probe_cli_version(bin: &str, args: &[&str], timeout: Duration) -> (bool, String, String) {
    let resolved = find_on_path(bin);
    let Some(path) = resolved else {
        return (false, String::new(), String::new());
    };
    let path_str = path.to_string_lossy().into_owned();
    let mut cmd = build_probe_command(&path_str, args);
    cmd.kill_on_drop(true).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000);

    let Ok(child) = cmd.spawn() else {
        return (false, String::new(), String::new());
    };
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            (out.status.success(), stdout, stderr)
        }
        _ => (false, String::new(), String::new()),
    }
}

fn build_probe_command(bin: &str, args: &[&str]) -> tokio::process::Command {
    #[cfg(target_os = "windows")]
    {
        let lower = bin.to_ascii_lowercase();
        if lower.ends_with(".cmd") || lower.ends_with(".bat") {
            let mut cmd = tokio::process::Command::new("cmd");
            cmd.arg("/C").arg(bin).args(args);
            return cmd;
        }
    }
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(args);
    cmd
}

/// Probes installed agent/editor CLI versions concurrently, matching `collectVersionInfo`
/// in `agy-pocket/bridge/server.mjs`.
pub async fn collect_version_info(bins: &RemoteBins, force: bool, cache: &VersionCache) -> Value {
    if !force && let Some(cached) = cache.fresh().await {
        return cached;
    }

    let (agy, claude, codex, kimi, micro, ollama, coder) = tokio::join!(
        probe_cli_version(&bins.agy, &["--version"], Duration::from_secs(10)),
        probe_cli_version(&bins.claude, &["--version"], Duration::from_secs(10)),
        probe_cli_version(&bins.codex, &["--version"], Duration::from_secs(10)),
        probe_cli_version(&bins.kimi, &["--version"], Duration::from_secs(10)),
        probe_cli_version(&bins.micro, &["--version"], Duration::from_secs(8)),
        probe_cli_version(&bins.ollama, &["--version"], Duration::from_secs(3)),
        probe_cli_version(&bins.coder, &["--version"], Duration::from_secs(3)),
    );

    let version_of = |(ok, stdout, stderr): &(bool, String, String)| -> Option<String> {
        if !*ok {
            return None;
        }
        let src = if !stdout.is_empty() { stdout } else { stderr };
        extract_version_string(src)
    };

    let agy_ver = version_of(&agy);
    let agy_installed = agy.0 || find_on_path(&bins.agy).is_some();
    let claude_ver = version_of(&claude);
    let claude_installed = claude.0 || find_on_path(&bins.claude).is_some();
    let codex_ver = version_of(&codex);
    let codex_installed = codex.0 || find_on_path(&bins.codex).is_some();
    let kimi_ver = version_of(&kimi);
    let kimi_installed = kimi.0 || find_on_path(&bins.kimi).is_some();
    let micro_ver = version_of(&micro);

    let mut local_parts = Vec::new();
    if ollama.0 {
        let ov = version_of(&ollama);
        local_parts.push(ov.map_or_else(|| "ollama".to_owned(), |v| format!("ollama {v}")));
    }
    if coder.0 {
        let cv = version_of(&coder);
        local_parts.push(cv.map_or_else(|| "coder".to_owned(), |v| format!("coder {v}")));
    }
    let local_installed = !local_parts.is_empty();
    let local_ver = (!local_parts.is_empty()).then(|| local_parts.join(" · "));

    let platform = if cfg!(target_os = "windows") { "win32" } else { std::env::consts::OS };
    let info = json!({
        "bridgeVersion": env!("CARGO_PKG_VERSION"),
        "bridgeCompat": crate::PEER_COMPAT,
        "bridgeBuildTag": format!("acrux-{}", env!("CARGO_PKG_VERSION")),
        "hostKind": "pc",
        "nodeVersion": Value::Null,
        "termuxVersion": Value::Null,
        "termuxSetupVersion": format!("{platform}/{}", std::env::consts::ARCH),
        "agents": {
            "agy": { "installed": agy_installed, "version": agy_ver },
            "claude": { "installed": claude_installed, "version": claude_ver },
            "codex": { "installed": codex_installed, "version": codex_ver },
            "kimi": { "installed": kimi_installed, "version": kimi_ver },
            "local": { "installed": local_installed, "version": local_ver },
        },
        "editors": {
            "micro": micro_ver,
        },
    });
    cache.store(info.clone()).await;
    info
}

/// Converts Acrux's [`LimitsSnapshot`] into the exact camelCase JSON expected by Orbit
/// (`usage:limits` in `agy-pocket/bridge/server.mjs`).
pub fn limits_to_bridge_json(snap: &LimitsSnapshot) -> Value {
    json!({
        "agy": agent_limits_to_json(&snap.agy),
        "claude": agent_limits_to_json(&snap.claude),
        "codex": agent_limits_to_json(&snap.codex),
        "kimi": agent_limits_to_json(&snap.kimi),
        "local": {
            "pct5h": snap.local.pct_5h.unwrap_or(0.0),
            "pct7d": snap.local.pct_7d.unwrap_or(0.0),
            "exact": true,
            "exact5h": true,
            "exact7d": true,
            "noLimits": true,
            "limitHit": false,
        },
        "updatedAt": snap.updated_at,
    })
}

fn agent_limits_to_json(lim: &AgentLimits) -> Value {
    json!({
        "pct5h": lim.pct_5h,
        "pct7d": lim.pct_7d,
        "tokens5h": lim.tokens_5h,
        "tokens7d": lim.tokens_7d,
        "exact": lim.exact,
        "exact5h": lim.is_5h_exact(),
        "exact7d": lim.is_7d_exact(),
        "calibrated": lim.calibrated,
        "resets5hAt": lim.resets_5h_at,
        "resets7dAt": lim.resets_7d_at,
        "limitHit": lim.limit_hit,
        "limitResetsAt": lim.limit_resets_at,
        "limitMessage": lim.limit_message.as_deref().unwrap_or(""),
    })
}

/// The reverse of [`agent_limits_to_json`], for a peer tab.
pub(super) fn agent_limits_from_json(v: &Value) -> AgentLimits {
    let flag = |key: &str| v[key].as_bool().unwrap_or(false);
    AgentLimits {
        pct_5h: v["pct5h"].as_f64(),
        pct_7d: v["pct7d"].as_f64(),
        tokens_5h: v["tokens5h"].as_u64().unwrap_or(0),
        tokens_7d: v["tokens7d"].as_u64().unwrap_or(0),
        exact: flag("exact"),
        exact_5h: v["exact5h"].as_bool(),
        exact_7d: v["exact7d"].as_bool(),
        calibrated: flag("calibrated"),
        resets_5h_at: v["resets5hAt"].as_f64(),
        resets_7d_at: v["resets7dAt"].as_f64(),
        limit_hit: flag("limitHit"),
        limit_resets_at: v["limitResetsAt"].as_f64(),
        limit_message: v["limitMessage"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
        no_limits: flag("noLimits"),
        no_5h: flag("no5h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_semver_and_falls_back_to_first_line() {
        assert_eq!(extract_version_string("v2.1.45 (Claude Code)").as_deref(), Some("2.1.45"));
        assert_eq!(extract_version_string("\x1b[32magy 0.14.2-beta.1\x1b[0m\nmore").as_deref(), Some("0.14.2-beta.1"));
        assert_eq!(extract_version_string("ollama version is 0.5").as_deref(), Some("0.5"));
        assert_eq!(extract_version_string("custom build name\nline two").as_deref(), Some("custom build name"));
        assert_eq!(extract_version_string("   \n  "), None);
    }

    #[test]
    fn strips_ansi_and_normalizes_carriage_returns() {
        let raw = "\x1b[31mhello\x1b[0m \x1b]0;title\x07world\rline2\r\nline3";
        assert_eq!(strip_terminal_escapes(raw), "hello world\nline2\r\nline3");
    }

    #[test]
    fn reads_logs_tail_and_terminal_log_safely() {
        let dir = tempfile::tempdir().unwrap();
        let events = dir.path().join("events.log");
        let term = dir.path().join("terminal.log");
        fs::write(&events, "line 1\nline 2\n").unwrap();
        fs::write(&term, "prompt> ok\n").unwrap();
        let version = json!({ "bridgeVersion": "1.0.0" });
        let out = read_logs_from(&events, dir.path(), true, Some(&version));
        assert_eq!(out["type"], "logs:content");
        assert_eq!(out["text"], "line 1\nline 2\n");
        assert_eq!(out["terminal"], "prompt> ok\n");
        assert_eq!(out["crashes"], "");
        assert_eq!(out["terminalLogEnabled"], true);
        assert_eq!(out["versionInfo"]["bridgeVersion"], "1.0.0");

        // Multi-byte UTF-8 truncation does not panic or emit leading garbage.
        let utf8 = dir.path().join("utf8.log");
        fs::write(&utf8, "αβγδε").unwrap();
        let tail = read_tail(&utf8, 3);
        assert!(tail.ends_with('ε'));
    }

    #[test]
    fn formats_usage_limits_in_camel_case() {
        let mut snap = LimitsSnapshot::default();
        snap.agy.pct_5h = Some(0.42);
        snap.agy.tokens_5h = 1234;
        snap.agy.exact = true;
        snap.agy.exact_5h = Some(true);
        snap.claude.limit_hit = true;
        snap.claude.limit_message = Some("5h limit".to_owned());
        snap.updated_at = 1_700_000_000_000.0;

        let out = limits_to_bridge_json(&snap);
        assert_eq!(out["agy"]["pct5h"], 0.42);
        assert_eq!(out["agy"]["tokens5h"], 1234);
        assert_eq!(out["agy"]["exact5h"], true);
        assert_eq!(out["claude"]["limitHit"], true);
        assert_eq!(out["claude"]["limitMessage"], "5h limit");
        assert_eq!(out["local"]["noLimits"], true);
        assert_eq!(out["updatedAt"], 1_700_000_000_000.0);
    }

    #[tokio::test]
    async fn version_cache_returns_cached_without_force() {
        let cache = VersionCache::default();
        let sentinel = json!({ "bridgeVersion": "cached" });
        cache.store(sentinel.clone()).await;
        let got = collect_version_info(&RemoteBins::default(), false, &cache).await;
        assert_eq!(got, sentinel);
    }
}
