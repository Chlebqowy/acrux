//! GitHub and GitLab in one shape: which request reads or changes what, and how a reply becomes an
//! [`Item`], its comments and files. Nothing here talks to a server: the host (the bridge or
//! Acrux) runs a [`Call`] through the official `gh` / `glab` CLIs (`forge:call`).
//!
//! Kept identical in Naron (`android-egui/src/forge/`) and Acrux (`src/ui/forge/`).

use serde_json::{Value, json};

pub const PAGE: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Provider {
    #[default]
    GitHub,
    GitLab,
}

impl Provider {
    pub fn id(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::GitLab => "gitlab",
        }
    }
    /// The CLI that signs in and sends the requests.
    pub fn cli(self) -> &'static str {
        match self {
            Self::GitHub => "gh",
            Self::GitLab => "glab",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Issue,
    Pull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    Open,
    Closed,
    All,
}

impl Filter {
    pub const ALL: [Self; 3] = [Self::Open, Self::Closed, Self::All];
    pub const LABELS: [&'static str; 3] = ["Open", "Closed", "All"];
    pub fn index(self) -> usize {
        self as usize
    }
}

/// The repository a Git tab shows, as the host resolved it (`forge:repo`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Repo {
    /// The local checkout; empty when the repository is only on the server.
    pub root: String,
    pub provider: Provider,
    pub host: String,
    /// `owner/name`; empty when the folder has no GitHub or GitLab remote.
    pub slug: String,
    /// The other remotes of the checkout, as `host/owner/name`.
    pub remotes: Vec<String>,
    pub signed_in: bool,
    pub cli_installed: bool,
}

