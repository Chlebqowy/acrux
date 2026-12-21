//! Local PTY backend for the desktop terminal tab (`portable-pty`).
//!
//! Launches the user's own default shell with no custom rice, prompt injection, or rc overrides.
//! On Android preview builds, PTY spawning is stubbed out cleanly.

use crate::orbit::backend::BackendKind;

/// Messages from the background PTY reader thread to the UI thread.
pub enum PtyMsg {
    Output(Vec<u8>),
    Exited(Option<i32>),
}

/// An agent TUI or interactive shell for a local terminal tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shell {
    /// PowerShell on Windows, `$SHELL` elsewhere.
    #[default]
    Default,
    Cmd,
    Bash,
    Wsl,
    /// The agent's CLI (Orbit's `tui:<backend>`).
    Agent(BackendKind),
}

impl Shell {
    pub const ALL: [Shell; 8] = [
        Shell::Default,
        Shell::Cmd,
        Shell::Bash,
        Shell::Wsl,
        Shell::Agent(BackendKind::Agy),
        Shell::Agent(BackendKind::Claude),
        Shell::Agent(BackendKind::Codex),
        Shell::Agent(BackendKind::Kimi),
    ];

    /// The name saved with a tab and typed after `/terminal`.
    pub fn id(self) -> &'static str {
        match self {
            Shell::Default if cfg!(windows) => "ps1",
            Shell::Default => "shell",
            Shell::Cmd => "cmd",
            Shell::Bash => "bash",
            Shell::Wsl => "wsl",
            Shell::Agent(BackendKind::Agy) => "tui:agy",
            Shell::Agent(BackendKind::Claude) => "tui:claude",
            Shell::Agent(BackendKind::Codex) => "tui:codex",
            Shell::Agent(BackendKind::Kimi) => "tui:kimi",
            Shell::Agent(BackendKind::Local) => "tui:local",
        }
    }

    pub fn parse(id: &str) -> Option<Shell> {
        Shell::ALL.into_iter().find(|s| s.id() == id.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            Shell::Default if cfg!(windows) => "PowerShell",
            Shell::Default => "Terminal",
            Shell::Cmd => "Command Prompt",
            Shell::Bash if cfg!(windows) => "Git Bash",
            Shell::Bash => "Bash",
            Shell::Wsl => "WSL",
            Shell::Agent(BackendKind::Agy) => "agy TUI",
            Shell::Agent(BackendKind::Claude) => "Claude TUI",
            Shell::Agent(BackendKind::Codex) => "Codex TUI",
            Shell::Agent(BackendKind::Kimi) => "Kimi TUI",
            Shell::Agent(BackendKind::Local) => "Local TUI",
        }
    }

    /// Always offer the default shell and Bash, plus other installed platform shells.
    pub fn available() -> Vec<Shell> {
        Shell::ALL
            .into_iter()
            .filter(|s| !matches!(s, Shell::Agent(_)))
            .filter(|s| matches!(s, Shell::Default | Shell::Bash) || s.program().is_some())
            .collect()
    }

    /// What a terminal tab cycles through: `agent`'s TUI, if installed, then the shells.
    pub fn cycle_options(agent: BackendKind) -> Vec<Shell> {
        let tui = Shell::Agent(agent);
        let installed = agent != BackendKind::Local && tui.program().is_some();
        installed.then_some(tui).into_iter().chain(Shell::available()).collect()
    }

    /// The program and its arguments, without custom rice or profile overrides.
    pub fn program(self) -> Option<(String, Vec<String>)> {
        if let Shell::Agent(agent) = self {
            return agent_program(agent);
        }
        let args = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        #[cfg(windows)]
        {
            let system = |name: &str| {
                let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
                let path = format!(r"{root}\System32\{name}");
                std::path::Path::new(&path).is_file().then_some(path)
            };
            match self {
                Shell::Default => ["pwsh.exe", "powershell.exe"]
                    .into_iter()
                    .find(|p| command_in_path(p))
                    .map(|p| (p.to_owned(), Vec::new())),
                Shell::Cmd => system("cmd.exe").map(|p| (p, Vec::new())),
                Shell::Bash => git_bash().map(|p| (p, args(&["--login", "-i"]))),
                Shell::Wsl => system("wsl.exe").map(|p| (p, Vec::new())),
                Shell::Agent(_) => None,
            }
        }
        #[cfg(not(windows))]
        {
            if self == Shell::Bash {
                return Some(("bash".to_owned(), Vec::new()));
            }
            (self == Shell::Default).then(|| {
                let shell = std::env::var("SHELL")
                    .ok()
                    .filter(|s| !s.is_empty() && std::path::Path::new(s).exists())
                    .unwrap_or_else(|| "/bin/sh".to_owned());
                (shell, args(&[]))
            })
        }
    }
}

