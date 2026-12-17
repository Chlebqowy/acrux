//! A turn's cached height and derived file/tool rows depend on the complete
//! content. A tool can revise a path or diff without changing its byte length.
use super::{AppState, FileTouch, Kind, Part, StreamItem, ToolCallRecord, ToolPartition, Ui};
use crate::ui::chat_files;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct HeightKey {
    pub content_hash: u64,
    pub width: i32,
    pub defaults: (bool, u8, u8),
    pub dark: bool,
    pub folded: u64,
    pub guides: u64,
    pub images: u64,
}

/// Cached per-turn derived structures (tool partition + extracted file touches with Myers diffs).
pub(super) struct TurnDerived {
    pub split: ToolPartition,
    pub touched: Vec<FileTouch>,
}

pub(super) fn turn_content_hash(
    s: &AppState,
    turn: &[(usize, Part)],
    tool_parts: &[(usize, Part, &ToolCallRecord)],
    waiting_for: &[&str],
) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.backend.hash(&mut h);
    turn.len().hash(&mut h);
    for &(_, part) in turn {
        std::mem::discriminant(&part.kind).hash(&mut h);
        part.item.hash(&mut h);
        if let Some(item) = s.items.get(part.item) {
            match item {
                StreamItem::User { text, delivered, timestamp } => {
                    timestamp.hash(&mut h);
                    text.hash(&mut h);
                    delivered.hash(&mut h);
                }
                StreamItem::Assistant {
                    thought, thought_expanded, markdown, streaming, ..
                } => {
                    if part.kind == Kind::Thought {
                        let (grouped, secs) = s.thought_group(part.item);
                        grouped.hash(&mut h);
                        secs.map(f32::to_bits).hash(&mut h);
                    } else {
                        thought.hash(&mut h);
                    }
                    thought_expanded.hash(&mut h);
                    markdown.hash(&mut h);
                    streaming.hash(&mut h);
                }
                StreamItem::SystemNote { text, is_error } => {
                    text.hash(&mut h);
                    is_error.hash(&mut h);
                }
                StreamItem::ToolInline { .. } => {}
            }
        }
    }
    tool_parts.len().hash(&mut h);
    for &(_, _, tc) in tool_parts {
        tc.id.hash(&mut h);
        waiting_for.contains(&tc.id.as_str()).hash(&mut h);
        tc.title.hash(&mut h);
        std::mem::discriminant(&tc.kind).hash(&mut h);
        std::mem::discriminant(&tc.status).hash(&mut h);
        tc.raw_input.hash(&mut h);
        tc.raw_output.hash(&mut h);
        tc.diff_preview.hash(&mut h);
        tc.locations.hash(&mut h);
        tc.parent_id.hash(&mut h);
        tc.agent_text.hash(&mut h);
        tc.duration_ms.hash(&mut h);
        tc.expanded.hash(&mut h);
    }
    let turn_key = turn
        .iter()
        .find(|(_, p)| p.kind == Kind::Prompt)
        .map(|(_, p)| p.item)
        .unwrap_or(usize::MAX);
    if let Some(changed) = s.turn_changed_files.get(&turn_key) {
        changed.hash(&mut h);
    }
    h.finish()
}

impl TurnDerived {
    pub(super) fn cached(
        ui: &Ui,
        turn: usize,
        hash: u64,
        build: impl FnOnce() -> Self,
    ) -> Arc<Self> {
        let id = ui.scope_id().with(("turn-derived", turn));
        if let Some((old_hash, value)) = ui.data(|d| d.get_temp::<(u64, Arc<Self>)>(id))
            && old_hash == hash
        {
            return value;
        }
        let value = Arc::new(build());
        ui.data_mut(|d| d.insert_temp(id, (hash, value.clone())));
        value
    }

    pub(super) fn collect(
        state: &AppState,
        body: &[(usize, Part)],
        records: &[&ToolCallRecord],
        waiting_for: &[&str],
        prompt: usize,
    ) -> Self {
        let mut text = String::new();
        for (_, part) in body {
            if part.kind == Kind::Reply
                && let Some(StreamItem::Assistant { markdown, .. }) = state.items.get(part.item)
            {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(markdown);
            }
        }
        let changed = state.turn_changed_files.get(&prompt).map(Vec::as_slice).unwrap_or_default();
        Self {
            split: ToolPartition::partition(records, waiting_for),
            touched: chat_files::extract_from_records_with_changed(records, &text, changed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::{
        acp::{ToolCallKind, ToolCallStatus},
        config::AppConfig,
    };

    #[test]
    fn equal_length_tool_and_reply_replacements_invalidate_the_turn() {
        let mut state = AppState::new(".".into(), AppConfig::default());
        let reply = |name| StreamItem::Assistant {
            markdown: format!(
                "[file](file:///{name}.rs) followed by more than thirty-two bytes of text"
            ).into(),
            thought: String::new().into(),
            thought_expanded: false,
            thought_seconds: None,
            streaming: false,
            elapsed_secs: None,
        };
        state.items.push(reply("a"));
        let part = Part { item: 0, kind: Kind::Reply };
        let turn = [(0, part)];
        let mut tool = ToolCallRecord {
            id: "1".into(),
            title: "Read".into(),
            kind: ToolCallKind::Read,
            status: ToolCallStatus::Completed,
            raw_input: r#"{"path":"a.rs"}"#.into(),
            raw_output: String::new(),
            diff_preview: None,
            locations: vec![],
            parent_id: None,
            agent_text: None,
            started_at: std::time::Instant::now(),
            duration_ms: None,
            expanded: false,
        };
        let hash = |state: &AppState, tool: &ToolCallRecord| {
            turn_content_hash(state, &turn, &[(1, part, tool)], &[])
        };
        let initial = hash(&state, &tool);
        state.items[0] = reply("b");
        let changed = hash(&state, &tool);
        assert_ne!(initial, changed);
        tool.raw_input = r#"{"path":"b.rs"}"#.into();
        assert_ne!(changed, hash(&state, &tool));
    }
}
