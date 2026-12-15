//! `skills:list` of Orbit's bridge (`agy-pocket/bridge/skills.mjs`, `server.mjs`): the skills an
//! agent has in a folder of this computer, so a phone's `/skills` menu lists this machine's.

use std::path::Path;

use serde_json::{Value, json};

use super::files::resolve_dir;
use crate::orbit::backend::BackendKind;
use crate::orbit::skills::{self, Skill};

/// `skills:list {requestId, skills: [{name, description, path, project}]}`. An unknown agent
/// has no skills, as in the bridge; an empty `cwd` means the shared workspace.
pub fn reply(msg: &Value, workspace: &Path) -> Value {
    let backend = msg.get("backend").and_then(Value::as_str).and_then(BackendKind::parse);
    let cwd = resolve_dir(msg.get("cwd").and_then(Value::as_str).unwrap_or_default(), workspace);
    let found = backend.map_or_else(Vec::new, |kind| skills::discover(kind, &cwd.to_string_lossy()));
    json!({
        "type": "skills:list",
        "requestId": msg.get("requestId").or_else(|| msg.get("reqId")).cloned().unwrap_or(Value::Null),
        "skills": found.iter().map(skill_json).collect::<Vec<_>>(),
    })
}

fn skill_json(skill: &Skill) -> Value {
    json!({
        "name": skill.name,
        "description": skill.description,
        "path": skill.path.to_string_lossy(),
        "project": skill.project,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_project_skills_in_the_bridge_shape() {
        let dir = std::env::temp_dir().join(format!("acrux-skills-list-{}", std::process::id()));
        let skill = dir.join(".claude/skills/demo");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: demo\ndescription: Does a thing\n---\nbody").unwrap();
        let out = reply(&json!({ "type": "skills:list", "backend": "claude", "cwd": dir, "reqId": "r1" }), Path::new("."));
        let first = out["skills"].as_array().unwrap().iter().find(|s| s["name"] == "demo").unwrap();
        assert_eq!((first["description"].as_str(), first["project"].as_bool()), (Some("Does a thing"), Some(true)));
        assert!(first["path"].as_str().unwrap().ends_with("SKILL.md"));
        assert_eq!(out["requestId"], "r1");
        let none = reply(&json!({ "backend": "nonsense", "cwd": dir }), Path::new("."));
        assert_eq!(none["skills"], json!([]));
        let _ = std::fs::remove_dir_all(dir);
    }
}
