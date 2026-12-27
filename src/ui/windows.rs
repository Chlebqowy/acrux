//! Several windows (`crate::windows`): opening them, moving tabs between them, keeping one
//! conversation in one window, and taking in settings another window changed.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use super::prefs::SavedTab;
use super::tabs::TabCmd;
use super::{Acrux, Overlay, Tab};
use crate::orbit::acp::SessionSummary;
use crate::orbit::backend::BackendKind;
use crate::orbit::config::AppConfig;
use crate::orbit::core::{Cmd, RestoredWork};
use crate::windows::{self, Message, Other};

/// Looking for messages and changed settings while another window is open.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// Looking for other windows.
const COUNT_EVERY: Duration = Duration::from_secs(2);
/// How long a moved conversation's agent gets to finish writing before the other window starts one.
const HAND_OVER: Duration = Duration::from_secs(3);
const NAME_CHARS: usize = 32;

/// What the watcher found, for the next frame.
#[derive(Default)]
struct Found {
    others: Mutex<Vec<Other>>,
    settings: AtomicBool,
    mail: AtomicBool,
}

#[derive(Default)]
pub struct Windows {
    found: Arc<Found>,
    others: Vec<Other>,
    watching: bool,
    title: String,
    /// What is open, as last saved.
    saved: u64,
    moving: Vec<std::thread::JoinHandle<()>>,
    /// Closing with nothing left to come back to.
    empty: bool,
}

impl Windows {
    /// The other open windows, at most a moment ago.
    pub fn others(&self) -> &[Other] {
        &self.others
    }

    /// Before the process ends: tabs on their way out must arrive.
    pub(super) fn finish(&mut self) {
        for moving in self.moving.drain(..) {
            let _ = moving.join();
        }
        if self.empty {
            windows::forget();
        }
    }
}

/// A window's name without the app's, cut to menu length.
pub fn short(title: &str) -> String {
    let name = title.strip_suffix(crate::APP_TITLE).map_or(title, |name| name.trim_end_matches([' ', '—']));
    if name.is_empty() {
        crate::APP_TITLE.to_owned()
    } else if name.chars().count() > NAME_CHARS {
        format!("{}…", name.chars().take(NAME_CHARS).collect::<String>().trim_end())
    } else {
        name.to_owned()
    }
}

/// Starts last time's other windows, or drops them if tabs aren't restored.
pub(super) fn reopen(restore: bool) {
    let ids = windows::take_reopen();
    if !restore {
        windows::discard(&ids);
        return;
    }
    for id in ids {
        if let Err(error) = windows::spawn(id) {
            eprintln!("Couldn't reopen window {id}: {error}");
        }
    }
}

/// Each frame: the title, and what other windows did.
pub(super) fn poll(acrux: &mut Acrux, ctx: &egui::Context) {
    let title = acrux.focused().map_or_else(|| crate::APP_TITLE.to_owned(), |tab| format!("{} — {}", tab.label(), crate::APP_TITLE));
    if title != acrux.windows.title {
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
        windows::set_title(&title);
        acrux.windows.title = title;
    }
    if acrux.demo.is_some() || !windows::claimed() {
        return;
    }
    if !acrux.windows.watching {
        acrux.windows.watching = true;
        let (found, ctx) = (acrux.windows.found.clone(), ctx.clone());
        let started = std::thread::Builder::new().name("acrux-windows".into()).spawn(move || watch(&found, &ctx));
        if let Err(error) = started {
            eprintln!("Couldn't watch the other windows: {error}");
        }
    }
    // Other windows go by the saved file, so it follows what is open here.
    let open = fingerprint(acrux);
    if open != acrux.windows.saved {
        acrux.windows.saved = open;
        acrux.save_tabs();
    }
    acrux.windows.moving.retain(|moving| !moving.is_finished());
    if let Ok(others) = acrux.windows.found.others.try_lock()
        && *others != acrux.windows.others
    {
        acrux.windows.others.clone_from(&others);
    }
    if acrux.windows.found.mail.swap(false, Ordering::SeqCst) {
        for message in windows::take_mail() {
            receive(acrux, ctx, message);
        }
    }
    // An open Settings sheet holds a draft of the old ones; it is looked at again when closed.
    if acrux.overlay != Overlay::Settings && acrux.windows.found.settings.swap(false, Ordering::SeqCst) {
        take_settings(acrux, ctx);
    }
}