impl Repo {
    pub fn from_json(v: &Value) -> Result<Self, String> {
        if let Some(error) = v["error"].as_str().filter(|e| !e.is_empty()) {
            return Err(error.to_owned());
        }
        Ok(Self {
            root: text(&v["root"]),
            provider: if v["provider"] == "gitlab" { Provider::GitLab } else { Provider::GitHub },
            host: text(&v["host"]),
            slug: text(&v["slug"]),
            remotes: v["remotes"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
            signed_in: v["signedIn"].as_bool().unwrap_or(false),
            cli_installed: v["cliInstalled"].as_bool().unwrap_or(false),
        })
    }

    pub fn hosted(&self) -> bool {
        !self.slug.is_empty()
    }

    fn gitlab(&self) -> bool {
        self.provider == Provider::GitLab
    }

    fn base(&self) -> String {
        if self.gitlab() { format!("projects/{}", encode(&self.slug)) } else { format!("repos/{}", self.slug) }
    }

    /// Identifies one issue or request, whatever folder it was opened from.
    pub fn key(&self, kind: Kind, number: u64) -> String {
        format!("{}/{}{}{number}", self.host, self.slug, if kind == Kind::Issue { "#" } else { "!" })
    }

    /// "PR" on GitHub, "MR" on GitLab.
    pub fn pull_short(&self) -> &'static str {
        if self.gitlab() { "MR" } else { "PR" }
    }
    pub fn pull_long(&self) -> &'static str {
        if self.gitlab() { "merge request" } else { "pull request" }
    }

    pub fn call(&self, method: &'static str, path: String, body: Option<Value>) -> Call {
        Call { provider: self.provider, host: self.host.clone(), method, path, body, raw: false }
    }

    fn get(&self, tail: &str) -> Call {
        self.call("GET", format!("{}/{tail}", self.base()), None)
    }

    fn item_path(&self, kind: Kind, number: u64) -> String {
        let section = match (kind, self.gitlab()) {
            (Kind::Issue, _) => "issues",
            (Kind::Pull, true) => "merge_requests",
            (Kind::Pull, false) => "pulls",
        };
        format!("{}/{section}/{number}", self.base())
    }

    /// One page of the list, newest activity first. GitHub's search leaves pull requests out of the
    /// issues by itself (the plain list mixes them) and knows the text search.
    pub fn list(&self, kind: Kind, filter: Filter, search: &str, page: usize) -> Call {
        let search = search.trim();
        if self.gitlab() {
            let section = if kind == Kind::Issue { "issues" } else { "merge_requests" };
            let state = match filter {
                Filter::Open => "&state=opened",
                // Merged requests are a state of their own there: filtered in `parse_list`.
                Filter::Closed if kind == Kind::Issue => "&state=closed",
                _ => "&state=all",
            };
            let search = if search.is_empty() { String::new() } else { format!("&search={}", encode(search)) };
            return self.get(&format!("{section}?scope=all&order_by=updated_at&per_page={PAGE}&page={page}{state}{search}"));
        }
        let mut q = format!("repo:{} is:{}", self.slug, if kind == Kind::Issue { "issue" } else { "pr" });
        match filter {
            Filter::Open => q.push_str(" is:open"),
            Filter::Closed => q.push_str(" is:closed"),
            Filter::All => {}
        }
        if !search.is_empty() {
            q.push(' ');
            q.push_str(search);
        }
        self.call("GET", format!("search/issues?q={}&sort=updated&order=desc&per_page={PAGE}&page={page}", encode(&q)), None)
    }

    pub fn item(&self, kind: Kind, number: u64) -> Call {
        self.call("GET", self.item_path(kind, number), None)
    }

    /// Everything said about an item, as `(what it holds, request)`.
    pub fn talk(&self, kind: Kind, number: u64) -> Vec<Call> {
        let item = self.item_path(kind, number);
        let get = |path: String| self.call("GET", path, None);
        match (self.gitlab(), kind) {
            (true, _) => vec![get(format!("{item}/notes?sort=asc&per_page=100"))],
            (false, Kind::Issue) => vec![get(format!("{item}/comments?per_page=100"))],
            (false, Kind::Pull) => vec![
                get(format!("{}/issues/{number}/comments?per_page=100", self.base())),
                get(format!("{item}/comments?per_page=100")),
                get(format!("{item}/reviews?per_page=100")),
            ],
        }
    }

    pub fn files(&self, number: u64) -> Call {
        let item = self.item_path(Kind::Pull, number);
        self.call("GET", format!("{item}/{}?per_page=100", if self.gitlab() { "diffs" } else { "files" }), None)
    }

    /// Finds the commit a GitHub pull request really starts from (its `base.sha` moves on).
    pub fn merge_base(&self, base: &str, head: &str) -> Call {
        self.get(&format!("compare/{base}...{head}?per_page=1"))
    }

    /// A text file at a commit.
    pub fn blob(&self, path: &str, rev: &str) -> Call {
        let mut call = if self.gitlab() {
            self.get(&format!("repository/files/{}/raw?ref={rev}", encode(path)))
        } else {
            let path: Vec<String> = path.split('/').map(encode).collect();
            self.get(&format!("contents/{}?ref={rev}", path.join("/")))
        };
        call.raw = true;
        call
    }

    /// The requests that post a review: on GitHub one, on GitLab a thread per finding, then the
    /// summary. Findings outside the diff go into the summary.
    pub fn review(&self, item: &Item, files: &[FileDiff], summary: &str, findings: &[&Finding]) -> Vec<Call> {
        let path = self.item_path(Kind::Pull, item.number);
        let (mut inline, mut body) = (Vec::new(), summary.trim().to_owned());
        for f in findings {
            let file = files.iter().find(|file| file.path == f.path);
            let at = file.and_then(|file| Some((file, patch_lines(&file.patch).into_iter().find(|(_, new)| *new == Some(f.line) && f.line > 0)?)));
            match at {
                Some((file, (old, _))) if self.gitlab() => {
                    let mut position = json!({
                        "position_type": "text", "base_sha": item.base_sha, "start_sha": item.start_sha, "head_sha": item.head_sha,
                        "old_path": file.old_path.as_deref().unwrap_or(&file.path), "new_path": file.path, "new_line": f.line,
                    });
                    if let Some(old) = old {
                        position["old_line"] = old.into();
                    }
                    inline.push(json!({ "body": f.markdown("suggestion:-0+0"), "position": position }));
                }
                Some(_) => inline.push(json!({ "path": f.path, "line": f.line, "side": "RIGHT", "body": f.markdown("suggestion") })),
                None => {
                    let place = if f.line > 0 { format!("{}:{}", f.path, f.line) } else { f.path.clone() };
                    body.push_str(&format!("\n\n`{place}` {}", f.markdown("")));
                }
            }
        }
        if !self.gitlab() {
            // GitHub wants a body.
            if body.trim().is_empty() {
                body = "See the comments below.".into();
            }
            return vec![self.call("POST", format!("{path}/reviews"), Some(json!({ "commit_id": item.head_sha, "event": "COMMENT", "body": body.trim(), "comments": inline })))];
        }
        let mut calls: Vec<Call> = inline.into_iter().map(|d| self.call("POST", format!("{path}/discussions"), Some(d))).collect();
        if !body.trim().is_empty() {
            calls.push(self.call("POST", format!("{path}/notes"), Some(json!({ "body": body.trim() }))));
        }
        calls
    }
}

