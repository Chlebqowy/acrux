//! Workspace picker helpers: path resolution, disk directory suggestions, and Tab completion
//! so users can type or paste any workspace path in Meissa's Workspace picker (`Ctrl+D`).

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use acrux::orbit::state::{AppState, PickerOption};

const MAX_FS_SUGGESTIONS: usize = 40;

/// Options shown in Meissa's Workspace picker for the current `state.picker_query`.
///
/// Combines known/recent workspaces with:
/// - the typed path itself (when it exists locally, or any non-empty path on a remote peer), and
/// - matching local subdirectories when the query looks like a filesystem path.
pub fn options(state: &AppState) -> Vec<PickerOption> {
    let raw = strip_quotes(state.picker_query.trim());
    if raw.is_empty() {
        return recent_options(state, "", None);
    }

    if state.remote_peer {
        return remote_options(state, raw);
    }

    let path_like = is_path_like(raw);
    let resolved = resolve_path(&state.cwd, raw);
    let resolved_str = resolved.to_string_lossy().into_owned();
    let resolved_key = path_key(&resolved_str);
    let exists = resolved.is_dir();

    let expanded_query = expand_tilde(raw);
    let recent = recent_options(state, raw, expanded_query.as_deref());

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    // When the user typed a path that exists on disk, put it first so Enter opens that exact
    // folder even if child folders also match in recent workspaces.
    if path_like && exists {
        seen.insert(resolved_key.clone());
        out.push(folder_option(state, resolved_str.clone()));
    }

    // Known/recent workspaces matching the query.
    for opt in recent {
        let key = path_key(&opt.id);
        if seen.insert(key) {
            out.push(opt);
        }
    }

    // Plain subfolder name under cwd (e.g. typing `meissa` without `./`).
    if !path_like && exists && seen.insert(resolved_key) {
        out.push(folder_option(state, resolved_str));
    }

    // Matching subdirectories on disk when typing a path.
    if path_like {
        for dir in matching_disk_dirs(&state.cwd, raw) {
            let dir_str = dir.to_string_lossy().into_owned();
            if seen.insert(path_key(&dir_str)) {
                out.push(folder_option(state, dir_str));
            }
        }
    }

    out
}

/// Resolves `state.picker_query` as a local path when `options(state)` is empty, for error text.
pub fn missing_local_path(state: &AppState) -> Option<String> {
    if state.remote_peer {
        return None;
    }
    let raw = strip_quotes(state.picker_query.trim());
    if raw.is_empty() {
        return None;
    }
    let resolved = resolve_path(&state.cwd, raw);
    (!resolved.is_dir()).then(|| resolved.to_string_lossy().into_owned())
}

/// Tab-completes `state.picker_query` in the Workspace picker.
/// Returns the updated query text if a completion applies.
pub fn complete_query(state: &AppState, opts: &[PickerOption]) -> Option<String> {
    let raw = strip_quotes(state.picker_query.trim());
    let sep = std::path::MAIN_SEPARATOR;

    if state.remote_peer {
        let chosen = opts.get(state.picker_idx.min(opts.len().saturating_sub(1)))?;
        let next = ensure_trailing_sep(&chosen.id, '/');
        return (next != state.picker_query).then_some(next);
    }

    // Empty query: seed the input with the highlighted workspace so the user can drill in or edit.
    if raw.is_empty() {
        let seed = opts
            .get(state.picker_idx.min(opts.len().saturating_sub(1)))
            .map(|o| o.id.as_str())
            .unwrap_or(state.cwd.as_str());
        return Some(ensure_trailing_sep(seed, sep));
    }

    // Try filesystem completion on the typed path.
    if let Some((parent_display, parent_disk, prefix)) = split_for_completion(&state.cwd, raw) {
        let matches = list_matching_subdirs(&parent_disk, &prefix);
        if matches.len() == 1 {
            let name = &matches[0];
            let completed = format!("{parent_display}{name}{sep}");
            if completed != state.picker_query {
                return Some(completed);
            }
        } else if matches.len() > 1 {
            let lcp = longest_common_prefix(&matches);
            if lcp.chars().count() > prefix.chars().count() {
                let completed = format!("{parent_display}{lcp}");
                if completed != state.picker_query {
                    return Some(completed);
                }
            }
        }
    }

    // Fall back to filling the currently highlighted option's path.
    if let Some(chosen) = opts.get(state.picker_idx.min(opts.len().saturating_sub(1))) {
        let next = ensure_trailing_sep(&chosen.id, sep);
        if next != state.picker_query {
            return Some(next);
        }
    }

    None
}

