//! The floating menus around the composer, copied from Orbit's egui app
//! (`agy-pocket/android-egui`): the slash menu and the model / mode / effort / agent / session
//! menus (`composer.rs` `menu`, [`list`]), Settings (`settings_ui.rs`, [`settings`]), the
//! approval and question
//! card (`permissions.rs`, [`approval`]) and the toast (`lib.rs`, [`toast`]). They sit
//! where mobile puts them: lists and the card hang just above the composer, Settings is a sheet
//! over a scrim.
//!
//! Model, mode and effort selections use the same engine path as the sidebar pills.
//!
//! Keys (Orbit Deck's): Ctrl+, Settings, Ctrl+M model, Ctrl+O mode, Ctrl+E effort, Ctrl+G
//! agent; in a menu ↑/↓ move, Enter chooses, Esc closes. Typing `/` opens the slash menu.
//! [`keys`] runs before the composer so an open menu gets these first; [`show`] draws after it.

mod approval;
mod constellation;
pub(super) mod list;
mod modal;
mod question;
pub(crate) mod settings;
mod skills;
pub(super) mod context;
pub(super) mod toast;
pub(crate) mod tos_modal;
mod workspace;

use egui::text::{CCursor, CCursorRange, CharIndex};
use egui::{Key, Modifiers, Rect, Ui};

use super::fx::{Env, Fx, Motion, presence};
use super::sidebar::{Section, options};
use super::{Acrux, Overlay, Tab};
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, PickerKind, PickerOption};
pub use modal::ErrorModal;
pub use question::Picks;
pub(super) use settings::kit::checkbox;
pub use settings::{Report, SettingsTab, join_remote_control, open_remote_control, sign_in};
pub use skills::toggle as toggle_skills;
pub(crate) use settings::cli_version;
pub(crate) use workspace::open as open_workspace;

/// Custom action names (keymap).
pub const SETTINGS: &str = "menu-settings";
pub const MODEL: &str = "menu-model";
pub const MODE: &str = "menu-mode";
pub const EFFORT: &str = "menu-effort";
pub const BACKEND: &str = "menu-backend";

/// Mobile's `.slash-menu` max-width.
pub(super) const MENU_MAX_W: f32 = 480.0;

/// What the menus remember between frames. Which modal is open is `Acrux::overlay`.
#[derive(Debug, Default)]
pub struct MenuState {
    pub(super) pet_open: bool,
    pub(super) spirit: super::pet::live::Live,
    pub tab: SettingsTab,
    /// Keyboard row of the slash menu, and the draft it belongs to.
    slash_index: usize,
    slash_draft: String,
    /// The draft at which Esc closed the slash menu.
    dismissed: Option<String>,
    /// The list's content, kept while it sinks out.
    last_list: Option<list::List>,
    custom_model: String,
    workspace: Option<super::file_manager::FileManagerState>,
    skills: skills::Skills,
    /// Scroll the keyboard row into view.
    reveal: bool,
    /// The Settings form (its tab is `tab`).
    form: settings::SettingsState,
    /// Height measured last frame (the surface is painted before its content).
    card_h: f32,
    last_permission: Option<crate::orbit::acp::PermissionRequest>,
    /// The question card's picks.
    pub picks: Picks,
    last_toast: String,
    /// Terms of Service consent modal (CLI install / Direct API enable / Terms review).
    pub(crate) tos_modal: Option<tos_modal::PendingTos>,
    /// One-time safety warning modal before switching into `auto` (bypass approvals) mode.
    pub(crate) auto_mode_prompt: Option<tos_modal::PendingAutoMode>,
}

/// Opens (or closes, if already open) the menu a keymap action names.
pub fn toggle(acrux: &mut Acrux, action: &str) {
    match action {
        SETTINGS if acrux.overlay == Overlay::Settings => close(acrux),
        SETTINGS => acrux.overlay = Overlay::Settings,
        MODEL => toggle_picker(acrux, PickerKind::Model),
        MODE => toggle_picker(acrux, PickerKind::Mode),
        EFFORT => toggle_picker(acrux, PickerKind::Effort),
        BACKEND => toggle_picker(acrux, PickerKind::Backend),
        _ => {}
    }
}

fn toggle_picker(acrux: &mut Acrux, kind: PickerKind) {
    if matches!(&acrux.overlay, Overlay::Picker { kind: open, .. } if *open == kind) {
        close(acrux);
    } else {
        open_picker(acrux, kind);
    }
}

