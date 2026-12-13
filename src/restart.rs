//! Restart in place, the process side: asking a running Acrux to restart (`--restart`, run by
//! the installers after replacing the program) and starting the new copy once the window closed.
//! When it may happen is `ui::restart`.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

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
    relaunch(EXE.get().map(PathBuf::as_path))
}

fn relaunch(exe: Option<&Path>) -> io::Result<()> {
    let exe = exe.ok_or_else(|| io::Error::other("startup executable path unavailable"))?;
    std::process::Command::new(exe).args(std::env::args_os().skip(1)).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_reports_missing_executable() {
        assert!(relaunch(None).is_err());
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            relaunch(Some(&dir.path().join("missing"))).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
}
