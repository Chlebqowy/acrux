//! The Links sheet's state and keys: sharing this session with a phone or PC, the saved peers this
//! computer can drive, and Claude Remote Control. The logic is Acrux's (`orbit::remote::peers`,
//! `orbit::claude_rc`); the peers are the ones in Acrux's `prefs.toml`. Drawn by `ui::links`.

use acrux::orbit::claude_rc;
use acrux::orbit::core::Cmd;
use acrux::orbit::remote::devices;
use acrux::orbit::remote::peers::{Joined, Joining, Peer, add_paired, full_url, parse_pairing, with_builtin};
use acrux::orbit::state::AppState;
use acrux::ui::prefs::Prefs;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::clipboard::{clipboard_get, clipboard_set, open_url};
use crate::keys::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Share,
    Peers,
    RemoteControl,
}

impl Page {
    pub const ALL: [(Self, &str); 3] =
        [(Self::Share, "This computer"), (Self::Peers, "Peers"), (Self::RemoteControl, "Claude RC")];
}

/// What the input line is being typed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Pair,
    Name,
    Url,
    Token,
    Workspace,
    RcLink,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pair => "Pairing link or <url> <token>",
            Self::Name => "Peer name",
            Self::Url => "Bridge URL",
            Self::Token => "Auth token",
            Self::Workspace => "Default folder (empty = bridge's)",
            Self::RcLink => "Remote Control link",
        }
    }
}

/// A destructive key waiting for its second press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    Forget,
    Remove,
}

#[derive(Default)]
pub struct Links {
    pub open: bool,
    pub page: Page,
    pub peers: Vec<Peer>,
    pub selected: usize,
    pub edit: Option<(Field, String)>,
    pub confirm: Option<Confirm>,
    pub joining: Option<Joining>,
    /// A demo's stand-in for `joining` (its code), for screenshots.
    pub demo_code: Option<String>,
    pub error: String,
    /// Linked devices, counted when the sheet opens or one pairs.
    pub devices: usize,
    /// Demo and screenshot runs never read or write the user's files.
    ephemeral: bool,
}

impl Links {
    pub fn new(ephemeral: bool) -> Self {
        let mut links = Self { ephemeral, ..Self::default() };
        links.reload();
        links
    }

    /// Reads the saved peers and counts the devices again (Acrux may have changed them).
    fn reload(&mut self) {
        let saved = if self.ephemeral { Vec::new() } else { Prefs::load().peers };
        self.peers = with_builtin(saved);
        self.selected = self.selected.min(self.peers.len() - 1);
        self.count_devices();
    }

    fn count_devices(&mut self) {
        if !self.ephemeral {
            self.devices = acrux::config_dir().map_or(0, |dir| devices::count(&dir));
        }
    }

    fn save(&mut self) {
        if !self.ephemeral
            && let Err(error) = Prefs::save_peers(&self.peers)
        {
            self.error = error;
        }
    }

    pub fn show(&mut self, page: Page) {
        if !self.open {
            self.reload();
            self.error.clear();
        }
        self.open = true;
        self.page = page;
        self.edit = None;
        self.confirm = None;
    }

    pub fn current(&self) -> Option<&Peer> {
        self.peers.get(self.selected)
    }

    /// Whether the engine is driving `peer`.
    pub fn is_driving(peer: &Peer, state: &AppState) -> bool {
        let shown = if peer.hide_url { &peer.name } else { &peer.url };
        state.remote_peer && state.peer_url == shown.trim()
    }

    /// Hides the addresses the user asked to keep off screen.
    pub fn mask(&self, view: &mut AppState) {
        if view.remote_url.is_some() && self.peers.iter().any(|p| p.builtin && p.hide_url) {
            view.remote_url = Some("address hidden".into());
        }
        if let Some(peer) = self.peers.iter().find(|p| p.hide_url && p.url.trim() == view.peer_url) {
            view.peer_url.clone_from(&peer.name);
        }
    }

    /// Applies a pairing link: starts the confirmed exchange, or saves a link that has a token.
    pub fn pair(&mut self, text: &str) {
        self.error.clear();
        let Some((mut peer, invite)) = parse_pairing(text) else {
            self.error = "Paste an orbit://pair?… link or a \"<url> <token>\" line.".into();
            return;
        };
        if peer.name.is_empty() {
            peer.name = format!("Peer {}", self.peers.len());
        }
        match invite {
            // The 100 ms tick picks up the answers.
            Some(invite) => match Joining::start(peer, &invite, || {}) {
                Ok(request) => self.joining = Some(request),
                Err(problem) => self.error = problem,
            },
            None => {
                self.selected = add_paired(&mut self.peers, peer);
                self.save();
            }
        }
    }