/// Deletes the last path segment or word from a query string (Ctrl+W / Ctrl+Backspace).
pub fn pop_segment(query: &mut String) {
    while query.ends_with(['/', '\\', ' ']) {
        query.pop();
    }
    while let Some(c) = query.chars().next_back() {
        if matches!(c, '/' | '\\' | ' ') {
            break;
        }
        query.pop();
    }
}

/// Returns whether `raw` looks like a filesystem path (absolute, home-relative, dot-relative,
/// contains a separator, or starts with a Windows drive prefix).
pub fn is_path_like(raw: &str) -> bool {
    if raw.is_empty() {
        return false;
    }
    if matches!(raw, "~" | "." | "..")
        || raw.starts_with("~/")
        || raw.starts_with("~\\")
        || raw.starts_with("./")
        || raw.starts_with(".\\")
        || raw.starts_with("../")
        || raw.starts_with("..\\")
        || raw.contains('/')
        || raw.contains('\\')
    {
        return true;
    }
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Resolves `raw` against `cwd`, expanding `~` and lexically normalizing `.` and `..`.
pub fn resolve_path(cwd: &str, raw: &str) -> PathBuf {
    let expanded = expand_tilde(raw).unwrap_or_else(|| raw.to_string());
    let p = PathBuf::from(&expanded);
    let combined = if p.is_absolute() {
        p
    } else {
        Path::new(cwd).join(p)
    };
    normalize_path(&combined)
}

fn expand_tilde(raw: &str) -> Option<String> {
    let home = dirs::home_dir()?;
    if raw == "~" {
        return Some(home.to_string_lossy().into_owned());
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        let joined = if rest.is_empty() { home } else { home.join(rest) };
        return Some(joined.to_string_lossy().into_owned());
    }
    None
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    let mut rooted = false;
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => {
                out.push(comp.as_os_str());
                rooted = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !rooted {
                    out.push(comp.as_os_str());
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

fn strip_quotes(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn path_key(path: &str) -> String {
    let norm = normalize_path(Path::new(path));
    let s = norm.to_string_lossy();
    if cfg!(windows) {
        s.to_ascii_lowercase()
    } else {
        s.into_owned()
    }
}

fn folder_option(state: &AppState, path: String) -> PickerOption {
    let label = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .find(|n| !n.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| path.clone());
    let active = path_key(&path) == path_key(&state.cwd);
    PickerOption {
        id: path.clone(),
        label,
        description: path,
        active,
        restricted: false,
    }
}

fn recent_options(state: &AppState, raw_query: &str, expanded_query: Option<&str>) -> Vec<PickerOption> {
    let q = raw_query.to_ascii_lowercase();
    let q_exp = expanded_query.map(|s| s.to_ascii_lowercase());
    state
        .folders()
        .into_iter()
        .map(|w| folder_option(state, w))
        .filter(|o| {
            if q.is_empty() {
                return true;
            }
            let l = o.label.to_ascii_lowercase();
            let d = o.description.to_ascii_lowercase();
            l.contains(&q)
                || d.contains(&q)
                || q_exp.as_deref().is_some_and(|e| d.contains(e))
        })
        .collect()
}

fn remote_options(state: &AppState, raw: &str) -> Vec<PickerOption> {
    let recent = recent_options(state, raw, None);
    let trimmed = raw.trim_end_matches(['/', '\\']);
    let exact = recent.iter().any(|o| {
        o.id.trim_end_matches(['/', '\\']).eq_ignore_ascii_case(trimmed)
    });
    if exact {
        return recent;
    }
    let name = trimmed
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(raw)
        .to_string();
    let typed = PickerOption {
        id: raw.to_string(),
        label: name,
        description: format!("Open remote path: {raw}"),
        active: false,
        restricted: false,
    };
    let mut out = Vec::with_capacity(recent.len() + 1);
    if is_path_like(raw) || recent.is_empty() {
        out.push(typed);
        out.extend(recent);
    } else {
        out.extend(recent);
        out.push(typed);
    }
    out
}

fn matching_disk_dirs(cwd: &str, raw: &str) -> Vec<PathBuf> {
    let Some((_, parent_disk, prefix)) = split_for_completion(cwd, raw) else {
        return Vec::new();
    };
    list_matching_subdirs(&parent_disk, &prefix)
        .into_iter()
        .take(MAX_FS_SUGGESTIONS)
        .map(|name| normalize_path(&parent_disk.join(name)))
        .collect()
}

/// Splits `raw` into `(display_prefix_with_sep, parent_dir_on_disk, partial_name)`.
fn split_for_completion(cwd: &str, raw: &str) -> Option<(String, PathBuf, String)> {
    let bytes = raw.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    let ends_with_sep = raw.ends_with('/') || raw.ends_with('\\');
    if ends_with_sep {
        let dir = resolve_path(cwd, raw);
        return dir.is_dir().then(|| (raw.to_string(), dir, String::new()));
    }
    if matches!(raw, "~" | "." | "..") {
        let dir = resolve_path(cwd, raw);
        let sep = std::path::MAIN_SEPARATOR;
        return dir.is_dir().then(|| (format!("{raw}{sep}"), dir, String::new()));
    }
    if let Some(pos) = raw.rfind(['/', '\\']) {
        let parent_part = &raw[..=pos];
        let partial = &raw[pos + 1..];
        let parent_disk = resolve_path(cwd, parent_part);
        return parent_disk
            .is_dir()
            .then(|| (parent_part.to_string(), parent_disk, partial.to_string()));
    }
    // Plain name relative to cwd (e.g. `mei` -> `meissa/`).
    let parent_disk = normalize_path(Path::new(cwd));
    parent_disk
        .is_dir()
        .then(|| (String::new(), parent_disk, raw.to_string()))
}

/// Lists subdirectories of `parent` whose name starts with `prefix`.
/// Prefers case-sensitive matches when present; falls back to case-insensitive matching.
fn list_matching_subdirs(parent: &Path, prefix: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let show_hidden = prefix.starts_with('.');
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        if entry.path().is_dir() {
            dirs.push(name);
        }
    }
    let exact: Vec<String> = dirs
        .iter()
        .filter(|n| n.starts_with(prefix))
        .cloned()
        .collect();
    let mut matched = if !exact.is_empty() || prefix.is_empty() {
        exact
    } else {
        let p_low = prefix.to_ascii_lowercase();
        dirs.into_iter()
            .filter(|n| n.to_ascii_lowercase().starts_with(&p_low))
            .collect()
    };
    matched.sort_by_key(|n| n.to_ascii_lowercase());
    matched
}

fn longest_common_prefix(items: &[String]) -> String {
    let Some(first) = items.first() else {
        return String::new();
    };
    let mut end = first.len();
    for s in &items[1..] {
        end = first
            .char_indices()
            .zip(s.chars())
            .take_while(|((_, a), b)| a.eq_ignore_ascii_case(b))
            .last()
            .map(|((i, a), _)| i + a.len_utf8())
            .unwrap_or(0)
            .min(end);
        if end == 0 {
            break;
        }
    }
    first[..end].to_string()
}

fn ensure_trailing_sep(path: &str, sep: char) -> String {
    if path.ends_with('/') || path.ends_with('\\') {
        path.to_string()
    } else {
        format!("{path}{sep}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acrux::orbit::config::AppConfig;
    use acrux::orbit::state::PickerKind;

    fn temp_tree() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "meissa-ws-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("alpha/sub")).unwrap();
        std::fs::create_dir_all(root.join("alpine")).unwrap();
        std::fs::create_dir_all(root.join("beta")).unwrap();
        std::fs::write(root.join("alpha/file.txt"), b"x").unwrap();
        root
    }

    #[test]
    fn resolves_parent_and_dot_segments() {
        let root = temp_tree();
        let sub = root.join("alpha/sub");
        let cwd = sub.to_string_lossy().into_owned();
        assert_eq!(resolve_path(&cwd, ".."), normalize_path(&root.join("alpha")));
        assert_eq!(resolve_path(&cwd, "../../beta"), normalize_path(&root.join("beta")));
        assert_eq!(resolve_path(&cwd, "./"), normalize_path(&sub));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn typed_existing_path_appears_first_even_when_child_is_recent() {
        let root = temp_tree();
        let alpha = normalize_path(&root.join("alpha"));
        let mut state = AppState::new(alpha.to_string_lossy().into_owned(), AppConfig::default());
        state.workspaces = vec![alpha.to_string_lossy().into_owned()];
        state.open_picker(PickerKind::Workspace);
        state.picker_query = root.to_string_lossy().into_owned();

        let opts = options(&state);
        assert!(!opts.is_empty());
        assert_eq!(Path::new(&opts[0].id), normalize_path(&root).as_path());
        // Child recent workspace still listed below.
        assert!(opts.iter().skip(1).any(|o| Path::new(&o.id) == alpha.as_path()));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lists_disk_subdirs_and_completes_paths() {
        let root = temp_tree();
        let mut state = AppState::new(root.to_string_lossy().into_owned(), AppConfig::default());
        state.workspaces.clear();
        state.open_picker(PickerKind::Workspace);

        // Listing subdirectories after trailing separator
        let sep = std::path::MAIN_SEPARATOR;
        state.picker_query = format!("{}{sep}", root.display());
        let opts = options(&state);
        assert_eq!(Path::new(&opts[0].id), normalize_path(&root).as_path());
        let labels: Vec<&str> = opts.iter().map(|o| o.label.as_str()).collect();
        assert!(labels.contains(&"alpha"));
        assert!(labels.contains(&"alpine"));
        assert!(labels.contains(&"beta"));
        assert!(!labels.contains(&"file.txt"));

        // Common-prefix completion across alpha + alpine
        state.picker_query = format!("{}{sep}al", root.display());
        let opts = options(&state);
        assert_eq!(complete_query(&state, &opts), Some(format!("{}{sep}alp", root.display())));

        // Single-match completion adds trailing separator
        state.picker_query = format!("{}{sep}be", root.display());
        let opts = options(&state);
        assert_eq!(complete_query(&state, &opts), Some(format!("{}{sep}beta{sep}", root.display())));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remote_peer_allows_arbitrary_path() {
        let mut state = AppState::new("/srv/app".into(), AppConfig::default());
        state.remote_peer = true;
        state.workspaces = vec!["/srv/app".into()];
        state.open_picker(PickerKind::Workspace);
        state.picker_query = "/srv/other".into();

        let opts = options(&state);
        assert_eq!(opts.len(), 1);
        assert_eq!(opts[0].id, "/srv/other");
        assert!(missing_local_path(&state).is_none());
    }

    #[test]
    fn pop_segment_trims_one_path_component() {
        let mut q = "/home/user/Projects/".to_string();
        pop_segment(&mut q);
        assert_eq!(q, "/home/user/");
        pop_segment(&mut q);
        assert_eq!(q, "/home/");
    }
}
