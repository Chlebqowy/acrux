//! In-app notifications: a stack of cards in the conversation's bottom-right corner when an
//! agent in a tab you aren't looking at finishes, needs an approval or asks a question (the
//! events come from [`crate::orbit::notify::Watch`], which also drives the desktop
//! notifications). The newest card sits at the bottom and is the one the global keys act on:
//! Alt+Shift+G goes to its conversation, Alt+Shift+D dismisses it, and on an approval
//! Alt+Shift+Y / Alt+Shift+N allow or deny it. Cards go by themselves once their tab is looked
//! at or the request they show is answered, and fade out after `Prefs::notify_timeout_secs` on
//! screen (the timer waits while the card is hovered, hidden under "+N earlier", or the window
//! isn't focused).

mod card;

use std::collections::HashMap;

use egui::{Context, Rect};

use super::Acrux;
use crate::orbit::core::Cmd;
use crate::orbit::notify::{self, Event, Kind, Watch};

pub use card::show;

/// One card.
#[derive(Debug, Clone)]
pub struct Notice {
    pub id: u64,
    pub tab: u64,
    pub event: Event,
    /// When its timeout started (`egui` input time); restarted while it can't be read.
    pub born: f64,
}

/// The cards, oldest first, and what each agent tab looked like last frame.
#[derive(Debug, Default)]
pub struct Notices {
    pub list: Vec<Notice>,
    next: u64,
    watch: HashMap<u64, Watch>,
    /// The demo's sample cards were added (`ACRUX_DEMO_NOTICES`, screenshots).
    seeded: bool,
}

/// What a card (or its key) asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    /// Go to the tab's conversation.
    Open,
    Dismiss,
    Allow,
    Deny,
}

impl Do {
    /// The global key (shown on the bottom card and in the key list).
    pub fn key(self) -> &'static str {
        match self {
            Do::Open => "alt+shift+g",
            Do::Dismiss => "alt+shift+d",
            Do::Allow => "alt+shift+y",
            Do::Deny => "alt+shift+n",
        }
    }
}

impl Notices {
    /// The card the keys act on.
    pub fn bottom(&self) -> Option<&Notice> {
        self.list.last()
    }
}

/// Per frame, before drawing: new cards for what changed in tabs out of sight (or in any tab
/// while the window isn't focused), and the end of cards that are no longer needed.
pub fn watch(acrux: &mut Acrux, ctx: &Context) {
    let window = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    notify::set_window_focused(window);
    let focused = acrux.tabs.get(acrux.focused_index()).map(|t| t.id);
    let in_sight = |id: u64| window && (Some(id) == focused || Some(id) == acrux.split);
    let on = acrux.prefs.notify_in_app;
    let now = ctx.input(|i| i.time);
    if acrux.demo.is_some() && !acrux.notices.seeded && std::env::var_os("ACRUX_DEMO_NOTICES").is_some() {
        seed_demo(acrux);
        return;
    }
    let notices = &mut acrux.notices;
    let mut alive = Vec::new();
    for tab in &acrux.tabs {
        let Some(state) = tab.state() else { continue };
        alive.push(tab.id);
        let watch = notices.watch.entry(tab.id).or_default();
        for event in watch.changes(&state) {
            if on && !in_sight(tab.id) {
                notices.next += 1;
                notices.list.push(Notice { id: notices.next, tab: tab.id, event, born: now });
            }
        }
        let waiting = watch.waiting().map(str::to_owned);
        let seen = in_sight(tab.id);
        notices.list.retain(|n| {
            n.tab != tab.id || (!seen && (n.event.kind == Kind::Finished || n.event.request == waiting || notices.seeded))
        });
    }
    notices.watch.retain(|id, _| alive.contains(id));
    notices.list.retain(|n| alive.contains(&n.tab));
    if !on {
        notices.list.clear();
    }
}

/// Runs `what` on card `id` (`None`: the bottom card, for the keys).
pub fn apply(acrux: &mut Acrux, id: Option<u64>, what: Do) {
    let Some(notice) = (match id {
        Some(id) => acrux.notices.list.iter().find(|n| n.id == id),
        None => acrux.notices.bottom(),
    })
    .cloned() else {
        return;
    };
    let answer = |kinds: [&'static str; 2]| Cmd::Permission(kinds.to_vec());
    match what {
        Do::Dismiss => {}
        Do::Open => {
            if let Some(index) = acrux.tabs.iter().position(|t| t.id == notice.tab) {
                acrux.select(index);
                acrux.read_conversation = true;
            }
        }
        Do::Allow | Do::Deny => {
            if notice.event.kind != Kind::Approval {
                return;
            }
            let Some(tab) = acrux.tabs.iter().find(|t| t.id == notice.tab) else { return };
            // Only the request the card shows (another may have taken its place).
            let current = tab.state().and_then(|s| s.pending_permission.as_ref().map(|r| r.tool_call_id.clone()));
            if current.is_some() && current == notice.event.request {
                tab.send(answer(if what == Do::Allow { crate::ui::commands::ALLOW_KINDS } else { crate::ui::commands::DENY_KINDS }));
            }
        }
    }
    acrux.notices.list.retain(|n| n.id != notice.id);
    acrux.ctx.request_repaint();
}

/// Where the stack sits: the bottom-right corner of `stage` (the conversation above the
/// composer, or the whole body for other tabs).
pub fn corner(stage: Rect) -> egui::Pos2 {
    stage.right_bottom() + egui::vec2(-card::MARGIN, -card::MARGIN)
}

/// The auto-dismiss choices in Settings (seconds; 0 = never).
pub const TIMEOUTS: [(u32, &str); 5] = [(0, "Never"), (5, "5 s"), (10, "10 s"), (30, "30 s"), (60, "1 min")];

/// Sample cards for the demo's other tabs: a finished turn, an approval and a question.
fn seed_demo(acrux: &mut Acrux) {
    use crate::orbit::backend::BackendKind;
    acrux.notices.seeded = true;
    let born = acrux.ctx.input(|i| i.time);
    let focused = acrux.tabs.get(acrux.focused_index()).map(|t| t.id);
    let others: Vec<(u64, BackendKind)> = acrux
        .tabs
        .iter()
        .filter(|t| Some(t.id) != focused)
        .filter_map(|t| t.state().map(|s| (t.id, s.backend)))
        .collect();
    let samples = [
        (Kind::Finished, "Fixed the reconnect race: the bridge now waits for the old socket to close before it opens a new one. Tests pass."),
        (Kind::Question, "Which theme should the new settings page default to: Starlight or Paper?"),
        (Kind::Approval, "Bash: cargo build --release && git push origin main"),
    ];
    for ((tab, agent), (kind, summary)) in others.into_iter().cycle().zip(samples) {
        acrux.notices.next += 1;
        let request = (kind != Kind::Finished).then(|| format!("demo-{}", acrux.notices.next));
        let event = Event { kind, agent, place: "acrux".to_owned(), summary: summary.to_owned(), request };
        acrux.notices.list.push(Notice { id: acrux.notices.next, tab, event, born });
    }
}
