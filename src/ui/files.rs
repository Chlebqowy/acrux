//! Files the agents touched: ACP tool locations (`path` or `path:line`) resolved against the
//! session's folder and opened in the system's default app. Used by the inspector's tool rows;
//! the conversation's file links will use the same helpers.

use std::path::{Path, PathBuf};

/// Splits an ACP location into the path and its line: `src/a.rs:48` → (`src/a.rs`, 48).
/// Only a trailing all-digit part counts, so Windows drive letters (`C:\a.rs`) stay intact.
pub fn split_location(location: &str) -> (&str, Option<u32>) {
    let location = location.trim();
    match location.rsplit_once(':') {
        Some((path, line)) if !path.is_empty() && !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()) => {
            (path, line.parse().ok())
        }
        _ => (location, None),
    }
}

/// The location's file as an absolute path (relative ones are inside `cwd`).
pub fn resolve(cwd: &str, location: &str) -> PathBuf {
    let path = Path::new(split_location(location).0);
    if path.is_absolute() || cwd.is_empty() { path.to_path_buf() } else { Path::new(cwd).join(path) }
}

/// Opens the location's file with the system's default app for its type.
pub fn open(cwd: &str, location: &str) -> Result<PathBuf, String> {
    let path = resolve(cwd, location);
    if !path.exists() {
        return Err(format!("{} doesn't exist", path.display()));
    }
    open::that_detached(&path).map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
    Ok(path)
}

pub(crate) fn terminal_editor_menu(response: &egui::Response) -> bool {
    response
        .context_menu(|ui| {
            let clicked = ui.button("Open in terminal editor").clicked();
            if clicked {
                ui.close();
            }
            clicked
        })
        .is_some_and(|menu| menu.inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_split_off_the_line_only() {
        assert_eq!(split_location("src/ui/mod.rs:48"), ("src/ui/mod.rs", Some(48)));
        assert_eq!(split_location("src/ui/mod.rs"), ("src/ui/mod.rs", None));
        assert_eq!(split_location(r"C:\p\a.rs"), (r"C:\p\a.rs", None));
        assert_eq!(split_location(r"C:\p\a.rs:7"), (r"C:\p\a.rs", Some(7)));
        assert_eq!(split_location("notes:draft"), ("notes:draft", None));
    }

    #[test]
    fn relative_locations_resolve_in_the_session_folder() {
        let cwd = std::env::temp_dir();
        let cwd = cwd.to_str().unwrap();
        assert_eq!(resolve(cwd, "a/b.rs:3"), Path::new(cwd).join("a/b.rs"));
        let abs = std::env::temp_dir().join("x.rs");
        assert_eq!(resolve("elsewhere", abs.to_str().unwrap()), abs);
    }
}
