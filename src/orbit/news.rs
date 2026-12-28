//! What Claude Code and Codex announce at start, for Acrux to announce too: the letter from the
//! Claude Code team (`/letter`) and the yearly Codex Recap. Copied from Naron's bridge
//! (`agy-pocket/bridge/news.mjs`). Only the CLIs' own files are read and nothing is written; the
//! one thing fetched is the latest version of each CLI from the public npm registry, for the update
//! notice (`ACRUX_NO_UPDATE_CHECK=1` turns it off). The letter's words come from Claude Code's
//! cached feature flags, so its window and text are always Anthropic's.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike, Local};
use serde_json::Value;

use crate::orbit::backend::BackendKind;

/// First versions with `/letter` and with the recap.
const LETTER_VERSION: [u32; 3] = [2, 1, 352];
const RECAP_VERSION: [u32; 3] = [0, 179, 0];
const TEXT_MAX: usize = 4000;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// The letter's front, back and the label for what is attached.
    Letter { front: String, back: String, claim: String },
    /// The year in Codex, played by `ui/recap.rs`.
    Recap,
    /// Use this model.
    Model(&'static str),
    /// A newer CLI: Settings → Accounts, where each agent has Update.
    Update,
    /// An Antigravity TUI NUX announcement; opens the optional link.
    Nux(Option<String>),
    /// Something new in Acrux itself (`ui/news/own.rs`).
    Own(Own),
}

/// Acrux's own announcements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Own {
    /// `/pet`.
    Pet,
    /// Dictation and reading aloud: opens `/speech`.
    Voice,
    /// `/task`: nothing to open, as its commands start at once.
    Tasks,
    /// The Pull requests mode of the Git tab.
    Forge,
}

#[derive(Debug, Clone, PartialEq)]
pub struct News {
    pub id: String,
    pub agent: BackendKind,
    pub title: String,
    pub body: String,
    pub button: String,
    /// Already opened in the CLI.
    pub seen: bool,
    pub action: Action,
}

/// Where the CLIs keep their state.
pub struct Homes {
    pub claude_json: PathBuf,
    pub codex: PathBuf,
    /// Who the letter is to when Claude Code knows no name.
    pub username: String,
}

impl Homes {
    pub fn find() -> Option<Self> {
        let home = crate::storage::home()?;
        let claude = std::env::var_os("CLAUDE_CONFIG_DIR").map_or_else(|| home.clone(), PathBuf::from);
        let codex = std::env::var_os("CODEX_HOME").map_or_else(|| home.join(".codex"), PathBuf::from);
        let username = ["USER", "LOGNAME", "USERNAME"].iter().find_map(|key| std::env::var(key).ok().filter(|name| !name.is_empty()));
        Some(Self { claude_json: claude.join(".claude.json"), codex, username: username.unwrap_or_default() })
    }
}

/// Whether a `--version` output names at least `min`.
pub fn version_at_least(output: &str, min: [u32; 3]) -> bool {
    output
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .find_map(|word| {
            let mut parts = word.split('.').map(str::parse::<u32>);
            match (parts.next(), parts.next(), parts.next()) {
                (Some(Ok(a)), Some(Ok(b)), Some(Ok(c))) => Some([a, b, c]),
                _ => None,
            }
        })
        .is_some_and(|version| version >= min)
}

/// The npm package each CLI is published as, and its name in the card.
fn package(agent: BackendKind) -> Option<(&'static str, &'static str)> {
    match agent {
        BackendKind::Claude => Some(("@anthropic-ai/claude-code", "Claude Code")),
        BackendKind::Codex => Some(("@openai/codex", "Codex")),
        BackendKind::Kimi => Some(("@moonshot-ai/kimi-code", "Kimi Code")),
        _ => None,
    }
}

