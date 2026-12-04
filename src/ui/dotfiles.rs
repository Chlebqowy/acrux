//! An optional folder of dotfiles used only inside Acrux (Settings > General). Terminals and
//! the editor read the files found there instead of the ones in the home folder, which are
//! never touched; whatever the folder lacks stays as usual.
//!
//! Layout, as in a home folder: `.bashrc` (Git Bash, WSL, bash), `.zshrc` (zsh), `profile.ps1`
//! (PowerShell), `init.cmd` (Command Prompt), `.config/micro/` (editor and `micro`).

use std::path::PathBuf;
use std::sync::RwLock;

static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Applies the setting (empty = none; a leading `~` is the home folder).
pub fn set(text: &str) {
    let text = text.trim();
    let path = match (text.strip_prefix('~'), dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches(['/', '\\'])),
        _ => PathBuf::from(text),
    };
    if let Ok(mut dir) = DIR.write() {
        *dir = (!text.is_empty()).then_some(path);
    }
}

/// The folder itself, if set (it may not exist yet).
pub fn folder() -> Option<PathBuf> {
    DIR.read().ok()?.clone()
}

/// `name` inside the dotfiles folder, if the folder is set and has it.
pub fn find(name: &str) -> Option<PathBuf> {
    let path = DIR.read().ok()?.as_ref()?.join(name);
    path.exists().then_some(path)
}