fn open_picker(acrux: &mut Acrux, kind: PickerKind) {
    if kind == PickerKind::Workspace {
        open_workspace(acrux);
        return;
    }
    list_picker(acrux, kind);
}

fn list_picker(acrux: &mut Acrux, kind: PickerKind) {
    let Some(state) = acrux.active_state() else { return };
    let index = rows(kind, &state).iter().position(|r| r.selected).unwrap_or(0);
    acrux.overlay = Overlay::Picker { kind, query: String::new(), index };
    acrux.menus.reveal = true;
}

/// Closes the open menu and gives the keyboard back to the focused tab.
pub fn close(acrux: &mut Acrux) {
    acrux.overlay = Overlay::None;
    acrux.focus_composer = acrux.focused().is_some_and(|t| t.agent().is_some());
    acrux.tool_focused = None;
}

/// A list menu's rows, from the same state the sidebar's lists use.
fn rows(kind: PickerKind, s: &AppState) -> Vec<list::Row> {
    let row = |key: &str, name: &str, desc: &str, selected: bool, restricted: bool| list::Row {
        key: key.to_owned(),
        name: name.to_owned(),
        desc: desc.to_owned(),
        selected,
        restricted,
    };
    let section = |section| {
        options(section, s)
            .into_iter()
            .map(|o| {
                let desc = if o.description.is_empty() { o.id.clone() } else { o.description };
                row(&o.id, &o.label, &desc, o.active, o.restricted)
            })
            .collect()
    };
    match kind {
        PickerKind::Model => section(Section::Model),
        PickerKind::Mode => section(Section::Mode),
        PickerKind::Effort => section(Section::Effort),
        PickerKind::Workspace => section(Section::Workspace),
        PickerKind::Session => s
            .sessions
            .iter()
            .map(|x| {
                let detail = if x.cwd.is_empty() {
                    x.backend.label().to_owned()
                } else {
                    format!("{} ? {}", x.backend.label(), x.cwd)
                };
                row(&x.key(), &x.title, &detail, x.matches(s.backend, s.selected_session_id()), false)
            })
            .collect(),
        PickerKind::Backend => super::sidebar::AGENTS
            .iter()
            .map(|&k| {
                let id = k.short_label().to_ascii_lowercase();
                let status = s.availability(k).map_or("", |a| a.label());
                row(&id, k.label(), status, s.backend == k, false)
            })
            .collect(),
    }
}

/// The commands that open a menu here instead of going to the engine.
fn menu_command(name: &str) -> Option<Option<PickerKind>> {
    Some(match name {
        "settings" | "config" => None,
        "model" => Some(PickerKind::Model),
        "mode" => Some(PickerKind::Mode),
        "effort" => Some(PickerKind::Effort),
        "backend" => Some(PickerKind::Backend),
        "resume" => Some(PickerKind::Session),
        "cd" | "workspace" => Some(PickerKind::Workspace),
        _ => return None,
    })
}

/// The slash menu's rows for `draft` (mobile's `filter_commands`): shown while the draft is one
/// `/word`.
fn slash_rows(draft: &str, s: &AppState) -> Vec<list::Row> {
    if !draft.starts_with('/') || draft.contains(char::is_whitespace) {
        return Vec::new();
    }
    let needle = draft[1..].to_ascii_lowercase();
    let mut rows: Vec<list::Row> = s
        .slash_commands
        .iter()
        .filter_map(|c| {
            let name = c.name.trim_start_matches('/');
            (name.starts_with(&needle) || c.description.to_ascii_lowercase().contains(&needle)).then(|| list::Row {
                key: name.to_owned(),
                name: format!("/{name}"),
                desc: c.description.clone(),
                selected: false,
                restricted: false,
            })
        })
        .collect();
    // The command typed, then those starting like it, then those only describing it.
    rows.sort_by_key(|row| (row.key != needle, !row.key.starts_with(&needle)));
    rows
}

/// The focused tab's slash menu, unless Esc closed it for this draft.
fn slash_open(menus: &MenuState, tab: &Tab, s: &AppState) -> Vec<list::Row> {
    if menus.dismissed.as_deref() == Some(tab.draft.as_str()) {
        return Vec::new();
    }
    slash_rows(&tab.draft, s)
}

