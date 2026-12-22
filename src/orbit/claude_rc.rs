//! Claude Remote Control hosting on this computer: starts, stops and watches one
//! `claude remote-control` process, like the `claude:rc_start|rc_stop|rc_status` handlers of
//! Orbit's bridge (`agy-pocket/bridge/server.mjs`). The session link it prints
//! (`https://claude.ai/code/…`) is picked out of its output for "Join session".

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};

/// What the log keeps, from the end.
const LOG_CHARS: usize = 5000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub running: bool,
    pub url: String,
    pub log: String,
}

#[derive(Default)]
struct Host {
    status: Status,
    child: Option<Child>,
    #[cfg(target_os = "linux")]
    guard: Option<std::os::unix::net::UnixListener>,
    /// Bumped on every start and stop, so output of a replaced process is ignored.
    generation: u64,
}

static HOST: Mutex<Host> = Mutex::new(Host {
    status: Status { running: false, url: String::new(), log: String::new() },
    child: None,
    #[cfg(target_os = "linux")]
    guard: None,
    generation: 0,
});

fn host() -> MutexGuard<'static, Host> {
    HOST.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn status() -> Status {
    host().status.clone()
}

/// Whether `claude` is installed (nothing to start otherwise).
pub fn available() -> bool {
    #[cfg(target_os = "linux")]
    if !super::remote::sandbox::inside() {
        return true; // Only the isolated shell can safely resolve its own PATH.
    }
    crate::orbit::agents::find_on_path("claude").is_some()
}

/// Starts `claude remote-control` in `cwd`, replacing a running one. `wake` is called when
/// the status changes, to redraw.
pub fn start(cwd: &Path, wake: impl Fn() + Send + Sync + Clone + 'static) -> Result<(), String> {
    stop();
    let local = || -> Result<Command,String> {
        let bin = crate::orbit::agents::find_on_path("claude").ok_or("`claude` isn't installed (Settings → Accounts)")?;
        let mut cmd = Command::new(bin);
        cmd.arg("remote-control").current_dir(cwd);
        Ok(cmd)
    };
    #[cfg(target_os = "linux")]
    let (mut cmd,guard) = if super::remote::sandbox::inside() {
        (local()?,None)
    } else {
        let (cmd,lock) = super::remote::sandbox::claude().map_err(|e|e.to_string())?;
        (cmd,Some(lock))
    };
    #[cfg(not(target_os = "linux"))]
    let mut cmd = local()?;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("Failed to launch claude remote-control: {e}"))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let generation = {
        let mut host = host();
        host.generation += 1;
        host.status = Status { running: true, url: String::new(), log: "Starting `claude remote-control`…\n".to_owned() };
        host.child = Some(child);
        #[cfg(target_os = "linux")]
        { host.guard = guard; }
        host.generation
    };
    wake();
    let readers: Vec<_> = [stdout.map(|s| Box::new(s) as Box<dyn Read + Send>), stderr.map(|s| Box::new(s) as Box<dyn Read + Send>)]
        .into_iter()
        .flatten()
        .map(|mut pipe| {
            let wake = wake.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                while let Ok(n) = pipe.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    append(generation, &String::from_utf8_lossy(&buf[..n]));
                    wake();
                }
            })
        })
        .collect();
    std::thread::spawn(move || {
        for reader in readers {
            let _ = reader.join();
        }
        // Both pipes closed: the process exited (or was stopped).
        let mut host = host();
        if host.generation == generation {
            let code = host.child.take().and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
            #[cfg(target_os = "linux")]
            { host.guard = None; }
            host.status.running = false;
            let text = code.map_or("[claude remote-control exited]".to_owned(), |c| format!("[claude remote-control exited with code {c}]"));
            host.status.log = tail(&format!("{}\n{text}\n", host.status.log));
        }
        drop(host);
        wake();
    });
    Ok(())
}

/// The link to join another computer's session, if it is one.
pub fn join_link(link: &str) -> Result<&str, &'static str> {
    let link = link.trim();
    link.starts_with("https://claude.ai/").then_some(link).ok_or("A Remote Control link starts with https://claude.ai/")
}

/// Stops the running process, if any.
pub fn stop() {
    let mut host = host();
    host.generation += 1;
    if let Some(mut child) = host.child.take() {
        kill_tree(&mut child);
    }
    #[cfg(target_os = "linux")]
    { host.guard = None; }
    host.status = Status { running: false, url: String::new(), log: host.status.log.clone() };
}

/// The process and everything it started (`claude` is a launcher on Windows).
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn append(generation: u64, chunk: &str) {
    let mut host = host();
    if host.generation != generation {
        return;
    }
    let clean = strip_ansi(chunk);
    if clean.is_empty() {
        return;
    }
    host.status.log = tail(&format!("{}{clean}", host.status.log));
    if host.status.url.is_empty()
        && let Some(url) = session_url(&host.status.log)
    {
        host.status.url = url;
    }
}

fn tail(text: &str) -> String {
    let skip = text.chars().count().saturating_sub(LOG_CHARS);
    text.chars().skip(skip).collect()
}

/// `text` without CSI escape sequences (colours, cursor moves).
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.next_if_eq(&'[').is_some() {
            for n in chars.by_ref() {
                if ('@'..='~').contains(&n) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The first `https://claude.ai/code…` link in `log` (the bridge accepts nothing else).
pub fn session_url(log: &str) -> Option<String> {
    log.split(|c: char| c.is_whitespace() || "\"'<>)]".contains(c))
        .filter(|word| word.starts_with("https://"))
        .map(|word| word.trim_end_matches(['.', ',', ';', ':']))
        .find(|url| {
            url.strip_prefix("https://claude.ai").is_some_and(|rest| {
                !url.contains('@') && (rest == "/code" || rest.starts_with("/code/") || rest.starts_with("/code?"))
            })
        })
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_claude_code_links() {
        let log = "see https://example.com/code and \x1b[1mhttps://claude.ai/code/abc123?x=1\x1b[0m.";
        assert_eq!(session_url(&strip_ansi(log)).as_deref(), Some("https://claude.ai/code/abc123?x=1"));
        assert_eq!(session_url("https://claude.ai.evil.com/code/x https://claude.ai/settings"), None);
    }

    #[test]
    fn log_keeps_its_end() {
        let text = "x".repeat(LOG_CHARS + 10);
        assert_eq!(tail(&text).len(), LOG_CHARS);
    }
}
