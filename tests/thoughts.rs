//! Consecutive thoughts separated only by tool calls combine into one thinking window, while
//! assistant reply text splits them so each thinking window sits between text with its own
//! non-stacking duration.

use std::time::{Duration, Instant};

use acrux::orbit::acp::protocol::ToolUpdatePayload;
use acrux::orbit::acp::{AcpEvent, ToolCallKind, ToolCallStatus};
use acrux::orbit::config::AppConfig;
use acrux::orbit::state::{AppState, StreamItem};
use acrux::ui::conversation::{self, Kind, Part};

fn prompt(text: &str) -> StreamItem {
    StreamItem::User { text: text.to_owned(), timestamp: String::new(), delivered: true }
}

fn reply(thought: &str, seconds: Option<f32>, markdown: &str) -> StreamItem {
    StreamItem::Assistant {
        thought: thought.to_owned().into(),
        thought_expanded: false,
        thought_seconds: seconds,
        markdown: markdown.to_owned().into(),
        streaming: false,
        elapsed_secs: None,
    }
}

fn tool() -> StreamItem {
    StreamItem::ToolInline { tool_call_id: "missing".to_owned() }
}

fn state() -> AppState {
    let mut s = AppState::new("/work".into(), AppConfig::default());
    s.items = vec![
        prompt("first"),
        reply("plan the work", Some(1.0), ""),
        tool(),
        reply("  read the file  ", Some(2.5), ""),
        tool(),
        reply("", None, "done"),
        reply("check it", Some(0.8), "all good"),
        prompt("second"),
        reply("", None, "no thinking here"),
        prompt("third"),
        reply("only one", Some(0.5), "ok"),
    ];
    s
}

#[test]
fn merges_thoughts_across_tools_but_splits_when_text_is_outputted() {
    let s = state();
    let list = conversation::parts(&s);
    let thoughts: Vec<Part> = list.iter().copied().filter(|p| p.kind == Kind::Thought).collect();
    assert_eq!(thoughts.iter().map(|p| p.item).collect::<Vec<_>>(), [1, 6, 10]);

    // Consecutive thoughts before "done" merge into one block (1.0 + 2.5 = 3.5s).
    assert_eq!(conversation::text(&s, thoughts[0]), "plan the work\n\nread the file");
    assert_eq!(s.thought_group(1).1, Some(3.5));

    // Text "done" splits the turn: the thinking after "done" is its own window with its own time.
    assert_eq!(conversation::text(&s, thoughts[1]), "check it");
    assert_eq!(s.thought_group(6).1, Some(0.8));

    // Reading order places the second thinking window between "done" and "all good".
    let first_turn: Vec<(usize, Kind)> = list.iter().take(5).map(|p| (p.item, p.kind)).collect();
    assert_eq!(
        first_turn,
        vec![
            (0, Kind::Prompt),
            (1, Kind::Thought),
            (5, Kind::Reply),
            (6, Kind::Thought),
            (6, Kind::Reply),
        ]
    );

    assert_eq!(s.thought_group(10), ("only one".to_owned(), Some(0.5)));
}

#[test]
fn the_toggle_opens_the_latest_thinking_window() {
    let mut s = state();
    s.items.truncate(7);
    assert_eq!(s.thought_group_head(3), Some(1));
    assert_eq!(s.thought_group_head(6), Some(6));

    // Latest thinking window is after "done" (item 6), not the earlier one (item 1).
    s.toggle_last_thought();
    assert!(matches!(s.items[1], StreamItem::Assistant { thought_expanded: false, .. }));
    assert!(matches!(s.items[6], StreamItem::Assistant { thought_expanded: true, .. }));

    // Without the post-text thinking window, toggling opens the combined pre-text window's head.
    s.items.truncate(4);
    s.toggle_last_thought();
    assert!(matches!(s.items[1], StreamItem::Assistant { thought_expanded: true, .. }));
    assert!(matches!(s.items[3], StreamItem::Assistant { thought_expanded: false, .. }));
}

#[test]
fn thought_after_text_starts_new_assistant_item_and_resets_timer() {
    let mut s = AppState::new("/work".into(), AppConfig::default());
    s.push_user_message("run".into());
    // Simulate a turn that has been running for 30s, with thought 1 taking 2s.
    let now = Instant::now();
    s.turn_started_at = now.checked_sub(Duration::from_secs(30));
    s.thought_started_at = now.checked_sub(Duration::from_secs(2));

    s.handle_acp_event(AcpEvent::AgentThoughtChunk("first thought".into()));
    s.handle_acp_event(AcpEvent::AgentMessageChunk("first reply".into()));

    // A second thought directly after text must not merge into the first Assistant item,
    // and its duration must reset instead of stacking onto the 30s turn time.
    s.thought_started_at = Instant::now().checked_sub(Duration::from_millis(500));
    s.handle_acp_event(AcpEvent::AgentThoughtChunk("second thought".into()));
    s.handle_acp_event(AcpEvent::AgentMessageChunk("second reply".into()));

    // A tool runs and completes, then a third thought starts fresh without stacking tool time.
    s.handle_acp_event(AcpEvent::ToolCall(ToolUpdatePayload {
        tool_call_id: "t1".into(),
        title: Some("Read file".into()),
        kind: Some(ToolCallKind::Read),
        status: Some(ToolCallStatus::InProgress),
        raw_input: None,
        raw_output: None,
        diff_preview: None,
        locations: Vec::new(),
        parent_id: None,
    }));
    assert!(s.thought_started_at.is_none());
    s.handle_acp_event(AcpEvent::ToolCallUpdate(ToolUpdatePayload {
        tool_call_id: "t1".into(),
        title: None,
        kind: None,
        status: Some(ToolCallStatus::Completed),
        raw_input: None,
        raw_output: None,
        diff_preview: None,
        locations: Vec::new(),
        parent_id: None,
    }));
    assert!(s.thought_started_at.is_some());
    s.thought_started_at = Instant::now().checked_sub(Duration::from_millis(700));
    s.handle_acp_event(AcpEvent::AgentThoughtChunk("third thought".into()));
    s.handle_acp_event(AcpEvent::AgentMessageChunk("third reply".into()));

    let parts = conversation::parts(&s);
    let thoughts: Vec<Part> = parts.iter().copied().filter(|p| p.kind == Kind::Thought).collect();
    assert_eq!(thoughts.len(), 3);

    let (t1, s1) = s.thought_group(thoughts[0].item);
    let (t2, s2) = s.thought_group(thoughts[1].item);
    let (t3, s3) = s.thought_group(thoughts[2].item);
    assert_eq!(t1, "first thought");
    assert_eq!(t2, "second thought");
    assert_eq!(t3, "third thought");
    assert!(s1.unwrap() >= 1.9 && s1.unwrap() < 5.0, "expected ~2s, got {s1:?}");
    assert!(s2.unwrap() >= 0.4 && s2.unwrap() < 3.0, "expected ~0.5s without stacking, got {s2:?}");
    assert!(s3.unwrap() >= 0.6 && s3.unwrap() < 3.0, "expected ~0.7s without stacking, got {s3:?}");
}
