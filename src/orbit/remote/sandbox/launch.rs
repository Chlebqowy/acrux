//! Outer PID namespace owns pasta and the inner sandbox. Killing just pasta
//! would leave its worker alive. Never expose the host home, runtime or X sockets.
use super::*;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::process::Command;
use std::process::Stdio;

fn files(cmd: &mut Command) {
    cmd.args([
        "--ro-bind",
        "/usr",
        "/usr",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
        "--tmpfs",
        "/run",
        "--ro-bind",
        "/etc/resolv.conf",
        "/etc/resolv.conf",
    ]);
    for name in ["bin", "sbin", "lib", "lib64"] {
        let path = format!("/{name}");
        if std::path::Path::new(&path).is_symlink() {
            cmd.args(["--symlink", &format!("usr/{name}"), &path]);
        } else {
            cmd.args(["--ro-bind-try", &path, &path]);
        }
    }
    for path in [
        "/etc/ssl/certs",
        "/etc/ca-certificates",
        "/var/lib/ca-certificates",
        "/etc/pki/tls/certs",
        "/etc/hosts",
        "/etc/nsswitch.conf",
        "/etc/alternatives",
    ] {
        cmd.args(["--ro-bind-try", path, path]);
    }
}

pub(super) fn command(
    port: Option<u16>,
    home: &std::path::Path,
    pairing: &std::path::Path,
) -> Result<Command> {
    let me = std::fs::metadata("/proc/self")?;
    for dir in [home, pairing] {
        std::fs::DirBuilder::new().mode(0o700).recursive(true).create(dir)?;
        let meta = dir.symlink_metadata()?;
        anyhow::ensure!(
            meta.is_dir() && meta.uid() == me.uid() && meta.mode() & 0o077 == 0,
            "Insecure isolated data directory"
        );
    }
    #[cfg(test)]
    let (binary, forward) = (
        PathBuf::from("target/debug/acrux-ai").canonicalize()?,
        port.map(|p| format!("127.0.0.1/{p}")),
    );
    #[cfg(not(test))]
    let (binary, forward) = (std::env::current_exe()?, port.map(|p| p.to_string()));
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(if cfg!(test) { Stdio::inherit() } else { Stdio::null() })
        .args(["--unshare-user", "--unshare-pid", "--die-with-parent", "--new-session"]);
    files(&mut cmd);
    cmd.args(["--dev-bind", "/dev/net/tun", "/dev/net/tun", "--ro-bind", "/sys", "/sys"])
        .arg("--ro-bind")
        .arg(binary)
        .arg("/acrux-worker")
        .arg("--bind")
        .arg(home)
        .arg("/home/remote")
        .arg("--bind")
        .arg(pairing)
        .arg("/pairing")
        .args([
            "/usr/bin/pasta",
            "-q",
            "-f",
            "--runas",
            &format!("{}:{}", me.uid(), me.gid()),
            "--config-net",
            "--no-map-gw",
            "-t",
            forward.as_deref().unwrap_or("none"),
            "-u",
            "none",
            "-T",
            "none",
            "-U",
            "none",
            "--",
            "/usr/bin/bwrap",
            "--unshare-pid",
            "--unshare-ipc",
            "--unshare-uts",
            "--cap-drop",
            "ALL",
            "--die-with-parent",
            "--new-session",
            "--clearenv",
        ]);
    files(&mut cmd);
    cmd.args([
        "--ro-bind",
        "/acrux-worker",
        "/acrux-worker",
        "--bind",
        "/home/remote",
        "/home/remote",
        "--bind",
        "/pairing",
        "/pairing",
        "--chdir",
        "/home/remote",
        "--setenv",
        "HOME",
        "/home/remote",
        "--setenv",
        "SHELL",
        "/bin/bash",
        "--setenv",
        "LANG",
        "C.UTF-8",
        "--setenv",
        "PATH",
        "/home/remote/.local/bin:/usr/bin:/bin",
    ]);
    Ok(cmd)
}
