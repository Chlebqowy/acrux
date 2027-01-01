//! Desktop adapter for the shared native-session registry.
pub fn viewer() -> &'static str {
    static APP: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    APP.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem()?.to_str().map(str::to_owned))
            .filter(|s| s.starts_with("meissa"))
            .map_or_else(|| "acrux".into(), |_| "meissa".into())
    })
}

pub fn listed(key: &str, title: &str) -> bool {
    if !cfg!(test) {
        if let Err(error) = acrux_core::register(key, "tui", title) {
            eprintln!("Cannot index session: {error}");
        }
    }
    acrux_core::visible(key, viewer())
}

use std::ffi::OsStr;
use tokio::process::Command;
pub fn claude(claude_bin: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(claude_bin);
    cmd.args([
        "-p",
        "--verbose",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--include-partial-messages",
        "--permission-prompts",
        "host",
        "--replay-user-messages",
    ]);
    cmd
}
pub fn codex(bin: impl AsRef<OsStr>, sandbox: &str) -> Command {
    let mut cmd = Command::new(bin);
    cmd.args(["exec", "--sandbox", sandbox]);
    cmd
}
#[test]
fn command_prefixes() {
    let cmd = codex("codex", "read-only");
    assert_eq!(cmd.as_std().get_args().collect::<Vec<_>>(), ["exec", "--sandbox", "read-only"]);
    assert!(claude("claude").as_std().get_args().any(|a| a == "stream-json"));
}
