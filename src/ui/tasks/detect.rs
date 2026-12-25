//! Finding the project around a folder and what it can build, run, test, debug and profile with.
//! Only files are read here; nothing of the project runs until a button is pressed.

use std::path::{Path, PathBuf};

use apphost::Launch;

use super::Slot;
use crate::orbit::agents::find_on_path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    Ready(Launch),
    /// The project has it, this computer doesn't: what to install.
    Missing(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub dir: PathBuf,
    /// The tool that builds it.
    pub kind: &'static str,
    pub has_release: bool,
    /// What is wrong with the project's own list, for the user.
    pub problem: Option<String>,
    tasks: [Option<Task>; 5],
    /// The other commands of its own list, by name.
    named: Vec<(Slot, Task)>,
}

/// The commands a project (usually its agent) lists itself, over the detected ones: a JSON object
/// of name to one-line shell command run in the project folder; `null` hides a detected one.
pub const FILE: &str = ".agents/tasks.json";
const MAX_NAMED: usize = 25;

impl Project {
    pub fn task(&self, slot: Slot) -> Option<&Task> {
        match index(slot) {
            Some(i) => self.tasks[i].as_ref(),
            None => self.named.iter().find(|(s, _)| *s == slot).map(|(_, task)| task),
        }
    }

    /// Every command it has, the usual ones first.
    pub fn slots(&self) -> Vec<Slot> {
        Slot::ALL.into_iter().filter(|slot| self.task(*slot).is_some()).chain(self.named.iter().map(|(slot, _)| *slot)).collect()
    }

    pub fn ready(&self, slot: Slot) -> bool {
        matches!(self.task(slot), Some(Task::Ready(_)))
    }

    /// Sets `slot` unless an earlier tool did.
    fn offer(&mut self, slot: Slot, task: Task) {
        if let Some(i) = index(slot) {
            self.tasks[i].get_or_insert(task);
        }
    }

    fn command(&mut self, slot: Slot, program: &str, args: &[&str]) {
        let task = launch(&self.dir, program, args);
        self.offer(slot, task);
    }
}

fn index(slot: Slot) -> Option<usize> {
    Slot::ALL.iter().position(|s| *s == slot)
}

/// Lays the project's own list over what was detected. Naron checks it the same way.
fn own(p: &mut Project) {
    let Some(text) = text(p, FILE) else { return };
    let listed = match serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&text) {
        Ok(listed) => listed,
        Err(e) => {
            p.problem = Some(format!("{FILE}: {e}"));
            return;
        }
    };
    for (name, command) in listed {
        let good_name = name.len() <= 40
            && name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || " _.:+-".contains(c));
        let line = command.as_str().map(str::trim).filter(|line| !line.is_empty() && line.len() <= 2000 && !line.contains(char::is_control));
        let task = match line {
            _ if good_name && command.is_null() => None,
            Some(line) if good_name => Some(shell(&p.dir, line)),
            _ => {
                let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
                p.problem = Some(format!("{FILE}: \"{name}\" is not a one-line command"));
                continue;
            }
        };
        let slot = Slot::ALL.into_iter().find(|slot| slot.label().eq_ignore_ascii_case(&name));
        match (slot.and_then(index), task) {
            (Some(i), task) => p.tasks[i] = task,
            (None, Some(task)) if p.named.len() < MAX_NAMED => p.named.push((Slot::named(&name), task)),
            _ => {}
        }
    }
}

/// `line` for the system's shell, in `dir`.
fn shell(dir: &Path, line: &str) -> Task {
    let (program, flag) = if cfg!(windows) { ("cmd.exe", "/C") } else { ("sh", "-c") };
    Task::Ready(Launch { program: program.into(), args: vec![flag.into(), line.into()], cwd: Some(dir.to_path_buf()) })
}

/// What `launch` runs, as shown: the line itself for the project's own commands.
pub fn shown(launch: &Launch) -> String {
    match launch.args.as_slice() {
        [flag, line] if matches!((launch.program.as_str(), flag.as_str()), ("sh", "-c") | ("cmd.exe", "/C")) => line.clone(),
        _ => launch.line(),
    }
}

