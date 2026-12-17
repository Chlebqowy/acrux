//! What an agent wants the user to know about: a turn that finished, an approval it waits for,
//! a question it asks. [`Watch`] finds them in a tab's state; [`system`] shows one as a desktop
//! notification (a Windows toast, libnotify / the freedesktop service on Linux) while Acrux's
//! window isn't focused. The in-app cards (`ui::notices`) use the same [`Watch`].

use std::sync::atomic::{AtomicBool, Ordering};

use crate::orbit::acp::PermissionRequest;
use crate::orbit::backend::BackendKind;
use crate::orbit::question;
use crate::orbit::state::{AppState, StreamItem};

/// The longest summary shown (characters).
const SUMMARY: usize = 140;

/// Acrux's window has the keyboard (set by the UI every frame; desktop notifications wait for
/// it to lose it).
static FOCUSED: AtomicBool = AtomicBool::new(true);
/// The user's "desktop notifications" setting.
static SYSTEM: AtomicBool = AtomicBool::new(true);

pub fn set_window_focused(focused: bool) {
    FOCUSED.store(focused, Ordering::Relaxed);
}

pub fn window_focused() -> bool {
    FOCUSED.load(Ordering::Relaxed)
}

pub fn set_system_enabled(on: bool) {
    SYSTEM.store(on, Ordering::Relaxed);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Finished,
    Approval,
    Question,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Finished => "Finished",
            Kind::Approval => "Needs approval",
            Kind::Question => "Has a question",
        }
    }
}

/// One thing to tell the user.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub kind: Kind,
    pub agent: BackendKind,
    /// The session's folder name.
    pub place: String,
    pub summary: String,
    /// The request an approval or question answers (its unique card id).
    pub request: Option<String>,
}

impl Event {
    /// "Claude Code · acrux".
    pub fn source(&self) -> String {
        if self.place.is_empty() { self.agent.label().to_owned() } else { format!("{} · {}", self.agent.label(), self.place) }
    }
}

/// The last folder of `cwd`.
pub fn place(cwd: &str) -> String {
    cwd.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default().to_owned()
}

/// Whitespace and markdown marks folded away, cut at [`SUMMARY`] characters.
pub fn clip(text: &str) -> String {
    let flat = text
        .lines()
        .map(|line| line.trim().trim_start_matches(['#', '>', '-', '*', ' ']))
        .filter(|line| !line.is_empty() && !line.starts_with("```"))
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['*', '`'], "");
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= SUMMARY {
        return flat;
    }
    let cut: String = flat.chars().take(SUMMARY - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The turn's answer, for a "finished" summary.
pub fn finished(state: &AppState) -> Event {
    let reply = state.items.iter().rev().find_map(|item| match item {
        StreamItem::Assistant { markdown, .. } if !markdown.trim().is_empty() => Some(markdown.as_str()),
        _ => None,
    });
    Event {
        kind: Kind::Finished,
        agent: state.backend,
        place: place(&state.cwd),
        summary: reply.map(clip).filter(|s| !s.is_empty()).unwrap_or_else(|| "The turn is done.".to_owned()),
        request: None,
    }
}

/// An approval, or a question when the request is one.
pub fn request(state: &AppState, req: &PermissionRequest) -> Event {
    let questions = question::questions(req);
    let asks = !questions.is_empty() || question::is_choice(req);
    let summary = match questions.first() {
        Some(q) => clip(&q.question),
        None if asks => clip(&req.summary),
        None => {
            let what = clip(&req.summary);
            if what.is_empty() || what == req.title { clip(&req.title) } else { clip(&format!("{}: {what}", req.title)) }
        }
    };
    Event {
        kind: if asks { Kind::Question } else { Kind::Approval },
        agent: state.backend,
        place: place(&state.cwd),
        summary,
        request: Some(req.card_id.to_string()),
    }
}

/// What a tab's state looked like last time, to see what changed.
#[derive(Debug, Clone, Default)]
pub struct Watch {
    started: bool,
    turn_active: bool,
    permission: Option<String>,
}

impl Watch {
    /// The events since the last look (none on the first look).
    pub fn changes(&mut self, state: &AppState) -> Vec<Event> {
        let permission = state.pending_permission.as_ref().map(|r| r.card_id.to_string());
        let mut out = Vec::new();
        if self.started {
            if self.turn_active && !state.turn_active && !cancelled(state) {
                out.push(finished(state));
            }
            if permission != self.permission
                && let Some(req) = &state.pending_permission
            {
                out.push(request(state, req));
            }
        }
        self.started = true;
        self.turn_active = state.turn_active;
        self.permission = permission;
        out
    }

    /// The request waiting now (approval / question cards go when it does).
    pub fn waiting(&self) -> Option<&str> {
        self.permission.as_deref()
    }
}

fn cancelled(state: &AppState) -> bool {
    matches!(state.items.last(), Some(StreamItem::SystemNote { text, .. }) if text == "Turn cancelled.")
}

/// Shows `event` as a desktop notification when the setting is on and Acrux's window isn't
/// focused. Runs on its own thread (D-Bus and the toast API can block).
pub fn system(event: &Event) {
    if !SYSTEM.load(Ordering::Relaxed) || window_focused() {
        return;
    }
    let title = format!("{} {}", event.source(), event.kind.label().to_lowercase());
    let body = event.summary.clone();
    std::thread::spawn(move || show(&title, &body));
}

#[cfg(not(target_os = "android"))]
fn show(title: &str, body: &str) {
    let mut note = notify_rust::Notification::new();
    note.summary(title).body(body).appname(crate::APP_TITLE);
    #[cfg(all(unix, not(target_os = "macos")))]
    note.icon(crate::APP_ID);
    if let Err(e) = note.show() {
        eprintln!("acrux: desktop notification failed: {e}");
    }
}

#[cfg(target_os = "android")]
fn show(_title: &str, _body: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_are_flat_and_short() {
        assert_eq!(clip("## Done\n\n- fixed **the** `bug`\n```rust\nx\n```"), "Done fixed the bug x");
        let long = "word ".repeat(80);
        let s = clip(&long);
        assert!(s.chars().count() <= SUMMARY && s.ends_with('…'));
        assert_eq!(place("C:\\Users\\me\\Projects\\acrux\\"), "acrux");
        assert_eq!(place("/home/me/acrux"), "acrux");
    }
}
