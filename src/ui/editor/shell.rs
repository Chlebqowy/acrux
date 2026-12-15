//! Run the editor's local shell bar off the UI thread. Only the most recent
//! command owns the output panel. Dismissing it detaches the result.
use super::EditorState;
#[cfg(windows)]
use super::hidden_command;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default)]
pub(super) struct CommandOutput(Arc<Mutex<Option<String>>>);

impl CommandOutput {
    fn spawn(ctx: egui::Context, job: impl FnOnce() -> String + Send + 'static) -> std::io::Result<Self> {
        let output = Self::default();
        let result = output.clone();
        std::thread::Builder::new().name("editor-shell".into()).spawn(move || {
            let text = job();
            *result.0.lock().unwrap() = Some(text);
            ctx.request_repaint();
        })?;
        Ok(output)
    }
}

impl EditorState {
    pub(super) fn start_local_shell(&mut self, line: &str, ctx: &egui::Context) {
        let path = self.active().open_path.clone();
        let command = line.to_owned();
        self.local_shell = None;
        match CommandOutput::spawn(ctx.clone(), move || {
            let cwd = path.as_deref().and_then(|p| Path::new(p).parent()).filter(|p| p.is_dir());
            let output = run_shell_command(&command, cwd);
            format!("$ {command}\n{output}")
        }) {
            Ok(pending) => {
                self.local_shell = Some(pending);
                self.shell_output = Some(format!("$ {line}\nRunning…"));
            }
            Err(error) => self.shell_output = Some(format!("Failed to run command: {error}")),
        }
    }

    pub(super) fn poll_local_shell(&mut self) {
        if self.shell_output.is_none() {
            self.local_shell = None;
            return;
        }
        let Some(pending) = &self.local_shell else { return };
        let result = pending.0.lock().unwrap().take();
        if let Some(text) = result {
            self.local_shell = None;
            self.shell_output = Some(text);
        }
    }
}

fn run_shell_command(cmd: &str, cwd: Option<&Path>) -> String {
    #[cfg(windows)]
    let mut proc = {
        let mut c = hidden_command("powershell");
        c.args(["-NoProfile", "-Command", cmd]);
        c
    };
    #[cfg(not(windows))]
    let mut proc = {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", cmd]);
        c
    };
    if let Some(dir) = cwd {
        proc.current_dir(dir);
    }
    match proc.output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let combined = format!("{stdout}{stderr}");
            let trimmed = combined.trim();
            if trimmed.is_empty() {
                format!("(exited with {})", out.status)
            } else {
                trimmed.chars().take(1200).collect()
            }
        }
        Err(e) => format!("Failed to run command: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    #[test]
    fn pending_command_does_not_block_or_reopen_a_dismissed_panel() {
        let mut ed = EditorState::new();
        let (release, wait) = mpsc::channel();
        ed.local_shell = Some(
            CommandOutput::spawn(egui::Context::default(), move || {
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
                "finished".to_owned()
            })
            .unwrap(),
        );
        ed.shell_output = Some("running".into());
        ed.poll_local_shell();
        assert_eq!(ed.shell_output.as_deref(), Some("running"));
        ed.shell_output = None;
        ed.poll_local_shell();
        release.send(()).unwrap();
        assert!(ed.local_shell.is_none() && ed.shell_output.is_none());
    }

    #[test]
    fn shell_bar_delivers_output_on_a_later_frame() {
        let mut ed = EditorState::new();
        ed.run_bar_command(super::super::BarKind::Shell, "echo hello", &egui::Context::default(), false);
        assert!(ed.local_shell.is_some());
        let deadline = Instant::now() + Duration::from_secs(10);
        while ed.local_shell.is_some() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
            ed.poll_local_shell();
        }
        assert_eq!(ed.shell_output.as_deref(), Some("$ echo hello\nhello"));
    }
}
