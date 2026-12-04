//! Sub-agent partitioning, summary metadata, and fold header for chat messages.
//!
//! Copied 1:1 from Orbit mobile (`agy-pocket/android-egui/src/chat_subagents.rs`).
//! Mirrors the collapsible file-list pattern in [`crate::ui::chat_fold`], with one key difference:
//! active sub-agents (`Pending` / `InProgress`, or with an active nested child tool call) are
//! **always visible** and cannot be collapsed away. Only finished sub-agents (`Completed` /
//! `Failed`) collapse under the section pill.

use std::collections::HashMap;

use egui::Ui;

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

/// Whether the tool call at `index` (or any descendant in `tree`) is currently active.
pub fn is_subtree_active(calls: &[&ToolCallRecord], tree: &[Vec<usize>], index: usize) -> bool {
    is_subtree_active_depth(calls, tree, index, 0)
}

fn is_subtree_active_depth(calls: &[&ToolCallRecord], tree: &[Vec<usize>], index: usize, depth: usize) -> bool {
    if depth > 8 {
        return false;
    }
    let Some(tc) = calls.get(index) else {
        return false;
    };
    if tc.status.is_active() {
        return true;
    }
    tree.get(index)
        .is_some_and(|children| children.iter().any(|&c| is_subtree_active_depth(calls, tree, c, depth + 1)))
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

/// Partition of an assistant turn's tool calls into regular tools and sub-agents.
#[derive(Debug, Clone)]
pub struct ToolPartition {
    pub tree: Vec<Vec<usize>>,
    /// Root indices of non-subagent tool calls.
    pub regular_roots: Vec<usize>,
    /// All indices belonging to non-subagent tool subtrees (for accurate tool counts).
    pub regular_all: Vec<usize>,
    /// Root indices of active sub-agents (always visible).
    pub active_subagents: Vec<usize>,
    /// Root indices of finished sub-agents (collapsible).
    pub finished_subagents: Vec<usize>,
}

impl ToolPartition {
    pub fn partition(calls: &[&ToolCallRecord]) -> Self {
        let tree = tool_tree(calls);
        let mut regular_roots = Vec::new();
        let mut regular_all = Vec::new();
        let mut active_subagents = Vec::new();
        let mut finished_subagents = Vec::new();

        for &root in &tree[calls.len()] {
            if calls[root].is_sub_agent() {
                if is_subtree_active(calls, &tree, root) {
                    active_subagents.push(root);
                } else {
                    finished_subagents.push(root);
                }
            } else {
                regular_roots.push(root);
                collect_subtree(&tree, root, 0, &mut regular_all);
            }
        }

        Self { tree, regular_roots, regular_all, active_subagents, finished_subagents }
    }

    pub fn has_regular_tools(&self) -> bool {
        !self.regular_roots.is_empty()
    }

    pub fn has_subagents(&self) -> bool {
        !self.active_subagents.is_empty() || !self.finished_subagents.is_empty()
    }

    pub fn subagents_summary(&self, calls: &[&ToolCallRecord]) -> SubagentsSummary {
        let active = self.active_subagents.len();
        let finished = self.finished_subagents.len();
        let total = active + finished;
        let failed = self
            .finished_subagents
            .iter()
            .filter(|&&i| calls.get(i).is_some_and(|tc| tc.status == ToolCallStatus::Failed))
            .count();

        let label = if active == total {
            if total == 1 {
                "1 active sub-agent".into()
            } else {
                format!("{total} active sub-agents")
            }
        } else if active > 0 {
            format!("{total} sub-agents ({active} active)")
        } else if total == 1 {
            "1 sub-agent".into()
        } else {
            format!("{total} sub-agents")
        };

        SubagentsSummary { total, active, finished, failed, label }
    }

    /// Returns the ordered sub-agent indices to display: active sub-agents are **always**
    /// included first, followed by finished sub-agents when `finished_open` is `true`.
    pub fn visible_subagents(&self, finished_open: bool) -> Vec<usize> {
        let extra = if finished_open { self.finished_subagents.len() } else { 0 };
        let mut out = Vec::with_capacity(self.active_subagents.len() + extra);
        out.extend_from_slice(&self.active_subagents);
        if finished_open {
            out.extend_from_slice(&self.finished_subagents);
        }
        out
    }
}

/// Aggregated metadata for a turn's sub-agents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentsSummary {
    pub total: usize,
    pub active: usize,
    pub finished: usize,
    pub failed: usize,
    pub label: String,
}

impl SubagentsSummary {
    /// Whether any finished sub-agents exist that can be collapsed/expanded.
    pub fn has_collapsible(&self) -> bool {
        self.finished > 0
    }
}

