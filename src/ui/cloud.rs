//! Cloud conversations in the app (Orbit mobile's Cloud section, `drawer.rs`, over Deck's
//! engine): the saved list, and save / sync / init / open as background jobs.

use std::sync::mpsc::{Receiver, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use super::menus::SettingsTab;
use super::{Acrux, Overlay};
use crate::orbit::backend::BackendKind;
use crate::orbit::cloud::{self, CloudLocation};
use crate::orbit::core::Cmd;

/// Mobile shows the newest 15.
const SHOWN: usize = 15;
/// How often the folders are read again (agents auto-save after turns).
const REFRESH_S: f64 = 5.0;

/// One saved conversation, as the sidebar lists it.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub backend: BackendKind,
    /// `location · host · n msgs`
    pub sub: String,
    pub age: String,
    pub location_id: String,
}

#[derive(Default)]
pub struct CloudState {
    entries: Vec<Entry>,
    /// A save, sync, init or status is running.
    pub busy: bool,
    job: Option<Receiver<(bool, String)>>,
    /// Where the job's output also goes (Settings' "Last result").
    report: Option<super::menus::Report>,
    listing: Option<Receiver<Vec<Entry>>>,
    listed_at: Option<f64>,
}

impl CloudState {
    /// The rows to show: the active location's (when there are several), newest first.
    pub fn visible(&self, locations: &[CloudLocation], active: &str) -> Vec<&Entry> {
        self.entries.iter().filter(|e| locations.len() < 2 || e.location_id == active).take(SHOWN).collect()
    }
}

fn age(updated_ms: u64) -> String {
    if updated_ms == 0 {
        return String::new();
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    match now.saturating_sub(updated_ms) / 60_000 {
        0 => "now".into(),
        m @ 1..=59 => format!("{m}m"),
        m @ 60..=1439 => format!("{}h", m / 60),
        m => format!("{}d", m / 1440),
    }
}

fn entry(s: cloud::Stored) -> Entry {
    let c = s.conversation;
    let host = if c.source_host.is_empty() { "cloud" } else { &c.source_host };
    Entry {
        sub: format!("{} · {host} · {} msgs", s.location_name, c.messages.len()),
        age: age(c.updated_at),
        backend: BackendKind::parse(&c.backend).unwrap_or(BackendKind::Agy),
        id: c.id,
        title: c.title,
        location_id: s.location_id,
    }
}

/// Canned rows for screenshots and tests.
fn demo_entries() -> Vec<Entry> {
    let row = |id: &str, title: &str, backend, sub: &str, age: &str| Entry {
        id: id.into(),
        title: title.into(),
        backend,
        sub: sub.into(),
        age: age.into(),
        location_id: cloud::PRIMARY.into(),
    };
    vec![
        row("demo-1", "Fix the bridge reconnect", BackendKind::Claude, "Primary · phone · 24 msgs", "2h"),
        row("demo-2", "Usage view layout", BackendKind::Codex, "Primary · pc · 8 msgs", "3d"),
    ]
}

/// Per frame: takes finished jobs and keeps the list fresh.
pub fn poll(acrux: &mut Acrux) {
    if let Some((ok, log)) = acrux.cloud.job.as_ref().and_then(|rx| rx.try_recv().ok()) {
        acrux.cloud.job = None;
        acrux.cloud.busy = false;
        if let Some(report) = acrux.cloud.report.take()
            && let Ok(mut r) = report.lock()
        {
            r.clone_from(&log);
        }
        let first = log.lines().next().unwrap_or_default();
        acrux.set_toast(if ok { first.to_owned() } else { format!("Cloud failed: {first}") });
        acrux.cloud.listed_at = None;
    }
    if let Some(entries) = acrux.cloud.listing.as_ref().and_then(|rx| rx.try_recv().ok()) {
        acrux.cloud.entries = entries;
        acrux.cloud.listing = None;
    }
    let due = acrux.cloud.listed_at.is_none_or(|t| acrux.now - t >= REFRESH_S);
    if !due || acrux.cloud.listing.is_some() {
        return;
    }
    acrux.cloud.listed_at = Some(acrux.now);
    if acrux.demo.is_some() {
        acrux.cloud.entries = demo_entries();
        return;
    }
    let (tx, rx) = channel();
    let (locations, ctx) = (acrux.config.locations(), acrux.ctx.clone());
    acrux.cloud.listing = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(cloud::list_conversations(&locations).into_iter().map(entry).collect());
        ctx.request_repaint();
    });
}

