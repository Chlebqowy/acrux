//! The files one chat turn touched: paths from tool-call inputs (Claude, agy and Codex shapes),
//! +/- line counts from edits (exact Myers LCS diff), `[name](file://...)` links in the text,
//! and ACP `locations` / `diff_preview` fallbacks.
//!
//! Copied 1:1 from Orbit mobile (`agy-pocket/core/orbit-core/src/diff.rs` and `files.rs`),
//! with `extract_from_records` adapting Acrux's `ToolCallRecord`.

use serde_json::Value;

use crate::orbit::acp::ToolCallKind;
use crate::orbit::state::ToolCallRecord;
use crate::ui::files::split_location;

// ---------------------------------------------------------------------------------------------
// Changed-line counts (copied 1:1 from agy-pocket/core/orbit-core/src/diff.rs)

/// Splits like JS `s.split(/\r?\n/)`, but an empty string has no lines.
pub fn lines(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return Vec::new();
    }
    s.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect()
}

/// Number of lines as JS `s.split(/\r?\n/).length` (0 for an empty string).
pub fn count_lines(s: &str) -> u32 {
    if s.is_empty() {
        0
    } else {
        s.bytes().filter(|&b| b == b'\n').count() as u32 + 1
    }
}

/// Longest edit distance the exact count explores before falling back to the trimmed
/// line counts (keeps huge rewrites O(n) instead of O(n·d)).
const MAX_D: usize = 4096;

/// `(added, removed)` lines turning `old` into `new`: common prefix/suffix trimmed, then the
/// exact LCS of the middle via Myers' O(ND) algorithm.
pub fn diff_counts(old: &str, new: &str) -> (u32, u32) {
    let a = lines(old);
    let b = lines(new);
    let mut start = 0;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }
    let (mut ea, mut eb) = (a.len(), b.len());
    while ea > start && eb > start && a[ea - 1] == b[eb - 1] {
        ea -= 1;
        eb -= 1;
    }
    let (ma, mb) = (&a[start..ea], &b[start..eb]);
    match myers_distance(ma, mb) {
        // d = added + removed, and added - removed = len(b) - len(a)
        Some(d) => {
            let n = ma.len() as i64;
            let m = mb.len() as i64;
            let d = d as i64;
            (((d + m - n) / 2) as u32, ((d - m + n) / 2) as u32)
        }
        None => (mb.len() as u32, ma.len() as u32),
    }
}

