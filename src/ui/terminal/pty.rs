//! Local PTY backend for the desktop terminal tab (`portable-pty`).
//!
//! Launches the user's own default shell with no custom rice, prompt injection, or rc overrides.
//! On Android preview builds, PTY spawning is stubbed out cleanly.

/// Messages from the background PTY reader thread to the UI thread.
pub enum PtyMsg {
    Output(Vec<u8>),
    Exited(Option<i32>),
}

/// Picks the user's default shell program without any custom rice or profile overrides.
pub fn default_shell() -> String {
    #[cfg(windows)]
    {
        if command_in_path("pwsh.exe") {
            return "pwsh.exe".to_owned();
        }
        if command_in_path("powershell.exe") {
            return "powershell.exe".to_owned();
        }
        std::env::var("COMSPEC").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "cmd.exe".to_owned())
    }
    #[cfg(not(windows))]
    {
        std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty() && std::path::Path::new(s).exists())
            .unwrap_or_else(|| "/bin/sh".to_owned())
    }
}

/// Short display name for a shell executable path (e.g. `pwsh`, `zsh`, `bash`).
pub fn shell_short_name(program: &str) -> String {
    let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
    base.strip_suffix(".exe").or_else(|| base.strip_suffix(".EXE")).unwrap_or(base).to_owned()
}

#[cfg(windows)]
fn command_in_path(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&path).any(|dir| dir.join(name).is_file())
}

#[cfg(not(target_os = "android"))]
mod desktop {
    use std::io::{Read, Write};
    use std::path::Path;
    use std::sync::{Arc, Mutex, mpsc};

    use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

    use super::{PtyMsg, default_shell, shell_short_name};

    pub struct LocalPty {
        master: Mutex<Box<dyn MasterPty + Send>>,
        writer: Mutex<Box<dyn Write + Send>>,
        child: Mutex<Box<dyn Child + Send + Sync>>,
        rx: mpsc::Receiver<PtyMsg>,
        shell: String,
    }

    impl LocalPty {
        pub fn spawn(
            cols: u16,
            rows: u16,
            cwd: Option<&str>,
            wake: Arc<dyn Fn() + Send + Sync>,
        ) -> Result<Self, String> {
            let pty_system = native_pty_system();
            let size = PtySize { rows, cols, pixel_width: 0, pixel_height: 0 };
            let pair = pty_system.openpty(size).map_err(|e| format!("Failed to open PTY: {e}"))?;

            let program = default_shell();
            let shell = shell_short_name(&program);
            let mut cmd = CommandBuilder::new(&program);
            if let Some(dir) = cwd.filter(|d| !d.is_empty() && Path::new(d).is_dir()) {
                cmd.cwd(dir);
            } else if let Some(home) = dirs::home_dir() {
                cmd.cwd(home);
            }
            // Standard terminal capabilities only; no custom prompt/rc/rice overrides.
            cmd.env("TERM", "xterm-256color");
            cmd.env("COLORTERM", "truecolor");

            let child = pair.slave.spawn_command(cmd).map_err(|e| format!("Failed to start {shell}: {e}"))?;
            // Drop the slave handle in the parent so EOF propagates when the child exits.
            drop(pair.slave);

            let mut reader = pair.master.try_clone_reader().map_err(|e| format!("Failed to read PTY: {e}"))?;
            let writer = pair.master.take_writer().map_err(|e| format!("Failed to write PTY: {e}"))?;

            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name(format!("acrux-pty-{shell}"))
                .spawn(move || {
                    let mut buf = [0u8; 4096];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                if tx.send(PtyMsg::Output(buf[..n].to_vec())).is_err() {
                                    break;
                                }
                                wake();
                            }
                            Err(_) => break,
                        }
                    }
                    let _ = tx.send(PtyMsg::Exited(None));
                    wake();
                })
                .map_err(|e| format!("Failed to start PTY reader: {e}"))?;

            Ok(Self {
                master: Mutex::new(pair.master),
                writer: Mutex::new(writer),
                child: Mutex::new(child),
                rx,
                shell,
            })
        }

        pub fn shell_name(&self) -> &str {
            &self.shell
        }

        pub fn poll(&self) -> Vec<PtyMsg> {
            let mut out = Vec::new();
            while let Ok(msg) = self.rx.try_recv() {
                match msg {
                    PtyMsg::Exited(_) => {
                        let code = self
                            .child
                            .lock()
                            .ok()
                            .and_then(|mut c| c.try_wait().ok().flatten())
                            .map(|s| s.exit_code() as i32);
                        out.push(PtyMsg::Exited(code));
                    }
                    other => out.push(other),
                }
            }
            out
        }

        pub fn write(&self, data: &str) {
            if data.is_empty() {
                return;
            }
            if let Ok(mut w) = self.writer.lock() {
                let _ = w.write_all(data.as_bytes());
                let _ = w.flush();
            }
        }

        pub fn resize(&self, cols: u16, rows: u16) {
            if let Ok(m) = self.master.lock() {
                let _ = m.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
            }
        }
    }

    impl Drop for LocalPty {
        fn drop(&mut self) {
            if let Ok(mut child) = self.child.lock() {
                let _ = child.kill();
                let _ = child.try_wait();
            }
        }
    }
}

#[cfg(target_os = "android")]
mod desktop {
    use std::sync::Arc;

    use super::PtyMsg;

    pub struct LocalPty;

    impl LocalPty {
        pub fn spawn(
            _cols: u16,
            _rows: u16,
            _cwd: Option<&str>,
            _wake: Arc<dyn Fn() + Send + Sync>,
        ) -> Result<Self, String> {
            Err("Local terminal is not available on Android preview.".to_owned())
        }

        pub fn shell_name(&self) -> &str {
            "shell"
        }

        pub fn poll(&self) -> Vec<PtyMsg> {
            Vec::new()
        }

        pub fn write(&self, _data: &str) {}

        pub fn resize(&self, _cols: u16, _rows: u16) {}
    }
}

pub use desktop::LocalPty;
