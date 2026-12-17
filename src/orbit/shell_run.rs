//! `!cmd`, `/run cmd` and `/sh cmd` in the composer: runs a shell command in the session's folder
//! and shows its output in the conversation, without the agent (Orbit mobile's `run_bridge_cmd`
//! and the bridge's `runCapturedCommand`). The command runs in its own task, so the tab stays
//! usable; the result comes back as [`AcpEvent::ShellFinished`].

use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::mpsc;

use super::acp::AcpEvent;
use super::remote::link::PeerLink;
use super::state::{AppState, StreamItem};

/// The bridge's limits: how long a command may run, and how much of its output is kept (the end).
const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_STDOUT: usize = 32_000;
const MAX_STDERR: usize = 16_000;

/// The reply's text while the command runs.
const RUNNING: &str = "*Running…*";
pub const USAGE: &str = "Usage: /run <command> or !<command>";

/// A command whose output is still to come, and the conversation items that show it.
#[derive(Debug, Clone)]
pub struct ShellRun {
    id: u64,
    /// The reply in [`AppState::items`], right after the typed line.
    reply: usize,
    line: String,
}

/// The command in a composer line (empty without one); `None`: not a shell line.
pub fn parse(line: &str) -> Option<&str> {
    let line = line.trim();
    if let Some(command) = line.strip_prefix('!') {
        return Some(command.trim());
    }
    let (head, command) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    matches!(head, "/run" | "/sh").then(|| command.trim())
}

/// Shows `line` in the conversation and runs `command` in the background.
pub fn start(line: &str, command: &str, state: &mut AppState, tx: &mpsc::UnboundedSender<AcpEvent>) {
    if command.is_empty() {
        state.set_toast(USAGE);
        return;
    }
    // A peer tab's command runs where its conversation is, never here.
    let peer = state.remote_peer.then(|| state.peer_link.clone());
    if matches!(peer, Some(None)) {
        state.set_toast("The linked computer is disconnected");
        return;
    }
    let id = push(line, state);
    let (command, cwd, tx) = (command.to_owned(), state.cwd.clone(), tx.clone());
    tokio::spawn(async move {
        let markdown = match peer.flatten() {
            Some(link) => run_on(&link, &command, &cwd).await,
            None => run(&command, &cwd, TIMEOUT).await,
        };
        let _ = tx.send(AcpEvent::ShellFinished { id, markdown });
    });
}

fn push(line: &str, state: &mut AppState) -> u64 {
    // What the agent still has to say goes into a new reply below.
    if let Some(StreamItem::Assistant { streaming, .. }) = state.items.last_mut() {
        *streaming = false;
    }
    state.items.push(StreamItem::User {
        text: line.to_owned(),
        timestamp: chrono::Local::now().format("%H:%M").to_string(),
        delivered: true,
    });
    let reply = state.items.len();
    state.items.push(StreamItem::Assistant {
        thought: String::new().into(),
        thought_expanded: false,
        thought_seconds: None,
        markdown: RUNNING.to_owned().into(),
        streaming: false,
        elapsed_secs: None,
    });
    state.stream_auto_follow = true;
    state.shell_seq += 1;
    let id = state.shell_seq;
    state.shell_runs.push(ShellRun { id, reply, line: line.to_owned() });
    id
}

/// Puts a command's output in its reply. Dropped when the conversation was cleared or replaced.
pub fn finish(state: &mut AppState, id: u64, output: String) {
    let Some(at) = state.shell_runs.iter().position(|run| run.id == id) else { return };
    let run = state.shell_runs.remove(at);
    let asked = run.reply.checked_sub(1).and_then(|i| state.items.get(i));
    if !matches!(asked, Some(StreamItem::User { text, .. }) if *text == run.line) {
        return;
    }
    if let Some(StreamItem::Assistant { markdown, .. }) = state.items.get_mut(run.reply)
        && markdown.as_str() == RUNNING
    {
        *markdown = output.into();
    }
}

fn shell(command: &str) -> Command {
    let mut cmd;
    #[cfg(windows)]
    {
        cmd = Command::new("powershell.exe");
        // Windows PowerShell writes to a pipe in the OEM code page unless told otherwise.
        let script = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; {command}");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    {
        cmd = Command::new("bash");
        cmd.args(["-lc", command]);
    }
    cmd
}

/// Runs `command` in `cwd` and returns the reply: its output and exit code, as in Orbit mobile.
async fn run(command: &str, cwd: &str, timeout: Duration) -> String {
    let started = Instant::now();
    let (output, exit) = capture(shell(command), std::path::Path::new(cwd), timeout).await;
    reply(&output, exit, started.elapsed().as_millis())
}

