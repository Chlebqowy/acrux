//! One Meissa session: Acrux's engine (`acrux::orbit::core`) runs the agent on tokio and
//! publishes `AppState` snapshots; Meissa owns only the UI fields (focus, composer, overlays,
//! scroll, theme) and sends everything else back as [`Cmd`]s.
//!
//! Orbit Deck's renderers and key handlers read and write one `AppState`, so each frame
//! [`App::refresh`] builds a merged `view` (the snapshot with Meissa's UI fields copied over it),
//! keys edit that view, and [`App::commit`] copies the UI fields back and turns config changes
//! into commands.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use acrux::orbit::config::AppConfig;
use acrux::orbit::core::{Cmd, Globals, TabHandle, caps_of};
use acrux::orbit::state::AppState;

use crate::links::Links;
use crate::settings::SettingsSheet;

/// Copies Meissa's own UI fields from one state to another.
macro_rules! ui_fields {
    ($from:expr, $to:expr) => {
        ui_fields!(@copy $from, $to; theme, focus, show_sidebar, show_inspector, show_palette,
            stream_scroll, stream_auto_follow, sidebar_section, sidebar_index, inspector_tool_index,
            input_lines, cursor_row, cursor_col, autocomplete_idx, undo_stack, redo_stack,
            history_idx, history_draft, palette_query, palette_idx, active_picker, picker_query,
            picker_idx, show_setup, setup_idx, show_keybinds, keybinds_scroll, show_settings,
            settings_idx, settings_editing, settings_edit_buf, should_quit)
    };
    (@copy $from:expr, $to:expr; $($f:ident),*) => {
        $( $to.$f = $from.$f.clone(); )*
    };
}

pub struct App {
    pub tab: TabHandle,
    pub globals: Globals,
    /// Meissa's UI fields (the rest of this state is unused).
    local: AppState,
    /// The last snapshot merged, to see what the engine changed since.
    prev: Arc<AppState>,
    /// What the UI draws and the keys edit.
    pub view: AppState,
    /// The Links sheet: sharing, saved peers and Claude Remote Control.
    pub links: Links,
    /// The Settings sheet: Acrux's tabbed settings adapted for Meissa.
    pub settings: SettingsSheet,
    /// A config Meissa changed and sent, shown until the engine's snapshot has it too.
    pending_config: Option<(AppConfig, String)>,
    /// Slash commands the engine itself knows (Acrux's UI commands are dropped from the list).
    native: HashSet<String>,
    started: Instant,
}

impl App {
    pub fn new(tab: TabHandle, globals: Globals, mut local: AppState, links: Links, settings: SettingsSheet) -> Self {
        let native = local.slash_commands.iter().map(|c| c.name.clone()).collect();
        let snap = tab.state();
        local.theme = acrux::orbit::theme::Theme::load(local.config.theme_mode);
        let mut app = Self {
            tab,
            globals,
            view: (*snap).clone(),
            prev: snap,
            local,
            links,
            settings,
            pending_config: None,
            native,
            started: Instant::now(),
        };
        app.refresh();
        app
    }

    pub fn send(&self, cmd: Cmd) {
        self.tab.send(cmd);
    }

    /// Breathing clock: one tick per 100 ms (`Theme::thinking_bar_colors`).
    fn tick(&self) -> u64 {
        (self.started.elapsed().as_millis() / 100) as u64
    }

    /// Rebuilds `view` from the newest snapshot and Meissa's UI fields.
    pub fn refresh(&mut self) {
        if let Some(text) = self.links.poll() {
            self.local.toast = Some((text, Instant::now()));
        }
        let snap = self.tab.state();
        self.adopt(&snap);
        let mut view = (*snap).clone();
        ui_fields!(self.local, view);
        // The newer toast wins (the engine's or one Meissa raised itself).
        if let Some((_, at)) = &self.local.toast
            && view.toast.as_ref().is_none_or(|(_, t)| t < at)
        {
            view.toast = self.local.toast.clone();
        }
        if let Some((config, _)) = &self.pending_config {
            if sig(&snap.config) == sig(config) {
                self.pending_config = None;
            } else {
                view.config = config.clone();
            }
        }
        // Acrux's own UI commands (tabs, editor, terminal, ...) have no meaning here,
        // except the four mode commands Meissa shares.
        view.slash_commands.retain(|c| {
            self.native.contains(&c.name)
                || crate::mode::Mode::from_slash(&format!("/{}", c.name)).is_some()
                || acrux::ui::commands::find(&format!("/{}", c.name)).is_none()
        });
        // No hue animation: the linked-mode shift snaps to its target.
        view.link_hue_current = view.link_hue_target;
        view.tick = self.tick();
        self.links.mask(&mut view);
        self.view = view;
        self.prev = snap;
    }

    /// Takes over what the engine opened or switched (slash commands like `/settings`, `/model`,
    /// `/theme`, `/quit`), then clears the engine's flags so it can raise them again.
    fn adopt(&mut self, snap: &AppState) {
        // The sheet never opens by itself (a key meant for the composer must not let a device in).
        if let Some(code) = &snap.remote_pair_code
            && self.prev.remote_pair_code.as_ref() != Some(code)
            && !self.links.open
        {
            self.local.toast = Some((format!("A device wants to pair. Code {code}: Ctrl+Y to answer"), Instant::now()));
        }
        let prev = &self.prev;
        let mut dismiss = false;
        macro_rules! rising {
            ($($f:ident),*) => {$(
                if snap.$f && !prev.$f {
                    self.local.$f = true;
                    dismiss = true;
                }
            )*};
        }
        rising!(show_settings, show_keybinds, show_setup, show_palette);
        if snap.show_settings && !prev.show_settings {
            self.local.settings_editing = false;
            self.settings.open(None);
        }
        if snap.active_picker.is_some() && snap.active_picker != prev.active_picker {
            self.local.active_picker = snap.active_picker;
            self.local.picker_query = snap.picker_query.clone();
            self.local.picker_idx = snap.picker_idx;
            self.send(Cmd::ClosePicker);
        }
        if snap.should_quit {
            self.local.should_quit = true;
        }
        if snap.show_sidebar != prev.show_sidebar {
            self.local.show_sidebar = snap.show_sidebar;
        }
        if snap.show_inspector != prev.show_inspector {
            self.local.show_inspector = snap.show_inspector;
        }
        if snap.theme.mode != prev.theme.mode {
            self.local.theme = snap.theme.clone();
        }
        if dismiss {
            self.send(Cmd::DismissOverlays);
        }
    }

    /// Keeps what the keys changed in `view`: UI fields stay here, a new toast is Meissa's, and a
    /// changed config goes to the engine (and the usage scanner's budgets).
    pub fn commit(&mut self) {
        ui_fields!(self.view, self.local);
        if self.view.toast.as_ref().map(|t| t.1) != self.prev.toast.as_ref().map(|t| t.1) {
            self.local.toast = self.view.toast.clone();
        }
        let shown = self.pending_config.as_ref().map(|(c, _)| c).unwrap_or(&self.prev.config);
        let now = sig(&self.view.config);
        if now != sig(shown) {
            let _ = self.globals.caps.send(caps_of(&self.view.config));
            self.send(Cmd::Config(Box::new(self.view.config.clone())));
            self.pending_config = Some((self.view.config.clone(), now));
        }
    }
}

/// A comparable fingerprint of a config (it has no `PartialEq`).
fn sig(config: &AppConfig) -> String {
    serde_json::to_string(config).unwrap_or_default()
}