/// Runs one Git job off the UI thread (one at a time).
pub fn run(
    acrux: &mut Acrux,
    doing: &str,
    report: Option<super::menus::Report>,
    job: impl FnOnce() -> (bool, String) + Send + 'static,
) {
    if acrux.demo.is_some() {
        acrux.set_toast("Not in the demo");
        return;
    }
    if acrux.cloud.busy {
        acrux.set_toast("A cloud job is still running");
        return;
    }
    if let Some(Ok(mut r)) = report.as_ref().map(|r| r.lock()) {
        *r = doing.to_owned();
    }
    let (tx, rx) = channel();
    let ctx = acrux.ctx.clone();
    acrux.cloud.busy = true;
    acrux.cloud.job = Some(rx);
    acrux.cloud.report = report;
    acrux.set_toast(doing);
    std::thread::spawn(move || {
        let _ = tx.send(job());
        ctx.request_repaint();
    });
}

/// Saves the focused conversation to the active location, and pushes it if it has a repository.
pub fn save(acrux: &mut Acrux) {
    let Some(state) = acrux.active_state().filter(|s| !s.items.is_empty()) else {
        acrux.set_toast("Nothing to save yet");
        return;
    };
    let location = acrux.config.active_location();
    run(acrux, "Saving to the cloud…", None, move || {
        match cloud::save_current_conversation(&state, None, &location) {
            Err(e) => (false, e),
            Ok(_) if location.enabled && !location.repo_url.is_empty() => {
                let (ok, log) = cloud::sync_location(&location);
                let head = if ok { "Saved and synced" } else { "Saved here, but the push failed" };
                (ok, format!("{head} ({})\n{log}", location.name))
            }
            Ok(_) => (true, format!("Saved conversation ({})", location.name)),
        }
    });
}

/// What a location's buttons do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Sync,
    Init,
    Status,
}

pub fn job(acrux: &mut Acrux, job: Job, location: CloudLocation, report: Option<super::menus::Report>) {
    type Run = fn(&CloudLocation) -> (bool, String);
    let (doing, f): (_, Run) = match job {
        Job::Sync => ("Syncing conversations…", cloud::sync_location),
        Job::Init => ("Initializing the repository…", cloud::init_location),
        Job::Status => ("Reading the repository…", cloud::status_location),
    };
    run(acrux, doing, report, move || f(&location));
}

/// The Sync button and `/cloud sync`: opens Settings while there is no repository.
pub fn sync(acrux: &mut Acrux) {
    let location = acrux.config.active_location();
    if location.repo_url.is_empty() || !location.enabled {
        set_up(acrux);
    } else {
        job(acrux, Job::Sync, location, None);
    }
}

pub fn set_up(acrux: &mut Acrux) {
    acrux.menus.tab = SettingsTab::Sync;
    acrux.overlay = Overlay::Settings;
}

pub fn select_location(acrux: &mut Acrux, id: &str) {
    let locations = acrux.config.locations();
    acrux.config.set_locations(locations, id);
    acrux.apply_config();
}

/// `/cloud next`: the following location.
pub fn next_location(acrux: &mut Acrux) {
    let locations = acrux.config.locations();
    let active = acrux.config.active_location().id;
    let i = locations.iter().position(|l| l.id == active).unwrap_or(0);
    let next = locations[(i + 1) % locations.len()].clone();
    select_location(acrux, &next.id);
    acrux.set_toast(format!("Cloud location: {}", next.name));
}

/// Shows a saved conversation in the focused agent tab (or a new one of its agent).
pub fn open(acrux: &mut Acrux, id: &str, location_id: &str) {
    if acrux.demo.is_some() {
        acrux.set_toast("Not in the demo");
        return;
    }
    let location: Vec<CloudLocation> =
        acrux.config.locations().into_iter().filter(|l| l.id == location_id).collect();
    let Some(conversation) = cloud::load_conversation(id, &location) else {
        acrux.set_toast("Failed to load the cloud conversation");
        return;
    };
    if acrux.focused().and_then(super::Tab::agent).is_none() {
        acrux.new_tab(BackendKind::parse(&conversation.backend));
    }
    // Waiting messages come back to the composer rather than being sent by themselves.
    let queued = conversation.queued.join("\n");
    if let Some(tab) = acrux.focused_mut().filter(|t| t.draft.trim().is_empty() && t.images.is_empty()) {
        tab.set_draft_message(&queued);
    }
    acrux.send(Cmd::CloudOpen(Box::new(conversation)));
    acrux.focus_composer = true;
}
