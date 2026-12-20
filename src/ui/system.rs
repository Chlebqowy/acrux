//! What Settings asks of the computer itself, per platform: the official commands that install
//! and sign in to the agents (constants, never user text), and the system's UI font.

use std::path::PathBuf;
use std::process::Command;

use crate::orbit::backend::BackendKind;

/// Naron, the mobile sibling (Acrux is desktop only).
pub const NARON_URL: &str = "https://chlebqowy.github.io/naron/";

/// Installing or updating an agent.
pub fn install_command(kind: BackendKind, update: bool) -> Option<&'static str> {
    match kind {
        BackendKind::Claude => Some("npm install -g @anthropic-ai/claude-code@latest"),
        BackendKind::Codex => Some("npm install -g @openai/codex@latest"),
        BackendKind::Kimi => Some("npm install -g --force @moonshot-ai/kimi-code@latest"),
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
        BackendKind::Kimi => Some("https://platform.moonshot.ai/console/api-keys"),
        BackendKind::Claude | BackendKind::Codex => None,
    }
}

/// Signing in to an agent (Orbit Deck's `run_interactive_auth`). Kimi's is its own TUI's `/login`
/// (opened in a terminal tab, as on mobile); local models need none.
pub fn sign_in_command(kind: BackendKind) -> Option<&'static str> {
    match kind {
        BackendKind::Agy => Some("agy acp --login"),
        BackendKind::Claude => Some("claude auth login"),
        BackendKind::Codex => Some("codex login"),
        BackendKind::Kimi => Some("kimi"),
        BackendKind::Local => None,
    }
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
        for kind in [BackendKind::Agy, BackendKind::Claude, BackendKind::Codex, BackendKind::Kimi] {
            assert!(sign_in_command(kind).is_some());
        }
        assert!(sign_in_command(BackendKind::Local).is_none());
    }
}
