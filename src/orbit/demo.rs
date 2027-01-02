use crate::orbit::acp::{
    PermissionOption, PermissionRequest, PlanEntry, PlanStatus, RawDirection, RawLogEntry,
    SessionSummary, ToolCallKind, ToolCallStatus,
};
use crate::orbit::state::{AppState, ConnectionState, StreamItem, SubagentTask, ToolCallRecord};
use serde_json::json;
use std::time::Instant;
use crate::ui::tos::ApiProvider;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoScenario {
    Populated,
    Streaming,
    Permission,
    Question,
    Empty,
    Error,
    OutOfTokens,
    /// Driving a linked computer.
    Peer,
    /// Images in a prompt, in a reply and attached to the draft.
    Images,
}

impl DemoScenario {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "populated" => Some(Self::Populated),
            "streaming" => Some(Self::Streaming),
            "permission" => Some(Self::Permission),
            "question" => Some(Self::Question),
            "empty" => Some(Self::Empty),
            "error" => Some(Self::Error),
            "out-of-tokens" | "tokens" | "limit" => Some(Self::OutOfTokens),
            "peer" => Some(Self::Peer),
            "images" => Some(Self::Images),
            _ => None,
        }
    }
}

/// The canned demo data is Antigravity's: give another agent's demo its own name, modes and models.
pub fn show_as(state: &mut AppState, backend: crate::orbit::backend::BackendKind) {
    use crate::orbit::backend::{self, BackendKind};
    // A linked computer says what it runs.
    if state.remote_peer {
        return;
    }
    state.backend = backend;
    state.modes = crate::orbit::modes::modes_for(backend);
    state.current_mode = crate::orbit::modes::default_mode_for(backend).into();
    let models = match backend {
        BackendKind::Agy => return,
        BackendKind::Claude => backend::claude_default_models(),
        BackendKind::Codex => {
            state.models.clear();
            state.current_model = backend::CODEX_DEFAULT_MODEL.into();
            state.agent_name = backend.label().into();
            return;
        }
        BackendKind::Kimi => {
            state.models = ApiProvider::Kimi.preset_models().iter().map(|&(id, name)| crate::orbit::acp::ModelOption {
                id: id.to_owned(), name: name.to_owned(), description: "Direct API".to_owned(), ..Default::default()
            }).collect();
            state.current_model = ApiProvider::Kimi.default_model().to_owned();
            state.agent_name = backend.label().to_string();
            return;
        }
        BackendKind::Local => backend::local_default_models(),
    };
    if let Some(first) = models.first() {
        state.current_model = first.id.clone();
        state.models = models;
        state.agent_name = backend.label().to_string();
    }
}

