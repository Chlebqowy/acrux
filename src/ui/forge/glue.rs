//! Connects the Issues and Pull requests modes to Acrux: requests to this computer or the linked one,
//! the agent's work in conversations that stay out of the tab strip, and the tabs those lead to.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Key, Modifiers, Ui};

use super::kit::Kit;
use super::state::{Act, Tag};
use super::{Forge, View, view};
use crate::orbit::backend::{BackendKind, ResumeMode};
use crate::orbit::core::{self, Cmd, TabHandle, TabSpec};
use crate::orbit::remote::link::{PeerLink, Reply};
use crate::orbit::state::{AppState, ConnectionState, StreamItem};
use crate::ui::prefs::Prefs;
use crate::ui::{Acrux, TabKind};

/// The fixed "now" of the demo's dates: 2026-12-27, noon.
const DEMO_NOW: i64 = 1_798_372_800;
const MAX_RECENT: usize = 6;

/// The agent's conversation about an issue or request.
struct Agent {
    handle: TabHandle,
    title: String,
    /// How many messages the person's side had before the last question.
    asked: usize,
}

#[derive(Default)]
pub struct GitForge {
    pub forge: Forge,
    requests: Vec<(Tag, Reply)>,
    agents: HashMap<String, Agent>,
}

/// The mode in which an agent asks before it changes anything.
fn careful_mode(backend: BackendKind) -> &'static str {
    match backend {
        BackendKind::Claude => "manual",
        BackendKind::Agy | BackendKind::Kimi => "plan",
        BackendKind::Codex => "suggest",
        BackendKind::Local => "code",
    }
}

fn questions(state: &AppState) -> usize {
    state.items.iter().filter(|i| matches!(i, StreamItem::User { .. })).count()
}

/// The last thing the agent said since the person's last message.
fn answer(state: &AppState) -> &str {
    let since = state.items.iter().rev().take_while(|i| !matches!(i, StreamItem::User { .. }));
    let said = since.filter_map(|i| if let StreamItem::Assistant { markdown, .. } = i { Some(markdown.as_str()) } else { None });
    said.into_iter().find(|text| !text.trim().is_empty()).unwrap_or_default()
}

/// Where the choice of a repository for a folder is kept.
fn place_key(link: Option<&PeerLink>, cwd: &str) -> String {
    link.map_or_else(|| cwd.to_owned(), |link| format!("{} {cwd}", link.url()))
}

impl GitForge {
    pub fn with(forge: Forge) -> Self {
        Self { forge, ..Default::default() }
    }

    fn fail(&mut self, key: &str, error: &str) {
        let run = self.forge.runs.entry(key.to_owned()).or_default();
        run.working = false;
        run.waiting = false;
        run.error = error.to_owned();
    }

    /// Takes in what arrived and asks for what the tab still needs. Returns what only the app can do.
    pub fn tick(&mut self, link: Option<&PeerLink>, cwd: &str, prefs: &Prefs, ctx: &egui::Context) -> Vec<Act> {
        if self.forge.demo {
            self.forge.take_acts();
            return Vec::new();
        }
        for (tag, reply) in std::mem::take(&mut self.requests) {
            match reply.take() {
                Some(answer) => self.forge.reply(tag, answer),
                None => self.requests.push((tag, reply)),
            }
        }
        self.update_runs();
        self.forge.supported = true;
        self.forge.recent.clone_from(&prefs.recent_repos);
        let chosen = prefs.git_repos.get(&place_key(link, cwd)).map_or("", String::as_str);
        self.forge.place(cwd, chosen);
        let mut rest = Vec::new();
        for act in self.forge.take_acts() {
            match act {
                Act::Send(tag, message) => self.requests.push((tag, match link {
                    Some(link) => link.request(message),
                    None => local(message, ctx),
                })),
                Act::Url(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
                Act::StopAgent(key) => {
                    if let Some(agent) = self.agents.get(&key) {
                        agent.handle.send(Cmd::Halt);
                    }
                }
                other => rest.push(other),
            }
        }
        rest
    }

    /// Copies how the agent's conversations stand into what the view shows.
    fn update_runs(&mut self) {
        let forge = &mut self.forge;
        self.agents.retain(|key, agent| {
            if !agent.handle.is_alive() {
                forge.runs.remove(key);
                return false;
            }
            let state = agent.handle.state();
            let run = forge.runs.entry(key.clone()).or_default();
            let known = questions(&state);
            // Cleared or compacted since.
            agent.asked = agent.asked.min(known);
            let broken = state.connection == ConnectionState::Error;
            let taken = known > agent.asked || (known == 0 && !run.working);
            run.agent = state.backend.label().to_owned();
            run.working = !broken && (!taken || state.turn_active || !state.queued_prompts.is_empty());
            run.waiting = state.pending_permission.is_some();
            if taken {
                run.text = answer(&state).to_owned();
            }
            run.error = match &state.error_banner {
                Some(error) if !run.working => error.clone(),
                _ if !run.working && run.text.is_empty() && known > 0 => "The agent ended without an answer. Its chat may say why.".into(),
                _ => String::new(),
            };
            true
        });
    }

    /// The plain keys of the tab: its modes, and those of the mode on screen.
    pub fn keys(&mut self, ui: &Ui) {
        for (i, key) in [Key::Num1, Key::Num2, Key::Num3].into_iter().enumerate() {
            if ui.input_mut(|input| input.consume_key(Modifiers::NONE, key)) {
                self.forge.view = View::ALL[i];
            }
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::V)) {
            self.forge.view = self.forge.view.next();
        }
        if self.forge.view == View::Chart {
            return;
        }
        let pressed: Vec<Key> = ui.input(|i| {
            let plain = |e: &egui::Event| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } if modifiers.is_none() => Some(*key),
                _ => None,
            };
            i.events.iter().filter_map(plain).collect()
        });
        for key in pressed {
            if view::key(&mut self.forge, key) {
                ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            }
        }
    }
}

