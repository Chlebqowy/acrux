//! Acrux's windows, the process side. Every window is a process of its own, so window managers
//! treat them as separate windows and one that crashes takes no other with it. They share the
//! settings; what a window has open is its own, in `<state>/windows`:
//!
//! * `N.lock`: held (an OS file lock) by the process showing window N for as long as it lives.
//! * `N.toml`: its tabs and panels (`ui::prefs` writes it), its title and when it was closed.
//! * `N.inbox/`: messages from other windows ([`Message`]).
//! * `claim.lock`: held while looking at or handing out the numbers.
//!
//! Without a claimed window (tests, demos, Meissa) everything here does nothing. What the app
//! does with its windows is `ui::windows`.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::orbit::backend::BackendKind;
use crate::ui::prefs::SavedTab;

/// Windows closed this close together were closed together (a logout), so they come back together.
const TOGETHER_MS: u64 = 10_000;
/// A window's file this young may belong to one that is just starting.
const STARTING: Duration = Duration::from_secs(15);
/// How long to wait for a process that is closing to let go of its window.
const TAKEOVER: Duration = Duration::from_secs(5);

struct Own {
    id: u32,
    dir: PathBuf,
    /// Nothing was open and nothing is left from before: tabs an older version kept in
    /// `prefs.toml` belong to this window.
    first: bool,
    /// Started for tabs that are waiting in its file.
    handed: bool,
    lock: Mutex<Option<File>>,
}

static OWN: OnceLock<Own> = OnceLock::new();
static TITLE: Mutex<String> = Mutex::new(String::new());
static CLOSING: AtomicBool = AtomicBool::new(false);
static REOPEN: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Something one window asks of another.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    /// Come to the front and show this conversation (agent, session id).
    pub show: Option<(String, String)>,
    /// Take over this tab.
    pub tab: Option<SavedTab>,
}

/// Another open window, as it last saved itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Other {
    pub id: u32,
    pub title: String,
    tabs: Vec<SavedTab>,
}

impl Other {
    /// The conversations it has open on this computer.
    pub fn sessions(&self) -> impl Iterator<Item = (BackendKind, &str)> {
        self.agent_tabs().filter_map(|(kind, tab)| Some((kind, tab.session_id.as_deref()?)))
    }

    fn agent_tabs(&self) -> impl Iterator<Item = (BackendKind, &SavedTab)> {
        self.tabs
            .iter()
            .filter(|t| t.kind == "agent" && t.peer_url.is_none())
            .filter_map(|t| Some((BackendKind::parse(&t.backend)?, t)))
    }

    pub fn uses(&self, backend: BackendKind) -> bool {
        self.agent_tabs().any(|(kind, _)| kind == backend)
    }
}

/// The parts of a window's file that are read from outside it.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Glance {
    title: String,
    closed_at: Option<u64>,
    tabs: Vec<SavedTab>,
    parked_sessions: Vec<SavedTab>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn file(dir: &Path, id: u32) -> PathBuf {
    dir.join(format!("{id}.toml"))
}

fn inbox(dir: &Path, id: u32) -> PathBuf {
    dir.join(format!("{id}.inbox"))
}

fn open_lock(path: &Path) -> io::Result<File> {
    File::options().create(true).truncate(false).write(true).open(path)
}

/// Holds off every other window's look at the numbers until dropped.
fn guard(dir: &Path) -> io::Result<File> {
    let lock = open_lock(&dir.join("claim.lock"))?;
    lock.lock()?;
    Ok(lock)
}

fn try_own(dir: &Path, id: u32) -> Option<File> {
    let lock = open_lock(&dir.join(format!("{id}.lock"))).ok()?;
    lock.try_lock().ok()?;
    Some(lock)
}

/// Whether a process shows window `id`. Only under the [`guard`]: looking takes the lock briefly.
fn live(dir: &Path, id: u32) -> bool {
    dir.join(format!("{id}.lock")).exists() && try_own(dir, id).is_none()
}

fn glance(dir: &Path, id: u32) -> Glance {
    fs::read_to_string(file(dir, id)).ok().and_then(|text| toml::from_str(&text).ok()).unwrap_or_default()
}

/// The windows with a file, in order.
fn saved(dir: &Path) -> Vec<u32> {
    let mut ids: Vec<u32> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".toml")?.parse().ok())
        .collect();
    ids.sort_unstable();
    ids
}

fn unused(dir: &Path) -> u32 {
    (1..).find(|id| !file(dir, *id).exists() && !live(dir, *id)).unwrap_or(1)
}

fn delete(dir: &Path, id: u32) {
    let _ = fs::remove_file(file(dir, id));
    let _ = fs::remove_dir_all(inbox(dir, id));
}

/// Which windows of last time come back: those that never got to close (a crash, a shutdown) and
/// those closed together with the last one. Ones closed earlier were closed for good.
fn coming_back(windows: &[(u32, Option<u64>)]) -> Vec<u32> {
    let last = windows.iter().filter_map(|(_, closed)| *closed).max().unwrap_or(0);
    windows
        .iter()
        .filter(|(_, closed)| closed.is_none_or(|at| last - at <= TOGETHER_MS))
        .map(|(id, _)| *id)
        .collect()
}