/// Shortest edit script length (insertions + deletions), or `None` past [`MAX_D`].
fn myers_distance(a: &[&str], b: &[&str]) -> Option<usize> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    if n == 0 || m == 0 {
        return Some((n + m) as usize);
    }
    let max = ((n + m) as usize).min(MAX_D) as isize;
    let off = max + 1;
    let mut v = vec![0isize; (2 * max + 3) as usize];
    for d in 0..=max {
        let mut k = -d;
        while k <= d {
            let i = (k + off) as usize;
            let mut x = if k == -d || (k != d && v[i - 1] < v[i + 1]) { v[i + 1] } else { v[i - 1] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[i] = x;
            if x >= n && y >= m {
                return Some(d as usize);
            }
            k += 2;
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// File touch extraction (copied 1:1 from agy-pocket/core/orbit-core/src/files.rs)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall<'a> {
    pub title: &'a str,
    /// Raw tool input, usually JSON
    pub input: &'a str,
    pub output: &'a str,
    /// ACP fallback: tool kind when `title` doesn't name the verb.
    pub kind: Option<ToolCallKind>,
    /// ACP fallback: first reported file location when `input` lacks a path field.
    pub location: Option<&'a str>,
    /// ACP fallback: unified diff preview when `input`/`output` don't carry +/- counts.
    pub diff_preview: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTouch {
    pub path: String,
    pub name: String,
    /// "Written" | "Edited" | "Changed" | "Read" | "File"
    pub action: &'static str,
    pub added: u32,
    pub removed: u32,
}

impl FileTouch {
    /// Whether this file was modified (`Written`, `Edited`, or `Changed`) rather than only read
    /// or referenced.
    pub fn is_changed(&self) -> bool {
        matches!(self.action, "Written" | "Edited" | "Changed")
    }
}

/// Extracts touched files from Acrux's `ToolCallRecord`s and turn markdown text.
pub fn extract_from_records(tools: &[&ToolCallRecord], text: &str) -> Vec<FileTouch> {
    extract_from_records_with_changed(tools, text, &[])
}

/// Extracts touched files from Acrux's `ToolCallRecord`s, turn markdown text, and shell-modified
/// file paths detected via `changed_files_since`.
pub fn extract_from_records_with_changed(
    tools: &[&ToolCallRecord],
    text: &str,
    changed: &[String],
) -> Vec<FileTouch> {
    let calls: Vec<ToolCall<'_>> = tools
        .iter()
        .map(|tc| ToolCall {
            title: &tc.title,
            input: &tc.raw_input,
            output: &tc.raw_output,
            kind: Some(tc.kind),
            location: tc.locations.first().map(String::as_str),
            diff_preview: tc.diff_preview.as_deref(),
        })
        .collect();
    extract(&calls, text, changed)
}

/// `changed`: absolute paths that shell commands modified.
pub fn extract(tool_calls: &[ToolCall<'_>], text: &str, changed: &[String]) -> Vec<FileTouch> {
    let mut out: Vec<FileTouch> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    let mut add = |raw: &str, action: &'static str, added: u32, removed: u32| {
        let clean = clean_path(raw);
        if clean.is_empty() {
            return;
        }
        let key = clean.to_lowercase();
        if let Some(i) = keys.iter().position(|k| *k == key) {
            let prev = &mut out[i];
            if action == "Written" || action == "Edited" {
                prev.action = action;
            }
            prev.added += added;
            prev.removed += removed;
        } else {
            let name = clean.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or(&clean).to_string();
            keys.push(key);
            out.push(FileTouch { path: clean, name, action, added, removed });
        }
    };

    for tc in tool_calls {
        let t = tc.title.to_lowercase();
        let mut action = if t.contains("write") || t.contains("create") {
            "Written"
        } else if t.contains("edit") || t.contains("replace") {
            "Edited"
        } else if t.contains("read") || t.contains("view") {
            "Read"
        } else {
            "File"
        };
        if action == "File"
            && let Some(kind) = tc.kind
        {
            action = match kind {
                ToolCallKind::Edit | ToolCallKind::Delete | ToolCallKind::Move => "Edited",
                ToolCallKind::Read => "Read",
                _ => "File",
            };
        }
        let mut path = String::new();
        let (mut added, mut removed) = (0u32, 0u32);

        if !tc.input.is_empty() {
            match serde_json::from_str::<Value>(tc.input) {
                Ok(obj) => {
                    let candidate = ["file_path", "path", "Path", "TargetFile", "AbsolutePath", "notebook_path"]
                        .iter()
                        .map(|k| obj.get(*k))
                        .find(|v| v.is_some_and(truthy))
                        .flatten();
                    if let Some(Value::String(s)) = candidate {
                        path = s.clone();
                    }
                    let mut tally = |o: &str, n: &str| {
                        let (a, r) = diff_counts(o, n);
                        added += a;
                        removed += r;
                    };
                    if let Some(Value::Array(edits)) = obj.get("edits") {
                        for ed in edits {
                            tally(&js_string(ed, &["old_string", "Target"]), &js_string(ed, &["new_string", "Replacement"]));
                        }
                    } else if obj.get("old_string").is_some() || obj.get("new_string").is_some() {
                        tally(&js_string(&obj, &["old_string"]), &js_string(&obj, &["new_string"]));
                    } else if obj.get("Target").is_some() || obj.get("Replacement").is_some() {
                        tally(&js_string(&obj, &["Target"]), &js_string(&obj, &["Replacement"]));
                    } else if action == "Written"
                        && let Some(Value::String(c)) = obj.get("content").or_else(|| obj.get("Content"))
                    {
                        added += count_lines(c);
                    }
                }
                Err(_) => {
                    if let Some(p) = loose_path(tc.input) {
                        path = p.to_string();
                    }
                }
            }
        }

        if path.is_empty()
            && let Some(loc) = tc.location
        {
            let (loc_path, _) = split_location(loc);
            if !loc_path.is_empty() {
                path = loc_path.to_owned();
            }
        }

        if added == 0
            && removed == 0
            && !tc.output.is_empty()
            && let Some((a, r)) = output_line_counts(tc.output)
        {
            added = a;
            removed = r;
        }
        if added == 0
            && removed == 0
            && let Some(diff) = tc.diff_preview
        {
            let a = diff.lines().filter(|l| l.starts_with('+') && !l.starts_with("+++")).count() as u32;
            let r = diff.lines().filter(|l| l.starts_with('-') && !l.starts_with("---")).count() as u32;
            added = a;
            removed = r;
        }
        if !path.is_empty() {
            add(&path, action, added, removed);
        }
    }

    for link in file_links(text) {
        add(link, "File", 0, 0);
    }
    for path in changed {
        // A tool may have named the same file relative to the working directory
        let known = out.iter_mut().find(|f| *path == f.path || path.ends_with(&format!("/{}", f.path)));
        match known {
            Some(f) if matches!(f.action, "Read" | "File") => f.action = "Changed",
            Some(_) => {}
            None => {
                let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
                out.push(FileTouch { path: path.clone(), name, action: "Changed", added: 0, removed: 0 });
            }
        }
    }
    out
}

/// JS truthiness of a JSON value
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `String(obj.a ?? obj.b ?? '')`
fn js_string(obj: &Value, keys: &[&str]) -> String {
    for k in keys {
        match obj.get(*k) {
            None | Some(Value::Null) => continue,
            Some(Value::String(s)) => return s.clone(),
            Some(v) => return v.to_string(),
        }
    }
    String::new()
}

/// `file:///x` -> `/x`, `file://x` -> `x`, drop `#fragment`, trim.
fn clean_path(raw: &str) -> String {
    let mut s = raw;
    if s.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("file:")) && s[5..].starts_with('/') {
        let rest = &s[5..];
        let slashes = rest.bytes().take_while(|&b| b == b'/').count();
        s = &rest[slashes..];
        if slashes == 3 {
            return format!("/{}", s.split('#').next().unwrap_or("")).trim().to_string();
        }
    }
    s.split('#').next().unwrap_or("").trim().to_string()
}

/// Non-JSON input: `(file_path|path|Path) [:=] ["']?value`
fn loose_path(input: &str) -> Option<&str> {
    for key in ["file_path", "path", "Path"] {
        let mut from = 0;
        while let Some(i) = input[from..].find(key) {
            let after = &input[from + i + key.len()..];
            let rest = after.trim_start();
            if let Some(rest) = rest.strip_prefix([':', '=']) {
                let rest = rest.trim_start();
                let rest = rest.strip_prefix(['"', '\'']).unwrap_or(rest);
                let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')')).unwrap_or(rest.len());
                if end > 0 {
                    return Some(&rest[..end]);
                }
            }
            from += i + key.len();
        }
    }
    None
}

