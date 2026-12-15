//! Direct API chats (`orbit::direct_usage`): one call per recorded turn, grouped by chat.

use std::collections::HashMap;
use std::path::Path;

use super::{Call, ClaudeData, Provider, Recording};
use crate::orbit::direct_usage::{Turn, read};

pub(super) fn load(
    path: &Path,
    data: &mut ClaudeData,
    sessions: &mut HashMap<(Provider, String), u32>,
    models: &mut HashMap<String, u16>,
) {
    let chats = group_turns(read(path));
    let mut seen = std::collections::HashSet::new();
    for chat in chats {
        chat.insert(Provider::DirectApi, data, sessions, models, &mut seen);
    }
}

/// Preserve first-seen ordering for stable session indices, even when turns interleave.
fn group_turns(turns: Vec<Turn>) -> Vec<Recording> {
    let mut chats = Vec::new();
    let mut indices = HashMap::new();
    for Turn { time, provider, model, project, session, input_tokens, output_tokens } in turns {
        let index = *indices.entry(session).or_insert_with_key(|id| {
            let index = chats.len();
            chats.push(Recording {
                title: format!("Direct API · {provider}"),
                id: id.clone(),
                parent: None,
                project,
                subagent: false,
                calls: Vec::new(),
            });
            index
        });
        let call = Call { t: time, input: input_tokens, output: output_tokens, ..Call::default() };
        chats[index].calls.push((model, call));
    }
    chats
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaved_turns_keep_session_order_and_per_call_models() {
        let turn = |session: &str, model: &str| Turn {
            session: session.into(),
            model: model.into(),
            ..Default::default()
        };
        let chats = group_turns(vec![turn("z", "first"), turn("a", "second"), turn("z", "third")]);
        assert_eq!(chats.len(), 2);
        assert_eq!(chats[0].id, "z");
        assert_eq!(chats[1].id, "a");
        assert_eq!(chats[0].calls.len(), 2);
        assert_eq!(chats[0].calls[0].0, "first");
        assert_eq!(chats[0].calls[1].0, "third");
    }
}
