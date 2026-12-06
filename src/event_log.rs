//! Acrux desktop's append-only diagnostic log.
//!
//! Writes happen on a dedicated background thread so logging never stalls the UI thread or agent
//! event loops on filesystem I/O.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};

const FILE: &str = "events.log";
static LOG_TX: Mutex<Option<mpsc::Sender<String>>> = Mutex::new(None);
static AVAILABLE: AtomicBool = AtomicBool::new(false);

pub(crate) fn path() -> Option<PathBuf> {
    Some(crate::config_dir()?.join(FILE))
}

/// Fast non-blocking check for whether the event log exists / is active (avoids per-frame `stat`).
pub(crate) fn is_available() -> bool {
    if AVAILABLE.load(Ordering::Relaxed) {
        return true;
    }
    let exists = path().is_some_and(|path| path.is_file());
    if exists {
        AVAILABLE.store(true, Ordering::Relaxed);
    }
    exists
}

fn open(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Enables file logging for this process.
pub fn install() -> io::Result<()> {
    let path = path().ok_or_else(|| io::Error::other("Acrux config folder unavailable"))?;
    let file = open(&path)?;
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::Builder::new()
        .name("acrux-event-log".into())
        .spawn(move || {
            let mut writer = BufWriter::new(file);
            while let Ok(entry) = rx.recv() {
                let _ = writer.write_all(entry.as_bytes());
                while let Ok(more) = rx.try_recv() {
                    let _ = writer.write_all(more.as_bytes());
                }
                let _ = writer.flush();
            }
        })
        .map_err(io::Error::other)?;
    let mut state = LOG_TX.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *state = Some(tx);
    AVAILABLE.store(true, Ordering::Relaxed);
    Ok(())
}

pub(crate) fn append(source: &str, message: &str) -> io::Result<()> {
    let tx = {
        let state = LOG_TX.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(tx) = state.as_ref() else { return Ok(()) };
        tx.clone()
    };
    let timestamp = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false);
    let entry = format!("[{timestamp}] [{source}] {message}\n");
    let _ = tx.send(entry);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_preserves_the_full_log() {
        let path = std::env::temp_dir().join(format!("acrux-events-test-{}.log", std::process::id()));
        std::fs::write(&path, "first entry\n").unwrap();
        open(&path).unwrap().write_all(b"second entry\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first entry\nsecond entry\n");
        std::fs::remove_file(path).unwrap();
    }
}

