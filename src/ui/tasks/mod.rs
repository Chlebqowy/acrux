//! The project's commands: build, run, test, profile, debug (the inspector's Build card, keys and
//! `/task <name>`). [`detect`] finds the project around the folder in use; each command runs in a
//! terminal tab, as a program with arguments (no shell), and is reused for the next run. The
//! project's own list, `.agents/tasks.json`, which its agents keep up to date, comes first; its
//! commands are shell lines. Naron reads the same file (`bridge/shell-tools.mjs`).

mod detect;

use std::path::PathBuf;

use apphost::Launch;

use super::terminal::{self, TerminalState, TerminalStatus};
use super::{Acrux, Tab};

pub use detect::{FILE, Project, Task, find, shown};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Build,
    Run,
    Test,
    Debug,
    Profile,
    /// Another command of the project's own list (`.agents/tasks.json`), by its name.
    Named(&'static str),
}

impl Slot {
    /// The ones every project may have.
    pub const ALL: [Slot; 5] = [Slot::Build, Slot::Run, Slot::Test, Slot::Debug, Slot::Profile];

    pub fn label(self) -> &'static str {
        match self {
            Slot::Build => "Build",
            Slot::Run => "Run",
            Slot::Test => "Test",
            Slot::Debug => "Debug",
            Slot::Profile => "Profile",
            Slot::Named(name) => name,
        }
    }

    /// The command called `name` in a task list or after `/task`.
    pub fn named(name: &str) -> Self {
        // Few and short (`detect::own`), so keeping each name once for good is fine.
        static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
        if let Some(slot) = Self::ALL.into_iter().find(|slot| slot.label().eq_ignore_ascii_case(name)) {
            return slot;
        }
        let mut names = NAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let known = names.iter().copied().find(|known| *known == name);
        Self::Named(known.unwrap_or_else(|| {
            let name: &'static str = Box::leak(name.to_owned().into_boxed_str());
            names.push(name);
            name
        }))
    }

    /// Its key, as shown.
    pub fn keys(self) -> Option<String> {
        use super::commands::{COMMANDS, Run, key_label};
        COMMANDS.iter().find(|c| c.run == Run::Task(self)).map(key_label).filter(|k| !k.is_empty())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Running,
    /// Seconds it took.
    Passed(u64),
    /// The exit code, unless it was stopped.
    Failed(Option<i32>, u64),
}

#[derive(Debug, Clone)]
pub struct TaskRun {
    pub slot: Slot,
    pub outcome: Outcome,
    tab: u64,
    started: std::time::Instant,
}

#[derive(Default)]
pub struct Tasks {
    pub project: Option<Project>,
    /// Optimised builds, where the project's tool has them.
    pub release: bool,
    /// The folder `project` was looked up from.
    from: PathBuf,
    checked: f64,
    /// The latest run of each command, newest first.
    runs: Vec<TaskRun>,
}

impl Tasks {
    pub fn history(&self) -> &[TaskRun] {
        &self.runs
    }

    pub fn running(&self, slot: Slot) -> bool {
        self.runs.iter().any(|run| run.slot == slot && run.outcome == Outcome::Running)
    }
}

/// Looks the project up again: when the folder in use changed, and every two seconds for new
/// files and tools. `now`: without waiting.
pub fn refresh(acrux: &mut Acrux, now: bool) {
    let dir = acrux.work_dir();
    if !now && dir == acrux.tasks.from && acrux.now - acrux.tasks.checked < 2.0 {
        return;
    }
    let release = acrux.tasks.release;
    let project = if acrux.demo.is_some() {
        Some(detect::demo(release))
    } else {
        // A tab outside any project (a chat in the home folder) leaves the file sidebar's.
        detect::find(&dir, release).or_else(|| detect::find(&acrux.sidebar_dir(), release))
    };
    acrux.tasks.project = project;
    acrux.tasks.from = dir;
    acrux.tasks.checked = acrux.now;
}

