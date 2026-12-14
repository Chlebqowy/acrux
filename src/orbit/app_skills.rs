//! Acrux skills: agent-facing guides to the app (`assets/acrux-skills/*.md`), compiled in and
//! written at first use to `<state>/acrux-skills` as a Claude Code plugin
//! (`.claude-plugin/plugin.json` + `skills/<name>/SKILL.md`), stamped with this version.
//!
//! Every agent's `[Acrux runtime]` note lists them with their paths; Claude also loads the folder
//! with `--plugin-dir`, so they are real `/acrux:<name>` skills there. Nothing goes into the
//! agents' own config folders. Ported from Orbit's `bridge/server.mjs` (`installOrbitSkills`).
//!
//! A change to a command, setting, screen or flow updates the matching guide in the same commit;
//! the tests below fail when a `/command` of `ui::commands::COMMANDS` is missing from them.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The guides, by name (the file name without `.md`).
pub const GUIDES: &[(&str, &str)] = &[
    ("overview", include_str!("../../assets/acrux-skills/overview.md")),
    ("commands", include_str!("../../assets/acrux-skills/commands.md")),
    ("main-window", include_str!("../../assets/acrux-skills/main-window.md")),
    ("tool-tabs", include_str!("../../assets/acrux-skills/tool-tabs.md")),
    ("settings", include_str!("../../assets/acrux-skills/settings.md")),
    ("connections", include_str!("../../assets/acrux-skills/connections.md")),
];

/// The plugin's name, so Claude shows the guides as `/acrux:<name>`.
const PLUGIN: &str = "acrux";

/// One guide, split into its frontmatter and body.
#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    pub name: String,
    pub description: String,
    pub body: String,
}

/// Splits `---\nname: …\ndescription: …\n---\nbody`. `None` when the frontmatter is missing.
pub fn parse(text: &str) -> Option<Guide> {
    let rest = text.replace("\r\n", "\n");
    let rest = rest.strip_prefix("---\n")?;
    let (header, body) = rest.split_once("\n---\n")?;
    let field = |key: &str| {
        header.lines().find_map(|l| {
            l.strip_prefix(key)?.strip_prefix(':').map(|v| v.trim().to_owned())
        })
    };
    Some(Guide { name: field("name")?, description: field("description")?, body: body.trim().to_owned() })
}

/// The installed plugin folder, or `None` without a state or config folder.
pub fn root() -> Option<PathBuf> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        let dir = crate::state_dir().or_else(crate::config_dir)?;
        // The single file the guides replaced.
        let _ = std::fs::remove_file(dir.join("ACRUX_CAPABILITIES.md"));
        let root = dir.join("acrux-skills");
        install(&root, env!("CARGO_PKG_VERSION")).ok()?;
        Some(root)
    })
    .clone()
}

/// Writes the plugin to `root` (only files that changed) and removes guides that are gone.
/// Returns the guides with the path of each `SKILL.md`.
pub fn install(root: &Path, version: &str) -> std::io::Result<Vec<(Guide, PathBuf)>> {
    let skills = root.join("skills");
    std::fs::create_dir_all(&skills)?;
    let mut out = Vec::new();
    for (name, text) in GUIDES {
        let Some(guide) = parse(text) else { continue };
        let file = skills.join(name).join("SKILL.md");
        let content = format!(
            "---\nname: {name}\ndescription: {}\n---\n\n_Written for Acrux {version}._\n\n{}\n",
            guide.description, guide.body
        );
        write_if_changed(&file, &content)?;
        out.push((guide, file));
    }
    if let Ok(entries) = std::fs::read_dir(&skills) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !GUIDES.iter().any(|(n, _)| name.to_str() == Some(n)) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    let manifest = serde_json::json!({
        "name": PLUGIN,
        "version": version,
        "description": "Guides to the Acrux desktop app: commands, windows, tabs, settings and connections.",
    });
    write_if_changed(
        &root.join(".claude-plugin").join("plugin.json"),
        &format!("{}\n", serde_json::to_string_pretty(&manifest).unwrap_or_default()),
    )?;
    Ok(out)
}

fn write_if_changed(file: &Path, content: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(file).ok().as_deref() == Some(content) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, content)
}

/// The note's sentence about the guides: where they are and what each covers.
pub fn note_section(root: Option<&Path>) -> String {
    let place = root.map_or_else(
        || "skills/<name>/SKILL.md".to_owned(),
        |r| r.join("skills").join("<name>").join("SKILL.md").display().to_string(),
    );
    let list: Vec<String> = GUIDES
        .iter()
        .filter_map(|(_, text)| parse(text))
        .map(|g| format!("{}: {}", g.name, g.description))
        .collect();
    format!(
        "Acrux skills, guides to this app (before answering a question about Acrux or telling the user where something is, read {place}): {}",
        list.join("; ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_parse_and_match_their_names() {
        for (name, text) in GUIDES {
            let g = parse(text).unwrap_or_else(|| panic!("{name}: no frontmatter"));
            assert_eq!(&g.name, name);
            assert!((20..=250).contains(&g.description.len()), "{name}: description length");
            assert!(g.body.len() > 200, "{name}: body too short");
        }
    }

    #[test]
    fn install_writes_a_stamped_plugin_and_drops_stale_guides() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join("skills").join("gone");
        std::fs::create_dir_all(&stale).unwrap();
        let written = install(dir.path(), "9.8.7").unwrap();
        assert_eq!(written.len(), GUIDES.len());
        assert!(!stale.exists());
        let first = std::fs::read_to_string(&written[0].1).unwrap();
        assert!(first.starts_with("---\nname: overview\n"));
        assert!(first.contains("_Written for Acrux 9.8.7._"));
        let manifest = std::fs::read_to_string(dir.path().join(".claude-plugin/plugin.json")).unwrap();
        assert!(manifest.contains("\"version\": \"9.8.7\""));
    }

    #[test]
    fn note_names_every_guide() {
        let note = note_section(Some(Path::new("/x")));
        for (name, _) in GUIDES {
            assert!(note.contains(&format!("{name}: ")), "{name} missing from the note");
        }
    }

    /// Every app `/command` is documented, so a new one can't ship without its guide line.
    #[test]
    fn every_app_command_is_documented() {
        let all: String = GUIDES.iter().map(|(_, t)| *t).collect();
        for c in crate::ui::commands::COMMANDS {
            let Some(word) = c.slash.split_whitespace().next() else { continue };
            assert!(all.contains(&format!("`{word}")), "{word} ({}) is in no guide", c.title);
        }
    }
}
