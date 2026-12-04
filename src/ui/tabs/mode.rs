//! Tab mode (Ctrl+Space): the keyboard works the strip. A cursor walks the tabs, which can be
//! moved, closed and pinned, and one key opens a new one. The card under the strip is its guide.

use egui::{Align2, Event, Key, Ui, vec2};

use super::{TabCmd, run};
use crate::orbit::backend::BackendKind;
use crate::ui::style::Tokens;
use crate::ui::terminal::Shell;
use crate::ui::mode::{Mode, card};
use crate::ui::widgets::key_card;
use crate::ui::{Acrux, Overlay, sidebar};

const MENU: [(&str, &str); 9] = [
    ("1", "Antigravity"),
    ("2", "Claude Code"),
    ("3", "Codex"),
    ("4", "Local LLM"),
    ("A", "Current agent"),
    ("E", "Editor"),
    ("T", "Terminal"),
    ("B", "Bash"),
    ("F", "Files"),
];

/// Opens tab mode on the active tab; asked again, leaves it.
pub fn enter(acrux: &mut Acrux) {
    if matches!(acrux.overlay, Overlay::Tabs { .. }) {
        acrux.overlay = Overlay::None;
        acrux.focus_composer = acrux.focused().is_some_and(|t| t.agent().is_some());
        acrux.tool_focused = None;
        return;
    }
    crate::ui::commands::close_all(acrux);
    acrux.overlay = Overlay::Tabs { cursor: acrux.active, menu: false };
    acrux.focus_composer = false;
    acrux.ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
}

/// Git Bash on Windows; elsewhere the user's own shell.
fn bash() -> Shell {
    Shell::available().into_iter().find(|s| *s == Shell::GitBash).unwrap_or_default()
}

/// The command a one-key "new tab" shortcut stands for.
fn new_tab(key: Key, menu: bool) -> Option<TabCmd> {
    Some(match key {
        Key::A => TabCmd::New(None),
        Key::B => TabCmd::NewTerminal(bash()),
        Key::F => TabCmd::NewFiles,
        Key::E if menu => TabCmd::NewEditor,
        Key::T if menu => TabCmd::NewTerminal(Shell::Default),
        Key::Num1 if menu => TabCmd::New(Some(sidebar::AGENTS[0])),
        Key::Num2 if menu => TabCmd::New(Some(BackendKind::Claude)),
        Key::Num3 if menu => TabCmd::New(Some(BackendKind::Codex)),
        Key::Num4 if menu => TabCmd::New(Some(BackendKind::Local)),
        _ => return None,
    })
}

/// Reads tab mode's keys before anything else sees them. True when the mode ended on a tab, so
/// the body should take the keyboard.
pub fn keys(ui: &Ui, acrux: &mut Acrux) -> bool {
    if !matches!(acrux.overlay, Overlay::Tabs { .. }) {
        return false;
    }
    let mut pressed = Vec::new();
    ui.input_mut(|input| {
        input.events.retain(|e| match e {
            Event::Key { key, pressed: true, modifiers, .. } if !modifiers.ctrl => {
                pressed.push((*key, modifiers.shift));
                false
            }
            Event::Text(_) | Event::Paste(_) => false,
            _ => true,
        });
    });
    let mut done = false;
    for (key, shift) in pressed {
        let Overlay::Tabs { cursor, menu } = acrux.overlay else { break };
        let len = acrux.tabs.len();
        let cursor = cursor.min(len.saturating_sub(1));
        let stay = |acrux: &mut Acrux, cursor: usize| acrux.overlay = Overlay::Tabs { cursor, menu: false };
        if let Some(cmd) = new_tab(key, menu) {
            run(acrux, cmd);
            done = true;
            continue;
        }
        match key {
            Key::Escape if menu => stay(acrux, cursor),
            Key::Escape => {
                acrux.overlay = Overlay::None;
                done = true;
            }
            Key::N => acrux.overlay = Overlay::Tabs { cursor, menu: true },
            Key::ArrowLeft | Key::ArrowRight => {
                let by: isize = if key == Key::ArrowLeft { -1 } else { 1 };
                if shift {
                    let to = cursor.saturating_add_signed(by).min(len - 1);
                    // Pinned and unpinned tabs each stay in their own group.
                    if acrux.tabs[to].pinned == acrux.tabs[cursor].pinned {
                        acrux.move_tab(cursor, to);
                        stay(acrux, to);
                    }
                } else {
                    // The ends stop: the cursor does not wrap round.
                    stay(acrux, cursor.saturating_add_signed(by).min(len - 1));
                }
            }
            Key::Enter => {
                run(acrux, TabCmd::Select(cursor));
                done = true;
            }
            Key::P => {
                let at = acrux.toggle_pin(cursor);
                stay(acrux, at);
            }
            Key::R | Key::D | Key::O | Key::E => {
                acrux.select(cursor);
                let cmd = match key {
                    Key::R => TabCmd::Rename(None),
                    Key::D => TabCmd::Duplicate,
                    Key::O => TabCmd::CloseOthers,
                    _ => TabCmd::CloseRight,
                };
                run(acrux, cmd);
                // The name field keeps the keyboard.
                done = key != Key::R;
            }
            Key::X | Key::Delete => {
                acrux.close_tab(cursor);
                stay(acrux, cursor.min(acrux.tabs.len().saturating_sub(1)));
            }
            _ => {}
        }
    }
    if done {
        // A tool tab takes the keyboard again, even the one that was already in front.
        acrux.tool_focused = None;
    }
    done
}

/// The guide card (or the new-tab menu) under the strip.
pub fn guide(ui: &Ui, acrux: &Acrux, t: &Tokens) {
    let Overlay::Tabs { menu, .. } = acrux.overlay else { return };
    let below = ui.max_rect().left_bottom() + vec2(0.0, 8.0);
    egui::Area::new(egui::Id::unique("acrux-tab-mode"))
        .order(egui::Order::Foreground)
        .pivot(Align2::LEFT_TOP)
        .fixed_pos(below)
        .show(ui.ctx(), |ui| {
            if menu {
                key_card(ui, "New tab · Esc goes back", &MENU, t);
            } else {
                card(ui, Mode::Tabs, "Tab mode · Ctrl+1…8 jump to pinned tabs", t);
            }
        });
}
