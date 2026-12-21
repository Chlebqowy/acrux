//! Claude Code and Antigravity (`agy` / Gemini) token usage from local transcripts.
//!
//! Claude Code layout (`~/.claude/projects`): `<project>/<session>.jsonl` is a main conversation;
//! `<project>/<session>/subagents/agent-<id>.jsonl` (+ `.meta.json` with agentType / description /
//! spawnDepth) is a subagent spawned from that session. Every API response is an `assistant` line
//! with `message.usage`; one response is split over several lines (one per content block) that
//! repeat the same usage, so calls are deduped by `message.id`. Resumed sessions copy old lines
//! too; the dedupe and the line's own `sessionId` handle that.
//!
//! Antigravity CLI (`agy`) layout (`~/.gemini/antigravity-cli/brain`):
//! `<conversation-id>/.system_generated/logs/transcript.jsonl` contains `PLANNER_RESPONSE` lines
//! with `model`, `input_tokens` (non-cached), `cache_read_tokens`, and `output_tokens`. Subagents
//! are separate conversation folders linked via `invoke_subagent` tool calls and their returned
//! conversation IDs.

use serde::Deserialize;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use chrono::DateTime;

pub(crate) mod codex;
mod direct;
mod gemini;
#[cfg(test)]
mod tests_formats;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Provider {
    Claude,
    Agy,
    Gemini,
    Codex,
    DirectApi,
}

impl Provider {
    pub const LIST: [Self; 5] = [Self::Claude, Self::Agy, Self::Gemini, Self::Codex, Self::DirectApi];