pub fn apply_demo(state: &mut AppState, scenario: DemoScenario) {
    state.connection = ConnectionState::Connected;
    state.agent_name = "Antigravity ACP".to_string();
    state.agent_version = "1.5.16".to_string();
    state.session_id = Some("sess_01jb9k4m8x".to_string());
    state.cwd = r"C:\Users\Chlebqowy\Projects\agytui".to_string();
    state.workspaces = vec![
        r"C:\Users\Chlebqowy\Projects\agytui".to_string(),
        r"C:\Users\Chlebqowy\Projects\telemetry-ui".to_string(),
        r"C:\Users\Chlebqowy\Projects\stillwater".to_string(),
        r"C:\Users\Chlebqowy\Projects\BytebeatSynth".to_string(),
    ];
    state.sessions = vec![
        SessionSummary {
            backend: crate::orbit::backend::BackendKind::Claude,
            updated_ms: 2,
            id: "sess_01jb9k4m8x".to_string(),
            title: "ACP reconnect & border merge".to_string(),
            cwd: state.cwd.clone(),
            updated_at: "now".to_string(),
            pinned: false,
        },
        SessionSummary {
            backend: crate::orbit::backend::BackendKind::Codex,
            updated_ms: 1,
            id: "sess_01jb7p9w4c".to_string(),
            title: "Audit token telemetry parser".to_string(),
            cwd: r"C:\Users\Chlebqowy\Projects\telemetry-ui".to_string(),
            updated_at: "yesterday".to_string(),
            pinned: false,
        },
    ];

    state.acp_log.clear();
    state.acp_log.push_back(RawLogEntry {
        timestamp: "21:42:01.104".to_string(),
        direction: RawDirection::Tx,
        payload: r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1}}"#.to_string(),
    }.into());
    state.acp_log.push_back(RawLogEntry {
        timestamp: "21:42:01.219".to_string(),
        direction: RawDirection::Rx,
        payload: r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"Antigravity ACP Server","version":"1.5.16"}}}"#.to_string(),
    }.into());
    state.acp_log.push_back(RawLogEntry {
        timestamp: "21:42:01.224".to_string(),
        direction: RawDirection::Tx,
        payload: r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"C:\\Users\\Chlebqowy\\Projects\\agytui"}}"#.to_string(),
    }.into());

    state.items.clear();
    state.tools.clear();
    state.plan.clear();
    state.subagents.clear();
    state.pending_permission = None;
    state.error_banner = None;
    state.turn_active = false;
    state.fixed_turn_elapsed_secs = Some(0);
    state.reset_usage();
    state.max_tokens = 200_000;

    match scenario {
        DemoScenario::Peer => link_peer(state),
        DemoScenario::Images => show_images(state),
        DemoScenario::Empty => {
            if state.new_session_settings.is_none() {
                state.sessions.truncate(1);
            }
            state.used_tokens = 2_400;
        }
        DemoScenario::Error => {
            state.connection = ConnectionState::Error;
            state.error_banner = Some(
                "agy acp --stdio exited (code 1): language server failed to bind local pipe. Press Ctrl+P → Reconnect or run `agy --login`.".to_string(),
            );
            state.items.push(StreamItem::User {
                text: "Check why the language server pipe timed out on startup.".to_string(),
                timestamp: "21:41".to_string(),
                delivered: false,
            });
            state.items.push(StreamItem::SystemNote {
                text: "Connection lost before the agent finished responding. Your draft input is preserved below.".to_string(),
                is_error: true,
            });
            state.input_lines = vec!["Retry the health check with verbose ACP logging".to_string()];
            state.cursor_col = state.input_lines[0].chars().count();
            state.used_tokens = 14_200;
        }
        DemoScenario::OutOfTokens => {
            populate_conversation(state, false);
            state.backend = crate::orbit::backend::BackendKind::Claude;
            state.agent_name = "Claude Code".to_string();
            let now = crate::orbit::usage::now_ms();
            state.limits.claude = crate::orbit::usage::AgentLimits {
                pct_5h: Some(1.0),
                pct_7d: Some(0.45),
                exact: true,
                exact_5h: Some(true),
                exact_7d: Some(true),
                resets_5h_at: Some(now + 2.0 * 3_600_000.0 + 15.0 * 60_000.0),
                resets_7d_at: Some(now + 3.0 * 86_400_000.0),
                limit_hit: true,
                limit_resets_at: Some(now + 2.0 * 3_600_000.0 + 15.0 * 60_000.0),
                limit_message: Some("Claude usage limit reached".to_string()),
                ..Default::default()
            };
        }
        DemoScenario::Populated => {
            populate_conversation(state, false);
        }
        DemoScenario::Streaming => {
            populate_conversation(state, true);
        }
        DemoScenario::Question => {
            populate_conversation(state, true);
            state.pending_permission = Some(PermissionRequest {
                card_id: PermissionRequest::next_card_id(),
                rpc_id: json!(43),
                session_id: "sess_01jb9k4m8x".to_string(),
                tool_call_id: "AskUserQuestion".to_string(),
                title: "AskUserQuestion".to_string(),
                kind: ToolCallKind::Other,
                summary: "AskUserQuestion".to_string(),
                raw_input: json!({ "questions": [
                    { "question": "Which storage engine should the collector use?", "header": "Storage", "options": [
                        { "label": "SQLite", "description": "One file, no server" },
                        { "label": "Postgres", "description": "Needs a running server" }
                    ]},
                    { "question": "Which checks should run after the change?", "header": "Checks", "multiSelect": true, "options": [
                        { "label": "Tests" }, { "label": "Clippy" }
                    ]}
                ]})
                .to_string(),
                options: Vec::new(),
            });
        }
        DemoScenario::Permission => {
            populate_conversation(state, true);
            state.pending_permission = Some(PermissionRequest {
                card_id: PermissionRequest::next_card_id(),
                rpc_id: json!(42),
                session_id: "sess_01jb9k4m8x".to_string(),
                tool_call_id: "tc_3".to_string(),
                title: "run_command".to_string(),
                kind: ToolCallKind::Execute,
                summary: "cargo test --workspace -- --nocapture".to_string(),
                raw_input: r#"{"CommandLine":"cargo test --workspace -- --nocapture","Cwd":"C:\\Users\\Chlebqowy\\Projects\\agytui"}"#.to_string(),
                options: vec![
                    PermissionOption {
                        option_id: "allow_once".to_string(),
                        name: "Allow once".to_string(),
                        kind: "allow_once".to_string(),
                    },
                    PermissionOption {
                        option_id: "allow_always".to_string(),
                        name: "Always allow".to_string(),
                        kind: "allow_always".to_string(),
                    },
                    PermissionOption {
                        option_id: "reject_once".to_string(),
                        name: "Deny".to_string(),
                        kind: "reject_once".to_string(),
                    },
                ],
            });
        }
    }
}

