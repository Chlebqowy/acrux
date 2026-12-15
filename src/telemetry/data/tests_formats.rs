use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{Provider, load_sources};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("acrux-token-{}-{stamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn write(&self, name: &str, content: &str) {
        let file = self.0.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn codex_counts_cumulative_deltas_once_and_keeps_model_changes() {
    let dir = Fixture::new();
    let rollout = r#"{"type":"session_meta","payload":{"id":"codex-chat","cwd":"/work/project"}}
{"type":"turn_context","payload":{"model":"gpt-5.3-codex"}}
{"type":"event_msg","payload":{"type":"user_message","message":"Review changes"}}
{"timestamp":"2026-11-24T11:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"cached_input_tokens":70,"output_tokens":30,"reasoning_output_tokens":20}}}}
{"timestamp":"2026-11-24T11:00:01Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"cached_input_tokens":70,"output_tokens":30,"reasoning_output_tokens":20},"last_token_usage":{"input_tokens":100}}}}
{"type":"turn_context","payload":{"model":"unknown-model"}}
{"timestamp":"2026-11-24T11:00:02Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":160,"cached_input_tokens":100,"output_tokens":50,"reasoning_output_tokens":25}}}}
{"timestamp":"2026-11-24T11:00:03Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":20,"output_tokens":8},"last_token_usage":{"input_tokens":20,"output_tokens":8}}}}
{"type":"interrupted""#;
    dir.write("sessions/2026/rollout-1.jsonl", rollout);
    dir.write("archived_sessions/rollout-1.jsonl", rollout);
    dir.write("sessions/2026/rollout-0-child.jsonl", r#"{"type":"session_meta","payload":{"id":"codex-child","source":{"subagent":{"thread_spawn":{"parent_thread_id":"codex-chat"}}}}}
{"type":"turn_context","payload":{"model":"gpt-5.3-codex"}}
{"timestamp":"2026-11-24T11:00:04Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":12,"output_tokens":2}}}}"#);
    let data =
        load_sources(None, None, None, &[dir.0.join("sessions"), dir.0.join("archived_sessions")], None);
    assert_eq!(data.sessions.len(), 1);
    assert_eq!(data.sessions[0].provider, Provider::Codex);
    assert_eq!(data.sessions[0].title, "Review changes");
    assert_eq!(data.calls.len(), 4);
    let child = &data.agents[data.calls[3].agent as usize];
    assert!(child.sub);
    assert_eq!(child.session, 0);
    assert_eq!(data.calls[0].tokens(), [30, 0, 70, 30]);
    assert_eq!(data.calls[0].thinking, 20);
    assert!(data.calls[0].priced);
    assert_eq!(data.calls[1].tokens(), [30, 0, 30, 20]);
    assert!(!data.calls[1].priced);
    assert_eq!(data.calls[2].tokens(), [20, 0, 0, 8]);
    assert_eq!(data.bad_lines, 2);
}

#[test]
fn gemini_loads_legacy_and_append_only_records() {
    let dir = Fixture::new();
    dir.write("project/chats/session-legacy.json", r#"{
        "sessionId":"gemini-legacy","messages":[
          {"id":"prompt","type":"user","content":[{"text":"Find usage"}]},
          {"id":"response","type":"gemini","timestamp":"2026-11-24T11:00:00Z","model":"gemini-2.5-pro",
            "tokens":{"input":100,"output":20,"cached":70,"thoughts":10,"tool":15,"total":145}}
        ]
    }"#);
    dir.write("project/chats/session-new.jsonl", r#"{"sessionId":"gemini-new","projectHash":"project","kind":"subagent"}
{"id":"answer","type":"gemini","timestamp":"2026-11-24T11:03:00Z","model":"gemini-2.5-flash","tokens":{"input":40,"output":10}}
{"$set":{"summary":"review: usage parser"}}
{"id":"answer","type":"gemini","timestamp":"2026-11-24T11:03:00Z","model":"gemini-2.5-flash","tokens":{"input":45,"output":10}}
{"$patch":{"id":"answer","content":[{"text":"Updated display"}]}}"#);
    let data = load_sources(None, None, Some(&dir.0), &[], None);
    assert_eq!(data.sessions.len(), 2);
    assert_eq!(data.calls.len(), 2);
    assert_eq!(data.calls[0].tokens(), [45, 0, 70, 30]);
    assert_eq!(data.calls[0].thinking, 10);
    assert_eq!(data.calls[1].tokens(), [45, 0, 0, 10]);
    let agent = &data.agents[data.calls[1].agent as usize];
    assert!(agent.sub);
    assert_eq!(agent.category, "review");
    assert_eq!(data.project_of(agent), "project");
    assert_eq!(data.provider_of(agent), Provider::Gemini);
}

#[test]
fn missing_roots_are_empty_without_scan_errors() {
    let dir = Fixture::new();
    let missing = dir.0.join("missing");
    let data = load_sources(
        Some(&missing),
        Some(&missing),
        Some(&missing),
        std::slice::from_ref(&missing),
        Some(&missing),
    );
    assert!(data.calls.is_empty());
    assert_eq!(data.bad_files, 0);
    assert_eq!(data.bad_lines, 0);
}

#[test]
fn direct_api_turns_become_one_chat_per_session() {
    let dir = Fixture::new();
    dir.write(
        "direct-usage.jsonl",
        r#"{"time":1700000000,"provider":"claude","model":"claude-sonnet-4-5","project":"/work/acrux","session":"direct-claude-1","input_tokens":100,"output_tokens":20}
{"time":1700000060,"provider":"claude","model":"claude-sonnet-4-5","project":"/work/acrux","session":"direct-claude-1","input_tokens":150,"output_tokens":30}
{"time":1700000100,"provider":"kimi","model":"kimi-k3","project":"/work/other","session":"direct-kimi-2","input_tokens":5,"output_tokens":6}
broken"#,
    );
    let data = load_sources(None, None, None, &[], Some(&dir.0.join("direct-usage.jsonl")));
    assert_eq!(data.sessions.len(), 2);
    assert_eq!(data.calls.len(), 3);
    assert_eq!(data.calls[0].tokens(), [100, 0, 0, 20]);
    let agent = &data.agents[data.calls[2].agent as usize];
    assert_eq!(data.provider_of(agent), Provider::DirectApi);
    assert_eq!(data.project_of(agent), "/work/other");
}
