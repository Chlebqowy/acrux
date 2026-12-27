//! The host side of the Git tab's Issues and Pull requests modes (`forge:*`), for this computer's own
//! Git tabs and for linked phones and computers. It finds out which GitHub or GitLab repository a
//! folder belongs to and runs single API requests through the official `gh` and `glab` CLIs, which
//! hold the sign-in: no token ever passes through here. Without a signed-in CLI, public
//! repositories can still be read. The same as `bridge/forge.mjs` in Naron (`agy-pocket`), whose
//! `tools/protocol-notes.md` describes the messages.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::orbit::remote::files::resolve_dir;

const MAX_ANSWER: u64 = 16 * 1024 * 1024;
const MAX_BLOB: usize = 2 * 1024 * 1024;

#[derive(Default)]
struct Ran {
    ok: bool,
    /// The program isn't installed.
    missing: bool,
    out: Vec<u8>,
    err: String,
}

/// Runs a program (never a shell) and collects its output, also when it fails.
fn run(program: &str, args: &[&str], input: &str, timeout: Duration) -> Ran {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .envs([("GIT_TERMINAL_PROMPT", "0"), ("GH_PROMPT_DISABLED", "1"), ("NO_PROMPT", "1"), ("NO_COLOR", "1"), ("GH_NO_UPDATE_NOTIFIER", "1")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => return Ran { missing: e.kind() == std::io::ErrorKind::NotFound, err: e.to_string(), ..Ran::default() },
    };
    fn collect(pipe: Option<impl std::io::Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut all = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(MAX_ANSWER + 1).read_to_end(&mut all);
            }
            all
        })
    }
    let (out, err) = (collect(child.stdout.take()), collect(child.stderr.take()));
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_owned();
        std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    }
    let deadline = Instant::now() + timeout;
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let out = out.join().unwrap_or_default();
    let err = String::from_utf8_lossy(&err.join().unwrap_or_default()).trim().to_owned();
    Ran { ok: ok && out.len() as u64 <= MAX_ANSWER, missing: false, out, err }
}

fn valid_host(host: &str) -> bool {
    let (name, port) = host.split_once(':').unwrap_or((host, "1"));
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    edge(name.chars().next())
        && edge(name.chars().next_back())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && !port.is_empty()
        && port.chars().all(|c| c.is_ascii_digit())
}