/// One request for the host.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub provider: Provider,
    pub host: String,
    pub method: &'static str,
    pub path: String,
    pub body: Option<Value>,
    /// The reply is a file's text, not JSON.
    pub raw: bool,
}

impl Call {
    pub fn message(&self) -> Value {
        json!({
            "type": "forge:call", "provider": self.provider.id(), "host": self.host,
            "method": self.method, "path": self.path, "body": self.body, "raw": self.raw,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Open,
    Draft,
    Merged,
    Closed,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Draft => "Draft",
            Self::Merged => "Merged",
            Self::Closed => "Closed",
        }
    }
}

/// An issue or a pull / merge request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: State,
    pub author: String,
    pub labels: Vec<String>,
    pub comments: u64,
    pub created: String,
    pub updated: String,
    pub url: String,
    // Pull requests, from the full item only.
    pub head: String,
    pub base: String,
    pub head_sha: String,
    /// The merge base on GitLab; the tip of the base branch on GitHub.
    pub base_sha: String,
    pub start_sha: String,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn user(v: &Value) -> String {
    v["login"].as_str().or_else(|| v["username"].as_str()).unwrap_or("ghost").to_owned()
}

impl Item {
    pub fn parse(v: &Value) -> Option<Self> {
        let either = |a: &str, b: &str| v[a].as_str().or_else(|| v[b].as_str()).unwrap_or_default().to_owned();
        let merged = v["state"] == "merged" || !v["merged_at"].is_null() || !v["pull_request"]["merged_at"].is_null();
        let refs = &v["diff_refs"];
        Some(Self {
            number: v["iid"].as_u64().or_else(|| v["number"].as_u64())?,
            title: text(&v["title"]),
            body: visible(&either("body", "description")),
            state: match v["state"].as_str() {
                _ if merged => State::Merged,
                Some("closed" | "locked") => State::Closed,
                _ if v["draft"] == true => State::Draft,
                _ => State::Open,
            },
            author: user(if v["user"].is_object() { &v["user"] } else { &v["author"] }),
            labels: v["labels"].as_array().into_iter().flatten().filter_map(|l| l.as_str().or_else(|| l["name"].as_str())).map(str::to_owned).collect(),
            comments: v["comments"].as_u64().or_else(|| v["user_notes_count"].as_u64()).unwrap_or(0),
            created: text(&v["created_at"]),
            updated: text(&v["updated_at"]),
            url: either("html_url", "web_url"),
            head: v["head"]["label"].as_str().or_else(|| v["source_branch"].as_str()).unwrap_or_default().to_owned(),
            base: v["base"]["ref"].as_str().or_else(|| v["target_branch"].as_str()).unwrap_or_default().to_owned(),
            head_sha: v["head"]["sha"].as_str().or_else(|| refs["head_sha"].as_str()).or_else(|| v["sha"].as_str()).unwrap_or_default().to_owned(),
            base_sha: v["base"]["sha"].as_str().or_else(|| refs["base_sha"].as_str()).unwrap_or_default().to_owned(),
            start_sha: text(&refs["start_sha"]),
        })
    }

    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open | State::Draft)
    }

    pub fn matches(&self, needle: &str) -> bool {
        let needle = needle.trim().to_lowercase();
        needle.is_empty()
            || self.title.to_lowercase().contains(&needle)
            || self.author.to_lowercase().contains(&needle)
            || self.number.to_string() == needle.trim_start_matches(['#', '!'])
            || self.labels.iter().any(|l| l.to_lowercase().contains(&needle))
    }
}