/// `x.y.z` of a version string, or `None`.
fn triplet(text: &str) -> Option<[u32; 3]> {
    text.split(|c: char| !c.is_ascii_digit() && c != '.').find_map(|word| {
        let mut parts = word.split('.').map(str::parse::<u32>);
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(Ok(a)), Some(Ok(b)), Some(Ok(c)), None) => Some([a, b, c]),
            _ => None,
        }
    })
}

/// The notice that `agent`'s CLI has a newer version, or `None`. `installed` is `--version`'s output.
/// The id carries the version, so closing the card keeps it away only until the next release.
pub fn update(agent: BackendKind, installed: &str, latest: &str) -> Option<News> {
    let (_, name) = package(agent)?;
    let (mine, newest) = (triplet(installed)?, triplet(latest)?);
    if mine >= newest {
        return None;
    }
    let text = |v: [u32; 3]| format!("{}.{}.{}", v[0], v[1], v[2]);
    Some(News {
        id: format!("update:{}:{}", agent.short_label(), text(newest)),
        agent,
        title: format!("{name} {} is out", text(newest)),
        body: format!("You have {}. You can update it in Settings → Accounts.", text(mine)),
        button: "Open Accounts".into(),
        seen: false,
        action: Action::Update,
    })
}

/// How long the registry's answer is kept, and how long after a failed look to wait.
const LATEST_FRESH: std::time::Duration = std::time::Duration::from_secs(6 * 3600);
const LATEST_RETRY: std::time::Duration = std::time::Duration::from_secs(30 * 60);
/// When the registry was asked, whether every CLI answered, and the versions.
type Looked = Option<(std::time::Instant, bool, Vec<(BackendKind, String)>)>;
static LATEST: std::sync::Mutex<Looked> = std::sync::Mutex::new(None);

/// The latest stable version of each CLI that could be read, asked of the npm registry at most every
/// six hours (half an hour after a failure). Blocks while it asks: run it on a thread. Empty when
/// the check is turned off.
pub fn latest_versions() -> Vec<(BackendKind, String)> {
    if std::env::var_os("ACRUX_NO_UPDATE_CHECK").is_some_and(|v| v == "1") {
        return Vec::new();
    }
    let kept = |known: &Looked| {
        known.as_ref().filter(|(at, ok, _)| at.elapsed() < if *ok { LATEST_FRESH } else { LATEST_RETRY }).map(|(_, _, v)| v.clone())
    };
    if let Some(versions) = kept(&LATEST.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) {
        return versions;
    }
    let agents = [BackendKind::Claude, BackendKind::Codex, BackendKind::Kimi];
    let found = tokio::runtime::Builder::new_current_thread().enable_all().build().map_or_else(
        |_| Vec::new(),
        |runtime| {
            runtime.block_on(async {
                let url = |agent: BackendKind| format!("https://registry.npmjs.org/{}/latest", package(agent).map_or("", |(name, _)| name));
                let get = |agent| async move { crate::orbit::direct_api::get_public_json(&url(agent)).await };
                let (claude, codex, kimi) = tokio::join!(get(agents[0]), get(agents[1]), get(agents[2]));
                agents.iter().zip([claude, codex, kimi]).filter_map(|(&agent, answer)| stable_version(&answer.ok()?).map(|v| (agent, v))).collect::<Vec<_>>()
            })
        },
    );
    let ok = found.len() == agents.len();
    *LATEST.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((std::time::Instant::now(), ok, found.clone()));
    found
}

/// The `version` of an npm answer, unless it is a prerelease.
fn stable_version(answer: &Value) -> Option<String> {
    let version = answer["version"].as_str()?;
    (triplet(version).is_some() && !version.contains('-')).then(|| version.to_owned())
}

/// Claude Code's letter markup as plain lines: `{claude|text}` styling dropped, a fenced ornament
/// becomes `---`, `**bold**` loses its stars. `[label](https://…)` links stay for the view.
fn letter_text(raw: &str, name: &str) -> String {
    let raw: String = raw.chars().take(TEXT_MAX).collect();
    let mut lines: Vec<String> = Vec::new();
    let mut fenced = false;
    for line in raw.lines() {
        if line.trim_start().starts_with("```") {
            if fenced {
                lines.push("---".into());
            }
            fenced = !fenced;
        } else if !fenced {
            let line = unwrap_braces(line, name).replace("**", "").trim().to_owned();
            if !(line.is_empty() && lines.last().is_none_or(String::is_empty)) {
                lines.push(line);
            }
        }
    }
    lines.join("\n").trim().to_owned()
}

