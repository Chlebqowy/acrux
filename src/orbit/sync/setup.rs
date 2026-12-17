//! Directional agent setup sync. Git owns checkout, merge, and conflict handling.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{SyncReport, first_line, host_name, run_git, sync_lock};
use crate::orbit::config::AppConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SetupAgent {
    #[default]
    Claude,
    Gemini,
    Codex,
}

impl SetupAgent {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Gemini, Self::Codex];

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Gemini => "Gemini",
            Self::Codex => "Codex",
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Self::Claude => ".claude",
            Self::Gemini => ".gemini",
            Self::Codex => ".codex",
        }
    }

    pub fn branch(self, cfg: &AppConfig) -> &str {
        let (stored, fallback) = match self {
            Self::Claude => (&cfg.claude_branch, "main"),
            Self::Gemini => (&cfg.gemini_branch, "gemini"),
            Self::Codex => (&cfg.codex_branch, "codex"),
        };
        let branch = stored.trim();
        if branch.is_empty() { fallback } else { branch }
    }

    pub(super) fn enabled(self, cfg: &AppConfig) -> bool {
        self == cfg.setup_base_agent
            || match self {
                Self::Claude => cfg.sync_claude,
                Self::Gemini => cfg.sync_gemini,
                Self::Codex => cfg.sync_codex,
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchDirection {
    IntoBase,
    ToOther,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupJob {
    Both,
    Pull,
    Push,
    Status,
    Merge(BranchDirection),
}

pub(super) fn uses_legacy_targets(cfg: &AppConfig) -> bool {
    cfg.setup_base_agent == SetupAgent::Claude
        && cfg.sync_claude
        && cfg.sync_gemini
        && !cfg.sync_codex
}

pub fn config_sync(cfg: &AppConfig, job: SetupJob) -> SyncReport {
    let Ok(_guard) = sync_lock().try_lock() else {
        return report(false, "Sync already in progress".to_owned());
    };
    run(cfg, job)
}

pub(super) fn run(cfg: &AppConfig, job: SetupJob) -> SyncReport {
    let Some(home) = crate::storage::home() else {
        return report(false, "No home folder".to_owned());
    };
    run_at(&home, cfg, job)
}

fn report(ok: bool, details: String) -> SyncReport {
    SyncReport {
        ok,
        summary: if ok { "Config sync complete" } else { "Config sync could not finish" }
            .to_owned(),
        details,
    }
}

fn run_at(home: &Path, cfg: &AppConfig, job: SetupJob) -> SyncReport {
    let base = cfg.setup_base_agent;
    let base_dir = home.join(base.folder());
    let targets: Vec<_> = std::iter::once(base)
        .chain(SetupAgent::ALL.into_iter().filter(|agent| *agent != base && agent.enabled(cfg)))
        .collect();
    if job == SetupJob::Status {
        return report(
            true,
            targets
                .iter()
                .map(|agent| {
                    let dir = home.join(agent.folder());
                    let status = if dir.join(".git").exists() {
                        git(&dir, &["status", "--short", "--branch"])
                            .map(|s| {
                                format!(
                                    "{} · {} changes",
                                    first_line(&s),
                                    s.lines().count().saturating_sub(1)
                                )
                            })
                            .unwrap_or_else(|error| error)
                    } else {
                        "No Git repository".to_owned()
                    };
                    format!("~/{0} ({1}): {status}", agent.folder(), agent.branch(cfg))
                })
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }

    let origin = cfg.setup_repo_url.trim();
    let remote = if origin.is_empty() {
        if !base_dir.join(".git").exists() {
            return report(
                false,
                format!("Enter a repository URL. ~/{} has no origin.", base.folder()),
            );
        }
        match git(&base_dir, &["remote", "get-url", "origin"]) {
            Ok(url) => url,
            Err(_) => {
                return report(
                    false,
                    format!("Enter a repository URL. ~/{} has no origin.", base.folder()),
                );
            }
        }
    } else {
        origin.to_owned()
    };
    if let SetupJob::Merge(direction) = job {
        let result = merge_branches(
            &base_dir,
            &remote,
            base.branch(cfg),
            cfg.setup_merge_branch.trim(),
            direction,
        );
        return match result {
            Ok(details) => report(true, details),
            Err(error) => report(false, error),
        };
    }

    let mut branches = std::collections::BTreeSet::new();
    for agent in &targets {
        let branch = agent.branch(cfg);
        if !branches.insert(branch) {
            return report(
                false,
                format!("Use separate branches for each enabled agent. {branch} is used twice."),
            );
        }
    }
    let mut ok = true;
    let mut details = Vec::new();
    for agent in targets {
        let branch = agent.branch(cfg);
        let dir = home.join(agent.folder());
        if !dir.is_dir() {
            details.push(format!("~/{0}: folder is missing", agent.folder()));
            ok &= agent != base;
            continue;
        }
        match sync_target(home, &dir, &remote, agent, branch, base, base.branch(cfg), job) {
            Ok(result) => details.push(format!("~/{0} ({branch}): {result}", agent.folder())),
            Err(error) => {
                ok = false;
                details.push(format!("~/{0} ({branch}): {error}", agent.folder()));
                if agent == base {
                    break;
                }
            }
        }
    }
    if ok
        && job == SetupJob::Both
        && cfg.auto_publish_lite_branches
        && !super::is_derived_branch(base.branch(cfg))
    {
        let (portable_ok, result) = super::sync_portable_branches(cfg, &remote);
        ok &= portable_ok;
        details.push(format!("[portable] {result}"));
    }
    report(ok, details.join("\n"))
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let (ok, out) = run_git(dir, args);
    if ok { Ok(out) } else { Err(format!("git {}: {}", args[0], first_line(&out))) }
}

fn branch_ref(dir: &Path, branch: &str) -> Result<String, String> {
    if branch.starts_with('-') || branch == "HEAD" {
        return Err(format!("Invalid branch name: {branch}"));
    }
    let name = format!("refs/heads/{branch}");
    git(dir, &["check-ref-format", &name]).map_err(|_| format!("Invalid branch name: {branch}"))?;
    Ok(name)
}

pub(super) fn assert_checkout(dir: &Path, branch: &str) -> Result<(), String> {
    let checked = git(dir, &["branch", "--show-current"])?;
    if checked != branch {
        return Err(format!("Check out {branch} in this config folder first."));
    }
    for state in ["MERGE_HEAD", "CHERRY_PICK_HEAD", "rebase-merge", "rebase-apply"] {
        let path = PathBuf::from(git(dir, &["rev-parse", "--git-path", state])?);
        if dir.join(path).exists() {
            return Err("Finish the Git operation already in progress first.".to_owned());
        }
    }
    Ok(())
}

fn fetch(dir: &Path, remote: &str, branch: &str) -> Result<Option<String>, String> {
    let reference = branch_ref(dir, branch)?;
    if git(dir, &["ls-remote", "--heads", "--", remote, &reference])?.is_empty() {
        return Ok(None);
    }
    git(dir, &["fetch", "--no-tags", "--", remote, &reference])?;
    git(dir, &["rev-parse", "--verify", "FETCH_HEAD^{commit}"]).map(Some)
}

#[allow(clippy::too_many_arguments)]
fn sync_target(
    home: &Path,
    dir: &Path,
    remote: &str,
    agent: SetupAgent,
    branch: &str,
    base_agent: SetupAgent,
    base: &str,
    job: SetupJob,
) -> Result<String, String> {
    let reference = branch_ref(dir, branch)?;
    if !dir.join(".git").exists() {
        git(dir, &["init", "--initial-branch", branch])?;
        git(dir, &["remote", "add", "origin", remote])?;
    }
    assert_checkout(dir, branch)?;
    if job != SetupJob::Pull && !run_git(dir, &["diff", "--cached", "--quiet"]).0 {
        return Err(
            "Commit or unstage existing staged edits before pushing setup files.".to_owned()
        );
    }
    let remote_commit = fetch(dir, remote, branch)?;
    match (job, remote_commit.as_deref()) {
        (SetupJob::Pull | SetupJob::Both, Some(commit)) => {
            git(dir, &["merge", "--ff-only", commit])?;
        }
        (SetupJob::Pull, None) => return Err(format!("Remote branch {branch} does not exist.")),
        (SetupJob::Push, Some(commit)) => {
            git(dir, &["merge-base", "--is-ancestor", commit, "HEAD"]).map_err(|_| {
                format!("Local {branch} is behind or diverged. Pull & apply first.")
            })?;
        }
        _ => {}
    }
    if job == SetupJob::Pull {
        return Ok("Applied remote changes".to_owned());
    }
    if agent != base_agent {
        super::rules::mirror_base_instructions_to_target(home, base_agent, agent);
    }
    if job == SetupJob::Both
        && branch != base
        && let Some(base_commit) = fetch(dir, remote, base)?
    {
        merge_local(dir, &base_commit)?;
        if agent != base_agent {
            super::rules::mirror_base_instructions_to_target(home, base_agent, agent);
        }
    }
    stage_setup(dir, agent)?;
    let (clean, _) = run_git(dir, &["diff", "--cached", "--quiet"]);
    if !clean {
        let message = format!("Sync {} setup ({})", agent.label(), host_name());
        git(dir, &["commit", "-m", &message])?;
    }
    let to = format!("HEAD:{reference}");
    git(dir, &["push", "--", remote, &to])?;
    Ok("Pushed setup branch".to_owned())
}

fn setup_path(agent: SetupAgent, path: &str) -> bool {
    use crate::orbit::config_host::secret;

    if path.split('/').any(|name| {
        let lower = name.to_ascii_lowercase();
        secret(name)
            || matches!(
                lower.as_str(),
                "auth.json" | "oauth.json" | "sessions" | "cache" | "logs" | "brain"
            )
    }) {
        return false;
    }
    let (root, nested) = path.split_once('/').unwrap_or((path, ""));
    if nested.is_empty() {
        return matches!(
            path,
            ".gitignore"
                | ".gitattributes"
                | "AGENTS.md"
                | "README.md"
                | "installed-tools.md"
                | "projects-index.md"
        ) || match agent {
            SetupAgent::Claude => matches!(path, "CLAUDE.md" | "settings.json"),
            SetupAgent::Gemini => {
                matches!(path, "GEMINI.md" | "settings.json" | "sync-from-claude.ps1")
            }
            SetupAgent::Codex => path == "config.toml",
        };
    }
    matches!(root, "agents" | "commands" | "guides" | "hooks" | "plugins" | "rules" | "skills")
        || (agent == SetupAgent::Gemini && path.starts_with("config/plugins/claude-setup/"))
}

pub(super) fn stage_setup(dir: &Path, agent: SetupAgent) -> Result<(), String> {
    if !run_git(dir, &["diff", "--cached", "--quiet"]).0 {
        return Err(
            "Commit or unstage existing staged edits before pushing setup files.".to_owned()
        );
    }
    let files = git(dir, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    let paths: Vec<_> = files
        .split('\0')
        .filter(|path| setup_path(agent, path) && !dir.join(path).is_symlink())
        .collect();
    for path in &paths {
        let file = dir.join(path);
        if matches!(*path, "config.toml" | "settings.json") && file.is_file() {
            let text = std::fs::read_to_string(&file).map_err(|error| error.to_string())?;
            let value = if *path == "config.toml" {
                let value = toml::from_str::<toml::Value>(&text)
                    .map_err(|_| format!("Invalid setup file: {path}"))?;
                serde_json::to_value(value).map_err(|_| format!("Invalid setup file: {path}"))?
            } else {
                serde_json::from_str(&text).map_err(|_| format!("Invalid setup file: {path}"))?
            };
            if contains_credentials(&value) {
                return Err(format!("Move inline credentials out of {path} before pushing."));
            }
        }
    }
    for chunk in paths.chunks(32) {
        let args: Vec<_> = ["--literal-pathspecs", "add", "-A", "--"]
            .into_iter()
            .chain(chunk.iter().copied())
            .collect();
        git(dir, &args)?;
    }
    Ok(())
}

fn contains_credentials(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(entries) => entries.iter().any(|(key, value)| {
            let key = key.to_ascii_lowercase().replace(['_', '-'], "");
            let private = matches!(
                key.as_str(),
                "apikey"
                    | "xapikey"
                    | "authorization"
                    | "token"
                    | "accesstoken"
                    | "refreshtoken"
                    | "clientsecret"
                    | "password"
                    | "privatekey"
                    | "bearertoken"
            ) || ["apikey", "authtoken", "accesstoken", "refreshtoken", "bearertoken", "clientsecret"]
                .iter().any(|suffix| key.ends_with(suffix));
            let literal = value.as_str().is_some_and(|text| {
                let text = text.trim();
                !text.is_empty() && !text.strip_prefix("${").and_then(|name| name.strip_suffix('}'))
                    .is_some_and(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
            });
            (private && literal) || contains_credentials(value)
        }),
        serde_json::Value::Array(items) => items.iter().any(contains_credentials),
        _ => false,
    }
}

fn merge_local(dir: &Path, commit: &str) -> Result<(), String> {
    if let Err(error) = git(dir, &["merge", "--no-edit", commit]) {
        if run_git(dir, &["rev-parse", "--verify", "MERGE_HEAD"]).0 {
            git(dir, &["merge", "--abort"])?;
        }
        return Err(error);
    }
    Ok(())
}

fn merge_branches(
    dir: &Path,
    remote: &str,
    base: &str,
    other: &str,
    direction: BranchDirection,
) -> Result<String, String> {
    if other.is_empty() || base == other {
        return Err("Enter a branch different from the base branch.".to_owned());
    }
    if !dir.join(".git").exists() {
        return Err("Link the base config folder to Git with Pull & apply or Commit & push first."
            .to_owned());
    }
    let base_ref = branch_ref(dir, base)?;
    let other_ref = branch_ref(dir, other)?;
    assert_checkout(dir, base)?;
    if !git(dir, &["status", "--porcelain", "--untracked-files=no"])?.is_empty() {
        return Err("Commit local changes to the base branch before merging.".to_owned());
    }
    let base_commit = fetch(dir, remote, base)?;
    if let Some(commit) = base_commit {
        if direction == BranchDirection::ToOther {
            git(dir, &["merge-base", "--is-ancestor", &commit, "HEAD"])
                .map_err(|_| format!("Local {base} is behind or diverged. Pull & apply first."))?;
        } else {
            git(dir, &["merge", "--ff-only", &commit])?;
        }
    }
    let other_commit = fetch(dir, remote, other)?;
    let push_base = format!("HEAD:{base_ref}");
    let push_other = format!("HEAD:{other_ref}");
    match direction {
        BranchDirection::IntoBase => {
            let commit =
                other_commit.ok_or_else(|| format!("Remote branch {other} does not exist."))?;
            merge_local(dir, &commit)?;
            git(dir, &["push", "--", remote, &push_base])?;
        }
        BranchDirection::Both => {
            if let Some(commit) = other_commit {
                merge_local(dir, &commit)?;
            }
            git(dir, &["push", "--atomic", "--", remote, &push_base, &push_other])?;
        }
        BranchDirection::ToOther => {
            if let Some(commit) = other_commit {
                let base_tip = git(dir, &["rev-parse", "--verify", "HEAD"])?;
                let work = tempfile::tempdir().map_err(|error| error.to_string())?;
                let path =
                    work.path().to_str().ok_or("Temporary path is not representable in Git")?;
                git(dir, &["worktree", "add", "--detach", path, &commit])?;
                let result = merge_local(work.path(), &base_tip)
                    .and_then(|()| git(work.path(), &["push", "--", remote, &push_other]));
                let cleanup = git(dir, &["worktree", "remove", path]);
                result?;
                cleanup?;
            } else {
                git(dir, &["push", "--", remote, &push_other])?;
            }
        }
    }
    Ok(format!("Branch sync complete: {base} and {other}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo(parent: &Path, name: &str) -> PathBuf {
        let dir = parent.join(name);
        fs::create_dir(&dir).unwrap();
        git(&dir, &["init", "--initial-branch", "codex"]).unwrap();
        git(&dir, &["config", "user.name", "Acrux Test"]).unwrap();
        git(&dir, &["config", "user.email", "acrux@example.invalid"]).unwrap();
        dir
    }

    #[test]
    fn pull_and_push_use_the_agent_branch_and_skip_runtime_data() {
        let home = tempfile::tempdir().unwrap();
        let local = repo(home.path(), ".codex");
        let upstream = repo(home.path(), "upstream");
        // A separate bare repo lets the test exercise normal push rules.
        let bare = home.path().join("remote.git");
        git(home.path(), &["init", "--bare", bare.to_str().unwrap()]).unwrap();
        let cfg = AppConfig {
            setup_base_agent: SetupAgent::Codex,
            sync_claude: false,
            sync_gemini: false,
            setup_repo_url: bare.to_str().unwrap().to_owned(),
            auto_publish_lite_branches: false,
            ..AppConfig::default()
        };
        fs::write(local.join("config.toml"), "model = 'first'").unwrap();
        fs::write(local.join("auth.json"), "{}").unwrap();
        fs::create_dir(local.join("sessions")).unwrap();
        fs::write(local.join("sessions/saved.jsonl"), "{}").unwrap();
        let pushed = run_at(home.path(), &cfg, SetupJob::Push);
        assert!(pushed.ok, "{}", pushed.details);
        assert_eq!(git(&bare, &["ls-tree", "--name-only", "codex"]).unwrap(), "config.toml");

        git(&upstream, &["fetch", "--", &cfg.setup_repo_url, "refs/heads/codex"]).unwrap();
        git(&upstream, &["merge", "--ff-only", "FETCH_HEAD"]).unwrap();
        fs::write(upstream.join("config.toml"), "model = 'second'").unwrap();
        git(&upstream, &["commit", "-am", "Change model"]).unwrap();
        git(&upstream, &["push", "--", &cfg.setup_repo_url, "HEAD:refs/heads/codex"]).unwrap();
        let pulled = run_at(home.path(), &cfg, SetupJob::Pull);
        assert!(pulled.ok, "{}", pulled.details);
        assert_eq!(fs::read_to_string(local.join("config.toml")).unwrap(), "model = 'second'");
        assert!(local.join("auth.json").is_file());
    }

    #[test]
    fn conflicted_merge_leaves_base_clean() {
        let home = tempfile::tempdir().unwrap();
        let local = repo(home.path(), ".codex");
        let bare = home.path().join("remote.git");
        let remote = bare.to_str().unwrap();
        git(home.path(), &["init", "--bare", remote]).unwrap();
        let config = local.join("config.toml");
        fs::write(&config, "model = 'start'").unwrap();
        git(&local, &["add", "config.toml"]).unwrap();
        git(&local, &["commit", "-m", "Start"]).unwrap();
        git(&local, &["switch", "-c", "portable"]).unwrap();
        fs::write(&config, "model = 'portable'").unwrap();
        git(&local, &["commit", "-am", "Portable model"]).unwrap();
        git(&local, &["switch", "codex"]).unwrap();
        fs::write(&config, "model = 'desktop'").unwrap();
        git(&local, &["commit", "-am", "Desktop model"]).unwrap();
        git(&local, &["push", "--", remote, "codex", "portable"]).unwrap();

        assert!(
            merge_branches(&local, remote, "codex", "portable", BranchDirection::IntoBase).is_err()
        );
        assert_eq!(fs::read_to_string(config).unwrap(), "model = 'desktop'");
        assert_eq!(git(&local, &["status", "--porcelain"]).unwrap(), "");
        assert!(!local.join(".git/MERGE_HEAD").exists());
    }

    #[test]
    fn recognizes_credentials_in_structured_settings() {
        assert!(contains_credentials(
            &serde_json::json!({"service": {"api_key": "example-value"}})
        ));
        assert!(!contains_credentials(
            &serde_json::json!({"api_key": "${API_KEY}", "env_key": "API_KEY"})
        ));
        assert!(contains_credentials(
            &serde_json::json!({"env": {"ANTHROPIC_AUTH_TOKEN": "fixture-value"}})
        ));
    }

    #[test]
    fn shared_staging_ignores_runtime_and_stops_before_staging_credentials() {
        let home = tempfile::tempdir().unwrap();
        let dir = repo(home.path(), ".claude");
        fs::write(dir.join("CLAUDE.md"), "Shared instructions").unwrap();
        fs::write(dir.join("auth.json"), "{}").unwrap();
        fs::write(dir.join("settings.json"), r#"{"env":{"ANTHROPIC_API_KEY":"fixture"}}"#).unwrap();
        assert!(stage_setup(&dir, SetupAgent::Claude).is_err());
        assert_eq!(git(&dir, &["diff", "--cached", "--name-only"]).unwrap(), "");
        fs::write(dir.join("settings.json"), "{}").unwrap();
        stage_setup(&dir, SetupAgent::Claude).unwrap();
        assert_eq!(git(&dir, &["diff", "--cached", "--name-only"]).unwrap(), "CLAUDE.md\nsettings.json");
    }

    #[test]
    fn config_sync_mirrors_claude_rules_into_split_gemini_files() {
        let home = tempfile::tempdir().unwrap();
        let claude = home.path().join(".claude");
        let gemini = home.path().join(".gemini");
        fs::create_dir(&claude).unwrap();
        fs::create_dir(&gemini).unwrap();
        for (dir, branch) in [(&claude, "main"), (&gemini, "gemini")] {
            git(dir, &["init", "--initial-branch", branch]).unwrap();
            git(dir, &["config", "user.name", "Acrux Test"]).unwrap();
            git(dir, &["config", "user.email", "acrux@example.invalid"]).unwrap();
        }
        let bare = home.path().join("remote.git");
        git(home.path(), &["init", "--bare", bare.to_str().unwrap()]).unwrap();
        let big = format!("# Section One\n{}\n# Section Two\nShort.\n", "line of rule text here.\n".repeat(1200));
        fs::write(claude.join("CLAUDE.md"), big).unwrap();

        let cfg = AppConfig {
            setup_base_agent: SetupAgent::Claude,
            sync_claude: true,
            sync_gemini: true,
            sync_codex: false,
            setup_repo_url: bare.to_str().unwrap().to_owned(),
            auto_publish_lite_branches: false,
            ..AppConfig::default()
        };
        let rep = run_at(home.path(), &cfg, SetupJob::Push);
        assert!(rep.ok, "{}", rep.details);

        let rules_dir = gemini.join("config/plugins/claude-setup/rules");
        let files: Vec<_> = fs::read_dir(&rules_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
            .collect();
        assert!(files.len() >= 3, "expected split files, got {}", files.len());
        for path in &files {
            assert!(
                fs::metadata(path).unwrap().len() as usize <= super::super::GEMINI_RULE_FILE_LIMIT,
                "{} exceeded 22 KB",
                path.display()
            );
        }
        assert!(
            fs::read_to_string(gemini.join("GEMINI.md"))
                .unwrap()
                .contains("Global rules come from the claude-setup plugin")
        );
    }
}
