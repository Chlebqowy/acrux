//! A peer tab's skills: asked of the linked computer (`skills:list`) instead of read from this
//! one's disk. [`Fetch`] is the request in flight, polled by the menus each frame.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::link::{PeerLink, Reply};
use crate::orbit::backend::BackendKind;
use crate::orbit::skills::Skill;

/// How long a peer gets before the menu says it isn't answering.
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(Debug, Clone)]
pub enum Loaded {
    Loading,
    Ready(Vec<Skill>),
    Failed(String),
}

#[derive(Debug)]
pub struct Fetch {
    reply: Reply,
    since: Instant,
    state: Loaded,
}

impl Fetch {
    pub fn start(link: &PeerLink, backend: BackendKind, cwd: &str) -> Self {
        let reply = link.request(json!({ "type": "skills:list", "backend": backend.short_label(), "cwd": cwd }));
        Self { reply, since: Instant::now(), state: Loaded::Loading }
    }

    /// The state now; takes the reply when it has come.
    pub fn poll(&mut self) -> &Loaded {
        if matches!(self.state, Loaded::Loading) {
            match self.reply.take() {
                Some(Ok(reply)) => self.state = Loaded::Ready(parse(&reply)),
                Some(Err(why)) => {
                    self.state = Loaded::Failed(format!("The linked computer couldn't list its skills: {why}"));
                }
                None if self.since.elapsed() > PATIENCE => {
                    self.state = Loaded::Failed("The linked computer didn't answer. It may be too old to list skills.".to_owned());
                }
                None => {}
            }
        }
        &self.state
    }
}

/// `skills:list {skills: [{name, description, path, project}]}`.
pub fn parse(reply: &Value) -> Vec<Skill> {
    reply["skills"].as_array().into_iter().flatten().filter_map(|row| {
        Some(Skill {
            name: row["name"].as_str()?.to_owned(),
            description: row["description"].as_str().unwrap_or_default().to_owned(),
            path: PathBuf::from(row["path"].as_str().unwrap_or_default()),
            project: row["project"].as_bool().unwrap_or(false),
        })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_hosts_rows_and_skips_nameless_ones() {
        let skills = parse(&json!({ "type": "skills:list", "skills": [
            { "name": "deploy", "description": "Ship it", "path": "/r/.claude/skills/deploy/SKILL.md", "project": true },
            { "description": "no name" },
        ] }));
        assert_eq!(skills.len(), 1);
        assert_eq!((skills[0].name.as_str(), skills[0].project), ("deploy", true));
        assert!(parse(&json!({})).is_empty());
    }

    #[test]
    fn a_reply_turns_loading_into_ready_and_an_error_into_failed() {
        let ready = |reply| Fetch { reply, since: Instant::now(), state: Loaded::Loading };
        let mut ok = ready(Reply::ready(json!({ "skills": [{ "name": "a" }] })));
        assert!(matches!(ok.poll(), Loaded::Ready(found) if found.len() == 1));
        let (tx, rx) = std::sync::mpsc::channel::<Result<Value, String>>();
        drop(tx);
        let mut lost = ready(Reply::from_receiver(rx));
        assert!(matches!(lost.poll(), Loaded::Failed(_)));
    }
}
