//! Local Git CLI queries (`git:log`, `git:commit_files`, `git:file_diff`), shared between
//! Acrux's native Git tab and the hosted phone bridge (`orbit/remote.rs`).
//!
//! Uses `git` directly (never a shell) with `GIT_TERMINAL_PROMPT=0` and the same 2 MiB / UTF-8
//! safety limits as `orbit/remote/editor_info.rs` and Naron's `bridge/server.mjs`.

mod compare;
pub use compare::compare_files;

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const MAX_LOG_BYTES: usize = 4 * 1024 * 1024;
const MAX_BLOB_BYTES: usize = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);

fn run_git(dir: &Path, args: &[&str], limit: usize) -> Option<Vec<u8>> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.by_ref().take(limit as u64 + 1).read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let data = reader.join().ok()?;
    if !status?.success() || data.len() > limit {
        return None;
    }
    Some(data)
}

pub fn sync_origin(dir: &Path) -> Value {
    let fail = |error: &str| json!({"type":"git:sync", "ok":false, "error":error});
    let head = run_git(dir, &["symbolic-ref", "--quiet", "HEAD"], 4096)
        .and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
    let branch = head.trim();
    if !branch.starts_with("refs/heads/") {
        return fail("Check out a branch before syncing");
    }
    let Some(remote) = run_git(dir, &["ls-remote", "--heads", "origin", branch], 4096) else {
        return fail("Cannot reach origin");
    };
    if !remote.is_empty() && run_git(dir, &["pull", "--ff-only", "--no-rebase", "origin", branch], MAX_LOG_BYTES).is_none() {
        return fail("Fast-forward pull failed. Check local changes and branch history.");
    }
    if run_git(dir, &["push", "origin", &format!("{branch}:{branch}")], MAX_LOG_BYTES).is_none() {
        return fail("Push to origin failed. Check permissions and remote changes.");
    }
    json!({"type":"git:sync", "ok":true})
}

