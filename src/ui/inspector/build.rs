//! Build: the project's own commands (`ui::tasks`) as buttons, each run in a terminal tab. What
//! the project or this computer lacks is left out or says what to install.

use egui::{Rect, Sense, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::card::{self, Head, put};
use super::{Act, Row, Section, View};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::style::Tokens;
use crate::ui::tasks::{FILE, Outcome, Slot, Task, shown};
use crate::ui::typography::{Ink, META, TEXT};
use crate::ui::widgets::{self, Btn};

const BUTTON_H: f32 = 32.0;
const GAP: f32 = 6.0;

fn icon(slot: Slot) -> Icon {
    match slot {
        Slot::Build => Icon::Wrench,
        Slot::Run => Icon::Bolt,
        Slot::Test => Icon::Check,
        Slot::Debug => Icon::Search,
        Slot::Profile => Icon::Chart,
        Slot::Named(_) => Icon::Terminal,
    }
}

pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let tasks = v.tasks;
    let running = tasks.history().iter().any(|run| run.outcome == Outcome::Running);
    let head = Head {
        section: Section::Build,
        icon: Icon::Wrench,
        title: "Build",
        meta: if running { "Running".into() } else { tasks.project.as_ref().map(|p| p.kind.to_owned()).unwrap_or_default() },
        meta_ink: if running { Ink::Success } else { Ink::Muted },
        progress: None,
    };
    card::card(ui, v, acts, head, |ui, acts| {
        let t = v.t;
        let Some(project) = &tasks.project else {
            card::empty(ui, "No project here. Open a folder with a Cargo.toml, package.json, go.mod, Makefile or similar, or have the agent list its commands.", t);
            ask(ui, "Ask the agent to set it up", t, acts);
            return;
        };
        let (line, resp) = card::row(ui, 18.0, Sense::hover());
        put(ui.painter(), TEXT.galley_ellipsized(ui, &project.name, t.ink(Ink::Secondary), line.width()), line.left(), line.center().y);
        resp.tip(project.dir.to_string_lossy());

        for pair in project.slots().chunks(2) {
            let (row, _) = card::row(ui, BUTTON_H, Sense::hover());
            let width = (row.width() - GAP) / 2.0;
            for (i, slot) in pair.iter().copied().enumerate() {
                let rect = Rect::from_min_size(pos2(row.left() + i as f32 * (width + GAP), row.top()), vec2(width, BUTTON_H));
                let Some(task) = project.task(slot) else { continue };
                let kind = if slot == Slot::Build { Btn::Primary } else { Btn::Secondary };
                let ready = matches!(task, Task::Ready(_));
                v.ring(ui, Row::Task(slot), rect, t.surface.ctrl_radius);
                let button = widgets::button(ui, rect, kind, t.surface.ctrl_radius, Some((icon(slot), 14.0)), slot.label(), ready, t);
                match task {
                    Task::Ready(launch) => {
                        let keys = slot.keys().map(|k| format!(" ({k})")).unwrap_or_default();
                        if button.tip(format!("{}{keys}", shown(launch))).clicked() {
                            acts.push(Act::Task(slot));
                        }
                    }
                    Task::Missing(what) => {
                        button.disabled_tip(what);
                    }
                }
            }
        }
        if project.has_release {
            let mut release = tasks.release;
            let top = ui.cursor().min;
            let changed = crate::ui::menus::checkbox(ui, &mut release, "Optimised (release) build", t);
            v.ring(ui, Row::Release, Rect::from_min_max(top, pos2(top.x + ui.available_width(), ui.cursor().min.y)), t.surface.ctrl_radius);
            if changed {
                acts.push(Act::SetRelease(release));
            }
        }
        if let Some(problem) = &project.problem {
            let g = META.galley_wrapped(ui, problem, t.ink(Ink::Warning), ui.available_width());
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, t.muted);
        }
        if project.problem.is_some() {
            ask(ui, "Ask the agent to fix it", t, acts);
        }
        // The last run of each, newest first; a click goes to its tab.
        for run in tasks.history() {
            let (rect, resp) = card::row(ui, 22.0, Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, t.surface.ctrl_radius, t.hover);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let (mark, ink, text) = match run.outcome {
                Outcome::Running => (Icon::Clock, Ink::AccentStrong, format!("{} running", run.slot.label())),
                Outcome::Passed(secs) => (Icon::Check, Ink::Success, format!("{} finished · {secs} s", run.slot.label())),
                Outcome::Failed(Some(code), secs) => (Icon::Alert, Ink::Danger, format!("{} failed (exit {code}) · {secs} s", run.slot.label())),
                Outcome::Failed(None, _) => (Icon::Alert, Ink::Danger, format!("{} stopped", run.slot.label())),
            };
            paint_icon(ui.painter(), mark, pos2(rect.left() + 8.0, rect.center().y), 12.0, t.ink(ink));
            put(ui.painter(), META.galley_ellipsized(ui, &text, t.ink(Ink::Secondary), rect.width() - 24.0), rect.left() + 20.0, rect.center().y);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
            if resp.tip("Go to its tab").clicked() {
                acts.push(Act::ShowTask(run.slot));
            }
        }
    });
}

/// Hands the project's list to its agent, which writes and keeps it.
fn ask(ui: &mut Ui, label: &str, t: &Tokens, acts: &mut Vec<Act>) {
    let (row, _) = card::row(ui, BUTTON_H, Sense::hover());
    let button = widgets::button(ui, row, Btn::Secondary, t.surface.ctrl_radius, Some((Icon::Wrench, 14.0)), label, true, t);
    if button.tip(format!("Writes the request for {FILE} into the message, for you to send")).clicked() {
        acts.push(Act::AskTasks);
    }
}