fn show_images(state: &mut AppState) {
    state.used_tokens = 9_800;
    for (text, markdown) in [
        (
            "Make the sky warmer, like this photo.\n\n![tall photo.jpg](</demo/tall photo.jpg>)",
            "Here is the new sky:\n\n![Sunset over the lake](out/sunset.png)\n\nThe horizon is 12% warmer and the sun a little larger.",
        ),
        (
            "![sketch.png](/demo/sketch.png)\n![missing.png](/demo/missing.png)",
            "The sketch is clear. I couldn't find the second one:\n\n![Second sketch](/demo/missing.png)\n\nThis one is still on its way:\n\n![Draft](/demo/loading.png)",
        ),
    ] {
        state.items.push(StreamItem::User { text: text.to_owned(), timestamp: "21:40".to_owned(), delivered: true });
        state.items.push(StreamItem::Assistant {
            thought: String::new().into(),
            thought_expanded: false,
            thought_seconds: None,
            markdown: markdown.to_owned().into(),
            streaming: false,
            elapsed_secs: Some(8.0),
        });
    }
}

fn populate_conversation(state: &mut AppState, streaming: bool) {
    state.used_tokens = 74_800;
    state.max_tokens = 200_000;
    state.input_tokens = 62_400;
    state.output_tokens = 12_400;
    state.cached_tokens = 38_200;
    state.turn_count = 4;
    state.cost_usd = Some(0.18);
    state.tokens_per_sec = Some(42.1);
    state.usage_exact = true;
    let now = crate::orbit::usage::now_ms();
    state.limits.agy = crate::orbit::usage::AgentLimits {
        pct_5h: Some(0.14),
        pct_7d: Some(0.52),
        tokens_5h: 2_100_000,
        tokens_7d: 9_000_000,
        exact: true,
        exact_5h: Some(true),
        exact_7d: Some(true),
        resets_5h_at: Some(now + 3.0 * 3_600_000.0 + 40.0 * 60_000.0),
        resets_7d_at: Some(now + 4.0 * 86_400_000.0),
        ..Default::default()
    };
    state.limits.claude = crate::orbit::usage::AgentLimits {
        pct_5h: Some(0.92),
        pct_7d: Some(0.64),
        tokens_5h: 17_088_000,
        tokens_7d: 125_000_000,
        exact: true,
        exact_5h: Some(true),
        exact_7d: Some(true),
        resets_5h_at: Some(now + 1.0 * 3_600_000.0 + 20.0 * 60_000.0),
        resets_7d_at: Some(now + 2.0 * 86_400_000.0),
        ..Default::default()
    };
    state.limits.codex = crate::orbit::usage::AgentLimits {
        pct_5h: Some(0.28),
        pct_7d: Some(0.19),
        exact: true,
        exact_5h: Some(true),
        exact_7d: Some(true),
        resets_5h_at: Some(now + 4.0 * 3_600_000.0),
        resets_7d_at: Some(now + 5.0 * 86_400_000.0),
        ..Default::default()
    };
    state.remote_url = Some("https://192.168.1.42:8787".to_string());
    state.remote_link = Some(crate::orbit::remote::invitation_link(
        "https://192.168.1.42:8787", &"cd".repeat(32), &"ab".repeat(32), "workstation"));
    state.remote_clients = 1;
    state.fixed_turn_elapsed_secs = Some(if streaming { 14 } else { 9 });
    state.turn_active = streaming;
    state.tick = 4;

    state.plan = vec![
        PlanEntry {
            content: "Inspect ACP stdio handshake".to_string(),
            status: PlanStatus::Completed,
        },
        PlanEntry {
            content: "Collapse touching pane dividers".to_string(),
            status: PlanStatus::Completed,
        },
        PlanEntry {
            content: "Add streaming diff preview".to_string(),
            status: if streaming {
                PlanStatus::InProgress
            } else {
                PlanStatus::Completed
            },
        },
        PlanEntry {
            content: "Verify Dark and Light snapshots".to_string(),
            status: if streaming {
                PlanStatus::Pending
            } else {
                PlanStatus::Completed
            },
        },
    ];

    state.tools = vec![
        ToolCallRecord {
            id: "tc_1".to_string(),
            title: "read_file".to_string(),
            kind: ToolCallKind::Read,
            status: ToolCallStatus::Completed,
            raw_input: r#"{"Path":"src/acp/client.rs","StartLine":1,"EndLine":140}"#.to_string(),
            raw_output: "Read 140 lines (4.8 KB)".to_string(),
            diff_preview: None,
            locations: vec!["src/acp/client.rs:1".to_string()],
            parent_id: None,
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: Some(38),
            expanded: false,
        },
        ToolCallRecord {
            id: "tc_2".to_string(),
            title: "edit_file".to_string(),
            kind: ToolCallKind::Edit,
            status: ToolCallStatus::Completed,
            raw_input: r#"{"Path":"src/ui/mod.rs"}"#.to_string(),
            raw_output: "Updated 14 lines in src/ui/mod.rs".to_string(),
            diff_preview: Some(
                "--- src/ui/mod.rs\n+++ src/ui/mod.rs\n-Block::bordered()\n+Block::default().borders(Borders::LEFT).merge_borders(MergeStrategy::Exact)".to_string(),
            ),
            locations: vec!["src/ui/mod.rs:48".to_string()],
            parent_id: None,
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: Some(112),
            expanded: true,
        },
    ];

    if streaming {
        state.tools.push(ToolCallRecord {
            id: "tc_3".to_string(),
            title: "run_command".to_string(),
            kind: ToolCallKind::Execute,
            status: ToolCallStatus::InProgress,
            raw_input: r#"{"CommandLine":"cargo test --workspace"}"#.to_string(),
            raw_output: "Compiling agytui v0.1.0...\nrunning 6 tests".to_string(),
            diff_preview: None,
            locations: vec![],
            parent_id: None,
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: Some(1420),
            expanded: false,
        });
        state.subagents = vec![SubagentTask {
            name: "research".to_string(),
            role: "ACP schema audit".to_string(),
            status: ToolCallStatus::InProgress,
            elapsed_label: "3.4s".to_string(),
        }];
    } else {
        state.tools.push(ToolCallRecord {
            id: "tc_3".to_string(),
            title: "run_command".to_string(),
            kind: ToolCallKind::Execute,
            status: ToolCallStatus::Completed,
            raw_input: r#"{"CommandLine":"cargo test --lib"}"#.to_string(),
            raw_output: "test result: ok. 6 passed; 0 failed".to_string(),
            diff_preview: None,
            locations: vec![],
            parent_id: None,
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: Some(1840),
            expanded: false,
        });
    }
    // A sub-agent (Claude Code's Task) with its own nested tool calls.
    let agent_status = if streaming { ToolCallStatus::InProgress } else { ToolCallStatus::Completed };
    let sub_tool = |id: &str, title: &str, kind: ToolCallKind, status: ToolCallStatus, parent: Option<&str>| ToolCallRecord {
        id: id.to_string(),
        title: title.to_string(),
        kind,
        status,
        raw_input: String::new(),
        raw_output: String::new(),
        diff_preview: None,
        locations: vec![],
        parent_id: parent.map(ToString::to_string),
        agent_text: None,
        started_at: Instant::now(),
        duration_ms: Some(860),
        expanded: false,
    };
    let mut agent = sub_tool("tc_4", "Sub-agent (Explore): audit ACP schema", ToolCallKind::Agent, agent_status, None);
    agent.agent_text = Some("Every session/update variant is handled; `subagent_message` is new and only nests text.".to_string());
    state.tools.push(agent);
    state.tools.push(sub_tool("tc_4a", "Grep sessionUpdate", ToolCallKind::Search, ToolCallStatus::Completed, Some("tc_4")));
    state.tools.push(sub_tool("tc_4b", "Read src/acp/protocol.rs", ToolCallKind::Read, agent_status, Some("tc_4")));
    state.inspector_tool_index = 1;

    state.items.push(StreamItem::User {
        text: "Refactor the three-region layout so adjacent panes never render double borders, and verify contrast in both Dark and paper-slate Light modes.".to_string(),
        timestamp: "21:42".to_string(),
        delivered: true,
    });

    state.items.push(StreamItem::ToolInline {
        tool_call_id: "tc_1".to_string(),
    });
    state.items.push(StreamItem::ToolInline {
        tool_call_id: "tc_2".to_string(),
    });
    for id in ["tc_4", "tc_4a", "tc_4b"] {
        state.items.push(StreamItem::ToolInline { tool_call_id: id.to_string() });
    }

    let assistant_md = if streaming {
        "I've replaced the 4-sided pane boxes with single-edge hairline dividers (`Borders::RIGHT` on the sidebar, `Borders::LEFT` on the inspector) and subtle surface contrast.\n\n```rust\nlet inspector_block = Block::default()\n    .borders(Borders::LEFT)\n    .border_style(Style::default().fg(theme.border))\n    .style(Style::default().bg(theme.surface));\n```\n\nRunning the contrast and layout snapshot tests now to confirm zero border collisions across narrow and wide terminals"
    } else {
        "Replaced the 4-sided pane boxes with single-edge hairline dividers and subtle surface elevation so adjacent regions never produce double vertical or horizontal border lines.\n\n- **Sidebar & Inspector** use `theme.surface` with a single inner edge divider.\n- **Center stream** stays on `theme.bg` with a centered ~78ch readable column.\n- **Contrast checks** pass WCAG AA (≥ 4.5:1) for all text and semantic roles in both Dark and paper-slate Light modes.\n\n```rust\nlet divider = Block::default()\n    .borders(Borders::LEFT)\n    .border_style(Style::default().fg(theme.border))\n    .style(Style::default().bg(theme.surface));\n```"
    };

    state.items.push(StreamItem::Assistant {
        thought: "Checking src/ui/mod.rs for any overlapping Block::bordered() calls. Using Borders::RIGHT on left sidebar and Borders::LEFT on right inspector keeps a single crisp 1-cell divider while letting surface contrast define each region.".to_string().into(),
        thought_expanded: false,
        thought_seconds: Some(1.6),
        markdown: assistant_md.to_string().into(),
        streaming,
        elapsed_secs: if streaming { None } else { Some(8.4) },
    });

    if streaming {
        state.items.push(StreamItem::ToolInline {
            tool_call_id: "tc_3".to_string(),
        });
    }
}