fn valid_hash(hash: &str) -> bool {
    (4..=64).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn repo_root(dir: &Path) -> Option<PathBuf> {
    let out = run_git(dir, &["rev-parse", "--show-toplevel"], 4096)?;
    let s = String::from_utf8(out).ok()?;
    let trimmed = s.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

/// Builds a `git:log` payload matching Naron's `bridge/server.mjs`.
pub fn repo_log(cwd: &Path, raw_limit: usize) -> Value {
    let Some(root) = repo_root(cwd) else {
        return json!({ "type": "git:log", "error": "Not a git repository" });
    };
    let limit = raw_limit.clamp(1, 500);
    let max_arg = format!("--max-count={limit}");

    let head_branch = run_git(&root, &["symbolic-ref", "--short", "HEAD"], 1024)
        .and_then(|b| String::from_utf8(b).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let head_hash = run_git(&root, &["rev-parse", "--verify", "HEAD"], 1024)
        .and_then(|b| String::from_utf8(b).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let mut refs = Vec::new();
    if let Some(raw) = run_git(
        &root,
        &["for-each-ref", "--format=%(refname)%09%(objectname)%09%(*objectname)", "refs/heads", "refs/remotes", "refs/tags"],
        MAX_LOG_BYTES,
    ) && let Ok(text) = String::from_utf8(raw)
    {
        for line in text.lines() {
            let mut parts = line.split('\t');
            let refname = parts.next().unwrap_or_default();
            let obj = parts.next().unwrap_or_default();
            let peeled = parts.next().unwrap_or_default();
            let target = if peeled.is_empty() { obj } else { peeled };
            if refname.is_empty() || target.is_empty() {
                continue;
            }
            if let Some(name) = refname.strip_prefix("refs/heads/") {
                refs.push(json!({ "kind": "branch", "name": name, "target": target }));
            } else if let Some(name) = refname.strip_prefix("refs/remotes/")
                && !refname.ends_with("/HEAD")
            {
                refs.push(json!({ "kind": "remote", "name": name, "target": target }));
            } else if let Some(name) = refname.strip_prefix("refs/tags/") {
                refs.push(json!({ "kind": "tag", "name": name, "target": target }));
            }
        }
    }

    let mut commits = Vec::new();
    if let Some(raw) = run_git(
        &root,
        &["log", "--all", "--date-order", &max_arg, "--format=%H%x1f%P%x1f%an%x1f%as%x1f%s%x1e"],
        MAX_LOG_BYTES,
    ) {
        let text = String::from_utf8_lossy(&raw);
        for rec in text.split('\x1e') {
            let trimmed = rec.trim_start_matches(['\r', '\n']);
            if trimmed.is_empty() {
                continue;
            }
            let mut f = trimmed.split('\x1f');
            let hash = f.next().unwrap_or_default();
            if hash.is_empty() {
                continue;
            }
            let parents: Vec<&str> = f
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .collect();
            let author = f.next().unwrap_or_default();
            let date = f.next().unwrap_or_default();
            let subject = f.next().unwrap_or_default().trim();
            commits.push(json!({
                "hash": hash,
                "parents": parents,
                "author": author,
                "date": date,
                "subject": subject,
            }));
        }
    }

    json!({
        "type": "git:log",
        "root": root.to_string_lossy(),
        "headBranch": head_branch,
        "headHash": head_hash,
        "commits": commits,
        "refs": refs,
    })
}

/// Builds a `git:commit_files` payload matching Naron's `bridge/server.mjs`.
pub fn commit_files(cwd: &Path, raw_hash: &str) -> Value {
    let hash = raw_hash.trim();
    if !valid_hash(hash) {
        return json!({ "type": "git:commit_files", "hash": hash, "error": "Invalid commit hash" });
    }
    let Some(root) = repo_root(cwd) else {
        return json!({ "type": "git:commit_files", "hash": hash, "error": "Not a git repository" });
    };
    let Some(st_raw) = run_git(
        &root,
        &["diff-tree", "--no-commit-id", "-r", "--root", "-m", "--first-parent", "-M", "--name-status", "-z", hash],
        MAX_LOG_BYTES,
    ) else {
        return json!({ "type": "git:commit_files", "hash": hash, "error": "Could not inspect commit" });
    };

    let mut stats: HashMap<String, (Option<u32>, Option<u32>)> = HashMap::new();
    if let Some(num_raw) = run_git(
        &root,
        &["diff-tree", "--no-commit-id", "-r", "--root", "-m", "--first-parent", "-M", "--numstat", "-z", hash],
        MAX_LOG_BYTES,
    ) {
        let text = String::from_utf8_lossy(&num_raw);
        let parts: Vec<&str> = text.split('\0').collect();
        let mut i = 0;
        while i < parts.len() {
            let tok = parts[i];
            i += 1;
            if tok.is_empty() {
                continue;
            }
            let cols: Vec<&str> = tok.split('\t').collect();
            if cols.len() < 3 {
                continue;
            }
            let add = cols[0].parse::<u32>().ok();
            let del = cols[1].parse::<u32>().ok();
            let path = if cols[2].is_empty() && i + 1 < parts.len() {
                i += 1;
                let new_p = parts[i];
                i += 1;
                new_p
            } else {
                cols[2]
            };
            if !path.is_empty() {
                stats.insert(path.to_owned(), (add, del));
            }
        }
    }

    let mut files = Vec::new();
    let text = String::from_utf8_lossy(&st_raw);
    let parts: Vec<&str> = text.split('\0').collect();
    let mut i = 0;
    while i < parts.len() {
        let code = parts[i];
        i += 1;
        if code.is_empty() {
            continue;
        }
        let status = &code[..1];
        if matches!(status, "R" | "C") {
            let old_path = parts.get(i).copied().unwrap_or_default();
            let new_path = parts.get(i + 1).copied().unwrap_or_default();
            i += 2;
            if new_path.is_empty() {
                continue;
            }
            let (add, del) = stats.get(new_path).copied().unwrap_or((None, None));
            files.push(json!({
                "status": status,
                "path": new_path,
                "oldPath": old_path,
                "additions": add,
                "deletions": del,
            }));
        } else {
            let path = parts.get(i).copied().unwrap_or_default();
            i += 1;
            if path.is_empty() {
                continue;
            }
            let (add, del) = stats.get(path).copied().unwrap_or((None, None));
            files.push(json!({
                "status": status,
                "path": path,
                "additions": add,
                "deletions": del,
            }));
        }
    }

    json!({ "type": "git:commit_files", "hash": hash, "files": files })
}

/// Builds a `git:file_diff` payload matching Naron's `bridge/server.mjs`.
pub fn commit_file_diff(cwd: &Path, raw_hash: &str, raw_path: &str, raw_old_path: Option<&str>) -> Value {
    let hash = raw_hash.trim();
    let rel = raw_path.trim_start_matches('/');
    let old_rel = raw_old_path.unwrap_or(rel).trim_start_matches('/');
    if !valid_hash(hash) || rel.is_empty() || rel.contains('\0') || old_rel.contains('\0') {
        return json!({ "type": "git:file_diff", "hash": hash, "path": rel, "error": "Invalid commit or file path" });
    }
    let Some(root) = repo_root(cwd) else {
        return json!({ "type": "git:file_diff", "hash": hash, "path": rel, "error": "Not a git repository" });
    };
    let short = hash.get(..7).unwrap_or(hash);
    let parent_spec = format!("{hash}^");
    let parent_hash = run_git(&root, &["rev-parse", "--verify", "--quiet", &parent_spec], 1024)
        .and_then(|b| String::from_utf8(b).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let read_blob = |rev: Option<&str>, p: &str| -> Result<String, &'static str> {
        let Some(r) = rev else { return Ok(String::new()) };
        let spec = format!("{r}:{p}");
        let Some(bytes) = run_git(&root, &["show", &spec], MAX_BLOB_BYTES) else {
            return Ok(String::new());
        };
        if bytes.contains(&0) {
            return Err("Binary or oversized file cannot be shown in Diff viewer.");
        }
        String::from_utf8(bytes)
            .map_err(|_| "Binary or oversized file cannot be shown in Diff viewer.")
    };

    let old_content = match read_blob(parent_hash.as_deref(), old_rel) {
        Ok(s) => s,
        Err(err) => return json!({ "type": "git:file_diff", "hash": hash, "path": rel, "error": err }),
    };
    let new_content = match read_blob(Some(hash), rel) {
        Ok(s) => s,
        Err(err) => return json!({ "type": "git:file_diff", "hash": hash, "path": rel, "error": err }),
    };

    let old_label = parent_hash
        .as_deref()
        .map_or_else(|| "empty".to_owned(), |p| format!("{} (parent)", p.get(..7).unwrap_or(p)));
    let full_path = root.join(rel);

    json!({
        "type": "git:file_diff",
        "hash": hash,
        "path": rel,
        "fullPath": full_path.to_string_lossy(),
        "oldLabel": old_label,
        "newLabel": short,
        "oldContent": old_content,
        "newContent": new_content,
    })
}

/// Checks out a verified local branch (if provided and valid) or a verified commit hash.
pub fn checkout(cwd: &Path, raw_hash: &str, raw_branch: Option<&str>) -> Value {
    let hash = raw_hash.trim();
    if !valid_hash(hash) {
        return json!({ "type": "git:checkout", "ok": false, "error": "Invalid commit hash" });
    }
    let Some(root) = repo_root(cwd) else {
        return json!({ "type": "git:checkout", "ok": false, "error": "Not a git repository" });
    };
    let mut target = hash.to_owned();
    if let Some(branch) = raw_branch.map(str::trim).filter(|b| !b.is_empty() && !b.starts_with('-') && !b.contains('\0')) {
        let ref_name = format!("refs/heads/{branch}");
        if run_git(&root, &["show-ref", "--verify", "--quiet", &ref_name], 16).is_some() {
            target = branch.to_owned();
        }
    }
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(&root)
        .args(["checkout", &target])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    match cmd.output() {
        Ok(out) if out.status.success() => json!({ "type": "git:checkout", "ok": true, "target": target }),
        Ok(out) => {
            let msg = String::from_utf8_lossy(&out.stderr);
            let first = msg.lines().next().unwrap_or("Checkout failed").trim();
            json!({ "type": "git:checkout", "ok": false, "target": target, "error": first })
        }
        Err(err) => json!({ "type": "git:checkout", "ok": false, "target": target, "error": err.to_string() }),
    }
}