fn valid_slug(slug: &str) -> bool {
    slug.len() < 300
        && slug.contains('/')
        && slug.split('/').all(|part| !matches!(part, "" | "." | "..") && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
}

/// `(host, slug)` of a remote or web address, or of `owner/name` (on `fallback`).
fn parse_repo(text: &str, fallback: &str) -> Option<(String, String)> {
    let text = text.trim();
    let url = text.split_once("://").filter(|(scheme, _)| ["http", "https", "ssh", "git"].iter().any(|s| scheme.eq_ignore_ascii_case(s)));
    let scp = || {
        let (user, rest) = text.split_once('@')?;
        let (host, path) = rest.split_once(':')?;
        (!user.contains(['/', ':']) && !host.contains('/') && !path.starts_with("//")).then_some((host, path))
    };
    let (host, slug) = if let Some((scheme, rest)) = url {
        let (host, slug) = rest.split_once('/')?;
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        // An SSH port isn't the web server's.
        (if scheme.eq_ignore_ascii_case("ssh") { host.split(':').next()? } else { host }, slug)
    } else if let Some(found) = scp() {
        found
    } else {
        let text = text.trim_start_matches('/');
        match text.split_once('/') {
            Some((first, rest)) if first.contains('.') && rest.contains('/') && valid_host(first) => (first, rest),
            _ => (fallback, text),
        }
    };
    // A web address of an issue, a branch… still names its repository.
    let slug = slug.split(['?', '#']).next()?;
    let slug = slug.split("/-/").next()?.trim_matches('/');
    let mut slug = slug.strip_suffix(".git").unwrap_or(slug).to_owned();
    let mut host = host.to_ascii_lowercase();
    // An SSH alias such as github.com-work signs in with another key on the same server.
    if host.strip_prefix("ssh.").unwrap_or(&host).starts_with("github.com") {
        host = "github.com".into();
        slug = slug.split('/').take(2).collect::<Vec<_>>().join("/");
    }
    (valid_host(&host) && valid_slug(&slug)).then_some((host, slug))
}

/// Whether the CLI is installed, and signed in to the server.
fn signed_in(github: bool, host: &str) -> (bool, bool) {
    // `gh auth token` only reads what is stored. The output is dropped.
    let ran = if github {
        run("gh", &["auth", "token", "--hostname", host], "", Duration::from_secs(10))
    } else {
        run("glab", &["auth", "status", "--hostname", host], "", Duration::from_secs(15))
    };
    (!ran.missing, ran.ok)
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let dir = dir.to_string_lossy();
    let ran = run("git", &[&["-C", &*dir], args].concat(), "", Duration::from_secs(60));
    ran.ok.then(|| String::from_utf8_lossy(&ran.out).trim().to_owned())
}

/// `forge:repo`: the checkout and server repository of a folder, or of what the person typed.
fn repo(cwd: &str, typed: &str, workspace: &Path) -> Result<Value, String> {
    let typed = typed.trim();
    let mut dir = resolve_dir(cwd, workspace);
    let mut wanted = None;
    if !typed.is_empty() {
        let as_dir: PathBuf = resolve_dir(typed, &dir);
        let drive = typed.as_bytes().get(1) == Some(&b':') && matches!(typed.as_bytes().get(2), Some(b'/' | b'\\'));
        if typed.starts_with(['~', '/', '.', '\\']) || drive || (!typed.contains("://") && as_dir.join(".git").exists()) {
            if !as_dir.exists() {
                return Err(format!("There is no folder {}", as_dir.display()));
            }
            dir = as_dir;
        } else {
            wanted = Some(typed);
        }
    }
    let mut root = git(&dir, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
    let mut branch = String::new();
    let mut remotes: Vec<(String, (String, String))> = Vec::new();
    if !root.is_empty() {
        let top = Path::new(&root);
        branch = git(top, &["symbolic-ref", "--short", "HEAD"]).unwrap_or_default();
        for name in git(top, &["remote"]).unwrap_or_default().lines().filter(|n| !n.is_empty()) {
            // A path on this computer isn't a server.
            if let Some(url) = git(top, &["remote", "get-url", "--", name]).filter(|u| u.contains(':') && !u.starts_with("file:"))
                && let Some(found) = parse_repo(&url, "github.com")
            {
                remotes.push((name.to_owned(), found));
            }
        }
    }
    let origin = remotes.iter().find(|(name, _)| name == "origin").or(remotes.first()).map(|(_, repo)| repo.clone());
    let found = if let Some(wanted) = wanted {
        let host = origin.as_ref().map_or("github.com", |(host, _)| host);
        let found = parse_repo(wanted, host).ok_or_else(|| format!("“{wanted}” is not a folder, an owner/name or a repository address"))?;
        if !remotes.iter().any(|(_, r)| r.0 == found.0 && r.1.eq_ignore_ascii_case(&found.1)) {
            root.clear();
            branch.clear();
        }
        Some(found)
    } else if root.is_empty() {
        return Err("Not a git repository".into());
    } else {
        origin
    };
    let Some((host, slug)) = found else {
        return Ok(json!({ "root": root, "branch": branch, "host": "", "slug": "", "provider": "github", "remotes": [], "signedIn": false, "cliInstalled": false }));
    };
    let mut github = host.split('.').rev().skip(1).any(|part| part == "github");
    let (mut installed, mut signed) = signed_in(github, &host);
    if !github && !signed && !host.contains("gitlab") {
        // A GitHub Enterprise server can have any name; `gh` knows the ones it is signed in to.
        let (_, gh) = signed_in(true, &host);
        if gh {
            (github, installed, signed) = (true, true, true);
        }
    }
    let own = format!("{host}/{slug}");
    let mut others: Vec<String> = Vec::new();
    for (_, (host, slug)) in remotes {
        let name = format!("{host}/{slug}");
        if name != own && !others.contains(&name) {
            others.push(name);
        }
    }
    Ok(json!({
        "root": root, "branch": branch, "host": host, "slug": slug, "remotes": others,
        "provider": if github { "github" } else { "gitlab" }, "signedIn": signed, "cliInstalled": installed,
    }))
}

/// Only what the two lists, one item with its diff, and posting a review need.
fn allowed(github: bool, method: &str, path: &str) -> bool {
    if path.len() > 4000 || path.contains(|c: char| c.is_whitespace() || matches!(c, '\\' | '\0' | '#')) {
        return false;
    }
    let dots = |part: &str| matches!(part.to_ascii_lowercase().replace("%2e", ".").as_str(), "." | "..");
    let route = path.split('?').next().unwrap_or_default();
    let parts: Vec<&str> = route.split('/').collect();
    if path.split(['/', '?']).any(dots) || parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    let number = |n: &str| n.bytes().all(|b| b.is_ascii_digit());
    match (github, method, parts.as_slice()) {
        (true, "POST", ["repos", _, _, "pulls", n, "reviews"]) => number(n),
        (false, "POST", ["projects", _, "merge_requests", n, "discussions" | "notes"]) => number(n),
        (true, "GET", ["search", "issues"]) => true,
        (true, "GET", ["repos", _, _, "issues" | "pulls", n]) => number(n),
        (true, "GET", ["repos", _, _, "issues" | "pulls", n, "comments" | "reviews" | "files"]) => number(n),
        (true, "GET", ["repos", _, _, "compare", _]) => true,
        (true, "GET", ["repos", _, _, "contents", _, ..]) => true,
        (false, "GET", ["projects", _, "issues" | "merge_requests"]) => true,
        (false, "GET", ["projects", _, "issues" | "merge_requests", n]) => number(n),
        (false, "GET", ["projects", _, "issues" | "merge_requests", n, "notes" | "diffs"]) => number(n),
        (false, "GET", ["projects", _, "repository", "files", _, "raw"]) => true,
        _ => false,
    }
}

fn problem(github: bool, body: &[u8], status: u16, fallback: &str) -> String {
    let (server, cli) = if github { ("GitHub", "gh") } else { ("GitLab", "glab") };
    match status {
        404 => return format!("{server} doesn't have this, or your account can't see it"),
        401 => return format!("{server} refused the sign-in. Run `{cli} auth login` again."),
        _ => {}
    }
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    let text = |v: &Value| v.as_str().map_or_else(|| if v.is_null() { String::new() } else { v.to_string() }, str::to_owned);
    let main = if v["message"].is_null() { text(&v["error"]) } else { text(&v["message"]) };
    let more: Vec<String> = v["errors"].as_array().into_iter().flatten().map(|e| text(if e.is_string() { e } else { &e["message"] })).filter(|e| !e.is_empty()).collect();
    let detail = [main, more.join("; ")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(": ");
    match (detail.is_empty(), fallback.is_empty()) {
        (false, _) => format!("{server}: {detail}"),
        (true, false) => fallback.to_owned(),
        (true, true) => format!("{server} answered with an error ({status})"),
    }
}

/// Reads a public address without an account.
fn anonymous(github: bool, host: &str, path: &str, raw: bool, cli: &str) -> Result<Vec<u8>, String> {
    let base = match (github, host) {
        (false, _) => format!("https://{host}/api/v4"),
        (true, "github.com") => "https://api.github.com".into(),
        (true, _) => format!("https://{host}/api/v3"),
    };
    let accept = if raw && github { "Accept: application/vnd.github.raw+json" } else { "Accept: application/json" };
    let url = format!("{base}/{path}");
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    // `-g`: brackets in the address are its own, not curl's.
    let args = ["-sSLg", "--proto", "=https", "--proto-redir", "=https", "--max-time", "20", "-A", "git-client", "-H", accept, "-w", "\n%{http_code}", "--", &url];
    let mut ran = run(curl, &args, "", Duration::from_secs(25));
    if !ran.ok {
        return Err(if ran.missing { format!("Install `{cli}` and run `{cli} auth login` on the host first") } else { format!("Could not reach {host}") });
    }
    let split = ran.out.iter().rposition(|b| *b == b'\n').unwrap_or(0);
    let status: u16 = std::str::from_utf8(&ran.out[split..]).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    ran.out.truncate(split);
    match status {
        200..=299 => Ok(ran.out),
        403 | 429 => Err(format!("The server limits requests without an account. Run `{cli} auth login`.")),
        _ => Err(problem(github, &ran.out, status, "")),
    }
}

/// `HTTP 404` as the CLIs print it.
fn status_of(err: &str) -> u16 {
    err.split_once("HTTP ").and_then(|(_, rest)| rest.get(..3)?.parse().ok()).unwrap_or(0)
}

/// `forge:call`: one API request.
fn call(msg: &Value) -> Result<Value, String> {
    let github = msg["provider"] != "gitlab";
    let text = |key: &str| msg[key].as_str().unwrap_or_default();
    let (host, path, raw) = (text("host"), text("path"), msg["raw"] == true);
    let method = if text("method").is_empty() { "GET" } else { text("method") };
    if !valid_host(host) || !allowed(github, method, path) {
        return Err("This request is not allowed".into());
    }
    let cli = if github { "gh" } else { "glab" };
    let mut args = vec!["api", "--hostname", host, "--method", method];
    if raw && github {
        args.extend(["--header", "Accept: application/vnd.github.raw+json"]);
    }
    let body = if msg["body"].is_null() { String::new() } else { msg["body"].to_string() };
    if !body.is_empty() {
        args.extend(["--header", "Content-Type: application/json", "--input", "-"]);
    }
    args.push(path);
    let ran = run(cli, &args, &body, Duration::from_secs(30));
    let status = status_of(&ran.err);
    let lower = ran.err.to_ascii_lowercase();
    let signed_out = ran.missing || (!ran.ok && (status == 401 || ["auth login", "not logged", "authentication", "gh_token", "gitlab_token"].iter().any(|s| lower.contains(s))));
    let out = if ran.ok {
        ran.out
    } else if signed_out && method == "GET" {
        anonymous(github, host, path, raw, cli)?
    } else if signed_out {
        return Err(if ran.missing { format!("Install `{cli}` and run `{cli} auth login` on the host first") } else { format!("Run `{cli} auth login` on the host first") });
    } else {
        return Err(problem(github, &ran.out, status, ran.err.lines().next().unwrap_or_default()));
    };
    if raw {
        let text = String::from_utf8(out).ok().filter(|t| t.len() <= MAX_BLOB && !t.contains('\0'));
        return text.map(Value::from).ok_or_else(|| "Binary or oversized file cannot be shown in Diff viewer.".into());
    }
    if out.trim_ascii().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&out).map_err(|_| "The server sent something that is not JSON".into())
}

/// Answers a `forge:repo` or `forge:call` message; may take as long as the server does.
pub fn answer(msg: &Value, workspace: &Path) -> Value {
    let kind = msg["type"].as_str().unwrap_or_default();
    let reply = if kind == "forge:repo" {
        repo(msg["cwd"].as_str().unwrap_or_default(), msg["repo"].as_str().unwrap_or_default(), workspace)
    } else {
        call(msg).map(|data| json!({ "data": data }))
    };
    let mut reply = reply.unwrap_or_else(|error| json!({ "error": error }));
    reply["type"] = json!(kind);
    reply
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repositories_are_found_in_every_kind_of_address() {
        let gh = |slug: &str| Some(("github.com".to_owned(), slug.to_owned()));
        for text in ["o/n", "https://github.com/o/n.git", "git@github.com:o/n.git", "git@github.com-work:o/n", "ssh://git@ssh.github.com:443/o/n", "https://user:x@github.com/o/n/issues/3?a#b", "github.com/o/n"] {
            assert_eq!(parse_repo(text, "github.com"), gh("o/n"), "{text}");
        }
        assert_eq!(parse_repo("https://gitlab.com/g/sub/n/-/issues/3", "github.com"), Some(("gitlab.com".into(), "g/sub/n".into())));
        assert_eq!(parse_repo("g/n", "git.example.org:8443"), Some(("git.example.org:8443".into(), "g/n".into())));
        for text in ["", "name", "o/../n", "o/n x", "--help/x y", "https://-bad/o/n"] {
            assert_eq!(parse_repo(text, "github.com"), None, "{text}");
        }
    }

    #[test]
    fn only_the_requests_of_the_two_modes_are_allowed() {
        for path in ["search/issues?q=repo%3Ao%2Fn", "repos/o/n/issues/1", "repos/o/n/pulls/1/files?per_page=100", "repos/o/n/compare/a...b", "repos/o/n/contents/src/a.rs?ref=x"] {
            assert!(allowed(true, "GET", path), "{path}");
        }
        for path in ["projects/g%2Fn/issues?page=1", "projects/g%2Fn/merge_requests/2/diffs", "projects/g%2Fn/repository/files/a%2Eb/raw?ref=x"] {
            assert!(allowed(false, "GET", path), "{path}");
        }
        assert!(allowed(true, "POST", "repos/o/n/pulls/1/reviews") && allowed(false, "POST", "projects/1/merge_requests/2/notes"));
        for path in ["user", "repos/o/n", "repos/o/n/actions/secrets", "repos/o/n/contents/../../../user", "repos/o/n/contents/%2e%2E/x", "repos/o/n/issues/1x", "repos/o/n/issues/1 --x", "https://evil/repos/o/n/issues/1"] {
            assert!(!allowed(true, "GET", path), "{path}");
        }
        assert!(!allowed(true, "POST", "repos/o/n/issues/1/comments") && !allowed(true, "DELETE", "repos/o/n/issues/1") && !allowed(true, "PUT", "repos/o/n/pulls/1/merge"));
        assert_eq!(call(&json!({ "host": "github.com", "path": "user" })), Err("This request is not allowed".into()));
    }

    #[test]
    fn a_folder_names_its_origin_and_its_other_remotes() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        assert_eq!(answer(&json!({ "type": "forge:repo", "cwd": at }), at)["error"], "Not a git repository");
        for args in [&["init", "-q", "-b", "main"][..], &["remote", "add", "up", "https://git.invalid/a/b.git"], &["remote", "add", "origin", "git@git.invalid:o/n.git"], &["remote", "add", "disk", "/tmp/x/y"]] {
            git(at, args).unwrap();
        }
        let v = answer(&json!({ "type": "forge:repo", "cwd": at }), at);
        assert_eq!((v["slug"].as_str(), v["host"].as_str(), v["branch"].as_str()), (Some("o/n"), Some("git.invalid"), Some("main")));
        assert_eq!(v["remotes"], json!(["git.invalid/a/b"]));
        assert!(!v["root"].as_str().unwrap().is_empty());
        let other = answer(&json!({ "type": "forge:repo", "cwd": at, "repo": "x/y" }), at);
        assert_eq!((other["slug"].as_str(), other["root"].as_str()), (Some("x/y"), Some("")));
        assert!(answer(&json!({ "type": "forge:repo", "cwd": at, "repo": "./nowhere" }), at)["error"].as_str().unwrap().starts_with("There is no folder"));
    }

    #[test]
    fn a_servers_reason_is_shown() {
        assert_eq!(problem(true, br#"{"message":"Validation Failed","errors":[{"message":"line must be part of the diff"}]}"#, 422, ""), "GitHub: Validation Failed: line must be part of the diff");
        assert_eq!((status_of("gh: Not Found (HTTP 404)"), status_of("no")), (404, 0));
    }
}
