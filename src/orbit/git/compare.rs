//! Read both snapshots without checking out either revision.
use super::{MAX_BLOB_BYTES, Path, Value, json, repo_root, run_git};
use crate::orbit::remote::files::resolve_file;

fn snapshot(side: &Value, cwd: &Path) -> Result<Value, String> {
    let path = side["path"].as_str().ok_or("Missing path")?;
    let rev = side["rev"].as_str().unwrap_or_default();
    if path.is_empty() && rev.is_empty() {
        return Ok(Value::Null);
    }
    let full = resolve_file(path, cwd).ok_or("Invalid path")?;
    let bytes = if rev.is_empty() {
        if !full.is_file() {
            return Err(format!("File not found: {path}"));
        }
        crate::file_io::read(&full, MAX_BLOB_BYTES as u64).map_err(|e| e.to_string())?.0
    } else {
        let dir = full.ancestors().skip(1).find(|p| p.is_dir()).ok_or("Missing directory")?;
        let root = repo_root(dir).ok_or("Not a Git repository")?;
        let rel = full.strip_prefix(&root).map_err(|_| "File outside repository")?;
        let hash = run_git(
            &root,
            &["rev-parse", "--verify", "--end-of-options", &format!("{rev}^{{commit}}")],
            128,
        )
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| format!("Unknown revision: {rev}"))?;
        let spec = format!(
            "{}:{}",
            hash.trim(),
            rel.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/")
        );
        run_git(&root, &["cat-file", "blob", &spec], MAX_BLOB_BYTES)
            .ok_or_else(|| format!("Missing or oversized file at {rev}: {path}"))?
    };
    let text =
        String::from_utf8(bytes).ok().filter(|s| !s.contains('\0')).ok_or("Expected UTF-8 text")?;
    Ok(Value::String(text))
}

pub fn compare_files(msg: &Value, cwd: &Path) -> Result<Value, String> {
    let left = snapshot(&msg["sides"][0], cwd)?;
    let right = snapshot(&msg["sides"][1], cwd)?;
    Ok(json!({"type":"file:comparison", "texts":[left,right]}))
}

#[test]
fn reads_historical_paths_and_rejects_missing_versions() {
    let repo = tempfile::tempdir().unwrap();
    let dir = repo.path();
    let git = |args: &[&str]| assert!(run_git(dir, args, 4096).is_some());
    git(&["init", "-b", "main"]);
    std::fs::write(dir.join("old.txt"), "first").unwrap();
    git(&["add", "old.txt"]);
    git(&["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-m", "first"]);
    std::fs::rename(dir.join("old.txt"), dir.join("new.txt")).unwrap();
    let mut msg = json!({"sides":[{"path":"old.txt","rev":"HEAD"},{"path":"new.txt","rev":""}]});
    assert_eq!(compare_files(&msg, dir).unwrap()["texts"], json!(["first", "first"]));
    msg["sides"][0]["rev"] = json!("HEAD~1");
    assert!(compare_files(&msg, dir).is_err());
}