    /// Takes in the pairing exchange; returns a toast when something happened.
    pub fn poll(&mut self) -> Option<String> {
        match self.joining.as_mut()?.poll()? {
            Joined::Linked(peer) => {
                self.joining = None;
                // Others may have saved peers while this one was waiting.
                self.reload();
                self.selected = add_paired(&mut self.peers, peer);
                self.save();
                Some("Paired: Ctrl+Y, then Enter on the peer to drive it".into())
            }
            Joined::Failed(problem) => {
                self.joining = None;
                self.error.clone_from(&problem);
                Some(problem)
            }
        }
    }

    pub fn key(&mut self, key: KeyEvent, s: &mut AppState, out: &mut Vec<Effect>) {
        if self.edit.is_some() {
            return self.edit_key(key, s, out);
        }
        let confirm = self.confirm.take();
        match key.code {
            KeyCode::Esc if self.page == Page::Peers && self.joining.is_some() => self.joining = None,
            KeyCode::Esc => self.open = false,
            KeyCode::Tab | KeyCode::Right => self.turn(1),
            KeyCode::BackTab | KeyCode::Left => self.turn(Page::ALL.len() - 1),
            code => match self.page {
                Page::Share => self.share_key(code, confirm, s, out),
                Page::Peers => self.peers_key(code, confirm, s, out),
                Page::RemoteControl => self.rc_key(code, s),
            },
        }
    }

    fn turn(&mut self, step: usize) {
        let at = Page::ALL.iter().position(|(p, _)| *p == self.page).unwrap_or(0);
        self.page = Page::ALL[(at + step) % Page::ALL.len()].0;
        self.error.clear();
        self.count_devices();
    }

    fn share_key(&mut self, code: KeyCode, confirm: Option<Confirm>, s: &mut AppState, out: &mut Vec<Effect>) {
        match code {
            KeyCode::Char('s') => out.push(Effect::Cmd(Cmd::ToggleRemote)),
            KeyCode::Char(c @ ('a' | 'x')) if s.remote_pair_code.is_some() => {
                out.push(Effect::Cmd(Cmd::PairDecision(c == 'a')));
            }
            KeyCode::Char('c') => {
                let copied = s.remote_link.as_deref().is_some_and(clipboard_set);
                s.set_toast(if copied { "Copied the pairing link: it works once" } else { "No pairing link to copy (s starts sharing)" });
            }
            KeyCode::Char('h') => {
                if let Some(own) = self.peers.iter_mut().find(|p| p.builtin) {
                    own.hide_url = !own.hide_url;
                    self.save();
                }
            }
            KeyCode::Char('f') if confirm == Some(Confirm::Forget) => {
                out.push(Effect::Cmd(Cmd::ForgetDevices));
                self.devices = 0;
            }
            KeyCode::Char('f') => self.confirm = Some(Confirm::Forget),
            KeyCode::Char('r') => self.count_devices(),
            _ => {}
        }
    }

    fn peers_key(&mut self, code: KeyCode, confirm: Option<Confirm>, s: &mut AppState, out: &mut Vec<Effect>) {
        if let Some(request) = &mut self.joining {
            if code == KeyCode::Enter {
                request.confirm();
            }
            return;
        }
        let Some(peer) = self.peers.get(self.selected).cloned() else { return };
        let mut edit = |field, text: String| self.edit = Some((field, text));
        match code {
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.selected = (self.selected + 1).min(self.peers.len() - 1),
            KeyCode::Char('p') => edit(Field::Pair, String::new()),
            KeyCode::Char('n') if !peer.builtin => edit(Field::Name, peer.name),
            KeyCode::Char('u') => edit(Field::Url, peer.url),
            KeyCode::Char('t') => edit(Field::Token, peer.token),
            KeyCode::Char('w') => edit(Field::Workspace, peer.default_workspace),
            KeyCode::Char('h') => {
                self.peers[self.selected].hide_url = !peer.hide_url;
                self.save();
            }
            KeyCode::Enter => {
                if !full_url(&peer.url) || peer.token.trim().contains(char::is_whitespace) {
                    self.error = "This peer needs an http(s):// URL and a token without spaces.".into();
                    return;
                }
                out.push(Effect::Cmd(Cmd::Connect {
                    url: peer.url.trim().to_owned(),
                    token: peer.token.trim().to_owned(),
                    workspace: peer.default_workspace.trim().to_owned(),
                    fingerprint: peer.fingerprint,
                }));
                self.open = false;
            }
            KeyCode::Char('d') if s.remote_peer => {
                out.push(Effect::Cmd(Cmd::Submit("/reconnect".into())));
                s.set_toast("Reconnecting to this computer's agent");
            }
            KeyCode::Delete if !peer.builtin && confirm == Some(Confirm::Remove) => {
                self.peers.remove(self.selected);
                self.selected = 0;
                self.save();
            }
            KeyCode::Delete if !peer.builtin => self.confirm = Some(Confirm::Remove),
            _ => {}
        }
    }

