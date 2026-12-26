//! Keep complete messages apart before the journal coalesces adjacent text chunks.
use std::io::{BufRead, BufReader};

use super::acp::AcpEvent;
use super::backend::BackendKind;
use super::state::{AppState, StreamItem};

// Kimi sends these whole status notices on the same ACP channel as token deltas.
const COMPACTING: &str = "Compacting conversation context…";
const BLOCKED: &str = "Compaction is blocked by the current turn; retry when the turn is idle.";
const COMPLETED: &str = "Compaction completed.\n- Messages compacted: ";

pub(super) fn live(state: &AppState, text: &mut String) {
    let Some(StreamItem::Assistant { markdown, streaming: true, .. }) = state.items.last() else {
        return;
    };
    match state.backend {
        BackendKind::Codex => separate(markdown, text),
        BackendKind::Kimi
            if (text == BLOCKED && markdown.ends_with(COMPACTING))
                || (text.starts_with(COMPLETED)
                    && (markdown.ends_with(COMPACTING) || markdown.ends_with(BLOCKED))) =>
        {
            separate(markdown, text);
        }
        _ => {}
    }
}

pub(super) fn separate(previous: &str, text: &mut String) {
    text.insert_str(0, gap(previous, text));
}

fn gap(previous: &str, text: &str) -> &'static str {
    if previous.is_empty() || text.is_empty() {
        return "";
    }
    let before = previous.bytes().rev().take_while(|b| matches!(b, b'\r' | b'\n'));
    let after = text.bytes().take_while(|b| matches!(b, b'\r' | b'\n'));
    match before.chain(after).filter(|b| *b == b'\n').take(2).count() {
        0 => "\n\n",
        1 => "\n",
        _ => "",
    }
}

type Saved = (AcpEvent, i64);

/// Only adjust the decoded copy. Old journal rows no longer contain the chunk boundaries.
pub(super) fn restore(backend: BackendKind, id: &str, events: &mut [Saved]) {
    match backend {
        BackendKind::Codex => {
            if let Some(path) = super::history::transcript_path(backend, id)
                && let Ok(file) = std::fs::File::open(path)
            {
                restore_codex(BufReader::new(file), events);
            }
        }
        BackendKind::Kimi => {
            for (event, _) in events {
                if let AcpEvent::AgentMessageChunk(text) = event
                    && let Some(rest) = text.strip_prefix(COMPACTING)
                {
                    if let Some(done) = rest.strip_prefix(BLOCKED) {
                        if done.is_empty() || done.starts_with(COMPLETED) {
                            let gap = if done.is_empty() { "" } else { "\n\n" };
                            *text = format!("{COMPACTING}\n\n{BLOCKED}{gap}{done}");
                        }
                    } else if rest.starts_with(COMPLETED) {
                        text.insert_str(COMPACTING.len(), "\n\n");
                    }
                }
            }
        }
        _ => {}
    }
}

#[derive(Default)]
struct Turn {
    text: String,
    boundaries: Vec<usize>,
}

