//! General (the window and startup, applied at once) and Keys (the shortcut list). Desktop
//! additions: mobile has neither.

use egui::Ui;

use super::kit::{Input, checkbox, hint, input, pair, section, wip_row};
use crate::ui::Acrux;
use crate::ui::commands::{self, COMMANDS, Group};
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;

pub fn general(ui: &mut Ui, acrux: &mut Acrux, t: &Tokens) {
    let mut changed = false;
    let prefs = &mut acrux.prefs;
    section(ui, Category::Read, Icon::Sidebar, "Window", "Which panels are docked", t, |ui| {
        changed |= checkbox(ui, &mut prefs.show_sidebar, "Show the sidebar (Ctrl+B)", t);
        changed |= checkbox(ui, &mut prefs.show_inspector, "Show the inspector (Ctrl+I)", t);
        hint(ui, "The inspector also hides in windows narrower than 1100 points.", t);
    });
    section(ui, Category::Exec, Icon::Refresh, "Startup", "What Acrux opens with", t, |ui| {
        changed |= checkbox(ui, &mut prefs.restore_tabs, "Reopen last time's tabs and sessions", t);
    });
    section(ui, Category::Web, Icon::Copy, "Selection", "How text behaves", t, |ui| {
        if checkbox(ui, &mut prefs.copy_on_select, "Copy on select, like a terminal", t) {
            let on = prefs.copy_on_select;
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("acrux.copy_on_select"), on));
            changed = true;
        }
    });
    section(ui, Category::Exec, Icon::Folder, "Dotfiles", "A separate set for Acrux only", t, |ui| {
        if input(ui, "Dotfiles folder", &mut prefs.dotfiles, "Optional, e.g. ~/acrux-dotfiles", Input::Code, t).changed() {
            crate::ui::dotfiles::set(&prefs.dotfiles);
            changed = true;
        }
        hint(
            ui,
            "New terminals and editors read .bashrc, .zshrc, profile.ps1, init.cmd and .config/micro from here. \
             Your home folder is not touched.",
            t,
        );
    });
    if changed && acrux.demo.is_none() {
        acrux.prefs.save();
    }
}

/// The shortcuts, from `ui::commands` (the sidebar's menu shows the same table).
pub fn keys(ui: &mut Ui, t: &Tokens) {
    wip_row(ui, "Changing keys here", "Only a `--config` file can rebind them for now.", t);
    for group in Group::ALL {
        section(ui, Category::Search, Icon::Slash, group.label(), "", t, |ui| {
            for c in COMMANDS.iter().filter(|c| c.group == group) {
                let key = commands::key_label(c);
                let what = if c.slash.is_empty() { c.title.to_owned() } else { format!("{}  {}", c.title, c.slash) };
                pair(ui, &what, &key, t);
            }
        });
    }
}
