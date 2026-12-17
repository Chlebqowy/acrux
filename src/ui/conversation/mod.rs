//! Conversation mode: a cursor over the conversation's parts (prompts, thinking, replies, tool
//! calls and subagents), folding, copying, selecting their text by keyboard, and the card of
//! skills used and files changed (`panel`). `ui::stream` draws the parts; `keys` reads the mode's
//! plain keys.

mod keys;
pub mod panel;
pub mod touched;

use std::collections::{HashMap, HashSet};

use egui::Id;

pub use keys::keys;

use super::Acrux;
use super::mode::Mode;
use super::tool;
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, StreamItem, ToolCallRecord};

/// What one part of the conversation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Prompt,
    Thought,
    Reply,
    /// A tool call or a spawned subagent; the index into `AppState::tools`.
    Tool(usize),
    Note,
}

/// One part: the stream item it comes from (a reply item holds a thought and a reply).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    pub item: usize,
    pub kind: Kind,
}

/// The parts in reading order. Consecutive thoughts separated only by tool calls form one thinking
/// part on their first thinking item (`AppState::thought_group_head`); any prompt, reply text, or
/// note starts a new thinking part so each thinking window sits between text.
pub fn parts(s: &AppState) -> Vec<Part> {
    parts_from(s, 0)
}

/// Starts at a prompt boundary so thought groups never span the skipped prefix.
pub(super) fn parts_from(s: &AppState, start: usize) -> Vec<Part> {
    let mut out = Vec::with_capacity(s.items.len().saturating_sub(start));
    let mut in_thought_group = false;
    let mut next_tool = 0usize;
    let mut tool_index: Option<HashMap<&str, usize>> = None;
    for (item, entry) in s.items.iter().enumerate().skip(start) {
        let mut add = |kind| out.push(Part { item, kind });
        match entry {
            StreamItem::User { .. } => {
                in_thought_group = false;
                add(Kind::Prompt);
            }
            StreamItem::Assistant { thought, markdown, .. } => {
                if !in_thought_group && !thought.trim().is_empty() {
                    in_thought_group = true;
                    add(Kind::Thought);
                }
                if !markdown.trim_matches('\n').is_empty() {
                    in_thought_group = false;
                    add(Kind::Reply);
                }
            }
            StreamItem::ToolInline { tool_call_id } => {
                let found = if s.tools.get(next_tool).is_some_and(|t| t.id == *tool_call_id) {
                    let i = next_tool;
                    next_tool += 1;
                    Some(i)
                } else {
                    let map = tool_index.get_or_insert_with(|| {
                        s.tools.iter().enumerate().map(|(i, t)| (t.id.as_str(), i)).collect()
                    });
                    map.get(tool_call_id.as_str()).copied()
                };
                if let Some(i) = found {
                    add(Kind::Tool(i));
                }
            }
            StreamItem::SystemNote { .. } => {
                in_thought_group = false;
                add(Kind::Note);
            }
        }
    }
    out
}

/// The whole text of a part, for selecting.
pub fn text(s: &AppState, part: Part) -> String {
    match (part.kind, s.items.get(part.item)) {
        (Kind::Tool(i), _) => s.tools.get(i).map(tool_text).unwrap_or_default(),
        (Kind::Prompt, Some(StreamItem::User { text, .. })) | (Kind::Note, Some(StreamItem::SystemNote { text, .. })) => {
            text.clone()
        }
        (Kind::Thought, Some(StreamItem::Assistant { .. })) => s.thought_group(part.item).0,
        (Kind::Reply, Some(StreamItem::Assistant { markdown, .. })) => markdown.trim_matches('\n').to_owned(),
        _ => String::new(),
    }
}

/// A tool call as text: title, locations, then what it was given, changed and returned.
fn tool_text(tc: &ToolCallRecord) -> String {
    let mut out = tc.title.clone();
    for location in &tc.locations {
        out.push('\n');
        out.push_str(location);
    }
    for value in [Some(&tc.raw_input), tc.diff_preview.as_ref(), Some(&tc.raw_output)].into_iter().flatten() {
        if !value.trim().is_empty() {
            out.push_str("\n\n");
            out.push_str(value.trim_end());
        }
    }
    out
}

/// What "Copy" takes from a part: a tool's diff or output (as in the inspector), else its text.
fn copy_text(s: &AppState, part: Part) -> String {
    match part.kind {
        Kind::Tool(i) => s.tools.get(i).and_then(tool::copy_text).unwrap_or_default(),
        _ => text(s, part),
    }
}

/// Where the reading cursor is (UI only, for one tab and session).
#[derive(Debug, Default)]
pub struct Reading {
    of: Option<(u64, Option<String>)>,
    /// The part under the cursor; `None` follows the latest.
    pub cursor: Option<usize>,
    /// Scroll the cursor into view on the next frame.
    pub reveal: bool,
    /// Prompts, replies and notes folded to their first line (items). Tools and thinking keep
    /// their state in the engine.
    pub folded: HashSet<usize>,
    /// The cursor's text is open in a read-only field; true until the field took the keyboard.
    pub select: Option<bool>,
    pub panel: Option<panel::Panel>,
}

impl Reading {
    /// Starts over when another tab or session is shown.
    fn sync(&mut self, tab: u64, session: Option<&str>) {
        let of = Some((tab, session.map(str::to_owned)));
        if self.of != of {
            *self = Reading { of, ..Reading::default() };
        }
    }

    /// The cursor among `len` parts.
    pub fn at(&self, len: usize) -> Option<usize> {
        (len > 0).then(|| self.cursor.map_or(len - 1, |i| i.min(len - 1)))
    }
}

/// The read-only field of the text being selected.
pub fn select_id() -> Id {
    Id::unique("acrux-conversation-select")
}

/// Whether the part is shown open.
fn is_open(acrux: &Acrux, s: &AppState, part: Part) -> bool {
    match (part.kind, s.items.get(part.item)) {
        (Kind::Tool(i), _) => s.tools.get(i).is_some_and(|t| t.expanded),
        (Kind::Thought, Some(StreamItem::Assistant { thought_expanded, .. })) => *thought_expanded,
        _ => !acrux.reading.folded.contains(&part.item),
    }
}

/// The global fold key: the cursor's part in conversation mode, otherwise the latest tool call
/// or thinking. False without an agent tab or anything to fold.
pub fn fold_current(acrux: &mut Acrux) -> bool {
    let Some(s) = acrux.active_state() else { return false };
    let list = parts(&s);
    let at = if acrux.mode == Mode::Conversation {
        acrux.reading.at(list.len())
    } else {
        list.iter().rposition(|p| matches!(p.kind, Kind::Tool(_) | Kind::Thought))
    };
    let Some(i) = at else { return false };
    fold(acrux, &s, list[i], None);
    true
}

/// Opens (`Some(true)`), closes (`Some(false)`) or toggles (`None`) a part.
pub fn fold(acrux: &mut Acrux, s: &AppState, part: Part, open: Option<bool>) {
    let was = is_open(acrux, s, part);
    if open == Some(was) {
        return;
    }
    match part.kind {
        Kind::Tool(i) => {
            if let Some(tc) = s.tools.get(i) {
                acrux.send(Cmd::ToggleTool(tc.id.clone()));
            }
        }
        Kind::Thought => acrux.send(Cmd::ToggleThought(part.item)),
        _ if was => {
            acrux.reading.folded.insert(part.item);
        }
        _ => {
            acrux.reading.folded.remove(&part.item);
        }
    }
    acrux.reading.reveal = true;
}