/// Asks this computer, on a thread of its own.
fn local(message: serde_json::Value, ctx: &egui::Context) -> Reply {
    let (tx, rx) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(Ok(crate::orbit::forge::answer(&message, std::path::Path::new(""))));
        ctx.request_repaint();
    });
    Reply::from_receiver(rx)
}

impl Kit<'_> {
    pub fn time(demo: bool) -> i64 {
        if demo { DEMO_NOW } else { std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64) }
    }
}

impl Acrux {
    fn forge_of(&mut self, tab: u64) -> Option<&mut GitForge> {
        self.tabs.iter_mut().find(|t| t.id == tab)?.git_mut().map(|g| &mut g.forge)
    }

    /// Does what the Issues and Pull requests modes of Git tab `tab` ask of the app.
    pub fn forge_act(&mut self, tab: u64, act: Act) {
        match act {
            Act::Toast(text) => self.set_toast(text),
            Act::Chosen(repo) => {
                let Some(git) = self.tabs.iter().find(|t| t.id == tab).and_then(|t| t.git()) else { return };
                let key = place_key(git.remote.as_ref(), &git.cwd.to_string_lossy());
                if repo.is_empty() {
                    self.prefs.git_repos.remove(&key);
                } else {
                    self.prefs.recent_repos.retain(|r| *r != repo);
                    self.prefs.recent_repos.insert(0, repo.clone());
                    self.prefs.recent_repos.truncate(MAX_RECENT);
                    self.prefs.git_repos.insert(key, repo);
                }
                self.prefs.save();
            }
            Act::Ask { key, title, prompt, cwd } => self.forge_ask(tab, &key, title, prompt, cwd),
            Act::OpenChat { key, title, draft, cwd } => self.forge_chat(tab, &key, title, draft, cwd),
            Act::Send(..) | Act::Url(_) | Act::StopAgent(_) => {}
        }
    }

    fn forge_ask(&mut self, tab: u64, key: &str, title: String, prompt: String, cwd: String) {
        let Some(git) = self.forge_of(tab) else { return };
        if let Some(agent) = git.agents.get_mut(key).filter(|a| a.handle.is_alive()) {
            let state = agent.handle.state();
            if state.turn_active {
                return git.fail(key, "The agent is still busy in the chat about this");
            }
            agent.asked = questions(&state);
            agent.handle.send(Cmd::PinMode(Some(careful_mode(state.backend).into())));
            agent.handle.send(Cmd::Submit(prompt));
            return;
        }
        match self.forge_agent(tab, cwd, Some(prompt)) {
            Ok(handle) => {
                if let Some(git) = self.forge_of(tab) {
                    git.agents.insert(key.to_owned(), Agent { handle, title, asked: 0 });
                }
            }
            Err(error) => {
                if let Some(git) = self.forge_of(tab) {
                    git.fail(key, error);
                }
            }
        }
    }

