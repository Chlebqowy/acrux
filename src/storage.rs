use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::{APP_ID, TESTING};

/// The folder shared with Naron's bridge; Acrux Testing shares Naron Testing's.
const SHARED: &str = if TESTING { "naron-testing" } else { "naron" };

// Integration tests link a non-cfg(test) library. Windows known folders ignore HOME.
fn test_home() -> Option<PathBuf> {
    std::env::var_os("ACRUX_TEST_CHILD")?;
    std::env::var_os("ACRUX_TEST_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
}

pub(crate) fn home() -> Option<PathBuf> {
    if let Some(root) = test_home() { return Some(root); }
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
    if let Some(root) = test_home() {
        let folder = if name == "data" { SHARED } else { APP_ID };
        return Some(root.join(name).join(folder));
    }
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

/// The folder of a cloud checkout (`cloud`, `cloud-locations`), shared with Naron's bridge:
/// `$XDG_DATA_HOME/naron/<name>` ([`SHARED`]). A checkout still in `.../orbit/<name>` or in the home folder's
/// `legacy_name` is moved there, never over or into an existing folder; whatever can't be moved
/// stays in use where it is. Those are Acrux's: Acrux Testing neither moves nor uses them.
pub(crate) fn cloud_dir(legacy_name: &str, name: &str) -> Option<PathBuf> {
    let private = private_dir("data");
    let base = match &private {
        Some(base) => base.clone(),
        None => data_home()?.join(SHARED),
    };
    let dest = base.join(name);
    let mut old = Vec::new();
    if private.is_none() && !TESTING {
        old.extend(data_home().map(|data| data.join("orbit").join(name)));
    }
    // A redirected XDG folder (a test run, a temporary profile) never moves anything, and the
    // real home folder's legacy checkout is not its business.
    let moving = !TESTING && !redirected("XDG_DATA_HOME", ".local/share");
    if moving {
        old.extend(home().map(|base| base.join(legacy_name)));
    }
    Some(settle_checkout(&dest, &old, moving))
}

/// Moves the first existing of `old` (in order) to `dest` when `moving`, then returns the folder
/// to use: `dest` once it exists, else an old one that is still there, else `dest` (to be made).
fn settle_checkout(dest: &Path, old: &[PathBuf], moving: bool) -> PathBuf {
    if moving {
        for source in old {
            if safe_to_move(source, dest) {
                let _ = move_entry(source, dest);
            }
        }
    }
    if matches!(entry_exists(dest), Ok(true)) {
        return dest.to_owned();
    }
    old.iter().find(|source| matches!(entry_exists(source), Ok(true))).map_or_else(|| dest.to_owned(), |s| s.clone())
}

/// A folder is not moved when the source or either parent is a symlink: the rename would act
/// on whatever the link points to.
fn safe_to_move(source: &Path, dest: &Path) -> bool {
    let link = |path: Option<&Path>| path.is_some_and(|p| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()));
    !link(Some(source)) && !link(source.parent()) && !link(dest.parent())
}

fn migrate_acrux(config: &Path, state: Option<&Path>) {
    if test_home().is_some() { return; }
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
    fn child_profile_resolves_all_storage_inside_its_root() {
        if crate::test_profile::isolated(|_, _| {}) { return; }
        let root = test_home().unwrap();
        assert_eq!(home().unwrap(), root);
        assert_eq!(config_dir().unwrap(), root.join("config").join(APP_ID));
        assert_eq!(state_dir().unwrap(), root.join("state").join(APP_ID));
        assert_eq!(cloud_dir(".old", "cloud").unwrap(), root.join("data").join(SHARED).join("cloud"));
    }

    #[cfg(feature = "testing")]
    #[test]
    fn acrux_testing_leaves_acrux_checkouts_alone() {
        if crate::test_profile::isolated(|_, _| {}) { return; }
        let legacy = test_home().unwrap().join(".orbit-cloud");
        checkout(&legacy, "acrux");
        let dir = cloud_dir(".orbit-cloud", "cloud").unwrap();
        assert!(dir.ends_with("naron-testing/cloud") && !dir.exists());
        assert_eq!(fs::read_to_string(legacy.join(".git/HEAD")).unwrap(), "acrux");
        assert!(config_dir().unwrap().ends_with("acrux-ai-testing"));
    }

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

    fn scratch(label: &str) -> PathBuf {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("acrux-{label}-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn checkout(dir: &Path, text: &str) {
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".git/HEAD"), text).unwrap();
    }

    #[test]
    fn an_orbit_checkout_moves_to_naron() {
        let base = scratch("cloud-move");
        let (old, dest) = (base.join("orbit/cloud"), base.join("naron/cloud"));
        checkout(&old, "mine");
        assert_eq!(settle_checkout(&dest, std::slice::from_ref(&old), true), dest);
        assert_eq!(fs::read_to_string(dest.join(".git/HEAD")).unwrap(), "mine");
        assert!(!old.exists());
        // Nothing left to move: the same answer again.
        assert_eq!(settle_checkout(&dest, &[old], true), dest);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn an_existing_naron_checkout_is_never_overwritten_or_merged() {
        let base = scratch("cloud-keep");
        let (old, dest) = (base.join("orbit/cloud"), base.join("naron/cloud"));
        checkout(&old, "old");
        checkout(&dest, "current");
        fs::write(dest.join("note.txt"), "keep").unwrap();
        assert_eq!(settle_checkout(&dest, std::slice::from_ref(&old), true), dest);
        assert_eq!(fs::read_to_string(dest.join(".git/HEAD")).unwrap(), "current");
        assert_eq!(fs::read_to_string(dest.join("note.txt")).unwrap(), "keep");
        // The old copy is set aside whole, not deleted and not merged.
        assert_eq!(fs::read_to_string(base.join("naron/legacy-backup-1/cloud/.git/HEAD")).unwrap(), "old");
        assert!(!old.exists());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_failed_move_keeps_the_old_folder_in_use() {
        let base = scratch("cloud-fail");
        let old = base.join("orbit/cloud");
        checkout(&old, "mine");
        // The destination's parent is a file, so nothing can be created there.
        fs::write(base.join("naron"), "in the way").unwrap();
        let dest = base.join("naron/cloud");
        assert_eq!(settle_checkout(&dest, std::slice::from_ref(&old), true), old);
        assert_eq!(fs::read_to_string(old.join(".git/HEAD")).unwrap(), "mine");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_redirected_data_folder_moves_nothing_but_keeps_using_the_old_checkout() {
        let base = scratch("cloud-redirect");
        let (old, dest) = (base.join("orbit/cloud"), base.join("naron/cloud"));
        checkout(&old, "mine");
        assert_eq!(settle_checkout(&dest, std::slice::from_ref(&old), false), old);
        assert!(old.join(".git/HEAD").exists() && !dest.exists());
        assert_eq!(settle_checkout(&dest, &[base.join("orbit/none")], false), dest);
        fs::remove_dir_all(base).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_checkout_behind_a_symlink_is_not_moved() {
        use std::os::unix::fs::symlink;
        let base = scratch("cloud-link");
        let real = base.join("elsewhere/cloud");
        checkout(&real, "mine");
        fs::create_dir_all(base.join("orbit")).unwrap();
        let (old, dest) = (base.join("orbit/cloud"), base.join("naron/cloud"));
        symlink(&real, &old).unwrap();
        assert_eq!(settle_checkout(&dest, std::slice::from_ref(&old), true), old);
        assert!(!dest.exists() && real.join(".git/HEAD").exists());
        // The same when the parent folder is the link.
        fs::remove_file(&old).unwrap();
        fs::remove_dir(base.join("orbit")).unwrap();
        symlink(base.join("elsewhere"), base.join("orbit")).unwrap();
        assert_eq!(settle_checkout(&dest, std::slice::from_ref(&old), true), old);
        assert!(!dest.exists() && real.join(".git/HEAD").exists());
        fs::remove_dir_all(base).unwrap();
    }
}
