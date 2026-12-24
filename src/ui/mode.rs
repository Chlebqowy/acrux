//! The app's modes: where the keyboard is, and therefore what a key means. A mode is read from
//! the state each frame ([`update`]), so the mouse and the keys can't disagree. Which command
//! keys work in which mode is decided by `commands::key_active`; each mode's own plain keys are
//! read where that part is drawn (the conversation's in `ui::conversation`). The tab strip hosts
//! the single shared mode guide.

use egui::{Align2, Id, Key, Rect, Ui, pos2, vec2};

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
    FileSidebar,
    Inspector,
    Files,
    Git,
    Terminal,
    Editor,
    App,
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
            Mode::FileSidebar => "File sidebar",
            Mode::Inspector => "Inspector",
            Mode::Files => "Files",
            Mode::Git => "Git",
            Mode::Terminal => "Terminal",
            Mode::Editor => "Editor",
            Mode::App => "App",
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
    let panel = focus.map(|name| name.as_str());
    if matches!(panel, Some("sidebar" | "files" | "inspector"))
        && tab.and_then(super::Tab::app).is_some_and(super::app_tab::AppTab::has_keyboard_focus)
    {
        return Mode::App;
    }
    let agent = tab.filter(|t| t.agent().is_some());
    let typing_prompt = agent.is_some_and(|t| ctx.memory(|m| m.has_focus(composer::field_id(t))));
    if typing_prompt || (acrux.focus_composer && agent.is_some()) {
        return Mode::Composer;
    }
    if panel == Some("files") && super::file_sidebar::visible(acrux) {
        return Mode::FileSidebar;
    }
    if panel == Some("sidebar") && acrux.has_sidebar() {
        return Mode::Sidebar;
    }
    if panel == Some("inspector") && acrux.prefs.show_inspector {
        return Mode::Inspector;
    }
    match tab {
        // An editor handed to the terminal editor takes keys like a terminal.
        Some(t) if t.editor().is_some_and(|ed| ed.active().mode == super::editor::EditorMode::Terminal) => Mode::Terminal,
        Some(t) if t.editor().is_some() => Mode::Editor,
        Some(t) if t.terminal().is_some() => Mode::Terminal,
        Some(t) if t.files().is_some() => Mode::Files,
        Some(t) if t.git().is_some() => Mode::Git,
        Some(t) if t.app().is_some() => Mode::App,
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
    // Tab is the sidebar's, inspector's and git tab's own key (next part / card). egui would
    // also take it as focus traversal and hand the keyboard to the first widget drawn, leaving
    // the panel deaf (and showing focus instead of selection).
    if matches!(mode, Mode::Sidebar | Mode::FileSidebar | Mode::Inspector | Mode::Git)
        && ctx.memory(|m| m.focused().is_none())
    {
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    mode
}

/// H J K L become the arrow keys (Shift included, and Ctrl in the sidebar and inspector), so they
/// move wherever arrows do. Never in the composer, a terminal or the editor, nor while a text field
/// is being typed in; a model or skills list takes them even though the composer under it keeps
/// egui's focus.
fn vim_keys(ctx: &egui::Context, acrux: &Acrux, mode: Mode) {
    let list = matches!(acrux.overlay, Overlay::Picker { .. } | Overlay::Skills { .. });
    let letters = matches!(mode, Mode::Composer | Mode::Terminal | Mode::Editor | Mode::App);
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
    let ctrl_arrows = acrux.overlay == Overlay::None && matches!(mode, Mode::Sidebar | Mode::Inspector);
    ctx.input_mut(|input| {
        input.events.retain_mut(|event| match event {
            egui::Event::Key { key, modifiers, .. } => {
                let plain = !(modifiers.ctrl || modifiers.alt || modifiers.command);
                let ctrl = ctrl_arrows && (modifiers.ctrl || modifiers.command) && !modifiers.alt && !modifiers.shift;
                if plain || ctrl {
                    *key = match *key {
                        Key::H => Key::ArrowLeft,
                        Key::J => Key::ArrowDown,
                        Key::K => Key::ArrowUp,
                        Key::L => Key::ArrowRight,
                        Key::Tab if plain && tab_moves_row => {
                            let previous = modifiers.shift;
                            modifiers.shift = false;
                            if previous { Key::ArrowUp } else { Key::ArrowDown }
                        }
                        other => other,
                    };
                }
                true
            }
            // The letter must not be typed as well.
            egui::Event::Text(text) => !["h", "j", "k", "l"].iter().any(|v| text.eq_ignore_ascii_case(v)),
            _ => true,
        });
    });
}

const GUIDE_RECT: &str = "acrux-mode-guide-rect";
const GUIDE_CARDS: &str = "acrux-mode-guide-cards";
const GUIDE_FIT: &str = "acrux-mode-guide-fit";
const STREAM_BOUNDS: &str = "acrux-mode-guide-stream-bounds";
const GUIDE_ASIDE: &str = "acrux-mode-guide-aside";
/// Least width Files mode keeps for its list beside the column of guide cards.
const MIN_BESIDE_COLUMN: f32 = 240.0;
/// Minimum height kept clear below the guide for the conversation (or shrunk/narrow pane)
/// when the body cannot wrap beside the guide cards.
const MIN_STREAM_BELOW: f32 = 130.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct StreamBounds {
    stream: Id,
    bottom: f32,
    queue_top: Option<f32>,
}

/// Screen rectangle of the floating mode-guide card(s) painted this frame.
pub fn guide_rect(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp::<egui::Rect>(Id::unique(GUIDE_RECT)))
}