fn take(ui: &Ui, key: Key) -> bool {
    ui.input_mut(|i| i.consume_key(Modifiers::NONE, key))
}

/// ↑/↓ over `len` rows, wrapping. Returns whether `index` moved.
fn arrows(ui: &Ui, index: &mut usize, len: usize) -> bool {
    let step = if take(ui, Key::ArrowUp) {
        len.saturating_sub(1)
    } else if take(ui, Key::ArrowDown) {
        1
    } else {
        return false;
    };
    *index = (*index + step) % len.max(1);
    true
}

/// A choice in a list menu.
fn choose(acrux: &mut Acrux, kind: PickerKind, key: &str, name: &str) {
    if kind == PickerKind::Session {
        if let Some(session) = acrux.active_state().and_then(|s| s.sessions.iter().find(|x| x.key() == key).cloned()) {
            acrux.open_session(&session);
        }
        close(acrux);
        return;
    }
    if matches!(kind, PickerKind::Model | PickerKind::Mode | PickerKind::Effort) {
        let opt = PickerOption { id: key.to_owned(), label: name.to_owned(), description: String::new(), active: false, restricted: false };
        super::sidebar::select(acrux, kind, opt);
        close(acrux);
        return;
    }
    if kind == PickerKind::Backend {
        if let Some(agent) = crate::orbit::backend::BackendKind::parse(key) {
            let ctx = acrux.ctx.clone();
            super::sidebar::apply(acrux, super::sidebar::Act::Agent(agent), &ctx);
        }
        close(acrux);
        return;
    }
    let what = match kind {
        PickerKind::Model => "model",
        PickerKind::Mode => "mode",
        PickerKind::Effort => "effort",
        PickerKind::Backend => "agent",
        PickerKind::Session => "conversation",
        PickerKind::Workspace => "folder",
    };
    acrux.set_toast(format!("{name}: choosing a {what} here isn't connected yet"));
    close(acrux);
}

/// A slash menu choice: open its menu, or complete the draft for the composer to send.
fn run_slash(ui: &Ui, acrux: &mut Acrux, name: &str) {
    let index = acrux.focused_index();
    let Some(tab) = acrux.tabs.get_mut(index) else { return };
    if let Some(menu) = menu_command(name) {
        tab.draft.clear();
        match menu {
            Some(kind) => open_picker(acrux, kind),
            None => acrux.overlay = Overlay::Settings,
        }
        return;
    }
    tab.draft = format!("/{name} ");
    // The cursor stays where it was typed: put it after the completed command.
    if let Some(id) = ui.memory(|m| m.focused()) {
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let end = CCursor { index: CharIndex(tab.draft.chars().count()), prefer_next_row: false };
        state.cursor.set_char_range(Some(CCursorRange::one(end)));
        egui::TextEdit::store_state(ui.ctx(), id, state);
    }
    acrux.focus_composer = true;
}

