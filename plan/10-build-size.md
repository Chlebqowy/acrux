# 10 Build size

No app code needed: `Cargo.toml`, cargo config and `~/.claude/tools/cargo_prune.py`. [claude 030a084e]

1. Finish the pruner for old build files. The script is written and holds cargo's lock files while deleting, but it
   isn't set up to run automatically. Do a `--dry-run` and look at the list before the first real run.
2. Smaller debug info and a smaller release build. Keep `panic = "unwind"`.
3. One shared target folder for the worktrees.
4. The same for Orbit (`agy-pocket/android-egui/target/debug` was 46 GB).
5. Old worktrees: `git worktree list`. `acrux-wt-inspector`, `acrux-wt-session-storage` and `acrux-wt-workspace` have
   uncommitted edits that look like older versions of features already on `main`. Compare them, show the user what
   would be lost and ask before deleting. `.local-verify-restore/` in the project is an old build folder.
