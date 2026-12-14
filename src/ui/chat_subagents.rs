//! Sub-agent partitioning, summary metadata, and fold header for chat messages.
//!
//! Copied 1:1 from Orbit mobile (`agy-pocket/android-egui/src/chat_subagents.rs`).

use std::collections::HashMap;

use egui::Ui;
use serde::{Deserialize, Serialize};

use super::chat_fold::{self, FoldBadge};
use super::fx::Fx;
use super::icons::Icon;
use super::style::Tokens;
use crate::orbit::acp::ToolCallStatus;
use crate::orbit::state::ToolCallRecord;

/// Maximum number of nested child tool calls shown directly inside a sub-agent card before
/// earlier finished child calls fold behind a compact nested pill.
const DIRECT_CHILD_LIMIT: usize = 3;

/// Builds a parent -> children adjacency list for `calls`, guarding against cycles.
/// Index `calls.len()` holds root indices (calls with no parent in `calls`).
pub fn tool_tree(calls: &[&ToolCallRecord]) -> Vec<Vec<usize>> {
    let by_id: HashMap<_, _> = calls.iter().enumerate().map(|(i, tool)| (tool.id.as_str(), i)).collect();
    let parents: Vec<_> = calls.iter().map(|tool| tool.parent_id.as_deref().and_then(|id| by_id.get(id).copied())).collect();
    let root = calls.len();
    let mut tree = vec![Vec::new(); root + 1];
    for (index, &parent) in parents.iter().enumerate() {
        let mut next = parent;
        for _ in 0..8 {
            match next {
                Some(i) if i != index => next = parents[i],
                _ => break,
            }
        }
        let parent = if next.is_none() { parent.unwrap_or(root) } else { root };
        tree[parent].push(index);
    }
    tree
}

/// Controls which sub-agents are shown when their section follows the settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SubagentVisibility {
    ActiveOnly,
    #[default]
    ActiveOrIdle,
    Collapsed,
}

/// Use the existing tool statuses for card styling: Pending is Idle, InProgress is Active,
/// and both terminal statuses are Finished (with failures still marked).
fn tool_activity(
    calls: &[&ToolCallRecord],
    tree: &[Vec<usize>],
    waiting_for: &[&str],
    statuses: &mut [ToolCallStatus],
    index: usize,
) -> (bool, bool) {
    let tool = &calls[index];
    let mut running = false;
    let mut waiting = false;
    for &child in &tree[index] {
        let (child_running, child_waiting) = tool_activity(calls, tree, waiting_for, statuses, child);
        running |= child_running;
        waiting |= child_waiting;
    }
    let own = if tool.status.is_active() && waiting_for.contains(&tool.id.as_str()) {
        ToolCallStatus::Pending
    } else {
        tool.status
    };
    if tool.is_sub_agent() {
        statuses[index] = if running {
            ToolCallStatus::InProgress
        } else if waiting {
            ToolCallStatus::Pending
        } else {
            own
        };
        (statuses[index] == ToolCallStatus::InProgress, statuses[index] == ToolCallStatus::Pending)
    } else {
        (running || own == ToolCallStatus::InProgress, waiting || own == ToolCallStatus::Pending)
    }
}

fn collect_subtree(tree: &[Vec<usize>], index: usize, depth: usize, out: &mut Vec<usize>) {
    if depth > 8 {
        return;
    }
    out.push(index);
    if let Some(children) = tree.get(index) {
        for &child in children {
            collect_subtree(tree, child, depth + 1, out);
        }
    }
}

/// Partition of an assistant message's `tool_calls` into regular tools, background shell
/// commands and sub-agents.
#[derive(Debug, Clone)]
pub struct ToolPartition {
    pub tree: Vec<Vec<usize>>,
    /// Root indices of non-subagent tool calls.
    pub regular_roots: Vec<usize>,
    /// All indices belonging to non-subagent tool subtrees (for accurate tool counts).
    pub regular_all: Vec<usize>,
    /// Root indices of shell commands left running in the background.
    pub background_roots: Vec<usize>,
    statuses: Vec<ToolCallStatus>,
    /// Root indices of active sub-agents.
    pub active_subagents: Vec<usize>,
    /// Root indices of idle sub-agents.
    pub idle_subagents: Vec<usize>,
    /// Root indices of finished sub-agents.
    pub finished_subagents: Vec<usize>,
}

