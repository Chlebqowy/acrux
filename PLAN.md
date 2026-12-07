Maybe add a manual-centric mode where the app is oriented around actual coding and the agent is secondary
Make the focused line not offset the text more than usual
Save queued messages in the format (both android and pc)
Fix it autosaving stuff to cloud without the save button being used or the save to cloud shortcut in sidebar mode
Make the terminal mode cyclable (both with the button and keyboard shortcut), make the options agent tui, powershell, git bash, etc., just shell on linux and mac
Make the 5h reset the 7d one if 7d is hit
Make sure if no 5h limit is there (for example claude max) it shows that
Local coder needs a lot of fixing: 
Make it so that the app distinguishes between local coder starting and thinking. 
make the local coders actually think about the prompt and how to implement the feature and look at the code whether it's good and fix any flaws instead of just doing it directl
Make the local coder be able to read and write files
Make the local coder see the rest of the conversation
Make the local coder crash less
Order the plans in terms of priority for implementation (order in how hard is it and how much does it matter)

# Recovered from unfinished conversations (2026-12-07)

Each part is ordered by priority (how much it matters against how hard it is). The source is in brackets: tool + start of the session id.

## 1. Code is written but not committed (finish, then commit each one separately)

All of it is mixed together in the working tree on `main`, and the app compiles with it. Don't reset or stash the tree.

- Instant message sending: saving moved to a background `PersistWorker` (`session_journal.rs`, `core.rs`, `engine.rs`, `session_store.rs`). Reported finished, only needs committing. [agy 7f05912e]
- Reopening the app restores the background conversations too, plus the Autoresume option in Settings > General > Startup (`ui/mod.rs`, `prefs.rs`, `general.rs`). [codex 01a24d2f-f5e5]
- Thinking blocks shown between the texts where they happened, not combined when there is text between them, and thought times not added up (`stream.rs`, `state.rs`, `conversation/mod.rs`). [agy 203f21b7]
- agy's live steps checklist in the inspector and chat, also in Meissa (`acp/*`, `inspector/steps.rs`, `stream.rs`). The mobile half isn't started: Orbit can draw steps, but the bridge only sends Claude's `TodoWrite`, not agy's `update_steps`. [agy f1f3c97c]
- Active sessions: the `tok`/`ctx` bar replaced with a fixed-size dot that works the same for every provider (`inspector/sessions.rs`, `session_usage.rs`). [codex 01a24d2e-f843, claude 14aef54a]
- New-tab menu (`+` / Tab mode `N`) and every menu of the `/backend` type, including `/`, should look like the sidebar model selector (`menus/list.rs`, staged). [codex 01a24d1f-3c70, agy c6d26eba]
- Themes: Paper closer to the dotfiles laptop branch, themes that also change shapes and effects, custom font sets (a set, because the app uses several fonts; marked PC only), one more easy way to customise the look, customisable speech bubble (`look.rs`, `font_sets.rs`, `settings/fonts_ui.rs`, `style.rs`, `glass.rs`). [agy 34403210]
- Hosting the full Orbit bridge from Acrux (`src/orbit/remote/`) [agy ae5d2eb3]:
  - `pty.rs` (`/ws/tui`, `cmd:exec`) is connected, but closing a PTY session was hanging when the agent stopped. Fix that first.
  - `auth.rs` and `sync.rs` are written but not connected: `remote.rs` has no `mod` line or handlers for `auth:*`, `cloud:*` and `sync:*`.
  - Not written: `/api/file` downloads, `setup:*`, `claude:rc_*`, `local:status`, `bridge:pairing_info`, `bridge:enable_lan`.
  - `examples/pentest_bridge_target.rs` no longer compiles against the changed `RemoteServer::start` and `RemoteSnapshot`.
- Mobile's thinking pill and tinted box in the chat. The edit is only in `D:\tmp\acrux-verify` (`src/ui/stream.rs`) and has to be combined with the thinking-block change above. It was the next step of the visual consistency pass against mobile; right-click menus and toolbar keys are done. [claude 39ad0e52]

## 2. Asked for, not started or barely started