/// Renders the sub-agents section header and returns whether finished sub-agents should be shown.
///
/// - When all sub-agents are active (`summary.finished == 0`), renders a non-collapsible status
///   pill (no chevron) so active sub-agents stay permanently visible.
/// - When finished sub-agents exist (`summary.finished > 0`), renders a clickable `FoldPill`
///   controlling **only** the finished sub-agents (with a `"N finished"` hint badge when mixed
///   with active sub-agents).
pub fn show_subagents_fold_header(
    ui: &mut Ui,
    t: &Tokens,
    summary: &SubagentsSummary,
    default_finished_open: bool,
    fx_clock: Fx,
) -> bool {
    let tone = t.fx.agent[1];
    let pulse = (summary.active > 0).then_some((t.info, fx_clock));

    if !summary.has_collapsible() {
        chat_fold::show_status_pill(ui, Icon::Spark, tone, &summary.label, &[], pulse);
        return false;
    }

    let finished_tag = (summary.active > 0).then(|| format!("{} finished", summary.finished));
    let failed_tag = (summary.failed > 0).then(|| format!("{} failed", summary.failed));
    let mut badges = Vec::with_capacity(2);
    if let Some(tag) = &finished_tag {
        badges.push(FoldBadge { text: tag, color: t.muted });
    }
    if let Some(tag) = &failed_tag {
        badges.push(FoldBadge { text: tag, color: t.danger });
    }

    let id = ui.make_persistent_id("subagents-open");
    let mut finished_open = chat_fold::is_open(ui.ctx(), id, default_finished_open);
    if chat_fold::show_fold_pill(ui, finished_open, Icon::Spark, tone, &summary.label, &badges, pulse) {
        finished_open = !finished_open;
        chat_fold::set_open(ui.ctx(), id, default_finished_open, finished_open);
    }
    finished_open
}

/// Split of a sub-agent's nested child tool calls so long-running sub-agents stay compact:
/// earlier finished child calls fold behind a compact pill while active calls and the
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

        let part = ToolPartition::partition(&calls);
        assert_eq!(part.regular_roots, [0, 5]);
        assert_eq!(part.regular_all, [0, 5]);
        assert_eq!(part.active_subagents, [1]);
        assert_eq!(part.finished_subagents, [3, 4]);

        let summary = part.subagents_summary(&calls);
        assert_eq!(summary.total, 3);
        assert_eq!(summary.active, 1);
        assert_eq!(summary.finished, 2);
        assert_eq!(summary.failed, 1);
        assert_eq!(summary.label, "3 sub-agents (1 active)");
        assert!(summary.has_collapsible());

        // Active sub-agents are ALWAYS returned even when finished are collapsed.
        assert_eq!(part.visible_subagents(false), [1]);
        assert_eq!(part.visible_subagents(true), [1, 3, 4]);
    }

    #[test]
    fn subagent_with_active_child_counts_as_active() {
        let owned = [
            call("s1", "Sub-agent: work", ToolCallKind::Agent, ToolCallStatus::Completed, None),
            call("s1-c1", "Run cargo test", ToolCallKind::Execute, ToolCallStatus::InProgress, Some("s1")),
        ];
        let calls: Vec<&ToolCallRecord> = owned.iter().collect();
        let part = ToolPartition::partition(&calls);
        assert_eq!(part.active_subagents, [0]);
        assert!(part.finished_subagents.is_empty());

        let summary = part.subagents_summary(&calls);
        assert_eq!(summary.label, "1 active sub-agent");
        assert!(!summary.has_collapsible());
        assert_eq!(part.visible_subagents(false), [0]);
    }

    #[test]
    fn summary_labels_for_all_states() {
        let one_active = [call("s1", "Sub-agent: a", ToolCallKind::Agent, ToolCallStatus::Pending, None)];
        let refs: Vec<&ToolCallRecord> = one_active.iter().collect();
        let p = ToolPartition::partition(&refs);
        assert_eq!(p.subagents_summary(&refs).label, "1 active sub-agent");
        assert!(!p.subagents_summary(&refs).has_collapsible());

        let two_active = [
            call("s1", "Sub-agent: a", ToolCallKind::Agent, ToolCallStatus::InProgress, None),
            call("s2", "Sub-agent: b", ToolCallKind::Agent, ToolCallStatus::Pending, None),
        ];
        let refs: Vec<&ToolCallRecord> = two_active.iter().collect();
        let p = ToolPartition::partition(&refs);
        assert_eq!(p.subagents_summary(&refs).label, "2 active sub-agents");
        assert!(!p.subagents_summary(&refs).has_collapsible());

        let one_done = [call("s1", "Sub-agent: a", ToolCallKind::Agent, ToolCallStatus::Completed, None)];
        let refs: Vec<&ToolCallRecord> = one_done.iter().collect();
        let p = ToolPartition::partition(&refs);
        assert_eq!(p.subagents_summary(&refs).label, "1 sub-agent");
        assert!(p.subagents_summary(&refs).has_collapsible());

        let two_done = [
            call("s1", "Sub-agent: a", ToolCallKind::Agent, ToolCallStatus::Completed, None),
            call("s2", "Sub-agent: b", ToolCallKind::Agent, ToolCallStatus::Failed, None),
        ];
        let refs: Vec<&ToolCallRecord> = two_done.iter().collect();
        let p = ToolPartition::partition(&refs);
        let s = p.subagents_summary(&refs);
        assert_eq!((s.label.as_str(), s.failed), ("2 sub-agents", 1));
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
