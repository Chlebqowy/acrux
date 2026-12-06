//! Sync (mobile's tab, over Deck's engine): cloud conversations in a private Git repository,
//! and agent config sync. `report` is the last run's output.

use egui::Ui;

use super::Ask;
use super::form::Form;
use super::kit::{Input, boxed, button, checkbox, field, hint, input, pill, pre, row, section, segmented};
use crate::orbit::sync::{BranchDirection, SetupAgent, SetupJob};
use crate::ui::cloud::Job;
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::widgets::Btn;

pub fn show(ui: &mut Ui, form: &mut Form, report: &str, t: &Tokens) -> Option<Ask> {
    let mut asked = None;
    let sub = "Sync chats across devices through one or more private Git repositories";
    section(ui, Category::Exec, Icon::Globe, "Cloud conversations", sub, t, |ui| {
        asked = locations(ui, form, t);
    });
    let sub = "Choose a base agent config and sync enabled agents as branches";
    section(ui, Category::Search, Icon::Branch, "Config sync", sub, t, |ui| {
        field(ui, "Git repository URL", t, |ui| {
            input(ui, "Setup repository", &mut form.sync_repo, "Detected from the base agent when blank", Input::Code, t);
        });
        field(ui, "Base config agent", t, |ui| {
            let labels = SetupAgent::ALL.map(SetupAgent::label);
            let mut selected = SetupAgent::ALL.iter().position(|agent| *agent == form.sync_base).unwrap_or(0);
            if segmented(ui, &labels, &mut selected, t) {
                form.sync_base = SetupAgent::ALL[selected];
                form.sync_enabled[selected] = true;
            }
        });
        let branches = [&mut form.claude_branch, &mut form.gemini_branch, &mut form.codex_branch];
        for (i, ((agent, branch), fallback)) in SetupAgent::ALL.into_iter().zip(branches).zip(["main", "gemini", "codex"]).enumerate() {
            let is_base = agent == form.sync_base;
            boxed(ui, t, |ui| {
                let title = format!("{} · ~/{}", agent.label(), agent.folder());
                if is_base {
                    hint(ui, &format!("{title} · Base"), t);
                } else {
                    checkbox(ui, &mut form.sync_enabled[i], &title, t);
                }
                if is_base || form.sync_enabled[i] {
                    field(ui, "Branch", t, |ui| input(ui, &format!("{} branch", agent.label()), branch, fallback, Input::Code, t));
                }
            });
        }
        checkbox(ui, &mut form.config_sync, "Auto-sync agent setup folders", t);
        row(ui, |ui| {
            for (label, job, kind) in [
                ("Pull & apply", SetupJob::Pull, Btn::Secondary),
                ("Commit & push", SetupJob::Push, Btn::Secondary),
                ("Sync configs now", SetupJob::Both, Btn::Secondary),
                ("Config status", SetupJob::Status, Btn::Ghost),
            ] {
                if button(ui, kind, None, label, true, t) {
                    asked = Some(Ask::ConfigSync(job));
                }
            }
        });
        boxed(ui, t, |ui| {
            field(ui, "Sync the base branch with another branch", t, |ui| {
                input(ui, "Other branch", &mut form.sync_merge_branch, "e.g. main-laptop", Input::Code, t);
            });
            let ready = !form.sync_merge_branch.trim().is_empty();
            row(ui, |ui| {
                for (label, direction, kind) in [
                    ("Merge into base", BranchDirection::IntoBase, Btn::Secondary),
                    ("Sync to branch", BranchDirection::ToOther, Btn::Secondary),
                    ("Two-way sync", BranchDirection::Both, Btn::Ghost),
                ] {
                    if button(ui, kind, None, label, ready, t) {
                        asked = Some(Ask::ConfigSync(SetupJob::Merge(direction)));
                    }
                }
            });
        });
        checkbox(ui, &mut form.lite_branches, "Publish lite branches for laptops and phones", t);
    });
    if !report.is_empty() {
        section(ui, Category::Read, Icon::Terminal, "Last result", "", t, |ui| pre(ui, report, t));
    }
    asked
}

/// Mobile's location pills and the selected location's settings.
fn locations(ui: &mut Ui, form: &mut Form, t: &Tokens) -> Option<Ask> {
    let mut asked = None;
    let mut add = false;
    row(ui, |ui| {
        for (i, location) in form.locations.iter().enumerate() {
            let name = if location.name.is_empty() { "Unnamed" } else { &location.name };
            if pill(ui, None, name, i == form.location, t) {
                form.location = i;
            }
        }
        add = pill(ui, Some(Icon::Plus), "Location", false, t);
    });
    if add {
        form.add_location();
    }
    let removable = form.locations.len() > 1;
    let auto_default = form.cloud;
    let index = form.location.min(form.locations.len().saturating_sub(1));
    let location = form.locations.get_mut(index)?;
    field(ui, "Location name", t, |ui| input(ui, "Location name", &mut location.name, "Primary / Work", Input::Text, t));
    field(ui, "Branch", t, |ui| input(ui, "Cloud branch", &mut location.branch, "main", Input::Code, t));
    field(ui, "Private Git repository URL", t, |ui| {
        input(ui, "Cloud repository", &mut location.repo_url, "https://github.com/you/orbit-cloud.git", Input::Code, t);
    });
    field(ui, "Local folder override (optional)", t, |ui| {
        input(ui, "Local folder", &mut location.local_path, "Default cloud folder", Input::Code, t);
    });
    checkbox(ui, &mut location.enabled, "Location enabled", t);
    let mut auto = location.auto_sync.unwrap_or(auto_default);
    if checkbox(ui, &mut auto, "Auto-sync in the background (startup, after turns, every 5 min)", t) {
        location.auto_sync = Some(auto);
    }
    let mut remove = false;
    row(ui, |ui| {
        let ready = !location.repo_url.trim().is_empty();
        if button(ui, Btn::Secondary, None, "Sync now", ready, t) {
            asked = Some(Ask::Cloud(Job::Sync));
        }
        if button(ui, Btn::Secondary, None, "Initialize repo", true, t) {
            asked = Some(Ask::Cloud(Job::Init));
        }
        if button(ui, Btn::Ghost, None, "Status", true, t) {
            asked = Some(Ask::Cloud(Job::Status));
        }
        if removable {
            remove = button(ui, Btn::Danger, None, "Remove", true, t);
        }
    });
    if remove {
        form.remove_location();
    }
    asked
}
