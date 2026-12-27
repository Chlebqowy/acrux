//! General (the window and startup, applied at once) and Keys (the shortcut list). Desktop
//! additions: mobile has neither.

use egui::Ui;

use super::Ask;
use super::kit::{Input, button, checkbox, field, hint, input, pair, pre, row, section, segmented};
use crate::keymap::KeySpec;
use crate::ui::shortcuts::{self, Overrides};
use crate::ui::Acrux;
use crate::ui::commands::{self, COMMANDS, Group};
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::widgets::Btn;

pub fn general(ui: &mut Ui, acrux: &mut Acrux, t: &Tokens) -> Option<Ask> {
    let mut changed = false;
    let mut config_changed = false;
    let mut asked = None;
    let report = super::actions::read(&acrux.menus.form.report);
    section(ui, Category::Read, Icon::Sidebar, "Window", "Which panels are docked", t, |ui| {
        field(ui, "Built around", t, |ui| {
            let mut cur = usize::from(acrux.prefs.manual_mode);
            if segmented(ui, &["AI", "Manual"], &mut cur, t) {
                crate::ui::manual::set(acrux, cur == 1);
            }
        });
        hint(ui, "Manual puts files on the left and keeps agents in their own tabs; the inspector leads with a document and the project's build commands. Alt+M switches.", t);
        changed |= checkbox(ui, &mut acrux.prefs.show_sidebar, "Show the AI sidebar (Ctrl+Shift+B)", t);
        let mut files = acrux.prefs.show_files();
        if checkbox(ui, &mut files, "Show the file sidebar (Alt+Shift+B)", t) {
            acrux.prefs.set_show_files(files);
            changed = true;
        }
        changed |= checkbox(ui, &mut acrux.prefs.show_inspector, "Show the inspector (Ctrl+Shift+I)", t);
        hint(ui, "The inspector also hides in windows narrower than 1100 points.", t);
        field(ui, "New tabs open in", t, |ui| {
            let mut cur = usize::from(acrux.prefs.tabs_as_windows);
            if segmented(ui, &["This window", "A new window"], &mut cur, t) {
                acrux.prefs.tabs_as_windows = cur == 1;
                changed = true;
            }
        });
        hint(ui, "A new window leaves arranging to your window manager; a window then closes with its last tab. Alt+Shift+W opens one either way. Windows share the settings; panels and tabs are each window's own.", t);
        field(ui, "Around mode guide", t, |ui| {
            let mut cur = match acrux.prefs.guide_fit {
                crate::ui::fx::GuideFit::Morph => 0,
                crate::ui::fx::GuideFit::Shrink => 1,
            };
            if segmented(ui, &["Morph", "Shrink"], &mut cur, t) {
                acrux.prefs.guide_fit = if cur == 0 {
                    crate::ui::fx::GuideFit::Morph
                } else {
                    crate::ui::fx::GuideFit::Shrink
                };
                acrux.guide_fit_override = None;
                changed = true;
            }
        });
        hint(
            ui,
            "Morph routes borders and text around the floating mode guide; Shrink resizes the pane into a clean rectangle beside or below it. Alt+Shift+M toggles it live.",
            t,
        );
    });
    section(ui, Category::Exec, Icon::Refresh, "Startup", "What Acrux opens with", t, |ui| {
        changed |= checkbox(ui, &mut acrux.prefs.restore_tabs, "Reopen last time's windows, tabs and sessions", t);
        ui.add_enabled_ui(acrux.prefs.restore_tabs, |ui| {
            changed |= checkbox(ui, &mut acrux.prefs.autoresume, "Autoresume interrupted conversations", t);
        });
        config_changed |= checkbox(ui, &mut acrux.config.persist_agent_mode, "Remember the last agent mode", t);
    });
    section(ui, Category::Web, Icon::Mic, "Speech", "Dictation and reading aloud, on this computer", t, |ui| {
        crate::ui::voice::settings::form(ui, acrux, t);
    });
    let prefs = &mut acrux.prefs;
    section(ui, Category::Web, Icon::Copy, "Selection", "How text behaves", t, |ui| {
        if checkbox(ui, &mut prefs.copy_on_select, "Copy on select, like a terminal", t) {
            let on = prefs.copy_on_select;
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("acrux.copy_on_select"), on));
            changed = true;
        }
    });
    section(ui, Category::Agent, Icon::Alert, "Notifications", "When an agent finishes, asks or needs an approval", t, |ui| {
        changed |= checkbox(ui, &mut prefs.notify_in_app, "Cards for other tabs in the conversation's corner", t);
        if prefs.notify_in_app {
            let timeouts = crate::ui::notices::TIMEOUTS;
            let labels: Vec<&str> = timeouts.iter().map(|(_, label)| *label).collect();
            let mut cur = timeouts.iter().position(|(secs, _)| *secs == prefs.notify_timeout_secs).unwrap_or(labels.len());
            field(ui, "Cards fade out after", t, |ui| {
                if segmented(ui, &labels, &mut cur, t) {
                    prefs.notify_timeout_secs = timeouts[cur].0;
                    changed = true;
                }
            });
        }
        if checkbox(ui, &mut prefs.notify_system, "Desktop notifications while Acrux isn't focused", t) {
            crate::orbit::notify::set_system_enabled(prefs.notify_system);
            changed = true;
        }
        hint(ui, "The timer waits while a card is hovered or Acrux isn't focused. The newest card answers Alt+Shift+G (go to it), Alt+Shift+D (dismiss) and, for approvals, Alt+Shift+Y / Alt+Shift+N.", t);
    });
    section(ui, Category::Exec, Icon::Laptop, "App tabs", "Other apps' windows inside Acrux", t, |ui| {
        if cfg!(all(unix, not(target_os = "macos"))) {
            changed |= checkbox(ui, &mut prefs.run_on_x11, "Run on X11 (XWayland)", t);
            hint(ui, "Wayland doesn't let one app hold another's window. On X11 apps open inside their tabs. Restart Acrux to apply.", t);
        } else if cfg!(target_os = "macos") {
            hint(ui, "macOS keeps apps in their own windows: Acrux docks them over the tab. Allow Acrux under Privacy & Security > Accessibility.", t);
        } else {
            hint(ui, "New tab > App starts a command or takes over an open window. Apps running as administrator can't be held.", t);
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
    section(ui, Category::Web, Icon::Globe, "Acrux config in Git", "Settings, themes and dotfiles", t, |ui| {
        changed |= input(ui, "Config repository", &mut prefs.config_repo, "The ~/.claude repository when blank", Input::Code, t).changed();
        changed |= input(ui, "Config branch", &mut prefs.config_branch, "acrux-config", Input::Code, t).changed();
        row(ui, |ui| {
            if button(ui, Btn::Secondary, None, "Upload", true, t) {
                asked = Some(Ask::HostConfig(false));
            }
            if button(ui, Btn::Ghost, None, "Download and apply", true, t) {
                asked = Some(Ask::HostConfig(true));
            }
        });
        hint(ui, "Use a private repository. Bridge tokens, tabs and files that look like secrets are not uploaded.", t);
        if !report.is_empty() {
            pre(ui, &report, t);
        }
    });
    if changed && acrux.demo.is_none() {
        acrux.prefs.save();
    }
    if config_changed && acrux.demo.is_none() {
        acrux.config.save();
    }
    asked
}

/// The shortcuts, from `ui::commands` (the sidebar's menu shows the same table).
pub fn keys(ui: &mut Ui, overrides: &mut Overrides, t: &Tokens) {
    let base = shortcuts::configured(ui.ctx());
    if button(ui, Btn::Secondary, None, "Reset shortcuts", !overrides.is_empty(), t) {
        overrides.clear();
    }
    hint(ui, "Enter a shortcut such as Ctrl+Shift+K or F8. Clear a field to restore its original binding.", t);
    for group in Group::ALL {
        section(ui, Category::Search, Icon::Slash, group.label(), "", t, |ui| {
            for c in COMMANDS.iter().filter(|c| c.group == group) {
                let what = if c.slash.is_empty() { c.title.to_owned() } else { format!("{}  {}", c.title, c.slash) };
                let editable = KeySpec::parse(c.key).ok().filter(|key| {
                    c.run != commands::Run::Info && base.bindings.iter().any(|binding| binding.key == *key)
                });
                if let Some(key) = editable {
                    let original = key.to_string();
                    let mut value = overrides.get(&original).cloned().unwrap_or_default();
                    ui.push_id((c.title, c.slash, c.key), |ui| {
                        field(ui, &what, t, |ui| {
                            if input(ui, &what, &mut value, &original, Input::Code, t).changed() {
                                if value.trim().is_empty() {
                                    overrides.remove(&original);
                                } else {
                                    overrides.insert(original.clone(), value);
                                }
                            }
                        });
                    });
                } else {
                    pair(ui, &what, &commands::key_label(c), t);
                }
            }
        });
    }
}
