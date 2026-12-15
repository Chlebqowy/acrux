//! Fold headers and nested cards for one assistant turn.
use super::*;

pub(super) struct ToolGroups<'a> {
    pub state: &'a AppState,
    pub t: &'a Tokens,
    pub fx: Fx,
    pub parts: &'a [(usize, Part, &'a ToolCallRecord)],
    pub tools: TurnTools<'a>,
    pub cursor: Option<usize>,
    pub clicked: bool,
    pub reading_mode: bool,
    pub guide_cards: &'a [Rect],
}

pub(super) enum Group {
    Regular { default_open: bool },
    Background,
}

struct ToolFold<'a> {
    members: &'a [usize],
    roots: &'a [usize],
    default_open: bool,
    id: &'static str,
    icon: Icon,
    category: Category,
    status: &'static str,
}

impl ToolGroups<'_> {
    pub fn show(&self, ui: &mut Ui, group: Group, reading: &mut Reading, cmds: &mut Vec<Cmd>) {
        let split = self.tools.split;
        let t = self.t;
        // Regular summaries include nested calls, but only roots get top-level cards.
        let fold = match group {
            Group::Regular { default_open } => ToolFold {
                members: &split.regular_all,
                roots: &split.regular_roots,
                default_open,
                id: "tools-open",
                icon: Icon::Wrench,
                category: Category::Other,
                status: "running",
            },
            Group::Background => ToolFold {
                members: &split.background_roots,
                roots: &split.background_roots,
                default_open: true,
                id: "background-open",
                icon: Icon::Terminal,
                category: Category::Exec,
                status: "starting",
            },
        };
        let summary = chat_fold::summarize_tool_indices(self.tools.calls, fold.members);
        let label = match group {
            Group::Regular { .. } => summary.label,
            Group::Background if summary.total == 1 => "1 background command".to_owned(),
            Group::Background => format!("{} background commands", summary.total),
        };
        let running_tag = (summary.running > 0).then(|| format!("{} {}", summary.running, fold.status));
        let failed_tag = (summary.failed > 0).then(|| format!("{} failed", summary.failed));
        let mut badges = Vec::with_capacity(2);
        if let Some(tag) = &running_tag {
            badges.push(FoldBadge { text: tag, color: t.info });
        }
        if let Some(tag) = &failed_tag {
            badges.push(FoldBadge { text: tag, color: t.danger });
        }

        if self.reading_mode
            && reading.reveal
            && self.cursor.is_some_and(|c| fold.members.iter().any(|&i| self.parts[i].0 == c))
        {
            chat_fold::set_open(ui.ctx(), ui.make_persistent_id(fold.id), fold.default_open, true);
        }
        let open = avoid_guide(ui, self.guide_cards, |ui| {
            FoldPill {
                id_salt: fold.id,
                default_open: fold.default_open,
                icon: fold.icon,
                tone: tool::tone(fold.category, t).0,
                label: &label,
                badges: &badges,
                pulse: (summary.running > 0).then_some((t.info, self.fx)),
            }
            .show(ui)
        })
        .inner;
        if open {
            ui.add_space(8.0);
            self.cards(ui, fold.roots, reading, cmds);
        }
    }

    pub fn subagents(&self, ui: &mut Ui, mode: SubagentVisibility, reading: &mut Reading, cmds: &mut Vec<Cmd>) {
        let split = self.tools.split;
        let visible_by_default: Vec<_> = split.visible_subagents(mode, false).collect();
        if self.reading_mode
            && reading.reveal
            && let Some(cursor) = self.cursor
            && split
                .visible_subagents(mode, true)
                .any(|i| self.parts[i].0 == cursor && !visible_by_default.contains(&i))
        {
            let id = ui.make_persistent_id("subagents-open");
            chat_fold::set_fold_value(ui.ctx(), id, (mode, false), (mode, true));
        }
        let expanded = avoid_guide(ui, self.guide_cards, |ui| {
            chat_subagents::show_subagents_fold_header(ui, self.t, split, mode, self.fx)
        })
        .inner;
        let visible: Vec<_> = split.visible_subagents(mode, expanded).collect();
        if !visible.is_empty() {
            ui.add_space(8.0);
            self.cards(ui, &visible, reading, cmds);
        }
    }

    fn cards(&self, ui: &mut Ui, roots: &[usize], reading: &mut Reading, cmds: &mut Vec<Cmd>) {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            for &root in roots {
                let (part_idx, part, _) = self.parts[root];
                draw_part(
                    ui,
                    self.state,
                    self.t,
                    self.fx,
                    part_idx,
                    part,
                    self.cursor,
                    self.clicked,
                    reading,
                    self.reading_mode,
                    self.guide_cards,
                    Some(self.tools),
                    cmds,
                );
            }
        });
    }
}