/// Makes this process a window: `wanted` if another one started it for that, else the next one.
/// The first window to open brings back last time's ([`take_reopen`]).
pub fn claim(wanted: Option<u32>) -> io::Result<()> {
    let dir = crate::state_dir().ok_or_else(|| io::Error::other("no state directory"))?.join("windows");
    fs::create_dir_all(&dir)?;
    let mut taken = None;
    if let Some(id) = wanted {
        let start = std::time::Instant::now();
        while taken.is_none() && start.elapsed() < TAKEOVER {
            let looking = guard(&dir)?;
            taken = try_own(&dir, id).map(|lock| (id, lock));
            drop(looking);
            if taken.is_none() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    let handed = taken.is_some();
    let mut first = false;
    let (id, lock) = match taken {
        Some(taken) => taken,
        None => {
            let _looking = settled_guard(&dir)?;
            let files = saved(&dir);
            let idle: Vec<u32> = files.iter().copied().filter(|id| !live(&dir, *id)).collect();
            let id = if live_ids(&dir).is_empty() {
                let windows: Vec<_> = files.iter().map(|id| (*id, glance(&dir, *id).closed_at)).collect();
                let mut back = coming_back(&windows);
                for (gone, _) in windows.iter().filter(|(id, _)| !back.contains(id)) {
                    delete(&dir, *gone);
                }
                if back.is_empty() {
                    first = true;
                    1
                } else {
                    let id = back.remove(0);
                    *locked(&REOPEN) = back;
                    id
                }
            } else {
                // One that crashed while others stayed open.
                let settled = |id: &u32| {
                    let age = fs::metadata(file(&dir, *id)).and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok());
                    age.is_some_and(|age| age > STARTING) && glance(&dir, *id).closed_at.is_none()
                };
                idle.into_iter().find(settled).unwrap_or_else(|| unused(&dir))
            };
            (id, try_own(&dir, id).ok_or_else(|| io::Error::other("window lock unavailable"))?)
        }
    };
    let _ = OWN.set(Own { id, dir, first, handed, lock: Mutex::new(Some(lock)) });
    Ok(())
}

/// The [`guard`], once no window is open that is only finishing up. Started right after quitting,
/// Acrux would otherwise take itself for a second window and not bring back the tabs.
fn settled_guard(dir: &Path) -> io::Result<File> {
    let start = std::time::Instant::now();
    loop {
        let looking = guard(dir)?;
        let open = live_ids(dir);
        let closing = !open.is_empty() && open.iter().all(|id| glance(dir, *id).closed_at.is_some());
        if !closing || start.elapsed() > TAKEOVER {
            return Ok(looking);
        }
        drop(looking);
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The open windows, going by the lock files (one may not have saved itself yet).
fn live_ids(dir: &Path) -> Vec<u32> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".lock")?.parse().ok())
        .filter(|id| live(dir, *id))
        .collect()
}

pub fn claimed() -> bool {
    OWN.get().is_some()
}

/// Whether tabs from before windows had files of their own belong to this one.
pub(crate) fn first() -> bool {
    OWN.get().is_some_and(|own| own.first)
}

/// Whether this window was started for the tabs in its file.
pub(crate) fn handed() -> bool {
    OWN.get().is_some_and(|own| own.handed)
}

pub(crate) fn own_id() -> Option<u32> {
    OWN.get().map(|own| own.id)
}

/// This window's file.
pub(crate) fn own_file() -> Option<PathBuf> {
    OWN.get().map(|own| file(&own.dir, own.id))
}

/// Lets go of the window, so that the copy started by a restart can have it.
pub(crate) fn release() {
    if let Some(own) = OWN.get() {
        locked(&own.lock).take();
    }
}

/// The name other windows list this one by.
pub(crate) fn set_title(title: &str) {
    title.clone_into(&mut locked(&TITLE));
}

/// From now on this window is saved as closed.
pub(crate) fn set_closing() {
    CLOSING.store(true, Ordering::SeqCst);
}

/// Adds what other windows need to know to this window's file.
pub(crate) fn describe(table: &mut toml::Table) {
    table.insert("title".into(), locked(&TITLE).clone().into());
    if CLOSING.load(Ordering::SeqCst) {
        table.insert("closed_at".into(), (now_ms() as i64).into());
    }
}

/// Closed with nothing left in it: it doesn't come back.
pub(crate) fn forget() {
    if let Some(own) = OWN.get() {
        delete(&own.dir, own.id);
    }
}

/// Last time's other windows, still to be started. Once.
pub(crate) fn take_reopen() -> Vec<u32> {
    std::mem::take(&mut *locked(&REOPEN))
}