impl ToolPartition {
    pub fn partition(calls: &[&ToolCallRecord], waiting_for: &[&str]) -> Self {
        let tree = tool_tree(calls);
        let mut regular_roots = Vec::new();
        let mut regular_all = Vec::new();
        let mut background_roots = Vec::new();
        let mut active_subagents = Vec::new();
        let mut idle_subagents = Vec::new();
        let mut finished_subagents = Vec::new();
        let mut statuses: Vec<_> = calls.iter().map(|tool| tool.status).collect();

        for &root in &tree[calls.len()] {
            tool_activity(calls, &tree, waiting_for, &mut statuses, root);
            if calls[root].is_sub_agent() {
                match statuses[root] {
                    ToolCallStatus::InProgress => active_subagents.push(root),
                    ToolCallStatus::Pending => idle_subagents.push(root),
                    ToolCallStatus::Completed | ToolCallStatus::Failed => finished_subagents.push(root),
                }
            } else if calls[root].is_background_shell() {
                background_roots.push(root);
            } else {
                regular_roots.push(root);
                collect_subtree(&tree, root, 0, &mut regular_all);
            }
        }

        Self { tree, regular_roots, regular_all, background_roots, statuses, active_subagents, idle_subagents, finished_subagents }
    }

    pub fn has_regular_tools(&self) -> bool {
        !self.regular_roots.is_empty()
    }

    pub fn has_subagents(&self) -> bool {
        !self.active_subagents.is_empty() || !self.idle_subagents.is_empty() || !self.finished_subagents.is_empty()
    }

    pub fn status(&self, index: usize) -> ToolCallStatus {
        self.statuses[index]
    }

    /// Show active cards first, followed by idle and finished cards when allowed.
    pub fn visible_subagents(&self, mode: SubagentVisibility, expanded: bool) -> impl Iterator<Item = usize> + '_ {
        let active = expanded || mode != SubagentVisibility::Collapsed;
        let idle = expanded || mode == SubagentVisibility::ActiveOrIdle;
        self.active_subagents.iter().copied().filter(move |_| active)
            .chain(self.idle_subagents.iter().copied().filter(move |_| idle))
            .chain(self.finished_subagents.iter().copied().filter(move |_| expanded))
    }
}

/// Renders the status counts and lets the user reveal every card that the settings hide.
pub fn show_subagents_fold_header(
    ui: &mut Ui,
    t: &Tokens,
    part: &ToolPartition,
    mode: SubagentVisibility,
    fx_clock: Fx,
) -> bool {
    let active = part.active_subagents.len();
    let idle = part.idle_subagents.len();
    let finished = part.finished_subagents.len();
    let failed = part.finished_subagents.iter().filter(|&&i| part.status(i) == ToolCallStatus::Failed).count();
    let total = active + idle + finished;
    let label = if total == 1 { "1 sub-agent".to_owned() } else { format!("{total} sub-agents") };
    let tone = t.fx.agent[1];
    let pulse = (active > 0).then_some((t.info, fx_clock));
    let tags = [
        (active, "active", t.info),
        (idle, "idle", t.muted),
        (finished - failed, "finished", t.muted),
        (failed, "failed", t.danger),
    ];
    let tags: Vec<_> = tags.into_iter().filter(|(count, _, _)| *count > 0)
        .map(|(count, status, color)| (format!("{count} {status}"), color)).collect();
    let badges: Vec<_> = tags.iter().map(|(text, color)| FoldBadge { text, color: *color }).collect();

    if part.visible_subagents(mode, false).count() == total {
        chat_fold::show_status_pill(ui, Icon::Spark, tone, &label, &badges, pulse);
        return false;
    }

    // Remember the manual expansion only for the current visibility setting.
    let id = ui.make_persistent_id("subagents-open");
    let mut expanded = chat_fold::fold_value(ui.ctx(), id, (mode, false)).1;
    if chat_fold::show_fold_pill(ui, expanded, Icon::Spark, tone, &label, &badges, pulse) {
        expanded = !expanded;
        chat_fold::set_fold_value(ui.ctx(), id, (mode, false), (mode, expanded));
    }
    expanded
}

/// Split of a sub-agent's nested child tool calls so long-running sub-agents stay compact on
/// mobile: earlier finished child calls fold behind a compact pill while active calls and the
/// latest call stay directly visible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentChildrenSplit {
    pub earlier_finished: Vec<usize>,
    pub visible_direct: Vec<usize>,
}

