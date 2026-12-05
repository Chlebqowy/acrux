//! Sync (mobile's tab, over Deck's engine): cloud conversations in a private Git repository,
//! and agent config sync. `report` is the last run's output.

use egui::Ui;

use super::Ask;
use super::form::Form;
use super::kit::{Input, button, checkbox, field, input, pill, pre, row, section, wip_buttons, wip_row};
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
    let sub = "Keep ~/.claude and ~/.gemini in a Git repository";
    section(ui, Category::Search, Icon::Branch, "Config sync", sub, t, |ui| {
        field(ui, "Git repository URL", t, |ui| {
            input(ui, "Setup repository", &mut form.sync_repo, "Detected from ~/.claude when blank", Input::Code, t);
        });
        field(ui, "Claude branch (~/.claude)", t, |ui| {
            input(ui, "Claude branch", &mut form.claude_branch, "main", Input::Code, t);
        });
        field(ui, "Gemini branch (~/.gemini)", t, |ui| {
            input(ui, "Gemini branch", &mut form.gemini_branch, "gemini", Input::Code, t);
        });
        checkbox(ui, &mut form.config_sync, "Auto-sync agent setup folders", t);
        row(ui, |ui| {
            if button(ui, Btn::Secondary, None, "Sync configs now", true, t) {
                asked = Some(Ask::ConfigSync);
            }
            if button(ui, Btn::Ghost, None, "Config status", true, t) {
                asked = Some(Ask::ConfigStatus);
            }
        });
        let why = "The engine always syncs both ways, from the Claude config.";
        wip_buttons(ui, &["Pull & apply", "Commit & push"], why, t);
        wip_row(ui, "Codex configs and another base agent", "The engine syncs Claude and Gemini only.", t);
        wip_row(ui, "Merging with another branch", "Not in the engine yet: use git.", t);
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
