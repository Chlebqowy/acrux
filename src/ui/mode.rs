//! The app's modes: where the keyboard is, and therefore what a key means. A mode is read from
//! the state each frame ([`update`]), so the mouse and the keys can't disagree. Which command
//! keys work in which mode is decided by `commands::key_active`; each mode's own plain keys are
//! read where that part is drawn (the conversation's in `ui::conversation`). The tab strip hosts
//! the single shared mode guide.

use egui::{Align2, Id, Key, Ui, pos2, vec2};

use super::commands;
use super::widgets::KeyCard;
use super::{Acrux, Overlay, composer};
use crate::prelude::*;

/// Where the keyboard is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Composer,
    Conversation,
    Tabs,
    Sidebar,
    Inspector,
    Files,
    Terminal,
    Editor,
    Settings,
    /// The usage view: only the global keys.
    Usage,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Composer => "Composer",
            Mode::Conversation => "Conversation",
            Mode::Tabs => "Tabs",
            Mode::Sidebar => "Sidebar",
            Mode::Inspector => "Inspector",
            Mode::Files => "Files",
            Mode::Terminal => "Terminal",
            Mode::Editor => "Editor",
            Mode::Settings => "Settings",
            Mode::Usage => "Usage",
        }
    }
}

/// The mode the state stands for; `focus` is the app's focused panel.
fn current(acrux: &Acrux, ctx: &egui::Context, focus: Option<Name>) -> Mode {
    match acrux.overlay {
        Overlay::Settings => return Mode::Settings,
        Overlay::Tabs { .. } | Overlay::NewTab { .. } | Overlay::Rename { .. } => return Mode::Tabs,
        _ => {}
    }
    let tab = acrux.focused();
    let agent = tab.filter(|t| t.agent().is_some());
    let typing_prompt = agent.is_some_and(|t| ctx.memory(|m| m.has_focus(composer::field_id(t))));
    if typing_prompt || (acrux.focus_composer && agent.is_some()) {
        return Mode::Composer;
    }
    let panel = focus.map(|n| n.as_str());
    if panel == Some("sidebar") {
        return Mode::Sidebar;
    }
    if panel == Some("inspector") && acrux.prefs.show_inspector {
        return Mode::Inspector;
    }
    match tab {
        Some(t) if t.editor().is_some() => Mode::Editor,
        Some(t) if t.terminal().is_some() => Mode::Terminal,
        Some(t) if t.files().is_some() => Mode::Files,
        Some(t) if t.agent().is_some() && acrux.read_conversation => Mode::Conversation,
        Some(t) if t.agent().is_some() => Mode::Composer,
        _ => Mode::Usage,
    }
}

/// Reads the mode at the start of a pass, before any key is handled.
pub fn update(acrux: &mut Acrux, ui: &Ui, focus: Option<Name>) -> Mode {
    let ctx = ui.ctx();
    let mode = current(acrux, ctx, focus);
    if ctx.current_pass_index() == 0 {
        acrux.last_mode = acrux.mode;
        // A guide card follows a mode the keyboard entered, until the mouse is used.
        if ui.input(|i| i.pointer.any_down()) {
            acrux.mode_card = false;
        } else if mode != acrux.mode {
            acrux.mode_card = true;
        }
    }
    acrux.mode = mode;
    if mode == Mode::Composer {
        acrux.read_conversation = false;
    }
    vim_keys(ctx, acrux, mode);
    // Tab is the sidebar's and inspector's own key (next part / card). egui would also take it
    // as focus traversal and hand the keyboard to the first widget drawn, leaving the panel deaf.
    if matches!(mode, Mode::Sidebar | Mode::Inspector) && ctx.memory(|m| m.focused().is_none()) {
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    mode
}

/// H J K L become the arrow keys (Shift included), so they move wherever arrows do. Never in the
/// composer, a terminal or the editor, nor while a text field is being typed in; a model or skills
/// list takes them even though the composer under it keeps egui's focus.
fn vim_keys(ctx: &egui::Context, acrux: &Acrux, mode: Mode) {
    let list = matches!(acrux.overlay, Overlay::Picker { .. } | Overlay::Skills { .. });
    let letters = matches!(mode, Mode::Composer | Mode::Terminal | Mode::Editor);
    if (letters && !list) || matches!(acrux.overlay, Overlay::Rename { .. }) {
        return;
    }
    let prompt = acrux.focused().map(composer::field_id);
    let typing = ctx
        .memory(|m| m.focused())
        .is_some_and(|id| !(list && Some(id) == prompt) && egui::TextEdit::load_state(ctx, id).is_some());
    if typing {
        return;
    }
    let tab_moves_row = list || mode == Mode::Conversation;
    ctx.input_mut(|input| {
        input.events.retain_mut(|event| match event {
            egui::Event::Key { key, modifiers, .. } if !(modifiers.ctrl || modifiers.alt || modifiers.command) => {
                *key = match *key {
                    Key::H => Key::ArrowLeft,
                    Key::J => Key::ArrowDown,
                    Key::K => Key::ArrowUp,
                    Key::L => Key::ArrowRight,
                    Key::Tab if tab_moves_row => {
                        let previous = modifiers.shift;
                        modifiers.shift = false;
                        if previous { Key::ArrowUp } else { Key::ArrowDown }
                    }
                    other => other,
                };
                true
            }
            // The letter must not be typed as well.
            egui::Event::Text(text) => !["h", "j", "k", "l"].iter().any(|v| text.eq_ignore_ascii_case(v)),
            _ => true,
        });
    });
}

const GUIDE_RECT: &str = "acrux-mode-guide-rect";

/// Screen rectangle of the floating mode-guide card(s) painted this frame.
pub fn guide_rect(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp::<egui::Rect>(Id::unique(GUIDE_RECT)))
}