pub fn split_subagent_children(calls: &[&ToolCallRecord], children: &[usize]) -> SubagentChildrenSplit {
    if children.len() <= DIRECT_CHILD_LIMIT {
        return SubagentChildrenSplit {
            earlier_finished: Vec::new(),
            visible_direct: children.to_vec(),
        };
    }
    let last_pos = children.len() - 1;
    let mut earlier_finished = Vec::new();
    let mut visible_direct = Vec::new();
    for (pos, &idx) in children.iter().enumerate() {
        let is_active = calls.get(idx).is_some_and(|c| c.status.is_active());
        if is_active || pos == last_pos {
            visible_direct.push(idx);
        } else {
            earlier_finished.push(idx);
        }
    }
    SubagentChildrenSplit { earlier_finished, visible_direct }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::acp::ToolCallKind;
    use std::time::Instant;

    fn call(id: &str, title: &str, kind: ToolCallKind, status: ToolCallStatus, parent_id: Option<&str>) -> ToolCallRecord {
        ToolCallRecord {
            id: id.into(),
            title: title.into(),
            kind,
            status,
            raw_input: String::new(),
            raw_output: String::new(),
            diff_preview: None,
            locations: Vec::new(),
            parent_id: parent_id.map(str::to_owned),
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: None,
            expanded: false,
        }
    }

    #[test]
    fn partitions_regular_tools_and_subagents_cleanly() {
        let owned = [
            call("r1", "Read a.rs", ToolCallKind::Read, ToolCallStatus::Completed, None),
            call("s1", "Sub-agent (Explore): scan", ToolCallKind::Agent, ToolCallStatus::InProgress, None),
            call("s1-c1", "Grep TODO", ToolCallKind::Search, ToolCallStatus::Completed, Some("s1")),
            call("s2", "Sub-agent (Build): test", ToolCallKind::Agent, ToolCallStatus::Completed, None),
            call("s3", "Sub-agent: lint", ToolCallKind::Agent, ToolCallStatus::Failed, None),
            call("r2", "Edit b.rs", ToolCallKind::Edit, ToolCallStatus::Completed, None),
        ];
        let calls: Vec<&ToolCallRecord> = owned.iter().collect();

        let part = ToolPartition::partition(&calls, &[]);
        assert_eq!(part.regular_roots, [0, 5]);
        assert_eq!(part.active_subagents, [1]);
        assert_eq!(part.finished_subagents, [3, 4]);
    }

    #[test]
    fn visibility_tracks_waiting_and_finished_subagents() {
        let calls = [
            call("active", "Sub-agent", ToolCallKind::Agent, ToolCallStatus::InProgress, None),
            call("child", "Run tests", ToolCallKind::Execute, ToolCallStatus::InProgress, Some("active")),
            call("idle", "Sub-agent", ToolCallKind::Agent, ToolCallStatus::Pending, None),
            call("done", "Sub-agent", ToolCallKind::Agent, ToolCallStatus::Completed, None),
        ];
        let records: Vec<_> = calls.iter().collect();
        let part = ToolPartition::partition(&records, &[]);
        let visible = |mode, expanded| part.visible_subagents(mode, expanded).collect::<Vec<_>>();
        assert_eq!(visible(SubagentVisibility::ActiveOnly, false), [0]);
        assert_eq!(visible(SubagentVisibility::ActiveOrIdle, false), [0, 2]);
        assert!(visible(SubagentVisibility::Collapsed, false).is_empty());
        assert_eq!(visible(SubagentVisibility::Collapsed, true), [0, 2, 3]);

        let waiting = ToolPartition::partition(&records, &["child"]);
        assert_eq!(waiting.idle_subagents, [0, 2]);
        assert!(waiting.active_subagents.is_empty());
    }

    #[test]
    fn split_subagent_children_keeps_active_and_latest_visible() {
        let owned = [
            call("c0", "cmd 0", ToolCallKind::Other, ToolCallStatus::Completed, Some("s")),
            call("c1", "cmd 1", ToolCallKind::Other, ToolCallStatus::Completed, Some("s")),
            call("c2", "cmd 2", ToolCallKind::Other, ToolCallStatus::InProgress, Some("s")),
            call("c3", "cmd 3", ToolCallKind::Other, ToolCallStatus::Completed, Some("s")),
            call("c4", "cmd 4", ToolCallKind::Other, ToolCallStatus::Completed, Some("s")),
        ];
        let calls: Vec<&ToolCallRecord> = owned.iter().collect();
        let split = split_subagent_children(&calls, &[0, 1, 2, 3, 4]);
        assert_eq!(split.earlier_finished, [0, 1, 3]);
        assert_eq!(split.visible_direct, [2, 4]);

        let small = split_subagent_children(&calls, &[0, 1, 2]);
        assert!(small.earlier_finished.is_empty());
        assert_eq!(small.visible_direct, [0, 1, 2]);
    }
}