/// The list reply, and whether the server may have more.
pub fn parse_list(v: &Value, filter: Filter) -> (Vec<Item>, bool) {
    let rows = v["items"].as_array().or_else(|| v.as_array());
    let full = rows.map_or(0, Vec::len) >= PAGE;
    let items = rows.into_iter().flatten().filter_map(Item::parse).filter(|i| filter != Filter::Closed || !i.is_open()).collect();
    (items, full)
}

/// A comment, a review or a remark on a line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Comment {
    pub author: String,
    pub body: String,
    pub created: String,
    /// "approved", "requested changes"…; empty for an ordinary comment.
    pub note: &'static str,
    pub path: String,
    /// In the new version of the file; 0 for the old version or a line that is gone.
    pub line: u64,
}

pub fn parse_comments(v: &Value) -> Vec<Comment> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["system"] != true)
        .filter_map(|c| {
            let position = &c["position"];
            let out = Comment {
                author: user(if c["user"].is_object() { &c["user"] } else { &c["author"] }),
                body: visible(c["body"].as_str().unwrap_or_default()),
                created: c["created_at"].as_str().or_else(|| c["submitted_at"].as_str()).unwrap_or_default().to_owned(),
                note: match c["state"].as_str() {
                    Some("APPROVED") => "approved",
                    Some("CHANGES_REQUESTED") => "requested changes",
                    Some("DISMISSED") => "review dismissed",
                    _ => "",
                },
                path: c["path"].as_str().or_else(|| position["new_path"].as_str()).unwrap_or_default().to_owned(),
                line: c["line"].as_u64().filter(|_| c["side"] != "LEFT").or_else(|| position["new_line"].as_u64()).unwrap_or(0),
            };
            (!out.body.trim().is_empty() || !out.note.is_empty()).then_some(out)
        })
        .collect()
}

/// A changed file of a request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileDiff {
    /// `A`, `M`, `D` or `R`, as in the commit chart.
    pub status: &'static str,
    pub path: String,
    pub old_path: Option<String>,
    pub additions: u64,
    pub deletions: u64,
    /// The unified hunks; empty when the server left them out (binary or very large).
    pub patch: String,
}

pub fn parse_files(v: &Value) -> Vec<FileDiff> {
    let rows = v["files"].as_array().or_else(|| v.as_array());
    rows.into_iter()
        .flatten()
        .filter_map(|f| {
            if let Some(path) = f["filename"].as_str() {
                return Some(FileDiff {
                    status: match f["status"].as_str() {
                        Some("added") => "A",
                        Some("removed") => "D",
                        Some("renamed") => "R",
                        _ => "M",
                    },
                    path: path.to_owned(),
                    old_path: f["previous_filename"].as_str().map(str::to_owned),
                    additions: f["additions"].as_u64().unwrap_or(0),
                    deletions: f["deletions"].as_u64().unwrap_or(0),
                    patch: text(&f["patch"]),
                });
            }
            let path = f["new_path"].as_str()?.to_owned();
            let patch = text(&f["diff"]);
            let lines = patch_lines(&patch);
            Some(FileDiff {
                status: match () {
                    () if f["new_file"] == true => "A",
                    () if f["deleted_file"] == true => "D",
                    () if f["renamed_file"] == true => "R",
                    () => "M",
                },
                old_path: f["old_path"].as_str().filter(|old| *old != path).map(str::to_owned),
                path,
                additions: lines.iter().filter(|(old, _)| old.is_none()).count() as u64,
                deletions: lines.iter().filter(|(_, new)| new.is_none()).count() as u64,
                patch,
            })
        })
        .collect()
}

/// Every line of a unified patch as `(old line, new line)`: both for context, one for a change.
pub fn patch_lines(patch: &str) -> Vec<(Option<u64>, Option<u64>)> {
    let (mut old, mut new, mut inside) = (0, 0, false);
    let mut out = Vec::new();
    for line in patch.lines() {
        if let Some(head) = line.strip_prefix("@@ -") {
            let mut starts = head.split(' ').map(|part| part.trim_start_matches('+').split(',').next().and_then(|n| n.parse::<u64>().ok()));
            (old, new) = (starts.next().flatten().unwrap_or(0), starts.next().flatten().unwrap_or(0));
            inside = true;
            continue;
        }
        if !inside {
            continue;
        }
        match line.as_bytes().first() {
            Some(b'+') => {
                out.push((None, Some(new)));
                new += 1;
            }
            Some(b'-') => {
                out.push((Some(old), None));
                old += 1;
            }
            Some(b'\\') => {}
            _ => {
                out.push((Some(old), Some(new)));
                old += 1;
                new += 1;
            }
        }
    }
    out
}

