//! What Settings asks of the computer itself, per platform: a terminal window for commands the
//! user has to answer (agent installs and sign-ins), and the system's UI font.

use std::path::PathBuf;
use std::process::Command;
#[cfg(not(windows))]
use std::process::Stdio;

use crate::orbit::backend::BackendKind;

/// Orbit, the mobile sibling (Acrux is desktop only).
pub const ORBIT_URL: &str = "https://chlebqowy.github.io/orbit/";

/// Installing or updating an agent.
pub fn install_command(kind: BackendKind, update: bool) -> Option<&'static str> {
    match kind {
        BackendKind::Claude => Some("npm install -g @anthropic-ai/claude-code@latest"),
        BackendKind::Codex => Some("npm install -g @openai/codex@latest"),
        BackendKind::Agy if cfg!(windows) => Some(
            r#"powershell -NoProfile -Command "$p = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString() + '.cmd'); try { Invoke-WebRequest 'https://antigravity.google/cli/install.cmd' -OutFile $p -ErrorAction Stop; & $p } finally { Remove-Item -LiteralPath $p -ErrorAction SilentlyContinue }""#,
        ),
        BackendKind::Agy if cfg!(any(target_os = "linux", target_os = "macos")) => {
            Some("curl -fsSL https://antigravity.google/cli/install.sh | bash")
        }
        BackendKind::Local if cfg!(windows) && update => Some("winget upgrade --id Ollama.Ollama -e"),
        BackendKind::Local if cfg!(windows) => Some("winget install --id Ollama.Ollama -e"),
        BackendKind::Local if cfg!(target_os = "linux") => Some("curl -fsSL https://ollama.com/install.sh | sh"),
        BackendKind::Local | BackendKind::Agy => None,
    }
}

pub fn install_page(kind: BackendKind) -> Option<&'static str> {
    match kind {
        BackendKind::Agy => Some("https://antigravity.google/docs/getting-started/?tab=cli"),
        BackendKind::Local if cfg!(target_os = "macos") => Some("https://ollama.com/download/mac"),
        BackendKind::Local => Some("https://ollama.com/download"),
        BackendKind::Claude | BackendKind::Codex => None,
    }
}

/// Signing in to an agent (Orbit Deck's `run_interactive_auth`). Local models need none.
pub fn sign_in_command(kind: BackendKind) -> Option<&'static str> {
    match kind {
        BackendKind::Agy => Some("agy acp --login"),
        BackendKind::Claude => Some("claude auth login"),
        BackendKind::Codex => Some("codex login"),
        BackendKind::Local => None,
    }
}

/// The terminals to try on Linux and the BSDs, with the arguments that go before the command.
#[cfg(not(windows))]
const TERMINALS: [(&str, &[&str]); 12] = [
    ("x-terminal-emulator", &["-e"]),
    ("kitty", &[]),
    ("foot", &[]),
    ("alacritty", &["-e"]),
    ("ghostty", &["-e"]),
    ("wezterm", &["start", "--"]),
    ("ptyxis", &["--"]),
    ("kgx", &["--"]),
    ("gnome-terminal", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("xterm", &["-e"]),
];

/// Runs `command` (one of the constants above, never user text) in a new terminal window that
/// stays open until the user closes it.
#[cfg(windows)]
pub fn run_in_terminal(command: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let mut child = Command::new("cmd.exe")
        .args(["/D", "/K"])
        .raw_arg(command)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map_err(|error| error.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(not(windows))]
pub fn run_in_terminal(command: &str) -> Result<(), String> {
    let spawn = |program: &str, args: &[&str]| {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            // Reap it when it exits, without waiting here.
            .map(|mut child| {
                std::thread::spawn(move || child.wait());
            })
    };
    if cfg!(target_os = "macos") {
        let script = format!("tell application \"Terminal\"\nactivate\ndo script \"{command}\"\nend tell");
        return spawn("osascript", &["-e", &script]).map_err(|e| e.to_string());
    }
    let held = format!("{command}; echo; echo 'Done. Press Enter to close.'; read -r _");
    let chosen = std::env::var("TERMINAL").ok().filter(|t| !t.is_empty());
    let candidates = chosen.iter().map(|t| (t.as_str(), &["-e"][..])).chain(TERMINALS);
    for (program, before) in candidates {
        let args: Vec<&str> = before.iter().copied().chain(["sh", "-c", &held]).collect();
        if spawn(program, &args).is_ok() {
            return Ok(());
        }
    }
    Err("no terminal emulator found (set $TERMINAL)".to_owned())
}

fn font_path() -> Option<PathBuf> {
    if cfg!(windows) {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_owned());
        return Some(PathBuf::from(format!(r"{windir}\Fonts\segoeui.ttf")));
    }
    if cfg!(target_os = "macos") {
        return Some(PathBuf::from("/System/Library/Fonts/SFNS.ttf"));
    }
    if cfg!(target_os = "android") {
        return Some(PathBuf::from("/system/fonts/Roboto-Regular.ttf"));
    }
    let out = Command::new("fc-match").args(["-f", "%{file}", "sans-serif"]).output().ok()?;
    out.status.success().then(|| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

/// The file starts like a TrueType or OpenType font (egui panics on anything else).
fn is_font(bytes: &[u8]) -> bool {
    matches!(bytes.get(..4), Some([0, 1, 0, 0] | b"OTTO" | b"true" | b"ttcf"))
}

/// The system's UI font, if one can be found and read.
pub fn font() -> Option<Vec<u8>> {
    std::fs::read(font_path()?).ok().filter(|bytes| is_font(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_font_files_pass() {
        assert!(is_font(&[0, 1, 0, 0, 9]));
        assert!(is_font(b"OTTO...."));
        assert!(!is_font(b"<html>"));
        assert!(!is_font(b"ab"));
    }

    #[test]
    fn every_hosted_agent_can_sign_in() {
        for kind in [BackendKind::Agy, BackendKind::Claude, BackendKind::Codex] {
            assert!(sign_in_command(kind).is_some());
        }
        assert!(sign_in_command(BackendKind::Local).is_none());
    }
}