    /// A conversation with the current agent on the computer of Git tab `tab`: with `prompt` one that
    /// only looks, else an empty one in the usual mode.
    fn forge_agent(&self, tab: u64, cwd: String, prompt: Option<String>) -> Result<TabHandle, &'static str> {
        let backend = self.terminal_agent();
        let link = self.tabs.iter().find(|t| t.id == tab).and_then(|t| t.git()).and_then(|g| g.remote.clone());
        if prompt.is_some() && link.is_none() && crate::orbit::direct_chat::wants(backend, &ResumeMode::Fresh) {
            return Err("This needs an agent that can read the code, not an API key. Choose one in a chat first.");
        }
        let pinned_mode = prompt.is_some().then(|| careful_mode(backend).to_owned());
        let peer = link.map(|link| {
            let (token, fingerprint) = link.credentials();
            let credentials = core::PeerCredentials { token: token.to_owned(), workspace: cwd.clone(), fingerprint: fingerprint.map(str::to_owned) };
            core::StartupPeer { prompt: prompt.clone(), url: link.url().to_owned(), credentials: Some(credentials) }
        });
        let queued = if peer.is_none() { prompt.into_iter().collect() } else { Vec::new() };
        let spec = TabSpec { backend, cwd, resume: ResumeMode::Fresh, demo: None };
        let startup = core::TabStartup { queued, peer, pinned_mode, ..Default::default() };
        Ok(core::spawn_tab_with_settings(self.rt.handle(), spec, self.config.clone(), self.globals.clone(), None, startup))
    }

    /// Shows the conversation about an item, giving it a tab of its own the first time.
    fn forge_chat(&mut self, tab: u64, key: &str, title: String, draft: String, cwd: String) {
        let known = self.forge_of(tab).and_then(|g| g.agents.get(key)).filter(|a| a.handle.is_alive()).map(|a| (a.handle.share(), a.title.clone()));
        let (handle, title) = match known {
            Some((handle, title)) => {
                if !draft.is_empty() {
                    // From here on the agent works the way the person set it up.
                    handle.send(Cmd::PinMode(None));
                }
                (handle, title)
            }
            None if draft.is_empty() => return self.set_toast("There is no chat about this yet"),
            None => match self.forge_agent(tab, cwd, None) {
                Ok(handle) => (handle, title),
                Err(error) => return self.set_toast(error),
            },
        };
        let same = |t: &crate::ui::Tab| t.agent().is_some_and(|h| Arc::ptr_eq(&h.alive, &handle.alive));
        let index = self.tabs.iter().position(same).unwrap_or_else(|| {
            let id = self.take_id();
            let mut chat = Self::blank_tab(id, TabKind::Agent(handle));
            chat.title = Some(title);
            self.tabs.push(chat);
            self.tabs.len() - 1
        });
        if !draft.is_empty() {
            let chat = &mut self.tabs[index];
            chat.draft = if chat.draft.trim().is_empty() { draft } else { format!("{}\n\n{draft}", chat.draft.trim_end()) };
        }
        self.select(index);
        self.focus_composer = true;
        self.save_tabs();
    }

    /// Shows a mode of the Git tab for the current folder, and one item of it if `number` names one.
    pub(crate) fn open_forge(&mut self, to: View, number: &str) {
        let here = |t: &crate::ui::Tab| t.git().map(|g| (g.remote.as_ref().map(|l| l.url().to_owned()), g.cwd.clone()));
        if self.focused().and_then(|t| t.git()).is_none() {
            let (link, cwd) = match self.place() {
                None => return,
                Some(Some((link, cwd))) => (Some(link.url().to_owned()), cwd),
                Some(None) => (None, self.focused_cwd()),
            };
            match self.tabs.iter().position(|t| here(t) == Some((link.clone(), cwd.clone().into()))) {
                Some(index) => self.select(index),
                None => self.open_git(None),
            }
        }
        let Some(git) = self.focused_mut().and_then(|t| t.git_mut()) else { return };
        let forge = &mut git.forge.forge;
        forge.view = to;
        let number = number.trim().trim_start_matches(['#', '!']);
        if let (Some(kind), Ok(number)) = (to.kind(), number.parse()) {
            forge.want(kind, number);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> StreamItem {
        StreamItem::Assistant { thought: Default::default(), thought_expanded: false, thought_seconds: None, markdown: Arc::new(text.into()), streaming: false, elapsed_secs: None }
    }

    #[test]
    fn a_run_works_until_its_own_question_is_answered() {
        let mut state = AppState::new("/w".into(), Default::default());
        state.connection = ConnectionState::Connected;
        let user = || StreamItem::User { text: "q".into(), timestamp: String::new(), delivered: true };
        state.items.extend([user(), said("old")]);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let snapshot = Arc::new(std::sync::Mutex::new(Arc::new(state.clone())));
        let handle = TabHandle { tx, snapshot: snapshot.clone(), alive: Arc::new(true.into()) };
        let mut git = GitForge::default();
        git.agents.insert("k".into(), Agent { handle, title: String::new(), asked: 1 });
        git.update_runs();
        assert!(git.forge.runs["k"].working && git.forge.runs["k"].text.is_empty(), "the older answer isn't taken for the new one");
        state.items.extend([user(), said("looking"), said("new"), said("")]);
        state.turn_active = true;
        *snapshot.lock().unwrap() = Arc::new(state.clone());
        git.update_runs();
        assert!(git.forge.runs["k"].working);
        state.turn_active = false;
        *snapshot.lock().unwrap() = Arc::new(state);
        git.update_runs();
        assert_eq!((git.forge.runs["k"].working, git.forge.runs["k"].text.as_str()), (false, "new"));
        git.agents["k"].handle.alive.store(false, std::sync::atomic::Ordering::SeqCst);
        git.update_runs();
        assert!(git.forge.runs.is_empty());
    }

    /// Reads a public pull request and has the real agent review it; posts nothing. Set
    /// `ACRUX_FORGE_DIR` to a checkout and `ACRUX_FORGE_PR` to a number, with a private
    /// `XDG_CONFIG_HOME` and `XDG_STATE_HOME`.
    #[test]
    #[ignore = "uses the network and a signed-in Claude Code"]
    fn a_real_agent_reviews_and_then_gets_its_usual_mode_back() {
        let (dir, number) = (std::env::var("ACRUX_FORGE_DIR").unwrap(), std::env::var("ACRUX_FORGE_PR").unwrap());
        let ctx = egui::Context::default();
        let mut app = Acrux::new(&ctx, None);
        app.last_agent = Some(BackendKind::Claude);
        let tab = app.take_id();
        app.tabs.push(Acrux::blank_tab(tab, TabKind::Git(Box::new(crate::ui::git::GitState::new(dir.clone().into())))));
        app.active = app.tabs.len() - 1;
        app.open_forge(View::Pulls, &number);
        let tabs = app.tabs.len();
        let wait = |app: &mut Acrux, what: &str, done: &dyn Fn(&mut Forge) -> bool| {
            for _ in 0..1800 {
                let prefs = app.prefs.clone();
                let git = app.forge_of(tab).unwrap();
                for act in git.tick(None, &dir, &prefs, &ctx) {
                    app.forge_act(tab, act);
                }
                let forge = &mut app.forge_of(tab).unwrap().forge;
                forge.read_run();
                forge.load_diffs();
                if done(forge) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("{what} took too long");
        };
        let pull = crate::ui::forge::api::Kind::Pull;
        wait(&mut app, "the request", &|f| {
            assert!(f.repo_error.is_empty(), "{}", f.repo_error);
            f.opened(pull).is_some_and(|o| o.full && o.files.is_some() && o.views.values().any(|v| v.new.is_some() && v.old.is_some()))
        });
        app.forge_of(tab).unwrap().forge.review();
        wait(&mut app, "the review", &|f| f.runs.values().all(|r| {
            assert!(!r.waiting, "it asks for something: {}", r.text);
            !r.working
        }));
        let git = app.forge_of(tab).unwrap();
        let open = git.forge.opened(pull).unwrap();
        let (key, run) = (open.key.clone(), git.forge.runs[&open.key].clone());
        println!("{run:#?}\n{:#?}", open.review);
        assert!(run.error.is_empty() && open.review.as_ref().is_some_and(|r| r.listed && !r.text.is_empty()));
        assert_eq!(git.agents[&key].handle.state().current_mode, "manual");
        assert_eq!(app.tabs.len(), tabs, "it works out of sight");

        app.forge_of(tab).unwrap().forge.open_chat(pull, true, None);
        wait(&mut app, "the chat", &|_| true);
        assert_eq!(app.tabs.len(), tabs + 1);
        let chat = app.focused().unwrap();
        println!("{:?}\n{}", chat.title, chat.draft);
        assert!(!chat.draft.is_empty());
        std::thread::sleep(std::time::Duration::from_secs(4));
        assert_eq!(chat.state().unwrap().current_mode, crate::orbit::modes::default_mode_for(BackendKind::Claude));
        app.shutdown();
    }
}