    pub fn label(self) -> &'static str {
        match self {
            Provider::Claude => "Claude Code",
            Provider::Agy => "Antigravity",
            Provider::Gemini => "Gemini CLI",
            Provider::Codex => "Codex",
            Provider::DirectApi => "Direct API",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Provider::Claude => "Claude",
            Provider::Agy => "Antigravity",
            Provider::Gemini => "Gemini CLI",
            Provider::Codex => "Codex",
            Provider::DirectApi => "Direct API",
        }
    }

    pub fn resume_command(self, session_id: &str) -> String {
        match self {
            Provider::Claude => format!("claude --resume {session_id}"),
            Provider::Agy => format!("agy --resume {session_id}"),
            Provider::Gemini => format!("gemini --resume {session_id}"),
            Provider::Codex => format!("codex resume {session_id}"),
            // Resumed in Acrux's chat, not from a shell.
            Provider::DirectApi => String::new(),
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub write_5m: f64,
    pub write_1h: f64,
    pub read: f64,
}

/// Estimated first-party API list prices, USD per million tokens.
pub fn price(model: &str, prompt_tokens: u64) -> Option<Price> {
    let m = model
        .trim_start_matches("anthropic.")
        .trim_start_matches("google.")
        .trim_start_matches("models/");
    let p = |input, output, write_5m, write_1h, read| {
        Some(Price { input, output, write_5m, write_1h, read })
    };
    let g = |input, output, read| p(input, output, 0.0, 0.0, read);
    let has = |prefix: &str| m.starts_with(prefix);
    // Claude models
    if has("claude-opus-5-6") || has("claude-opus-5-5") {
        p(4.0, 20.0, 5.0, 8.0, 0.20)
    } else if has("claude-fable-5-2") || has("claude-mythos-5-2") {
        p(8.0, 40.0, 10.0, 16.0, 0.20)
    } else if has("claude-fable-5-1") || has("claude-mythos-5-1") {
        p(10.0, 50.0, 12.5, 20.0, 0.25)
    } else if has("claude-fable-5") || has("claude-mythos-5") {
        p(10.0, 50.0, 12.5, 20.0, 1.0)
    } else if has("claude-sonnet-5-6") || has("claude-sonnet-5-5") {
        p(2.0, 10.0, 2.5, 4.0, 0.10)
    } else if has("claude-sonnet-5") {
        p(2.0, 10.0, 2.5, 4.0, 0.20)
    } else if has("claude-haiku-5-5") {
        if prompt_tokens > 100_000 {
            p(0.50, 2.50, 0.625, 1.0, 0.05)
        } else {
            p(0.10, 0.50, 0.125, 0.20, 0.01)
        }
    } else if has("claude-opus-5")
        || has("claude-opus-4-8")
        || has("claude-opus-4-7")
        || has("claude-opus-4-6")
    {
        p(5.0, 25.0, 6.25, 10.0, 0.50)
    } else if has("claude-sonnet-4-6") {
        p(3.0, 15.0, 3.75, 6.0, 0.30)
    } else if has("claude-haiku-4-5") {
        p(1.0, 5.0, 1.25, 2.0, 0.10)
    // OpenAI standard text rates. Log entries with unknown model IDs remain unpriced.
    } else if matches!(m, "gpt-5.2" | "gpt-5.2-codex" | "gpt-5.3-codex") {
        g(1.75, 14.0, 0.175)
    } else if matches!(
        m,
        "gpt-5" | "gpt-5-codex" | "gpt-5.1" | "gpt-5.1-codex" | "gpt-5.1-codex-max"
    ) {
        g(1.25, 10.0, 0.125)
    } else if matches!(m, "gpt-5.4" | "gpt-5.4-2026-03-05") && prompt_tokens > 272_000 {
        g(5.0, 22.50, 0.50)
    } else if matches!(m, "gpt-5.4" | "gpt-5.4-2026-03-05" | "gpt-5.6-sol") {
        g(2.50, 15.0, 0.25)
    // Gemini models
    } else if has("gemini-4-carbon") || has("gemini-4-argon") {
        g(2.0, 10.0, 0.10)
    } else if has("gemini-4-neon") {
        g(3.0, 15.0, 0.15)
    } else if has("gemini-4-hydrogen") || has("gemini-helium") {
        g(1.5, 7.5, 0.075)
    } else if has("gemini-3.8-flash")
        || has("gemini-3-8-flash")
        || has("gemini-3.7-flash")
        || has("gemini-3-7-flash")
    {
        g(0.75, 3.75, 0.075)
    } else if has("gemini-3.5-flash-lite") || has("gemini-3-5-flash-lite") {
        g(0.30, 2.50, 0.03)
    } else if has("gemini-3.1-flash-lite") || has("gemini-3-1-flash-lite") {
        g(0.25, 1.50, 0.025)
    } else if has("gemini-3.1-pro")
        || has("gemini-3-1-pro")
        || has("gemini-3.0-pro")
        || has("gemini-3-pro")
    {
        if prompt_tokens > 200_000 { g(4.0, 18.0, 0.40) } else { g(2.0, 12.0, 0.20) }
    } else if has("gemini-3.0-flash") || has("gemini-3-flash") {
        g(0.50, 3.0, 0.05)
    } else if has("gemini-2.5-pro") {
        if prompt_tokens > 200_000 { g(2.50, 15.0, 0.625) } else { g(1.25, 10.0, 0.3125) }
    } else if has("gemini-2.5-flash-lite") {
        g(0.10, 0.40, 0.025)
    } else if has("gemini-2.5-flash") {
        g(0.30, 2.50, 0.075)
    } else if has("gemini-2.0-flash-lite") {
        g(0.075, 0.30, 0.01875)
    } else if has("gemini-2.0-flash") {
        g(0.10, 0.40, 0.025)
    } else {
        None
    }
}

/// Token types, in the fixed colour order the charts use.
pub const TOKEN_KINDS: [&str; 4] = ["Input", "Cache write", "Cache read", "Output"];

#[derive(Clone, Copy, Default, Debug)]
pub struct Call {
    pub t: i64,
    pub agent: u32,
    pub model: u16,
    pub input: u64,
    pub write_5m: u64,
    pub write_1h: u64,
    pub read: u64,
    pub output: u64,
    pub thinking: u64,
    pub web_searches: u32,
    pub fast: bool,
    pub priced: bool,
    /// USD by token kind: input, cache write, cache read, output.
    pub cost: [f64; 4],
}

impl Call {
    pub fn tokens(&self) -> [u64; 4] {
        [self.input, self.write_5m.saturating_add(self.write_1h), self.read, self.output]
    }
    pub fn total_cost(&self) -> f64 {
        self.cost.iter().sum()
    }
    /// All prompt tokens, cached or not: what the call put in the context window.
    pub fn prompt(&self) -> u64 {
        self.input
            .saturating_add(self.write_5m)
            .saturating_add(self.write_1h)
            .saturating_add(self.read)
    }
    pub fn price_it(&mut self, model: &str) {
        match price(model, self.prompt()) {
            Some(p) => {
                let mult = if self.fast { 2.0 } else { 1.0 } / 1e6;
                self.cost = [
                    self.input as f64 * p.input * mult,
                    (self.write_5m as f64 * p.write_5m + self.write_1h as f64 * p.write_1h) * mult,
                    self.read as f64 * p.read * mult,
                    self.output as f64 * p.output * mult,
                ];
                self.priced = true;
            }
            None => {
                self.cost = [0.0; 4];
                self.priced = false;
            }
        }
    }
}

pub struct Agent {
    /// Session id for the main thread, agent id for a subagent.
    pub id: String,
    pub sub: bool,
    pub session: u32,
    pub agent_type: String,
    pub description: String,
    pub category: String,
    /// "tag" (description prefix), "keyword" (first word) or "agent type".
    pub category_source: &'static str,
    pub depth: u32,
}

pub struct Sess {
    pub id: String,
    pub project: String,
    pub title: String,
    pub provider: Provider,
}

pub struct ClaudeData {
    pub calls: Vec<Call>,
    pub agents: Vec<Agent>,
    pub sessions: Vec<Sess>,
    pub models: Vec<String>,
    pub unpriced: BTreeSet<String>,
    pub files: usize,
    pub bad_lines: usize,
    pub bad_files: usize,
}

impl ClaudeData {
    pub fn project_of(&self, a: &Agent) -> &str {
        &self.sessions[a.session as usize].project
    }
    pub fn provider_of(&self, a: &Agent) -> Provider {
        self.sessions[a.session as usize].provider
    }
    pub fn session_label(&self, a: &Agent) -> String {
        let s = &self.sessions[a.session as usize];
        let short: String = s.id.chars().take(8).collect();
        if s.title.is_empty() { format!("({short})") } else { format!("{} ({short})", s.title) }
    }
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    ty: Option<String>,
    timestamp: Option<String>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
    cwd: Option<String>,
    message: Option<Msg>,
    #[serde(rename = "aiTitle")]
    ai_title: Option<String>,
    #[serde(rename = "agentName")]
    agent_name: Option<String>,
}

#[derive(Deserialize)]
struct Msg {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
}

/// `message.usage` of a Claude response.
#[derive(Deserialize)]
pub struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation: Option<CacheCreation>,
    output_tokens_details: Option<OutputDetails>,
    speed: Option<String>,
    server_tool_use: Option<ServerTools>,
}

impl Usage {
    /// The counts as a [`Call`], without time, agent, model and price.
    pub fn call(&self) -> Call {
        let total_write = self.cache_creation_input_tokens.unwrap_or(0);
        let (write_5m, write_1h) = match &self.cache_creation {
            Some(c)
                if c.ephemeral_5m_input_tokens.is_some()
                    || c.ephemeral_1h_input_tokens.is_some() =>
            {
                (
                    c.ephemeral_5m_input_tokens.unwrap_or(0),
                    c.ephemeral_1h_input_tokens.unwrap_or(0),
                )
            }
            _ => (total_write, 0),
        };
        let thinking = self.output_tokens_details.as_ref().and_then(|o| o.thinking_tokens);
        let searches = self.server_tool_use.as_ref().and_then(|s| s.web_search_requests);
        Call {
            input: self.input_tokens.unwrap_or(0),
            write_5m,
            write_1h,
            read: self.cache_read_input_tokens.unwrap_or(0),
            output: self.output_tokens.unwrap_or(0),
            thinking: thinking.unwrap_or(0),
            web_searches: searches.unwrap_or(0) as u32,
            fast: self.speed.as_deref() == Some("fast"),
            ..Default::default()
        }
    }
}

