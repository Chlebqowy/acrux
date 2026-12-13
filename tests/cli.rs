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
