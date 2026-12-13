//! Orbit Deck's keys (agytui `handle_key` and the modal handlers), working on the merged view
//! (`App::view`): UI changes edit it directly, everything the engine does becomes a [`Cmd`].
//! Dropped from Deck: tiled panes and the raw protocol log. The Links sheet's keys are in `links`.

use acrux::orbit::backend::BackendKind;
use acrux::orbit::core::Cmd;
use acrux::orbit::state::{AppState, FocusPane, PickerKind, SidebarSection};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEventKind};

use crate::clipboard::{clipboard_get, clipboard_set};
use crate::links::{Links, Page};
use crate::mode::Mode;
use crate::settings::{Action as SettingsAction, Page as SettingsPage, SettingsSheet};

/// What a key asks for beyond editing the view.
pub enum Effect {
    Cmd(Cmd),
    /// Agent Setup: run the install (`false`) or sign-in (`true`) of an agent in the terminal.
    Setup(BackendKind, bool),
    /// Inspector `r`: force-refresh usage limits.
    RefreshUsage,
}

pub struct Keys<'a> {
    pub s: &'a mut AppState,
    pub codex_models: &'a [acrux::orbit::acp::ModelOption],
    pub links: &'a mut Links,
    pub settings: &'a mut SettingsSheet,
    pub out: Vec<Effect>,
}

