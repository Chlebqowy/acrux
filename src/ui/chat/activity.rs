//! What an agent did in a reply, as mobile's three folds: tools used, sub-agents (running ones
//! always show; finished ones fold) and files. An opened item holds any mix of [`Detail`]s.

use egui::{CornerRadius, Rect, Shape, Ui, pos2, vec2};

use super::super::fx::Fx;
use super::super::icons::Icon;
use super::super::style::{S1, S2, S3, Tokens};
use super::super::tool::{self, Category, Face};
use super::super::typography::{CODE, CONTROL, Ink, TEXT};
use super::super::{markdown, paint};
use super::files::file_row;
use super::fold::{self, Badge, FilesMode, Pill};
use crate::orbit::acp::ToolCallStatus;

/// How many of a sub-agent's calls show before the earlier finished ones fold.
const DIRECT_CHILD_LIMIT: usize = 3;

/// One block inside an opened item.
#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    /// A labelled mono block (INPUT, OUTPUT).
    Code {
        label: String,
        text: String,
    },
    Diff(String),
    /// Tables, lists, links, highlighted code.
    Markdown(String),
    /// A labelled bar, `0.0..=1.0`.
    Progress {
        label: String,
        value: f32,
    },
}

/// A tool call, or a sub-agent with its own calls.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub category: Category,
    pub title: String,
    pub location: Option<String>,
    pub duration: String,
    pub status: ToolCallStatus,
    pub details: Vec<Detail>,
    /// A sub-agent's calls.
    pub children: Vec<Item>,
    /// A sub-agent's own words.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// `Written`, `Edited` or `Read`.
    pub action: String,
    pub path: String,
    pub added: u32,
    pub removed: u32,
}

impl File {
    pub fn changed(&self) -> bool {
        self.action != "Read"
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Activity {
    pub tools: Vec<Item>,
    pub subagents: Vec<Item>,
    pub files: Vec<File>,
}

fn running(item: &Item) -> bool {
    matches!(item.status, ToolCallStatus::InProgress | ToolCallStatus::Pending)
        || item.children.iter().any(running)
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn badge(n: usize, word: &str, color: egui::Color32) -> Option<Badge> {
    (n > 0).then(|| Badge { text: format!("{n} {word}"), color })
}

fn failed<'a>(items: impl IntoIterator<Item = &'a Item>) -> usize {
    items.into_iter().filter(|i| i.status == ToolCallStatus::Failed).count()
}

/// "N tools used".
pub fn tools(ui: &mut Ui, items: &[Item], t: &Tokens, fx: Fx) {
    if items.is_empty() {
        return;
    }
    let live = items.iter().filter(|i| running(i)).count();
    let badges: Vec<_> = [badge(live, "running", t.info), badge(failed(items), "failed", t.danger)]
        .into_iter()
        .flatten()
        .collect();
    let content = Pill {
        icon: Icon::Wrench,
        tone: t.muted,
        label: &format!("{} used", plural(items.len(), "tool")),
        badges: &badges,
        pulse: (live > 0).then_some((t.info, fx)),
    };
    if live > 0 {
        fx.animate(ui.ctx());
    }
    if fold::toggle(ui, "tools-open", content) {
        for (index, item) in items.iter().enumerate() {
            ui.push_id(("tool", index), |ui| card(ui, item, t, fx));
        }
    }
}

/// Running sub-agents always show; the pill folds only the finished ones.
pub fn subagents(ui: &mut Ui, items: &[Item], t: &Tokens, fx: Fx) {
    if items.is_empty() {
        return;
    }
    let active = items.iter().filter(|i| running(i)).count();
    let finished = items.len() - active;
    let label = if active == items.len() {
        plural(active, "active sub-agent")
    } else if active > 0 {
        format!("{} ({active} active)", plural(items.len(), "sub-agent"))
    } else {
        plural(items.len(), "sub-agent")
    };
    let finished_tag = badge(if active > 0 { finished } else { 0 }, "finished", t.muted);
    let badges: Vec<_> =
        [finished_tag, badge(failed(items), "failed", t.danger)].into_iter().flatten().collect();
    let content = Pill {
        icon: Icon::Spark,
        tone: t.fx.agent[1],
        label: &label,
        badges: &badges,
        pulse: (active > 0).then_some((t.info, fx)),
    };
    if active > 0 {
        fx.animate(ui.ctx());
    }
    let open = if finished == 0 {
        fold::pill(ui, None, content);
        false
    } else {
        fold::toggle(ui, "subagents-open", content)
    };
    // Active ones first.
    for live in [true, false] {
        for (index, item) in items.iter().enumerate() {
            if running(item) == live && (live || open) {
                ui.push_id(("agent", index), |ui| card(ui, item, t, fx));
            }
        }
    }
}

/// The file list: a summary pill, "Changed only" on mixed lists, then the rows.
pub fn files(ui: &mut Ui, files: &[File], cwd: &str, t: &Tokens, _fx: Fx) {
    if files.is_empty() {
        return;
    }
    let total = files.len();
    let modified = files.iter().filter(|f| f.changed()).count();
    let added: u32 = files.iter().map(|f| f.added).sum();
    let removed: u32 = files.iter().map(|f| f.removed).sum();
    let label = if modified == total {
        format!("{} modified", plural(total, "file"))
    } else if modified > 0 {
        format!("{total} files ({modified} modified)")
    } else {
        plural(total, "file")
    };
    let badges: Vec<_> = [(added, '+', t.success), (removed, '-', t.danger)]
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, sign, color)| Badge { text: format!("{sign}{n}"), color })
        .collect();
    let (icon, tone) = if modified > 0 { (Icon::Pencil, t.warning) } else { (Icon::File, t.info) };