/// Individual screen rectangles of each floating mode-guide card painted this frame.
pub fn guide_cards(ctx: &egui::Context) -> Vec<egui::Rect> {
    ctx.data(|d| d.get_temp::<Vec<egui::Rect>>(Id::unique(GUIDE_CARDS))).unwrap_or_default()
}

/// Active mode-guide adjustment policy (`Morph` or `Shrink`) for this frame.
pub fn guide_fit(ctx: &egui::Context) -> super::fx::GuideFit {
    ctx.data(|d| d.get_temp::<super::fx::GuideFit>(Id::unique(GUIDE_FIT))).unwrap_or_default()
}

pub(super) fn set_guide_fit(ctx: &egui::Context, fit: super::fx::GuideFit) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(GUIDE_FIT), fit));
}

pub(super) fn set_stream_bounds(ctx: &egui::Context, stream: Id, bottom: f32, queue_top: Option<f32>) {
    let id = Id::unique(STREAM_BOUNDS);
    let next = StreamBounds { stream, bottom: bottom.floor(), queue_top };
    let changed = ctx.data_mut(|data| {
        if data.get_temp::<StreamBounds>(id) == Some(next) {
            return false;
        }
        data.insert_temp(id, next);
        true
    });
    if changed {
        ctx.request_repaint();
    }
}

/// `host` without the part the mode guide covers: cut below it or beside it, whichever keeps
/// more of it.
pub(super) fn clear_of(host: Rect, guide: Option<Rect>) -> Rect {
    let Some(guide) = guide.filter(|g| g.intersects(host)) else { return host };
    let gap = 8.0;
    let below = Rect::from_min_max(pos2(host.left(), (guide.bottom() + gap).min(host.bottom())), host.max);
    let beside = Rect::from_min_max(host.min, pos2((guide.left() - gap).max(host.left()), host.bottom()));
    if below.area() >= beside.area() { below } else { beside }
}

/// The part of the Files body to draw in: in Files mode the whole tab moves aside for the guide
/// cards, so its surface stays a plain rectangle.
pub(super) fn files_area(ctx: &egui::Context, body: Rect) -> Rect {
    let aside = ctx.data(|d| d.get_temp::<bool>(Id::unique(GUIDE_ASIDE))).unwrap_or_default();
    if aside { clear_of(body, guide_rect(ctx)) } else { body }
}

