//! Sync (mobile's tab, over Deck's engine): cloud conversations in a private Git repository,
//! and agent config sync. `report` is the last run's output.

use egui::Ui;

use super::Ask;
use super::form::Form;
use super::kit::{Input, button, checkbox, field, hint, input, pre, row, section, wip_buttons, wip_row};
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::widgets::Btn;

pub fn show(ui: &mut Ui, form: &mut Form, report: &str, t: &Tokens) -> Option<Ask> {
    let mut asked = None;
    let sub = "Sync chats across devices through a private Git repository";
    section(ui, Category::Exec, Icon::Globe, "Cloud conversations", sub, t, |ui| {
        field(ui, "Branch", t, |ui| input(ui, "Cloud branch", &mut form.cloud_branch, "main", Input::Code, t));
        field(ui, "Private Git repository URL", t, |ui| {
            input(ui, "Cloud repository", &mut form.cloud_repo, "https://github.com/you/orbit-cloud.git", Input::Code, t);
        });
        hint(ui, "Conversations are kept in ~/.orbit-cloud.", t);
        checkbox(ui, &mut form.cloud, "Auto-sync in the background (startup, after turns, every 5 min)", t);
        row(ui, |ui| {
            let ready = !form.cloud_repo.trim().is_empty();
            // The first run clones (or initialises) the repository.
            if button(ui, Btn::Secondary, None, "Sync now", ready, t) {
                asked = Some(Ask::CloudSync);
            }
            if button(ui, Btn::Ghost, None, "Status", true, t) {
                asked = Some(Ask::CloudStatus);
            }
        });
        wip_row(ui, "More locations and other folders", "Deck's engine syncs one repository in ~/.orbit-cloud.", t);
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
