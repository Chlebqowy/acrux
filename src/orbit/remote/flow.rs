//! The session flow messages of Orbit's bridge (`agy-pocket/bridge/session-flow.mjs`, "Session
//! flow" in `tools/protocol-notes.md`): `flow:pause|unpause|resend|rollover|options`,
//! `session:seen` and what comes back (`flow:result`, `flow:state`, `session:unread`, the hello's
//! `features`, `flowPaused`, `flowAutoresume` and each session's `unread`).
//!
//! The work itself is Acrux's own: `/pause`, `/unpause`, `/resend` and `/rollover` run in the
//! engine (`engine/flow.rs`) on the conversation this server shares, with the scope those
//! commands have on the PC. This file is the wire format, plus the unread marks:
//!
//! * Unread is kept here, for phones: a turn that ended (not cancelled) or an approval that
//!   opened sets it, `session:seen` or a prompt for that session clears it, as the bridge does.
//!   It is not the tab's unread dot, which only says the PC user hasn't looked at the tab. The
//!   marks live in memory; a restart of Acrux forgets them (the bridge keeps them in
//!   `sessions.json`).
//! * Autoresume is the PC user's own preference (Settings > General). A phone's `flow:options`
//!   never changes it: the answer is `flow:state` with the PC's value.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};

/// What the hello's `features` lists once every message here works.
pub const FEATURES: [&str; 1] = ["flow"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowAction {
    Pause,
    Unpause,
    Resend,
    Rollover,
}

impl FlowAction {
    pub fn parse(kind: &str) -> Option<Self> {
        Some(match kind {
            "flow:pause" => Self::Pause,
            "flow:unpause" => Self::Unpause,
            "flow:resend" => Self::Resend,
            "flow:rollover" => Self::Rollover,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pause => "pause",
            Self::Unpause => "unpause",
            Self::Resend => "resend",
            Self::Rollover => "rollover",
        }
    }
}

/// What the engine did with one request.
#[derive(Debug, Clone, Default)]
pub struct FlowOutcome {
    pub ok: bool,
    /// One line, also on failure (the phone shows it as a toast).
    pub message: String,
    /// Messages sent again (`resend`).
    pub count: Option<usize>,
    /// Whether work is paused now.
    pub paused: bool,
}

impl FlowOutcome {
    pub fn refused(message: impl Into<String>, paused: bool) -> Self {
        Self { ok: false, message: message.into(), count: None, paused }
    }
}

/// `flow:result`.
pub fn result_json(action: FlowAction, session_id: &str, outcome: &FlowOutcome) -> Value {
    let mut value = json!({
        "type": "flow:result", "action": action.name(), "sessionId": session_id,
        "ok": outcome.ok, "message": outcome.message,
    });
    if let Some(count) = outcome.count {
        value["count"] = json!(count);
    }
    value
}

/// A rollover's end, when the fresh session exists (`new_session`) or the handoff failed.
pub fn rollover_done(from: &str, new_session: Option<&str>, message: &str) -> Value {
    let mut value = json!({
        "type": "flow:result", "action": "rollover", "sessionId": from,
        "ok": new_session.is_some(), "message": message,
    });
    if let Some(id) = new_session {
        value["newSessionId"] = json!(id);
    }
    value
}

/// `flow:state`.
pub fn state_json(paused: bool, autoresume: bool) -> Value {
    json!({ "type": "flow:state", "paused": paused, "autoresume": autoresume })
}

/// The PC user's Autoresume preference, which a phone never changes.
pub fn autoresume() -> bool {
    crate::ui::prefs::Prefs::load().autoresume
}

fn unread_set() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(Mutex::default)
}

pub fn is_unread(session_id: &str) -> bool {
    unread_set().lock().is_ok_and(|set| set.contains(session_id))
}

/// Sets or clears a mark; the `session:unread` broadcast if it changed.
pub fn set_unread(session_id: &str, unread: bool) -> Option<Value> {
    if session_id.is_empty() {
        return None;
    }
    let changed = unread_set().lock().is_ok_and(|mut set| {
        if unread { set.insert(session_id.to_owned()) } else { set.remove(session_id) }
    });
    changed.then(|| json!({ "type": "session:unread", "sessionId": session_id, "unread": unread }))
}

/// What a broadcast event does to the marks: a turn that ended other than cancelled, or an
/// approval that opened, leaves the session unread. Returns the `session:unread` to send too.
pub fn observe(event: &Value) -> Option<Value> {
    match event["type"].as_str()? {
        "acp:prompt_finished" if event["stopReason"] != "cancelled" => set_unread(event["sessionId"].as_str()?, true),
        "acp:permission_request" => set_unread(event["permission"]["sessionId"].as_str()?, true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_turns_and_approvals_mark_a_session_until_it_is_seen() {
        let id = "flow-test-session";
        assert!(!is_unread(id));
        let sent = observe(&json!({ "type": "acp:prompt_finished", "sessionId": id, "stopReason": "end_turn" })).unwrap();
        assert_eq!((sent["type"].as_str(), sent["unread"].as_bool()), (Some("session:unread"), Some(true)));
        assert!(is_unread(id));
        // Already marked: nothing more to say.
        assert!(observe(&json!({ "type": "acp:prompt_finished", "sessionId": id, "stopReason": "end_turn" })).is_none());
        let cleared = set_unread(id, false).unwrap();
        assert_eq!(cleared["unread"], false);
        assert!(set_unread(id, false).is_none());

        assert!(observe(&json!({ "type": "acp:prompt_finished", "sessionId": id, "stopReason": "cancelled" })).is_none());
        assert!(!is_unread(id));
        observe(&json!({ "type": "acp:permission_request", "permission": { "sessionId": id } })).unwrap();
        assert!(is_unread(id));
        set_unread(id, false);
    }

    #[test]
    fn requests_and_replies_have_the_bridges_shapes() {
        assert_eq!(FlowAction::parse("flow:resend"), Some(FlowAction::Resend));
        assert!(FlowAction::parse("flow:options").is_none() && FlowAction::parse("session:seen").is_none());
        let done = FlowOutcome { ok: true, message: "Sent 2".into(), count: Some(2), paused: false };
        let reply = result_json(FlowAction::Resend, "s1", &done);
        assert_eq!((reply["action"].as_str(), reply["count"].as_u64(), reply["ok"].as_bool()), (Some("resend"), Some(2), Some(true)));
        assert!(reply.get("newSessionId").is_none());
        let rolled = rollover_done("s1", Some("s2"), "Rolled over");
        assert_eq!((rolled["newSessionId"].as_str(), rolled["ok"].as_bool()), (Some("s2"), Some(true)));
        assert_eq!(rollover_done("s1", None, "Stopped")["ok"], false);
        assert_eq!(state_json(true, false), json!({ "type": "flow:state", "paused": true, "autoresume": false }));
    }
}
