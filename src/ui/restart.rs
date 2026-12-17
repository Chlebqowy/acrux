//! Restart in place: every tab comes back. Agents and shells are child processes of the app and
//! can't outlive it, so a restart waits until nothing is running; `/restart now` doesn't wait,
//! and the new copy continues the turns it cut off. Unsaved editor changes always block it.

use std::time::{Duration, SystemTime};

use super::{Acrux, Tab};
use crate::orbit::core::RestoredWork;

const CHECK_EVERY: Duration = Duration::from_secs(2);

pub struct Restart {
    /// A restart waiting for its turn.
    pending: bool,
    /// `--restart` requests up to this time are dealt with (at first: older than this process).
    seen: SystemTime,
    next_check: f64,
    watcher_started: bool,
}

impl Default for Restart {
    fn default() -> Self {
        Self { pending: false, seen: SystemTime::now(), next_check: 0.0, watcher_started: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    WhenIdle,
    Now,
    Cancel,
}

pub fn request(acrux: &mut Acrux, request: Request) {
    match request {
        Request::Cancel => {
            acrux.restart.pending = false;
            acrux.set_toast("Restart cancelled");
        }
        Request::WhenIdle => {
            acrux.restart.pending = true;
            if let Some(reason) = editor_blocker(acrux) {
                acrux.set_toast(format!("Restart pending. {reason}"));
            } else if let Some(why) = running(acrux) {
                acrux.set_toast(format!("Restarting after {why} (/restart now or /restart cancel)"));
            } else {
                go(acrux);
            }
        }
        Request::Now if acrux.block_close(|_, _| true) => {}
        Request::Now => go(acrux),
    }
}

/// Each frame: picks up `--restart` and carries out a waiting restart.
/// Uses a quiet background task to stat the restart file off the UI thread so idle/minimized
/// windows never wake the GPU every 2 seconds unless a restart was actually requested.
pub fn poll(acrux: &mut Acrux, ctx: &egui::Context) {
    if acrux.demo.is_some() {
        return;
    }
    if !acrux.restart.watcher_started {
        acrux.restart.watcher_started = true;
        let seen = acrux.restart.seen;
        let wake_ctx = ctx.clone();
        acrux.rt.spawn(async move {
            let mut last_seen = seen;
            let mut interval = tokio::time::interval(CHECK_EVERY);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            interval.tick().await; // skip immediate tick
            loop {
                interval.tick().await;
                if let Some(at) = crate::restart::requested_at()
                    && at > last_seen
                {
                    last_seen = at;
                    wake_ctx.request_repaint();
                }
            }
        });
    }
    if acrux.restart.pending {
        ctx.request_repaint_after(CHECK_EVERY);
    }
    if acrux.now < acrux.restart.next_check {
        return;
    }
    acrux.restart.next_check = acrux.now + CHECK_EVERY.as_secs_f64();
    if let Some(at) = crate::restart::requested_at().filter(|at| *at > acrux.restart.seen) {
        acrux.restart.seen = at;
        request(acrux, Request::WhenIdle);
    } else if acrux.restart.pending && editor_blocker(acrux).is_none() && running(acrux).is_none() {
        go(acrux);
    }
}

fn editor_blocker(acrux: &Acrux) -> Option<String> {
    acrux.tabs.iter().filter_map(Tab::editor).find_map(|ed| ed.close_blocker())
}

/// What a restart would cut off. Turns on a paired computer carry on there, so they don't count.
fn running(acrux: &Acrux) -> Option<&'static str> {
    let busy = |tab: &Tab| {
        tab.state().is_some_and(|s| {
            let queued = !s.paused && !s.queued_prompts.is_empty() && matches!(s.restored_work, RestoredWork::Normal);
            !s.remote_peer && (s.is_working() || s.pending_permission.is_some() || queued)
        })
    };
    if acrux.session_tabs().any(busy) {
        Some("the running turns")
    } else if acrux.tabs.iter().any(|t| t.terminal().is_some_and(|term| term.any_command_running())) {
        Some("the terminal command")
    } else {
        None
    }
}

fn go(acrux: &mut Acrux) {
    acrux.restart.pending = false;
    // Saved with the tabs on the way out (`save_tabs`).
    acrux.prefs.restarting = true;
    crate::restart::relaunch_on_exit();
    acrux.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}