/// Something the agent found in a review.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Finding {
    pub path: String,
    /// In the new version of the file; 0 for the whole file.
    pub line: u64,
    pub severity: Severity,
    pub title: String,
    pub body: String,
    /// Replaces the line.
    pub suggestion: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Severity {
    High,
    #[default]
    Medium,
    Low,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
        }
    }
}

impl Finding {
    /// As a comment on the server. `fence` names its suggestion block; empty where it can't apply.
    fn markdown(&self, fence: &str) -> String {
        let mut out = format!("**{}** ({} severity)\n\n{}", self.title, self.severity.label().to_lowercase(), self.body);
        if !fence.is_empty() && !self.suggestion.is_empty() {
            let ticks = if self.suggestion.contains("```") { "````" } else { "```" };
            out.push_str(&format!("\n\n{ticks}{fence}\n{}\n{ticks}", self.suggestion.trim_end_matches('\n')));
        }
        out
    }
}

/// Splits a review reply into its text and the findings of its last ```json block. While the block is
/// still being written it is only left out of the text.
pub fn parse_review(reply: &str) -> (String, Option<Vec<Finding>>) {
    let Some(start) = reply.rfind("```json") else { return (reply.trim().to_owned(), None) };
    let before = reply[..start].trim().to_owned();
    let block = &reply[start + 7..];
    // A suggestion may hold a fence of its own inside a JSON string, where it can't start a line.
    let end = block.find("\n```").unwrap_or(block.len());
    let Ok(v) = serde_json::from_str::<Value>(block[..end].trim()) else { return (before, None) };
    let mut findings: Vec<Finding> = v["findings"]
        .as_array()
        .or_else(|| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| {
            Some(Finding {
                path: f["path"].as_str()?.trim_start_matches("./").to_owned(),
                line: f["line"].as_u64().unwrap_or(0),
                severity: match f["severity"].as_str() {
                    Some("high" | "critical") => Severity::High,
                    Some("low" | "nit") => Severity::Low,
                    _ => Severity::Medium,
                },
                title: text(&f["title"]),
                body: text(&f["body"]),
                suggestion: text(&f["suggestion"]),
            })
        })
        .collect();
    findings.sort_by_key(|f| f.severity);
    // What stands before the block may hold notes the agent made while it worked.
    let summary = v["summary"].as_str().map_or(before, |s| s.trim().to_owned());
    (summary, Some(findings))
}

/// Without the HTML comments issue templates leave behind.
fn visible(markdown: &str) -> String {
    let mut rest = markdown;
    let mut out = String::new();
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        rest = rest[start..].find("-->").map_or("", |end| &rest[start + end + 3..]);
    }
    out.push_str(rest);
    out.replace("\r\n", "\n").trim().to_owned()
}

/// `encodeURIComponent`.
pub fn encode(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        out
    })
}

