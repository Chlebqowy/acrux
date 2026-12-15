//! `usage:analytics` of Orbit's bridge (`agy-pocket/bridge/telemetry.mjs`, `scanUsageAnalytics`):
//! every model call found in this computer's agent transcripts, for the phone's Usage screen.
//! Built on [`crate::telemetry::data`], the scan Acrux's own Usage tab runs.
//!
//! Shape: `{calls, files, badLines, badFiles}`, each call `{timestamp (seconds), provider,
//! project, sessionId, title, model, inputTokens, cacheWrite5mTokens, cacheWrite1hTokens,
//! cacheReadTokens, outputTokens, thinkingTokens, webSearches, fast}`. Optional extras
//! (categories, subagents, hourly data) are added in [`extras`], so older phones still work.

use serde_json::{Map, Value, json};

use crate::telemetry::data::{ClaudeData, Provider, load_default};

/// The reply for this computer's transcripts. Blocking (reads every transcript), so call it
/// from `spawn_blocking`.
pub fn reply() -> Value {
    report(&load_default())
}

fn report(data: &ClaudeData) -> Value {
    let mut calls: Vec<&_> = data.calls.iter().collect();
    calls.sort_by_key(|call| call.t);
    let calls: Vec<Value> = calls
        .into_iter()
        .filter_map(|call| {
            let agent = data.agents.get(call.agent as usize)?;
            let session = data.sessions.get(agent.session as usize)?;
            let provider = provider_name(session.provider)?;
            Some(json!({
                "timestamp": call.t,
                "provider": provider,
                "project": session.project,
                "sessionId": session.id,
                "title": session.title,
                "model": data.models.get(usize::from(call.model)).map_or("", String::as_str),
                "inputTokens": call.input,
                "cacheWrite5mTokens": call.write_5m,
                "cacheWrite1hTokens": call.write_1h,
                "cacheReadTokens": call.read,
                "outputTokens": call.output,
                "thinkingTokens": call.thinking,
                "webSearches": call.web_searches,
                "fast": call.fast,
            }))
        })
        .collect();
    let mut reply = Map::new();
    reply.insert("type".into(), json!("usage:analytics"));
    reply.insert("calls".into(), Value::Array(calls));
    reply.insert("files".into(), json!(data.files));
    reply.insert("badLines".into(), json!(data.bad_lines));
    reply.insert("badFiles".into(), json!(data.bad_files));
    extras(data, &mut reply);
    Value::Object(reply)
}

/// Fields beyond the committed shape (categories, subagents, hourly data) go here.
fn extras(_data: &ClaudeData, _reply: &mut Map<String, Value>) {}

/// The bridge's provider names; Direct API calls are Acrux's own and have none.
fn provider_name(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::Claude => Some("claude"),
        Provider::Agy => Some("agy"),
        Provider::Gemini => Some("gemini"),
        Provider::Codex => Some("codex"),
        Provider::DirectApi => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::data::{Agent, Call, Sess};

    #[test]
    fn calls_come_out_in_the_bridge_shape_sorted_by_time() {
        let agent = |session| Agent {
            id: "a".into(), sub: false, session, agent_type: String::new(), description: String::new(),
            category: String::new(), category_source: "agent type", depth: 0,
        };
        let sess = |provider| Sess { id: "s1".into(), project: "/work".into(), title: "T".into(), provider };
        let call = |t, agent| Call { t, agent, model: 0, input: 5, write_5m: 2, read: 7, output: 3, fast: true, ..Call::default() };
        let data = ClaudeData {
            calls: vec![call(20, 0), call(10, 0), call(15, 1)],
            agents: vec![agent(0), agent(1)],
            sessions: vec![sess(Provider::Claude), sess(Provider::DirectApi)],
            models: vec!["claude-x".into()],
            unpriced: Default::default(),
            files: 4,
            bad_lines: 1,
            bad_files: 0,
        };
        let out = report(&data);
        let calls = out["calls"].as_array().unwrap();
        assert_eq!(calls.iter().map(|c| c["timestamp"].as_i64().unwrap()).collect::<Vec<_>>(), [10, 20]);
        assert_eq!(calls[0]["provider"], "claude");
        assert_eq!(calls[0]["model"], "claude-x");
        assert_eq!((calls[0]["inputTokens"].as_u64(), calls[0]["cacheWrite5mTokens"].as_u64(), calls[0]["fast"].as_bool()), (Some(5), Some(2), Some(true)));
        assert_eq!((out["files"].as_u64(), out["badLines"].as_u64(), out["badFiles"].as_u64()), (Some(4), Some(1), Some(0)));
    }
}
