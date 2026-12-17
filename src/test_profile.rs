//! Run just the calling test with a private environment, without mutating the
//! environment of any concurrent test or using unsafe set_var.
use std::process::Command;

pub fn isolated(configure: impl FnOnce(&mut Command, &std::path::Path)) -> bool {
    let current = std::thread::current();
    let name = current.name().expect("named test thread");
    if std::env::var("ACRUX_TEST_CHILD").as_deref() == Ok(name) {
        return false;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", name, "--test-threads=1", "--nocapture"])
        .env("ACRUX_TEST_CHILD", name)
        .env("ACRUX_TEST_HOME", home)
        .env("APPDATA", home.join("config"))
        .env("LOCALAPPDATA", home.join("state"))
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("TMPDIR", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
        .env("CODEX_HOME", home.join(".codex"));
    configure(&mut cmd, home);
    let output = cmd.output().expect("start isolated test");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{name}: {stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    true
}
