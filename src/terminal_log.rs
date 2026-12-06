//! The opt-in terminal log, `terminal.log` in [`crate::state_dir`]: what terminal tabs printed
//! (escape sequences stripped). Off by default; Settings → About turns it on. Same idea as
//! Orbit's bridge terminal log (`logs_set_terminal`).

use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const FILE: &str = "terminal.log";
/// Above this the log is moved to `terminal.log.1`.
const MAX_BYTES: u64 = 400_000;

static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Appends terminal output while logging is on. Failures are ignored: a full disk must not
/// break the terminal.
pub fn record(bytes: &[u8]) {
    if !enabled() {
        return;
    }
    if let Some(dir) = crate::state_dir() {
        let _ = append(&dir, &plain(bytes));
    }
}

fn append(dir: &Path, text: &str) -> std::io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE);
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        fs::rename(&path, dir.join(format!("{FILE}.1")))?;
    }
    fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(text.as_bytes())
}

/// The last part of the log, as text.
pub fn read(dir: &Path) -> String {
    let bytes = fs::read(dir.join(FILE)).unwrap_or_default();
    let start = bytes.len().saturating_sub(40_000);
    String::from_utf8_lossy(&bytes[start..]).into_owned()
}

/// Output without CSI / OSC escape sequences and bare carriage returns.
fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(n) = chars.next() {
                        if n == '\x07' || (n == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {}
            c if c == '\n' || c == '\t' || !c.is_control() => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_escape_sequences() {
        assert_eq!(plain(b"\x1b[31mred\x1b[0m\r\n\x1b]0;title\x07ok"), "red\nok");
    }
}