    let id = ui.make_persistent_id("files-open");
    let mut mode = fold::get(ui, id, FilesMode::default());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let showing = files.iter().any(|f| mode.shows(f.changed()));
        let content = Pill { icon, tone, label: &label, badges: &badges, pulse: None };
        if fold::pill(ui, Some(showing), content) {
            mode = mode.toggle_main(modified);
            fold::set(ui, id, mode);
        }
        if modified > 0
            && modified < total
            && mode != FilesMode::Collapsed
            && fold::filter(ui, mode == FilesMode::ChangedOnly, tone, "Changed only", t)
        {
            mode = mode.toggle_changed_only();
            fold::set(ui, id, mode);
        }
    });
    if mode != FilesMode::Collapsed {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = S1;
            for file in files.iter().filter(|f| mode.shows(f.changed())) {
                file_row(ui, file, cwd, t);
            }
        });
    }
}

/// One tool or sub-agent card.
fn card(ui: &mut Ui, item: &Item, t: &Tokens, fx: Fx) {
    let id = ui.make_persistent_id("card-open");
    let open = fold::get(ui, id, false);
    let face = Face {
        category: item.category,
        title: &item.title,
        location: item.location.as_deref(),
        duration: &item.duration,
        status: item.status,
    };
    let nested = |ui: &mut Ui| {
        if !item.children.is_empty() || !item.note.is_empty() {
            children(ui, item, t, fx);
        }
    };
    let clicked = tool::shell(ui, face, !item.details.is_empty(), open, t, fx, nested, |ui| {
        for (index, part) in item.details.iter().enumerate() {
            ui.push_id(index, |ui| detail(ui, part, item.category, t));
        }
    });
    if clicked {
        fold::set(ui, id, !open);
        ui.ctx().request_repaint();
    }
}

/// `.subagent-body`: its calls (earlier finished ones folded) and its words, behind an agent bar.
fn children(ui: &mut Ui, item: &Item, t: &Tokens, fx: Fx) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin { left: 26, right: 8, top: 0, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(40.0));
            ui.spacing_mut().item_spacing.y = 6.0;
            let count = item.children.len();
            let folds =
                |i: usize, c: &Item| count > DIRECT_CHILD_LIMIT && !running(c) && i + 1 != count;
            let earlier: Vec<_> =
                item.children.iter().enumerate().filter(|(i, c)| folds(*i, c)).collect();
            if !earlier.is_empty() {
                let badges: Vec<_> =
                    badge(failed(earlier.iter().map(|(_, c)| *c)), "failed", t.danger)
                        .into_iter()
                        .collect();
                let label = plural(earlier.len(), "earlier tool");
                let content = Pill {
                    icon: Icon::Wrench,
                    tone: t.muted,
                    label: &label,
                    badges: &badges,
                    pulse: None,
                };
                if fold::toggle(ui, "earlier-open", content) {
                    for (index, child) in &earlier {
                        ui.push_id(index, |ui| card(ui, child, t, fx));
                    }
                }
            }
            for (index, child) in item.children.iter().enumerate().filter(|(i, c)| !folds(*i, c)) {
                ui.push_id(index, |ui| card(ui, child, t, fx));
            }
            if !item.note.is_empty() {
                ui.label(TEXT.rich(&item.note).color(t.ink(Ink::Muted)));
            }
        });
    let r = inner.response.rect;
    let bar =
        Rect::from_min_max(pos2(r.left() + 14.0, r.top()), pos2(r.left() + 16.0, r.bottom() - S2));
    ui.painter().set(
        slot,
        Shape::rect_filled(bar, CornerRadius::same(1), paint::fade(t.fx.agent[1], 0.45)),
    );
}

fn detail(ui: &mut Ui, part: &Detail, category: Category, t: &Tokens) {
    let (tone, _) = tool::tone(category, t);
    let width = ui.available_width() - 2.0 * S3;
    match part {
        Detail::Code { label, text } => {
            tool::block(ui, label, tone, CODE.job(text, t.ink(Ink::Secondary), width), t)
        }
        Detail::Diff(diff) => {
            let job = tool::diff_job(diff, 60, CODE, width, t, t.ink(Ink::Secondary));
            tool::block(ui, "DIFF", tone, job, t);
        }
        Detail::Markdown(source) => {
            ui.scope(|ui| markdown::show(ui, source, true, t));
        }
        Detail::Progress { label, value } => {
            ui.label(
                CONTROL
                    .rich(format!("{label}  {:.0}%", value * 100.0))
                    .color(t.ink(Ink::Secondary)),
            );
            let (bar, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 6.0), egui::Sense::hover());
            ui.painter().rect_filled(bar, 3.0, t.bar_track);
            let done = Rect::from_min_size(
                bar.min,
                vec2(bar.width() * value.clamp(0.0, 1.0), bar.height()),
            );
            ui.painter().rect_filled(done, 3.0, tone);
        }
    }
}
