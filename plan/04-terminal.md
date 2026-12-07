# 04 Terminal

Read: `src/ui/terminal/{mod,pty,view}.rs`, and `grep -n -i terminal src/ui/commands.rs src/ui/mod.rs`.

1. The app stops responding when a terminal is closed. Start at `impl Drop for LocalPty` (`pty.rs:308`): it
   kills the child and drops the PTY on the UI thread, which may be what blocks on Windows. Not
   confirmed. [codex 01a246f0]
2. "Make the terminal mode cyclable (both with the button and keyboard shortcut), make the options agent tui,
   powershell, git bash, etc., just shell on linux and mac". `Shell` (`pty.rs:14`) has the shells but no agent
   TUI; Orbit's version is `tui:<backend>` in `agy-pocket/android-egui/src/terminal/shell_tabs.rs`. [also agy d18fee3f]
3. Rename the `orbit-edit` command to `acrux-edit` (`terminal/mod.rs:50`, `ui/mod.rs:638` and `1509`) and add
   `meissa-edit`. User: "Remove orbit-edit, acrux-edit is already there", "also add meissa-edit". The code only
   knows `orbit-edit`, so check what `acrux-edit` referred to. [agy d18fee3f, codex 01a24b49]