/// `{name|friend}` is the reader's name, any other `{style|text}` its text.
fn unwrap_braces(line: &str, name: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((open, bar, close)) = rest.find('{').and_then(|open| {
        let close = open + rest[open..].find('}')?;
        let bar = open + rest[open..close].find('|')?;
        Some((open, bar, close))
    }) {
        out.push_str(&rest[..open]);
        let named = &rest[open + 1..bar] == "name" && !name.is_empty();
        out.push_str(if named { name } else { &rest[bar + 1..close] });
        rest = &rest[close + 1..];
    }
    out + rest
}

/// The letter Claude Code is showing now. `version`: what `claude --version` printed.
pub fn letter(homes: &Homes, version: &str, now: DateTime<Local>) -> Option<News> {
    if !version_at_least(version, LETTER_VERSION) {
        return None;
    }
    let state: Value = serde_json::from_slice(&std::fs::read(&homes.claude_json).ok()?).ok()?;
    let flags: Vec<&Value> = ["cachedGrowthBookFeatures", "cachedFeatureFlags"]
        .iter()
        .filter_map(|key| state[*key].as_object())
        .flat_map(|flags| flags.values())
        .collect();
    let time = |v: &Value| DateTime::parse_from_rfc3339(v.as_str()?).ok();
    // Found by its command name: the flag's own name is a random code name.
    let flag = flags.iter().find(|f| {
        f["name"] == "letter"
            && f["pages"].is_string()
            && time(&f["from"]).is_some_and(|from| now >= from)
            && time(&f["until"]).is_some_and(|until| now < until)
    })?;
    let id = flag["id"].as_str().unwrap_or("letter");
    // Some of the words are only for accounts that hold a grant.
    let held = &flag["ifHeld"];
    let words = if held["id"].is_string() && flags.iter().any(|f| f["grantId"] == held["id"]) { &held["words"] } else { &Value::Null };
    let name = state["oauthAccount"]["displayName"].as_str().unwrap_or_default().trim();
    let name = if name.is_empty() { homes.username.as_str() } else { name };
    let part = |key: &str| letter_text(words[key].as_str().or(flag[key].as_str()).unwrap_or_default(), name);
    let back = [part("details"), part("footer")].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n");
    Some(News {
        id: format!("letter:{id}"),
        agent: BackendKind::Claude,
        title: "You've got mail".into(),
        body: "A letter from the Claude Code team".into(),
        button: "Open letter".into(),
        seen: state["seenVividSundaeId"] == flag["id"],
        action: Action::Letter {
            front: letter_text(flag["pages"].as_str().unwrap_or_default(), name),
            back,
            claim: flag["link"]["label"].as_str().unwrap_or_default().chars().take(60).collect(),
        },
    })
}

/// Codex's own rule: at least 10 of the year's sessions, on 5 days or more.
fn recap_worthwhile(codex: &Path, year: i32) -> bool {
    fn names(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    }
    let start = format!("rollout-{year}-");
    let mut days = BTreeSet::new();
    let mut count = 0;
    let mut enough = |name: &str| {
        if let Some(day) = name.strip_prefix(&start).and_then(|rest| rest.get(..5)) {
            count += 1;
            days.insert(day.to_owned());
        }
        count >= 10 && days.len() >= 5
    };
    if names(&codex.join("archived_sessions")).iter().any(|name| enough(name)) {
        return true;
    }
    let root = codex.join("sessions").join(year.to_string());
    names(&root).iter().any(|month| {
        let month = root.join(month);
        names(&month).iter().any(|day| names(&month.join(day)).iter().any(|name| enough(name)))
    })
}