fn fingerprint(acrux: &Acrux) -> u64 {
    let mut hash = DefaultHasher::new();
    acrux.windows.title.hash(&mut hash);
    for tab in acrux.session_tabs() {
        tab.id.hash(&mut hash);
        if let Some(state) = tab.state() {
            state.backend.short_label().hash(&mut hash);
            state.selected_session_id().hash(&mut hash);
        }
    }
    hash.finish()
}

/// Off the UI thread, so that an idle window isn't drawn just to look at files.
fn watch(found: &Found, ctx: &egui::Context) {
    let changed = |path: Option<std::path::PathBuf>| -> Option<SystemTime> { std::fs::metadata(path?).ok()?.modified().ok() };
    let settings = || (changed(crate::config_dir().map(|d| d.join("prefs.toml"))), changed(AppConfig::config_path()));
    let mut seen = settings();
    let mut counted: Option<Instant> = None;
    let mut alone = true;
    loop {
        if counted.is_none_or(|at| at.elapsed() >= COUNT_EVERY) {
            counted = Some(Instant::now());
            let others = windows::others();
            alone = others.is_empty();
            let mut known = found.others.lock().unwrap_or_else(|p| p.into_inner());
            if *known != others {
                *known = others;
                ctx.request_repaint();
            }
        }
        if windows::has_mail() {
            found.mail.store(true, Ordering::SeqCst);
            ctx.request_repaint();
        }
        let now = settings();
        if now != seen {
            seen = now;
            if !alone {
                found.settings.store(true, Ordering::SeqCst);
                ctx.request_repaint();
            }
        }
        std::thread::sleep(if alone { COUNT_EVERY } else { LOOK_EVERY });
    }
}

fn receive(acrux: &mut Acrux, ctx: &egui::Context, message: Message) {
    if let Some((backend, session)) = message.show {
        let holds = |tab: &&Tab| {
            tab.state().is_some_and(|s| {
                !s.remote_peer && Some(s.backend) == BackendKind::parse(&backend) && s.selected_session_id() == Some(&session)
            })
        };
        let held = acrux.session_tabs().find(holds).map(|tab| tab.id);
        if let Some(id) = held {
            acrux.overlay = Overlay::None;
            acrux.select_session_tab(id);
        }
    }
    if let Some(saved) = message.tab {
        let before = acrux.tabs.len();
        let cwd = acrux.focused_cwd();
        let last_title = acrux.tabs.last().and_then(|tab| tab.title.clone());
        acrux.restore_tab(ctx, saved, &cwd, &mut Default::default());
        acrux.overlay = Overlay::None;
        if acrux.tabs.len() > before {
            acrux.select(acrux.tabs.len() - 1);
        } else if let Some(last) = acrux.tabs.last_mut() {
            // Usage was open already and came to the front; the name went to the wrong tab.
            last.title = last_title;
        }
    }
    // Wayland only lets a window ask for attention.
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
}

/// Another window (or an agent here) saved the settings: go on with those.
fn take_settings(acrux: &mut Acrux, ctx: &egui::Context) {
    let old = acrux.prefs.clone();
    acrux.prefs.save();
    let new = &acrux.prefs;
    let theme = (&old.active_custom_theme, &old.custom_themes) != (&new.active_custom_theme, &new.custom_themes);
    let fonts = (old.font_mode(), &old.active_font_set, &old.font_sets) != (new.font_mode(), &new.active_font_set, &new.font_sets);
    if old.app_icon != new.app_icon {
        new.app_icon.apply(ctx);
    }
    crate::orbit::notify::set_system_enabled(new.notify_system);
    crate::terminal_log::set_enabled(new.terminal_log);
    super::dotfiles::set(&new.dotfiles);
    let copy = new.copy_on_select;
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("acrux.copy_on_select"), copy));
    if fonts {
        acrux.install_fonts(ctx);
    }
    let config = AppConfig::stored().filter(|stored| toml::to_string(stored).ok() != toml::to_string(&acrux.config).ok());
    let mode = acrux.config.theme_mode;
    if let Some(config) = config {
        acrux.config = config;
        for tab in acrux.session_tabs() {
            tab.send(Cmd::SyncConfig(Box::new(acrux.config.clone())));
        }
        acrux.config_changed();
    }
    if theme || mode != acrux.config.theme_mode {
        acrux.reload_theme();
    }
}