/// A `bridge:hello` from an Orbit bridge, decoded like a real one.
fn link_peer(state: &mut AppState) {
    state.remote_peer = true;
    state.peer_url = "https://192.168.1.57:8787".to_string();
    let mut link = crate::orbit::remote::link::PeerLink::demo(&state.peer_url);
    link.name = "studio-linux".to_string();
    state.peer_link = Some(link);
    state.session_id = None;
    state.sessions.clear();
    let hello = json!({
        "type": "bridge:hello",
        "host": "studio-linux",
        "agyAvailable": true, "claudeAvailable": true, "codexAvailable": false, "localAvailable": false,
        "workspaceRoot": "/home/sam/projects",
        "availableModelsByBackend": { "claude": [
            { "id": "claude-opus-5-6", "name": "Opus 5.6", "efforts": ["low", "medium", "high", "xhigh", "max"] },
            { "id": "claude-sonnet-5-6", "name": "Sonnet 5.6", "efforts": ["low", "medium", "high"] },
        ] },
        "sessions": [{
            "id": "peer-weather", "backend": "claude", "title": "Calibrate the rain gauge",
            "cwd": "/home/sam/projects/weather-station", "mode": "plan", "model": "claude-opus-5-6",
            "effort": "xhigh", "updatedAt": 1
        }]
    });
    crate::orbit::remote::replay_bridge_message(state, &hello);
    populate_conversation(state, false);
    state.limits = Default::default();
    for message in [
        json!({ "type": "usage:limits", "limits": { "claude": { "pct5h": 0.37, "pct7d": 0.64, "exact": true } } }),
        json!({ "type": "bridge:versions", "versionInfo": { "bridgeVersion": "0.9.4", "bridgeCompat": crate::PEER_COMPAT,
            "agents": { "agy": { "version": "1.4.2" }, "claude": { "version": "2.1.80" } } } }),
        json!({ "type": "session:usage", "sessionId": "peer-weather",
            "usage": { "inputTokens": 18200, "outputTokens": 4100, "contextTokens": 41000, "tokensPerSec": 57.3 } }),
        json!({ "type": "acp:queue", "sessionId": "peer-weather",
            "queued": ["Then log the readings to CSV"], "queuedEditIds": ["q_1"] }),
    ] {
        crate::orbit::remote::replay_bridge_message(state, &message);
    }
}
