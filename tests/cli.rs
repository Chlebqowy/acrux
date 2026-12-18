#[cfg(target_os = "linux")]
#[test]
fn descriptor_pressure_fails_before_window_creation() {
    let home = tempfile::tempdir().unwrap();
    let output = std::process::Command::new("/bin/sh")
        .args(["-c", "ulimit -n 16 && exec \"$1\"", "startup-test", env!("CARGO_BIN_EXE_acrux-ai")])
        .env_clear()
        .env("HOME", home.path())
        .env("ACRUX_DEMO", "empty")
        .current_dir(home.path())
        .output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("ulimit -n"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn config_accepts_non_utf8_paths() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::process::Command;

    let output = Command::new(env!("CARGO_BIN_EXE_acrux-ai"))
        .arg("--config")
        .arg(OsStr::from_bytes(b"config-\xff.ron"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}
