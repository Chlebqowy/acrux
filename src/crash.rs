//! The app's crash log, `crash.log` in [`crate::state_dir`]: every panic with its backtrace.
//! Copied from Orbit mobile (`android-egui/src/crash.rs`), same file layout.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "crash.log";
/// Above this the log is moved to `crash.log.1`.
const MAX_BYTES: u64 = 100_000;
const TAIL_BYTES: u64 = 40_000;

/// Records every panic from now on, then runs the previous hook. Call it after
/// [`crate::error::panic::install`], which replaces the hook instead of chaining it.
pub fn install(dir: &Path) {
    let dir = dir.to_owned();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let trace = std::backtrace::Backtrace::force_capture();
        let report = format!("thread '{}' {info}\n{trace}", thread.name().unwrap_or("?"));
        // A full disk must not turn one panic into two.
        let _ = append(&dir, &report);
        previous(info);
    }));
}

fn append(dir: &Path, report: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE);
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        // A locked backup must not prevent recording the current crash.
        let _ = fs::rename(&path, dir.join(format!("{FILE}.1")));
    }
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut file = fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(
        file,
        "=== app {} crash at unix time {secs} ===\n{}\n",
        env!("CARGO_PKG_VERSION"),
        report.trim_end()
    )
}

/// The newest part of the log; empty when nothing has crashed.
pub fn read(dir: &Path) -> String {
    read_tail(dir).unwrap_or_default()
}

fn read_tail(dir: &Path) -> std::io::Result<String> {
    let mut file = fs::File::open(dir.join(FILE))?;
    let start = file.metadata()?.len().saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
    // The byte limit can split the first character in a UTF-8 report.
    let mut tail = bytes.as_slice();
    if start > 0 {
        while let [0x80..=0xbf, rest @ ..] = tail {
            tail = rest;
        }
    }
    Ok(String::from_utf8_lossy(tail).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_skips_partial_utf8_characters() {
        let dir = tempfile::tempdir().unwrap();
        let suffix = "x".repeat(TAIL_BYTES as usize - 1);
        fs::write(dir.path().join(FILE), format!("星{suffix}")).unwrap();
        assert_eq!(read(dir.path()), suffix);
    }

    #[test]
    fn failed_rotation_still_records_the_latest_crash() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("crash.log.1")).unwrap();
        append(dir.path(), &"x".repeat(MAX_BYTES as usize)).unwrap();
        append(dir.path(), "latest").unwrap();
        assert!(read(dir.path()).contains("latest"));
    }

    #[test]
    fn appends_rotates_and_reads() {
        let dir = std::env::temp_dir().join(format!("acrux-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(read(&dir), "");
        append(&dir, "first").unwrap();
        append(&dir, "second").unwrap();
        let text = read(&dir);
        assert!(text.contains("first") && text.contains("second"));
        append(&dir, &"x".repeat(MAX_BYTES as usize)).unwrap();
        append(&dir, "third").unwrap();
        assert!(read(&dir).contains("third") && !read(&dir).contains("second"));
        assert!(dir.join("crash.log.1").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