/// The switch card ("Change mode") stays visible on screen at all times. Each mode's own
/// card follows keyboard entry. Portrait stacks the cards, and short windows scroll the
/// details while leaving the switch shortcuts in view.
pub fn guide(ui: &Ui, acrux: &Acrux) {
    let settings = acrux.mode == Mode::Settings;
    let details = (acrux.mode_card || settings)
        && !matches!(acrux.mode, Mode::Composer | Mode::Usage | Mode::Terminal | Mode::Editor)
        && matches!(acrux.overlay, Overlay::None | Overlay::Tabs { .. } | Overlay::Settings)
        && acrux.reading.panel.is_none()
        && acrux.reading.select.is_none();
    let viewport = ui.ctx().content_rect().shrink(8.0);
    let strip = ui.max_rect();
    let top = strip.bottom() + 8.0;
    let height = (viewport.bottom() - top).max(1.0);
    let portrait = viewport.height() > viewport.width();
    let gap = 8.0;
    let switches = commands::switch_guide();
    let switches: Vec<_> = switches.iter().map(|(key, title)| (key.as_str(), *title)).collect();
    let t = &acrux.tokens;
    let available = if portrait || !details {
        (strip.width() - gap).max(140.0).min(viewport.width())
    } else {
        ((viewport.width() - gap) / 2.0).max(140.0)
    };
    let switch = KeyCard::lay(ui, "Change mode", &switches, available, t);
    let detail = details.then(|| {
        let title = format!("{} mode", acrux.mode.label());
        let mut rows = commands::guide(acrux.mode);
        rows.push(("F1", "All keys and commands"));
        KeyCard::lay(ui, &title, &rows, available, t)
    });
    let beside = !portrait && detail.as_ref().is_some_and(|card| card.size.x + gap + switch.size.x <= viewport.width());
    let width = detail.as_ref().map_or(switch.size.x, |card| {
        if beside { card.size.x + gap + switch.size.x } else { card.size.x.max(switch.size.x) }
    });
    let right = strip.right().clamp(viewport.left() + width.min(viewport.width()), viewport.right());
    let scroll = |ui: &mut Ui, card: KeyCard, height: f32, salt: &'static str| {
        if card.size.y <= height {
            card.show(ui, t);
        } else {
            egui::ScrollArea::vertical()
                .id_salt(salt)
                .max_height(height.max(1.0))
                .show(ui, |ui| card.show(ui, t));
        }
    };
    let area = egui::Area::new(Id::unique("acrux-mode-guide"))
        .order(if settings { egui::Order::Tooltip } else { egui::Order::Foreground })
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(pos2(right, top))
        .interactable(!settings)
        .show(ui.ctx(), |ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            if beside {
                ui.horizontal_top(|ui| {
                    if let Some(card) = detail {
                        scroll(ui, card, height, "mode-detail");
                    }
                    scroll(ui, switch, height, "mode-switch");
                });
            } else {
                let left = height - switch.size.y - gap;
                scroll(ui, switch, height, "mode-switch");
                if let Some(card) = detail.filter(|_| left > 0.0) {
                    scroll(ui, card, left, "mode-detail");
                }
            }
        });
    ui.ctx().data_mut(|d| {
        if settings {
            d.remove::<egui::Rect>(Id::unique(GUIDE_RECT));
        } else {
            d.insert_temp(Id::unique(GUIDE_RECT), area.response.rect);
        }
    });
}