/// Reads the open menu's keys. Call before the composer draws.
pub fn keys(ui: &Ui, acrux: &mut Acrux) {
    if !ui.is_enabled() {
        return;
    }
    super::news::update(acrux);
    if acrux.news.letter.is_some() || acrux.news.recap.is_some() {
        // The letter or recap lies over everything and reads its own keys.
        acrux.focus_composer = false;
        return;
    }
    if acrux.menus.auto_mode_prompt.is_some() {
        acrux.focus_composer = false;
        if take(ui, Key::Escape) {
            acrux.menus.auto_mode_prompt = None;
        }
        return;
    }
    if acrux.menus.tos_modal.is_some() {
        acrux.focus_composer = false;
        if take(ui, Key::Escape) {
            acrux.menus.tos_modal = None;
        }
        return;
    }
    let Some(state) = acrux.active_state() else { return };
    match acrux.overlay.clone() {
        Overlay::Workspace => {
            acrux.focus_composer = false;
        }
        Overlay::Settings => {
            if take(ui, Key::Escape) {
                close(acrux);
            } else {
                // Nothing types into the composer under the sheet.
                acrux.focus_composer = false;
            }
        }
        Overlay::Picker { kind, query, mut index } => {
            if take(ui, Key::Escape) {
                close(acrux);
                return;
            }
            // The custom model ID field submits with its own Enter.
            if ui.memory(|m| m.has_focus(list::custom_id())) {
                return;
            }
            let rows = rows(kind, &state);
            if arrows(ui, &mut index, rows.len()) {
                acrux.menus.reveal = true;
                acrux.overlay = Overlay::Picker { kind, query, index };
            }
            if take(ui, Key::Enter)
                && let Some(row) = rows.get(index)
            {
                choose(acrux, kind, &row.key, &row.name);
            }
        }
        Overlay::Skills { mut index } => {
            if take(ui, Key::Escape) {
                close(acrux);
                return;
            }
            skills::refresh(acrux, &state);
            if arrows(ui, &mut index, skills::rows(&acrux.menus).len()) {
                acrux.menus.reveal = true;
                acrux.overlay = Overlay::Skills { index };
            }
            if take(ui, Key::Enter) {
                skills::choose(acrux, index);
            }
        }
        _ => {
            let focused = acrux.focused_index();
            let Some(tab) = acrux.tabs.get(focused) else { return };
            let draft = tab.draft.clone();
            if acrux.menus.slash_draft != draft {
                acrux.menus.slash_draft.clone_from(&draft);
                acrux.menus.slash_index = 0;
                acrux.menus.dismissed = None;
            }
            let rows = slash_open(&acrux.menus, tab, &state);
            if rows.is_empty() {
                return;
            }
            if take(ui, Key::Escape) {
                acrux.menus.dismissed = Some(draft);
                acrux.focus_composer = true;
                return;
            }
            if arrows(ui, &mut acrux.menus.slash_index, rows.len()) {
                acrux.menus.reveal = true;
            }
            let Some(row) = rows.get(acrux.menus.slash_index) else { return };
            // A fully typed command that opens no menu is the composer's to send.
            let passes = draft == row.name && menu_command(&row.key).is_none();
            if !passes && take(ui, Key::Enter) {
                run_slash(ui, acrux, &row.key);
            }
        }
    }
}

/// Draws the menus. `area` is the body (conversation and composer); `composer_top` is where the
/// composer's space begins (mobile hangs its menus there). Returns commands for the focused tab.
pub fn show(ui: &mut Ui, acrux: &mut Acrux, area: Rect, composer_top: f32) -> Vec<Cmd> {
    let ctx = ui.ctx().clone();
    let Some(state) = acrux.active_state() else { return Vec::new() };
    let t = acrux.tokens.clone();
    // The real clock, not the sky's (which stands still while idle): open menus drift their
    // blobs and repaint (Full only); with nothing open nothing asks for frames.
    let env = Env {
        t: &t.fx,
        frost: acrux.frost,
        busy: state.turn_active,
        launching: false,
        fx: Fx::of(&ctx),
    };
    let composer_w = super::composer::width(area.width());

    // The approval card, then the lists over it.
    let cmds = approval::show(&ctx, &mut acrux.menus, &state, &t, &env, (area.center().x, composer_w, area.top(), composer_top));

    let menus = &acrux.menus;
    let picking_skill = matches!(acrux.overlay, Overlay::Skills { .. });
    let requested = match &acrux.overlay {
        Overlay::Skills { index } => {
            Some(list::List { rows: skills::rows(menus), lit: Some(*index), title: Some("Skills"), ..Default::default() })
        }
        Overlay::Picker { kind, index, .. } => Some(list::List {
            rows: rows(*kind, &state),
            lit: Some(*index),
            custom: *kind == PickerKind::Model,
            kind: Some(*kind),
            title: (!matches!(kind, PickerKind::Model | PickerKind::Mode | PickerKind::Effort)).then_some(kind.title()),
            effort_model: (*kind == PickerKind::Effort).then(|| state.current_model.clone()),
            ..Default::default()
        }),
        Overlay::None => acrux
            .tabs
            .get(acrux.focused_index())
            .map(|tab| slash_open(menus, tab, &state))
            .filter(|rows| !rows.is_empty())
            .map(|rows| list::List { lit: Some(menus.slash_index), rows, ..Default::default() }),
        _ => None,
    };
    let open = requested.is_some();
    if open {
        acrux.menus.last_list = requested;
    }
    let p = presence(&ctx, egui::Id::unique("acrux-menu-presence"), open, Motion::Float);
    if let Some(pet) = acrux.prefs.pet.as_ref() {
        acrux.menus.spirit.observe(&ctx, pet, &acrux.tabs, acrux.focused_index());
    }
    if !p.mounted && !acrux.menus.pet_open && acrux.overlay == Overlay::None
        && state.pending_permission.is_none() && composer_top < area.bottom()
        && let Some(pet) = acrux.prefs.pet.as_mut()
    {
        let stage = Rect::from_min_max(area.min, egui::pos2(area.right(), composer_top));
        let out = super::pet::chat::show(ui, pet, &mut acrux.menus.spirit, &t, &env, stage);
        if out.moved {
            acrux.prefs.save();
        }
        if out.clicked {
            super::pet::open(acrux);
        }
    }
    if p.mounted
        && let Some(menu) = acrux.menus.last_list.clone()
    {
        let w = composer_w.min(MENU_MAX_W);
        let place = (area.center().x - w / 2.0, w, list::Place::Above(composer_top));
        let reveal = std::mem::take(&mut acrux.menus.reveal);
        let out = list::show(ui, "composer", &t, &env, p, place, &menu, reveal, &mut acrux.menus.custom_model);
        if open {
            if let Some(i) = out.clicked
                && let Some(row) = menu.rows.get(i)
            {
                match menu.kind {
                    _ if picking_skill => skills::choose(acrux, i),
                    Some(kind) => choose(acrux, kind, &row.key, &row.name),
                    None => run_slash(ui, acrux, &row.key),
                }
            } else if let Some(id) = out.custom {
                acrux.menus.custom_model.clear();
                choose(acrux, PickerKind::Model, &id, &id);
            } else if out.close || (out.outside && (picking_skill || menu.kind.is_some())) {
                close(acrux);
            }
        }
    } else if !p.mounted {
        acrux.menus.last_list = None;
    }

    settings::show(&ctx, acrux, Some(&state), &env);
    if let Some(action) = tos_modal::show_tos_modal(&ctx, acrux, &env) {
        settings::execute_tos_action(&ctx, acrux, action);
    }
    tos_modal::show_auto_mode_modal(&ctx, acrux, &env);
    super::news::show_letter(&ctx, acrux);
    super::news::show_recap(&ctx, acrux);
    workspace::show(ui, acrux, &state.workspaces, &env);
    toast::show(&ctx, acrux, &env, (area.center().x, composer_top));
    cmds
}

