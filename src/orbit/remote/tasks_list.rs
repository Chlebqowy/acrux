//! `tasks:list` of Orbit's bridge (`agy-pocket/bridge/shell-tools.mjs`): the commands of a folder's
//! project, so a phone's Tasks panel runs this computer's in a shell. See `ui::tasks`.

use std::path::Path;

use serde_json::{Value, json};

use super::files::resolve_dir;
use crate::ui::tasks::{self, Task};

/// `tasks:list {dir, name, file, error, tasks: [{name, command, own}]}`; an empty `cwd` means the
/// shared workspace.
pub fn reply(msg: &Value, workspace: &Path) -> Value {
    let cwd = resolve_dir(msg.get("cwd").and_then(Value::as_str).unwrap_or_default(), workspace);
    let project = tasks::find(&cwd, false);
    let dir = project.as_ref().map_or(cwd.as_path(), |p| p.dir.as_path());
    let listed: Vec<Value> = project.iter().flat_map(|p| p.slots().into_iter().filter_map(|slot| match p.task(slot)? {
        Task::Ready(launch) => {
            let command = tasks::shown(launch);
            Some(json!({ "name": slot.label().to_lowercase(), "own": command != launch.line(), "command": command }))
        }
        Task::Missing(_) => None,
    })).collect();
    json!({
        "type": "tasks:list",
        "requestId": msg.get("requestId").or_else(|| msg.get("reqId")).cloned().unwrap_or(Value::Null),
        "dir": dir.to_string_lossy(),
        "name": dir.file_name().unwrap_or_default().to_string_lossy(),
        "file": dir.join(tasks::FILE).to_string_lossy(),
        "error": project.as_ref().and_then(|p| p.problem.clone()).unwrap_or_default(),
        "tasks": listed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_projects_commands_in_the_bridge_shape() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".agents")).unwrap();
        std::fs::write(dir.path().join(tasks::FILE), r#"{"test": "make check && echo ok", "lint": "true"}"#).unwrap();
        let out = reply(&json!({ "cwd": dir.path(), "reqId": "r1" }), Path::new("."));
        assert_eq!(out["tasks"], json!([
            { "name": "test", "command": "make check && echo ok", "own": true },
            { "name": "lint", "command": "true", "own": true },
        ]));
        assert_eq!((out["requestId"].as_str(), out["error"].as_str()), (Some("r1"), Some("")));
        assert!(out["file"].as_str().unwrap().ends_with("tasks.json"));
    }
}