/// `/task <name>`: one of the project's commands by name.
pub fn start_named(acrux: &mut Acrux, name: &str) {
    refresh(acrux, true);
    let slot = acrux.tasks.project.as_ref().and_then(|p| p.slots().into_iter().find(|slot| slot.label().eq_ignore_ascii_case(name)));
    match slot {
        Some(slot) => start(acrux, slot),
        None => acrux.set_toast(format!("This project has no {name} command")),
    }
}

/// Puts the request to write the project's list into the agent's composer, to look over and send.
pub fn ask_agent(acrux: &mut Acrux) {
    let Some(tab) = acrux.focused_mut().filter(|tab| tab.draft_is_empty()) else {
        acrux.set_toast("Go to a chat with an empty message first");
        return;
    };
    tab.draft = format!(
        "Find out how this project is built, run and tested, and write the commands to {} in the project folder: a JSON object of name to one-line shell command, such as {{\"build\": \"…\", \"run\": \"…\", \"test\": \"…\"}}. Check that build and test work, and keep the file up to date from now on.",
        detect::FILE
    );
    acrux.tool_focused = None;
    acrux.focus_composer = true;
}

/// Runs `slot` in its tab, or goes to it while it still runs.
pub fn start(acrux: &mut Acrux, slot: Slot) {
    if acrux.tasks.running(slot) {
        show(acrux, slot);
        acrux.set_toast(format!("{} is still running", slot.label()));
        return;
    }
    refresh(acrux, true);
    let Some(project) = &acrux.tasks.project else {
        acrux.set_toast("No project in this folder");
        return;
    };
    let launch = match project.task(slot) {
        Some(Task::Ready(launch)) => launch.clone(),
        Some(Task::Missing(what)) => {
            let what = what.clone();
            acrux.set_toast(what);
            return;
        }
        None => {
            let text = format!("{} has no {} command", project.name, slot.label().to_lowercase());
            acrux.set_toast(text);
            return;
        }
    };
    let (dir, title) = (project.dir.clone(), format!("{} · {}", slot.label(), project.name));
    let unsaved = acrux.tabs.iter().filter_map(Tab::editor).any(|ed| {
        ed.linked().is_none() && ed.is_dirty() && ed.open_path().is_some_and(|path| std::path::Path::new(path).starts_with(&dir))
    });
    let cwd = dir.to_string_lossy().into_owned();
    let old = acrux.tasks.runs.iter().find(|run| run.slot == slot).map(|run| run.tab);
    match old.and_then(|id| acrux.tabs.iter().position(|tab| tab.id == id && tab.terminal().is_some())) {
        Some(index) => {
            rerun(acrux, index, cwd, launch, title);
            acrux.select(index);
        }
        None => acrux.add_terminal(None, Some(cwd), terminal::Shell::Default, Some(launch), Some(title)),
    }
    let Some(tab) = acrux.focused().map(|tab| tab.id) else { return };
    acrux.overlay = super::Overlay::None;
    acrux.tool_focused = None;
    acrux.tasks.runs.retain(|run| run.slot != slot);
    acrux.tasks.runs.insert(0, TaskRun { slot, outcome: Outcome::Running, tab, started: std::time::Instant::now() });
    if unsaved {
        acrux.set_toast("Unsaved changes in an editor aren't included");
    }
}

/// Starts `launch` in the finished terminal of tab `index`.
fn rerun(acrux: &mut Acrux, index: usize, cwd: String, launch: Launch, title: String) {
    let ctx = acrux.ctx.clone();
    let demo = acrux.demo.is_some();
    let tab = &mut acrux.tabs[index];
    tab.title = Some(title);
    let Some(term) = tab.terminal_mut().filter(|_| !demo) else { return };
    let size = term.font_size;
    *term = TerminalState::start(cwd, terminal::Shell::Default, Some(launch), std::sync::Arc::new(move || ctx.request_repaint()));
    term.font_size = size;
}

