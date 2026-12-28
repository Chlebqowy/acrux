//! What the agents' CLIs announce, as a card on the matching agent's home screen, like the line
//! the CLI shows at start: the Claude Code letter (`letter.rs` shows it), the Codex Recap
//! (`recap.rs` plays it), a newer version of the CLI itself (opens Settings → Accounts, where each
//! agent has Update) and a new Gemini model. Closing a card or using it keeps it away (an update's
//! id has its version, so it returns for the next one); `/letter` and `/recap` work regardless.
//! Copied from Naron's `news.rs`. What is new in Acrux itself comes after those (`own.rs`).

mod own;

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::Datelike;
use egui::{Rect, Sense, Ui, vec2};

use super::callout::{self, Callout};
use super::fx::{Effects, Fx};
use super::icons::Icon;
use super::letter::{LetterAct, LetterText, LetterView, Motion};
use super::recap::{self, RecapView, Stats};
use super::style::Tokens;
use super::menus::SettingsTab;
use super::{Acrux, Overlay, terminal, widgets};
use crate::orbit::acp::ModelOption;
use crate::orbit::backend::BackendKind;
use crate::orbit::news::{self, Action, Homes, News, Own};
use crate::orbit::state::{AppState, PickerKind, PickerOption};

/// How long a look at the CLIs' files is good for.
const FRESH: Duration = Duration::from_secs(20 * 60);

#[derive(Default)]
struct Found {
    news: Vec<News>,
    /// agy's pending TUI NUX cards (`Some` once agy's list was fetched; `None` before or on failure).
    nux: Option<Vec<News>>,
    running: bool,
    at: Option<Instant>,
}

/// The announcements and the open letter.
#[derive(Default)]
pub struct NewsState {
    found: Arc<Mutex<Found>>,
    pub letter: Option<LetterView>,
    pub recap: Option<Recap>,
}

/// The playing recap.
pub struct Recap {
    view: RecapView,
    /// Its totals, once they are counted.
    stats: Receiver<Result<Stats, String>>,
    /// The window was fullscreen before.
    fullscreen: bool,
}

fn lock(found: &Mutex<Found>) -> std::sync::MutexGuard<'_, Found> {
    found.lock().unwrap_or_else(PoisonError::into_inner)
}

impl NewsState {
    /// Canned announcements for a demo.
    fn demo() -> Vec<News> {
        let letter = Action::Letter {
            front: "Dear Sam,\n\nThis is where the letter goes.\nIt has a few lines of its own, written\none after the other.\n\nAnd another thought after that.\n\nThe Claude Code team".into(),
            back: "Something is attached until\nthe third of January: [example.com/more](https://example.com/more)\n\n---\n\nP.S. There are stickers.\n\nTerms: [example.com/terms](https://example.com/terms)".into(),
            claim: "Claim your stickers".into(),
        };
        let news = |id: &str, agent, title: &str, body: &str, button: &str, action| News {
            id: id.into(),
            agent,
            title: title.into(),
            body: body.into(),
            button: button.into(),
            seen: false,
            action,
        };
        vec![
            news("letter:demo", BackendKind::Claude, "You've got mail", "A letter from the Claude Code team", "Open letter", letter),
            news("recap:2026", BackendKind::Codex, "Your 2026 Codex Recap", "Your year in Codex", "Watch now", Action::Recap),
            news("update:claude:2.1.360", BackendKind::Claude, "Claude Code 2.1.360 is out", "You have 2.1.354. You can update it in Settings → Accounts.", "Open Accounts", Action::Update),
        ]
    }

    /// Looks again in the background when the last look is old: it runs `--version` twice.
    fn refresh(&self, ctx: &egui::Context) {
        let mut found = lock(&self.found);
        if found.running || found.at.is_some_and(|at| at.elapsed() < FRESH) {
            return;
        }
        found.running = true;
        let (shared, ctx) = (self.found.clone(), ctx.clone());
        let look = move || {
            let version = |bin| super::menus::cli_version(bin).unwrap_or_default();
            let now = chrono::Local::now();
            let mut news = Homes::find().map_or_else(Vec::new, |homes| {
                [news::letter(&homes, &version("claude"), now), news::recap(&homes, &version("codex"), now)].into_iter().flatten().collect()
            });
            for (agent, latest) in news::latest_versions() {
                news.extend(news::update(agent, &version(agent.short_label()), &latest));
            }
            let nux = news::agy_nuxes(&version("agy"));
            *lock(&shared) = Found { news, nux, running: false, at: Some(Instant::now()) };
            ctx.request_repaint();
        };
        if std::thread::Builder::new().name("acrux-news".into()).spawn(look).is_err() {
            found.running = false;
            found.at = Some(Instant::now());
        }
    }

    fn all(&self, demo: bool) -> Vec<News> {
        if demo { Self::demo() } else { lock(&self.found).news.clone() }
    }

    fn nux(&self) -> Option<Vec<News>> {
        lock(&self.found).nux.clone()
    }

    /// The CLIs' files were looked at, so nothing of theirs is about to turn up.
    fn looked(&self) -> bool {
        lock(&self.found).at.is_some()
    }
}