/// "3d" since an ISO 8601 time in UTC.
pub fn ago(iso: &str, now_secs: i64) -> String {
    let part = |range: std::ops::Range<usize>| iso.get(range).and_then(|s| s.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (part(0..4), part(5..7), part(8..10)) else { return String::new() };
    // Days since 1970 (Howard Hinnant's `days_from_civil`).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let at = days * 86_400 + part(11..13).unwrap_or(0) * 3600 + part(14..16).unwrap_or(0) * 60 + part(17..19).unwrap_or(0);
    match (now_secs - at).max(0) {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s if s < 86_400 * 30 => format!("{}d", s / 86_400),
        s if s < 86_400 * 365 => format!("{}mo", s / (86_400 * 30)),
        s => format!("{}y", s / (86_400 * 365)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(provider: Provider) -> Repo {
        Repo { provider, host: "h".into(), slug: "o/n".into(), ..Default::default() }
    }

    #[test]
    fn lists_ask_each_server_in_its_own_way() {
        let gh = repo(Provider::GitHub).list(Kind::Issue, Filter::Open, "a b", 2).path;
        assert!(gh.starts_with("search/issues?q=repo%3Ao%2Fn%20is%3Aissue%20is%3Aopen%20a%20b&"), "{gh}");
        let gl = repo(Provider::GitLab).list(Kind::Pull, Filter::Open, "", 1).path;
        assert!(gl.starts_with("projects/o%2Fn/merge_requests?") && gl.contains("state=opened"), "{gl}");
    }

    #[test]
    fn items_of_both_servers_look_the_same() {
        let gh = Item::parse(&json!({ "number": 3, "title": "t", "state": "closed", "pull_request": { "merged_at": "x" }, "user": { "login": "a" },
            "labels": [{ "name": "bug" }], "body": "<!-- hint -->hi" })).unwrap();
        let gl = Item::parse(&json!({ "id": 99, "iid": 3, "title": "t", "state": "merged", "author": { "username": "a" }, "labels": ["bug"], "description": "hi" })).unwrap();
        assert_eq!(gh, gl);
        assert_eq!(gh.state, State::Merged);
        // A GitLab item that isn't merged has no `merged_at` at all.
        assert_eq!(Item::parse(&json!({ "iid": 1, "state": "opened", "draft": true })).unwrap().state, State::Draft);
    }

    const PATCH: &str = "@@ -1,3 +1,4 @@ fn x\n a\n-b\n+c\n+d\n e\n\\ No newline at end of file";

    #[test]
    fn patch_lines_count_both_sides() {
        assert_eq!(patch_lines(PATCH), [(Some(1), Some(1)), (Some(2), None), (None, Some(2)), (None, Some(3)), (Some(3), Some(4))]);
    }

    fn finding(line: u64) -> Finding {
        Finding { path: "a.rs".into(), line, title: "T".into(), body: "B".into(), suggestion: "x".into(), ..Default::default() }
    }

    #[test]
    fn a_review_comments_on_diff_lines_and_keeps_the_rest_in_its_summary() {
        let files = [FileDiff { path: "a.rs".into(), patch: PATCH.into(), ..Default::default() }];
        let item = Item { number: 7, head_sha: "abc".into(), ..Default::default() };
        let (inside, outside) = (finding(3), finding(90));
        let calls = repo(Provider::GitHub).review(&item, &files, "Sum", &[&inside, &outside]);
        assert_eq!(calls.len(), 1);
        let body = calls[0].body.as_ref().unwrap();
        assert_eq!(body["comments"].as_array().unwrap().len(), 1);
        assert_eq!(body["comments"][0]["line"], 3);
        assert!(body["comments"][0]["body"].as_str().unwrap().contains("```suggestion\nx\n```"));
        assert!(body["body"].as_str().unwrap().contains("a.rs:90"));

        let context = finding(4);
        let calls = repo(Provider::GitLab).review(&item, &files, "Sum", &[&context]);
        assert_eq!(calls.iter().map(|c| c.path.rsplit('/').next().unwrap()).collect::<Vec<_>>(), ["discussions", "notes"]);
        assert_eq!(calls[0].body.as_ref().unwrap()["position"]["old_line"], 3, "GitLab needs both lines for context");
    }

    #[test]
    fn findings_come_from_the_last_json_block() {
        let (text, found) = parse_review("Fine.\n```json\n{\"findings\":[{\"path\":\"./a.rs\",\"line\":2,\"severity\":\"low\",\"title\":\"x\"},{\"path\":\"b\",\"severity\":\"high\"}]}\n```\n");
        assert_eq!(text, "Fine.");
        let found = found.unwrap();
        assert_eq!((found[0].path.as_str(), found[1].path.as_str()), ("b", "a.rs"), "worst first");
        assert_eq!(parse_review("Fine.\n```json\n{\"find"), ("Fine.".into(), None));
        assert_eq!(parse_review("Only text"), ("Only text".into(), None));
    }

    #[test]
    fn times_are_short() {
        // 2024-03-01T00:00:00Z
        let now = 1_709_251_200;
        assert_eq!(ago("2024-02-29T23:59:30Z", now), "now");
        assert_eq!(ago("2024-02-27T00:00:00.000Z", now), "3d");
        assert_eq!(ago("2022-01-01T00:00:00Z", now), "2y");
        assert_eq!(ago("", now), "");
    }
}
