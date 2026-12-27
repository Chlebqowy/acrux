//! Restart in place, the process side: asking a running Acrux to restart (`--restart`, run by
//! the installers after replacing the program) and starting the new copy once the window closed.
//! When it may happen is `ui::restart`.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

/// Says which window a process is started for (`windows`).
pub const WINDOW_ARG: &str = "--window";

/// The program's path as it was at startup: once an update has renamed or removed the running
/// file, `current_exe` no longer names the new one.
static EXE: OnceLock<PathBuf> = OnceLock::new();
static RELAUNCH: AtomicBool = AtomicBool::new(false);

fn request_file() -> Option<PathBuf> {
    crate::state_dir().map(|dir| dir.join("restart-request"))
}

pub fn remember_exe() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = EXE.set(exe);
    }
}

/// Ask every running Acrux to restart when it is idle.
pub fn request() -> io::Result<()> {
    let path = request_file().ok_or_else(|| io::Error::other("no state directory"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // With content: Windows keeps the modification time when an empty file is rewritten empty.
    std::fs::write(path, "restart\n")
}

/// When the last [`request`] was made.
pub fn requested_at() -> Option<SystemTime> {
    std::fs::metadata(request_file()?).ok()?.modified().ok()
}

/// Start the program again after the window has closed.
pub fn relaunch_on_exit() {
    RELAUNCH.store(true, Ordering::SeqCst);
}

/// Called last by `main`, with every tab saved and every child process gone.
pub fn relaunch_if_asked() -> io::Result<()> {
    if !RELAUNCH.load(Ordering::SeqCst) {
        return Ok(());
    }
    // The new copy shows the same window.
    crate::windows::release();
    command(crate::windows::own_id())?.spawn()?;
    Ok(())
}

/// Acrux again, with this run's arguments, as window `window`.
pub(crate) fn command(window: Option<u32>) -> io::Result<Command> {
    build(EXE.get().map(PathBuf::as_path), std::env::args_os().skip(1), window)
}

fn build(exe: Option<&Path>, args: impl Iterator<Item = OsString>, window: Option<u32>) -> io::Result<Command> {
    let exe = exe.ok_or_else(|| io::Error::other("startup executable path unavailable"))?;
    let mut command = Command::new(exe);
    let mut args = args;
    while let Some(arg) = args.next() {
        if arg == WINDOW_ARG {
            args.next();
        } else {
            command.arg(arg);
        }
    }
    if let Some(id) = window {
        command.arg(WINDOW_ARG).arg(id.to_string());
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_reports_missing_executable() {
        assert!(build(None, std::iter::empty(), None).is_err());
        let dir = tempfile::tempdir().unwrap();
        let mut command = build(Some(&dir.path().join("missing")), std::iter::empty(), None).unwrap();
        assert_eq!(command.spawn().unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn another_window_keeps_the_other_arguments() {
        let args = ["--window", "2", "--config", "a.ron"].map(OsString::from);
        let command = build(Some(Path::new("acrux")), args.into_iter(), Some(3)).unwrap();
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["--config", "a.ron", "--window", "3"]);
    }
}