Small:
- Queued message Edit button: consistent, placed correctly, using an existing UI type. [agy b0d60fa2]
- Hover box shouldn't expand when it doesn't need to. [agy 838860fc]
- `/hex <path>` typed in the composer isn't recognised (`hex_arg` is missing from `has_argument` in `commands.rs`). [claude 14aef54a]
- Rename the terminal's `orbit-edit` command to `acrux-edit` (the code still only knows `orbit-edit`) and add `meissa-edit`. [agy d18fee3f, codex 01a24b49]
- Show the sessions in the sidebar on terminal, editor, files and app tabs as well; clicking one goes to its tab or opens a new one. [agy 9de534dc]
- App tabs: the sidebar should show the same agent that New starts. Open question from the agent: only highlight it in the sidebar, or also show its chat next to the app? [codex 01a24b9e]
- Warn about what a pairing link gives access to, in Acrux and in Orbit. [codex 01a24bdf]
- AI disclaimer on the Acrux and Meissa websites (TODO in `site/index.html`), then deploy both sites. [commit f13ba75, agy 776af6bf]

Medium:
- The app stops responding when a terminal is closed. [codex 01a246f0]
- Restart the app in place, with all tabs kept and nothing paused, and make updates use it. [claude c2c4300d]
- Build size: finish the pruner for old build files (`~/.claude/tools/cargo_prune.py` is written, not set up to run), smaller debug info and release builds, one shared target folder, and the same for Orbit (its debug folder was 46 GB). Also clear out the old worktrees (`acrux-wt-*`, `sol-*`, `.claude/worktrees/*`); three `acrux-wt-*` ones have uncommitted edits that look like older versions of finished features, so compare before deleting. [claude 030a084e]
- Term mode in the editor (Vis / View / Hex / Term). The agent TUI and one mode per shell from the same conversation are the terminal mode line at the top of this file. [agy d18fee3f]
- Limits bar for agy's extra tokens. [codex 01a242a2]
- Sign in to and install the agents inside the app instead of in an external terminal window. [agy 3e8ab213]
- App tab keyboard capture and fullscreen on Linux and macOS (only Windows has them). [codex 01a2487c]

Large:
- Pairing with approval: one-time invitations, a matching code confirmed on both sides, a separate token per device and "Forget phones". A version is on the unmerged branch `origin/phone-link` (2e6fcd4), from before the current TLS and bridge code. Then harden phone-to-phone and phone-to-Termux links, and raise `PEER_COMPAT` in both apps. [codex 01a24bdf, agy 776af6bf]
- Make Meissa connect the same way as Acrux, including pairing with the phone. [claude c5f3ac2e]
- Direct HTTPS APIs (Anthropic, OpenAI, Gemini, custom) like in Orbit. Only the terms dialog has stubs, and `runtime_env.rs` already tells agents that it works. [agy 3e8ab213]
- Warp & Byte, the small web page with its own design (`~/Projects/warp-and-byte`): the design, tokens, component styles and style tile exist, the page doesn't. It has no commits and no GitHub repo yet. [claude 5d743632]

Before 1.0.0:
- Versions 4.0.0 to 4.2.0 were tagged without `-b`, but AGENTS.md says to keep it until 1.0.0 and to fix old tags.
- Publish one last beta that says it is the last one and explains how to switch to 1.0.0, because updaters treat 1.0.0 as older than the betas. [codex 01a23d50; was in an older PLAN.md]
- openSUSE Build Service packages, later. [codex 01a24c8e]

## 3. Gaps found by the two Acrux/Orbit comparisons (nobody asked for these yet, pick what you want) [agy b90af822, agy 776af6bf]

Acrux:
- When connected to a phone or another PC, Acrux only does basic chat and shows placeholder models and modes. Missing: the real models, modes and effort, folder choice, queue editing, limits, and remote files, editor and terminal.
- Config sync doesn't split long Claude rules into files under agy's 24 KB limit, as Orbit does.
- Split tabs: the state code exists, but no command or view uses it.
- The file manager doesn't highlight the file open in the editor.
- Slash commands Orbit has: `/pwd`, `/open <path>`.

Orbit:
- Notifications when a turn finishes or needs approval.
- `/skills` picker, prompt history, resend, `/pause`.
- None effects mode, Paper theme, settings search.
- Agent defaults in settings (model, mode, effort, Ollama address).
- Open a folder from Files in the terminal.