impl Keys<'_> {
    fn cmd(&mut self, cmd: Cmd) {
        self.out.push(Effect::Cmd(cmd));
    }

    /// A slash command the engine runs (not recorded in the prompt history by Deck's keys,
    /// but the engine's `Submit` does; that matches typing it).
    fn slash(&mut self, line: &str) {
        self.cmd(Cmd::Submit(line.to_string()));
    }

    fn open_picker(&mut self, kind: PickerKind) {
        if kind == PickerKind::Session {
            // The engine refreshes the session list first, then opens it (adopted by `App`).
            self.cmd(Cmd::OpenSessionPicker);
        } else {
            self.s.open_picker(kind);
        }
    }

    fn open_links(&mut self) {
        self.close_modals();
        let page = if self.s.remote_peer { Page::Peers } else { Page::Share };
        self.links.show(page);
    }

    fn close_modals(&mut self) {
        self.s.show_palette = false;
        self.s.active_picker = None;
        self.s.show_setup = false;
        self.s.show_keybinds = false;
        self.s.show_settings = false;
    }

    fn answer(&mut self, kinds: &[&'static str]) {
        self.cmd(Cmd::Permission(kinds.to_vec()));
    }

    fn switch_agent(&mut self, kind: BackendKind) {
        self.cmd(Cmd::Pick(
            PickerKind::Backend,
            acrux::orbit::state::PickerOption {
                id: kind.short_label().to_string(),
                label: kind.label().to_string(),
                description: String::new(),
                active: false,
                restricted: false,
            },
        ));
    }

    fn fold_current(&mut self) {
        match Mode::of(self.s) {
            Mode::Inspector => {
                if let Some(t) = self.s.tools.get(self.s.inspector_tool_index) {
                    let id = t.id.clone();
                    self.cmd(Cmd::ToggleTool(id));
                }
            }
            Mode::Composer | Mode::Conversation => {
                if let Some(i) = last_thought(self.s) {
                    self.cmd(Cmd::ToggleThought(i));
                }
            }
            _ => {}
        }
    }

    fn copy_remote_url(&mut self) {
        let copied = self
            .s
            .remote_link
            .as_deref()
            .or(self.s.remote_url.as_deref())
            .is_some_and(clipboard_set);
        self.s.set_toast(if copied {
            "Copied the phone link URL"
        } else {
            "No phone link URL to copy (start sharing first)"
        });
    }

    pub fn key(&mut self, key: KeyEvent) {
        let key = if self.s.show_settings || self.s.show_setup || self.links.open || self.s.active_picker.is_some() || self.s.show_palette {
            key
        } else {
            match crate::shortcuts::remap(key, &self.settings.prefs.shortcuts) {
                Some(k) => k,
                None => return,
            }
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);

        if self.s.show_setup {
            self.setup_key(key);
            return;
        }
        if self.s.show_settings {
            self.settings_key(key);
            return;
        }

        if self.links.open {
            if ctrl && matches!(key.code, KeyCode::Char('q' | 'Q')) {
                self.s.should_quit = true;
            } else {
                self.links.key(key, self.s, &mut self.out);
            }
            return;
        }

        // F1 toggles the keybindings sheet from anywhere.
        if key.code == KeyCode::F(1) {
            let open = !self.s.show_keybinds;
            self.close_modals();
            self.s.show_keybinds = open;
            self.s.keybinds_scroll = 0;
            return;
        }
        if self.s.show_keybinds {
            let s = &mut self.s;
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => s.show_keybinds = false,
                KeyCode::Up | KeyCode::Char('k') => s.keybinds_scroll = s.keybinds_scroll.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => s.keybinds_scroll = s.keybinds_scroll.saturating_add(1),
                KeyCode::PageUp => s.keybinds_scroll = s.keybinds_scroll.saturating_sub(8),
                KeyCode::PageDown => s.keybinds_scroll = s.keybinds_scroll.saturating_add(8),
                _ => {}
            }
            return;
        }

        if self.s.active_picker.is_some() {
            if ctrl && matches!(key.code, KeyCode::Char('q' | 'Q')) {
                self.s.should_quit = true;
            } else {
                self.picker_key(key);
            }
            return;
        }

        // Shift+F5 checks for installed agents again (Acrux parity).
        if key.code == KeyCode::F(5) && shift && !ctrl && !alt {
            self.s.set_toast("Checking installed agents…");
            self.cmd(Cmd::DetectAgents);
            return;
        }

        if alt {
            match key.code {
                KeyCode::Char('x') | KeyCode::Char('X') => return self.cmd(Cmd::Halt),
                KeyCode::Char('z') | KeyCode::Char('Z') => return self.cmd(Cmd::Palette("toggle_pause".into())),
                KeyCode::Enter => return self.cmd(Cmd::ResendUnseen),
                KeyCode::Char('1') => return self.switch_agent(BackendKind::Agy),
                KeyCode::Char('2') => return self.switch_agent(BackendKind::Claude),
                KeyCode::Char('3') => return self.switch_agent(BackendKind::Codex),
                KeyCode::Char('4') => return self.switch_agent(BackendKind::Local),
                KeyCode::Char('9') => return self.switch_agent(BackendKind::Kimi),
                KeyCode::Char('s') | KeyCode::Char('S') => return self.slash("/cloud save"),
                KeyCode::Char('t') | KeyCode::Char('T') => return self.slash("/cloud status"),
                KeyCode::Char('i') | KeyCode::Char('I') => return self.slash("/cloud init"),
                KeyCode::Char('l') | KeyCode::Char('L') => return self.slash("/cloud next"),
                KeyCode::Char('k') | KeyCode::Char('K') => {
                    self.s.inspector_tool_index = self.s.inspector_tool_index.saturating_sub(1);
                    return;
                }
                KeyCode::Char('j') | KeyCode::Char('J') => {
                    if self.s.inspector_tool_index + 1 < self.s.tools.len() {
                        self.s.inspector_tool_index += 1;
                    }
                    return;
                }
                KeyCode::Char('o') | KeyCode::Char('O') => {
                    if let Some(t) = self.s.tools.get(self.s.inspector_tool_index) {
                        let id = t.id.clone();
                        self.cmd(Cmd::ToggleTool(id));
                    }
                    return;
                }
                KeyCode::Char('y') | KeyCode::Char('Y') if self.s.pending_permission.is_some() => {
                    return self.answer(&["allow_once", "allow_always"]);
                }
                KeyCode::Char('a') | KeyCode::Char('A') if self.s.pending_permission.is_some() => {
                    return self.answer(&["allow_always", "allow_once"]);
                }
                KeyCode::Char('n') | KeyCode::Char('N') if self.s.pending_permission.is_some() => {
                    return self.answer(&["reject_once", "reject_always"]);
                }
                KeyCode::PageUp => {
                    self.s.stream_auto_follow = false;
                    self.s.stream_scroll = 0;
                    return;
                }
                KeyCode::PageDown => {
                    self.s.stream_auto_follow = true;
                    return;
                }
                _ => {}
            }
        }

        if ctrl && self.ctrl_key(key.code, shift) {
            return;
        }

        if self.s.show_palette {
            self.palette_key(key);
            return;
        }

        // Escape: stop the turn, leave Composer into Conversation mode, or return to Composer.
        if key.code == KeyCode::Esc {
            if self.s.turn_active {
                self.cmd(Cmd::Halt);
            } else if Mode::of(self.s) == Mode::Composer {
                Mode::Conversation.enter(self.s);
            } else {
                Mode::Composer.enter(self.s);
            }
            return;
        }

        // Permission answers while the draft is empty.
        let composer_empty = self.s.input_lines.len() == 1 && self.s.input_lines[0].is_empty();
        if self.s.pending_permission.is_some() && !ctrl && composer_empty {
            match key.code {
                KeyCode::Char('y') => return self.answer(&["allow_once", "allow_always"]),
                KeyCode::Char('a') => return self.answer(&["allow_always", "allow_once"]),
                KeyCode::Char('n') => return self.answer(&["reject_once", "reject_always"]),
                _ => {}
            }
        }

        // Tab completes a slash command in Composer, moves sections in Sidebar mode, else cycles focus.
        if key.code == KeyCode::Tab || key.code == KeyCode::BackTab {
            if Mode::of(self.s) == Mode::Sidebar {
                let forward = key.code == KeyCode::Tab;
                self.sidebar_section_step(forward);
                return;
            }
            let s = &mut self.s;
            let matches = s.matching_slash_commands();
            if !matches.is_empty() && s.focus == FocusPane::Composer && key.code == KeyCode::Tab {
                if let Some(chosen) = matches.get(s.autocomplete_idx) {
                    let text = format!("/{}", chosen.name);
                    s.input_lines = vec![text.clone()];
                    s.cursor_row = 0;
                    s.cursor_col = text.chars().count();
                }
                return;
            }
            let mut order = vec![FocusPane::Composer, FocusPane::Stream];
            if s.show_inspector {
                order.push(FocusPane::Inspector);
            }
            if s.show_sidebar {
                order.push(FocusPane::Sidebar);
            }
            let at = order.iter().position(|f| *f == s.focus).unwrap_or(0);
            let step = if key.code == KeyCode::BackTab { order.len() - 1 } else { 1 };
            s.focus = order[(at + step) % order.len()];
            return;
        }

        match key.code {
            KeyCode::PageUp => {
                self.s.stream_auto_follow = false;
                self.s.stream_scroll = self.s.stream_scroll.saturating_sub(8);
                return;
            }
            KeyCode::PageDown => {
                self.s.stream_scroll = self.s.stream_scroll.saturating_add(8);
                return;
            }
            _ => {}
        }

        match Mode::of(self.s) {
            Mode::Composer => self.composer_key(key.code, shift, ctrl),
            Mode::Conversation => self.conversation_key(key.code),
            Mode::Inspector => self.inspector_key(key.code),
            Mode::Sidebar => self.sidebar_key(key.code),
            Mode::Settings => {}
        }
    }

    /// Ctrl shortcuts; `true` when the key was used.
    fn ctrl_key(&mut self, code: KeyCode, shift: bool) -> bool {
        let composer = self.s.focus == FocusPane::Composer;
        match code {
            KeyCode::Enter => self.cmd(Cmd::ResendUnseen),
            KeyCode::Char('q') | KeyCode::Char('Q') => self.s.should_quit = true,
            KeyCode::Char('c') | KeyCode::Char('C') => {
                let prompt = self.s.input_text();
                let copied = if composer && !prompt.is_empty() { Some(prompt) } else { self.s.latest_output_text() };
                match copied {
                    Some(txt) if clipboard_set(&txt) => {
                        self.s.set_toast(format!("Copied {} chars to clipboard", txt.chars().count()))
                    }
                    Some(_) => self.s.set_toast("Clipboard copy failed"),
                    None => self.s.set_toast("Nothing to copy yet"),
                }
            }
            KeyCode::Char('x') | KeyCode::Char('X') if composer => {
                let txt = self.s.input_text();
                if !txt.is_empty() && clipboard_set(&txt) {
                    self.s.snapshot_undo();
                    self.s.clear_input();
                    self.s.set_toast("Cut prompt to clipboard");
                }
            }
            KeyCode::Char('v') | KeyCode::Char('V') if composer => {
                if let Some(txt) = clipboard_get().filter(|t| !t.is_empty()) {
                    self.s.insert_str(&txt);
                }
            }
            KeyCode::Char('z') | KeyCode::Char('Z') if composer => {
                if shift || code == KeyCode::Char('Z') {
                    if self.s.redo_input() {
                        self.s.set_toast("Redo");
                    }
                } else if self.s.undo_input() {
                    self.s.set_toast("Undo");
                }
            }
            KeyCode::Left if composer => self.s.move_word_left(),
            KeyCode::Right if composer => self.s.move_word_right(),
            KeyCode::Home if composer => {
                self.s.cursor_row = 0;
                self.s.cursor_col = 0;
            }
            KeyCode::End if composer => {
                self.s.cursor_row = self.s.input_lines.len().saturating_sub(1);
                self.s.cursor_col = self.s.input_lines[self.s.cursor_row].chars().count();
            }
            KeyCode::Backspace if composer => self.s.delete_word_backward(),
            KeyCode::Delete if composer => self.s.delete_word_forward(),
            // Mode switching (Acrux parity)
            KeyCode::Char('L') | KeyCode::Char('l') if shift => self.open_links(),
            KeyCode::Char('l') => {
                self.close_modals();
                Mode::Composer.enter(self.s);
            }
            KeyCode::Char(' ') if shift => {
                self.close_modals();
                Mode::Composer.enter(self.s);
            }
            KeyCode::Char('M') | KeyCode::Char('m') if shift => {
                self.close_modals();
                Mode::Conversation.enter(self.s);
            }
            KeyCode::Char('B') | KeyCode::Char('b') if shift => self.s.toggle_sidebar(),
            KeyCode::Char('b') => {
                self.close_modals();
                if Mode::of(self.s) == Mode::Sidebar {
                    Mode::Composer.enter(self.s);
                } else {
                    Mode::Sidebar.enter(self.s);
                }
            }
            KeyCode::Char('I') | KeyCode::Char('i') if shift => self.s.toggle_inspector(),
            KeyCode::Char('i') => {
                self.close_modals();
                if Mode::of(self.s) == Mode::Inspector {
                    Mode::Composer.enter(self.s);
                } else {
                    Mode::Inspector.enter(self.s);
                }
            }
            KeyCode::Char('.') => self.fold_current(),
            KeyCode::Char('n') => self.slash("/new"),
            KeyCode::Char('G') | KeyCode::Char('g') if shift => self.slash("/sync"),
            KeyCode::Char('O') | KeyCode::Char('o') if shift => self.open_picker(PickerKind::Workspace),
            KeyCode::Char('R') | KeyCode::Char('r') if shift => self.copy_remote_url(),
            KeyCode::Char('h') => self.cmd(Cmd::Palette("rollover_session".into())),
            KeyCode::Char('T') | KeyCode::Char('t') if shift => {
                let prev = self.s.config.theme_mode.cycle(-1);
                self.s.config.theme_mode = prev;
                self.s.theme = acrux::orbit::theme::Theme::load(prev);
                self.s.config.save();
            }
            KeyCode::Char('t') => self.s.toggle_theme(),
            KeyCode::Char(',') => {
                let open = !self.s.show_settings;
                self.close_modals();
                self.s.show_settings = open;
                if open {
                    self.settings.open(None);
                }
            }
            KeyCode::Char('u') | KeyCode::Char('U') => {
                let open = !self.s.show_setup;
                self.close_modals();
                self.s.show_setup = open;
                self.cmd(Cmd::DetectAgents);
            }
            KeyCode::Char('g') => self.open_picker(PickerKind::Backend),
            KeyCode::Char('m') => self.open_picker(PickerKind::Model),
            KeyCode::Char('o') => self.open_picker(PickerKind::Mode),
            KeyCode::Char('e') => self.open_picker(PickerKind::Effort),
            KeyCode::Char('d') | KeyCode::Char('D') => self.open_picker(PickerKind::Workspace),
            KeyCode::Char('s') => self.open_picker(PickerKind::Session),
            KeyCode::Char('y') => self.open_links(),
            KeyCode::Char('P' | 'p') => {
                let open = !self.s.show_palette;
                self.s.active_picker = None;
                self.s.show_palette = open;
                self.s.palette_query.clear();
                self.s.palette_idx = 0;
            }
            KeyCode::Char('r') => {
                if let Some(i) = last_thought(self.s) {
                    self.cmd(Cmd::ToggleThought(i));
                }
            }
            KeyCode::Char('k') if self.s.pending_permission.is_some() => {
                self.answer(&["allow_once", "allow_always"])
            }
            _ => return false,
        }
        true
    }

    fn composer_key(&mut self, code: KeyCode, shift: bool, ctrl: bool) {
        let s = &mut *self.s;
        match code {
            KeyCode::Enter if shift => s.insert_newline(),
            KeyCode::Enter => {
                let auto = s.matching_slash_commands().get(s.autocomplete_idx).map(|c| format!("/{}", c.name));
                let text = s.input_text().trim().to_string();
                if text.is_empty() {
                    return;
                }
                s.clear_input();
                s.stream_auto_follow = true;
                let line = auto.unwrap_or(text);
                self.submit(line);
            }
            KeyCode::Backspace => s.backspace(),
            KeyCode::Delete => s.delete_char_forward(),
            KeyCode::Home => s.cursor_col = 0,
            KeyCode::End => s.cursor_col = s.input_lines[s.cursor_row].chars().count(),
            KeyCode::Left => s.move_left(),
            KeyCode::Right => s.move_right(),
            KeyCode::Up => {
                if !s.matching_slash_commands().is_empty() {
                    s.autocomplete_idx = s.autocomplete_idx.saturating_sub(1);
                } else if s.cursor_row > 0 {
                    s.cursor_row -= 1;
                    s.cursor_col = s.cursor_col.min(s.input_lines[s.cursor_row].chars().count());
                } else {
                    s.history_prev();
                }
            }
            KeyCode::Down => {
                let n = s.matching_slash_commands().len();
                if n > 0 {
                    if s.autocomplete_idx + 1 < n {
                        s.autocomplete_idx += 1;
                    }
                } else if s.cursor_row + 1 < s.input_lines.len() {
                    s.cursor_row += 1;
                    s.cursor_col = s.cursor_col.min(s.input_lines[s.cursor_row].chars().count());
                } else {
                    s.history_next();
                }
            }
            KeyCode::Char(c) if !ctrl => s.insert_char(c),
            _ => {}
        }
    }

    /// A composer line: the link commands the terminal handles itself, else the engine.
    fn submit(&mut self, line: String) {
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some("/remote"), Some("link")) => {
                // The engine has no clipboard; the terminal does.
                let copied = self.s.remote_link.as_deref().is_some_and(clipboard_set);
                self.s.set_toast(if copied { "Copied the pairing link: it works once" } else { "No pairing link to copy (/remote on first)" });
            }
            // Pairing happens in the sheet, so the invitation never lands in the prompt history.
            (Some("/connect" | "/connect-phone" | "/connect-pc"), Some(link)) if link.starts_with("orbit://") => {
                self.links.show(Page::Peers);
                self.links.pair(link);
            }
            (Some(cmd), None) if Mode::from_slash(cmd).is_some() => {
                if let Some(m) = Mode::from_slash(cmd) {
                    self.close_modals();
                    m.enter(self.s);
                }
            }
            (Some("/settings" | "/config"), arg) => {
                self.close_modals();
                self.s.show_settings = true;
                self.settings.open(arg.and_then(SettingsPage::parse));
            }
            (Some("/remote"), arg) => {
                if matches!(arg, None | Some("on" | "start")) && self.s.remote_url.is_none() {
                    self.links.show(Page::Share);
                }
                self.cmd(Cmd::Submit(line));
            }
            _ => self.cmd(Cmd::Submit(line)),
        }
    }

    fn conversation_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.s.stream_auto_follow = false;
                self.s.stream_scroll = self.s.stream_scroll.saturating_sub(2);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.s.stream_scroll = self.s.stream_scroll.saturating_add(2);
            }
            KeyCode::Char('G') | KeyCode::End => self.s.stream_auto_follow = true,
            KeyCode::Char('g') | KeyCode::Home => {
                self.s.stream_auto_follow = false;
                self.s.stream_scroll = 0;
            }
            KeyCode::Char('[') => {
                self.s.inspector_tool_index = self.s.inspector_tool_index.saturating_sub(1);
            }
            KeyCode::Char(']') => {
                if self.s.inspector_tool_index + 1 < self.s.tools.len() {
                    self.s.inspector_tool_index += 1;
                }
            }
            KeyCode::Char('o') | KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(t) = self.s.tools.get(self.s.inspector_tool_index) {
                    let id = t.id.clone();
                    self.cmd(Cmd::ToggleTool(id));
                }
            }
            KeyCode::Char('t') => {
                if let Some(i) = last_thought(self.s) {
                    self.cmd(Cmd::ToggleThought(i));
                }
            }
            KeyCode::Char('c' | 'C') => match self.s.latest_output_text() {
                Some(txt) if clipboard_set(&txt) => {
                    self.s.set_toast(format!("Copied {} chars to clipboard", txt.chars().count()))
                }
                Some(_) => self.s.set_toast("Clipboard copy failed"),
                None => self.s.set_toast("Nothing to copy yet"),
            },
            KeyCode::Char('i') => Mode::Composer.enter(self.s),
            _ => {}
        }
    }

    fn inspector_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.s.inspector_tool_index = self.s.inspector_tool_index.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.s.inspector_tool_index + 1 < self.s.tools.len() {
                    self.s.inspector_tool_index += 1;
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(t) = self.s.tools.get(self.s.inspector_tool_index) {
                    let id = t.id.clone();
                    self.cmd(Cmd::ToggleTool(id));
                }
            }
            KeyCode::Char('r') => {
                self.s.set_toast("Refreshing usage…");
                self.out.push(Effect::RefreshUsage);
            }
            KeyCode::Char('i') => Mode::Composer.enter(self.s),
            _ => {}
        }
    }

    fn sidebar_section_step(&mut self, forward: bool) {
        use SidebarSection as S;
        let order = [S::Workspaces, S::Sessions, S::Backend, S::Models, S::Modes, S::Commands];
        let at = order.iter().position(|x| *x == self.s.sidebar_section).unwrap_or(0);
        let step = if forward { 1 } else { order.len() - 1 };
        self.s.sidebar_section = order[(at + step) % order.len()];
        self.s.sidebar_index = 0;
    }

    fn sidebar_key(&mut self, code: KeyCode) {
        use SidebarSection as S;
        match code {
            KeyCode::Char(c @ '1'..='6') => {
                let order = [S::Workspaces, S::Sessions, S::Backend, S::Models, S::Modes, S::Commands];
                self.s.sidebar_section = order[(c as u8 - b'1') as usize];
                self.s.sidebar_index = 0;
            }
            KeyCode::Up | KeyCode::Char('k') => self.s.sidebar_index = self.s.sidebar_index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                self.s.sidebar_index = self.s.sidebar_index.saturating_add(1).min(sidebar_max(self.s));
            }
            KeyCode::Left | KeyCode::Char('h') => self.sidebar_section_step(false),
            KeyCode::Right | KeyCode::Char('l') => self.sidebar_section_step(true),
            KeyCode::Char('n') => self.slash("/new"),
            KeyCode::Char('s') => self.slash("/sync"),
            KeyCode::Char('c') => self.slash("/cloud save"),
            KeyCode::Char('i') => Mode::Composer.enter(self.s),
            // Meissa's command list is filtered (`App::refresh`), so run commands by name.
            KeyCode::Enter if self.s.sidebar_section == S::Commands => {
                if let Some(c) = self.s.slash_commands.get(self.s.sidebar_index) {
                    let line = format!("/{}", c.name);
                    self.slash(&line);
                }
            }
            KeyCode::Enter => {
                let (section, index) = (self.s.sidebar_section, self.s.sidebar_index);
                self.cmd(Cmd::Sidebar(section, index));
            }
            _ => {}
        }
    }

    fn palette_key(&mut self, key: KeyEvent) {
        let s = &mut *self.s;
        let len = palette_items(s).len();
        match key.code {
            KeyCode::Esc => s.show_palette = false,
            KeyCode::Up => s.palette_idx = s.palette_idx.saturating_sub(1),
            KeyCode::Down if s.palette_idx + 1 < len => s.palette_idx += 1,
            KeyCode::PageUp => s.palette_idx = s.palette_idx.saturating_sub(6),
            KeyCode::PageDown if len > 0 => s.palette_idx = (s.palette_idx + 6).min(len - 1),
            KeyCode::Backspace => {
                s.palette_query.pop();
                s.palette_idx = 0;
            }
            KeyCode::Char(c) => {
                s.palette_query.push(c);
                s.palette_idx = 0;
            }
            KeyCode::Enter => {
                let chosen = palette_items(s).get(s.palette_idx).map(|i| i.id);
                s.show_palette = false;
                if let Some(id) = chosen {
                    self.palette_action(id);
                }
            }
            _ => {}
        }
    }

    /// A palette entry: UI ones here, the rest by the engine.
    fn palette_action(&mut self, id: &'static str) {
        match id {
            "open_settings" => {
                self.s.show_settings = true;
                self.settings.open(None);
            }
            "show_keybinds" => {
                self.s.show_keybinds = true;
                self.s.keybinds_scroll = 0;
            }
            "open_setup" => {
                self.s.show_setup = true;
                self.cmd(Cmd::DetectAgents);
            }
            "switch_backend" => self.open_picker(PickerKind::Backend),
            "pick_model" | "cycle_model" => self.open_picker(PickerKind::Model),
            "pick_mode" | "cycle_mode" => self.open_picker(PickerKind::Mode),
            "pick_effort" | "cycle_effort" => self.open_picker(PickerKind::Effort),
            "pick_workspace" => self.open_picker(PickerKind::Workspace),
            "pick_session" => self.open_picker(PickerKind::Session),
            "toggle_remote" => {
                if self.s.remote_url.is_none() {
                    self.links.show(Page::Share);
                }
                self.cmd(Cmd::Palette(id.to_string()));
            }
            "toggle_theme" => self.s.toggle_theme(),
            "toggle_sidebar" => self.s.toggle_sidebar(),
            "toggle_inspector" => self.s.toggle_inspector(),
            "toggle_thought" => {
                if let Some(i) = last_thought(self.s) {
                    self.cmd(Cmd::ToggleThought(i));
                }
            }
            "quit" => self.s.should_quit = true,
            "new_session" => self.slash("/new"),
            other => self.cmd(Cmd::Palette(other.to_string())),
        }
    }

    fn picker_key(&mut self, key: KeyEvent) {
        let s = &mut *self.s;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let opts = picker_options(s);
        match key.code {
            KeyCode::Esc => s.active_picker = None,
            KeyCode::Up => s.picker_idx = s.picker_idx.saturating_sub(1),
            KeyCode::Down if s.picker_idx + 1 < opts.len() => s.picker_idx += 1,
            KeyCode::PageUp => s.picker_idx = s.picker_idx.saturating_sub(6),
            KeyCode::PageDown if !opts.is_empty() => {
                s.picker_idx = (s.picker_idx + 6).min(opts.len() - 1);
            }
            KeyCode::Tab if s.active_picker == Some(PickerKind::Workspace) => {
                if let Some(next) = crate::workspace::complete_query(s, &opts) {
                    s.picker_query = next;
                    s.picker_idx = 0;
                }
            }
            KeyCode::Backspace if ctrl => {
                crate::workspace::pop_segment(&mut s.picker_query);
                s.picker_idx = 0;
            }
            KeyCode::Char('w' | 'W') if ctrl => {
                crate::workspace::pop_segment(&mut s.picker_query);
                s.picker_idx = 0;
            }
            KeyCode::Char('u' | 'U') if ctrl => {
                s.picker_query.clear();
                s.picker_idx = 0;
            }
            KeyCode::Char('v' | 'V') if ctrl => {
                if let Some(txt) = clipboard_get() {
                    let line = txt.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
                    if !line.is_empty() {
                        s.picker_query.push_str(line);
                        s.picker_idx = 0;
                    }
                }
            }
            KeyCode::Backspace => {
                s.picker_query.pop();
                s.picker_idx = 0;
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                s.picker_query.push(c);
                s.picker_idx = 0;
            }
            KeyCode::Enter => {
                let Some(kind) = s.active_picker else { return };
                let chosen = opts.get(s.picker_idx.min(opts.len().saturating_sub(1))).cloned();
                if let Some(opt) = chosen {
                    s.active_picker = None;
                    s.stream_auto_follow = true;
                    self.cmd(Cmd::Pick(kind, opt));
                } else if kind == PickerKind::Workspace
                    && let Some(missing) = crate::workspace::missing_local_path(s)
                {
                    s.set_toast(format!("Folder not found: {missing}"));
                } else {
                    s.active_picker = None;
                }
            }
            _ => {}
        }
    }

    fn setup_key(&mut self, key: KeyEvent) {
        let s = &mut *self.s;
        let count = s.agent_registry.statuses.len();
        match key.code {
            KeyCode::Esc => s.show_setup = false,
            KeyCode::Up | KeyCode::Char('k') => s.setup_idx = s.setup_idx.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') if s.setup_idx + 1 < count => s.setup_idx += 1,
            KeyCode::Char('r') => {
                s.set_toast("Refreshed agent status");
                self.cmd(Cmd::DetectAgents);
            }
            KeyCode::Enter => {
                if let Some(st) = s.agent_registry.statuses.get(s.setup_idx) {
                    let id = st.kind.short_label().to_string();
                    let label = st.kind.label().to_string();
                    s.show_setup = false;
                    self.cmd(Cmd::Pick(
                        PickerKind::Backend,
                        acrux::orbit::state::PickerOption { id, label, description: String::new(), active: false, restricted: false },
                    ));
                }
            }
            KeyCode::Char('a') | KeyCode::Char('i') => {
                if let Some(st) = s.agent_registry.statuses.get(s.setup_idx) {
                    self.out.push(Effect::Setup(st.kind, key.code == KeyCode::Char('a')));
                }
            }
            _ => {}
        }
    }

    fn settings_key(&mut self, key: KeyEvent) {
        if let Some(action) = self.settings.key(key, self.s, self.codex_models) {
            match action {
                SettingsAction::OpenSetup => {
                    self.close_modals();
                    self.s.show_setup = true;
                    self.cmd(Cmd::DetectAgents);
                }
                SettingsAction::OpenLinks => self.open_links(),
                SettingsAction::SyncNow => self.slash("/sync"),
            }
        }
    }

    pub fn mouse(&mut self, kind: MouseEventKind) {
        let up = match kind {
            MouseEventKind::ScrollUp => true,
            MouseEventKind::ScrollDown => false,
            _ => return,
        };
        if self.links.open {
            return;
        }
        let s = &mut *self.s;
        let step = |i: &mut usize, len: usize| {
            if up {
                *i = i.saturating_sub(1);
            } else if *i + 1 < len {
                *i += 1;
            }
        };
        if s.show_settings {
            self.settings.scroll(up, s);
        } else if s.show_keybinds {
            s.keybinds_scroll = if up { s.keybinds_scroll.saturating_sub(2) } else { s.keybinds_scroll.saturating_add(2) };
        } else if s.active_picker.is_some() {
            let len = picker_options(s).len();
            step(&mut s.picker_idx, len);
        } else if s.show_palette {
            let len = palette_items(s).len();
            step(&mut s.palette_idx, len);
        } else if s.focus == FocusPane::Composer && !s.matching_slash_commands().is_empty() {
            let len = s.matching_slash_commands().len();
            step(&mut s.autocomplete_idx, len);
        } else if s.focus == FocusPane::Sidebar {
            let len = sidebar_max(s) + 1;
            step(&mut s.sidebar_index, len);
        } else if up {
            s.stream_auto_follow = false;
            s.stream_scroll = s.stream_scroll.saturating_sub(3);
        } else {
            s.stream_scroll = s.stream_scroll.saturating_add(3);
        }
    }
}

