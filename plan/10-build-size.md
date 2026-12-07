# 10 Build size

No app code needed: `Cargo.toml`, cargo config and `~/.claude/tools/cargo_prune.py`. [claude 030a084e]

5. Old worktrees: `git worktree list`. `acrux-wt-inspector`, `acrux-wt-session-storage` and `acrux-wt-workspace` have
   uncommitted edits that look like older versions of features already on `main`. Compare them, show the user what
   would be lost and ask before deleting. `.local-verify-restore/` in the project is an old build folder.
