//! Starting a hosted app and recognising its processes.

use std::collections::HashSet;
use std::io;
use std::process::{Child, Stdio};

use crate::{Launch, Parent, sys};

/// A program's name without folders or extension, lower case.
pub fn stem(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(program);
    let name = match name.rsplit_once('.') {
        Some((base, ext)) if !base.is_empty() && matches!(ext.to_ascii_lowercase().as_str(), "exe" | "app" | "cmd" | "bat" | "com" | "appimage") => base,
        _ => name,
    };
    name.to_lowercase()
}

/// Starts the app with no console attached.
pub fn spawn(launch: &Launch, parent: Parent) -> io::Result<Child> {
    let quiet = |mut cmd: std::process::Command| {
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        cmd
    };
    #[cfg(target_os = "macos")]
    if let Some(bundle) = sys::bundle(&launch.program) {
        // An app bundle: `open` starts it (a new instance, so its window is a new one).
        let mut cmd = std::process::Command::new("open");
        cmd.arg("-n").arg("-a").arg(bundle);
        if !launch.args.is_empty() {
            cmd.arg("--args").args(&launch.args);
        }
        if let Some(cwd) = launch.cwd.as_ref().filter(|d| d.is_dir()) {
            cmd.current_dir(cwd);
        }
        return quiet(cmd).spawn();
    }
    match quiet(crate::command(launch, parent)).spawn() {
        #[cfg(windows)]
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // `code`, `npm`, ...: batch files that only cmd finds.
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let mut cmd = crate::command(&Launch { program: "cmd".into(), args: Vec::new(), cwd: launch.cwd.clone() }, parent);
            cmd.arg("/d").arg("/c").arg(&launch.program).args(&launch.args).creation_flags(CREATE_NO_WINDOW);
            quiet(cmd).spawn()
        }
        other => other,
    }
}

/// Adds every process started by one already in `family` (launchers hand over to children).
pub fn grow(family: &mut HashSet<u32>) {
    let all = sys::processes();
    loop {
        let before = family.len();
        let children: Vec<u32> = all.iter().filter(|(_, parent)| family.contains(parent)).map(|&(pid, _)| pid).collect();
        family.extend(children);
        if family.len() == before {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stems() {
        assert_eq!(stem("Code.exe"), "code");
        assert_eq!(stem("/usr/bin/gimp-2.10"), "gimp-2.10");
        assert_eq!(stem("/Applications/Visual Studio Code.app/"), "visual studio code");
        assert_eq!(stem(".hidden"), ".hidden");
    }

    #[test]
    fn family_grows_from_the_root() {
        let me = std::process::id();
        let mut family = HashSet::from([me]);
        grow(&mut family);
        assert!(family.contains(&me));
    }
}