/// Options for the currently open picker (Workspace adds typed-path and disk suggestions).
pub fn picker_options(s: &AppState) -> Vec<acrux::orbit::state::PickerOption> {
    if s.active_picker == Some(PickerKind::Workspace) {
        crate::workspace::options(s)
    } else {
        s.picker_options()
    }
}

/// The palette without Deck's tiled-pane and raw-log entries (Meissa has neither).
pub fn palette_items(s: &AppState) -> Vec<acrux::orbit::state::CommandPaletteItem> {
    let mut items = s.palette_items();
    items.retain(|i| !matches!(i.id, "toggle_split" | "switch_tile" | "toggle_log"));
    items
}

fn sidebar_max(s: &AppState) -> usize {
    match s.sidebar_section {
        SidebarSection::Workspaces => s.workspaces.len().min(4).saturating_sub(1),
        SidebarSection::Sessions => s.sessions.len().min(4).saturating_sub(1),
        SidebarSection::Commands => s.slash_commands.len().saturating_sub(1),
        SidebarSection::Backend | SidebarSection::Models | SidebarSection::Modes => 0,
    }
}

/// Index of the last assistant message with a thought (Deck's `toggle_last_thought`).
fn last_thought(s: &AppState) -> Option<usize> {
    s.items.iter().rposition(|it| {
        matches!(it, acrux::orbit::state::StreamItem::Assistant { thought, .. } if !thought.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use acrux::orbit::config::AppConfig;

    fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn workspace_picker_accepts_typed_path_and_keeps_open_when_missing() {
        let root = std::env::temp_dir().join(format!(
            "meissa-keys-ws-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let target = root.join("project-a");
        std::fs::create_dir_all(&target).unwrap();

        let mut s = AppState::new(root.to_string_lossy().into_owned(), AppConfig::default());
        s.input_lines = vec!["keep my draft".into()];
        let mut links = Links::new(true);
        let mut settings = SettingsSheet::new(true);

        {
            let mut k = Keys { s: &mut s, codex_models: &[], links: &mut links, settings: &mut settings, out: Vec::new() };
            k.key(press(KeyCode::Char('d'), KeyModifiers::CONTROL));
            assert_eq!(k.s.active_picker, Some(PickerKind::Workspace));

            // Type a nonexistent path and press Enter: picker stays open with a toast.
            let missing = root.join("nope");
            for c in missing.to_string_lossy().chars() {
                k.key(press(KeyCode::Char(c), KeyModifiers::NONE));
            }
            k.key(press(KeyCode::Enter, KeyModifiers::NONE));
            assert_eq!(k.s.active_picker, Some(PickerKind::Workspace));
            assert!(k.out.is_empty());
            assert!(k.s.toast.as_ref().is_some_and(|(m, _)| m.contains("Folder not found")));

            // Ctrl+U clears the query without opening Agent Setup or touching the composer.
            k.key(press(KeyCode::Char('u'), KeyModifiers::CONTROL));
            assert!(k.s.picker_query.is_empty());
            assert!(!k.s.show_setup);
            assert_eq!(k.s.input_lines[0], "keep my draft");

            // Type an existing path prefix, Tab-complete, then Enter to switch workspace.
            let prefix = format!("{}{}pro", root.display(), std::path::MAIN_SEPARATOR);
            for c in prefix.chars() {
                k.key(press(KeyCode::Char(c), KeyModifiers::NONE));
            }
            k.key(press(KeyCode::Tab, KeyModifiers::NONE));
            assert!(k.s.picker_query.contains("project-a"));

            k.key(press(KeyCode::Enter, KeyModifiers::NONE));
            assert_eq!(k.s.active_picker, None);
            assert!(matches!(
                k.out.as_slice(),
                [Effect::Cmd(Cmd::Pick(PickerKind::Workspace, opt))]
                    if std::path::Path::new(&opt.id) == target.as_path()
            ));
        }

        let _ = std::fs::remove_dir_all(&root);
    }
}