/// `program args` in `dir`, if the program is there.
fn launch(dir: &Path, program: &str, args: &[&str]) -> Task {
    let Some(found) = find_on_path(program) else {
        return Task::Missing(format!("Install {program} to use this"));
    };
    let mut words: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let mut program = program.to_owned();
    // Windows can't start npm's and Gradle's scripts directly.
    let script = found.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    if cfg!(windows) && script {
        words.splice(0..0, ["/C".to_owned(), found.to_string_lossy().into_owned()]);
        program = "cmd.exe".to_owned();
    }
    Task::Ready(Launch { program, args: words, cwd: Some(dir.to_path_buf()) })
}

/// The nearest project at or above `dir`, below the home folder.
pub fn find(dir: &Path, release: bool) -> Option<Project> {
    let home = dirs::home_dir();
    dir.ancestors()
        .take_while(|dir| Some(*dir) != home.as_deref() && dir.parent().is_some())
        .find_map(|dir| project(dir, release))
}

fn project(dir: &Path, release: bool) -> Option<Project> {
    let name = dir.file_name()?.to_string_lossy().into_owned();
    let mut p = Project { name, dir: dir.to_path_buf(), kind: "", has_release: false, problem: None, tasks: Default::default(), named: Vec::new() };
    type Tool = (&'static str, fn(&mut Project, bool) -> Option<()>);
    const TOOLS: [Tool; 10] = [
        ("Cargo", cargo),
        ("Node", node),
        ("Go", go),
        ("Gradle", gradle),
        (".NET", dotnet),
        ("Zig", zig),
        ("CMake", cmake),
        ("Python", python),
        ("just", just),
        ("Make", make),
    ];
    for (kind, tool) in TOOLS {
        let before = p.tasks.iter().flatten().count();
        tool(&mut p, release);
        if p.kind.is_empty() && p.tasks.iter().flatten().count() > before {
            p.kind = kind;
        }
    }
    if has(&p, FILE) {
        own(&mut p);
        if p.kind.is_empty() {
            p.kind = "Tasks";
        }
    }
    (!p.kind.is_empty()).then_some(p)
}

/// A project file's text; absurdly large ones are left alone.
fn text(p: &Project, name: &str) -> Option<String> {
    let (bytes, _) = crate::file_io::read(&p.dir.join(name), 1024 * 1024).ok()?;
    String::from_utf8(bytes).ok()
}

fn has(p: &Project, name: &str) -> bool {
    p.dir.join(name).is_file()
}

fn cargo(p: &mut Project, release: bool) -> Option<()> {
    let manifest: toml::Table = text(p, "Cargo.toml")?.parse().ok()?;
    p.has_release = true;
    let profile: &[&str] = if release { &["--release"] } else { &[] };
    let with = |args: &[&'static str]| args.iter().copied().chain(profile.iter().copied()).collect::<Vec<_>>();
    p.command(Slot::Build, "cargo", &with(&["build"]));
    p.command(Slot::Test, "cargo", &with(&["test"]));
    // A library has nothing to run; a bare workspace may.
    let runs = has(p, "src/main.rs") || p.dir.join("src/bin").is_dir() || manifest.contains_key("bin") || !manifest.contains_key("package");
    if !runs {
        return Some(());
    }
    p.command(Slot::Run, "cargo", &with(&["run"]));
    // Cargo starts the program through a "runner", so it picks the binary and builds it first.
    match ["rust-gdb", "rust-lldb", "gdb", "lldb"].into_iter().find(|d| !cfg!(windows) && find_on_path(d).is_some()) {
        Some(debugger) => {
            let args = if debugger.ends_with("lldb") { "--" } else { "--args" };
            p.command(Slot::Debug, "cargo", &["run", "--config", &runner(&format!("{debugger} {args}"))]);
        }
        None => p.offer(Slot::Debug, Task::Missing("Install gdb or lldb to debug here".to_owned())),
    }
    let profiler = [("samply", "samply record"), ("perf", "perf record -g --")].into_iter().find(|(bin, _)| find_on_path(bin).is_some());
    match profiler {
        Some((_, line)) => {
            p.command(Slot::Profile, "cargo", &["run", "--release", "--config", "profile.release.debug=true", "--config", &runner(line)]);
        }
        None => p.offer(Slot::Profile, Task::Missing("Install samply (cargo install samply) or perf to profile".to_owned())),
    }
    Some(())
}

fn runner(line: &str) -> String {
    format!("target.'cfg(all())'.runner='{line}'")
}

fn node(p: &mut Project, _: bool) -> Option<()> {
    let package: serde_json::Value = serde_json::from_str(&text(p, "package.json")?).ok()?;
    let manager = [("pnpm-lock.yaml", "pnpm"), ("yarn.lock", "yarn"), ("bun.lock", "bun"), ("bun.lockb", "bun")]
        .into_iter()
        .find(|(lock, _)| has(p, lock))
        .map_or("npm", |(_, manager)| manager);
    let script = |name: &str| {
        // npm's placeholder test only prints an error.
        package["scripts"][name].as_str().is_some_and(|line| !line.contains("no test specified"))
    };
    let wanted: [(Slot, &[&str]); 5] = [
        (Slot::Build, &["build", "compile"]),
        (Slot::Run, &["dev", "start", "serve"]),
        (Slot::Test, &["test"]),
        (Slot::Debug, &["debug"]),
        (Slot::Profile, &["profile"]),
    ];
    for (slot, names) in wanted {
        if let Some(name) = names.iter().copied().find(|name| script(name)) {
            p.command(slot, manager, &["run", name]);
        }
    }
    let main = package["main"].as_str().filter(|main| !main.starts_with('-') && has(p, main));
    if let Some(main) = main {
        p.command(Slot::Run, "node", &[main]);
        p.command(Slot::Debug, "node", &["inspect", main]);
        p.command(Slot::Profile, "node", &["--cpu-prof", main]);
    }
    Some(())
}

fn go(p: &mut Project, _: bool) -> Option<()> {
    has(p, "go.mod").then_some(())?;
    p.command(Slot::Build, "go", &["build", "./..."]);
    p.command(Slot::Test, "go", &["test", "./..."]);
    if has(p, "main.go") {
        p.command(Slot::Run, "go", &["run", "."]);
        p.command(Slot::Debug, "dlv", &["debug"]);
    }
    Some(())
}

fn gradle(p: &mut Project, _: bool) -> Option<()> {
    let wrapper = if cfg!(windows) { "gradlew.bat" } else { "gradlew" };
    has(p, wrapper).then_some(())?;
    let gradlew = p.dir.join(wrapper).to_string_lossy().into_owned();
    let scripts: String = ["build.gradle", "build.gradle.kts", "app/build.gradle", "app/build.gradle.kts"]
        .into_iter()
        .filter_map(|name| text(p, name))
        .collect();
    if scripts.contains("com.android.application") {
        p.command(Slot::Build, &gradlew, &["assembleDebug"]);
        p.command(Slot::Run, &gradlew, &["installDebug"]);
    } else {
        p.command(Slot::Build, &gradlew, &["build"]);
        if scripts.contains("application") {
            p.command(Slot::Run, &gradlew, &["run"]);
        }
    }
    p.command(Slot::Test, &gradlew, &["test"]);
    Some(())
}

fn dotnet(p: &mut Project, release: bool) -> Option<()> {
    let names: Vec<String> = std::fs::read_dir(&p.dir).ok()?.flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    let any = |ends: &[&str]| names.iter().any(|name| ends.iter().any(|end| name.ends_with(end)));
    any(&[".sln", ".slnx", ".csproj", ".fsproj"]).then_some(())?;
    p.has_release = true;
    let config = ["-c", if release { "Release" } else { "Debug" }];
    p.command(Slot::Build, "dotnet", &["build", config[0], config[1]]);
    p.command(Slot::Test, "dotnet", &["test", config[0], config[1]]);
    if any(&[".csproj", ".fsproj"]) {
        p.command(Slot::Run, "dotnet", &["run", config[0], config[1]]);
    }
    Some(())
}

fn zig(p: &mut Project, release: bool) -> Option<()> {
    let script = text(p, "build.zig")?;
    p.has_release = true;
    let mode: &[&str] = if release { &["-Doptimize=ReleaseFast"] } else { &[] };
    p.command(Slot::Build, "zig", &[&["build"], mode].concat());
    for (slot, step) in [(Slot::Run, "run"), (Slot::Test, "test")] {
        if script.contains(&format!("step(\"{step}\"")) {
            p.command(slot, "zig", &[&["build", step], mode].concat());
        }
    }
    Some(())
}

fn cmake(p: &mut Project, _: bool) -> Option<()> {
    has(p, "CMakeLists.txt").then_some(())?;
    if has(p, "build/CMakeCache.txt") {
        p.command(Slot::Build, "cmake", &["--build", "build"]);
        p.command(Slot::Test, "ctest", &["--test-dir", "build", "--output-on-failure"]);
    } else {
        // The first build only configures; the next one compiles.
        p.command(Slot::Build, "cmake", &["-S", ".", "-B", "build"]);
    }
    Some(())
}

fn python(p: &mut Project, _: bool) -> Option<()> {
    let main = ["main.py", "app.py", "__main__.py"].into_iter().find(|name| has(p, name));
    let marked = ["pyproject.toml", "setup.py", "requirements.txt", "manage.py"].into_iter().any(|name| has(p, name));
    (marked || main.is_some()).then_some(())?;
    let venv = if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" };
    let python = [".venv", "venv"]
        .into_iter()
        .map(|dir| p.dir.join(dir).join(venv))
        .find(|path| path.is_file())
        .map_or_else(|| if cfg!(windows) { "python" } else { "python3" }.to_owned(), |path| path.to_string_lossy().into_owned());
    if has(p, "manage.py") {
        p.command(Slot::Run, &python, &["manage.py", "runserver"]);
        p.command(Slot::Test, &python, &["manage.py", "test"]);
    }
    let pytest = ["pyproject.toml", "requirements.txt", "requirements-dev.txt", "pytest.ini", "tox.ini"]
        .into_iter()
        .any(|name| text(p, name).is_some_and(|text| text.contains("pytest")));
    if pytest {
        p.command(Slot::Test, &python, &["-m", "pytest"]);
    } else if p.dir.join("tests").is_dir() {
        p.command(Slot::Test, &python, &["-m", "unittest", "discover", "tests"]);
    }
    if let Some(main) = main {
        p.command(Slot::Run, &python, &[main]);
        p.command(Slot::Debug, &python, &["-m", "pdb", main]);
        p.command(Slot::Profile, &python, &["-m", "cProfile", "-s", "cumulative", main]);
    }
    Some(())
}

/// The target or recipe names a command can go by.
const NAMES: [(Slot, &[&str]); 5] = [
    (Slot::Build, &["build", "all", "compile"]),
    (Slot::Run, &["run", "dev", "start", "serve"]),
    (Slot::Test, &["test", "tests", "check"]),
    (Slot::Debug, &["debug"]),
    (Slot::Profile, &["profile", "bench"]),
];

fn just(p: &mut Project, _: bool) -> Option<()> {
    let names = targets(&["justfile", "Justfile", ".justfile"].into_iter().find_map(|name| text(p, name))?);
    offer_targets(p, "just", &names);
    Some(())
}

fn make(p: &mut Project, _: bool) -> Option<()> {
    let names = targets(&["GNUmakefile", "makefile", "Makefile"].into_iter().find_map(|name| text(p, name))?);
    offer_targets(p, "make", &names);
    p.command(Slot::Build, "make", &[]);
    Some(())
}

fn offer_targets(p: &mut Project, tool: &str, names: &[String]) {
    for (slot, wanted) in NAMES {
        if let Some(name) = wanted.iter().copied().find(|name| names.iter().any(|n| n == name)) {
            p.command(slot, tool, &[name]);
        }
    }
}

/// The names before `:` at the start of a line of a makefile or justfile. Variables (`a := b`)
/// and indented lines aren't any; a just recipe may have parameters after its name.
fn targets(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.starts_with([' ', '\t', '#', '.']))
        .filter_map(|line| line.split_once(':'))
        .filter(|(_, rest)| !rest.starts_with('='))
        .flat_map(|(names, _)| names.split_whitespace().map(|name| name.trim_start_matches('@').to_owned()))
        .collect()
}

/// For screenshots and tests: never looks at this computer.
pub fn demo(release: bool) -> Project {
    let dir = PathBuf::from("~/projects/acrux");
    let profile: &[&str] = if release { &["--release"] } else { &[] };
    let ready = |command: &str| {
        let args = std::iter::once(command).chain(profile.iter().copied()).map(str::to_owned).collect();
        Some(Task::Ready(Launch { program: "cargo".into(), args, cwd: Some(dir.clone()) }))
    };
    let tasks = [ready("build"), ready("run"), ready("test"), ready("run"), Some(Task::Missing("Install samply (cargo install samply) or perf to profile".into()))];
    Project { name: "acrux".into(), dir: dir.clone(), kind: "Cargo", has_release: true, problem: None, tasks, named: vec![(Slot::named("lint"), shell(&dir, "cargo clippy --all-targets")), (Slot::named("format"), shell(&dir, "cargo fmt"))] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    fn args(p: &Project, slot: Slot) -> String {
        match p.task(slot) {
            Some(Task::Ready(launch)) => launch.line(),
            other => panic!("{slot:?}: {other:?}"),
        }
    }

    #[test]
    fn the_nearest_project_above_the_folder_is_used() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), &[
            ("Makefile", "VERSION := 1\nall: a.o\n\tcc a.o\n.PHONY: all\ntest check:\n\t./t\n"),
            ("tool/Cargo.toml", "[package]\nname = \"tool\"\nversion = \"0.1.0\"\n"),
            ("tool/src/lib.rs", ""),
            ("docs/a.txt", ""),
        ]);
        let cargo = find(&root.path().join("tool/src"), false).unwrap();
        assert_eq!((cargo.kind, cargo.name.as_str()), ("Cargo", "tool"));
        // A library can be built and tested, not run.
        assert_eq!(args(&cargo, Slot::Test), "cargo test");
        assert!(cargo.task(Slot::Run).is_none() && cargo.task(Slot::Debug).is_none());
        write(root.path(), &[("tool/src/main.rs", "fn main() {}")]);
        let cargo = find(&root.path().join("tool"), true).unwrap();
        assert_eq!(args(&cargo, Slot::Run), "cargo run --release");

        if find_on_path("make").is_some() {
            let make = find(&root.path().join("docs"), false).unwrap();
            assert_eq!(make.kind, "Make");
            assert_eq!((args(&make, Slot::Build), args(&make, Slot::Test)), ("make all".into(), "make test".into()));
            assert!(make.task(Slot::Run).is_none());
        }
    }

    #[test]
    fn package_scripts_use_the_projects_manager() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), &[(
            "package.json",
            r#"{ "main": "--eval=x", "scripts": { "build": "tsc", "dev": "vite", "test": "echo \"Error: no test specified\" && exit 1" } }"#,
        )]);
        let p = project(root.path(), false).unwrap();
        assert_eq!(p.kind, "Node");
        assert!(p.task(Slot::Test).is_none(), "the placeholder isn't a test");
        assert!(p.task(Slot::Debug).is_none(), "main isn't a file");
        write(root.path(), &[("pnpm-lock.yaml", "")]);
        let p = project(root.path(), false).unwrap();
        match p.task(Slot::Build).unwrap() {
            Task::Ready(launch) => assert!(launch.line().contains("pnpm")),
            Task::Missing(what) => assert_eq!(what, "Install pnpm to use this"),
        }
    }

    #[test]
    fn makefile_and_just_targets() {
        assert_eq!(targets("a := b\nbuild: x\n\trun:\n# test:\nserve port='1': build\n@quiet:\n"), ["build", "serve", "port='1'", "quiet"]);
        assert_eq!(targets("x = y\n"), Vec::<String>::new());
    }

    #[test]
    fn the_projects_own_list_wins_over_what_is_detected() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), &[
            ("Cargo.toml", "[package]\nname = \"x\"\nversion = \"0.1.0\"\n"),
            ("src/main.rs", "fn main() {}"),
            (FILE, r#"{"test": "cargo test --workspace && echo ok", "Run": null, "lint": "cargo clippy", "bad\u0007name": "x", "two": "a\nb"}"#),
        ]);
        let p = project(root.path(), false).unwrap();
        let line = |slot| match p.task(slot) {
            Some(Task::Ready(launch)) => shown(launch),
            other => panic!("{other:?}"),
        };
        assert_eq!(p.kind, "Cargo");
        assert_eq!(line(Slot::Test), "cargo test --workspace && echo ok");
        assert_eq!(line(Slot::named("lint")), "cargo clippy");
        assert!(p.task(Slot::Run).is_none(), "null hides it");
        assert_eq!(p.slots().last(), Some(&Slot::named("lint")));
        assert!(p.problem.unwrap().contains("is not a one-line command"));

        // The list alone makes a project; a broken one says so and changes nothing.
        let bare = tempfile::tempdir().unwrap();
        write(bare.path(), &[(FILE, r#"{"build": "true"}"#), ("deep/er/x", "")]);
        assert_eq!(find(&bare.path().join("deep/er"), false).unwrap().slots(), [Slot::Build]);
        write(root.path(), &[(FILE, "[1]")]);
        let p = project(root.path(), false).unwrap();
        assert!(p.problem.is_some() && p.task(Slot::Run).is_some());
    }

    #[test]
    fn a_folder_without_a_project_has_none() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), &[("notes.txt", "")]);
        assert_eq!(project(root.path(), false), None);
    }
}
