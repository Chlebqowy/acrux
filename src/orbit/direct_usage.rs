//! Usage analytics for Direct API chats: Orbit mobile records each turn too (`direct_chat.rs`
//! `usage_log`, listed by `analytics.rs` `telemetry_calls`). Only counts, model, provider, time and
//! project are kept, one JSON line per turn in `direct-usage.jsonl` of the state folder (readable
//! by the user only, like the neighbouring state files). Never keys, headers or message text.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::orbit::direct_api::Usage;

/// One finished turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Turn {
    /// Unix seconds.
    pub time: i64,
    /// The agent whose API answered (`claude`, `codex`, `agy`, `kimi`, `local`).
    pub provider: String,
    pub model: String,
    pub project: String,
    pub session: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

pub fn path() -> Option<PathBuf> {
    crate::state_dir().map(|dir| dir.join("direct-usage.jsonl"))
}

/// Records a turn that reported usage; best effort (analytics must never break a chat).
pub fn record(mut turn: Turn, usage: Usage) {
    if usage.input_tokens == 0 && usage.output_tokens == 0 {
        return;
    }
    let Some(path) = path() else { return };
    turn.time = chrono::Utc::now().timestamp();
    turn.input_tokens = usage.input_tokens;
    turn.output_tokens = usage.output_tokens;
    let _ = append(&path, &turn);
}

fn append(path: &Path, turn: &Turn) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_string(turn).map_err(std::io::Error::other)?;
    line.push('\n');
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(0o600);
        // A file made by an older build or by hand keeps no looser rights.
        if path.exists() {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
    }
    // One write, so concurrent turns never interleave inside a line.
    options.open(path)?.write_all(line.as_bytes())
}

/// Every recorded turn, oldest first. Unreadable lines are skipped.
pub fn read(path: &Path) -> Vec<Turn> {
    let Ok(file) = std::fs::File::open(path) else { return Vec::new() };
    BufReader::new(file).lines().map_while(Result::ok).filter_map(|line| serde_json::from_str(&line).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(session: &str, input: u64) -> Turn {
        Turn {
            time: 1_700_000_000,
            provider: "claude".into(),
            model: "claude-sonnet-4-5".into(),
            project: "/work/acrux".into(),
            session: session.into(),
            input_tokens: input,
            output_tokens: 7,
        }
    }

    #[test]
    fn turns_append_and_read_back_without_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join("direct-usage.jsonl");
        append(&path, &turn("direct-claude-1", 10)).unwrap();
        append(&path, &turn("direct-claude-1", 20)).unwrap();
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"not json\n").unwrap();
        let turns = read(&path);
        assert_eq!(turns, vec![turn("direct-claude-1", 10), turn("direct-claude-1", 20)]);
        let raw = std::fs::read_to_string(&path).unwrap();
        for key in ["input_tokens", "output_tokens", "model", "provider", "project", "time"] {
            assert!(raw.contains(key));
        }
        assert!(!raw.contains("api_key") && !raw.contains("text"));
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private_even_when_it_existed_wider() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("direct-usage.jsonl");
        append(&path, &turn("a", 1)).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        append(&path, &turn("a", 2)).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_missing_file_has_no_turns() {
        assert!(read(Path::new("/nonexistent/direct-usage.jsonl")).is_empty());
    }
}
