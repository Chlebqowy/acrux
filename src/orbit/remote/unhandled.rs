//! What Acrux says to messages of Orbit's bridge protocol it has no feature for. Mobile sends a
//! few of them on its own (`termux:appearance_status` on every connect), which must not end as
//! an error toast; the ones a person triggers get a clear `bridge:error`, as does any type
//! nobody knows (`agy-pocket/bridge/server.mjs` default branch).

use serde_json::{Value, json};

/// The reply to a message no handler took; `None` means "ignore it silently".
pub fn answer(kind: &str) -> Option<Value> {
    let error = |message: String| Some(json!({ "type": "bridge:error", "message": message }));
    match kind {
        // A message without a type is no request.
        "" => None,
        // Sent once per connection and when Look settings open: there is no Termux here.
        "termux:appearance_status" => Some(json!({
            "type": "termux:appearance_status", "supported": false, "isTermux": false, "applied": false,
            "syncPaused": false, "hasBackup": false, "backups": [], "font": false, "files": [],
        })),
        "termux:appearance_apply" | "termux:appearance_restore" => {
            error("Termux appearance requires the local Android Termux connection.".to_owned())
        }
        // The pairing code is compared in Acrux's own window; the bridge ignores a stray answer too.
        "pair:decide" => None,
        "pair:forget" => error("Pairing is answered on the host device.".to_owned()),
        "bridge:restart" | "bridge:run_setup" => error("Restart or set up Acrux on its host device.".to_owned()),
        "bridge:update_files" => error("Acrux has no bridge scripts to update.".to_owned()),
        other => error(format!("Unknown message type: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periodic_messages_do_not_error_and_unknown_ones_are_named() {
        assert_eq!(answer("termux:appearance_status").unwrap()["type"], "termux:appearance_status");
        assert!(answer("pair:decide").is_none() && answer("").is_none());
        let unknown = answer("nope:x").unwrap();
        assert_eq!((unknown["type"].as_str(), unknown["message"].as_str()), (Some("bridge:error"), Some("Unknown message type: nope:x")));
        assert_eq!(answer("bridge:restart").unwrap()["type"], "bridge:error");
    }
}
