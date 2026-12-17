#![allow(dead_code)]
use crate::orbit::cloud;
use crate::orbit::config::AppConfig;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

mod rules;
mod setup;
pub use rules::{GEMINI_RULE_FILE_LIMIT, mirror_claude_to_gemini, read_gemini_rules, split_rules_by_section, write_gemini_rules};
pub use setup::{BranchDirection, SetupAgent, SetupJob, config_sync};

#[derive(Debug, Clone)]
pub struct SyncReport {
    pub ok: bool,
    pub summary: String,
    pub details: String,
}

const GEMINI_ALLOWLIST_GITIGNORE: &str = "\
# Allow-list for Gemini / Antigravity setup branch (forked from Claude main).
# Never tracked: antigravity-cli/brain transcripts, installation_id, logs, sandbox, handoffs, caches.
/*
!/.gitignore
!/GEMINI.md
!/sync-from-claude.ps1
!/installed-tools.md
!/projects-index.md
!/guides/
!/config/
/config/*
!/config/plugins/
/config/plugins/*
!/config/plugins/claude-setup/
";

fn sync_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn host_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "pc".to_string())
}

fn run_git(dir: &Path, args: &[&str]) -> (bool, String) {
    let mut cmd = Command::new("git");
    cmd.args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.output() {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).to_string();
            let err = String::from_utf8_lossy(&out.stderr);
            if !err.trim().is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&err);
            }
            (out.status.success(), text.trim().to_string())
        }
        Err(e) => (false, format!("git error: {e}")),
    }
}

fn run_gemini_transform_script(home: &Path, gemini_dir: &Path) {
    rules::run_gemini_transform(home, gemini_dir);
}

/// Sync all configured repos in order (Cloud conversations -> Claude main -> Gemini forked branch).
/// Safe to call from any background blocking thread; serialized via an internal mutex.
pub fn sync_all(cfg: &AppConfig) -> SyncReport {
    let _guard = match sync_lock().try_lock() {
        Ok(g) => g,
        Err(_) => {
            return SyncReport {
                ok: true,
                summary: "Sync already in progress".to_string(),
                details: String::new(),
            };
        }
    };

    let mut all_ok = true;
    let mut parts = Vec::new();
    let mut details = Vec::new();

    // 1. Orbit Cloud conversations
    for location in cfg.locations().iter().filter(|l| l.auto(cfg.auto_sync_cloud)) {
        let (ok, log) = cloud::sync_location(location);
        parts.push(format!("cloud({}) {}", location.name, if ok { "✓" } else { "×" }));
        all_ok &= ok;
        details.push(format!("[cloud:{}] {}", location.name, first_line(&log)));
    }

    // 2. Claude (~/.claude on main) + Gemini (~/.gemini on gemini branch forked from main)
    if cfg.auto_sync_agent_setup && setup::uses_legacy_targets(cfg) {
        let (c_ok, c_msg, detected_remote) = sync_claude_setup(cfg);
        if let Some(msg) = c_msg {
            if c_ok {
                parts.push("claude ✓".to_string());
            } else {
                all_ok = false;
                parts.push("claude ×".to_string());
            }
            details.push(format!("[claude] {msg}"));
        }

        let remote_url = if !cfg.setup_repo_url.trim().is_empty() {
            Some(cfg.setup_repo_url.trim().to_string())
        } else {
            detected_remote
        };

        let (g_ok, g_msg) = if c_ok { sync_gemini_setup(cfg, remote_url.as_deref()) } else { (false, None) };
        if let Some(msg) = g_msg {
            if g_ok {
                parts.push("gemini ✓".to_string());
            } else {
                all_ok = false;
                parts.push("gemini ×".to_string());
            }
            details.push(format!("[gemini] {msg}"));
        }

        // 3. Live-updated stripped portable branches for Laptop & Phone:
        //    - Laptop (no local GPU AIs, keeps music/LMMS & desktop-app): `main-laptop`, `gemini-laptop`
        //    - Phone (no local GPU AIs, no music/LMMS/desktop-app): `main-phone`, `gemini-phone`
        if c_ok && g_ok && cfg.auto_publish_lite_branches
            && !is_derived_branch(&cfg.claude_branch)
            && !is_derived_branch(&cfg.gemini_branch)
            && let Some(url) = remote_url.as_deref()
        {
            let (l_ok, l_msg) = sync_portable_branches(cfg, url);
            if l_ok {
                parts.push("laptop+phone ✓".to_string());
            } else {
                all_ok = false;
                parts.push("laptop+phone ×".to_string());
            }
            details.push(format!("[portable] {l_msg}"));
        }
    } else if cfg.auto_sync_agent_setup {
        let report = setup::run(cfg, SetupJob::Both);
        all_ok &= report.ok;
        parts.push(format!("agent config {}", if report.ok { "✓" } else { "×" }));
        details.push(report.details);
    }

    if parts.is_empty() {
        return SyncReport {
            ok: true,
            summary: "Nothing configured to sync".to_string(),
            details: "Configure `/cloud repo <git-url>` or initialize `~/.claude`.".to_string(),
        };
    }

    SyncReport {
        ok: all_ok,
        summary: format!("Synced: {}", parts.join(" · ")),
        details: details.join("\n"),
    }
}

fn sync_claude_setup(cfg: &AppConfig) -> (bool, Option<String>, Option<String>) {
    let Some(home) = crate::storage::home() else {
        return (true, None, None);
    };
    let claude_dir = home.join(".claude");
    if !claude_dir.join(".git").exists() {
        return (true, None, None);
    }

    let branch = if cfg.claude_branch.trim().is_empty() {
        "main"
    } else {
        cfg.claude_branch.trim()
    };

    let (has_remote, remote_url) = run_git(&claude_dir, &["remote", "get-url", "origin"]);
    let detected = if has_remote && !remote_url.is_empty() {
        Some(remote_url)
    } else {
        None
    };

    // Pull latest remote changes onto main first (rebase + autostash)
    let _ = run_git(
        &claude_dir,
        &["pull", "--rebase", "--autostash", "origin", branch],
    );

    if let Err(error) = setup::assert_checkout(&claude_dir, branch)
        .and_then(|()| setup::stage_setup(&claude_dir, SetupAgent::Claude))
    {
        return (false, Some(error), detected);
    }
    let (clean, _) = run_git(&claude_dir, &["diff", "--cached", "--quiet"]);
    let mut committed = false;
    if !clean {
        let msg = format!("Auto-sync Claude setup ({})", host_name());
        let (c_ok, c_out) = run_git(&claude_dir, &["commit", "-m", &msg]);
        if !c_ok {
            return (false, Some(format!("commit failed: {}", first_line(&c_out))), detected);
        }
        committed = true;
    }

    let (push_ok, push_out) = run_git(&claude_dir, &["push", "origin", branch]);
    if !push_ok {
        return (false, Some(format!("push failed: {}", first_line(&push_out))), detected);
    }

    let note = if committed {
        format!("pushed new changes to origin/{branch}")
    } else {
        format!("up to date with origin/{branch}")
    };
    (true, Some(note), detected)
}

fn sync_gemini_setup(cfg: &AppConfig, remote_url: Option<&str>) -> (bool, Option<String>) {
    let Some(home) = crate::storage::home() else {
        return (true, None);
    };
    let gemini_dir = home.join(".gemini");
    if !gemini_dir.is_dir() {
        return (true, None);
    }

    let claude_branch = if cfg.claude_branch.trim().is_empty() {
        "main"
    } else {
        cfg.claude_branch.trim()
    };
    let gemini_branch = if cfg.gemini_branch.trim().is_empty() {
        "gemini"
    } else {
        cfg.gemini_branch.trim()
    };

    // Self-bootstrap ~/.gemini git repo on the forked `gemini` branch if missing
    if !gemini_dir.join(".git").exists() {
        let Some(url) = remote_url else {
            return (true, None);
        };
        let _ = run_git(&gemini_dir, &["init", "-b", gemini_branch]);
        let _ = run_git(&gemini_dir, &["remote", "add", "origin", url]);
        let _ = run_git(&gemini_dir, &["fetch", "origin"]);
        let origin_gemini = format!("origin/{gemini_branch}");
        let origin_claude = format!("origin/{claude_branch}");
        let (has_gem, _) = run_git(&gemini_dir, &["rev-parse", "--verify", &origin_gemini]);
        if has_gem {
            let _ = run_git(&gemini_dir, &["reset", "--soft", &origin_gemini]);
            let _ = run_git(&gemini_dir, &["reset"]);
        } else {
            let (has_cl, _) = run_git(&gemini_dir, &["rev-parse", "--verify", &origin_claude]);
            if has_cl {
                let _ = run_git(&gemini_dir, &["reset", "--soft", &origin_claude]);
                let _ = run_git(&gemini_dir, &["reset"]);
            }
        }
        let gi = gemini_dir.join(".gitignore");
        if !gi.exists() {
            let _ = fs::write(&gi, GEMINI_ALLOWLIST_GITIGNORE);
        }
    } else if let Some(url) = remote_url {
        let (has_origin, cur) = run_git(&gemini_dir, &["remote", "get-url", "origin"]);
        if !has_origin {
            let _ = run_git(&gemini_dir, &["remote", "add", "origin", url]);
        } else if cur != url {
            let _ = run_git(&gemini_dir, &["remote", "set-url", "origin", url]);
        }
    }

    // 1. Run Claude -> Gemini transform (script or built-in split-rules mirror) so ~/.gemini stays in sync with ~/.claude
    run_gemini_transform_script(&home, &gemini_dir);

    // 2. Fetch both origin/main (Claude) and origin/gemini
    let _ = run_git(&gemini_dir, &["fetch", "origin"]);

    // 3. Pull any Gemini-branch edits from other machines
    let _ = run_git(
        &gemini_dir,
        &["pull", "--rebase", "--autostash", "origin", gemini_branch],
    );

    // 4. Auto-update this forked `gemini` branch from Claude's `main` branch while keeping
    //    Gemini's own modifications and `.gitignore` (`-X ours`).
    let origin_claude = format!("origin/{claude_branch}");
    let behind_spec = format!("HEAD..{origin_claude}");
    let (rev_ok, behind_out) = run_git(&gemini_dir, &["rev-list", "--count", &behind_spec]);
    let mut merged_claude = false;
    if rev_ok && behind_out.trim().parse::<u64>().unwrap_or(0) > 0 {
        let (m_ok, _) = run_git(
            &gemini_dir,
            &[
                "merge",
                "--no-edit",
                "-X",
                "ours",
                "-m",
                &format!("Auto-update {gemini_branch} from Claude {claude_branch}"),
                &origin_claude,
            ],
        );
        if m_ok {
            merged_claude = true;
            // Re-run transform after pulling new Claude commits so plugin files match
            run_gemini_transform_script(&home, &gemini_dir);
        } else {
            let _ = run_git(&gemini_dir, &["merge", "--abort"]);
        }
    }

    // 5. Commit & push only the files allowed by the same checks as manual config sync.
    if let Err(error) = setup::assert_checkout(&gemini_dir, gemini_branch)
        .and_then(|()| setup::stage_setup(&gemini_dir, SetupAgent::Gemini))
    {
        return (false, Some(error));
    }
    let (clean, _) = run_git(&gemini_dir, &["diff", "--cached", "--quiet"]);
    let mut committed = false;
    if !clean {
        let msg = format!("Auto-sync Gemini setup ({})", host_name());
        let (c_ok, c_out) = run_git(&gemini_dir, &["commit", "-m", &msg]);
        if !c_ok {
            return (false, Some(format!("commit failed: {}", first_line(&c_out))));
        }
        committed = true;
    }

    let refspec = format!("HEAD:{gemini_branch}");
    let (push_ok, push_out) = run_git(&gemini_dir, &["push", "-u", "origin", &refspec]);
    if !push_ok {
        return (false, Some(format!("push failed: {}", first_line(&push_out))));
    }

    let note = match (merged_claude, committed) {
        (true, true) => format!("merged {claude_branch} + pushed to origin/{gemini_branch}"),
        (true, false) => format!("merged {claude_branch} into origin/{gemini_branch}"),
        (false, true) => format!("pushed new changes to origin/{gemini_branch}"),
        (false, false) => format!("up to date with origin/{gemini_branch}"),
    };
    (true, Some(note))
}

fn first_line(s: &str) -> String {
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("ok")
        .to_string()
}

pub fn gemini_setup_dir() -> Option<PathBuf> {
    crate::storage::home().map(|h| h.join(".gemini"))
}

fn is_derived_branch(branch: &str) -> bool {
    let b = branch.trim().to_ascii_lowercase();
    b.ends_with("-laptop") || b.ends_with("-phone") || b.ends_with("-lite")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PortableProfile {
    /// Separate laptop: no local GPU AIs (zimage/localcoder/aichat/render3d), keeps music/LMMS & desktop-app.
    Laptop,
    /// Android / Termux phone: no local GPU AIs, no music/LMMS, no desktop GUI/Roblox tools.
    Phone,
}

impl PortableProfile {
    fn suffix(self) -> &'static str {
        match self {
            Self::Laptop => "laptop",
            Self::Phone => "phone",
        }
    }

    fn note_banner(self) -> &'static str {
        match self {
            Self::Laptop => {
                "<!-- Auto-synced Laptop branch: local GPU AI tools are stripped; music/LMMS and desktop tools remain available. -->"
            }
            Self::Phone => {
                "<!-- Auto-synced Phone/Termux branch: local GPU AI tools, music, and desktop-only tools are stripped for lightweight mobile use. -->"
            }
        }
    }
}

/// Maintain laptop and phone branches for enabled agents in an isolated work clone.
fn sync_portable_branches(cfg: &AppConfig, repo_url: &str) -> (bool, String) {
    let Some(cloud_root) = cloud::cloud_root() else {
        return (false, "Could not locate home directory".to_string());
    };
    let work_dir = cloud_root.join(".setup-portable-work");
    let _ = fs::create_dir_all(&cloud_root);

    if !work_dir.join(".git").exists() {
        let _ = fs::remove_dir_all(&work_dir);
        let (ok, out) = run_git(
            &cloud_root,
            &["clone", "--", repo_url, &work_dir.to_string_lossy()],
        );
        if !ok {
            return (false, format!("clone failed: {}", first_line(&out)));
        }
    } else {
        let _ = run_git(&work_dir, &["remote", "set-url", "origin", repo_url]);
        let (ok, out) = run_git(&work_dir, &["fetch", "origin", "--prune"]);
        if !ok {
            return (false, format!("fetch failed: {}", first_line(&out)));
        }
    }

    let mut ok_all = true;
    let mut updated = Vec::new();
    for agent in SetupAgent::ALL.into_iter().filter(|agent| agent.enabled(cfg)) {
        let src_branch = agent.branch(cfg);
        if is_derived_branch(src_branch) {
            continue;
        }
        for profile in [PortableProfile::Laptop, PortableProfile::Phone] {
            let dst_branch = format!("{src_branch}-{}", profile.suffix());
            match update_one_portable_branch(&work_dir, src_branch, &dst_branch, agent == SetupAgent::Gemini, profile) {
                Ok(true) => updated.push(dst_branch),
                Ok(false) => {}
                Err(e) => {
                    ok_all = false;
                    updated.push(format!("{dst_branch}(err: {e})"));
                }
            }
        }
    }

    if updated.is_empty() {
        (ok_all, "Portable branches up to date".to_string())
    } else {
        (ok_all, updated.join(", "))
    }
}

fn update_one_portable_branch(
    work_dir: &Path,
    src_branch: &str,
    dst_branch: &str,
    is_gemini: bool,
    profile: PortableProfile,
) -> Result<bool, String> {
    let origin_src = format!("origin/{src_branch}");
    let origin_dst = format!("origin/{dst_branch}");

    // Ensure clean working tree before switching
    let _ = run_git(work_dir, &["reset", "--hard"]);
    let _ = run_git(work_dir, &["clean", "-fd"]);

    let (has_remote_dst, _) = run_git(work_dir, &["rev-parse", "--verify", &origin_dst]);
    if has_remote_dst {
        let (ok, out) = run_git(work_dir, &["checkout", "-B", dst_branch, &origin_dst]);
        if !ok {
            return Err(first_line(&out));
        }
        // Merge latest upstream changes from `origin/main` or `origin/gemini`
        let behind_spec = format!("HEAD..{origin_src}");
        let (rev_ok, cnt) = run_git(work_dir, &["rev-list", "--count", &behind_spec]);
        if rev_ok && cnt.trim().parse::<u64>().unwrap_or(0) > 0 {
            let (m_ok, m_out) = run_git(
                work_dir,
                &[
                    "merge",
                    "--no-edit",
                    "-X",
                    "theirs",
                    "-m",
                    &format!("Auto-update {dst_branch} from {src_branch}"),
                    &origin_src,
                ],
            );
            if !m_ok {
                let _ = run_git(work_dir, &["merge", "--abort"]);
                return Err(format!("merge failed: {}", first_line(&m_out)));
            }
        }
    } else {
        // First time creating this branch: fork directly from `origin/{src_branch}`
        let (ok, out) = run_git(work_dir, &["checkout", "-B", dst_branch, &origin_src]);
        if !ok {
            return Err(first_line(&out));
        }
    }

    // Apply deterministic profile stripping
    apply_portable_strip(work_dir, is_gemini, profile);

    let _ = run_git(work_dir, &["add", "-A"]);
    let (clean, _) = run_git(work_dir, &["diff", "--cached", "--quiet"]);
    let mut changed = !has_remote_dst;
    if !clean {
        let msg = format!(
            "Auto-sync {dst_branch} ({} profile from {src_branch})",
            profile.suffix()
        );
        let (c_ok, c_out) = run_git(work_dir, &["commit", "-m", &msg]);
        if !c_ok {
            return Err(first_line(&c_out));
        }
        changed = true;
    }

    // Push if we created/committed or if local is ahead of remote
    let ahead_spec = format!("{origin_dst}..HEAD");
    let (a_ok, a_cnt) = run_git(work_dir, &["rev-list", "--count", &ahead_spec]);
    let ahead = !has_remote_dst || (a_ok && a_cnt.trim().parse::<u64>().unwrap_or(0) > 0);
    if ahead {
        let refspec = format!("HEAD:{dst_branch}");
        let (p_ok, p_out) = run_git(work_dir, &["push", "-u", "origin", &refspec]);
        if !p_ok {
            return Err(first_line(&p_out));
        }
        changed = true;
    }

    Ok(changed)
}

fn remove_rel_path(root: &Path, rel: &str) {
    let p = root.join(rel);
    if p.is_dir() {
        let _ = fs::remove_dir_all(&p);
    } else if p.is_file() {
        let _ = fs::remove_file(&p);
    }
}

fn apply_portable_strip(root: &Path, is_gemini: bool, profile: PortableProfile) {
    let skill_prefix = if is_gemini {
        "config/plugins/claude-setup/skills"
    } else {
        "skills"
    };
    let agent_prefix = if is_gemini {
        "config/plugins/claude-setup/agents"
    } else {
        "agents"
    };

    // Local GPU AI skills: stripped on BOTH laptop and phone
    for s in ["localcoder", "zimage"] {
        remove_rel_path(root, &format!("{skill_prefix}/{s}"));
    }

    // Local GPU / Windows-only PC bin wrappers: stripped on both laptop & phone
    for b in [
        "bin/zimg",
        "bin/zimg.cmd",
        "bin/coder",
        "bin/coder.cmd",
        "bin/aichat",
        "bin/aichat.cmd",
        "bin/render3d",
        "bin/render3d.cmd",
        "bin/claude-restart",
        "bin/claude-restart.cmd",
        "bin/claude-restart.ps1",
        "bin/setup-starship.ps1",
        "bin/music.cmd",
        "bin/new-tui.cmd",
    ] {
        remove_rel_path(root, b);
    }

    // Phone-only additional stripping (no LMMS/music, no desktop GUI/Roblox, no Windows PS1)
    if profile == PortableProfile::Phone {
        remove_rel_path(root, &format!("{skill_prefix}/music"));
        remove_rel_path(root, &format!("{agent_prefix}/music.md"));
        remove_rel_path(root, &format!("{agent_prefix}/desktop-app.md"));
        remove_rel_path(root, &format!("{agent_prefix}/roblox.md"));
        remove_rel_path(root, "bin/music");
        remove_rel_path(root, "bin/new-tui");
        remove_rel_path(root, "sync-from-claude.ps1");
    }

    // Strip the `# Local AI tools` section from CLAUDE.md or split Gemini plugin rules.
    if is_gemini {
        let content = rules::read_gemini_rules(root);
        if !content.is_empty() {
            let stripped = strip_local_ai_section(&content, profile);
            let plugin_dir = root.join("config/plugins/claude-setup");
            if stripped != content || plugin_dir.join("rules/AGENTS.md").is_file() {
                let _ = rules::write_gemini_rules(&stripped, root, &plugin_dir);
            }
        }
    } else {
        let doc_path = root.join("CLAUDE.md");
        if let Ok(content) = fs::read_to_string(&doc_path) {
            let stripped = strip_local_ai_section(&content, profile);
            if stripped != content {
                let _ = fs::write(&doc_path, stripped);
            }
        }
    }
}

/// Remove the `# Local AI tools ...` markdown section from CLAUDE.md / AGENTS.md,
/// preserving `music` note on Laptop while removing all local GPU AI entries.
fn strip_local_ai_section(md: &str, profile: PortableProfile) -> String {
    let mut out = String::with_capacity(md.len());
    let mut skipping = false;
    let mut replaced_once = false;

    for line in md.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("# Local AI tools") {
            skipping = true;
            if !replaced_once {
                out.push_str(profile.note_banner());
                out.push('\n');
                if profile == PortableProfile::Laptop {
                    out.push_str(
                        "# Local music tools\n- **music** skill / `music` command: headless music with Surge XT, TDR Nova, drumsynth and LMMS.\n\n",
                    );
                } else {
                    out.push('\n');
                }
                replaced_once = true;
            }
            continue;
        }
        if skipping && trimmed.starts_with("# ") {
            skipping = false;
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_local_ai_section_for_laptop_and_phone() {
        let sample = "# Local AI tools (available in every Claude instance)\n- **zimage**: GPU\n- **localcoder**: GPU\n- **music**: LMMS\n\n# Installing tools\nUse winget.\n";
        let laptop = strip_local_ai_section(sample, PortableProfile::Laptop);
        assert!(!laptop.contains("zimage"));
        assert!(!laptop.contains("localcoder"));
        assert!(laptop.contains("LMMS"));
        assert!(laptop.contains("# Installing tools"));

        let phone = strip_local_ai_section(sample, PortableProfile::Phone);
        assert!(!phone.contains("zimage"));
        assert!(!phone.contains("LMMS"));
        assert!(phone.contains("# Installing tools"));
    }

    #[test]
    fn portable_strip_updates_split_gemini_rules_below_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let plugin = root.join("config/plugins/claude-setup");
        let sample = "# Local AI tools\n- **zimage**: GPU\n- **music**: LMMS\n\n# Core rules\nKeep it tidy.\n";
        rules::write_gemini_rules(sample, root, &plugin).unwrap();

        apply_portable_strip(root, true, PortableProfile::Phone);
        let reassembled = rules::read_gemini_rules(root);
        assert!(!reassembled.contains("zimage"));
        assert!(!reassembled.contains("LMMS"));
        assert!(reassembled.contains("# Core rules"));
        assert!(plugin.join("rules/claude-01.md").is_file());
    }
}