fn clear_guide(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove::<bool>(Id::unique(GUIDE_ASIDE));
        data.remove::<egui::Rect>(Id::unique(GUIDE_RECT));
        data.remove::<Vec<egui::Rect>>(Id::unique(GUIDE_CARDS));
    });
}

/// The switch card ("Change mode") stays visible while there is room above the queue/composer.
/// Terminal, Files, Git and Editor always show their mode card while active; other modes'
/// cards follow keyboard entry. Files mode stacks both in a column on the right. Narrow bodies stack the cards inside the body column instead of
/// spilling over the sidebar, and short windows scroll the cards while leaving room for the
/// conversation below when it cannot wrap beside them.
pub fn guide(ui: &Ui, acrux: &Acrux) {
    let fit = acrux.guide_fit();
    set_guide_fit(ui.ctx(), fit);
    // The Settings sheet has its own keyboard hints in the footer. Its controls need the
    // foreground, especially at the minimum window size.
    if matches!(acrux.mode, Mode::App | Mode::Usage | Mode::Settings)
        || acrux.focused().and_then(|tab| tab.editor()).is_some_and(|ed| {
            ed.active().mode == super::editor::EditorMode::Diff && ed.active().diff.picker_open
        })
        || acrux.sidebar.drawer
        || acrux.file_sidebar.drawer
        || acrux.active_state().is_some_and(|s| s.pending_permission.is_some())
    {
        clear_guide(ui.ctx());
        return;
    }
    let always = matches!(acrux.mode, Mode::Terminal | Mode::Files | Mode::Git | Mode::Editor);
    let details = (acrux.mode_card || always)
        && !matches!(acrux.mode, Mode::Composer | Mode::Usage)
        && matches!(acrux.overlay, Overlay::None | Overlay::Tabs { .. })
        && acrux.reading.panel.is_none()
        && acrux.reading.select.is_none();
    let viewport = ui.ctx().content_rect().shrink(8.0);
    let mut strip = ui.max_rect();
    if acrux.prefs.manual_mode {
        // The strip runs over the agent tab's own sidebar; the cards belong to the body.
        strip.min.x += super::panel_width::Panel::Sidebar.measure(&acrux.prefs, acrux.room());
    }
    let top = strip.bottom() + 8.0;
    let portrait = viewport.height() > viewport.width();
    let gap = 8.0;
    let agent_stream = acrux.focused().filter(|tab| tab.agent().is_some()).map(|tab| super::stream::id(tab.id));
    let bounds = agent_stream.and_then(|stream_id| {
        ui.data(|data| data.get_temp::<StreamBounds>(Id::unique(STREAM_BOUNDS)))
            .filter(|b| b.stream == stream_id)
    });
    let stream_bottom = bounds.map_or(viewport.bottom(), |b| viewport.bottom().min(b.bottom));
    if stream_bottom - top < ui.spacing().interact_size.y {
        clear_guide(ui.ctx());
        return;
    }
    let t = &acrux.tokens;
    let body_w = strip.width().min(viewport.width());
    let pair_avail = ((body_w - gap) / 2.0).max(140.0);
    // Files mode: one column on the right, with the file list beside it.
    let column = matches!(acrux.mode, Mode::Files | Mode::Git) && details && body_w - pair_avail - gap >= MIN_BESIDE_COLUMN;
    let can_pair = !column && !portrait && details && pair_avail >= 240.0;
    let two_col = acrux.mode == Mode::Terminal && fit == super::fx::GuideFit::Shrink;
    let available = if can_pair || column { pair_avail } else { body_w.max(140.0) };
    let switch_avail = if two_col && can_pair { ((body_w - gap) / 3.0).max(200.0) } else { available };
    let switches = commands::switch_guide();
    let rows: Vec<_> = switches.iter().map(|(key, title)| (key.as_str(), *title)).collect();
    let mut switch = KeyCard::lay(ui, "Change mode", &rows, switch_avail, t);
    let mut detail = details.then(|| {
        let title = format!("{} mode", acrux.mode.label());
        let mut rows = commands::guide(acrux.mode);
        rows.push(("F1", "All keys and commands"));
        if two_col {
            let detail_avail = if can_pair { (body_w - gap - switch.size.x).max(140.0) } else { body_w.max(140.0) };
            KeyCard::lay_columns(ui, &title, &rows, detail_avail, 2, t)
        } else {
            KeyCard::lay(ui, &title, &rows, available, t)
        }
    });
    if column && let Some(card) = &mut detail {
        let width = card.size.x.max(switch.size.x);
        card.size.x = width;
        switch.size.x = width;
    }
    let detail_width = detail.as_ref().map_or(0.0, |card| card.size.x);
    let switch_width = switch.size.x;
    let combined = detail_width + gap + switch_width;
    let beside = can_pair && detail.is_some() && combined <= body_w + 0.5;
    let width = if beside { combined } else { detail_width.max(switch_width) };
    let right = strip.right().clamp(viewport.left() + width.min(viewport.width()), viewport.right());
    let guide_left = right - width;
    let reserve_below = if column {
        false
    } else if agent_stream.is_some() {
        fit == super::fx::GuideFit::Shrink || !super::stream::fits_beside_guide(strip.left(), guide_left)
    } else {
        fit == super::fx::GuideFit::Shrink || guide_left - gap - strip.left() < 180.0
    };
    let bottom = if reserve_below {
        let avail = (stream_bottom - top).max(0.0);
        let reserve = (avail * 0.45).min(MIN_STREAM_BELOW);
        top + (avail - reserve - gap).max(0.0)
    } else {
        bounds.and_then(|b| b.queue_top).map_or(stream_bottom, |qt| stream_bottom.min(qt - gap))
    };
    let height = bottom - top;
    // A title-only tool guide obscures the workspace without showing any keys.
    let tool_min = if always {
        let second = detail.as_ref().map_or(0.0, KeyCard::min_height);
        if beside { switch.min_height().max(second) } else { switch.min_height() + gap + second }
    } else {
        0.0
    };
    if height < ui.spacing().interact_size.y.max(tool_min) {
        clear_guide(ui.ctx());
        return;
    }
    let scroll = |ui: &mut Ui, card: KeyCard, height: f32, salt: &'static str| -> egui::Rect {
        card.show_in(ui, height, salt, t)
    };
    let mut cards = Vec::with_capacity(2);
    let area = egui::Area::new(Id::unique("acrux-mode-guide"))
        .order(egui::Order::Foreground)
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(pos2(right, top))
        .show(ui.ctx(), |ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            if beside {
                ui.horizontal_top(|ui| {
                    if let Some(card) = detail {
                        cards.push(scroll(ui, card, height, "mode-detail"));
                    }
                    cards.push(scroll(ui, switch, height, "mode-switch"));
                });
            } else if let Some(card) = detail {
                let total = switch.size.y + gap + card.size.y;
                let (switch_h, detail_h) = if total <= height {
                    (switch.size.y, card.size.y)
                } else {
                    let avail = (height - gap).max(0.0);
                    let half = avail * 0.5;
                    if switch.size.y <= half {
                        (switch.size.y, (avail - switch.size.y).max(0.0))
                    } else if card.size.y <= half {
                        ((avail - card.size.y).max(0.0), card.size.y)
                    } else {
                        (half, avail - half)
                    }
                };
                cards.push(scroll(ui, switch, switch_h, "mode-switch"));
                if detail_h >= ui.spacing().interact_size.y {
                    cards.push(scroll(ui, card, detail_h, "mode-detail"));
                }
            } else {
                cards.push(scroll(ui, switch, height, "mode-switch"));
            }
        });
    ui.ctx().data_mut(|d| {
        d.insert_temp(Id::unique(GUIDE_RECT), area.response.rect);
        d.insert_temp(Id::unique(GUIDE_CARDS), cards);
        d.insert_temp(Id::unique(GUIDE_ASIDE), matches!(acrux.mode, Mode::Files | Mode::Git));
    });
}