pub(crate) async fn capture(mut cmd: Command, cwd: &std::path::Path, timeout: Duration) -> (String, i32) {
    if cwd.is_dir() {
        cmd.current_dir(cwd);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => return (format!("Couldn't start the shell: {error}"), 1),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let finished = tokio::time::timeout(timeout, async {
        tokio::join!(read_tail(stdout, &mut out, MAX_STDOUT), read_tail(stderr, &mut err, MAX_STDERR));
        child.wait().await
    })
    .await;
    let mut parts = vec![plain(&out), plain(&err)];
    let exit = match finished {
        Ok(Ok(status)) => status.code().unwrap_or(1),
        Ok(Err(error)) => {
            parts.push(error.to_string());
            1
        }
        Err(_) => {
            let _ = child.kill().await;
            parts.push(format!("[Timed out after {}s]", timeout.as_secs()));
            124
        }
    };
    parts.retain(|part| !part.is_empty());
    (parts.join("\n"), exit)
}

/// [`run`] on the linked computer (`cmd:exec`).
async fn run_on(link: &PeerLink, command: &str, cwd: &str) -> String {
    let message = json!({ "type": "cmd:exec", "kind": "shell", "command": command, "cwd": cwd });
    match link.call(message).await {
        Ok(answer) => {
            let result = &answer["result"];
            let mut parts = ["stdout", "stderr"].map(|key| plain(result[key].as_str().unwrap_or_default().as_bytes())).to_vec();
            parts.retain(|part| !part.is_empty());
            let exit = result["exitCode"].as_i64().unwrap_or(1) as i32;
            reply(&parts.join("\n"), exit, u128::from(result["durationMs"].as_u64().unwrap_or(0)))
        }
        Err(error) => error,
    }
}

/// Reads `pipe` to its end, keeping the last `keep` bytes in `into` (also when cancelled).
pub(super) async fn read_tail(pipe: Option<impl AsyncRead + Unpin>, into: &mut Vec<u8>, keep: usize) {
    let Some(mut pipe) = pipe else { return };
    let mut chunk = [0u8; 8192];
    while let Ok(n @ 1..) = pipe.read(&mut chunk).await {
        into.extend_from_slice(&chunk[..n]);
        if into.len() > keep {
            into.drain(..into.len() - keep);
        }
    }
}

/// The output as text, without terminal escape sequences (colours, cursor moves).
fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: parameters up to a final byte.
                Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                // OSC: up to BEL or ESC \.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' if chars.peek() == Some(&'\n') => {}
            c => out.push(c),
        }
    }
    out.trim_matches(['\r', '\n']).trim_end().to_owned()
}

fn reply(output: &str, exit: i32, ms: u128) -> String {
    if output.trim().is_empty() {
        return format!("*Completed with exit {exit} (no output) · {ms}ms*");
    }
    // A fence longer than any in the output.
    let longest = output.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{output}\n{fence}\n\n*Exit {exit} · {ms}ms*")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn markdown(state: &AppState, i: usize) -> &str {
        match &state.items[i] {
            StreamItem::Assistant { markdown, .. } => markdown,
            other => panic!("not a reply: {other:?}"),
        }
    }

    #[test]
    fn shell_lines_are_told_from_prompts_and_other_commands() {
        assert_eq!(parse("!git status"), Some("git status"));
        assert_eq!(parse(" ! ls  -la "), Some("ls  -la"));
        assert_eq!(parse("/run ls"), Some("ls"));
        assert_eq!(parse("/sh\tls"), Some("ls"));
        assert_eq!(parse("/run"), Some(""));
        assert_eq!(parse("/runner x"), None);
        assert_eq!(parse("/shell"), None);
        assert_eq!(parse("run ls!"), None);
    }

    #[test]
    fn output_is_plain_text_in_a_fence_that_holds() {
        assert_eq!(plain(b"\x1b[31mred\x1b[0m\r\n\x1b]0;title\x07ok\r\n"), "red\nok");
        assert_eq!(reply("a", 0, 5), "```text\na\n```\n\n*Exit 0 · 5ms*");
        assert!(reply("```\nx\n```", 0, 5).starts_with("````text\n"));
        assert_eq!(reply("", 3, 5), "*Completed with exit 3 (no output) · 5ms*");
    }

    #[test]
    fn each_result_goes_to_its_own_line_and_not_into_a_cleared_conversation() {
        let mut state = AppState::new(String::new(), Default::default());
        let first = push("!a", &mut state);
        let second = push("!b", &mut state);
        // The agent answers in between: below, not in a command's output.
        state.handle_acp_event(AcpEvent::AgentMessageChunk("hi".into()));
        finish(&mut state, second, "B".into());
        finish(&mut state, first, "A".into());
        assert_eq!((markdown(&state, 1), markdown(&state, 3), markdown(&state, 4)), ("A", "B", "hi"));

        let late = push("!c", &mut state);
        state.items.clear();
        state.push_user_message("new".into());
        state.handle_acp_event(AcpEvent::AgentMessageChunk("reply".into()));
        finish(&mut state, late, "C".into());
        assert_eq!(markdown(&state, 1), "reply");
        assert!(state.shell_runs.is_empty());
    }

    #[tokio::test]
    async fn commands_report_output_exit_code_folder_and_timeout() {
        let dir = std::env::temp_dir();
        let dir = dir.to_str().unwrap();
        let out = run("echo 'zażółć'; exit 3", dir, TIMEOUT).await;
        assert!(out.contains("\nzażółć\n") && out.contains("*Exit 3 · "), "{out}");
        let (slow, long) = if cfg!(windows) { ("echo early; Start-Sleep 30", 8) } else { ("echo early; sleep 30", 2) };
        let out = run(slow, dir, Duration::from_secs(long)).await;
        assert!(out.contains("early") && out.contains("[Timed out after") && out.contains("*Exit 124"), "{out}");
    }
}