#[derive(Clone)]
struct Card(News);

#[derive(Clone, Copy, Default)]
struct Clicked(bool);

fn card_id(backend: BackendKind) -> egui::Id {
    egui::Id::unique(("acrux-news-card", backend.short_label()))
}

/// Puts the cards where the home screens find them, and does what was clicked on them. Runs
/// before the conversation is drawn.
pub fn update(acrux: &mut Acrux) {
    let ctx = acrux.ctx.clone();
    let Some(state) = acrux.active_state() else { return };
    if !state.items.is_empty() {
        return;
    }
    let demo = acrux.demo.is_some();
    if !demo {
        acrux.news.refresh(&ctx);
    }
    let id = card_id(state.backend);
    let clicked = ctx.data_mut(|d| d.remove_temp::<Clicked>(id));
    if let Some(Clicked(open)) = clicked
        && let Some(Card(news)) = ctx.data(|d| d.get_temp(id))
    {
        if !acrux.prefs.dismissed_news.contains(&news.id) {
            acrux.prefs.dismissed_news.push(news.id.clone());
            acrux.prefs.save();
        }
        if open {
            run(acrux, &news.action);
        }
    }
    let card = card(acrux, &state, demo);
    ctx.data_mut(|d| {
        d.remove::<Card>(id);
        if let Some(news) = card {
            d.insert_temp(id, Card(news));
        }
    });
}

/// The announcement for the focused tab: its agent's, else Acrux's own.
fn card(acrux: &Acrux, state: &AppState, demo: bool) -> Option<News> {
    let agents = agent_card(acrux, state, demo);
    if agents.is_some() || !(demo || state.remote_peer || acrux.news.looked()) {
        return agents;
    }
    own::cards(env!("CARGO_PKG_VERSION"), state.backend, &acrux.prefs).find(|n| !acrux.prefs.dismissed_news.contains(&n.id))
}

/// The announcement of the focused tab's agent. A linked computer's CLIs aren't read.
fn agent_card(acrux: &Acrux, state: &AppState, demo: bool) -> Option<News> {
    let host = if state.remote_peer { Vec::new() } else { acrux.news.all(demo) };
    if !demo && !state.remote_peer && state.backend == BackendKind::Agy {
        // Once agy's own NUX list was fetched it replaces the model-list guess (and its empty
        // list also means no Helium card: agy isn't announcing it).
        if let Some(nux) = acrux.news.nux() {
            return nux.into_iter().find(|n| !acrux.prefs.dismissed_news.contains(&n.id));
        }
    }
    let model = (state.backend == BackendKind::Agy)
        .then(|| news::helium(state.models.iter().map(|m| m.id.as_str()), state.active_model_id()))
        .flatten();
    host.into_iter()
        .chain(model)
        .find(|n| n.agent == state.backend && !n.seen && !acrux.prefs.dismissed_news.contains(&n.id))
}

fn run(acrux: &mut Acrux, action: &Action) {
    match action {
        Action::Letter { front, back, claim } => {
            acrux.news.letter = Some(LetterView::new(LetterText { front: front.clone(), back: back.clone(), claim: claim.clone() }));
        }
        Action::Recap => open_recap(acrux),
        Action::Update => {
            acrux.menus.tab = SettingsTab::Accounts;
            acrux.overlay = Overlay::Settings;
        }
        Action::Nux(url) => {
            if let Some(url) = url {
                acrux.ctx.open_url(egui::OpenUrl::new_tab(url));
            }
        }
        Action::Own(Own::Pet) => super::pet::open(acrux),
        Action::Own(Own::Voice) => {
            if !acrux.voice.settings {
                acrux.voice(super::voice::Do::Settings);
            }
        }
        Action::Own(Own::Tasks) => {}
        Action::Own(Own::Forge) => acrux.open_forge(super::forge::View::Pulls, ""),
        Action::Model(model) => {
            let Some(state) = acrux.active_state() else { return };
            let effort = state.current_effort().to_ascii_lowercase();
            let id = crate::orbit::backend::resolve_live_model_id(&state.models, model, &effort);
            let label = state.models.iter().find(|m: &&ModelOption| m.id == id).map_or_else(|| id.clone(), |m| m.name.clone());
            let choice = PickerOption { id, label, description: String::new(), active: false, restricted: false };
            super::sidebar::select(acrux, PickerKind::Model, choice);
        }
    }
}

/// `/letter`.
pub fn open_letter(acrux: &mut Acrux) {
    let demo = acrux.demo.is_some();
    let letter = acrux.news.all(demo).into_iter().find(|n| matches!(n.action, Action::Letter { .. }));
    match letter {
        Some(news) => run(acrux, &news.action),
        None => {
            let ctx = acrux.ctx.clone();
            acrux.news.refresh(&ctx);
            acrux.set_toast("No letter right now. It needs Claude Code 2.1.352 or newer");
        }
    }
}