/// The Codex Recap while Codex offers it (December and January).
pub fn recap(homes: &Homes, version: &str, now: DateTime<Local>) -> Option<News> {
    // Only the 2026 recap exists; a later one may work differently.
    let year = match now.month() {
        12 => now.year(),
        1 => now.year() - 1,
        _ => return None,
    };
    if year != 2026 || !version_at_least(version, RECAP_VERSION) || !recap_worthwhile(&homes.codex, year) {
        return None;
    }
    let config: toml::Table = std::fs::read_to_string(homes.codex.join("config.toml")).ok().and_then(|c| c.parse().ok()).unwrap_or_default();
    let seen = config.get("tui").and_then(|tui| tui.get(format!("recap_{year}_seen"))).and_then(toml::Value::as_bool);
    Some(News {
        id: format!("recap:{year}"),
        agent: BackendKind::Codex,
        title: format!("Your {year} Codex Recap"),
        body: "Your year in Codex".into(),
        button: "Watch now".into(),
        seen: seen == Some(true),
        action: Action::Recap,
    })
}

const HELIUM: &str = "gemini-helium";

/// The Gemini Helium card, in Antigravity's words, once agy offers it and another model is on.
pub fn helium<'a>(mut models: impl Iterator<Item = &'a str>, current: &str) -> Option<News> {
    (!current.starts_with(HELIUM) && models.any(|id| id.starts_with(HELIUM))).then(|| News {
        id: "model:gemini-helium".into(),
        agent: BackendKind::Agy,
        title: "Introducing Gemini Helium".into(),
        body: "The next evolution of Gemini models for efficient, fast tasks.".into(),
        button: "Switch to Helium".into(),
        seen: false,
        action: Action::Model(HELIUM),
    })
}

/// Card locations of agy's TUI NUX cards (`showableNux` locations 10 and 12).
fn nux_location_ok(v: &Value) -> bool {
    match v {
        Value::String(s) => matches!(s.as_str(), "CASCADE_NUX_LOCATION_MANAGER_BOTTOM_LEFT" | "CASCADE_NUX_LOCATION_CHAT_PANEL_BANNER"),
        Value::Number(n) => matches!(n.as_i64(), Some(10 | 12)),
        _ => false,
    }
}

fn nux_text(v: &Value) -> &str {
    v.as_str().unwrap_or_default().trim()
}

/// The NUX cards agy's TUI shows, as `nux:<uid>` news items, skipping IDs agy already dismissed
/// (`dismissed` from `cache/nux_state.json`) and expired, wrong-client or newer-version cards.
pub fn agy_nux_list(value: &Value, dismissed: &BTreeSet<i64>, version: &str, today: &str) -> Vec<News> {
    let list = value["cascadeNuxes"].as_array().or_else(|| value["cascade_nuxes"].as_array());
    let mut out = Vec::new();
    for item in list.into_iter().flatten() {
        let uid = item["uid"].as_i64().or_else(|| nux_text(&item["uid"]).parse::<i64>().ok());
        let Some(uid) = uid.filter(|u| *u >= 0) else { continue };
        if dismissed.contains(&uid) || !nux_location_ok(&item["location"]) {
            continue;
        }
        let trig_ok = match &item["trigger"] {
            Value::Null => true,
            Value::Number(n) => n.as_i64() == Some(0),
            Value::String(s) => s.is_empty() || s == "NUX_TRIGGER_UNSPECIFIED",
            _ => false,
        };
        if !trig_ok {
            continue;
        }
        let title = nux_text(&item["title"]);
        let body = nux_text(&item["body"]);
        if title.is_empty() && body.is_empty() {
            continue;
        }
        let f = &item["filter"];
        let wrong_list = |key: &str, want: &str| {
            f[key].as_array().is_some_and(|a| !a.is_empty() && !a.iter().any(|v| v == want))
        };
        if wrong_list("clients", "NUX_CLIENT_ANTIGRAVITY") || wrong_list("subclients", "cli") {
            continue;
        }
        let exp_date: String = nux_text(&f["expirationDate"]).chars().take(10).collect();
        if exp_date.len() == 10 && exp_date.as_bytes()[4] == b'-' && exp_date.as_bytes()[7] == b'-' && today > exp_date.as_str() {
            continue;
        }
        if let (Some(min_t), Some(inst_t)) = (triplet(nux_text(&f["versionFilter"]["minVersion"])), triplet(version))
            && inst_t < min_t
        {
            continue;
        }
        let more_url = nux_text(&item["learnMoreUrl"]);
        let raw_url = if more_url.is_empty() { nux_text(&item["learn_more_url"]) } else { more_url };
        let url = if (raw_url.starts_with("https://") || raw_url.starts_with("http://"))
            && !raw_url.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            Some(raw_url.chars().take(2000).collect())
        } else {
            None
        };
        let more = nux_text(&item["learnMoreButtonText"]);
        let button = if url.is_some() {
            if more.is_empty() { "Learn more".to_owned() } else { more.to_owned() }
        } else {
            "Got it".to_owned()
        };
        out.push(News {
            id: format!("nux:{uid}"),
            agent: BackendKind::Agy,
            title: if title.is_empty() { "Antigravity".to_owned() } else { title.chars().take(200).collect() },
            body: body.chars().take(TEXT_MAX).collect(),
            button,
            seen: false,
            action: Action::Nux(url),
        });
    }
    out
}

