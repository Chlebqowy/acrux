//! What a stretch of the conversation touched: the files its tool calls changed and the skills
//! used (Claude's `Skill` tool, a read `SKILL.md`, or a prompt that names a skill).

use serde_json::Value;

use crate::orbit::acp::{ToolCallKind, ToolCallStatus};
use crate::orbit::state::ToolCallRecord;
use crate::ui::files::split_location;

/// One changed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub path: String,
    /// The first line a call pointed at.
    pub line: Option<u32>,
    pub added: usize,
    pub removed: usize,
}

/// A value of the call's JSON input under any of `keys`.
fn input_field(tc: &ToolCallRecord, keys: &[&str]) -> Option<String> {
    let input: Value = serde_json::from_str(&tc.raw_input).ok()?;
    keys.iter().find_map(|k| input.get(k)?.as_str().map(str::to_owned))
}

/// The files changed by `tools`, in the order first touched.
pub fn files<'a>(tools: impl Iterator<Item = &'a ToolCallRecord>) -> Vec<Changed> {
    let mut out: Vec<Changed> = Vec::new();
    let edits = tools.filter(|t| {
        matches!(t.kind, ToolCallKind::Edit | ToolCallKind::Delete | ToolCallKind::Move) && t.status != ToolCallStatus::Failed
    });
    for tc in edits {
        let mut locations = tc.locations.clone();
        if locations.is_empty() {
            locations.extend(input_field(tc, &["file_path", "path", "Path", "notebook_path"]));
        }
        let diff = tc.diff_preview.as_deref().unwrap_or_default();
        let count = |sign: char, header: &str| diff.lines().filter(|l| l.starts_with(sign) && !l.starts_with(header)).count();
        for (n, location) in locations.iter().enumerate() {
            let (path, line) = split_location(location);
            // The diff is the first file's.
            let (added, removed) = if n == 0 { (count('+', "+++"), count('-', "---")) } else { (0, 0) };
            match out.iter_mut().find(|c| c.path == path) {
                Some(c) => {
                    c.added += added;
                    c.removed += removed;
                }
                None => out.push(Changed { path: path.to_owned(), line, added, removed }),
            }
        }
    }
    out
}

/// The folder holding a `SKILL.md` named in `text` (JSON input doubles Windows separators).
fn skill_file(text: &str) -> Option<String> {
    let before = &text[..text.find("SKILL.md")?];
    if !before.ends_with(['/', '\\']) {
        return None;
    }
    let folder = before.trim_end_matches(['/', '\\']).rsplit(['/', '\\', '"', ' ']).next()?;
    (!folder.is_empty()).then(|| folder.to_owned())
}

/// The skills used by `prompts` and `tools`; `known` are the agent's skill names.
pub fn skills<'a>(
    prompts: impl Iterator<Item = &'a str>,
    tools: impl Iterator<Item = &'a ToolCallRecord>,
    known: &[String],
) -> Vec<String> {
    let mut found = Vec::new();
    for prompt in prompts {
        let first = prompt.split_whitespace().next().unwrap_or_default();
        if let Some(name) = first.strip_prefix(['/', '$']).filter(|n| known.iter().any(|k| k == n)) {
            found.push(name.to_owned());
        }
        if let Some((name, _)) = prompt.strip_prefix("Use the `").and_then(|rest| rest.split_once("` skill")) {
            found.push(name.to_owned());
        }
    }
    for tc in tools {
        let direct = (tc.title == "Skill").then(|| input_field(tc, &["skill", "command", "name"])).flatten();
        let read = || tc.locations.iter().chain([&tc.raw_input]).find_map(|text| skill_file(text));
        found.extend(direct.or_else(read));
    }
    let mut out: Vec<String> = Vec::new();
    for name in found {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}
