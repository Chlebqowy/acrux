//! The file messages of Orbit's bridge (`agy-pocket/bridge/server.mjs`: `file:*`, `fs:*`), so a
//! phone can browse, open and save this computer's files while Acrux shares a tab. Each
//! handler takes the request and the shared workspace folder, and returns the reply or the
//! `bridge:error` message. Callers have already authenticated the client with the bridge token.

use std::collections::HashMap;
use tokio::io::{AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use base64::Engine as _;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// Largest file the editors open (`file:read`, `file:read_bytes`).
const MAX_READ: u64 = 2 * 1024 * 1024;
/// Largest file the editors save.
const MAX_WRITE: usize = 4 * 1024 * 1024;

type Reply = Result<Value, String>;

/// The reply to `msg` if it is a file message; `None` for every other type.
pub fn handle(msg: &Value, workspace: &Path) -> Option<Reply> {
    let kind = msg.get("type")?.as_str()?;
    let fallback = if workspace.as_os_str().is_empty() { home() } else { workspace.to_owned() };
    let base = |key: &str| {
        msg.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| fallback.clone(), PathBuf::from)
    };
    Some(match kind {
        "file:read" | "file:read_bytes" => read(msg, &base("cwd"), kind == "file:read_bytes"),
        "file:write" | "file:write_bytes" => write(msg, &base("cwd"), kind == "file:write_bytes"),
        "file:trash" => trash(msg),
        "file:open" => open(msg, &base("cwd")),
        "fs:create" => create(msg, &base("baseCwd")),
        "fs:list_dirs" => Ok(list_dirs(
            msg.get("path").and_then(Value::as_str).unwrap_or_default(),
            &base("baseCwd"),
            msg.get("includeFiles").and_then(Value::as_bool).unwrap_or(false),
        )),
        _ => return None,
    })
}

fn text<'a>(msg: &'a Value, key: &str) -> &'a str {
    msg.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn home() -> PathBuf {
    crate::storage::home().unwrap_or_default()
}

/// Lexically collapse `.` and `..` components, matching Node's `path.resolve`.
fn normalize(path: PathBuf) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !matches!(out.components().next_back(), Some(Component::RootDir | Component::Prefix(_))) {
                    out.push(comp);
                }
            }
            other => out.push(other),
        }
    }
    if out.as_os_str().is_empty() { PathBuf::from(".") } else { out }
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

/// `GET /api/file?path=&cwd=`: the file's bytes, which the phone hands to other apps.
pub async fn serve(
    stream: &mut (impl AsyncWrite + Unpin),
    query: &HashMap<String, String>,
    workspace: &Path,
) -> anyhow::Result<()> {
    let get = |key: &str| query.get(key).map(String::as_str).unwrap_or_default();
    let raw = get("path");
    let full = resolve_file(raw, &resolve_dir(get("cwd"), workspace));
    let opened = match full {
        Some(full) => match tokio::fs::File::open(&full).await {
            Ok(file) => file.metadata().await.ok().filter(|m| m.is_file()).map(|m| (full, file, m.len())),
            Err(_) => None,
        },
        None => None,
    };
    let Some((full, file, len)) = opened else {
        let body = json!({ "error": format!("File not found: {raw}") }).to_string();
        let head = format!(
            "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(body.as_bytes()).await?;
        stream.flush().await?;
        return Ok(());
    };
    // Quotes and control characters would break out of the header.
    let name: String = full
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .filter(|c| *c != '"' && !c.is_control())
        .collect();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {len}\r\nContent-Disposition: inline; filename=\"{name}\"\r\nConnection: close\r\n\r\n",
        mime_of(&full)
    );
    stream.write_all(head.as_bytes()).await?;
    tokio::io::copy(&mut file.take(len), stream).await?;
    stream.flush().await?;
    Ok(())
}

/// The bridge's `MIME` table; anything else is served as text, like there.
fn mime_of(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "py" => "text/x-python; charset=utf-8",
        "sh" => "text/x-shellscript; charset=utf-8",
        "yaml" | "yml" => "text/yaml; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "apk" => "application/vnd.android.package-archive",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        _ => "text/plain; charset=utf-8",
    }
}