const AGY_NUX_URL: &str = "https://daily-cloudcode-pa.googleapis.com/v1internal/cascadeNuxes?page_size=1000";

/// Fetches agy's pending TUI NUX cards once, read-only, using agy's OAuth access token (never
/// refreshed or written by us) and the headers agy itself sends. `None` when the token is missing
/// or expired or the fetch fails (`Some([])` means fetched and nothing is pending). Blocks: run on
/// a worker thread. Each id is shown once through `Prefs::dismissed_news`.
pub fn agy_nuxes(version: &str) -> Option<Vec<News>> {
    let home = crate::storage::home()?;
    let dir = home.join(".gemini").join("antigravity-cli");
    let cred: Value = serde_json::from_slice(&std::fs::read(dir.join("antigravity-oauth-token-unified")).ok()?).ok()?;
    let token = nux_text(&cred["token"]["access_token"]);
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return None;
    }
    if let Some(exp) = cred["token"]["expiry"].as_str().filter(|s| !s.is_empty())
        && let Ok(exp) = DateTime::parse_from_rfc3339(exp)
        && exp <= chrono::Utc::now()
    {
        return None;
    }
    let state: Value = std::fs::read(dir.join("cache").join("nux_state.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let dismissed: BTreeSet<i64> = state["dismissed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_i64().or_else(|| nux_text(v).parse().ok()))
        .collect();
    let v = triplet(version).unwrap_or([1, 0, 0]);
    let ua = format!("antigravity/cli/{}.{}.{}", v[0], v[1], v[2]);
    let auth = format!("Bearer {token}");
    let mut headers = vec![("Authorization", auth.as_str()), ("User-Agent", ua.as_str()), ("Accept-Encoding", "identity")];
    let method = cred["auth_method"].as_str().unwrap_or("");
    if method.is_empty() || method == "consumer" {
        headers.push(("X-Aicode-Account-Track", "consumer"));
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
    let value = runtime.block_on(crate::orbit::direct_api::get_json_with_headers(AGY_NUX_URL, &headers)).ok()?;
    let today = Local::now().format("%Y-%m-%d").to_string();
    Some(agy_nux_list(&value, &dismissed, version, &today))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(time: &str) -> DateTime<Local> {
        DateTime::parse_from_rfc3339(time).unwrap().with_timezone(&Local)
    }

    fn homes(dir: &Path) -> Homes {
        Homes { claude_json: dir.join(".claude.json"), codex: dir.join(".codex"), username: String::new() }
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(version_at_least("2.1.352 (Claude Code)", LETTER_VERSION));
        assert!(version_at_least("codex-cli 0.180.0", RECAP_VERSION));
        assert!(!version_at_least("2.1.112 (Claude Code)", LETTER_VERSION));
        assert!(!version_at_least("Installed", LETTER_VERSION));
    }

    #[test]
    fn a_newer_cli_is_announced_once_per_version() {
        let news = update(BackendKind::Claude, "2.1.354 (Claude Code)", "2.1.360").unwrap();
        assert_eq!((news.id.as_str(), news.action.clone()), ("update:claude:2.1.360", Action::Update));
        assert!(news.body.contains("2.1.354"));
        assert_ne!(update(BackendKind::Claude, "2.1.354", "2.2.0").unwrap().id, news.id, "the next version is a new card");
        assert!(update(BackendKind::Claude, "2.1.360", "2.1.360").is_none());
        assert!(update(BackendKind::Codex, "codex-cli 0.200.0", "0.199.9").is_none());
        assert!(update(BackendKind::Codex, "not a version", "0.199.9").is_none());
        assert!(update(BackendKind::Agy, "1.0.0", "2.0.0").is_none(), "agy has no public version feed");
    }

    #[test]
    fn a_prerelease_is_not_the_latest() {
        assert_eq!(stable_version(&json!({"version": "3.0.1"})).as_deref(), Some("3.0.1"));
        assert_eq!(stable_version(&json!({"version": "0.201.0-beta.1"})), None);
        assert_eq!(stable_version(&json!({"message": "Not found"})), None);
    }

    #[test]
    fn the_letter_reads_like_claude_code_shows_it() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let now = at("2026-12-22T12:00:00Z");
        let flag = json!({
            "id": "holiday-test", "name": "letter", "from": "2026-12-21T11:15:00-08:00", "until": "2027-01-03T16:00:00-08:00",
            "pages": "Dear {name|friend},\n\nThank you.\n\nThe team",
            "details": " \nMore usage.\n\n```\n{claude|╌╌ ✻ ╌╌}\n```\n\nP.S. **Stickers**.",
            "footer": "Terms: [example.com/t](https://example.com/t)   \n \n",
            "link": {"label": "Claim your stickers"},
            "ifHeld": {"id": "grant-1", "words": {"details": "A reset: [example.com/r](https://example.com/r)"}},
        });
        let write = |state: Value| std::fs::write(&homes.claude_json, state.to_string()).unwrap();
        assert!(letter(&homes, "2.1.354", now).is_none(), "no state file");
        write(json!({"cachedGrowthBookFeatures": {"tengu_x": flag}}));
        let news = letter(&homes, "2.1.354", now).unwrap();
        assert_eq!((news.id.as_str(), news.seen), ("letter:holiday-test", false));
        assert_eq!(
            news.action,
            Action::Letter {
                front: "Dear friend,\n\nThank you.\n\nThe team".into(),
                back: "More usage.\n\n---\n\nP.S. Stickers.\n\nTerms: [example.com/t](https://example.com/t)".into(),
                claim: "Claim your stickers".into(),
            }
        );
        let named = Homes { username: "sam".into(), ..super::tests::homes(dir.path()) };
        let Some(News { action: Action::Letter { front, .. }, .. }) = letter(&named, "2.1.354", now) else { panic!("no letter") };
        assert!(front.starts_with("Dear sam,"), "the username without a Claude name");
        assert!(letter(&homes, "2.1.351", now).is_none(), "a Claude Code without /letter");
        assert!(letter(&homes, "2.1.354", at("2026-12-21T19:14:59Z")).is_none());
        assert!(letter(&homes, "2.1.354", at("2027-01-04T00:00:00Z")).is_none());
        write(json!({
            "seenVividSundaeId": "holiday-test", "oauthAccount": {"displayName": "Sam"},
            "cachedFeatureFlags": {"a": flag, "b": {"grantId": "grant-1"}},
        }));
        let news = letter(&homes, "2.1.354", now).unwrap();
        assert!(news.seen);
        let Action::Letter { front, back, .. } = news.action else { panic!("not a letter") };
        assert!(front.starts_with("Dear Sam,"));
        assert!(back.starts_with("A reset: ["), "the words for a held grant");
        write(json!([]));
        assert!(letter(&homes, "2.1.354", now).is_none());
    }

    #[test]
    fn the_recap_follows_codex_own_rule() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let now = at("2026-12-22T12:00:00Z");
        let rollout = |day: u32, n: u32| {
            let folder = homes.codex.join(format!("sessions/2026/11/{day:02}"));
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("rollout-2026-11-{day:02}T10-00-0{n}-x.jsonl")), "").unwrap();
        };
        for day in 1..=4 {
            (1..=3).for_each(|n| rollout(day, n));
        }
        assert!(recap(&homes, "codex-cli 0.179.0", now).is_none(), "four days are not enough");
        rollout(5, 1);
        assert!(!recap(&homes, "codex-cli 0.179.0", now).unwrap().seen);
        assert!(recap(&homes, "codex-cli 0.178.9", now).is_none());
        assert!(recap(&homes, "codex-cli 0.179.0", at("2027-02-02T12:00:00Z")).is_none());
        assert!(recap(&homes, "codex-cli 0.179.0", at("2027-12-22T12:00:00Z")).is_none());
        std::fs::write(homes.codex.join("config.toml"), "[tui]\nrecap_2026_seen = true\n").unwrap();
        assert!(recap(&homes, "codex-cli 0.179.0", now).unwrap().seen);
    }

    #[test]
    fn agy_nux_cards_follow_agy_and_skip_dismissed() {
        let payload = json!({"cascadeNuxes": [
            {"uid": 73, "location": "CASCADE_NUX_LOCATION_MANAGER_BOTTOM_LEFT", "title": "Auto is now the default agent mode", "body": "Press Shift+Tab.", "filter": {"subclients": ["cli"], "expirationDate": "2026-12-31", "versionFilter": {"minVersion": "1.5.7"}}},
            {"uid": 88, "location": 10, "title": "Helium"},
            {"uid": 89, "location": "CASCADE_NUX_LOCATION_TOOLBAR", "title": "Toolbar"},
            {"uid": 90, "location": 12, "trigger": 3, "title": "Triggered"},
            {"uid": 91, "location": 12, "title": "Expired", "filter": {"expirationDate": "2026-12-20"}},
            {"uid": 92, "location": 12, "title": "Needs newer", "filter": {"versionFilter": {"minVersion": "1.7.0"}}},
            {"uid": 93, "location": 12, "title": "Link card", "learnMoreUrl": "https://antigravity.google/docs", "learnMoreButtonText": "Read docs"}
        ]});
        let dismissed = BTreeSet::from([88]);
        let list = agy_nux_list(&payload, &dismissed, "1.6.3", "2026-12-22");
        assert_eq!(list.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), vec!["nux:73", "nux:93"]);
        assert_eq!(list[0].title, "Auto is now the default agent mode");
        assert_eq!((list[0].button.as_str(), list[0].action.clone()), ("Got it", Action::Nux(None)));
        assert_eq!(list[1].action, Action::Nux(Some("https://antigravity.google/docs".into())));
        assert_eq!(list[1].button, "Read docs");
        assert!(agy_nux_list(&payload, &BTreeSet::from([73, 88, 93]), "1.6.3", "2026-12-22").iter().all(|n| n.id != "nux:73"));
    }

    #[test]
    fn helium_is_offered_until_it_is_in_use() {
        let models = ["gemini-4-neon-high", "gemini-helium-high"];
        assert!(helium(models.into_iter(), "gemini-4-neon").is_some());
        assert!(helium(models.into_iter(), "gemini-helium-low").is_none());
        assert!(helium(models.into_iter().take(1), "").is_none());
    }
}