/// `/recap`: the year in Codex, counted from this computer's sessions and played over the whole
/// screen.
pub fn open_recap(acrux: &mut Acrux) {
    let ctx = acrux.ctx.clone();
    let (send, stats) = channel();
    let demo = acrux.demo.is_some();
    let view = if demo { RecapView::demo(std::env::var("ACRUX_DEMO_RECAP").ok().and_then(|t| t.parse().ok())) } else { RecapView::default() };
    if !demo {
        let done = ctx.clone();
        let count = move || {
            // In January, the year that just ended.
            let now = chrono::Local::now();
            let year = now.year() - i32::from(now.month() == 1);
            let found = Homes::find().and_then(|homes| crate::orbit::recap::stats(&homes.codex, year, now.to_utc()));
            let why = "Your recap needs 5 prompts in 3 conversations on 2 days with Codex on this computer.";
            let _ = send.send(found.ok_or_else(|| why.to_owned()));
            done.request_repaint();
        };
        // A thread that can't start drops `send`, which the view reports.
        let _ = std::thread::Builder::new().name("acrux-recap".into()).spawn(count);
    }
    let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
    if !fullscreen {
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
    }
    acrux.news.recap = Some(Recap { view, stats, fullscreen });
    ctx.request_repaint();
}

/// The playing recap, over everything.
pub fn show_recap(ctx: &egui::Context, acrux: &mut Acrux) {
    let Some(mut recap) = acrux.news.recap.take() else { return };
    acrux.focus_composer = false;
    if recap.view.is_waiting() {
        match recap.stats.try_recv() {
            Ok(stats) => recap.view.set(stats),
            Err(TryRecvError::Disconnected) => recap.view.set(Err("The Codex sessions could not be read.".into())),
            Err(TryRecvError::Empty) => {}
        }
    }
    let motion = match Fx::mode(ctx) {
        Effects::Full => recap::Motion::Full,
        Effects::Fast => recap::Motion::Calm,
        Effects::None => recap::Motion::Still,
    };
    let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let screen = ctx.content_rect();
    if !escape && recap.view.show(ctx, screen, screen, motion) {
        acrux.news.recap = Some(recap);
    } else if !recap.fullscreen {
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
    }
}

/// The card of the home screen of `state`'s agent.
pub fn show_card(ui: &mut Ui, state: &AppState, t: &Tokens, clock: Fx) {
    let id = card_id(state.backend);
    let Some(Card(news)) = ui.data(|d| d.get_temp(id)) else { return };
    let icon = match news.action {
        Action::Letter { .. } => Icon::Mail,
        Action::Update => Icon::Refresh,
        Action::Own(Own::Pet) => Icon::Star,
        Action::Own(Own::Voice) => Icon::Mic,
        Action::Own(Own::Tasks) => Icon::Wrench,
        Action::Own(Own::Forge) => Icon::Branch,
        _ => Icon::agent(news.agent),
    };
    let card = Callout {
        icon,
        tone: t.accent,
        title: &news.title,
        body: &news.body,
        code: None,
        buttons: &[(icon, &news.button), (Icon::Close, "Not now")],
    };
    if let Some(at) = callout::show(ui, &card, t, clock) {
        ui.data_mut(|d| d.insert_temp(id, Clicked(at == 0)));
        ui.ctx().request_repaint();
    }
}

/// The open letter, over the whole window.
pub fn show_letter(ctx: &egui::Context, acrux: &mut Acrux) {
    let Some(mut view) = acrux.news.letter.take() else { return };
    acrux.focus_composer = false;
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        return;
    }
    let t = acrux.tokens.clone();
    let motion = match Fx::mode(ctx) {
        Effects::Full => Motion::Full,
        Effects::Fast => Motion::Calm,
        Effects::None => Motion::Still,
    };
    let screen = ctx.content_rect();
    let act = view.show(ctx, screen, screen, motion, &mut |ui, row| {
        let mut clicked = None;
        for (i, (label, main)) in row.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(widgets::button_width(ui, None, label), 34.0), Sense::hover());
            if button(ui, rect, *main, label, &t) {
                clicked = Some(i);
            }
        }
        clicked
    });
    match act {
        Some(LetterAct::Close) => return,
        Some(LetterAct::Link(url)) => ctx.open_url(egui::OpenUrl::new_tab(url)),
        Some(LetterAct::Claim) => {
            claim(acrux);
            return;
        }
        None => {}
    }
    acrux.news.letter = Some(view);
}

fn button(ui: &Ui, rect: Rect, main: bool, label: &str, t: &Tokens) -> bool {
    let kind = if main { widgets::Btn::Primary } else { widgets::Btn::Secondary };
    widgets::button(ui, rect, kind, t.surface.ctrl_radius, None, label, true, t).clicked()
}

/// Claiming stays in Claude Code: its own letter, in a terminal tab.
fn claim(acrux: &mut Acrux) {
    let Some((program, mut args)) = terminal::agent_program(BackendKind::Claude) else {
        acrux.set_toast("Claude Code is not installed");
        return;
    };
    args.push("/letter".into());
    let launch = apphost::Launch { program, args, cwd: None };
    acrux.open_terminal_running(launch, "Letter");
    acrux.set_toast("In Claude Code: Enter turns the letter over, then s claims");
}
