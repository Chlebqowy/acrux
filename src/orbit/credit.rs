//! Commit credit for the models Acrux runs that don't sign their own commits: Kimi and the local
//! coder. Each has a GitHub App bot account, and its agent process gets a `commit-msg` hook that
//! adds the bot as co-author.
//!
//! The hook lives only in the process environment (`GIT_CONFIG_*`, Git 2.54+ config hooks), so
//! nothing is written to a repo, its own hooks still run, and older Git ignores it.

use crate::orbit::backend::BackendKind;

/// Bot name, bot user id, and the self-credit lines the bot's trailer replaces.
fn bot(kind: BackendKind) -> Option<(&'static str, u64, &'static str)> {
    match kind {
        BackendKind::Kimi => Some(("acrux-kimi", 368684305, "[Kk]imi|[Mm]oonshot")),
        BackendKind::Local => Some(("acrux-local", 368684397, "[Qq]wen|[Oo]llama|[Ll]ocal")),
        _ => None,
    }
}

/// The bot's `git` identity.
fn identity(name: &str, id: u64) -> String {
    format!("{name}[bot] <{id}+{name}[bot]@users.noreply.github.com>")
}

/// Tells `kind`'s model who it is in Git, so it can make itself a commit's author when asked.
pub fn note(kind: BackendKind) -> Option<String> {
    let (name, id, _) = bot(kind)?;
    Some(format!(
        "Your Git identity is {0}. If asked to be a commit's author, use git commit --author=\"{0}\".",
        identity(name, id)
    ))
}

/// The hook's shell command. A commit the bot authored needs no co-author line. Git appends the message file as its argument.
fn hook(name: &str, id: u64, own: &str) -> String {
    format!(
        "f() {{ [ \"$GIT_AUTHOR_EMAIL\" = '{id}+{name}[bot]@users.noreply.github.com' ] && return 0; \
         sed -i.bak -E '/\\[bot\\]/!{{/^[Cc]o-[Aa]uthored-[Bb]y:.*({own})/d;}}' \"$1\" && rm -f \"$1.bak\" && \
         git interpret-trailers --in-place --if-exists addIfDifferent \
         --trailer 'Co-authored-by: {trailer}' \"$1\"; }}; f",
        trailer = identity(name, id)
    )
}

/// Environment for `kind`'s agent process, after the `count` `GIT_CONFIG_*` entries it inherits.
fn env_after(kind: BackendKind, count: usize) -> Vec<(String, String)> {
    let Some((name, id, own)) = bot(kind) else { return Vec::new() };
    let entries = [("hook.agent-credit.command", hook(name, id, own)), ("hook.agent-credit.event", "commit-msg".to_owned())];
    let mut env = vec![("GIT_CONFIG_COUNT".to_owned(), (count + entries.len()).to_string())];
    for (i, (key, value)) in entries.into_iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{}", count + i), key.to_owned()));
        env.push((format!("GIT_CONFIG_VALUE_{}", count + i), value));
    }
    env
}

/// Environment to add to `kind`'s agent process (empty for agents that sign their own commits).
pub fn env(kind: BackendKind) -> Vec<(String, String)> {
    let count = std::env::var("GIT_CONFIG_COUNT").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    env_after(kind, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn only_kimi_and_local_are_credited() {
        assert!(env_after(BackendKind::Claude, 0).is_empty());
        assert_eq!(env_after(BackendKind::Local, 3)[0].1, "5");
        assert_eq!(env_after(BackendKind::Local, 3)[1].0, "GIT_CONFIG_KEY_3");
    }

    #[test]
    fn a_commit_gets_the_bot_once_in_place_of_self_credit() {
        let dir = std::env::temp_dir().join(format!("acrux-credit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(&dir)
                .envs(env_after(BackendKind::Kimi, 0))
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        // Older Git has no config hooks and ignores ours.
        let version = git(&["--version"]);
        let mut parts = version.trim().trim_start_matches("git version ").split('.').map(|p| p.parse().unwrap_or(0));
        if (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (2, 54) {
            git(&["init", "-q"]);
            git(&["commit", "-q", "--allow-empty", "-m", "Fix it", "-m", "Co-Authored-By: Kimi <noreply@moonshot.cn>"]);
            git(&["commit", "-q", "--amend", "--allow-empty", "--no-edit"]);
            let message = git(&["log", "-1", "--format=%B"]);
            assert_eq!(
                message.trim(),
                "Fix it\n\nCo-authored-by: acrux-kimi[bot] <368684305+acrux-kimi[bot]@users.noreply.github.com>"
            );
            let me = identity("acrux-kimi", 368684305);
            git(&["commit", "-q", "--allow-empty", "--author", &me, "-m", "Mine"]);
            assert_eq!(git(&["log", "-1", "--format=%an <%ae>%n%B"]).trim(), format!("{me}\nMine"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