/// A file path as typed: `file://` URLs, `~`, and relative to `cwd`; `None` when empty.
pub fn resolve_file(raw: &str, cwd: &Path) -> Option<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let raw = raw.split('#').next().unwrap_or_default();
    let raw = match raw.strip_prefix("file://") {
        Some(rest) if cfg!(windows) => percent_decode(rest.trim_start_matches('/')),
        Some(rest) => format!("/{}", percent_decode(rest.trim_start_matches('/'))),
        None => raw.to_owned(),
    };
    let path = match raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        Some(rest) => home().join(rest),
        None if raw == "~" => home(),
        None => PathBuf::from(&raw),
    };
    let resolved = if path.is_absolute() {
        path
    } else {
        let base = if cwd.as_os_str().is_empty() { home() } else { cwd.to_owned() };
        base.join(path)
    };
    Some(normalize(resolved))
}

/// A folder as typed; empty means `base`.
pub fn resolve_dir(raw: &str, base: &Path) -> PathBuf {
    let fallback = if base.as_os_str().is_empty() { home() } else { base.to_owned() };
    let raw = raw.trim();
    if raw.is_empty() {
        return normalize(fallback);
    }
    resolve_file(raw, &fallback).unwrap_or_else(|| normalize(fallback))
}

fn mtime_ms(meta: &fs::Metadata) -> f64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

fn read(msg: &Value, cwd: &Path, bytes_mode: bool) -> Reply {
    let raw = text(msg, "path");
    let full = resolve_file(raw, cwd).filter(|p| p.exists()).ok_or_else(|| format!("File not found: {raw}"))?;
    let meta = fs::metadata(&full).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(format!("Not a regular file: {raw}"));
    }
    if meta.len() > MAX_READ {
        let kind = if bytes_mode { "hex" } else { "visual" };
        return Err(format!("File too large for {kind} editor ({} KB, max 2 MB)", meta.len() / 1024));
    }
    let (data, revision) = crate::file_io::read(&full, MAX_READ).map_err(|e| e.to_string())?;
    let path = full.to_str().ok_or("Unsupported path encoding")?;
    if bytes_mode {
        let content = base64::engine::general_purpose::STANDARD.encode(&data);
        return Ok(json!({ "type": "file:content", "revision": revision, "path": path, "contentBase64": content, "size": meta.len(), "mtimeMs": mtime_ms(&meta) }));
    }
    // Binary data would crash a text field, and saving a lossy decode would corrupt the file.
    let content = match String::from_utf8(data) {
        Ok(content) if !content.contains('\0') => content,
        _ => return Err("Not a UTF-8 text file, so the editor cannot open it.".to_owned()),
    };
    Ok(json!({ "type": "file:content", "revision": revision, "path": path, "content": content, "size": meta.len(), "mtimeMs": mtime_ms(&meta) }))
}

fn write(msg: &Value, cwd: &Path, bytes_mode: bool) -> Reply {
    let raw = text(msg, "path");
    let full = resolve_file(raw, cwd).ok_or_else(|| format!("Invalid file path: {raw}"))?;
    let data = if bytes_mode {
        // A missing payload must not truncate the file.
        let b64 = msg.get("contentBase64").and_then(Value::as_str).ok_or("Missing file content.")?;
        base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| "File content isn't valid base64.".to_owned())?
    } else {
        msg["content"].as_str().ok_or("Missing file content.")?.as_bytes().to_vec()
    };
    if data.len() > MAX_WRITE {
        return Err("File content exceeds 4 MB safety limit.".to_owned());
    }
    if let Some(dir) = full.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    use crate::file_io::{save, Expected};
    let expected = match msg.get("expectedRevision") {
        None => Expected::Any,
        Some(Value::Null) => Expected::New,
        Some(Value::String(v)) => Expected::Revision(v),
        _ => return Err("Invalid file revision".into()),
    };
    let revision = save(&full, &data, expected).map_err(|e| e.to_string())?;
    let meta = fs::metadata(&full).map_err(|e| e.to_string())?;
    Ok(json!({ "type": "file:saved", "revision": revision, "path": full.to_string_lossy(), "bytes": meta.len(), "mtimeMs": mtime_ms(&meta) }))
}

