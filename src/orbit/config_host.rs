//! Acrux's whole config in a Git repository: its own branch (by default `acrux-config` of the
//! agent setup repository), holding `config.toml`, `prefs.toml`, the theme files and the
//! dotfiles folder. Bridge tokens and this machine's tabs never leave it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::orbit::config::AppConfig;
use crate::ui::prefs::Prefs;

pub const DEFAULT_BRANCH: &str = "acrux-config";
const FILES: [&str; 4] = ["config.toml", "prefs.toml", "custom-theme.toml", "theme.toml"];

/// Set when a pull replaced the files: the app reloads them before it would save over them.
static PULLED: AtomicBool = AtomicBool::new(false);

pub fn take_pulled() -> bool {
    PULLED.swap(false, Ordering::SeqCst)
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(dir).env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    let out = cmd.output().map_err(|e| format!("git: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() { Ok(text.trim().to_owned()) } else { Err(format!("git {}: {}", args[0], text.trim())) }
}

/// The repository to use: `url`, else the origin of `~/.claude`.
fn repository(url: &str) -> Result<String, String> {
    if !url.trim().is_empty() {
        return Ok(url.trim().to_owned());
    }
    let claude = crate::storage::home().ok_or("No home folder")?.join(".claude");
    git(&claude, &["remote", "get-url", "origin"]).map_err(|_| "Enter a repository: ~/.claude has no origin".to_owned())
}

/// The local checkout at the remote branch's state (empty if the branch is new).
fn checkout(url: &str, branch: &str) -> Result<PathBuf, String> {
    checkout_in("config-repo", "acrux-config", url, branch)
}

/// `checkout` in the config folder's `folder`; `example` names a good branch in the error.
pub(crate) fn checkout_in(folder: &str, example: &str, url: &str, branch: &str) -> Result<PathBuf, String> {
    let branch = branch.trim();
    // As Orbit's bridge (`config-host.mjs`) checks it: a branch of its own, and a plain ref name.
    if branch.is_empty()
        || branch.starts_with('-')
        || matches!(branch, "main" | "master")
        || branch.contains(char::is_whitespace)
        || branch.contains(['~', '^', ':', '?', '*', '[', '\\'])
        || branch.contains("..")
        || branch.contains("@{")
    {
        return Err(format!("Use a branch of its own, such as {example}"));
    }
    let dir = crate::config_dir().ok_or("No config folder")?.join(folder);
    // A fresh clone each time: nothing local to merge or to go stale.
    if dir.exists() {
        remove_tree(&dir).map_err(|e| format!("Could not clear {}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    git(&dir, &["init", "-q"])?;
    git(&dir, &["remote", "add", "origin", &repository(url)?])?;
    let exists = !git(&dir, &["ls-remote", "--heads", "origin", branch])?.is_empty();
    if exists {
        git(&dir, &["fetch", "-q", "--depth", "1", "origin", branch])?;
        git(&dir, &["checkout", "-q", "-b", branch, "FETCH_HEAD"])?;
    } else {
        git(&dir, &["checkout", "-q", "--orphan", branch])?;
    }
    Ok(dir)
}

/// Git marks its objects read-only, which Windows refuses to delete.
fn remove_tree(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() && !path.is_symlink() {
            remove_tree(&path)?;
        } else {
            let mut perms = std::fs::symlink_metadata(&path)?.permissions();
            if perms.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                std::fs::set_permissions(&path, perms)?;
            }
            std::fs::remove_file(&path)?;
        }
    }
    std::fs::remove_dir(dir)
}

/// Names that look like secrets are never uploaded from the dotfiles folder.
pub(super) fn secret(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == ".git" || n.starts_with(".env") || n.starts_with("id_") || n.contains("history")
        || ["key", "token", "secret", "credential", "password", ".pem", ".netrc", ".ssh"].iter().any(|s| n.contains(s))
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if secret(&name.to_string_lossy()) || entry.file_type()?.is_symlink() {
            continue;
        }
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &to.join(&name))?;
        } else {
            std::fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

/// `prefs` without what belongs to this machine alone.
fn portable(mut prefs: Prefs) -> Prefs {
    for peer in &mut prefs.peers {
        peer.token.clear();
    }
    prefs.tabs.clear();
    prefs.parked_sessions.clear();
    prefs.active = 0;
    prefs.recent_files.clear();
    prefs.git_repos.clear();
    prefs.recent_repos.clear();
    prefs
}

/// Downloaded prefs, keeping this machine's tokens, tabs and folders.
fn merged(mut remote: Prefs, local: &Prefs) -> Prefs {
    for peer in &mut remote.peers {
        if let Some(own) = local.peers.iter().find(|p| p.url == peer.url) {
            peer.token.clone_from(&own.token);
        }
    }
    remote.tabs.clone_from(&local.tabs);
    remote.active = local.active;
    remote.recent_files.clone_from(&local.recent_files);
    remote.git_repos.clone_from(&local.git_repos);
    remote.recent_repos.clone_from(&local.recent_repos);
    remote.dotfiles.clone_from(&local.dotfiles);
    remote.config_repo.clone_from(&local.config_repo);
    remote.config_branch.clone_from(&local.config_branch);
    remote
}

fn parse_config(text: &str) -> Result<AppConfig, String> {
    toml::from_str(text).map_err(|e| format!("Invalid config.toml: {e}"))
}

pub fn push(prefs: &Prefs, dotfiles: Option<PathBuf>) -> Result<String, String> {
    let config = crate::config_dir().ok_or("No config folder")?;
    let dir = checkout(&prefs.config_repo, &prefs.config_branch)?;
    let err = |e: std::io::Error| e.to_string();
    for name in FILES {
        let from = config.join(name);
        if name == "prefs.toml" {
            let text = toml::to_string_pretty(&portable(prefs.clone())).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(name), text).map_err(err)?;
        } else if name == "config.toml" && from.is_file() {
            // Rewritten, so fields this version dropped (an old bridge token) are not uploaded.
            let cfg = parse_config(&std::fs::read_to_string(&from).map_err(err)?)?;
            let text = toml::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(name), text).map_err(err)?;
        } else if from.is_file() {
            std::fs::copy(from, dir.join(name)).map_err(err)?;
        }
    }
    if let Some(from) = dotfiles.filter(|d| d.is_dir()) {
        let to = dir.join("dotfiles");
        if to.exists() {
            remove_tree(&to).map_err(err)?;
        }
        copy_tree(&from, &to).map_err(err)?;
    }
    git(&dir, &["add", "-A"])?;
    if git(&dir, &["status", "--porcelain"])?.is_empty() {
        return Ok("The repository already has this config.".to_owned());
    }
    git(&dir, &["commit", "-q", "-m", "Acrux config"])?;
    git(&dir, &["push", "-q", "origin", &format!("HEAD:{}", prefs.config_branch.trim())])?;
    Ok(format!("Uploaded to branch {}.", prefs.config_branch.trim()))
}

/// Replaces the local files with the branch's (each old one is kept as `*.bak`).
pub fn pull(prefs: &Prefs, dotfiles: Option<PathBuf>) -> Result<String, String> {
    let config = crate::config_dir().ok_or("No config folder")?;
    let dir = checkout(&prefs.config_repo, &prefs.config_branch)?;
    if !dir.join("config.toml").is_file() {
        return Err("That branch holds no Acrux config yet: upload first".to_owned());
    }
    let err = |e: std::io::Error| e.to_string();
    // Validate both documents before replacing any local files.
    parse_config(&std::fs::read_to_string(dir.join("config.toml")).map_err(err)?)?;
    let prefs_path = dir.join("prefs.toml");
    let new_prefs = if prefs_path.is_file() {
        let text = std::fs::read_to_string(prefs_path).map_err(err)?;
        let remote: Prefs = toml::from_str(&text).map_err(|e| e.to_string())?;
        Some(toml::to_string_pretty(&merged(remote, prefs)).map_err(|e| e.to_string())?)
    } else {
        None
    };
    // `theme.toml` is chezmoi's here, so it is only filled in where missing.
    for name in FILES {
        let (from, to) = (dir.join(name), config.join(name));
        if !from.is_file() || (name == "theme.toml" && to.exists()) {
            continue;
        }
        if to.exists() {
            std::fs::copy(&to, config.join(format!("{name}.bak"))).map_err(err)?;
        }
        if name == "prefs.toml" {
            if let Some(text) = &new_prefs {
                std::fs::write(&to, text).map_err(err)?;
            }
        } else {
            std::fs::copy(&from, &to).map_err(err)?;
        }
    }
    if let Some(to) = dotfiles
        && dir.join("dotfiles").is_dir()
    {
        copy_tree(&dir.join("dotfiles"), &to).map_err(err)?;
    }
    PULLED.store(true, Ordering::SeqCst);
    Ok("Downloaded and applied.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::prefs::Peer;

    #[test]
    fn malformed_config_is_rejected_instead_of_syncing_defaults() {
        assert!(parse_config("[invalid").is_err());
    }

    #[test]
    fn tokens_stay_on_this_machine() {
        let mut local = Prefs::default();
        local.peers.push(Peer { url: "u".into(), token: "hush".into(), ..Peer::default() });
        let up = portable(local.clone());
        assert!(up.peers[0].token.is_empty());
        assert_eq!(merged(up, &local).peers[0].token, "hush");
        assert!(secret(".env.local") && secret("id_ed25519") && secret(".bash_history"));
        assert!(!secret(".bashrc") && !secret("settings.json"));
    }
}