/// The agent's CLI on the PATH; a Windows `.cmd` shim runs through `cmd.exe`.
pub(crate) fn agent_program(agent: BackendKind) -> Option<(String, Vec<String>)> {
    let bin = match agent {
        BackendKind::Agy => "agy",
        BackendKind::Claude => "claude",
        BackendKind::Codex => "codex",
        BackendKind::Kimi => "kimi",
        BackendKind::Local => return None,
    };
    // Extensions first: npm also leaves an extensionless sh script Windows cannot run.
    let names: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    let path = names.iter().find_map(|ext| crate::orbit::agents::find_on_path(&format!("{bin}{ext}")))?;
    let path = path.to_string_lossy().into_owned();
    if path.ends_with(".cmd") || path.ends_with(".bat") {
        Some(("cmd.exe".to_owned(), vec!["/C".to_owned(), path]))
    } else {
        Some((path, Vec::new()))
    }
}

/// Git for Windows' bash (never `System32\bash.exe`, which is WSL's).
#[cfg(windows)]
fn git_bash() -> Option<String> {
    let installs = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].into_iter().filter_map(std::env::var_os);
    let mut roots: Vec<std::path::PathBuf> = installs
        .flat_map(|base| {
            let base = std::path::PathBuf::from(base);
            [base.join("Git"), base.join("Programs").join("Git")]
        })
        .collect();
    // `<git>\cmd\git.exe` on the PATH.
    if let Some(path) = std::env::var_os("PATH") {
        roots.extend(std::env::split_paths(&path).filter(|d| d.join("git.exe").is_file()).filter_map(|d| d.parent().map(Into::into)));
    }
    roots.into_iter().map(|r| r.join("bin").join("bash.exe")).find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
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

/// Points the shell at the files in Acrux's own dotfiles folder, where it has them.
#[cfg(not(target_os = "android"))]
fn use_dotfiles(cmd: &mut portable_pty::CommandBuilder, which: Shell, shell: &str) {
    use crate::ui::dotfiles::find;

    if let Some(dir) = find(".config/micro") {
        cmd.env("MICRO_CONFIG_HOME", dir);
    }
    match (which, shell) {
        (Shell::Bash, _) | (Shell::Default, "bash") => {
            if let Some(rc) = find(".bashrc") {
                // A login shell would skip `--rcfile`.
                cmd.get_argv_mut().truncate(1);
                cmd.arg("--rcfile");
                cmd.arg(rc.to_string_lossy().replace('\\', "/"));
                cmd.arg("-i");
            }
        }
        (Shell::Wsl, _) => {
            if let Some(rc) = find(".bashrc") {
                cmd.args(["--exec", "bash", "--rcfile", &wsl_path(&rc.to_string_lossy()), "-i"]);
            }
        }
        (Shell::Cmd, _) => {
            if let Some(init) = find("init.cmd") {
                cmd.arg("/K");
                cmd.arg(init);
            }
        }
        (Shell::Default, "pwsh" | "powershell") => {
            if let Some(profile) = find("profile.ps1") {
                // Instead of the user's profile; the policy change lasts for this shell only.
                cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-NoExit", "-File"]);
                cmd.arg(profile);
            }
        }
        (Shell::Default, "zsh") => {
            if let Some(rc) = find(".zshrc")
                && let Some(dir) = rc.parent()
            {
                cmd.env("ZDOTDIR", dir);
            }
        }
        _ => {}
    }
}