/// `(+12 / -3 lines)` in a tool's output
fn output_line_counts(out: &str) -> Option<(u32, u32)> {
    let mut from = 0;
    while let Some(i) = out[from..].find("(+") {
        let s = &out[from + i + 2..];
        let (a, rest) = take_digits(s);
        if let Some(a) = a {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix('/')
                && let Some(rest) = rest.trim_start().strip_prefix('-')
            {
                let (r, rest) = take_digits(rest);
                let tail = rest.trim_start().to_ascii_lowercase();
                if let Some(r) = r
                    && (tail.starts_with("lines)") || tail.starts_with("line)"))
                {
                    return Some((a, r));
                }
            }
        }
        from += i + 2;
    }
    None
}

fn take_digits(s: &str) -> (Option<u32>, &str) {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    (s[..end].parse().ok(), &s[end..])
}

/// Targets of `[label](file://...)` links
fn file_links(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("](file://") {
        let at = from + i;
        // a non-empty `[label` without `]` must precede
        let label_ok = text[..at].rfind('[').is_some_and(|o| o + 1 < at && !text[o + 1..at].contains(']'));
        let url = &text[at + 2..];
        let end = url.find(|c: char| c.is_whitespace() || c == ')').unwrap_or(url.len());
        if label_ok && url[end..].starts_with(')') && end > "file://".len() {
            out.push(&url[..end]);
        }
        from = at + 2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::acp::ToolCallStatus;
    use std::time::Instant;

    fn tc<'a>(title: &'a str, input: &'a str, output: &'a str) -> ToolCall<'a> {
        ToolCall { title, input, output, kind: None, location: None, diff_preview: None }
    }

    #[test]
    fn unicode_paths_need_no_byte_boundary_at_the_scheme_length() {
        for path in ["src/日本.rs", "abcdé.txt", "a🪐.txt"] {
            assert_eq!(clean_path(path), path);
        }
        assert_eq!(clean_path("FILE:///日本.rs#L1"), "/日本.rs");
    }

    #[test]
    fn counts() {
        assert_eq!(diff_counts("", ""), (0, 0));
        assert_eq!(diff_counts("", "a\nb"), (2, 0));
        assert_eq!(diff_counts("a\nb\nc", "a\nB\nc"), (1, 1));
        assert_eq!(diff_counts("x\na\nb\ny", "x\nn\na\nb\ny"), (1, 0));
        assert_eq!(diff_counts("1\n2\n3\n4", "1\n3\n4\n5"), (1, 1));
        assert_eq!(diff_counts("a\r\nb", "a\nb"), (0, 0));
    }

    #[test]
    fn line_counts() {
        assert_eq!(count_lines(""), 0);
        assert_eq!(count_lines("a"), 1);
        assert_eq!(count_lines("a\n"), 2);
    }

    #[test]
    fn claude_edit_and_write() {
        let calls = [
            tc("Edit", r#"{"file_path":"/p/src/a.ts","old_string":"x\ny","new_string":"x\nz\nw"}"#, ""),
            tc("Write", r#"{"file_path":"/p/b.md","content":"1\n2\n3"}"#, ""),
            tc("Read", r#"{"file_path":"/P/SRC/A.ts"}"#, ""),
        ];
        let f = extract(&calls, "", &[]);
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].name.as_str(), f[0].action, f[0].added, f[0].removed), ("a.ts", "Edited", 2, 1));
        assert_eq!((f[1].action, f[1].added), ("Written", 3));
    }

    #[test]
    fn command_changes_merge_with_tool_files() {
        let calls = [tc("Read", r#"{"file_path":"src/a.ts"}"#, ""), tc("Write", r#"{"file_path":"/p/b.md","content":"1"}"#, "")];
        let f = extract(&calls, "", &["/p/src/a.ts".into(), "/p/b.md".into(), "/p/c.log".into()]);
        let got: Vec<_> = f.iter().map(|f| (f.name.as_str(), f.action)).collect();
        assert_eq!(got, [("a.ts", "Changed"), ("b.md", "Written"), ("c.log", "Changed")]);
    }

    #[test]
    fn agy_multi_edit_output_and_links() {
        let calls = [
            tc("Replace file content", r#"{"TargetFile":"C:\\w\\m.rs","edits":[{"Target":"a","Replacement":"b"}]}"#, ""),
            tc("Run edit", "path = /tmp/q.txt", "done (+4 / -2 lines)"),
        ];
        let f = extract(&calls, "see [notes](file:///home/u/n.md#L3) and [x](file://rel/y.txt)", &[]);
        assert_eq!(f[0].name, "m.rs");
        assert_eq!((f[0].added, f[0].removed), (1, 1));
        assert_eq!((f[1].path.as_str(), f[1].added, f[1].removed), ("/tmp/q.txt", 4, 2));
        assert_eq!(f[2].path, "/home/u/n.md");
        assert_eq!(f[3].path, "rel/y.txt");
    }

    #[test]
    fn is_changed_distinguishes_writes_edits_and_reads() {
        let touch = |action: &'static str| FileTouch { path: "/a".into(), name: "a".into(), action, added: 0, removed: 0 };
        assert!(touch("Written").is_changed());
        assert!(touch("Edited").is_changed());
        assert!(touch("Changed").is_changed());
        assert!(!touch("Read").is_changed());
        assert!(!touch("File").is_changed());
    }

    #[test]
    fn acp_records_fallback_to_locations_kind_and_diff_preview() {
        let r1 = ToolCallRecord {
            id: "t1".into(),
            title: "Inspect file".into(),
            kind: ToolCallKind::Read,
            status: ToolCallStatus::Completed,
            raw_input: String::new(),
            raw_output: String::new(),
            diff_preview: None,
            locations: vec!["src/acp/client.rs:10".into()],
            parent_id: None,
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: Some(12),
            expanded: false,
        };
        let r2 = ToolCallRecord {
            id: "t2".into(),
            title: "Patch".into(),
            kind: ToolCallKind::Edit,
            status: ToolCallStatus::Completed,
            raw_input: r#"{"Path":"src/ui/mod.rs"}"#.into(),
            raw_output: String::new(),
            diff_preview: Some("--- a\n+++ b\n-old\n+new1\n+new2".into()),
            locations: vec!["src/ui/mod.rs:48".into()],
            parent_id: None,
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: Some(25),
            expanded: false,
        };
        let touched = extract_from_records(&[&r1, &r2], "");
        assert_eq!(touched.len(), 2);
        assert_eq!((touched[0].path.as_str(), touched[0].action, touched[0].added, touched[0].removed), ("src/acp/client.rs", "Read", 0, 0));
        assert_eq!((touched[1].path.as_str(), touched[1].action, touched[1].added, touched[1].removed), ("src/ui/mod.rs", "Edited", 2, 1));
    }
}
