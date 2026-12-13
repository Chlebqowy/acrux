//! What a turn used, under its replies: skills, subagents and the files it modified. The same
//! extraction Acrux's conversation uses (`acrux::ui::chat_files`, `conversation::touched`), drawn
//! as plain lines (no folding).

use std::cell::RefCell;

use acrux::orbit::acp::ToolCallStatus;
use acrux::orbit::backend::BackendKind;
use acrux::orbit::state::{AppState, ToolCallRecord, truncate_ellipsis, truncate_middle_path};
use acrux::ui::chat_files;
use acrux::ui::chat_fold::FilesFoldMode;
use acrux::ui::chat_subagents::SubagentVisibility;
use acrux::ui::conversation::touched;
use acrux::ui::prefs::Prefs;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::theme::Theme;

/// Files listed before "+ n more".
const MAX_FILES: usize = 8;

/// One turn: the user's prompt, its tool calls and the reply text.
#[derive(Default)]
pub struct Turn<'a> {
    pub prompts: Vec<&'a str>,
    pub tools: Vec<&'a ToolCallRecord>,
    pub markdown: String,
}

impl Turn<'_> {
    pub fn is_empty(&self) -> bool {
        self.tools.is_empty() && self.markdown.is_empty()
    }
}

/// The agent's skill names for one (agent, folder).
type KnownSkills = ((BackendKind, String), Vec<String>);

thread_local! {
    /// The agent's skill names per (agent, folder): found on disk, so looked up once.
    static KNOWN: RefCell<Option<KnownSkills>> = const { RefCell::new(None) };
}

fn known_skills(state: &AppState) -> Vec<String> {
    KNOWN.with(|known| {
        let key = (state.backend, state.cwd.clone());
        let mut known = known.borrow_mut();
        if known.as_ref().is_none_or(|(k, _)| *k != key) {
            let names = acrux::orbit::skills::discover(state.backend, &state.cwd).into_iter().map(|s| s.name).collect();
            *known = Some((key, names));
        }
        known.as_ref().map(|(_, names)| names.clone()).unwrap_or_default()
    })
}

/// Whether `tc` runs a subagent (Claude's Task/Agent, Antigravity's subagent calls).
fn is_subagent(tc: &ToolCallRecord) -> bool {
    format!("{:?}", tc.kind) == "Agent"
        || matches!(tc.title.as_str(), "Task" | "Agent")
        || tc.title.to_ascii_lowercase().contains("subagent")
}

/// A field of the call's JSON input.
fn input(tc: &ToolCallRecord, keys: &[&str]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(&tc.raw_input).ok()?;
    keys.iter().find_map(|k| v.get(k)?.as_str().map(str::to_owned))
}

/// The summary lines of `turn` (none when it used nothing).
pub fn summary(turn: &Turn<'_>, state: &AppState, prefs: &Prefs, width: usize, t: &Theme) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let label = |text: &str, glyph: &str, tone| {
        vec![
            Span::styled(format!("{glyph} "), Style::default().fg(tone)),
            Span::styled(text.to_string(), Style::default().fg(tone).add_modifier(Modifier::BOLD)),
        ]
    };

    let skills = touched::skills(turn.prompts.iter().copied(), turn.tools.iter().copied(), &known_skills(state));
    if !skills.is_empty() {
        let mut line = label("Skills", "◇", t.purple);
        line.push(Span::styled(
            format!("  {}", truncate_ellipsis(&skills.join(" · "), width.saturating_sub(10))),
            Style::default().fg(t.text_secondary),
        ));
        out.push(Line::from(line));
    }

    let agents: Vec<&&ToolCallRecord> = turn.tools.iter().filter(|tc| is_subagent(tc)).collect();
    if !agents.is_empty() {
        let mut head = label("Subagents", "◆", t.violet);
        head.push(Span::styled(format!(" {}", agents.len()), Style::default().fg(t.text_muted)));
        out.push(Line::from(head));
        let show_agent = |tc: &&&ToolCallRecord| match prefs.subagent_visibility {
            SubagentVisibility::Collapsed => false,
            SubagentVisibility::ActiveOnly => matches!(tc.status, ToolCallStatus::InProgress | ToolCallStatus::Pending),
            SubagentVisibility::ActiveOrIdle => !matches!(tc.status, ToolCallStatus::Failed),
        };
        for tc in agents.iter().filter(|tc| show_agent(tc)) {
            let (sym, tone) = match tc.status {
                ToolCallStatus::Completed => ("✓", t.success),
                ToolCallStatus::Failed => ("×", t.danger),
                ToolCallStatus::InProgress => (crate::ui::BUSY, t.info),
                ToolCallStatus::Pending => ("○", t.text_muted),
            };
            let kind = input(tc, &["subagent_type", "agent", "name"]).unwrap_or_else(|| tc.title.clone());
            let what = input(tc, &["description", "task", "prompt"]).unwrap_or_default();
            let what = truncate_ellipsis(what.lines().next().unwrap_or_default(), width.saturating_sub(kind.len() + 16));
            out.push(Line::from(vec![
                Span::styled(format!("  {sym} "), Style::default().fg(tone)),
                Span::styled(kind, Style::default().fg(t.text)),
                Span::styled(format!("  {what}"), Style::default().fg(t.text_secondary)),
                Span::styled(format!("  {}", tc.duration_label()), Style::default().fg(t.text_muted)),
            ]));
        }
    }

    let all_files = chat_files::extract_from_records(&turn.tools, &turn.markdown);
    let changed_only = matches!(
        prefs.files_fold_default,
        FilesFoldMode::CollapsedChangedOnly | FilesFoldMode::ChangedOnly
    );
    let collapsed = matches!(
        prefs.files_fold_default,
        FilesFoldMode::CollapsedChangedOnly | FilesFoldMode::Collapsed
    );
    let files: Vec<_> = all_files
        .into_iter()
        .filter(|f| !changed_only || f.is_changed())
        .collect();
    if !files.is_empty() {
        let (added, removed) = files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
        let title = if changed_only { "Files modified" } else { "Files touched" };
        let mut head = label(title, "Δ", t.warning);
        head.push(Span::styled(format!(" {}  ", files.len()), Style::default().fg(t.text_muted)));
        head.push(Span::styled(format!("+{added}"), Style::default().fg(t.success)));
        head.push(Span::styled(format!(" −{removed}"), Style::default().fg(t.danger)));
        out.push(Line::from(head));
        if !collapsed {
            for f in files.iter().take(MAX_FILES) {
                let counts = format!("+{} −{}", f.added, f.removed);
                let room = width.saturating_sub(f.name.chars().count() + counts.len() + 10);
                out.push(Line::from(vec![
                    Span::styled("  ", Style::default()),
                    Span::styled(f.name.clone(), Style::default().fg(t.text)),
                    Span::styled(format!("  +{}", f.added), Style::default().fg(t.success)),
                    Span::styled(format!(" −{}", f.removed), Style::default().fg(t.danger)),
                    Span::styled(format!("  {}", truncate_middle_path(&f.path, room)), Style::default().fg(t.text_muted)),
                ]));
            }
            if files.len() > MAX_FILES {
                out.push(Line::from(Span::styled(
                    format!("  + {} more", files.len() - MAX_FILES),
                    Style::default().fg(t.text_muted),
                )));
            }
        }
    }

    if !out.is_empty() {
        out.push(Line::from(""));
    }
    out
}