/// `C:\a\b` as WSL sees it: `/mnt/c/a/b`.
fn wsl_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    match path.split_once(":/") {
        Some((drive, rest)) if drive.len() == 1 => format!("/mnt/{}/{rest}", drive.to_ascii_lowercase()),
        _ => path,
    }
}

#[cfg(not(target_os = "android"))]
mod desktop {
    use std::io::{Read, Write};
    use std::path::Path;
    use std::sync::{Arc, Mutex, mpsc};

    use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

    use super::{PtyMsg, Shell, shell_short_name};

    pub struct LocalPty {
        /// `None` only while dropping: the closing thread owns them then.
        master: Mutex<Option<Box<dyn MasterPty + Send>>>,
        writer: mpsc::SyncSender<String>,
        wake: Arc<dyn Fn() + Send + Sync>,
        child: Option<Mutex<Box<dyn Child + Send + Sync>>>,
        rx: mpsc::Receiver<PtyMsg>,
        shell: String,
        #[cfg(test)]
        pub(super) reaped: Option<mpsc::Sender<bool>>,
    }

    impl LocalPty {
        pub fn spawn(
            cols: u16,
            rows: u16,
            cwd: Option<&str>,
            which: Shell,
            editor: Option<&apphost::Launch>,
            wake: Arc<dyn Fn() + Send + Sync>,
        ) -> Result<Self, String> {
            let pty_system = native_pty_system();
            let size = PtySize { rows, cols, pixel_width: 0, pixel_height: 0 };
            let pair = pty_system.openpty(size).map_err(|e| format!("Failed to open PTY: {e}"))?;

            let (mut cmd, shell) = if let Some(editor) = editor {
                let mut cmd = CommandBuilder::new(&editor.program);
                cmd.args(&editor.args);
                (cmd, shell_short_name(&editor.program))
            } else {
                let (program, args) = which.program().ok_or_else(|| format!("{} is not installed", which.label()))?;
                let shell = shell_short_name(&program);
                let mut cmd = CommandBuilder::new(&program);
                cmd.args(args);
                super::use_dotfiles(&mut cmd, which, &shell);
                if cfg!(windows) && which == Shell::Bash {
                    // Start in the tab's folder, not in the home folder.
                    cmd.env("CHERE_INVOKING", "1");
                }
                (cmd, shell)
            };
            if let Some(dir) = cwd.filter(|d| !d.is_empty() && Path::new(d).is_dir()) {
                cmd.cwd(dir);
            } else if let Some(home) = dirs::home_dir() {
                cmd.cwd(home);
            }
            // Standard terminal capabilities only; no custom prompt/rc/rice overrides.
            cmd.env("TERM", "xterm-256color");
            cmd.env("COLORTERM", "truecolor");

            let mut reader = pair.master.try_clone_reader().map_err(|e| format!("Failed to read PTY: {e}"))?;
            let mut writer = pair.master.take_writer().map_err(|e| format!("Failed to write PTY: {e}"))?;
            let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("Failed to start {shell}: {e}"))?;
            // Drop the slave handle in the parent so EOF propagates when the child exits.
            drop(pair.slave);

