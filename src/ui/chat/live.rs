//! The folds' data from the engine's tool calls: regular tools (skills included, as on mobile),
//! sub-agents, and the files they read or changed.

use super::super::tool::{category, spawns_agent};
use super::activity::{Activity, Detail, File, Item};
use crate::orbit::acp::ToolCallKind;
use crate::orbit::state::ToolCallRecord;

/// Longest input or output shown in an opened card, in characters.
const TEXT_LIMIT: usize = 4000;

fn clip(text: &str) -> String {
    match text.char_indices().nth(TEXT_LIMIT) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

fn item(tc: &ToolCallRecord) -> Item {
    let code = |label: &str, text: &str| {
        (!text.trim().is_empty()).then(|| Detail::Code { label: label.into(), text: clip(text) })
    };
    let input = match &tc.diff_preview {
        Some(diff) => Some(Detail::Diff(diff.clone())),
        None => code("INPUT", &tc.raw_input),
    };
    Item {
        category: category(tc),
        title: tc.title.clone(),
        location: tc.locations.first().cloned(),
        duration: tc.duration_label(),
        status: tc.status,
        details: input.into_iter().chain(code("OUTPUT", &tc.raw_output)).collect(),
        children: Vec::new(),
        note: String::new(),
    }
}

/// `path` without a trailing `:line`.
fn path_of(location: &str) -> &str {
    match location.rsplit_once(':') {
        Some((path, line)) if line.parse::<u32>().is_ok() => path,
        _ => location,
    }
}

/// Adds the files `tc` touched; one row per path, and a change outranks a read.
fn touch(files: &mut Vec<File>, tc: &ToolCallRecord) {
    let action = match tc.kind {
        ToolCallKind::Read => "Read",
        ToolCallKind::Edit if tc.title.starts_with("Write") => "Written",
        ToolCallKind::Edit | ToolCallKind::Delete | ToolCallKind::Move => "Edited",
        _ => return,
    };
    let count = |sign: char, header: &str| {
        let lines = tc.diff_preview.iter().flat_map(|d| d.lines());
        lines.filter(|l| l.starts_with(sign) && !l.starts_with(header)).count() as u32
    };
    let (added, removed) = (count('+', "+++"), count('-', "---"));
    for location in &tc.locations {
        let new = File { action: action.into(), path: path_of(location).into(), added, removed };
        match files.iter_mut().find(|f| f.path == new.path) {
            Some(old) => {
                old.added += added;
                old.removed += removed;
                if !old.changed() {
                    old.action = new.action;
                }
            }
            None => files.push(new),
        }
    }
}

/// The folds for one reply's tool calls.
pub fn activity<'a>(calls: impl IntoIterator<Item = &'a ToolCallRecord>) -> Activity {
    let mut out = Activity::default();
    for tc in calls {
        touch(&mut out.files, tc);
        let list = if spawns_agent(tc) { &mut out.subagents } else { &mut out.tools };
        list.push(item(tc));
    }
    out
}