/// Goes to the tab `slot` ran in.
pub fn show(acrux: &mut Acrux, slot: Slot) {
    let tab = acrux.tasks.runs.iter().find(|run| run.slot == slot).map(|run| run.tab);
    match tab.and_then(|id| acrux.tabs.iter().position(|tab| tab.id == id)) {
        Some(index) => {
            acrux.select(index);
            acrux.tool_focused = None;
        }
        None => acrux.set_toast("Its tab was closed"),
    }
}

/// Once a frame: reads the output of task tabs that aren't in front, and notes what finished.
pub fn poll(acrux: &mut Acrux) {
    if acrux.tasks.runs.is_empty() {
        return;
    }
    let front = acrux.focused().map(|tab| tab.id);
    let (bg, fg) = (acrux.tokens.work.background, acrux.tokens.work.terminal_text);
    let mut done = None;
    let mut runs = std::mem::take(&mut acrux.tasks.runs);
    for run in &mut runs {
        let term = acrux.tabs.iter_mut().find(|tab| tab.id == run.tab).and_then(Tab::terminal_mut);
        let secs = run.started.elapsed().as_secs();
        let Some(term) = term else {
            // Closing the tab stops the program.
            if run.outcome == Outcome::Running {
                run.outcome = Outcome::Failed(None, secs);
            }
            continue;
        };
        if front != Some(run.tab) {
            term.poll(bg, fg);
        }
        let outcome = match &term.status {
            TerminalStatus::Idle | TerminalStatus::Running => {
                // The terminal's own Restart runs it again.
                if run.outcome != Outcome::Running {
                    run.started = std::time::Instant::now();
                }
                run.outcome = Outcome::Running;
                continue;
            }
            TerminalStatus::Exited(Some(0)) => Outcome::Passed(secs),
            TerminalStatus::Exited(code) => Outcome::Failed(*code, secs),
            TerminalStatus::Error(_) => Outcome::Failed(None, secs),
        };
        if run.outcome != Outcome::Running {
            continue;
        }
        run.outcome = outcome;
        if front != Some(run.tab) {
            done = Some(match outcome {
                Outcome::Passed(_) => format!("{} finished", run.slot.label()),
                _ => format!("{} failed", run.slot.label()),
            });
        }
    }
    acrux.tasks.runs = runs;
    if let Some(text) = done {
        acrux.set_toast(text);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A real project in a real terminal, in a temporary profile.
    #[test]
    fn a_command_runs_in_its_tab_and_reports_back() {
        if crate::test_profile::isolated(|_, _| {}) {
            return;
        }
        let dir = std::path::PathBuf::from(std::env::var("ACRUX_TEST_HOME").unwrap()).join("project");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("Makefile"), "all:\n\t@echo built > out\ntest:\n\t@exit 3\n").unwrap();
        let ctx = egui::Context::default();
        let shell = crate::ui::Shell::with_demo(Some("empty".to_owned()));
        shell.with(&ctx, |a| {
            a.demo = None;
            a.open_files_in(None, Some(dir.clone()));
            for (slot, passes) in [(Slot::Build, true), (Slot::Test, false), (Slot::Build, true)] {
                let tabs = a.tabs.len();
                let again = a.tasks.runs.iter().any(|run| run.slot == slot);
                start(a, slot);
                assert_eq!(a.tabs.len(), tabs + usize::from(!again), "{slot:?} keeps one tab");
                // Not in front, so `poll` is what reads it.
                a.select(0);
                let started = std::time::Instant::now();
                while a.tasks.running(slot) {
                    assert!(started.elapsed().as_secs() < 30, "{slot:?} never finished");
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    poll(a);
                }
                let outcome = a.tasks.history()[0].outcome;
                assert_eq!(matches!(outcome, Outcome::Passed(_)), passes, "{slot:?}: {outcome:?}");
                let files = a.tabs.iter().position(|tab| tab.files().is_some()).unwrap();
                a.select(files);
            }
        });
        assert_eq!(std::fs::read_to_string(dir.join("out")).unwrap(), "built\n");
    }
}
