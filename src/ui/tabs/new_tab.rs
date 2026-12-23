//! The new-tab picker used by Tab mode and the plus button. Its "App" row turns it to a second
//! page (`apps`): what an app tab should hold.

use egui::{Event, Id, Key, Rect, Ui};

use super::{TabCmd, apps, run};
use crate::ui::fx::{self, Env, Fx, Motion};
use crate::ui::menus::MENU_MAX_W;
use crate::ui::menus::list::{self, List, Place, Row};
use crate::ui::models;
use crate::ui::style::S2;
use crate::ui::terminal::Shell;
use crate::ui::{Acrux, Overlay, sidebar};

struct Choice {
    name: &'static str,
    shortcut: Option<(Key, &'static str)>,
    command: TabCmd,
}

/// The rows: agents first, or last in Manual mode.
fn choices(manual: bool) -> Vec<Choice> {
    let agent_keys = [(Key::Num1, "1"), (Key::Num2, "2"), (Key::Num3, "3"), (Key::Num4, "4")];
    let mut rows: Vec<_> = sidebar::AGENTS
        .into_iter()
        .zip(agent_keys)
        .map(|(agent, key)| Choice {
            name: agent.label(),
            shortcut: Some(key),
            command: TabCmd::New(Some(agent)),
        })
        .collect();
    rows.push(Choice { name: "Current agent", shortcut: Some((Key::A, "A")), command: TabCmd::NewAgent });
    let agents = rows.len();
    rows.extend([
        Choice { name: "Editor", shortcut: Some((Key::E, "E")), command: TabCmd::NewEditor },
    ]);
    rows.extend(Shell::available().into_iter().map(|shell| Choice {
        name: shell.label(),
        shortcut: match shell {
            Shell::Default => Some((Key::T, "T")),
            Shell::Bash => Some((Key::B, "B")),
            _ => None,
        },
        command: TabCmd::NewTerminal(shell),
    }));
    rows.push(Choice { name: "Files", shortcut: Some((Key::F, "F")), command: TabCmd::NewFiles });
    rows.push(Choice { name: "Git", shortcut: Some((Key::G, "G")), command: TabCmd::NewGit });
    rows.push(Choice { name: "Usage", shortcut: Some((Key::U, "U")), command: TabCmd::NewUsage });
    rows.push(Choice { name: "App", shortcut: Some((Key::P, "P")), command: TabCmd::PickApp });
    if manual {
        rows.rotate_left(agents);
    }
    rows
}

/// Opens the picker; `apps`: on its app page.
pub(super) fn open(acrux: &mut Acrux, return_to: Option<usize>, from_plus: bool, apps: bool) {
    crate::ui::commands::close_all(acrux);
    acrux.overlay = Overlay::NewTab { index: 0, return_to, from_plus, apps };
    if apps {
        apps::reset(&acrux.ctx);
    }
    acrux.focus_composer = false;
    acrux.ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
    acrux.ctx.data_mut(|d| d.remove::<usize>(reveal_id()));
    acrux.ctx.request_repaint();
}

fn close(acrux: &mut Acrux, return_to: Option<usize>) -> bool {
    if let Some(cursor) = return_to {
        acrux.overlay = Overlay::Tabs { cursor };
        false
    } else {
        acrux.overlay = Overlay::None;
        acrux.focus_composer = acrux.focused().is_some_and(|tab| tab.agent().is_some());
        acrux.tool_focused = None;
        true
    }
}

/// Runs a choice of the first page; "App" turns to the second instead.
fn choose(acrux: &mut Acrux, command: TabCmd) -> bool {
    if command == TabCmd::PickApp
        && let Overlay::NewTab { return_to, from_plus, .. } = acrux.overlay
    {
        acrux.overlay = Overlay::NewTab { index: 0, return_to, from_plus, apps: true };
        apps::reset(&acrux.ctx);
        acrux.ctx.data_mut(|d| d.remove::<usize>(reveal_id()));
        return false;
    }
    run(acrux, command);
    true
}

pub(super) fn keys(ui: &Ui, acrux: &mut Acrux) -> bool {
    let Overlay::NewTab { apps: true, .. } = acrux.overlay else { return page_keys(ui, acrux) };
    app_keys(ui, acrux)
}

/// The app page: ↑/↓ and Enter work the rows, Escape goes back; the rest is the command field's.
fn app_keys(ui: &Ui, acrux: &mut Acrux) -> bool {
    let Overlay::NewTab { mut index, return_to, from_plus, .. } = acrux.overlay else { return false };
    let take = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
    if take(Key::Escape) {
        acrux.overlay = Overlay::NewTab { index: 0, return_to, from_plus, apps: false };
        return false;
    }
    let picks = apps::picks(acrux);
    let len = picks.len().max(1);
    if take(Key::ArrowUp) {
        index = (index + len - 1) % len;
    } else if take(Key::ArrowDown) {
        index = (index + 1) % len;
    }
    let typing = ui.memory(|m| m.has_focus(list::custom_id())) && !apps::typed(ui.ctx()).trim().is_empty();
    if !typing
        && take(Key::Enter)
        && let Some(pick) = picks.get(index)
    {
        run(acrux, pick.command.clone());
        return true;
    }
    acrux.overlay = Overlay::NewTab { index, return_to, from_plus, apps: true };
    false
}

fn page_keys(ui: &Ui, acrux: &mut Acrux) -> bool {
    let Overlay::NewTab { mut index, return_to, from_plus, .. } = acrux.overlay else { return false };
    let rows = choices(acrux.prefs.manual_mode);
    index = index.min(rows.len() - 1);
    let mut keys = Vec::new();
    ui.input_mut(|input| {
        input.events.retain(|event| match event {
            Event::Key { key, pressed: true, modifiers, .. }
                if !modifiers.ctrl && !modifiers.command && !modifiers.alt =>
            {
                keys.push((*key, modifiers.shift));
                false
            }
            Event::Text(_) | Event::Paste(_) => false,
            _ => true,
        })
    });
    for (key, shift) in keys {
        let step = match key {
            Key::ArrowUp | Key::ArrowLeft | Key::H | Key::K => -1,
            Key::ArrowDown | Key::ArrowRight | Key::J | Key::L => 1,
            Key::Tab if shift => -1,
            Key::Tab => 1,
            _ => 0,
        };
        if step != 0 {
            index = index.saturating_add_signed(step).min(rows.len() - 1);
        } else if key == Key::Escape {
            return close(acrux, return_to);
        } else if let Some(choice) = if key == Key::Enter {
            rows.get(index)
        } else {
            rows.iter().find(|row| row.shortcut.is_some_and(|(direct, _)| direct == key))
        } {
            return choose(acrux, choice.command.clone());
        }
    }
    if let Overlay::NewTab { apps: false, .. } = acrux.overlay {
        acrux.overlay = Overlay::NewTab { index, return_to, from_plus, apps: false };
    }
    false
}

fn reveal_id() -> Id {
    Id::unique("acrux-new-tab-reveal")
}

pub(super) fn show(ui: &Ui, acrux: &mut Acrux, tab_anchor: f32, plus: Rect) -> bool {
    let open = matches!(acrux.overlay, Overlay::NewTab { .. });
    let p = fx::presence(ui.ctx(), Id::unique("acrux-new-tab"), open, Motion::Float);
    let Overlay::NewTab { index, return_to, from_plus, apps } = acrux.overlay else { return false };
    let choices = choices(acrux.prefs.manual_mode);
    let picks = if apps { apps::picks(acrux) } else { Vec::new() };
    let state = acrux.active_state();
    let active_agent = state.as_ref().map(|state| state.backend);
    let rows = choices
        .iter()
        .map(|choice| {
            let caption = match choice.command {
                TabCmd::New(_) | TabCmd::NewAgent => {
                    let kind = match choice.command {
                        TabCmd::New(Some(kind)) => kind,
                        _ => state.as_deref().map_or(acrux.config.backend, |s| s.backend),
                    };
                    Some(models::agent_caption(&acrux.config, state.as_deref(), kind))
                }
                _ => None,
            };
            let shortcut = choice.shortcut.map(|(_, key)| key.to_owned());
            let desc = [caption, shortcut].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            Row {
                key: choice.name.to_owned(),
                name: choice.name.to_owned(),
                desc,
                selected: matches!(choice.command, TabCmd::New(Some(kind)) if active_agent == Some(kind)),
                ..Default::default()
            }
        })
        .collect();
    let viewport = ui.ctx().content_rect().shrink(S2);
    let top = plus.bottom() + S2;
    let menu = if apps {
        List {
            rows: picks.iter().map(|pick| pick.row.clone()).collect(),
            lit: (!picks.is_empty()).then_some(index),
            title: Some("New app tab"),
            max_height: Some(viewport.bottom() - top),
            custom: true,
            custom_hint: Some("Command to run, e.g. notepad"),
            ..Default::default()
        }
    } else {
        List { rows, lit: Some(index), title: Some("New tab"), max_height: Some(viewport.bottom() - top), ..Default::default() }
    };
    let reveal = ui.data_mut(|data| {
        let changed = data.get_temp::<usize>(reveal_id()) != Some(index);
        data.insert_temp(reveal_id(), index);
        changed
    });
    let t = &acrux.tokens;
    let env =
        Env { t: &t.fx, frost: acrux.frost, busy: false, launching: false, fx: Fx::of(ui.ctx()) };
    let width = MENU_MAX_W.min(ui.max_rect().width()).min(viewport.width());
    let anchor = if from_plus { plus.left() } else { tab_anchor };
    let left = anchor.clamp(viewport.left(), viewport.right() - width);
    let place = (left, width, Place::Below(top));
    if apps && apps::take_focus(ui.ctx()) {
        ui.memory_mut(|m| m.request_focus(list::custom_id()));
    }
    let mut typed = if apps { apps::typed(ui.ctx()) } else { String::new() };
    let out = list::show(ui, if apps { "new-app-tab" } else { "new-tab" }, t, &env, p, place, &menu, reveal, &mut typed);
    if apps {
        apps::set_typed(ui.ctx(), typed);
    }
    if let Some(command) = out.custom.as_deref().and_then(apps::run_line) {
        run(acrux, command);
        true
    } else if let Some(pick) = out.clicked.filter(|_| apps).and_then(|selected| picks.get(selected)) {
        run(acrux, pick.command.clone());
        true
    } else if let Some(choice) = out.clicked.filter(|_| !apps).and_then(|selected| choices.get(selected)) {
        choose(acrux, choice.command.clone())
    } else if out.close
        || (out.outside
            && !ui.input(|input| input.pointer.interact_pos().is_some_and(|point| plus.contains(point))))
    {
        close(acrux, return_to)
    } else {
        false
    }
}
