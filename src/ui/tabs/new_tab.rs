//! The new-tab picker used by Tab mode and the plus button.

use egui::{Event, Id, Key, Rect, Ui};

use super::{TabCmd, run};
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

fn choices() -> Vec<Choice> {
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
    rows.extend([
        Choice { name: "Current agent", shortcut: Some((Key::A, "A")), command: TabCmd::New(None) },
        Choice { name: "Editor", shortcut: Some((Key::E, "E")), command: TabCmd::NewEditor },
    ]);
    rows.extend(Shell::available().into_iter().map(|shell| Choice {
        name: shell.label(),
        shortcut: match shell {
            Shell::Default => Some((Key::T, "T")),
            Shell::GitBash => Some((Key::B, "B")),
            _ => None,
        },
        command: TabCmd::NewTerminal(shell),
    }));
    rows.push(Choice { name: "Files", shortcut: Some((Key::F, "F")), command: TabCmd::NewFiles });
    rows
}

pub(super) fn open(acrux: &mut Acrux, return_to: Option<usize>, from_plus: bool) {
    crate::ui::commands::close_all(acrux);
    acrux.overlay = Overlay::NewTab { index: 0, return_to, from_plus };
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

pub(super) fn keys(ui: &Ui, acrux: &mut Acrux) -> bool {
    let Overlay::NewTab { mut index, return_to, from_plus } = acrux.overlay else { return false };
    let rows = choices();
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
            run(acrux, choice.command.clone());
            return true;
        }
    }
    acrux.overlay = Overlay::NewTab { index, return_to, from_plus };
    false
}

fn reveal_id() -> Id {
    Id::unique("acrux-new-tab-reveal")
}

pub(super) fn show(ui: &Ui, acrux: &mut Acrux, tab_anchor: f32, plus: Rect) -> bool {
    let open = matches!(acrux.overlay, Overlay::NewTab { .. });
    let p = fx::presence(ui.ctx(), Id::unique("acrux-new-tab"), open, Motion::Float);
    let Overlay::NewTab { index, return_to, from_plus } = acrux.overlay else { return false };
    let choices = choices();
    let state = acrux.active_state();
    let active_agent = state.as_ref().map(|state| state.backend);
    let rows = choices
        .iter()
        .map(|choice| {
            let caption = match choice.command {
                TabCmd::New(kind) => {
                    let kind = kind.unwrap_or_else(|| {
                        state.as_deref().map_or(acrux.config.backend, |s| s.backend)
                    });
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
            }
        })
        .collect();
    let viewport = ui.ctx().content_rect().shrink(S2);
    let top = plus.bottom() + S2;
    let menu = List {
        rows,
        lit: Some(index),
        title: Some("New tab"),
        max_height: Some(viewport.bottom() - top),
        ..Default::default()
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
    let out = list::show(ui, "new-tab", t, &env, p, place, &menu, reveal, &mut String::new());
    if let Some(choice) = out.clicked.and_then(|selected| choices.get(selected)) {
        run(acrux, choice.command.clone());
        true
    } else if out.close
        || (out.outside
            && !ui.input(|input| input.pointer.interact_pos().is_some_and(|point| plus.contains(point))))
    {
        close(acrux, return_to)
    } else {
        false
    }
}