    fn rc_key(&mut self, code: KeyCode, s: &mut AppState) {
        let rc = claude_rc::status();
        match code {
            KeyCode::Char('s') if rc.running => claude_rc::stop(),
            KeyCode::Char('s') if !self.ephemeral => {
                let cwd = std::path::PathBuf::from(&s.cwd);
                let cwd = if cwd.is_dir() { cwd } else { std::env::current_dir().unwrap_or_default() };
                // The 100 ms tick redraws.
                if let Err(error) = claude_rc::start(&cwd, || {}) {
                    self.error = error;
                }
            }
            KeyCode::Char('o') if !rc.url.is_empty() => self.join_rc(&rc.url, s),
            KeyCode::Char('c') if !rc.url.is_empty() => {
                s.set_toast(if clipboard_set(&rc.url) { "Copied the Claude Remote Control link" } else { "Clipboard copy failed" });
            }
            KeyCode::Char('p') => self.edit = Some((Field::RcLink, String::new())),
            _ => {}
        }
    }

    fn join_rc(&mut self, link: &str, s: &mut AppState) {
        match claude_rc::join_link(link) {
            Ok(link) if open_url(link) => {
                self.error.clear();
                s.set_toast("Opened the session in your browser");
            }
            Ok(_) => self.error = "Could not open a browser.".into(),
            Err(problem) => self.error = problem.into(),
        }
    }

    fn edit_key(&mut self, key: KeyEvent, s: &mut AppState, out: &mut Vec<Effect>) {
        let Some((field, text)) = &mut self.edit else { return };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.edit = None,
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Char('v' | 'V') if ctrl => {
                text.push_str(clipboard_get().unwrap_or_default().trim());
            }
            KeyCode::Char('u') if ctrl => text.clear(),
            KeyCode::Char(c) if !ctrl => text.push(c),
            KeyCode::Enter => {
                let (field, text) = (*field, text.trim().to_owned());
                self.edit = None;
                self.apply(field, text, s, out);
            }
            _ => {}
        }
    }

    fn apply(&mut self, field: Field, text: String, s: &mut AppState, out: &mut Vec<Effect>) {
        match field {
            Field::Pair => return self.pair(&text),
            Field::RcLink => return self.join_rc(&text, s),
            _ => {}
        }
        let Some(peer) = self.peers.get_mut(self.selected) else { return };
        self.error.clear();
        match field {
            Field::Name => peer.name = text,
            Field::Url if !full_url(&text) => {
                self.error = "A bridge URL starts with http:// or https://".into();
                return;
            }
            Field::Url => peer.url = text,
            Field::Token => peer.token = text,
            Field::Workspace => {
                peer.default_workspace.clone_from(&text);
                if Self::is_driving(peer, s) {
                    out.push(Effect::Cmd(Cmd::PeerWorkspace(text)));
                }
            }
            Field::Pair | Field::RcLink => {}
        }
        self.save();
    }

    /// The states screenshots show: `share`, `pair`, `peers`, `join`, `rc`.
    pub fn demo(&mut self, which: &str, s: &mut AppState) {
        let peer = |name: &str, url: &str, token: &str| Peer {
            name: name.into(),
            url: url.into(),
            token: token.into(),
            ..Peer::default()
        };
        self.peers.push(peer("Work PC", "https://192.168.1.20:8787", "demo-token"));
        self.peers.push(peer("Phone", "https://100.64.0.12:8787", "demo-token"));
        self.devices = 2;
        self.open = true;
        self.page = match which {
            "peers" | "join" => Page::Peers,
            "rc" => Page::RemoteControl,
            _ => Page::Share,
        };
        match which {
            "pair" => s.remote_pair_code = Some("482913".into()),
            "peers" => self.selected = 1,
            "join" => self.demo_code = Some("482913".into()),
            _ => {}
        }
    }
}