/// The folder picker over a Git tab, for the tab's own folder.
pub fn show_git_folder(ui: &Ui, acrux: &mut Acrux) {
    let t = acrux.tokens.clone();
    let env = Env { t: &t.fx, frost: acrux.frost, busy: false, launching: false, fx: Fx::of(ui.ctx()) };
    let state = acrux.listed_tab().and_then(super::Tab::state).filter(|s| !s.remote_peer);
    let recent = state.map_or_else(|| acrux.config.recent_workspaces.clone(), |s| s.workspaces.clone());
    workspace::show(ui, acrux, &recent, &env);
}

/// Settings (and its toasts) over a body without an agent (the usage view), where there is no
/// composer to hang menus from.
pub fn show_without_agent(ui: &Ui, acrux: &mut Acrux) {
    if ui.is_enabled() && acrux.menus.tos_modal.is_some() && take(ui, Key::Escape) {
        acrux.menus.tos_modal = None;
    } else if ui.is_enabled() && acrux.overlay == Overlay::Settings && take(ui, Key::Escape) {
        close(acrux);
    }
    let ctx = ui.ctx().clone();
    let t = acrux.tokens.clone();
    let env = Env { t: &t.fx, frost: acrux.frost, busy: false, launching: false, fx: Fx::of(&ctx) };
    settings::show(&ctx, acrux, None, &env);
    if let Some(action) = tos_modal::show_tos_modal(&ctx, acrux, &env) {
        settings::execute_tos_action(&ctx, acrux, action);
    }
    tos_modal::show_auto_mode_modal(&ctx, acrux, &env);
    super::news::show_letter(&ctx, acrux);
    super::news::show_recap(&ctx, acrux);
    toast::show(&ctx, acrux, &env, (ui.max_rect().center().x, ui.max_rect().bottom()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_rows_filter_one_word_drafts() {
        let s = AppState::new(".".into(), Default::default());
        assert!(slash_rows("hello", &s).is_empty());
        assert!(slash_rows("/model opus", &s).is_empty());
        assert!(slash_rows("/", &s).len() > 5);
        assert!(slash_rows("/setti", &s).iter().any(|r| r.name == "/settings"));
    }
}