#[derive(Deserialize)]
struct CacheCreation {
    ephemeral_5m_input_tokens: Option<u64>,
    ephemeral_1h_input_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct OutputDetails {
    thinking_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct ServerTools {
    web_search_requests: Option<u64>,
}

#[derive(Deserialize, Default)]
struct Meta {
    #[serde(rename = "agentType")]
    agent_type: Option<String>,
    description: Option<String>,
    #[serde(rename = "spawnDepth")]
    spawn_depth: Option<u32>,
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

pub fn default_root() -> PathBuf {
    home_dir().join(".claude").join("projects")
}

pub fn default_agy_root() -> PathBuf {
    home_dir().join(".gemini").join("antigravity-cli").join("brain")
}

fn collect_claude(dir: &Path, mains: &mut Vec<PathBuf>, subs: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let p = e.path();
        if kind.is_dir() {
            if p.file_name()
                .is_some_and(|n| n == "tool-results" || n == "memory" || n == ".system_generated")
            {
                continue;
            }
            collect_claude(&p, mains, subs);
        } else if kind.is_file() && p.extension().is_some_and(|x| x == "jsonl") {
            let in_subagents =
                p.parent().and_then(Path::file_name).is_some_and(|n| n == "subagents");
            if in_subagents { subs.push(p) } else { mains.push(p) }
        }
    }
}

/// Collect Antigravity CLI (`agy`) transcripts under `dir`.
/// Supports passing `~/.gemini/antigravity-cli/brain`, `~/.gemini/antigravity-cli`,
/// or a single conversation folder directly.
fn collect_agy(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let direct = dir.join(".system_generated").join("logs").join("transcript.jsonl");
    if direct.is_file() {
        let id = dir.file_name().and_then(|s| s.to_str()).unwrap_or("agy").to_string();
        out.push((id, direct));
        return out;
    }
    let brain = if dir.join("brain").is_dir() { dir.join("brain") } else { dir.to_path_buf() };
    let Ok(rd) = std::fs::read_dir(&brain) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let transcript = p.join(".system_generated").join("logs").join("transcript.jsonl");
        if transcript.is_file() {
            let id = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
            if !id.is_empty() {
                out.push((id, transcript));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Category for a subagent: an explicit "tag: ..." / "[tag] ..." prefix on its description,
/// else a keyword from the description's first word, else its agent type.
pub fn categorize(description: &str, agent_type: &str) -> (String, &'static str) {
    let d = description.trim();
    let valid = |c: &str| {
        let c = c.trim();
        !c.is_empty()
            && c.len() <= 24
            && c.split_whitespace().count() <= 2
            && c.chars()
                .all(|ch| ch.is_alphanumeric() || ch == ' ' || ch == '-' || ch == '_' || ch == '/')
    };
    if let Some(rest) = d.strip_prefix('[')
        && let Some((c, _)) = rest.split_once(']')
        && valid(c)
    {
        return (c.trim().to_lowercase(), "tag");
    }
    if let Some((c, rest)) = d.split_once(':')
        && valid(c)
        && !rest.trim().is_empty()
    {
        return (c.trim().to_lowercase(), "tag");
    }
    let first = d
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    let cat = match first.as_str() {
        "review" | "reviews" | "audit" | "critique" | "assess" | "evaluate" | "grade" => "review",
        "research" | "investigate" | "explore" | "find" | "search" | "locate" | "survey"
        | "look" | "analyze" | "analyse" | "study" | "compare" | "map" | "scan" => "research",
        "implement" | "build" | "write" | "create" | "add" | "make" | "port" | "generate"
        | "refactor" | "update" | "convert" | "migrate" | "draft" | "compose" => "build",
        "test" | "tests" | "verify" | "validate" | "check" | "run" | "benchmark" | "qa" => "test",
        "fix" | "debug" | "diagnose" | "repair" | "patch" => "fix",
        "fetch" | "read" | "summarize" | "summarise" | "download" => "read",
        "design" | "plan" | "architect" | "outline" => "plan",
        "exploit" | "attack" | "pentest" | "security" | "threat" => "security",
        _ => "",
    };
    if !cat.is_empty() {
        return (cat.to_string(), "keyword");
    }
    // A specific agent type (Explore, Plan, a custom agent) still says something; the generic
    // ones don't, so those show up as "untagged".
    match agent_type {
        "" | "general-purpose" | "fork" | "claude" | "self" => {
            ("untagged".to_string(), "agent type")
        }
        t => (t.to_string(), "agent type"),
    }
}

fn parse_ts(s: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(s).ok().map(|t| t.timestamp())
}

#[derive(Deserialize)]
struct AgyLine {
    step_index: Option<u64>,
    #[serde(rename = "type")]
    ty: Option<String>,
    created_at: Option<String>,
    model: Option<String>,
    input_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    output_tokens: Option<u64>,
    thinking_tokens: Option<u64>,
    content: Option<String>,
    tool_calls: Option<Vec<AgyToolCall>>,
}

#[derive(Deserialize)]
struct AgyToolCall {
    name: Option<String>,
    args: Option<HashMap<String, serde_json::Value>>,
}

fn unquote_agy_arg(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => {
            serde_json::from_str::<String>(s).unwrap_or_else(|_| s.clone())
        }
        other => other.to_string(),
    }
}

fn extract_agy_title(content: &str) -> String {
    let body = if let Some((_, rest)) = content.split_once("<USER_REQUEST>") {
        rest.split_once("</USER_REQUEST>").map_or(rest, |(inner, _)| inner)
    } else {
        content
    };
    let mut collapsed = String::new();
    for word in body.split_whitespace() {
        if !collapsed.is_empty() {
            collapsed.push(' ');
        }
        collapsed.push_str(word);
        if collapsed.chars().count() >= 80 {
            break;
        }
    }
    if collapsed.chars().count() > 80 {
        let mut s: String = collapsed.chars().take(79).collect();
        s.push('…');
        s
    } else {
        collapsed
    }
}

fn find_project_root(
    path_str: &str,
    cache: &mut HashMap<PathBuf, Option<PathBuf>>,
) -> Option<String> {
    let p = Path::new(path_str);
    if !p.is_absolute() {
        return None;
    }
    // Skip internal antigravity/gemini metadata paths.
    if p.components()
        .any(|c| c.as_os_str().to_str().is_some_and(|s| s.eq_ignore_ascii_case(".gemini")))
    {
        return None;
    }
    let start = if p.extension().is_some() { p.parent().unwrap_or(p) } else { p };
    let mut cur = Some(start);
    let mut visited = Vec::new();
    let mut found = None;
    while let Some(dir) = cur {
        if let Some(cached) = cache.get(dir) {
            found = cached.clone();
            break;
        }
        visited.push(dir.to_path_buf());
        if dir.join(".git").exists()
            || dir.join("Cargo.toml").is_file()
            || dir.join("package.json").is_file()
            || dir.join("pyproject.toml").is_file()
            || dir.join("go.mod").is_file()
        {
            found = Some(dir.to_path_buf());
            break;
        }
        cur = dir.parent();
    }
    for v in visited {
        cache.insert(v, found.clone());
    }
    found.or_else(|| Some(start.to_path_buf())).map(|d| d.display().to_string())
}

fn extract_known_uuids<'a>(text: &str, known: &'a HashSet<String>, exclude: &str) -> Vec<&'a str> {
    let bytes = text.as_bytes();
    if bytes.len() < 36 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + 36 <= bytes.len() {
        if bytes[i + 8] == b'-'
            && bytes[i + 13] == b'-'
            && bytes[i + 18] == b'-'
            && bytes[i + 23] == b'-'
            && let Some(cand) = text.get(i..i + 36)
            && cand != exclude
            && let Some(hit) = known.get(cand)
        {
            if !out.contains(&hit.as_str()) {
                out.push(hit.as_str());
            }
            i += 36;
            continue;
        }
        i += 1;
    }
    out
}

struct RawAgyCall {
    step_index: Option<u64>,
    t: i64,
    model: String,
    input: u64,
    read: u64,
    output: u64,
    thinking: u64,
    web_searches: u32,
}

struct ParsedAgyConv {
    id: String,
    title: String,
    project: String,
    calls: Vec<RawAgyCall>,
}

struct AgySubMeta {
    parent_id: String,
    agent_type: String,
    description: String,
}

fn session_of(
    d: &mut ClaudeData,
    ix: &mut HashMap<(Provider, String), u32>,
    provider: Provider,
    id: &str,
    project: &str,
) -> u32 {
    let key = (provider, id.to_string());
    if let Some(&i) = ix.get(&key) {
        return i;
    }
    d.sessions.push(Sess {
        id: id.to_string(),
        project: project.to_string(),
        title: String::new(),
        provider,
    });
    let i = (d.sessions.len() - 1) as u32;
    ix.insert(key, i);
    i
}

fn load_claude_into(
    root: &Path,
    d: &mut ClaudeData,
    session_ix: &mut HashMap<(Provider, String), u32>,
    main_agent: &mut HashMap<u32, u32>,
    model_ix: &mut HashMap<String, u16>,
    by_msg: &mut HashMap<String, usize>,
) {
    let (mut mains, mut subs) = (Vec::new(), Vec::new());
    collect_claude(root, &mut mains, &mut subs);
    mains.sort();
    subs.sort();
    d.files += mains.len() + subs.len();

    let mut dir_project: HashMap<PathBuf, String> = HashMap::new();

    for (is_sub, path) in mains.iter().map(|p| (false, p)).chain(subs.iter().map(|p| (true, p))) {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        // Project folder = first folder under the root.
        let project_dir = path
            .strip_prefix(root)
            .ok()
            .and_then(|r| r.components().next())
            .map(|c| root.join(c.as_os_str()))
            .unwrap_or_else(|| root.to_path_buf());
        let fallback_project =
            project_dir.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();

        // For a subagent: its parent session is the folder above `subagents`.
        let mut sub_agent: Option<u32> = None;
        if is_sub {
            let parent_session = path
                .parent()
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let meta: Meta = std::fs::read_to_string(path.with_extension("meta.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            let project =
                dir_project.get(&project_dir).cloned().unwrap_or(fallback_project.clone());
            let si = session_of(d, session_ix, Provider::Claude, &parent_session, &project);
            let agent_type = meta.agent_type.unwrap_or_default();
            let description = meta.description.unwrap_or_default();
            let (category, category_source) = categorize(&description, &agent_type);
            d.agents.push(Agent {
                id: stem.trim_start_matches("agent-").to_string(),
                sub: true,
                session: si,
                agent_type,
                description,
                category,
                category_source,
                depth: meta.spawn_depth.unwrap_or(1),
            });
            sub_agent = Some((d.agents.len() - 1) as u32);
        }

        let Ok(file) = std::fs::File::open(path) else {
            d.bad_files += 1;
            continue;
        };
        let mut reader = BufReader::with_capacity(1 << 20, file);
        let mut buf = String::new();
        loop {
            buf.clear();
            match reader.read_line(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = buf.trim();
            let interesting = line.contains("\"usage\"")
                || line.contains("\"ai-title\"")
                || line.contains("\"agent-name\"");
            if !interesting {
                continue;
            }
            let Ok(l) = serde_json::from_str::<Line>(line) else {
                d.bad_lines += 1;
                continue;
            };
            let sid = l.session_id.clone().unwrap_or_else(|| stem.clone());
            if let Some(cwd) = &l.cwd {
                dir_project.entry(project_dir.clone()).or_insert_with(|| cwd.clone());
            }
            match l.ty.as_deref() {
                Some("ai-title") | Some("agent-name") if !is_sub => {
                    let project =
                        dir_project.get(&project_dir).cloned().unwrap_or(fallback_project.clone());
                    let si = session_of(d, session_ix, Provider::Claude, &sid, &project) as usize;
                    if let Some(t) = l.ai_title.or(l.agent_name)
                        && !t.trim().is_empty()
                    {
                        d.sessions[si].title = t;
                    }
                    continue;
                }
                Some("assistant") => {}
                _ => continue,
            }
            let Some(msg) = l.message else { continue };
            let Some(u) = msg.usage else { continue };
            let model = msg.model.unwrap_or_default();
            if model.is_empty() || model.starts_with('<') {
                continue; // "<synthetic>" placeholder messages carry no real usage
            }
            let Some(t) = l.timestamp.as_deref().and_then(parse_ts) else {
                continue;
            };

            let mid = msg.id.unwrap_or_default();
            let agent = match sub_agent {
                Some(a) => a,
                None => {
                    let project = l.cwd.clone().unwrap_or(fallback_project.clone());
                    let si = session_of(d, session_ix, Provider::Claude, &sid, &project);
                    *main_agent.entry(si).or_insert_with(|| {
                        d.agents.push(Agent {
                            id: sid.clone(),
                            sub: false,
                            session: si,
                            agent_type: "main".into(),
                            description: String::new(),
                            category: "main thread".into(),
                            category_source: "main thread",
                            depth: 0,
                        });
                        (d.agents.len() - 1) as u32
                    })
                }
            };
            let mi = *model_ix.entry(model.clone()).or_insert_with(|| {
                d.models.push(model.clone());
                (d.models.len() - 1) as u16
            });
            let mut call = Call { t, agent, model: mi, ..u.call() };
            call.price_it(&model);
            if !call.priced {
                d.unpriced.insert(model.clone());
            }
            if mid.is_empty() {
                d.calls.push(call);
            } else if let Some(&i) = by_msg.get(&mid) {
                // Same response logged once per content block: keep the largest counts.
                let c = &mut d.calls[i];
                c.output = c.output.max(call.output);
                c.thinking = c.thinking.max(call.thinking);
                c.input = c.input.max(call.input);
                c.read = c.read.max(call.read);
                c.write_5m = c.write_5m.max(call.write_5m);
                c.write_1h = c.write_1h.max(call.write_1h);
                let m = d.models[c.model as usize].clone();
                c.price_it(&m);
            } else {
                by_msg.insert(mid, d.calls.len());
                d.calls.push(call);
            }
        }
    }

    // Sessions created from a subagent folder before their main file had a cwd.
    for s in &mut d.sessions {
        if s.provider != Provider::Claude {
            continue;
        }
        if let Some(p) = dir_project
            .iter()
            .find(|(dir, _)| dir.file_name().and_then(|n| n.to_str()) == Some(&s.project))
        {
            s.project = p.1.clone();
        }
    }
}

fn load_agy_into(
    root: &Path,
    d: &mut ClaudeData,
    session_ix: &mut HashMap<(Provider, String), u32>,
    main_agent: &mut HashMap<u32, u32>,
    model_ix: &mut HashMap<String, u16>,
) {
    let files = collect_agy(root);
    if files.is_empty() {
        return;
    }
    d.files += files.len();

    let known_ids: HashSet<String> = files.iter().map(|(id, _)| id.clone()).collect();
    let mut root_cache: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
    let mut convs: Vec<ParsedAgyConv> = Vec::with_capacity(files.len());
    let mut child_meta: HashMap<String, AgySubMeta> = HashMap::new();

    for (conv_id, path) in &files {
        let Ok(file) = std::fs::File::open(path) else {
            d.bad_files += 1;
            continue;
        };
        let mut reader = BufReader::with_capacity(1 << 20, file);
        let mut buf = String::new();
        let mut title = String::new();
        let mut project = String::new();
        let mut calls: Vec<RawAgyCall> = Vec::new();
        let mut seen_steps: HashSet<u64> = HashSet::new();
        let mut pending_spawns: VecDeque<(String, String)> = VecDeque::new();

        loop {
            buf.clear();
            match reader.read_line(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = buf.trim();
            if line.is_empty() {
                continue;
            }
            let want_title = title.is_empty() && line.contains("\"USER_INPUT\"");
            let is_planner = line.contains("\"PLANNER_RESPONSE\"");
            let maybe_spawn_res = !pending_spawns.is_empty() && line.contains("\"GENERIC\"");
            if !want_title && !is_planner && !maybe_spawn_res {
                continue;
            }
            let Ok(l) = serde_json::from_str::<AgyLine>(line) else {
                d.bad_lines += 1;
                continue;
            };
            match l.ty.as_deref() {
                Some("USER_INPUT") if title.is_empty() => {
                    if let Some(c) = &l.content {
                        title = extract_agy_title(c);
                    }
                }
                Some("PLANNER_RESPONSE") => {
                    let mut web_searches = 0u32;
                    if let Some(tcs) = &l.tool_calls {
                        for tc in tcs {
                            let name = tc.name.as_deref().unwrap_or("");
                            if name == "search_web" {
                                web_searches += 1;
                            }
                            if let Some(args) = &tc.args {
                                if project.is_empty() {
                                    for key in [
                                        "Path",
                                        "Cwd",
                                        "TargetFile",
                                        "AbsolutePath",
                                        "SearchPath",
                                        "DirectoryPath",
                                    ] {
                                        if let Some(v) = args.get(key) {
                                            let s = unquote_agy_arg(v);
                                            if let Some(root_p) =
                                                find_project_root(&s, &mut root_cache)
                                            {
                                                project = root_p;
                                                break;
                                            }
                                        }
                                    }
                                }
                                if name == "invoke_subagent" {
                                    let agent_type = args
                                        .get("TypeName")
                                        .map(unquote_agy_arg)
                                        .unwrap_or_default();
                                    let role =
                                        args.get("Role").map(unquote_agy_arg).unwrap_or_default();
                                    let desc = if !role.is_empty() {
                                        role
                                    } else {
                                        args.get("Prompt")
                                            .map(|v| extract_agy_title(&unquote_agy_arg(v)))
                                            .unwrap_or_default()
                                    };
                                    pending_spawns.push_back((agent_type, desc));
                                } else if name == "swarm"
                                    && args.get("action").map(unquote_agy_arg).as_deref()
                                        == Some("add")
                                {
                                    let worker =
                                        args.get("name").map(unquote_agy_arg).unwrap_or_default();
                                    pending_spawns.push_back(("swarm".into(), worker));
                                }
                            }
                        }
                    }

                    let model = l.model.unwrap_or_default();
                    if model.is_empty() || model.starts_with('<') {
                        continue;
                    }
                    if l.input_tokens.is_none()
                        && l.output_tokens.is_none()
                        && l.cache_read_tokens.is_none()
                    {
                        continue;
                    }
                    let Some(t) = l.created_at.as_deref().and_then(parse_ts) else {
                        continue;
                    };
                    if let Some(si) = l.step_index
                        && !seen_steps.insert(si)
                    {
                        continue;
                    }
                    calls.push(RawAgyCall {
                        step_index: l.step_index,
                        t,
                        model,
                        input: l.input_tokens.unwrap_or(0),
                        read: l.cache_read_tokens.unwrap_or(0),
                        output: l.output_tokens.unwrap_or(0),
                        thinking: l.thinking_tokens.unwrap_or(0),
                        web_searches,
                    });
                }
                Some("GENERIC") if !pending_spawns.is_empty() => {
                    if let Some(c) = &l.content {
                        for child_id in extract_known_uuids(c, &known_ids, conv_id) {
                            if !child_meta.contains_key(child_id) {
                                let (agent_type, description) = pending_spawns
                                    .pop_front()
                                    .unwrap_or_else(|| ("subagent".into(), String::new()));
                                child_meta.insert(
                                    child_id.to_string(),
                                    AgySubMeta {
                                        parent_id: conv_id.clone(),
                                        agent_type,
                                        description,
                                    },
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if project.is_empty() {
            project = "antigravity-cli".into();
        }
        convs.push(ParsedAgyConv { id: conv_id.clone(), title, project, calls });
    }

    let conv_map: HashMap<&str, &ParsedAgyConv> =
        convs.iter().map(|c| (c.id.as_str(), c)).collect();

    // Resolve root session and depth for each conversation.
    let resolve_root = |id: &str| -> (String, u32) {
        let mut cur = id;
        let mut depth = 0u32;
        let mut seen = HashSet::new();
        while let Some(meta) = child_meta.get(cur) {
            if !seen.insert(cur) {
                break;
            }
            cur = meta.parent_id.as_str();
            depth += 1;
        }
        (cur.to_string(), depth)
    };

    for conv in &convs {
        if conv.calls.is_empty() {
            continue;
        }
        let (root_id, depth) = resolve_root(&conv.id);
        let root_conv = conv_map.get(root_id.as_str()).copied().unwrap_or(conv);
        let project = if root_conv.project != "antigravity-cli" {
            root_conv.project.as_str()
        } else {
            conv.project.as_str()
        };
        let si = session_of(d, session_ix, Provider::Agy, &root_id, project);
        if d.sessions[si as usize].title.is_empty() && !root_conv.title.is_empty() {
            d.sessions[si as usize].title = root_conv.title.clone();
        }

        let agent = if depth == 0 {
            *main_agent.entry(si).or_insert_with(|| {
                d.agents.push(Agent {
                    id: conv.id.clone(),
                    sub: false,
                    session: si,
                    agent_type: "main".into(),
                    description: String::new(),
                    category: "main thread".into(),
                    category_source: "main thread",
                    depth: 0,
                });
                (d.agents.len() - 1) as u32
            })
        } else {
            let meta = child_meta.get(&conv.id);
            let agent_type = meta.map(|m| m.agent_type.clone()).unwrap_or_default();
            let description = meta
                .map(|m| m.description.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| conv.title.clone());
            let (category, category_source) = categorize(&description, &agent_type);
            d.agents.push(Agent {
                id: conv.id.clone(),
                sub: true,
                session: si,
                agent_type,
                description,
                category,
                category_source,
                depth,
            });
            (d.agents.len() - 1) as u32
        };

        for rc in &conv.calls {
            let _ = rc.step_index;
            let mi = *model_ix.entry(rc.model.clone()).or_insert_with(|| {
                d.models.push(rc.model.clone());
                (d.models.len() - 1) as u16
            });
            let mut call = Call {
                t: rc.t,
                agent,
                model: mi,
                input: rc.input,
                write_5m: 0,
                write_1h: 0,
                read: rc.read,
                output: rc.output,
                thinking: rc.thinking,
                web_searches: rc.web_searches,
                fast: false,
                ..Default::default()
            };
            call.price_it(&rc.model);
            if !call.priced {
                d.unpriced.insert(rc.model.clone());
            }
            d.calls.push(call);
        }
    }
}

/// Load from a single folder (auto-detecting Claude Code and/or Antigravity `agy` layouts).
#[cfg(test)]
pub fn load(root: &Path) -> Result<ClaudeData, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    load_all(Some(root), Some(root))
}

/// Load from optional Claude Code and Antigravity (`agy`) transcript folders.
#[cfg(test)]
fn load_all(claude_root: Option<&Path>, agy_root: Option<&Path>) -> Result<ClaudeData, String> {
    let d = load_sources(claude_root, agy_root, None, &[], None);
    if d.calls.is_empty() {
        return Err("No transcript usage found".into());
    }
    Ok(d)
}

pub fn load_default() -> ClaudeData {
    let home = home_dir();
    let env = |name| std::env::var_os(name).filter(|p| !p.is_empty()).map(PathBuf::from);
    let claude = env("ACRUX_CLAUDE_DIR").unwrap_or_else(|| {
        env("CLAUDE_CONFIG_DIR").map_or_else(default_root, |root| root.join("projects"))
    });
    let agy = env("ACRUX_AGY_DIR").unwrap_or_else(default_agy_root);
    let gemini = env("ACRUX_GEMINI_DIR").unwrap_or_else(|| {
        env("GEMINI_CLI_HOME").unwrap_or_else(|| home.clone()).join(".gemini").join("tmp")
    });
    let codex = env("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
    let codex_roots = [codex.join("sessions"), codex.join("archived_sessions")];
    let direct = crate::orbit::direct_usage::path();
    load_sources(Some(&claude), Some(&agy), Some(&gemini), &codex_roots, direct.as_deref())
}

fn load_sources(
    claude_root: Option<&Path>,
    agy_root: Option<&Path>,
    gemini_root: Option<&Path>,
    codex_roots: &[PathBuf],
    direct_usage: Option<&Path>,
) -> ClaudeData {
    let mut d = ClaudeData {
        calls: Vec::new(),
        agents: Vec::new(),
        sessions: Vec::new(),
        models: Vec::new(),
        unpriced: BTreeSet::new(),
        files: 0,
        bad_lines: 0,
        bad_files: 0,
    };
    let mut session_ix: HashMap<(Provider, String), u32> = HashMap::new();
    let mut main_agent: HashMap<u32, u32> = HashMap::new();
    let mut model_ix: HashMap<String, u16> = HashMap::new();
    let mut by_msg: HashMap<String, usize> = HashMap::new();

    if let Some(root) = claude_root.filter(|root| root.is_dir()) {
        load_claude_into(
            root,
            &mut d,
            &mut session_ix,
            &mut main_agent,
            &mut model_ix,
            &mut by_msg,
        );
    }
    if let Some(root) = agy_root.filter(|root| root.is_dir()) {
        load_agy_into(root, &mut d, &mut session_ix, &mut main_agent, &mut model_ix);
    }
    if let Some(root) = gemini_root {
        gemini::load(root, &mut d, &mut session_ix, &mut model_ix);
    }
    codex::load(codex_roots, &mut d, &mut session_ix, &mut model_ix);
    if let Some(path) = direct_usage {
        direct::load(path, &mut d, &mut session_ix, &mut model_ix);
    }

    d.calls.sort_by_key(|c| c.t);
    d
}

/// A provider recording already normalized to fresh input, cache reads and billable output.
struct Recording {
    id: String,
    parent: Option<String>,
    project: String,
    title: String,
    subagent: bool,
    calls: Vec<(String, Call)>,
}

impl Recording {
    fn insert(
        self,
        provider: Provider,
        d: &mut ClaudeData,
        sessions: &mut HashMap<(Provider, String), u32>,
        models: &mut HashMap<String, u16>,
        seen: &mut HashSet<String>,
    ) {
        if self.calls.is_empty() || !seen.insert(self.id.clone()) {
            return;
        }
        let id = self.parent.as_deref().unwrap_or(&self.id);
        let session = session_of(d, sessions, provider, id, &self.project);
        if id == self.id {
            d.sessions[session as usize].title.clone_from(&self.title);
            d.sessions[session as usize].project.clone_from(&self.project);
        }
        let agent = d.agents.len() as u32;
        let agent_type = if self.subagent { "subagent" } else { "main" };
        let (category, category_source) = if self.subagent {
            categorize(&self.title, agent_type)
        } else {
            ("main".into(), "main")
        };
        d.agents.push(Agent {
            id: self.id,
            sub: self.subagent,
            session,
            agent_type: agent_type.into(),
            description: self.title,
            category,
            category_source,
            depth: u32::from(self.subagent),
        });
        for (model, mut call) in self.calls {
            call.agent = agent;
            call.model = *models.entry(model.clone()).or_insert_with(|| {
                d.models.push(model.clone());
                (d.models.len() - 1) as u16
            });
            call.price_it(&model);
            if !call.priced {
                d.unpriced.insert(model);
            }
            d.calls.push(call);
        }
    }
}

fn collect_files(
    root: &Path,
    accept: impl Fn(&Path) -> bool,
    bad_files: &mut usize,
) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                *bad_files += 1;
                continue;
            }
        };
        for entry in entries {
            match entry.and_then(|entry| Ok((entry.path(), entry.file_type()?))) {
                Ok((path, kind)) if kind.is_dir() => pending.push(path),
                Ok((path, kind)) if kind.is_file() && accept(&path) => files.push(path),
                Ok(_) => {}
                Err(_) => *bad_files += 1,
            }
        }
    }
    files.sort();
    files
}

// ---------------------------------------------------------------- aggregation

#[derive(Clone, Copy, Default, Debug)]
pub struct Tot {
    pub calls: u64,
    pub tokens: [u64; 4],
    pub cost: [f64; 4],
    pub thinking: u64,
    pub web_searches: u64,
    pub unpriced_calls: u64,
}

impl Tot {
    pub fn add(&mut self, c: &Call) {
        self.calls += 1;
        for (a, b) in self.tokens.iter_mut().zip(c.tokens()) {
            *a = a.saturating_add(b);
        }
        for (a, b) in self.cost.iter_mut().zip(c.cost) {
            *a += b;
        }
        self.thinking = self.thinking.saturating_add(c.thinking);
        self.web_searches = self.web_searches.saturating_add(u64::from(c.web_searches));
        self.unpriced_calls += u64::from(!c.priced);
    }
    pub fn total_tokens(&self) -> u64 {
        self.tokens.into_iter().fold(0, u64::saturating_add)
    }
    pub fn total_cost(&self) -> f64 {
        self.cost.iter().sum()
    }
    /// Share of prompt tokens served from cache.
    pub fn cache_hit(&self) -> f64 {
        let prompt = self.tokens[..3].iter().map(|&tokens| tokens as f64).sum::<f64>();
        if prompt == 0.0 { f64::NAN } else { self.tokens[2] as f64 / prompt }
    }
}

pub struct AgentRow {
    pub agent: u32,
    pub tot: Tot,
    pub first: i64,
    pub last: i64,
    pub models: BTreeSet<u16>,
}

/// Calls in [from, to), per agent.
pub fn agent_rows<'a>(calls: impl IntoIterator<Item = &'a Call>) -> Vec<AgentRow> {
    let mut rows: HashMap<u32, AgentRow> = HashMap::new();
    for c in calls {
        let r = rows.entry(c.agent).or_insert_with(|| AgentRow {
            agent: c.agent,
            tot: Tot::default(),
            first: c.t,
            last: c.t,
            models: BTreeSet::new(),
        });
        r.tot.add(c);
        r.first = r.first.min(c.t);
        r.last = r.last.max(c.t);
        r.models.insert(c.model);
    }
    let mut v: Vec<AgentRow> = rows.into_values().collect();
    v.sort_by(|a, b| b.tot.total_cost().total_cmp(&a.tot.total_cost()));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories() {
        assert_eq!(
            categorize("Exploit: economy and balance abuse", "general-purpose").0,
            "exploit"
        );
        assert_eq!(categorize("[review] server code", "general-purpose").0, "review");
        assert_eq!(
            categorize("Review server code", "general-purpose"),
            ("review".into(), "keyword")
        );
        assert_eq!(categorize("Client gameplay code", "Explore"), ("Explore".into(), "agent type"));
        assert_eq!(categorize("Kite classes core + balance", "general-purpose").0, "untagged");
        // A colon later in a long sentence is not a tag.
        assert_eq!(categorize("Look at this: the thing", "x").1, "keyword");
    }

    #[test]
    fn pricing() {
        let mut c = Call {
            input: 1_000_000,
            write_1h: 1_000_000,
            read: 1_000_000,
            output: 1_000_000,
            ..Default::default()
        };
        c.price_it("claude-opus-5-5");
        assert!((c.total_cost() - (4.0 + 8.0 + 0.2 + 20.0)).abs() < 1e-9);
        c.fast = true;
        c.price_it("claude-opus-5-5");
        assert!((c.total_cost() - 2.0 * 32.2).abs() < 1e-9);
        assert!(
            price("claude-haiku-5-5", 200_000).unwrap().input
                > price("claude-haiku-5-5", 1).unwrap().input
        );
        assert!(price("gpt-x", 0).is_none());

        // Gemini models
        let mut g =
            Call { input: 1_000_000, read: 1_000_000, output: 1_000_000, ..Default::default() };
        g.price_it("gemini-4-neon-medium");
        assert!(g.priced);
        assert!((g.total_cost() - (3.0 + 0.15 + 15.0)).abs() < 1e-9);
        g.price_it("models/gemini-4-carbon");
        assert!((g.total_cost() - (2.0 + 0.10 + 10.0)).abs() < 1e-9);
        assert!(
            price("gemini-3.1-pro-preview", 250_000).unwrap().input
                > price("gemini-3.1-pro-preview", 100_000).unwrap().input
        );
        assert!(price("gemini-3.8-flash", 0).is_some());
        assert!(price("gemini-2.5-flash", 0).is_some());
    }

    #[test]
    fn agy_transcript_and_subagent_loading() {
        let base =
            std::env::temp_dir().join(format!("telemetry_ui_agy_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let brain = base.join("brain");
        let parent_id = "11111111-2222-3333-4444-555555555555";
        let child_id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";

        let parent_logs = brain.join(parent_id).join(".system_generated").join("logs");
        let child_logs = brain.join(child_id).join(".system_generated").join("logs");
        std::fs::create_dir_all(&parent_logs).unwrap();
        std::fs::create_dir_all(&child_logs).unwrap();

        let parent_jsonl = format!(
            r#"{{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-11-24T19:00:00Z","content":"<USER_REQUEST>\nAdd Gemini support\n</USER_REQUEST>"}}
{{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-11-24T19:00:05Z","model":"gemini-4-neon-medium","input_tokens":10000,"cache_read_tokens":2000,"output_tokens":500,"tool_calls":[{{"name":"invoke_subagent","args":{{"TypeName":"\"research\"","Role":"\"review: inspect loader\"","Prompt":"\"Check files\""}}}},{{"name":"search_web","args":{{"query":"\"gemini pricing\""}}}}]}}
{{"step_index":2,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-11-24T19:00:06Z","content":"Subagent started with conversationId: {child_id}"}}
"#
        );
        std::fs::write(parent_logs.join("transcript.jsonl"), parent_jsonl).unwrap();

        let child_jsonl = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-11-24T19:00:06Z","content":"Check files"}
{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-11-24T19:00:10Z","model":"gemini-4-hydrogen","input_tokens":4000,"cache_read_tokens":1000,"output_tokens":200}
"#;
        std::fs::write(child_logs.join("transcript.jsonl"), child_jsonl).unwrap();

        let d = load(&brain).unwrap();
        assert_eq!(d.files, 2);
        assert_eq!(d.sessions.len(), 1);
        assert_eq!(d.sessions[0].id, parent_id);
        assert_eq!(d.sessions[0].provider, Provider::Agy);
        assert_eq!(d.sessions[0].title, "Add Gemini support");
        assert_eq!(d.agents.len(), 2);
        assert_eq!(d.calls.len(), 2);

        let main_a = d.agents.iter().find(|a| !a.sub).unwrap();
        assert_eq!(main_a.id, parent_id);
        let sub_a = d.agents.iter().find(|a| a.sub).unwrap();
        assert_eq!(sub_a.id, child_id);
        assert_eq!(sub_a.agent_type, "research");
        assert_eq!(sub_a.category, "review");
        assert_eq!(sub_a.depth, 1);
        assert_eq!(sub_a.session, main_a.session);

        assert_eq!(d.calls[0].input, 10000);
        assert_eq!(d.calls[0].read, 2000);
        assert_eq!(d.calls[0].output, 500);
        assert_eq!(d.calls[0].web_searches, 1);
        assert!(d.calls[0].priced);
        assert!(d.calls[1].priced);

        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod crosscheck {
    /// `CLAUDE_DIR=... cargo test crosscheck -- --nocapture`
    #[test]
    fn print_totals() {
        let root = tempfile::tempdir().unwrap();
        let sample = r#"{"type":"assistant","timestamp":"2026-01-01T10:00:00Z","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":123,"output_tokens":45}}}"#;
        std::fs::write(root.path().join("sample.jsonl"), format!("{sample}\n{sample}\n")).unwrap();
        let totals = crosscheck(root.path());
        assert_eq!(totals.calls, 1);
        assert_eq!(totals.total_tokens(), 168);
        assert!(totals.total_cost() > 0.0);
        if let Some(dir) = std::env::var_os("CLAUDE_DIR") {
            crosscheck(std::path::Path::new(&dir));
        }
    }

    fn crosscheck(dir: &std::path::Path) -> super::Tot {
        let d = super::load(dir).unwrap();
        let mut t = super::Tot::default();
        for c in &d.calls {
            t.add(c);
        }
        println!(
            "calls={} tokens={:?} cost={:.4} subagents={} unpriced={:?}",
            t.calls,
            t.tokens,
            t.total_cost(),
            d.agents.iter().filter(|a| a.sub).count(),
            d.unpriced
        );
        let mut cats = std::collections::BTreeMap::<String, f64>::new();
        for c in &d.calls {
            *cats.entry(d.agents[c.agent as usize].category.clone()).or_default() += c.total_cost();
        }
        println!("{cats:?}");
        t
    }
}