/// With "New tabs open in: a new window", opens the tab `cmd` stands for there. False: open it here.
pub(super) fn instead(acrux: &mut Acrux, cmd: &TabCmd) -> bool {
    acrux.prefs.tabs_as_windows && acrux.demo.is_none() && open(acrux, cmd)
}

/// Opens a window with the tab `cmd` stands for. False if it isn't one that opens a tab, or one
/// that has to stay here (apps).
pub(super) fn open(acrux: &mut Acrux, cmd: &TabCmd) -> bool {
    let agent = |backend: BackendKind| ("agent", backend.short_label().to_ascii_lowercase());
    let current = acrux.active_state().map_or_else(|| acrux.terminal_agent(), |s| s.backend);
    let manual = acrux.prefs.manual_mode && acrux.active_state().is_none();
    let (kind, backend) = match cmd {
        TabCmd::New(None) if manual => ("editor", String::new()),
        TabCmd::New(None) | TabCmd::NewAgent => agent(current),
        TabCmd::New(Some(backend)) => agent(*backend),
        TabCmd::NewEditor => ("editor", String::new()),
        TabCmd::NewTerminal(shell) => ("terminal", shell.id().to_owned()),
        TabCmd::NewFiles => ("files", String::new()),
        TabCmd::NewGit => ("git", String::new()),
        TabCmd::NewUsage => ("usage", String::new()),
        _ => return false,
    };
    let cwd = acrux.work_dir().to_string_lossy().into_owned();
    start(acrux, &SavedTab { kind: kind.into(), backend, cwd, ..Default::default() });
    true
}

fn start(acrux: &mut Acrux, tab: &SavedTab) {
    if acrux.demo.is_some() {
        acrux.set_toast("Demos have one window");
    } else if let Err(error) = windows::prepare(tab).and_then(windows::spawn) {
        acrux.set_toast(format!("Couldn't open a window: {error}"));
    }
}

/// If another window has the conversation open, shows it there.
pub(super) fn show_elsewhere(acrux: &mut Acrux, session: &SessionSummary) -> bool {
    if acrux.demo.is_some() {
        return false;
    }
    let held = |window: &Other| {
        window
            .sessions()
            .find(|(kind, id)| session.matches(*kind, Some(id)))
            .map(|(kind, id)| (window.id, kind.short_label().to_ascii_lowercase(), id.to_owned()))
    };
    let Some((window, backend, id)) = windows::others().iter().find_map(held) else { return false };
    // Closed just now: open it here after all.
    if windows::send(window, &Message { show: Some((backend, id)), tab: None }).is_err() {
        return false;
    }
    acrux.set_toast(format!("Already open in window {window}"));
    true
}

/// Opens a conversation in a window of its own, moving it there if a tab here has it.
pub(super) fn open_session(acrux: &mut Acrux, session: &SessionSummary) {
    let holds = |tab: &Tab| tab.state().is_some_and(|s| !s.remote_peer && session.matches(s.backend, s.selected_session_id()));
    if let Some(index) = acrux.tabs.iter().position(holds) {
        move_tab(acrux, index, None);
    } else if acrux.parked_sessions.iter().any(holds) {
        acrux.set_toast("It is still at work in this window. Open it here first");
    } else if !show_elsewhere(acrux, session) {
        start(acrux, &SavedTab {
            kind: "agent".into(),
            backend: session.backend.short_label().to_ascii_lowercase(),
            cwd: session.cwd.clone(),
            session_id: Some(session.id.clone()),
            ..Default::default()
        });
    }
}