/// Codex's completed items include displayed questions and notices absent from response_item.
/// Compare the entire assistant text of a turn, so edits or partial logs never require guessing.
fn restore_codex(reader: impl BufRead, events: &mut [Saved]) {
    let mut turns = std::collections::HashMap::<String, Turn>::new();
    for line in reader.lines().map_while(Result::ok) {
        if !line.contains("\"AgentMessage\"") {
            continue;
        }
        let Ok(row) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        let payload = &row["payload"];
        let item = &payload["item"];
        if row["type"] != "event_msg"
            || payload["type"] != "item_completed"
            || item["type"] != "AgentMessage"
        {
            continue;
        }
        let Some(id) = payload["turn_id"].as_str() else { continue };
        let Some(content) = item["content"].as_array() else { continue };
        let message: String = content.iter().filter_map(|part| part["text"].as_str()).collect();
        let (_, body) = super::title::strip_leading_tag(&message);
        let body = super::companion::strip(body);
        if body.is_empty() {
            continue;
        }
        let turn = turns.entry(id.to_owned()).or_default();
        turn.boundaries.push(turn.text.len());
        turn.text.push_str(&body);
    }

    for saved in events.split_mut(|(event, _)| matches!(event, AcpEvent::UserMessageChunk(_))) {
        let messages: Vec<_> = saved
            .iter_mut()
            .filter_map(|(event, _)| match event {
                AcpEvent::AgentMessageChunk(text) if !text.is_empty() => Some(text),
                _ => None,
            })
            .collect();
        let joined: String = messages.iter().map(|text| text.as_str()).collect();
        let mut matches = turns.values().filter(|turn| turn.text == joined);
        let Some(turn) = matches.next() else { continue };
        if matches.next().is_some() {
            continue;
        }
        let mut offset = 0;
        for text in messages {
            let end = offset + text.len();
            // A tool or thought may already have separated two messages in the journal.
            let first = turn.boundaries.partition_point(|&at| at <= offset);
            let last = turn.boundaries.partition_point(|&at| at < end);
            for &at in turn.boundaries[first..last].iter().rev() {
                let i = at - offset;
                text.insert_str(i, gap(&text[..i], &text[i..]));
            }
            offset = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::config::AppConfig;

    fn live_reply(backend: BackendKind, chunks: &[&str]) -> String {
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.backend = backend;
        for chunk in chunks {
            let mut text = chunk.to_string();
            live(&state, &mut text);
            state.handle_acp_event(AcpEvent::AgentMessageChunk(text));
        }
        let Some(StreamItem::Assistant { markdown, .. }) = state.items.last() else { panic!() };
        markdown.to_string()
    }

    #[test]
    fn separate_complete_messages_only() {
        let chunks = &["First.", "", "Next.\n", "Third.\n\n", "Last."];
        assert_eq!(live_reply(BackendKind::Codex, chunks), "First.\n\nNext.\n\nThird.\n\nLast.");
        for backend in
            [BackendKind::Kimi, BackendKind::Agy, BackendKind::Claude, BackendKind::Local]
        {
            assert_eq!(live_reply(backend, &["foo.", "Bar", "()"]), "foo.Bar()");
        }
    }

    fn saved(text: &str) -> Saved {
        (AcpEvent::AgentMessageChunk(text.into()), 123)
    }

    fn reply(event: &Saved) -> &str {
        let AcpEvent::AgentMessageChunk(text) = &event.0 else { panic!() };
        text
    }

    #[test]
    fn kimi_compaction_notices_match_on_restore_and_live() {
        let done = format!("{COMPLETED}20");
        let chunks = [COMPACTING, BLOCKED, &done];
        let mut events = [saved(&chunks.concat())];
        restore(BackendKind::Kimi, "kimi", &mut events);
        assert_eq!(reply(&events[0]), chunks.join("\n\n"));
        assert_eq!(reply(&events[0]), live_reply(BackendKind::Kimi, &chunks));
    }

    #[test]
    fn codex_import_preserves_fenced_code_and_starts_a_new_paragraph() {
        let input = [
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":"<conversation-title>Fix</conversation-title>\n\n```rust\nfoo.Bar();\n```"}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":"Done."}}"#,
        ].join("\n");
        let events = crate::orbit::history::load_from_reader(BackendKind::Codex, input.as_bytes());
        let mut state = AppState::new(".".into(), AppConfig::default());
        crate::orbit::history::apply(&mut state, events);
        let [StreamItem::Assistant { markdown, .. }] = state.items.as_slice() else { panic!() };
        assert_eq!(markdown.as_str(), "```rust\nfoo.Bar();\n```\n\nDone.");
    }

    fn completed(id: &str, text: &str) -> String {
        serde_json::json!({"type":"event_msg","payload":{"type":"item_completed","turn_id":id,
            "item":{"type":"AgentMessage","content":[{"type":"Text","text":text}]}}})
        .to_string()
    }

    #[test]
    fn restore_only_verified_interior_boundaries() {
        let log = [
            completed("a", "<conversation-title>Title</conversation-title>\n\nOne."),
            completed("a", "Two."),
            completed("a", "三"),
            completed("a", "Four."),
            completed("a", "Five."),
        ]
        .join("\n");
        let mut events = [
            saved("One.Two."),
            (AcpEvent::AgentThoughtChunk("thought".into()), 124),
            saved("三Four.Five."),
            (AcpEvent::UserMessageChunk("next".into()), 125),
            saved("One.Two."),
        ];
        restore_codex(log.as_bytes(), &mut events);
        assert_eq!(reply(&events[0]), "One.\n\nTwo.");
        assert_eq!(reply(&events[2]), "三\n\nFour.\n\nFive.");
        assert_eq!(reply(&events[4]), "One.Two.");
        assert_eq!(events[0].1, 123);
    }

    #[test]
    fn duplicate_or_missing_native_turns_are_left_alone() {
        let log =
            [completed("a", "Foo."), completed("a", "Bar"), completed("b", "Foo.Bar")].join("\n");
        let mut events = [saved("Foo.Bar")];
        for source in ["", "invalid", &log] {
            restore_codex(source.as_bytes(), &mut events);
            assert_eq!(reply(&events[0]), "Foo.Bar");
        }
    }
}
