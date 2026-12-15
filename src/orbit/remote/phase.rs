//! `acp:phase {sessionId, phase: launching|thinking}` of Orbit's bridge, for the local backend
//! (agy-pocket `bridge/server.mjs`): "launching" while Ollama or the coder starts, then
//! "thinking" until the first output. Acrux learns it from the local backend's status text.

use serde_json::{Value, json};

/// The phase event for a local-backend status line; `None` once the status is cleared.
pub fn event(session_id: &str, status: &str) -> Option<Value> {
    if status.is_empty() {
        return None;
    }
    let launching = status.starts_with("Launching") || status.starts_with("Starting");
    Some(json!({ "type": "acp:phase", "sessionId": session_id, "phase": if launching { "launching" } else { "thinking" } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_is_launching_then_thinking_and_cleared_is_silent() {
        assert_eq!(event("s", "Launching local LLM…").unwrap()["phase"], "launching");
        assert_eq!(event("s", "Starting local coder…").unwrap()["phase"], "launching");
        assert_eq!(event("s", "Thinking…").unwrap()["phase"], "thinking");
        assert_eq!(event("s", "Reviewing its work…").unwrap()["sessionId"], "s");
        assert!(event("s", "").is_none());
    }
}