/// Why the tab can't move. Agents and shells are children of this window's process, so what they
/// are doing would be cut off.
fn stuck(tab: &Tab) -> Option<&'static str> {
    if tab.app().is_some() || !Acrux::kept(tab) {
        return Some("This tab can't move to another window");
    }
    if tab.terminal().is_some_and(|term| term.any_command_running()) {
        return Some("Wait for the terminal command to finish first");
    }
    let state = tab.state()?;
    if state.remote_peer {
        // The conversation runs on the other computer.
        None
    } else if state.remote_url.is_some() {
        Some("Unlink the phone first")
    } else if state.is_working()
        || state.pending_permission.is_some()
        || (!state.paused && !state.queued_prompts.is_empty() && matches!(state.restored_work, RestoredWork::Normal))
    {
        Some("Wait for the turn to finish, or stop it first")
    } else {
        None
    }
}

/// Moves tab `index` to window `to`, or to a new one. Conversations are resumed there and shells
/// start again in the same folder.
pub(super) fn move_tab(acrux: &mut Acrux, index: usize, to: Option<u32>) {
    if acrux.demo.is_some() {
        acrux.set_toast("Demos have one window");
        return;
    }
    let Some(tab) = acrux.tabs.get(index) else { return };
    let only = acrux.tabs.len() == 1 && acrux.parked_sessions.is_empty();
    let problem = if only && to.is_none() {
        Some("This tab already has a window to itself".to_owned())
    } else if let Some(id) = to.filter(|id| !acrux.windows.others.iter().any(|w| w.id == *id)) {
        Some(format!("There is no other window {id}"))
    } else {
        stuck(tab).map(str::to_owned)
    };
    if let Some(problem) = problem {
        acrux.set_toast(problem);
        return;
    }
    if acrux.block_close(|i, _| i == index) {
        return;
    }
    let saved = acrux.saved_tab(&acrux.tabs[index]);
    let agent = acrux.tabs[index].agent().map(|handle| handle.alive.clone());
    // Written first: from here on the tab is in a file, whatever happens to this process.
    let new = match to {
        Some(_) => None,
        None => match windows::prepare(&saved) {
            Ok(id) => Some(id),
            Err(error) => {
                acrux.set_toast(format!("Couldn't open a window: {error}"));
                return;
            }
        },
    };
    if only {
        acrux.tabs[index].send(Cmd::Shutdown);
        close_empty(acrux);
    } else {
        acrux.drop_tab(index);
    }
    let toasts = acrux.toast_tx.clone();
    let moving = std::thread::Builder::new().name("acrux-move-tab".into()).spawn(move || {
        let start = Instant::now();
        while agent.as_ref().is_some_and(|alive| alive.load(Ordering::SeqCst)) && start.elapsed() < HAND_OVER {
            std::thread::sleep(Duration::from_millis(30));
        }
        let result = match (new, to) {
            (Some(id), _) => windows::spawn(id),
            // Closed in the meantime: a window of its own rather than none.
            (None, Some(id)) => windows::send(id, &Message { show: None, tab: Some(saved.clone()) })
                .or_else(|_| windows::prepare(&saved).and_then(windows::spawn)),
            (None, None) => Ok(()),
        };
        if let Err(error) = result {
            eprintln!("Couldn't move a tab: {error}");
            let _ = toasts.send(format!("Couldn't open the window: {error}"));
        }
    });
    match moving {
        Ok(moving) => acrux.windows.moving.push(moving),
        Err(error) => acrux.set_toast(format!("Couldn't move the tab: {error}")),
    }
}

/// Closes this window for good.
pub(super) fn close_empty(acrux: &mut Acrux) {
    acrux.windows.empty = true;
    acrux.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_names_leave_out_the_app() {
        assert_eq!(short(&format!("Fix the build — {}", crate::APP_TITLE)), "Fix the build");
        assert_eq!(short(crate::APP_TITLE), crate::APP_TITLE);
        assert_eq!(short(&"x".repeat(40)).chars().count(), NAME_CHARS + 1);
    }
}
