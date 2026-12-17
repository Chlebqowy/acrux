//! Agent skills: the `<name>/SKILL.md` folders each agent reads, from the project and the user's
//! home, and the composer text that asks the agent to use one. Plugin and account-synced
//! Claude skills are not listed.

use std::path::{Path, PathBuf};

use crate::orbit::backend::BackendKind;
use crate::orbit::state::default_slash_commands;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// The `SKILL.md` file.
    pub path: PathBuf,
    /// Found in the project (not the user's home).
    pub project: bool,
}

/// The folders holding skill folders, as `(folder, is the project's)`; earlier ones win.
fn roots(backend: BackendKind, home: &Path, cwd: &Path) -> Vec<(PathBuf, bool)> {
    let (project, user): (&[&str], &[&str]) = match backend {
        BackendKind::Claude => (&[".claude/skills"], &[".claude/skills"]),
        BackendKind::Codex => {
            (&[".codex/skills", ".agents/skills"], &[".codex/skills", ".agents/skills", ".codex/skills/.system"])
        }
        BackendKind::Agy => (
            &[".agents/skills", ".agent/skills"],
            &[".gemini/config/skills", ".gemini/antigravity-cli/skills", ".gemini/antigravity-cli/builtin/skills"],
        ),
        BackendKind::Local | BackendKind::Kimi => (&[], &[]),
    };
    let mut roots: Vec<(PathBuf, bool)> = project.iter().map(|r| (cwd.join(r), true)).collect();
    roots.extend(user.iter().map(|r| (home.join(r), false)));
    if backend == BackendKind::Agy {
        roots.extend(subfolders(&home.join(".gemini/config/plugins")).into_iter().map(|p| (p.join("skills"), false)));
    }
    roots
}

/// Visible subfolders, sorted.
fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
        .collect();
    dirs.sort();
    dirs
}

/// The skills `backend` has in `cwd`, by name.
pub fn discover(backend: BackendKind, cwd: &str) -> Vec<Skill> {
    crate::storage::home().map_or_else(Vec::new, |home| discover_in(backend, &home, Path::new(cwd)))
}

fn discover_in(backend: BackendKind, home: &Path, cwd: &Path) -> Vec<Skill> {
    let mut skills: Vec<Skill> = Vec::new();
    for (root, project) in roots(backend, home, cwd) {
        for dir in subfolders(&root) {
            let path = dir.join("SKILL.md");
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let name = field(&text, "name").unwrap_or(folder);
            if !skills.iter().any(|s| s.name == name) {
                let description = field(&text, "description").unwrap_or_default();
                skills.push(Skill { name, description, path, project });
            }
        }
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// A front matter value: plain, quoted, or continued on indented lines (`>`, `|`).
fn field(text: &str, key: &str) -> Option<String> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let mut lines = lines.take_while(|l| l.trim() != "---");
    let first = lines.find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))?.trim();
    let mut value = if first.starts_with(['>', '|']) { String::new() } else { first.to_owned() };
    for more in lines.take_while(|l| l.starts_with([' ', '\t'])) {
        value.push(' ');
        value.push_str(more.trim());
    }
    let value = value.trim().trim_matches(['"', '\'']).to_owned();
    (!value.is_empty()).then_some(value)
}

impl Skill {
    /// The composer text that uses this skill: the agent's own syntax where it has one,
    /// otherwise a sentence naming the file. `advertised`: the agent lists `/name` itself.
    pub fn invocation(&self, backend: BackendKind, advertised: bool) -> String {
        let name = &self.name;
        // `/name` would run an Acrux or engine command instead of the skill.
        let taken = default_slash_commands().iter().any(|c| c.name == *name)
            || crate::ui::commands::find(&format!("/{name}")).is_some();
        match backend {
            BackendKind::Codex => format!("${name} "),
            BackendKind::Claude if !taken => format!("/{name} "),
            BackendKind::Agy if !taken && advertised => format!("/{name} "),
            _ => format!("Use the `{name}` skill ({}). ", self.path.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skills_are_read_per_agent_and_the_project_wins() {
        let base = std::env::temp_dir().join(format!("acrux-skills-{}", std::process::id()));
        let (home, cwd) = (base.join("home"), base.join("project"));
        let write = |dir: PathBuf, text: &str| {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("SKILL.md"), text).unwrap();
        };
        write(home.join(".claude/skills/ship"), "---\nname: ship\ndescription: user one\n---\n");
        write(cwd.join(".claude/skills/ship"), "---\nname: ship\ndescription: >\n  Ship it.\n  Now.\n---\n");
        write(home.join(".claude/skills/bare"), "no front matter");
        write(home.join(".codex/skills/.system/imagegen"), "---\nname: \"imagegen\"\n---\n");

        let claude = discover_in(BackendKind::Claude, &home, &cwd);
        assert_eq!(claude.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["bare", "ship"]);
        assert!(claude[1].project && claude[1].description == "Ship it. Now.");
        assert_eq!(claude[1].invocation(BackendKind::Claude, false), "/ship ");
        let codex = discover_in(BackendKind::Codex, &home, &cwd);
        assert_eq!(codex[0].invocation(BackendKind::Codex, false), "$imagegen ");
        assert!(discover_in(BackendKind::Local, &home, &cwd).is_empty());
        let taken = Skill { name: "usage".to_owned(), ..claude[0].clone() };
        assert!(taken.invocation(BackendKind::Claude, true).starts_with("Use the `usage` skill"));
        std::fs::remove_dir_all(base).unwrap();
    }
}