/// Drops windows that shouldn't be reopened.
pub(crate) fn discard(ids: &[u32]) {
    if let Some(own) = OWN.get() {
        for id in ids {
            delete(&own.dir, *id);
        }
    }
}

/// The other open windows. Also forgets windows closed a while ago: while one stays open, closing
/// another is for good.
pub fn others() -> Vec<Other> {
    let Some(own) = OWN.get() else { return Vec::new() };
    let Ok(_looking) = guard(&own.dir) else { return Vec::new() };
    let mut list = Vec::new();
    for id in saved(&own.dir).into_iter().filter(|id| *id != own.id) {
        let seen = glance(&own.dir, id);
        if live(&own.dir, id) {
            if seen.closed_at.is_some() {
                continue;
            }
            let mut tabs = seen.tabs;
            tabs.extend(seen.parked_sessions);
            list.push(Other { id, title: seen.title, tabs });
        } else if seen.closed_at.is_some_and(|at| now_ms().saturating_sub(at) > 6 * TOGETHER_MS) {
            delete(&own.dir, id);
        }
    }
    list
}

/// Writes the file of a new window holding `tab`; [`spawn`] opens it.
pub(crate) fn prepare(tab: &SavedTab) -> io::Result<u32> {
    #[derive(Serialize)]
    struct Fresh<'a> {
        tabs: [&'a SavedTab; 1],
    }
    let own = OWN.get().ok_or_else(|| io::Error::other("windows are unavailable here"))?;
    let text = toml::to_string(&Fresh { tabs: [tab] }).map_err(io::Error::other)?;
    let _looking = guard(&own.dir)?;
    let id = unused(&own.dir);
    write_new(&own.dir, &file(&own.dir, id), &text)?;
    Ok(id)
}

/// Whole or not at all, and only for this user: drafts may be in it.
fn write_new(dir: &Path, path: &Path, text: &str) -> io::Result<()> {
    use io::Write;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(text.as_bytes())?;
    temp.persist(path)?;
    Ok(())
}

/// Starts the process for window `id`. It outlives this one.
pub(crate) fn spawn(id: u32) -> io::Result<()> {
    let mut command = crate::restart::command(Some(id))?;
    command.stdin(std::process::Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn()?;
    // Collected when it closes, or it would stay behind as a zombie.
    std::thread::Builder::new().name("acrux-window".into()).spawn(move || child.wait())?;
    Ok(())
}

pub(crate) fn send(id: u32, message: &Message) -> io::Result<()> {
    let own = OWN.get().ok_or_else(|| io::Error::other("windows are unavailable here"))?;
    let _looking = guard(&own.dir)?;
    if !live(&own.dir, id) || glance(&own.dir, id).closed_at.is_some() {
        return Err(io::Error::other("that window was closed"));
    }
    let text = toml::to_string(message).map_err(io::Error::other)?;
    let to = inbox(&own.dir, id);
    fs::create_dir_all(&to)?;
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    write_new(&own.dir, &to.join(format!("{nanos:020}-{}", own.id)), &text)
}

pub(crate) fn has_mail() -> bool {
    OWN.get().is_some_and(|own| fs::read_dir(inbox(&own.dir, own.id)).is_ok_and(|mut dir| dir.next().is_some()))
}

/// The messages that arrived, oldest first.
pub(crate) fn take_mail() -> Vec<Message> {
    let Some(own) = OWN.get() else { return Vec::new() };
    let mut paths: Vec<PathBuf> =
        fs::read_dir(inbox(&own.dir, own.id)).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| {
            let text = fs::read_to_string(path);
            let _ = fs::remove_file(path);
            toml::from_str(&text.ok()?).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_closed_together_come_back_together() {
        assert!(coming_back(&[]).is_empty());
        // Quit one after the other.
        assert_eq!(coming_back(&[(1, Some(50_000)), (2, Some(52_000))]), [1, 2]);
        // The second was closed long before the first.
        assert_eq!(coming_back(&[(1, Some(500_000)), (2, Some(52_000))]), [1]);
        // Never closed: a crash or a shutdown.
        assert_eq!(coming_back(&[(1, None), (3, None)]), [1, 3]);
    }

    #[test]
    fn a_window_is_live_while_its_lock_is_held() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!live(dir.path(), 1));
        let lock = try_own(dir.path(), 1).unwrap();
        assert!(live(dir.path(), 1) && live_ids(dir.path()) == [1]);
        assert_eq!(unused(dir.path()), 2);
        drop(lock);
        assert!(!live(dir.path(), 1) && live_ids(dir.path()).is_empty());
        assert_eq!(unused(dir.path()), 1);
    }

    #[test]
    fn messages_survive_the_trip() {
        let tab = SavedTab { kind: "agent".into(), session_id: Some("s".into()), draft: "a\n\"b\"".into(), ..Default::default() };
        let message = Message { show: Some(("claude".into(), "s".into())), tab: Some(tab) };
        assert_eq!(toml::from_str::<Message>(&toml::to_string(&message).unwrap()).unwrap(), message);
    }
}
