//! The app's modes: where the keyboard is, and therefore what a key means. A mode is read from
//! the state each frame ([`update`]), so the mouse and the keys can't disagree. Which command
//! keys work in which mode is decided by `commands::key_active`; each mode's own plain keys are
//! read where that part is drawn (the conversation's here). The pill at the end of the tab strip
//! names the mode and shows its guide.

use egui::{Id, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, vec2};

use super::commands::{self, Run};
use super::paint::{galley, text_left};
use super::style::Tokens;
use super::typography::CONTROL;
use super::inspector;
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
        Overlay::Tabs { .. } | Overlay::Rename { .. } => return Mode::Tabs,
        _ => {}
    }
    let tab = acrux.focused();
    let agent = tab.filter(|t| t.agent().is_some());
    let typing_prompt = agent.is_some_and(|t| ctx.memory(|m| m.has_focus(composer::field_id(t))));
    if typing_prompt || (acrux.focus_composer && agent.is_some()) {
        return Mode::Composer;
    }
    let panel = focus.map(|n| n.as_str());
    if acrux.sidebar.menu.is_some() || panel == Some("sidebar") {
        return Mode::Sidebar;
    }
    if panel == Some("inspector") && acrux.prefs.show_inspector {
        return Mode::Inspector;
    }
    match tab {
        Some(t) if t.editor().is_some() => Mode::Editor,
        Some(t) if t.terminal().is_some() => Mode::Terminal,
        Some(t) if t.files().is_some() => Mode::Files,
        Some(t) if t.agent().is_some() => Mode::Conversation,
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
    vim_keys(ctx, acrux, mode);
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
    ctx.input_mut(|input| {
        input.events.retain_mut(|event| match event {
            egui::Event::Key { key, modifiers, .. } if !(modifiers.ctrl || modifiers.alt || modifiers.command) => {
                *key = match *key {
                    Key::H => Key::ArrowLeft,
                    Key::J => Key::ArrowDown,
                    Key::K => Key::ArrowUp,
                    Key::L => Key::ArrowRight,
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

/// The conversation's own keys: ↑/↓ scroll it, one letter answers or acts, Enter or Esc goes
/// back to the composer. Returns the commands to run.
pub fn conversation_keys(ui: &Ui, acrux: &mut Acrux) -> Vec<Action> {
    // Not on the frame the mode was entered: that Esc was the composer's.
    let settled = acrux.mode == Mode::Conversation && acrux.last_mode == Mode::Conversation;
    if !settled || acrux.overlay != Overlay::None || ui.memory(|m| m.focused().is_some()) {
        return Vec::new();
    }
    let take = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    for (key, pages) in [(Key::ArrowUp, -0.1), (Key::ArrowDown, 0.1), (Key::Home, -1e6), (Key::End, 1e6)] {
        if take(key) {
            commands::scroll_by(ui.ctx(), pages);
        }
    }
    // While a turn runs, Esc stops it (the composer reads that).
    let busy = acrux.active_state().is_some_and(|s| s.turn_active);
    if take(Key::Enter) || take(Key::I) || (!busy && take(Key::Escape)) {
        // The `i` must not be typed.
        ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        acrux.focus_composer = true;
    }
    const KEYS: [(Key, Run); 8] = [
        (Key::C, Run::CopyReply),
        (Key::T, Run::Thought),
        (Key::OpenBracket, Run::Tool(-1)),
        (Key::CloseBracket, Run::Tool(1)),
        (Key::O, Run::ToggleTool),
        (Key::Y, commands::ALLOW),
        (Key::A, commands::ALWAYS),
        (Key::N, commands::DENY),
    ];
    KEYS.iter().filter(|(key, _)| take(*key)).filter_map(|(_, run)| commands::action_of(*run)).collect()
}

/// The guide card of `mode` (its rows in `commands::COMMANDS`), and how to change mode: side by
/// side if both fit beside the docked panels, else stacked. A window too short for the stack
/// gets them side by side over the panels, narrowed to fit the window.
pub fn card(ui: &mut Ui, mode: Mode, title: &str, t: &Tokens) {
    const CHANGE: &str = "Change mode · the same key leaves";
    let mut rows = commands::guide(mode);
    rows.push(("F1", "All keys and commands"));
    let switches = commands::switch_guide();
    let switches: Vec<(&str, &str)> = switches.iter().map(|(key, title)| (key.as_str(), *title)).collect();
    let screen = ui.ctx().content_rect();
    let gap = ui.spacing().item_spacing.x;
    // The width between the sidebar and (in wide windows) the inspector.
    let panels = if screen.width() >= inspector::MIN_WINDOW { 2.0 * PANEL_W } else { PANEL_W };
    let room = screen.width() - panels;
    let lay = |ui: &Ui, max_w: f32| {
        [KeyCard::lay(ui, title, &rows, max_w, t), KeyCard::lay(ui, CHANGE, &switches, max_w, t)]
    };
    let mut cards = lay(ui, room);
    let mut beside = cards[0].size.x + gap + cards[1].size.x <= room;
    // Under the tab strip.
    let stack_h = cards[0].size.y + ui.spacing().item_spacing.y + cards[1].size.y;
    if !beside && stack_h > screen.height() - 56.0 {
        cards = lay(ui, (screen.width() - 16.0 - gap) / 2.0);
        beside = true;
    }
    let both = |ui: &mut Ui| {
        for card in cards {
            card.show(ui, t);
        }
    };
    if beside {
        ui.horizontal_top(both);
    } else {
        ui.vertical(both);
    }
}

/// A docked panel's width.
const PANEL_W: f32 = 300.0;

/// Width the mode pill takes at the end of the tab strip.
pub const PILL_W: f32 = 112.0;

/// The pill naming the mode; hovering it shows the mode's guide, a click opens the keys menu.
/// True when it was clicked.
pub fn pill(ui: &mut Ui, rect: Rect, mode: Mode, t: &Tokens) -> bool {
    let resp = ui.interact(rect, Id::unique("acrux-mode-pill"), Sense::click());
    let label = format!("{} mode", mode.label());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let radius = rect.height() / 2.0;
    let fill = if resp.hovered() { t.hover } else { t.raised };
    ui.painter().rect(rect, radius, fill, Stroke::new(1.0, t.line), StrokeKind::Inside);
    let g = galley(ui, mode.label(), CONTROL, t.accent_strong);
    let left = rect.center().x - g.size().x / 2.0;
    text_left(ui.painter(), g, left, rect.center().y, t.accent_strong);
    let clicked = resp.clicked();
    resp.on_hover_ui(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
        card(ui, mode, &label, t);
    });
    clicked
}

/// The card under the strip's right end while the keyboard reads the conversation.
pub fn guide(ui: &Ui, acrux: &Acrux, strip: Rect) {
    if acrux.mode != Mode::Conversation || !acrux.mode_card || acrux.overlay != Overlay::None {
        return;
    }
    egui::Area::new(Id::unique("acrux-mode-card"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(strip.right_bottom() + vec2(0.0, 8.0))
        .interactable(false)
        .show(ui.ctx(), |ui| card(ui, Mode::Conversation, "Conversation mode", &acrux.tokens));
}
