//! Conversation display preferences, copied from Orbit mobile's Conversation UI tab.

use egui::Ui;

use super::kit::{field, hint, pill, row, section, segmented};
use crate::ui::chat_fold::FilesFoldMode;
use crate::ui::chat_subagents::SubagentVisibility;
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::Acrux;

pub(super) fn show(ui: &mut Ui, acrux: &mut Acrux, t: &Tokens) {
    let prefs = &mut acrux.prefs;
    let mut changed = false;
    section(
        ui,
        Category::Other,
        Icon::Chat,
        "Conversation UI",
        "Choose what appears by default in each message",
        t,
        |ui| {
            field(ui, "Skills & tools used", t, |ui| {
                let mut selected = usize::from(prefs.expand_tools_by_default);
                if segmented(ui, &["Collapsed", "Expanded"], &mut selected, t) {
                    prefs.expand_tools_by_default = selected == 1;
                    changed = true;
                }
            });
            field(ui, "Sub-agents", t, |ui| {
                row(ui, |ui| {
                    for (mode, label) in [
                        (SubagentVisibility::ActiveOnly, "Active only"),
                        (SubagentVisibility::ActiveOrIdle, "Active or idle"),
                        (SubagentVisibility::Collapsed, "Always collapsed"),
                    ] {
                        let selected = prefs.subagent_visibility == mode;
                        if pill(ui, None, label, selected, t) && !selected {
                            prefs.subagent_visibility = mode;
                            changed = true;
                        }
                    }
                });
                hint(ui, "Tap the sub-agent pill in chat to show all sub-agents.", t);
            });
            field(ui, "File list", t, |ui| {
                row(ui, |ui| {
                    for (mode, label) in [
                        (FilesFoldMode::CollapsedChangedOnly, "Collapsed, changed only"),
                        (FilesFoldMode::Collapsed, "Collapsed"),
                        (FilesFoldMode::ChangedOnly, "Changed only"),
                        (FilesFoldMode::Expanded, "Expanded"),
                    ] {
                        let selected = prefs.files_fold_default == mode;
                        if pill(ui, None, label, selected, t) && !selected {
                            prefs.files_fold_default = mode;
                            changed = true;
                        }
                    }
                });
                let text = match prefs.files_fold_default {
                    FilesFoldMode::CollapsedChangedOnly => "Hide all files until tapped, then show changed files only.",
                    FilesFoldMode::Collapsed => "Hide all files until tapped, then show every touched file.",
                    FilesFoldMode::ChangedOnly => "Start with only written, edited, or changed files visible.",
                    FilesFoldMode::Expanded => "Start with every touched file visible.",
                };
                hint(ui, text, t);
            });
        },
    );
    if changed && acrux.demo.is_none() {
        prefs.save();
    }
}
