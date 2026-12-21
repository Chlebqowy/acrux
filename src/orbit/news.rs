//! What Claude Code and Codex announce at start, for Acrux to announce too: the letter from the
//! Claude Code team (`/letter`) and the yearly Codex Recap. Copied from Naron's bridge
//! (`agy-pocket/bridge/news.mjs`). Only the CLIs' own files are read; nothing is fetched or
//! written. The letter's words come from Claude Code's cached feature flags, so its window and
//! text are always Anthropic's.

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
    fn helium_is_offered_until_it_is_in_use() {
        let models = ["gemini-4-neon-high", "gemini-helium-high"];
        assert!(helium(models.into_iter(), "gemini-4-neon").is_some());
        assert!(helium(models.into_iter(), "gemini-helium-low").is_none());
        assert!(helium(models.into_iter().take(1), "").is_none());
    }
}
