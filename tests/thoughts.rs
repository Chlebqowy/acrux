//! A turn shows all its thinking as one block, even when tool calls split it into pieces.

use acrux::orbit::config::AppConfig;
use acrux::orbit::state::{AppState, StreamItem};
use acrux::ui::conversation::{self, Kind, Part};

fn prompt(text: &str) -> StreamItem {
    StreamItem::User { text: text.to_owned(), timestamp: String::new(), delivered: true }
}

fn reply(thought: &str, seconds: Option<f32>, markdown: &str) -> StreamItem {
    StreamItem::Assistant {
        thought: thought.to_owned(),
        thought_expanded: false,
        thought_seconds: seconds,
        markdown: markdown.to_owned(),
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
        reply("check it", Some(4.0), "all good"),
        prompt("second"),
        reply("", None, "no thinking here"),
        prompt("third"),
        reply("only one", Some(0.5), "ok"),
    ];
    s
}

#[test]
fn one_thinking_part_per_turn_with_all_its_thinking() {
    let s = state();
    let thoughts: Vec<Part> = conversation::parts(&s).into_iter().filter(|p| p.kind == Kind::Thought).collect();
    assert_eq!(thoughts.iter().map(|p| p.item).collect::<Vec<_>>(), [1, 10]);
    assert_eq!(conversation::text(&s, thoughts[0]), "plan the work\n\nread the file\n\ncheck it");
    assert_eq!(s.turn_thought(1).1, Some(4.0));
    assert_eq!(s.turn_thought(10), ("only one".to_owned(), Some(0.5)));
}

#[test]
fn the_toggle_opens_the_latest_turns_block() {
    let mut s = state();
    s.items.truncate(7);
    assert_eq!(s.turn_thought_head(6), Some(1));
    s.toggle_last_thought();
    assert!(matches!(s.items[1], StreamItem::Assistant { thought_expanded: true, .. }));
    assert!(matches!(s.items[6], StreamItem::Assistant { thought_expanded: false, .. }));
}
