use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::APP_ID;

fn home() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    if let Some(path) =
        std::env::var_os("HOME").map(PathBuf::from).filter(|path| path.is_absolute())
    {
        return Some(path);
    }
    dirs::home_dir()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn xdg(variable: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home().map(|path| path.join(fallback)))
}

fn private_dir(name: &str) -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        std::env::var_os("ACRUX_PRIVATE_FILES").map(|path| PathBuf::from(path).join(name))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = name;
        None
    }
}

fn config_home() -> Option<PathBuf> {
    #[cfg(any(windows, target_os = "macos"))]
    return dirs::config_dir();
    #[cfg(not(any(windows, target_os = "macos")))]
    xdg("XDG_CONFIG_HOME", ".config")
}

fn data_home() -> Option<PathBuf> {
    #[cfg(windows)]
    return dirs::data_local_dir();
    #[cfg(target_os = "macos")]
    return dirs::data_dir();
    #[cfg(not(any(windows, target_os = "macos")))]
    xdg("XDG_DATA_HOME", ".local/share")
}

fn state_home() -> Option<PathBuf> {
    #[cfg(windows)]
    return dirs::data_local_dir();
    #[cfg(target_os = "macos")]
    return dirs::data_dir().map(|path| path.join("State"));
    #[cfg(not(any(windows, target_os = "macos")))]
    xdg("XDG_STATE_HOME", ".local/state")
}

/// Whether an XDG variable's `value` points somewhere other than `default` under the home folder.
fn elsewhere(value: Option<OsString>, home: &Path, default: &str) -> bool {
    value.map(PathBuf::from).is_some_and(|path| path.is_absolute() && path != home.join(default))
}

/// Legacy files are only moved into the default folders: a redirected one (a test run, a
/// temporary profile) must never take the real files with it.
fn redirected(variable: &str, default: &str) -> bool {
    cfg!(not(any(windows, target_os = "macos")))
        && home().is_some_and(|home| elsewhere(std::env::var_os(variable), &home, default))
}

pub(crate) fn config_dir() -> Option<PathBuf> {
    let path = private_dir("config").or_else(|| config_home().map(|base| base.join(APP_ID)))?;
    migrate_acrux(&path, state_path().as_deref());
    Some(path)
}

fn state_path() -> Option<PathBuf> {
    private_dir("state").or_else(|| state_home().map(|base| base.join(APP_ID)))
}

pub(crate) fn state_dir() -> Option<PathBuf> {
    config_dir();
    state_path()
}

pub(crate) fn cloud_dir(legacy_name: &str, name: &str) -> Option<PathBuf> {
    let path =
        private_dir("data").or_else(|| data_home().map(|base| base.join("orbit")))?.join(name);
    let Some(source) = home().map(|base| base.join(legacy_name)) else {
        return Some(path);
    };
    if redirected("XDG_DATA_HOME", ".local/share") {
        return Some(path);
    }
    if move_entry(&source, &path).is_err() && source.exists() && !path.exists() {
        return Some(source);
    }
    Some(path)
}

fn migrate_acrux(config: &Path, state: Option<&Path>) {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        if redirected("XDG_CONFIG_HOME", ".config") || redirected("XDG_STATE_HOME", ".local/state") {
            return;
        }
        let Some(legacy) = home().map(|base| base.join(".config").join(APP_ID)) else { return };
        let entries = match fs::read_dir(&legacy) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => {
                eprintln!("Could not read {}: {error}", legacy.display());
                return;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    eprintln!("Could not read an entry in {}: {error}", legacy.display());
                    continue;
                }
            };
            let name = entry.file_name();
            let folder = match name.to_str() {
                Some(
                    "crash.log" | "last-session.json" | "paused-state.json" | "sessions.json"
                    | "usage-limits.json",
                ) => state.unwrap_or(config),
                _ => config,
            };
            let _ = move_entry(&entry.path(), &folder.join(name));
        }
        // Remove the old directory only if every entry was moved.
        if legacy != config {
            let _ = fs::remove_dir(&legacy);
        }
    });
}

fn move_entry(source: &Path, target: &Path) -> io::Result<()> {
    let result = move_entry_inner(source, target);
    if let Err(error) = &result {
        eprintln!("Could not move {} to {}: {error}", source.display(), target.display());
    }
    result
}

fn move_entry_inner(source: &Path, target: &Path) -> io::Result<()> {
    if source == target || !entry_exists(source)? {
        return Ok(());
    }
    let parent = target.parent().expect("storage paths have a parent");
    fs::create_dir_all(parent)?;
    // The target may be another spelling of the source on a case-insensitive filesystem.
    if entry_exists(target)? {
        if fs::canonicalize(source)? == fs::canonicalize(target)? {
            return Ok(());
        }
        let backup = reserve_backup(parent)?;
        let saved = backup.join(source.file_name().expect("legacy entries have a name"));
        fs::rename(source, &saved).inspect_err(|_| {
            let _ = fs::remove_dir(&backup);
        })?;
        eprintln!(
            "Kept existing {} and moved the legacy copy to {}",
            target.display(),
            saved.display()
        );
        return Ok(());
    }
    match fs::rename(source, target) {
        Err(error) if error.kind() == io::ErrorKind::NotFound && !entry_exists(source)? => Ok(()),
        result => result,
    }
}

fn entry_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn reserve_backup(parent: &Path) -> io::Result<PathBuf> {
    for number in 1.. {
        let backup = parent.join(format!("legacy-backup-{number}"));
        match fs::create_dir(&backup) {
            Ok(()) => return Ok(backup),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn only_a_folder_other_than_the_default_counts_as_redirected() {
        let home = Path::new("/home/u");
        let value = |v: &str| Some(OsString::from(v));
        assert!(!elsewhere(None, home, ".config"));
        assert!(!elsewhere(value("relative"), home, ".config"));
        assert!(!elsewhere(value("/home/u/.config/"), home, ".config"));
        assert!(elsewhere(value("/tmp/profile"), home, ".config"));
    }

    #[test]
    fn moves_a_checkout_and_keeps_conflicting_files() -> io::Result<()> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let base =
            std::env::temp_dir().join(format!("acrux-storage-{}-{stamp}", std::process::id()));
        fs::create_dir(&base)?;

        let legacy = base.join("legacy");
        let target = base.join("new");
        fs::create_dir_all(legacy.join("cloud/.git"))?;
        fs::write(legacy.join("cloud/.git/HEAD"), "checkout")?;
        fs::create_dir(&target)?;
        fs::write(legacy.join("prefs.toml"), "old")?;
        fs::write(target.join("prefs.toml"), "current")?;

        move_entry_inner(&legacy.join("cloud"), &target.join("cloud"))?;
        move_entry_inner(&legacy.join("prefs.toml"), &target.join("prefs.toml"))?;
        move_entry_inner(&legacy.join("cloud"), &target.join("cloud"))?;

        assert_eq!(fs::read_to_string(target.join("cloud/.git/HEAD"))?, "checkout");
        assert_eq!(fs::read_to_string(target.join("prefs.toml"))?, "current");
        assert_eq!(fs::read_to_string(target.join("legacy-backup-1/prefs.toml"))?, "old");
        assert_eq!(fs::read_dir(legacy)?.count(), 0);
        fs::remove_dir_all(base)
    }
}