/// Moves a file into `~/.orbit-trash` (the bridge's own trash, shared with Orbit).
fn trash(msg: &Value) -> Reply {
    let source = PathBuf::from(text(msg, "path"));
    if !source.is_absolute() {
        return Err("Trash requires an absolute file path.".to_owned());
    }
    // Resolve the parent only, so a symlink is moved without touching its target.
    let parent = fs::canonicalize(source.parent().ok_or("Trash requires a file path.")?).map_err(|e| e.to_string())?;
    let name = source.file_name().ok_or("Trash requires a file path.")?;
    let full = parent.join(name);
    let meta = fs::symlink_metadata(&full).map_err(|e| e.to_string())?;
    if !meta.is_file() && !meta.file_type().is_symlink() {
        return Err("Only files can be moved to Trash.".to_owned());
    }
    let trash = fs::canonicalize(home()).map_err(|e| e.to_string())?.join(".orbit-trash");
    fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
    if !fs::symlink_metadata(&trash).is_ok_and(|m| m.is_dir()) {
        return Err(".orbit-trash must be a directory.".to_owned());
    }
    if full.starts_with(&trash) {
        return Err("This file is already in .orbit-trash.".to_owned());
    }
    let entry = (0..1000)
        .map(|i| trash.join(format!("item-{:x}-{i}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()))))
        .find(|dir| fs::create_dir(dir).is_ok())
        .ok_or("Couldn't create a trash entry.")?;
    let destination = entry.join(name);
    if let Err(error) = fs::rename(&full, &destination) {
        let _ = fs::remove_dir(&entry);
        return Err(format!("Couldn't move the file to .orbit-trash: {error}"));
    }
    Ok(json!({ "type": "file:trashed", "path": text(msg, "path"), "trashPath": destination.to_string_lossy() }))
}

fn open(msg: &Value, cwd: &Path) -> Reply {
    let raw = text(msg, "path");
    let full = resolve_file(raw, cwd).filter(|p| p.exists()).ok_or_else(|| format!("File not found: {raw}"))?;
    open::that_detached(&full).map_err(|e| format!("Couldn't open {}: {e}", full.display()))?;
    Ok(json!({ "type": "file:opened", "path": full.to_string_lossy() }))
}

/// A new file or folder from the file browser: one plain name inside an existing folder.
fn create(msg: &Value, base: &Path) -> Reply {
    let dir = resolve_dir(text(msg, "dir"), base);
    let name = text(msg, "name").trim();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err("Use a plain name without slashes".to_owned());
    }
    if !dir.is_dir() {
        return Err(format!("Folder not found: {}", text(msg, "dir")));
    }
    let target = dir.join(name);
    if target.exists() {
        return Err(format!("{name} already exists"));
    }
    let is_dir = text(msg, "kind") == "dir";
    if is_dir {
        fs::create_dir(&target)
    } else {
        fs::OpenOptions::new().write(true).create_new(true).open(&target).map(drop)
    }
    .map_err(|e| e.to_string())?;
    Ok(json!({ "type": "fs:created", "path": target.to_string_lossy(), "kind": if is_dir { "dir" } else { "file" } }))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    false
}

/// The folder picker's listing: sub-folders (hidden last, 120 at most), and files if asked.
fn list_dirs(raw: &str, base: &Path, include_files: bool) -> Value {
    let cwd = resolve_dir(raw, base);
    let shown = cwd.to_string_lossy().into_owned();
    let home = home().to_string_lossy().into_owned();
    let fail = |parent: Option<String>, error: String| {
        json!({ "type": "fs:dirs", "cwd": shown, "path": shown, "parent": parent, "home": home, "dirs": [], "error": error })
    };
    let parent_of = |p: &Path| p.parent().filter(|q| *q != p).map(|q| q.to_string_lossy().into_owned());
    if !cwd.exists() {
        return fail(None, format!("Directory not found: {shown}"));
    }
    if !cwd.is_dir() {
        return fail(parent_of(&cwd), format!("Not a directory: {shown}"));
    }
    let entries = match fs::read_dir(&cwd) {
        Ok(entries) => entries.flatten().collect::<Vec<_>>(),
        Err(error) => return fail(None, error.to_string()),
    };
    let item = |name: &str| json!({ "name": name, "path": cwd.join(name).to_string_lossy() });
    let mut dirs: Vec<String> = entries
        .iter()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() || (t.is_symlink() && e.path().is_dir())))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n != "node_modules" && n != ".git")
        .collect();
    dirs.sort_by_cached_key(|n| (n.starts_with('.'), n.to_lowercase()));
    dirs.truncate(120);
    let mut reply = json!({
        "type": "fs:dirs", "cwd": shown, "path": shown, "parent": parent_of(&cwd), "home": home,
        "dirs": dirs.iter().map(|n| item(n)).collect::<Vec<_>>(),
    });
    if include_files {
        let mut files: Vec<_> = entries
            .iter()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file() || (t.is_symlink() && !e.path().is_dir())))
            .filter_map(|e| Some((e.file_name().into_string().ok()?, e)))
            .collect();
        files.sort_by_cached_key(|(n, _)| n.to_lowercase());
        files.truncate(300);
        // `link` and `exec` pick the LS_COLORS type of the phone's file list (the bridge's `fileEntry`).
        let rows: Vec<Value> = files
            .iter()
            .map(|(name, entry)| {
                let mut row = item(name);
                if entry.file_type().is_ok_and(|t| t.is_symlink()) {
                    row["link"] = json!(true);
                } else if is_executable(&entry.path()) {
                    row["exec"] = json!(true);
                }
                row
            })
            .collect();
        reply.as_object_mut().unwrap().extend(crate::filename_colors::snapshot().as_object().unwrap().clone());
        reply["files"] = Value::Array(rows);
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("acrux-files-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn call(msg: Value, workspace: &Path) -> Reply {
        handle(&msg, workspace).expect("a file message")
    }

    #[test]
    fn writes_reads_and_lists() {
        let ws = dir("rw");
        let saved = call(json!({ "type": "file:write", "path": "sub/a.txt", "content": "hi" }), &ws).unwrap();
        assert_eq!(saved["type"], "file:saved");
        let read = call(json!({ "type": "file:read", "path": "sub/a.txt" }), &ws).unwrap();
        assert_eq!(read["content"], "hi");
        let bytes = call(json!({ "type": "file:read_bytes", "path": "sub/a.txt" }), &ws).unwrap();
        assert_eq!(bytes["contentBase64"], "aGk=");
        let listing = call(json!({ "type": "fs:list_dirs", "path": "", "includeFiles": true }), &ws).unwrap();
        assert_eq!(listing["dirs"][0]["name"], "sub");
        assert!(listing["lsColors"].is_string());
        let _ = fs::remove_dir_all(ws);
    }

    #[cfg(unix)]
    #[test]
    fn listing_flags_links_and_executables() {
        use std::os::unix::fs::PermissionsExt as _;
        let ws = dir("flags");
        fs::write(ws.join("plain"), "x").unwrap();
        fs::write(ws.join("run.sh"), "x").unwrap();
        fs::set_permissions(ws.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink(ws.join("plain"), ws.join("ln")).unwrap();
        let listing = call(json!({ "type": "fs:list_dirs", "path": "", "includeFiles": true }), &ws).unwrap();
        let row = |name: &str| listing["files"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap().clone();
        assert_eq!((row("ln")["link"].as_bool(), row("ln").get("exec")), (Some(true), None));
        assert_eq!((row("run.sh")["exec"].as_bool(), row("run.sh").get("link")), (Some(true), None));
        assert!(row("plain").get("link").is_none() && row("plain").get("exec").is_none());
        let _ = fs::remove_dir_all(ws);
    }

    #[test]
    fn invalid_or_outdated_writes_do_not_erase_files() {
        let ws = tempfile::tempdir().unwrap();
        let dir = ws.path();
        let path = dir.join("x");
        fs::write(&path, b"old").unwrap();
        let old = call(json!({"type":"file:read", "path":"x"}), dir).unwrap();
        let mut msg = json!({"type":"file:write", "path":"x", "expectedRevision":old["revision"]});
        assert!(call(msg.clone(), dir).is_err());
        for v in [Value::Null, json!(3)] {
            msg["content"] = v;
            assert!(call(msg.clone(), dir).is_err());
        }
        assert_eq!(fs::read(&path).unwrap(), b"old");
        msg["content"] = json!("");
        call(msg.clone(), dir).unwrap();
        msg["content"] = json!("lost");
        assert!(call(msg, dir).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"");
    }

    #[test]
    fn refuses_binary_big_and_missing() {
        let ws = dir("refuse");
        fs::write(ws.join("b.bin"), [0u8, 159, 146, 150]).unwrap();
        assert!(call(json!({ "type": "file:read", "path": "b.bin" }), &ws).is_err());
        assert!(call(json!({ "type": "file:read_bytes", "path": "b.bin" }), &ws).is_ok());
        assert!(call(json!({ "type": "file:read", "path": "nope" }), &ws).is_err());
        assert!(call(json!({ "type": "file:write_bytes", "path": "x" }), &ws).is_err());
        assert!(!ws.join("x").exists());
        let _ = fs::remove_dir_all(ws);
    }

    #[test]
    fn create_takes_plain_names_only() {
        let ws = dir("create");
        assert!(call(json!({ "type": "fs:create", "dir": "", "name": "../x" }), &ws).is_err());
        assert!(call(json!({ "type": "fs:create", "dir": "", "name": "new", "kind": "dir" }), &ws).is_ok());
        assert!(call(json!({ "type": "fs:create", "dir": "", "name": "new" }), &ws).is_err());
        let _ = fs::remove_dir_all(ws);
    }

    #[test]
    fn other_messages_are_not_ours() {
        assert!(handle(&json!({ "type": "session:prompt" }), Path::new(".")).is_none());
    }

    #[test]
    fn normalizes_parent_empty_base_and_limits() {
        let ws = dir("norm");
        let sub = ws.join("a").join("b");
        fs::create_dir_all(&sub).unwrap();
        let listing = call(json!({ "type": "fs:list_dirs", "path": "..", "baseCwd": sub }), &ws).unwrap();
        assert_eq!(PathBuf::from(listing["cwd"].as_str().unwrap()), ws.join("a"));
        assert_eq!(PathBuf::from(listing["parent"].as_str().unwrap()), ws);

        // Empty cwd / baseCwd falls back to workspace.
        let saved = call(json!({ "type": "file:write", "path": "x.txt", "cwd": "", "content": "ok" }), &ws).unwrap();
        assert_eq!(saved["type"], "file:saved");
        let read = call(json!({ "type": "file:read", "path": "x.txt", "cwd": "" }), &ws).unwrap();
        assert_eq!(read["content"], "ok");

        // Size limits (2 MB read, 4 MB write).
        let over_write = "a".repeat(MAX_WRITE + 1);
        assert!(call(json!({ "type": "file:write", "path": "huge.txt", "content": over_write }), &ws).is_err());
        fs::write(ws.join("big.txt"), vec![b'a'; (MAX_READ as usize) + 1]).unwrap();
        assert!(call(json!({ "type": "file:read", "path": "big.txt" }), &ws).is_err());
        assert!(call(json!({ "type": "file:read_bytes", "path": "big.txt" }), &ws).is_err());
        let _ = fs::remove_dir_all(ws);
    }

    #[test]
    fn resolves_file_url_with_spaces() {
        let ws = dir("url");
        let target = ws.join("my file.txt");
        fs::write(&target, "space").unwrap();
        let raw = format!("file:///{}#L1", target.to_string_lossy().replace('\\', "/").replace(' ', "%20"));
        let read = call(json!({ "type": "file:read", "path": raw }), &ws).unwrap();
        assert_eq!(read["content"], "space");
        let _ = fs::remove_dir_all(ws);
    }

    #[test]
    fn trash_rejects_relative_and_dirs() {
        let ws = dir("trash-reject");
        assert!(call(json!({ "type": "file:trash", "path": "rel.txt" }), &ws).is_err());
        assert!(call(json!({ "type": "file:trash", "path": ws }), &ws).is_err());
        let _ = fs::remove_dir_all(ws);
    }
}