            let (tx, rx) = mpsc::sync_channel(64);
            let (input, writes) = mpsc::sync_channel::<String>(64);
            let mut failed = |e| {
                let _ = child.kill();
                let _ = child.wait();
                format!("Failed to start PTY thread: {e}")
            };
            std::thread::Builder::new().name("acrux-pty-input".into()).spawn(move || {
                for data in writes {
                    if writer.write_all(data.as_bytes()).and_then(|_| writer.flush()).is_err() {
                        return;
                    }
                }
                if cfg!(windows) {
                    let _ = writer.write_all(b"\x1b[1;1R");
                    let _ = writer.flush();
                }
            }).map_err(&mut failed)?;
            let wake_ui = wake.clone();
            std::thread::Builder::new()
                .name(format!("acrux-pty-{shell}"))
                .spawn(move || {
                    let mut buf = [0u8; 4096];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                crate::terminal_log::record(&buf[..n]);
                                // Keep draining after the tab is gone: closing a ConPTY
                                // waits for its output to be read.
                                let _ = tx.send(PtyMsg::Output(buf[..n].to_vec()));
                                wake();
                            }
                            Err(_) => break,
                        }
                    }
                    let _ = tx.send(PtyMsg::Exited(None));
                    wake();
                })
                .map_err(failed)?;

            Ok(Self {
                master: Mutex::new(Some(pair.master)),
                writer: input,
                wake: wake_ui,
                child: Some(Mutex::new(child)),
                rx,
                shell,
                #[cfg(test)]
                reaped: None,
            })
        }

        pub fn shell_name(&self) -> &str {
            &self.shell
        }

        pub fn poll(&self) -> Vec<PtyMsg> {
            let mut out = Vec::new();
            for msg in self.rx.try_iter().take(32) {
                match msg {
                    PtyMsg::Exited(_) => {
                        let code = self
                            .child
                            .as_ref()
                            .and_then(|child| child.lock().ok())
                            .and_then(|mut c| c.try_wait().ok().flatten())
                            .map(|s| s.exit_code() as i32);
                        out.push(PtyMsg::Exited(code));
                    }
                    other => out.push(other),
                }
            }
            if out.len() == 32 { (self.wake)(); }
            out
        }

        pub fn write(&self, data: &str) -> bool {
            data.is_empty() || (data.len() <= 1024 * 1024 && self.writer.try_send(data.to_owned()).is_ok())
        }

        pub fn resize(&self, cols: u16, rows: u16) {
            if let Ok(m) = self.master.lock()
                && let Some(m) = m.as_ref()
            {
                let _ = m.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
            }
        }
    }

    impl Drop for LocalPty {
        fn drop(&mut self) {
            // Signaling an interactive shell can wait for its shutdown grace period.
            let child = self.child.take();
            #[cfg(test)]
            let reaped = self.reaped.take();
            // `ClosePseudoConsole` can block on Windows, so never close on the UI thread.
            let master = self.master.get_mut().ok().and_then(Option::take);
            let _ = std::thread::Builder::new().name("acrux-pty-close".to_owned()).spawn(move || {
                if let Some(child) = child {
                    let mut child = child.into_inner().unwrap_or_else(|err| err.into_inner());
                    let _ = child.kill();
                    let _status = child.wait();
                    #[cfg(test)]
                    if let Some(done) = reaped { let _ = done.send(_status.is_ok()); }
                }
                drop(master);
            });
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
            _which: super::Shell,
            _editor: Option<&apphost::Launch>,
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

        pub fn write(&self, _data: &str) -> bool { false }

        pub fn resize(&self, _cols: u16, _rows: u16) {}
    }
}

pub use desktop::LocalPty;

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn dropping_a_live_pty_returns_at_once() {
        use std::time::{Duration, Instant};
        let mut pty = LocalPty::spawn(80, 24, None, Shell::Default, None, std::sync::Arc::new(|| {})).unwrap();
        let (done, reaped) = std::sync::mpsc::channel();
        pty.reaped = Some(done);
        if cfg!(windows) { assert!(pty.write("\x1b[1;1R")); }
        assert!(pty.write(if cfg!(windows) { "echo ('pty-' + 'ready')\r\n" } else { "printf 'pty-%s\\n' ready\r" }));
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut bytes = Vec::new();
        while !String::from_utf8_lossy(&bytes).contains("pty-ready") {
            assert!(Instant::now() < deadline, "shell never became ready");
            for msg in pty.poll() {
                let PtyMsg::Output(data) = msg else { panic!("shell exited early") };
                bytes.extend(data);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let started = Instant::now();
        drop(pty);
        assert!(started.elapsed() < Duration::from_millis(200));
        assert!(reaped.recv_timeout(Duration::from_secs(15)).unwrap());
    }
}
