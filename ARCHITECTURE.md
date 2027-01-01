# ARCHITECTURE.md

**Purpose:** Acrux AI (called just "Acrux" inside the app), the desktop home for coding agents (Antigravity, Claude Code, Codex, Kimi, local
LLMs): tabs of agent sessions over an animated sky, plus usage tracking. Looks come from
Orbit's egui app (`naron/android-egui`);
see the rules at the top of `AGENTS.md`.

Built from `~/Projects/egui-template` (eframe/egui 0.37). This is the main guide to the app:
start here and follow its references into the relevant source. `docs/design/framework.md`
holds the underlying framework's mental model, recipes and invariants; read it when changing
the framework itself.

## Build, run, test

```sh
cargo build && cargo test && cargo clippy --all-targets   # must stay clean (no warnings)
cargo run                                                # the app (opens a window)
cargo run -- --config config/example.ron                 # driven by a config file
cargo run -- --dump-config                               # every setting, effective theme included
cargo run --example screenshot -- --out screenshots/main.png [--size 960x640] [--keys "f6 e"]
    [--click "Label"] [--click-at X,Y] [--right-click-at X,Y] [--hover "Label"] [--type "text"] [--scale 1.5]
    [--palette other-theme.toml | --no-palette] [--config file.ron]
    [--frames N --step-dt S]     # stop N frames after the last step (animations mid-way)
cargo run --example icon     # re-render assets/icon/acrux-ai.{png,ico}; commit them
```

The default suite runs the PTY tests in isolated child processes. Install fish and Bash on
desktop Unix. The missing-shell case gets its own empty `PATH`. Bridge tests use TCP when
available. If the OS denies an ephemeral localhost bind, `remote/test_loopback.rs` connects the
same TLS and WebSocket endpoints with in-memory streams in test builds.

The two-turn conversation test uses a local stream-json CLI (`tests/fixtures/claude.rs`).
To exercise a signed-in Claude CLI with the same assertions, run
`ACRUX_LIVE_CLAUDE=1 cargo test --test conversation a_prompt_gets_a_reply_from_claude`.
This consumes account quota. Use `ACRUX_LIVE_USAGE=1 cargo test live_scan_smoke` to scan
the current profile. The default usage test scans an isolated profile without credentials.

Build size: worktrees under `.claude/worktrees/` share `target-wt/` through the untracked
`.claude/worktrees/.cargo/config.toml` (`[build] target-dir = "../../target-wt"`; recreate it if that
folder is wiped). Old build units are deleted daily by the `cargo-prune` scheduled task
(`~/.claude/tools/cargo_prune.py`).

## Meissa (the terminal sibling)

A separate private repo (`Chlebqowy/meissa`, `~/meissa`) that depends on this crate at a pinned
commit: `acrux::orbit` (the engine) plus some of `acrux::ui` (prefs, commands, chat folds) and
`acrux::keymap`. Changes here don't have to keep it compiling. Before a release, move its pin
(`scripts/sync-acrux.sh` there) and adapt its UI.

## Acrux Testing

A separate app that installs next to Acrux (as Naron Testing does next to Naron), for trying changes
before a release: `./install.sh --testing`, `install.ps1 -Testing`. The `testing` cargo feature sets
`TESTING` in `src/lib.rs`, which picks `APP_ID` (`acrux-ai-testing`: config, state and speech
folders, window id, launcher icon), `APP_TITLE`, `BRIDGE_PORT` (8797) and the icon; `src/storage.rs`
keeps its cloud checkouts in `naron-testing` and never touches Acrux's older ones. Name anything new
that is per app after `APP_ID`. The binary is its own target (`src/main_testing.rs`), so building it
leaves `target/*/acrux-ai` alone:
`cargo build --features testing --bin acrux-ai-testing`; also run `cargo test --features testing`
after changing any of this. Shared on purpose: the agent CLIs' own files, and the Linux screen lock
(`remote/desktop_lock.rs`), so only one of the two can share itself at a time. Release packages are
only made of Acrux.

## Desktop releases

A `vX.Y.Z` tag must match the version in `Cargo.toml`.
`.github/workflows/release.yml` builds the app on x86-64 and ARM64, verifies the
packages and publishes a single release with SHA-256 checksums. A manual run on a branch
builds the same artifacts for inspection.

* `packaging/windows/setup.iss` makes a per-user Inno Setup installer with a Start menu shortcut and
  a user PATH entry (its `AppId` ends in `.Meissa` from when it shipped both; keep it, or upgrades
  break). The workflow also uploads the standalone executable.
* `bash packaging/macos/build.sh VERSION target/release dist` creates a `.pkg` that installs the
  app in Applications and provides a symlink in `/usr/local/bin`.
* `bash packaging/linux/build.sh deb|rpm-fedora|rpm-opensuse VERSION target/release dist`
  stages the desktop entries, icons and binaries. GitHub Actions builds and checks the `.deb`
  on Ubuntu, then tests the RPMs in Fedora and openSUSE Tumbleweed containers. Both RPMs use the
  same spec and each distribution resolves the required shared-library providers.
* `bash packaging/linux/appimage.sh VERSION target/release dist` produces one AppImage with pinned versions of appimagetool and the Type 2 runtime.
* `bash packaging/obs/update.sh [OBS_PROJECT] [GIT_REF]` builds a source tarball and vendored
  crate archive (`vendor.tar.zst`) and uploads `packaging/obs/acrux-ai.spec` + `_constraints` to
  openSUSE Build Service (`home:Chlebqowy7/acrux-ai`).

## Android preview (`android/`)

Looks at the UI on a phone: the real app with the `populated` demo tabs (no agents), full screen.
`android/build.sh [--open]` (in Termux; packages at the top of the script) builds two APKs into
`~/storage/downloads`: `acrux-landscape.apk` (wide monitors) and `acrux-portrait.apk` (vertical
ones). The aspect ratio is the phone's own; the short side is 720 pt at start, pinch changes it.
The inspector is hidden below 1100 pt, so portrait shows it only when pinched out that far.

* Its own workspace: `android_main` needs `unsafe` attributes, which the app forbids.
* NativeActivity, so no Java or Gradle (aapt2 + apksigner). No soft keyboard, folder dialog or
  accessibility; settings live in the APK's private files.
* `accesskit` can't be built with NativeActivity: `Cargo.toml` adds it (with `rfd` and winit's
  desktop defaults) only off Android.
* Building the app itself in Termux: `cargo test --features native-activity` (and clippy). The
  screenshot and icon examples are desktop only.

## User storage

Acrux settings use `$XDG_CONFIG_HOME/acrux-ai` on Linux and Termux, and
`%APPDATA%/acrux-ai` on Windows. Session metadata, resume snapshots and crash logs use
`$XDG_STATE_HOME/acrux-ai` or `%LOCALAPPDATA%/acrux-ai`. The Android preview uses private
app files. The Orbit bridge and Acrux share cloud checkouts under `$XDG_DATA_HOME/naron`
or `%LOCALAPPDATA%/naron`. Startup moves legacy files and retains conflicting copies in
`legacy-backup-*` directories. On Linux nothing is moved while an `XDG_*`
folder involved points away from its default, so test and temporary profiles never take real files.

## Directory map

```
site/               Acrux's one-page website (static, opens from file://; published to
                    https://chlebqowy.github.io/acrux/ via `bash site/publish.sh`). Screenshots:
                    `bash site/render-shots.sh [name...]`, shared with the README: the demo
                    of Acrux Testing in a throwaway profile, 4 at a time (chat also becomes
                    `screenshots/release.png`; app captures Firefox in Xvfb), and the background, the real
                    sky dimmed (`examples/site_sky.rs`)
apphost/            `acrux-apphost`: holds other apps' windows (Win32 `SetParent` into a frameless child
                    container, X11/XWayland `ReparentWindow` via x11rb, macOS Accessibility docking over
                    the tab). Its own crate because those calls need `unsafe`, which acrux forbids
src/setup.rs        ★ the app: two layouts of the same parts, AI (sidebar, files, body, inspector) and Manual
                    (files, then tabs over the AI sidebar + body, inspector), the keymap (`ui::commands::bind`) + the menu keys, the sky pass (runs Acrux's frame start)
src/orbit/config_host.rs  Acrux's own config on a Git branch (Settings > General); tokens stripped
src/orbit/          Orbit Deck's engine, copied: agent backends, ACP (Kimi uses `kimi acp`, with
                    its own modes in `modes.rs`: auto/manual/yolo/plan, auto-approving only in auto;
                    `acp/kimi.rs` has its models and thinking levels: new sessions start with K3.2
                    Flash if the account has it, unless Settings name another model;
                    `acp/pool.rs` keeps warm `agy acp --stdio` processes and recycles idle ones
                    across switches/new sessions),
                    bridge, usage, cloud sync; core.rs runs one tab on tokio and publishes AppState snapshots.
                    The tab accepts events only from its current primary worker, including across provider
                    switches and worker restarts. state/events.rs applies worker events.
                    engine/prompts.rs owns queue delivery, engine/host.rs handles hosted commands,
                    and engine/approvals.rs checks the displayed card ID before forwarding the
                    worker's private RPC ID.
src/file_io.rs      bounded editor reads and synchronized sibling-file replacement. Saves compare
                    a content revision before commit. Acrux peers pass revision and expectedRevision
                    on existing file messages. Older clients omit the optional precondition.
                    Settings writes validate existing TOML and use private temporary files.
src/orbit/direct_*.rs     Direct HTTPS APIs (Orbit's `direct_api` / `direct_chat`): wire protocols and
                    SSE (`direct_api`), keys in `direct_api_keys.toml` of the config folder, which no
                    sync reads (`direct_settings`, not in AppConfig), and `AgentClient::Direct`
                    (`direct_chat`). `direct_chat::wants` routes new sessions of an agent whose API
                    is on, and every `direct-*` session, past its CLI; transcripts use the normal
                    session store. UI: Settings > Accounts (`ui/menus/settings/direct_api.rs`),
                    behind the Terms of Service modal. Each answered turn appends its token counts,
                    model, provider, time and project (no key, no text) to `direct-usage.jsonl` in
                    the state folder (mode 0600, `direct_usage`); the Usage tab lists them as the
                    "Direct API" provider (`telemetry/data/direct.rs`). https only, except loopback
src/orbit/credit.rs  Commit credit: Kimi and local coder processes get a `commit-msg` hook through
                    `GIT_CONFIG_*` (Git 2.54+) adding the `acrux-kimi[bot]` / `acrux-local[bot]`
                    GitHub App as co-author. Naron's bridge does the same for Kimi (`kimiEnv`)
src/orbit/local_coder.rs  Local LLM code mode: one `coder agent --json-stream` per message (prompt and
                    history over stdin; `.cmd` arguments can't hold line breaks). Tool events become
                    tool cards with diffs, approvals use the usual card, dropping the run closes stdin
                    and cancels it. Chat mode streams Ollama (`backend/local.rs`). Local history appends
                    the prompt and answer together after a successful turn. The coder always runs its own
                    model, so labels use `AppState::active_model_id`, and it gets no title instruction
                    (it must reply in JSON). Only the last local session or an active
                    local runtime at exit triggers cleanup. The coder stop timeout is three seconds.
src/orbit/remote.rs   LAN sharing uses TLS with the persistent identity in tls.rs.
                    RemoteBins supplies all seven version probe paths. Socket tests use private
                    paths so connecting cannot launch installed agent or editor commands.
                    Pairing links include its fingerprint. Plain HTTP is limited to loopback clients
                    for USB forwarding. Stopping sharing closes active sockets and discards
                    queued commands from that sharing session.
                    Pairing needs approval: a one-time invitation link opens `/pair`, both sides
                    compare a code (`remote/pair.rs`, host and joining side) and the device gets a
                    token of its own (`remote/devices.rs`, hashes only; "Forget phones" revokes them
                    and drops their connections). There is no shared token unless one is given on
                    the command line. The other end is Orbit's `core/orbit-proto/src/pair.rs`.
                    Saved peers, pairing-link parsing (`orbit://` and `naron://`, any case) and the joining request are `remote/peers.rs`, shared with Meissa.
                    A peer tab shows the host's own agents, models, modes, effort and folder (`remote/hello.rs`), plus its limits, versions, queue and tokens per second; what the tab asks of the host (new session, effort, folder, queue edits) is `remote/peer_ops.rs`.
                    Files, shells, remote terminal editors and `/run` on the host go over `remote/link.rs` (`PeerLink`, `AppState::peer_link`): a second pinned `/ws` for `file:*`/`fs:*`/`cmd:exec` and a `/ws/tui` per terminal or remote editor (`cmd=editor&file=...`; a phone may add `shell=bash` when the hello's `shell` names another default shell); `remote/link_demo.rs` answers for the demo.
                    Images (`remote/images.rs`, hello feature `images`): `image:read {path,cwd,mtimeMs}` answers with the bytes, `unchanged` or an `error`, and `image:upload {name,contentBase64}` stores a phone's picture and answers with its path; at most 10 MB each.
                    A peer tab's `/skills` menu and changes card ask the host with `skills:list` (`remote/peer_skills.rs`: loading state, a message when it doesn't answer) instead of scanning this disk; `acp:permission_resolved` removes a card answered elsewhere and `acp:phase` becomes the local status (`AppState::launching`).
                    Session flow (`flow` in the hello's `features`; host `remote/flow.rs` + `engine/flow.rs`, peer `remote/peer_flow.rs`): `flow:pause|unpause|resend|rollover` run the PC's own `/pause`, `/unpause`, `/resend` and `/rollover` on the conversation the server shares (same checks and scope) and answer `flow:result`; a rollover answers when its handoff turn starts and again with `newSessionId` when the fresh conversation exists. `flow:options` never changes the PC user's Autoresume (a UI preference): it is answered with `flow:state` carrying the PC's value, and the hello's `flowAutoresume` reports it. Unread marks are kept for phones in memory (a finished turn or an opened approval sets one; `session:seen` or a prompt clears it; `session:unread`, each session's `unread`), not the tab's own unread dot, and are forgotten on restart. A peer tab on a host with the flow sends these messages for the four commands and follows `flow:state`/`flow:result`; without the feature they keep acting on this computer.
                    The local Files/Editor/Terminal tabs carry an optional link (`*/remote.rs`) and open on the focused tab's computer (`Acrux::place`). Their paths are never touched locally, and those tabs aren't restored.
                    Further hosted messages: `skills_list.rs` (`skills:list`), `tasks_list.rs` (`tasks:list`, feature `tasks`), `speech.rs` (`speech:*`, features `hear` and `speak`: the phone's microphone and loudspeaker, this computer's models), `editor_info.rs` (`editor:config`, `file:baseline`), `config_repo.rs` (`config_host:push|pull`: `naron-settings.json` on a branch of its own, never `main`/`master`; the phone strips its secrets, as for the bridge), `analytics.rs` (`usage:analytics` with `agents`, on `telemetry::data`), `phase.rs` (`acp:phase`) and `unhandled.rs` (`termux:appearance_status` answers `supported:false`, other unsupported messages a `bridge:error` naming the type). The hello advertises `promptQueue` and `multipleShells`; Kimi is hosted like the other agents (`backend=kimi` on `/ws/tui`, `setup:install_kimi`, its version in `bridge:versions`) and an unknown `backend` is refused rather than starting agy. `fs:dirs` carries `lsColors` and per-file `link`/`exec`.
                    `remote/` holds the hosted side of `naron/bridge/server.mjs`, one file per
                    area: files (messages and `GET /api/file`), diagnostics, pty (`/ws/tui` persistent PTYs and `cmd:exec`), auth
                    (`auth:*`, re-exporting `orbit::auth`), sync (`cloud:*`, `sync:*` on `orbit::{cloud,sync}`),
                    setup (`setup:*`, `local:status`, pairing info), rc (`claude:rc_*` on
                    `orbit::claude_rc`; only the device that started a session and this computer see its link).
src/orbit/usage/    per-agent usage & rate-limit fetching ported from Orbit mobile (`bridge/server.mjs`
                    + `android-egui/src/usage.rs`): `agy usage --json` + auto-calibrated transcript
                    fallback, Claude `rate_limit_event` + OAuth `/api/oauth/usage` poll, Codex
                    `~/.codex/sessions` rollout `rate_limits` (lapsed reset -> 0%), Kimi's exact
                    monthly membership quota, persisted state
                    in the Acrux state directory, plus `describe_limits` (Warn / Limit notices)
src/ui/mod.rs       Shell (shared Acrux state), tabs, per-frame bookkeeping, copy-on-select.
                    Agent tab shutdown releases the composer's edit state and actual scroll IDs
                    for conversation, composer and inline steps. Parked sessions retain them.
                    Control transitions use egui's frame cache so obsolete widget IDs expire.
src/ui/tabs/        agent tabs: mod (`TabCmd`, `run`, `parse`: the one way keys, commands and the strip
                    change tabs; the tab data and `new_tab`/`close_tab`/... stay in ui/mod.rs), strip
                    (mobile's `.settings-tab` pills above the body: agent dot that pulses while busy,
                    warns on a permission prompt and rings when unread, close button, "+", drag to
                    reorder, middle click closes, right-click menus, inline rename = `Overlay::Rename`).
                    Tab mode (Ctrl+Space, `tabs/mode.rs`) moves,
                    pins and closes tabs, and `R` renames the focused tab. Pinned tabs sort first
                    (`Acrux::order_pinned`). The picker (`tabs/new_tab.rs`) opens under the Tab mode
                    cursor with `N` or under the `+` button when clicked. It shares the sidebar
                    model selector's rows with `/backend` and `/` and lists each shell. Keys and
                    `/new-tab`, `/close-tab`, `/next-tab`, `/tab <n>`, ... live in ui/commands.rs.
                    No tiling yet (`Acrux::split` is unused by the UI)
src/ui/editor/      native code & hex editor tab (`TabKind::Editor`, `/editor [path]`, F4, `+` menu):
                    ported from Orbit mobile (`naron/android-egui/src/editor.rs`), with local
                    file I/O, `syntect` live syntax highlighting, `fx::selected_line` orbital line
                    aura, `fx::work_surface_fit` custom border routing around the floating mode
                    guide popups, `fx::composer` floating glass bottom status bar, diff gutter, splits
                    (`vsplit`/`hsplit`), multi-cursors, command (`>`) and shell (`$`) bars, and
                    micro `settings.json` + `bindings.json` support (`config.rs`, `highlight.rs`,
                    `view.rs`, `mod.rs`). `commands.rs` is micro's command bar (Tab completes,
                    Up/Down history; micro action names also work; `term [cmd]` opens the shell bar (or runs cmd)).
                    `view/toolbar.rs` collects and applies toolbar actions. Commands and remote completions
                    return typed messages for the info bar. A queued remote save remains pending until acknowledged.
                    Text loads reject lines over 64 KiB before layout, including on restore. The existing
                    read-error guard prevents saves and offers the virtualized Hex editor.
                    Remote `wq` remembers the requesting pane ID and closes it only after the write succeeds
                    with no further edits. `shell.rs` runs local shell commands on worker threads and wakes
                    the UI for completion. Dismissing a result panel leaves the command running.
                    `comments.rs` handles line and paired comment delimiters across cursor lines.
                    `brackets.rs` scans from the last bracket on the active line without collecting every line.
                    `search.rs` shares results across commands, keyboard shortcuts and Find until the text or query changes.
                    `navigation.rs` translates one-based search and goto positions to egui character indices.
                    `splits.rs` propagates edits between views at frame and focus boundaries.
                    `history.rs` shares immutable undo snapshots with a 32 MiB budget and
                    retains at least one undo step. `persistence.rs` preserves line endings
                    and commits Save As destinations after a successful write. Other documents reserve their
                    paths across splits and tabs, including pending writes to the same linked computer.
                    Failed reads clear the previous buffer and undo history before disabling editing.
                    `protection.rs` guards open, reload, pane and tab closure and app exit.
                    Save first or use `> discard` to restore the saved buffer.
                    Messages show in a glass info line above the status bar (cleared by the next key), not as toasts. Hex is its own tab (`EditorState::hex_tab`,
                    `/hex [path]`, Ctrl+Shift+X, saved as kind "hex"; "Hex" in the `Vis | [View |] Diff | Hex | Term` switch
                    opens one), never a mode of a text tab. "Diff" (`EditorMode::Diff`, `diff/`, copied 1:1 from Orbit mobile
                    and adapted from MIT `fastframe-ui-diff` + `similar`) tiles the two sides vertically like mobile (old on top, new on
                    bottom) with synced 2D scrolling, syntax colours, word-level emphasis, hunk stepping and foldable unchanged runs,
                    comparing git `HEAD`, the saved file on disk, or another local/remote file (`Compare…` or `> diff [head|saved|path]`).
                    "Term" runs Settings > Editor's terminal editor inside
                    the pane (`terminal::view::show_window`; keys go to it, quitting it reloads the file):
                    own keys (`hex::HEX_KEYS`) and hex commands (goto/find/insert/fill/delete/truncate).
                    A tab asks the app to open another via `pending_open` / `pending_term` (setup.rs)
src/ui/app_tab/     app tabs (`TabKind::App`, New tab > App (P), `/new-tab app [command]`): another app's
                    window inside the terminal's `.tui-toolbar`/`.tui-window` look (`terminal::view`
                    widgets). Starts on first show; hidden in background tabs (`hide_background`),
                    while an overlay is open and clear of the mode guide; started apps close with the
                    tab, taken-over windows are given back. The picker's app page is `tabs/apps.rs`
                    While the hosted window has the keyboard, `apphost` reserves one chord to
                    release it and refocus Acrux: a low-level hook (Windows, which also confines
                    the pointer), passive key grabs (X11) or an event tap (macOS). Linux adds Shift,
                    since Ctrl+Alt+Fn switches virtual terminals (`apphost::RELEASE_CHORD`).
                    The release hint sits in the toolbar so capture does not resize the host.
                    The toolbar can switch to a temporary one-leaf layout that fills Acrux's
                    client area; `FULLSCREEN_CHORD` toggles it independently of input capture.
                    X11 check: `apphost/examples/x11_keys.rs` under `xvfb-run` (needs xterm, xdotool).
src/ui/snow.rs, src/ui/snow_modal.rs
                    Falling snow overlay (Prefs `snow`, Settings -> Look toggle) and its seasonal
                    popup: offered on first open 1 Dec–6 Jan (`snow_season_offered`), then one offer
                    to turn it off after 6 Jan while enabled (`snow_offseason_offered`).
src/ui/app_icon.rs  Settings -> Look -> App icon: the icon in any agent's colours or flat Nord ones (PNGs from
                    `cargo run --example icon`), set on the window and, on Linux, in hicolor
src/ui/terminal/input.rs  terminal pointer selection, context menu, keyboard events and escape sequences
src/ui/terminal/    native VT100 local terminal tab (`TabKind::Terminal`, `/terminal`, F5, `+` menu):
                    ported from Orbit mobile (`naron/android-egui/src/terminal.rs`) without
                    custom shell rice and with direct desktop keyboard input (no mobile composer),
                    `fx::work_surface_fit` custom border routing around the floating mode guide
                    popups, backed by `portable-pty` + `vt100`; handles `OSC 7777;acrux-edit;<path>` (or `meissa-edit`)
                    (opens files in the visual editor from shell tabs) and `OSC 133` foreground
                    command shimmer (`133;C`..`133;A|D`); shells = `pty::Shell` (Windows: PowerShell,
                    cmd, Git Bash, WSL via the `+` menu or `/terminal cmd|bash|wsl|ps1`; elsewhere
                    `$SHELL` or native Bash via `/terminal bash`). The PTY answers primary device
                    attributes queries during interactive Fish startup; the toolbar's first key and Alt+Shift+J cycle the agent's TUI and the shells,
                    parked sessions keep running; a PTY uses bounded input and output queues and closes off the UI thread (`pty.rs`, `view.rs`, `mod.rs`)
src/ui/file_manager/view/request.rs  resolves keyboard and pointer requests after rendering the directory
src/ui/file_manager/  local file manager tab (`TabKind::Files`, `/files [path]`, Alt+F, `+` menu):
                    ported from Orbit mobile (`naron/android-egui/src/file_manager.rs`), with
                    local directory browsing, filename colours (`src/filename_colors.rs` resolves
                    EZA_COLORS, eza theme and LS_COLORS for Files, editor tabs, attachments and changes.
                    Peers exchange optional `filenameColors` on hello and refresh rules in file listings.
                    `ls_colors.rs` maps styles onto `terminal::view::xterm_256`), inline file/folder creation, `.orbit-trash` move,
                    recent-file pills, link-to-chat, open in Editor/default app/Terminal (toolbar
                    & folder-row buttons + `T`/`Shift+T`/`Alt+T`/`F5`), and full arrow-key
                    navigation (`↑`/`↓`/`←`/`→`/Enter/Bksp/Home/End/PgUp/PgDn + E/O/C/Del/N/R)
                    (`mod.rs`, `view.rs`, `ls_colors.rs`). `view/dock.rs` is the same manager as a sidebar
src/ui/git/         Git commit graph tab (`TabKind::Git`, `/git`, Alt+G, `+` menu -> G) and Git keyboard mode
                    (`Mode::Git`, `Alt+H` or `/git-mode` switches to it, opening or cycling Git tabs like
                    Files/Editor modes; plain keys `Tab`, `↑`/`↓`, `Enter`, `C`, `Y`, `R`): copied 1:1 from
                    Orbit mobile (`naron/android-egui/src/git_chart.rs` + `core/naron-core/src/git_graph.rs`),
                    adapting `lusingander/serie`'s MIT lane-layout engine (`graph.rs`) with vector curve
                    rendering (`paint.rs`), local `src/orbit/git.rs` + `PeerLink` support (and hosted
                    `git:log`/`git:commit_files`/`git:file_diff`/`git:checkout` in `orbit/remote.rs`), a top card listing
                    files changed in the last clicked commit (`Tab` switches selection between the card and graph,
                    `c` checks out, `y` copies hash), and one-click opening in `editor/diff` (`EditorMode::Diff`). A new tab takes the folder
                    worked in before (`Acrux::git_folder`: this tab's, the last tab's that had one, the last workspace);
                    its Folder key or Ctrl+Shift+O gives it another (`GitState::assign`), and `Alt+H` prefers the
                    Git tab on the current folder
src/ui/forge/       the Git tab's Issues and Pull requests modes (`1` `2` `3`, `V`; `/issues [n]`, `/prs [n]`,
                    Alt+Shift+I / U). `api.rs`, `state.rs`, `prompts.rs`, `view.rs`, `detail.rs`, `demo.rs` are
                    **identical in Naron** (`naron/android-egui/src/forge/`): change both. `kit.rs` (look,
                    diff) and `glue.rs` (requests, agents) are Acrux's. `orbit/forge.rs` hosts `forge:repo` and
                    `forge:call` for this computer and linked ones: an allow-list over the `gh`/`glab` CLIs,
                    which hold the sign-in. The PR diff is `editor/diff/embed.rs`. The agent works on an item in
                    a conversation without a tab (`GitForge::agents`) until "Open chat" gives it one, in a mode
                    that asks before changes: `AppState::pinned_mode` (`Cmd::PinMode`), which is never saved. The
                    repository of a folder is `prefs.git_repos`, also for the chart. Demos: `ACRUX_DEMO_TABS=git-pr`
src/ui/manual.rs    AI / Manual mode (`prefs.manual_mode`): which layout, new-tab default, `work_dir`
src/ui/file_sidebar.rs  the docked file manager (component "files"), its drawer and rail; this computer's files only
src/ui/file_drag.rs files dragged from the sidebar or a Files tab: `Drop` is what each landing place does
                    (chat: link or attach, editor/tab strip: open, terminal: quoted path, inspector: pin). Nothing on disk moves
src/voice/          speech on this computer, feature `dictation` (default; off for Windows ARM64): `hear.rs` whisper.cpp
                    sessions with partial results, `mic.rs` the microphone, `speak.rs` Piper on Linux and the system's
                    voice elsewhere, `assets.rs` the models and voices (SHA-256 pinned, fetched at first use into
                    `$XDG_DATA_HOME/acrux-ai/voice`). `.cargo/config.toml` sets `GGML_NATIVE=OFF`: x86-64 needs AVX2 to
                    dictate (`hear::supported`), nothing else does. Tests with real speech are `#[ignore]`d (`ACRUX_TEST_SPEECH`)
src/ui/voice/       Naron's voice panel, wave and sentence reader (`wave.rs`, `speech_text.rs` identical there: change
                    both), `settings.rs` the `/speech` modal, also in Settings > General. `ACRUX_DEMO_VOICE=listening|
                    dictated|speaking|settings` with a demo
src/ui/tasks/       build, run, test, debug, profile: `detect.rs` finds the project above the folder in use and
                    its commands (Cargo, Node, Go, Gradle, .NET, Zig, CMake, Python, just, Make), `mod.rs` runs them in
                    reused terminal tabs, as argument lists without a shell, and keeps the results. A project's own
                    `.agents/tasks.json` (name to one-line shell command, `null` hides one; its agent keeps it, see
                    the runtime note) wins and may add named ones (`Slot::Named`, `/task <name>`). Naron reads the same file
                    In Files mode the guide cards stack in a right-hand column and the whole tab moves
                    aside (`mode::files_area`; below the cards if too narrow) instead of notching its surface.
src/ui/restart.rs   restart in place (`/restart`, `/restart now|cancel`): waits for running turns, approvals and
                    OSC 133 terminal commands; unsaved editor changes and pending file operations always block. `now` continues the cut-off
                    turns (`SavedTab::cut_off`). Agents and PTYs are children of the app, so none outlive it.
                    `src/restart.rs` relaunches after the window closes and holds the `--restart` request
                    file, which install.sh / install.ps1 write after replacing the program
src/windows.rs      ★ several windows: each is a process that holds a numbered slot (OS file lock) in
                    `<state>/windows` (`N.lock`, `N.toml` = its tabs and panels, `N.inbox/` = messages). See "Windows"
src/ui/windows.rs   what the app does with them: titles, `/new-window` (Alt+Shift+W), `/move-to-window` (W in Tab
                    mode, a tab's menu), one conversation in one window, settings another window changed
src/ui/cloud.rs     cloud conversations (mobile's Cloud section): the list, save / sync / init / open as
                    background jobs; one or more private Git repos (`orbit/cloud.rs`, `AppConfig::locations`,
                    folders and JSON schema — including `locationId`, `locationName`, and per-message
                    `toolCalls` for used tools/skills/sub-agents — matching Orbit's bridge 1:1). Drawn by
                    `ui/sidebar/cloud.rs` under the sessions. The checkouts live in
                    `$XDG_DATA_HOME/naron/{cloud,cloud-locations}`, the folders Naron's bridge uses
                    (`storage::cloud_dir`); an old `.../orbit/<name>` or `~/.orbit-cloud*` is moved
                    there once, set aside whole (`legacy-backup-N`) if the target exists, never merged or
                    deleted, left in use if the move fails, and untouched behind a symlink or when
                    `XDG_DATA_HOME` is redirected
src/ui/menus/       floating menus copied from mobile: mod (keys, which is open, placement above
                    the composer), list (slash / model / mode / effort / agent / session menus),
                    skills (`/skills`, Ctrl+Shift+S: inserts a skill's invocation into the draft;
                    found by `orbit/skills.rs`), approval (permission card), question (agent
                    questions in that card: Claude's `AskUserQuestion`, answered with `answers` added
                    to its input, and Antigravity's `ask_question` options; `orbit/question.rs`,
                    also carried over the phone link; Alt+Y sends the picks, Alt+N skips), toast,
                    modal (`ErrorModal`: the app's `ErrorView`, errors as mobile's TOS-style
                    modal; set in `setup::build_with`, framework popup until Acrux is built).
                    Model, mode and effort selections go to the active engine. "Always allow"
                    returns Claude's `permission_suggestions` (`orbit/backend.rs`). Stopping an active
                    Claude turn retires its worker generation and resumes the known session in a new
                    worker. The reader filters identical, identified assistant events until the turn result.
src/ui/stream/file_row.rs  Orbit-style conversation file row. Only the name and path scroll.
                    File lists default to collapsed and open to changed files.
src/ui/chat_subagents.rs  Active, idle and finished cards derived from tool status and approvals.
                    Also splits off background shell commands
                    (`ToolCallRecord::is_background_shell`) into their own fold, chip "Background".
                    Settings > Conversation UI sets the defaults for tools, sub-agents and files.
src/ui/menus/settings/  the Settings window (Ctrl+, / sidebar gear / /settings): mobile's sheet
                    with a scrolling tab strip on compact windows and inline actions when the footer cannot fit,
                    and a tab rail otherwise. mod (sheet, rail, Save/Cancel), kit (mobile's controls),
                    form (the draft of AppConfig + Prefs: agents, budgets, bridges, editor,
                    custom theme colours, sync), one file per tab (general+keys, look,
                    agents+editor, accounts, bridges, sync, about), actions (save, bridge
                    connect, background git sync). accounts installs and signs in inside the app:
                    CLI sign-ins and installers run over pipes (`orbit::auth`, shared with the hosted
                    bridge), events arriving on a broadcast channel; Ollama's installers need
                    answers, so they run in a terminal tab. Demo runs only fake the events. A peer's saved workspace
                    is sent with new-session requests. The sidebar can hide peer addresses, and
                    the QR code uses the same Orbit link as Copy pairing link. General, theme,
                    agent colours, system font and effects apply at once. None uses solid fills
                    and drops decorative rendering. Save writes the
                    draft. Per-agent startup modes override the last-used mode for new sessions
                    and are saved separately from remembered modes. Config sync supports Claude,
                    Gemini and Codex with a selected base branch, with built-in Claude → Gemini
                    rules splitting under 22 KB (`orbit/sync/rules.rs`). Directional operations share
                    the background sync lock and branch conflicts stop the operation. Shown over the usage view
                    too (`menus::show_without_agent`)
src/ui/system.rs    platform helpers for Settings: the install/sign-in command constants and reading
                    the OS UI font
src/ui/commands/actions.rs  multi-step focus, tool, permission and panel commands dispatched by `run`
src/ui/commands.rs  ★ every app command and key in ONE table (`COMMANDS`): the keymap, the `/commands`
                    typed in the composer (`intercept`), the slash menu/sidebar list (`advertise`) and
                    the sidebar's keys pane all read it. `Run` = what it does. Add a row here for any new action
src/ui/sidebar/     left sidebar: mod (keys, actions), top (agent tiles and grouped selectors),
                    pill (mobile's `.meta-pill`), dropdown (model list with custom IDs), lists (sessions | cloud | commands, two drag borders), session_row (mobile's
                    session row with rename + armed delete, and its rename form; F2 / Delete), keylist (the commands
                    pane's other face: the key table; F1, `/keys`, B), foot (footer + folded rail)
src/ui/inspector/    right sidebar = Deck's inspector in mobile's look: mod (component, keys,
                    header, scroll), card (mobile .steps-card shell, meters), steps, sessions,
                    usage (Antigravity, Claude and Codex 5h/7d limits plus Kimi's monthly limit
                    from `orbit::usage`, tooltips,
                    reset countdowns and manual Refresh), remote, document (a pinned Markdown file,
                    `prefs.inspector_doc`), build (`ui::tasks`); hidden under 1100 px
src/ui/usage.rs     Orbit mobile's usage colour ramp and `.usage-notice` banner above the composer
                    (dismissible warnings at >= 90%, persistent limit errors). The banner, Active
                    Sessions and the tab strip share `AppState::usage_view`. Out of usage takes
                    precedence over Working and Unread.
src/orbit/notify.rs  finished turns, approvals and questions (`Watch` diffs a tab's state); each tab's
                    core shows them as desktop notifications (`notify-rust`: Windows toasts,
                    freedesktop/libnotify) while the window isn't focused (the UI sets the flag each frame)
src/ui/notices/     the in-app side of `orbit/notify.rs`: stacked cards in the conversation's bottom-right
                    corner for tabs out of sight (mod: watch, actions; card: drawing from mobile's
                    toast / permission-card surfaces). Cards fade out after `Prefs::notify_timeout_secs`
                    (Settings > General > Notifications; paused while hovered, hidden or unfocused). Only
                    the bottom (newest) card takes the global keys (`Group::Notices`, also in a terminal):
                    Alt+Shift+G open, D dismiss, Y / N allow / deny
src/orbit/session_store.rs  local transcripts and per-session queued prompts in the state directory using Orbit's versioned `sessions.json` envelope (`events: [{ts, update}]`, optional `queued: [text]`). A file lock serializes writers, a synced
                    temporary file replaces the live file, and readers and writers reuse the parsed
                    store by `(mtime, len)`. Legacy title overrides and removals
                    move to `session-meta.json` with a `sessions.metadata-v0.json` backup.
src/orbit/session_journal.rs  batches live transcript updates per tab, persists queued prompts on every queue change (with a `SavedTab.queued` fallback before a real session ID arrives), restores them as queued bubbles on reopen and auto-drains FIFO once the session is ready, and replays stored history
                    through the same app state handlers. Failed batches stay in FIFO order for retry.
                    Session switches wait for confirmed writes. Restore waits for native transcript backfill
                    to finish before live events can append. `acp/transcript.rs` encodes and decodes
                    the Orbit update objects. The shared catalog scans native history and saved
                    rows on launch and once per minute. Every local tab, active or in the background,
                    merges the catalog without dropping rows missing from an individual scan.
                    Tabs and /resume show the selected session first, then rows by update time.
                    Open and New reuse the current chat tab. Displaced work and drafts stay in Active
                    Sessions. The desktop startup snapshot keeps parked conversations and drafts
                    alongside the tab strip. Settings > General > Startup can opt in to continuing
                    interrupted local turns after the matching backend session is ready. Restored
                    turns waiting for input or approval keep their queued messages idle.
                    Phone tabs reconnect using their saved bridge and select their previous
                    conversation through the peer's session list and history messages.
                    Queued edits use runtime IDs in the desktop transcript and on PC links.
                    The engine changes the text in place and publishes the updated queue.
src/orbit/memory.rs Optional external context provider for locally hosted turns, including paired
                    phone prompts. Installing a trusted ~/.local/bin/agent-memory (.exe on Windows)
                    opts in. ACRUX_MEMORY_BIN overrides it with an absolute path, empty disables it.
                    engine/prompts.rs sends JSON {op:"recall", project:cwd, text, local_model} via
                    stdin, expects a JSON string array within 150 ms, and adds up to three notes
                    to the backend request only. title.rs strips that prefix on history import.
                    Backend providers can see and log these notes. core.rs asynchronously sends
                    "learn" with the last delivered user message on successful completion.
                    ACRUX_MEMORY_LOCAL_MODEL=1 requests local extraction. Errors are nonfatal.
                    The provider owns all persistence. No provider or data ships with Acrux.
src/orbit/companion.rs  the /pet companion's comments: the instruction one prompt carries (`offer`/`take`, process-wide)
                    and `CommentFilter`, which takes `<pet-comment>…</pet-comment>` lines out of replies
src/orbit/title.rs  model-generated conversation titles (copied 1:1 from `naron/core/naron-core/src/title.rs`):
                    controlled by Settings > Agents > Conversation titles (`AppConfig::auto_title`, on by default,
                    and customisable `title_prompt`). Prepends a wire-only `[Title]` instruction on the first turn
                    of an unnamed session, strips `<conversation-title>…</conversation-title>` from streamed replies
                    and native JSONL backfills (`history.rs`), and updates the session title without overwriting
                    manual renames; linked phones can pass per-prompt `autoTitle`/`titlePrompt` overrides.
src/orbit/history.rs  backfills older Claude and Codex transcripts from their JSONL files.
                    Antigravity and Local hand their native replay to the same history path.
                    Native session IDs and transcripts still restore the agent's model context.
src/orbit/message_breaks.rs  separates complete Codex CLI messages and Kimi compaction notices
                    before journaling and mirroring. On restore, old Codex replies regain paragraph
                    breaks only if the full turn's assistant text matches a unique turn in the
                    native completed-item log. Repairs affect the decoded copy only.
src/orbit/images.rs  images in the chat, ported from `naron/bridge/images.mjs`. One form everywhere:
                    Markdown `![alt](path)` with a path on the agent's computer, in replies and prompts, so
                    history, the queue and phones need nothing special. Each backend turns a prompt's images
                    into its own input: Claude base64 blocks, Codex `--image=`, ACP image blocks if the agent
                    says it takes them, Ollama `images` for vision models. Direct API chats and the local coder
                    take none (`ModelOption::images`). Pictures Codex generates are only in its own folder, so
                    they are added to the reply when the turn ends. Data without a file (pasted, sent by a
                    phone, from an ACP agent) is kept in `<state>/images/{uploads,generated}` and never
                    deleted, because chats refer to it
src/ui/dotfiles.rs  optional Acrux-only dotfiles folder (`Prefs::dotfiles`) for terminals and editor;
                    program settings use the platform config directory (`config_dir()`)
src/ui/files.rs         tool-call file locations (`path[:line]`) opened in the system's default app (`open`);
                    the inspector's Open button / O. Conversation file menus also use the editor
                    from Settings > Editor, running it as an argument list in a local terminal tab.
src/ui/tool.rs      tool calls as mobile draws them: category/tone/icon, status chips, the
                    stream's tool card (mobile show_tool), diff colouring; shared by stream
                    and inspector
src/ui/typography.rs every text role (face/weight/size/tracking) + `Ink` colour roles; the
                    guide is docs/design/typography.md
src/ui/menus/constellation.rs  Effort map shared by the sidebar and keyboard picker. Mirrors Naron’s composer/constellation.rs. Live Codex levels override model-specific fallbacks in models.rs.
src/ui/models.rs    Android model grouping and effort selection, using the engine's full model IDs
src/ui/menus/workspace.rs  Android's workspace picker layout with the desktop folder browser
src/ui/mode.rs      keyboard modes and a shared guide. General > Keep mode tips visible
                    displays mode-switch shortcuts even in Composer. Guides stay within the body
                    strip (stacking on narrow bodies or portrait) and cap height to keep room
                    for the conversation below when the body is too narrow to wrap beside them
src/ui/fade.rs      colour fade on agent/theme switches (Orbit mobile's ω=12 spring, ~0.58 s)
src/ui/look.rs      visual customisation preferences (`LookPrefs`, `BubblePrefs`) and resolved
                    interface scale (`UiScale`: a whole percent, 70-200 in 5% steps, set by the
                    Settings > Look stepper and multiplied with the window's base zoom in `ui/mod.rs`;
                    older `s90`..`s120` values still load),
                    per-theme shape/effect profiles (`SurfaceStyle`: corner radii, border widths,
                    glass strength, warm Paper offset shadows, speech-bubble shape/style/alignment/colour).
                    Take corner radii from it (`card_radius`, `ctrl_radius`, `row_radius()`,
                    `tile_radius()`, `pill_radius(h)`), never as literals
src/ui/font_sets.rs built-in portable font sets (Orbit, Geometric, Mono, Alpine, System) plus PC-only curated
                    sets (Laptop Iosevka, Editorial, Classic Code) and user custom font sets (`FontMode`,
                    `FontSet`), separate from colour themes, with a pure-Rust OS font scanner (`name` + `OS/2`)
                    and `.ttf`/`.otf` file picker. Besides Body, Headings and Code a set has Extended characters: the
                    face behind all three for characters they lack (bundled default: Noto Sans SC)
src/ui/style.rs     Tokens from the theme and agent (ramps, sky mesh, glass, fills, `SurfaceStyle`), fonts.
                    `style/work.rs` holds Android's editor and terminal palette.
src/ui/paint.rs     gradients (exact multi-stop meshes), gradient text, one-line/path text
src/ui/flags.rs     Twemoji flags and pig (assets/flags, CC BY 4.0) for language choices, cached per size
src/ui/icons.rs     Orbit's SVG icons (assets/icons, resvg, cached per size) + the Acrux mark
src/ui/widgets.rs   painted controls shared by panels: buttons, chips fill, rings, tags
src/ui/fx/          Orbit mobile's effects (`android-egui/src/fx.rs` + selected_line), copied:
                    glass, ribbons, sheen, edges, rings, glows, pulses, presence, easing, plus
                    `notched.rs` (notched work-surface border + per-band clipping around guide cards);
                    `fx::Tokens::resolve` = mobile's per-theme glass, kept in `Tokens::fx`
src/ui/tip.rs       hover messages (`Response::tip`): egui's tooltip logic on mobile's toast surface
                    (`menus::toast::pill`); `clippy.toml` disallows egui's `on_hover_text`
src/ui/menus/context.rs  right-click menus (`context::show`): egui's behaviour, mobile's menu surface and rows
src/ui/tui_key.rs   mobile's toolbar key, shared by the Files, Editor, Terminal and app tabs
src/ui/glass.rs     docked panels' surface: mobile's drawer layers via `ui::fx` (no blobs),
                    mirrored for the right sidebar by flipping the painted shapes
src/ui/fonts.rs     Orbit mobile's fonts (copied): Inter (body, controls), Space Grotesk
                    (headings, section labels), JetBrains Mono (paths, code); `assets/fonts`
                    with their OFL licences. Text kept between frames needs `fonts::generation()` in its
                    key: egui starts a new glyph atlas for new fonts and options, or when it is full
src/ui/stream/tool_groups.rs  shared fold headers, navigation and nested cards for one assistant turn
src/ui/stream/cache.rs  per-turn height, file and tool caches keyed by complete content.
                    Published snapshots share assistant text and log entries. Timer updates reuse
                    the index. Text deltas rebuild the last turn. Commands and structural changes
                    invalidate the index, including edits that preserve text length.
src/ui/stream.rs    the conversation: prompts (mobile's user bubbles) and agent responses (mobile's
                    `chat.rs:message_view` — 28 px glowing circular avatar, Display author name,
                    2 px left accent line, and muted `System` variant for notes-only turns), with
                    thinking (folds), collapsible skills/tools used (`chat_fold::FoldPill` +
                    `ui::tool` cards), replies formatted with `ui::markdown` (syntax highlighting
                    on once streaming finishes), sub-agents, collapsible files modified
                    (`chat_files` + mobile `files_block`/`file_row` with `Changed only` filter and
                    Edit button), streaming typing dots, notes and errors, over the whole section
src/ui/chat_files.rs  1:1 port of Orbit mobile's `orbit-core/src/diff.rs` & `files.rs` (exact Myers
                    diff line counts, Claude/agy/Codex JSON + loose path + file:// link extraction,
                    plus ACP `locations`/`diff_preview` fallbacks)
src/ui/chat_fold.rs   1:1 port of Orbit mobile's `android-egui/src/chat_fold.rs` (`FilesFoldMode`,
                    `FoldPill`, `show_filter_pill`, `show_files_fold_header`, per-section overrides
                    that reset when `Prefs` defaults change in Settings > Look)
src/ui/markdown.rs  markdown and fenced code renderer copied 1:1 from Orbit mobile
                    (`naron/android-egui/src/markdown.rs`): pulldown-cmark + syntect
                    highlighting, quote bars, clickable HTTP(S) links, window-dot code cards
                    with Copy buttons, and images (web ones stay links, so a reply can't leak data by
                    having one fetched)
src/ui/images.rs    the images of the conversation and the Markdown preview (mobile's `images.rs`): each
                    view names its folder and computer with `set_source`; what is on screen is read and
                    decoded on a thread, from this disk or with `image:read`, kept as textures within
                    96 MB, and looked at again when a turn ends. `revision` is part of a turn's height key
src/ui/attachments.rs  images of a tab's draft (mobile's `attachments.rs`): the image button and Alt+P,
                    `/image <path>`, paste and drop. Local files stay where they are; a peer tab uploads
                    them. Saved with the draft as Markdown
src/ui/conversation/ conversation mode: mod (parts, the cursor `Reading`, folding), keys (move,
                    fold, copy, select text in a read-only field), panel (skills used and files
                    changed, per turn / tool call or whole; `/changes`), touched (finds them)
src/orbit/news.rs   what Claude Code and Codex announce, read from their own files (Naron's `bridge/news.mjs`):
                    the team letter and the Codex Recap; agy's TUI NUX cards (`agy_nuxes` / `agy_nux_list`,
                    `nux:<uid>`, replacing the model-list Helium guess once fetched; read-only GET of agy's
                    `/v1internal/cascadeNuxes` with agy's OAuth access token — never refreshed or written — and
                    `direct_api::get_json_with_headers`, skipping agy's `cache/nux_state.json` dismissed UIDs);
                    and a newer Claude Code, Codex or Kimi Code (`update:<agent>:<version>`): fetched from the
                    public npm registry (`direct_api::get_public_json`) at most every six hours;
                    `ACRUX_NO_UPDATE_CHECK=1` turns the update check off
src/ui/news.rs      those as one card on the home screen (`Prefs::dismissed_news`, so each NUX is shown only once
                    even though agy repeats its NUX on every TUI open), `/letter` and `/recap`; an
                    update card opens Settings → Accounts (Update) and stays away until the next version.
                    `news/own.rs`: Acrux's own highlights (`/pet`, speech, tasks) as the same card on any agent's
                    home, after the agent's news; each has the release that stops announcing it (`until`)
src/ui/letter.rs    the drawn, animated letter; identical to Naron's `android-egui/src/letter.rs`
src/orbit/recap.rs  the year's Codex totals for the recap, counted from the Codex sessions with Codex's own
                    rules (Naron's `bridge/recap.mjs`)
src/ui/recap.rs     plays them fullscreen; `recap/ocean.rs` paints Codex's scenes (ported, Apache-2.0) at
                    screen resolution on a worker thread, with fewer pixels when that takes too long.
                    Both identical to Naron's. Screenshots: `ACRUX_DEMO_RECAP=<seconds into the film>`
src/ui/home/        a fresh agent's home screen (mobile `empty_chat`): mod (name, model pill,
                    suggestion pills that send their prompt, "needs setup" card with the install
                    hint and Check again = `Cmd::DetectAgents`), planet (mobile's `planet.rs`;
                    spins only while the window has focus)
src/ui/composer.rs  the composer: mobile's terminal input (frosted composer glass, field
                    surface) with the chat composer's send/queue/stop, growing to 8 lines;
                    frost = `sky::frost`, the sky's soft layers as a texture. Deck's keys (Enter, Shift+Enter,
                    ↑/↓ history, Alt+Enter resend, Esc/Alt+X stop). The slash menu filters the available commands. Never
                    re-request focus on a focused field: egui then lets arrows move focus
src/sky/            the animated background (Acrux's own, no planets; never Orbit's backdrop):
                    WGSL GPU fragment shader (`sky.wgsl`, `gpu.rs`) for the mesh gradient, glows,
                    ribbons, vignette, grain and 96x64 frost texture, with a CPU fallback in `mod.rs`
src/telemetry/      Usage tab (New tab → Usage, U in the picker, `/new-tab usage`, F3 or `/usage`).
                    All routes call `Acrux::open_usage` to open or focus a single tab.
                    Uses telemetry-ui's transcript parsing and aggregation,
                    with Acrux Settings controls and five analysis views. A background scan
                    reads native Claude Code projects, Antigravity brain transcripts, Gemini CLI
                    JSON/JSONL chats, and active/archived Codex rollouts. Codex usage comes from
                    cumulative counter deltas. Refresh rescans local logs. Provider, project,
                    UTC date and chat filters apply across views. Unknown API prices remain
                    unavailable while their tokens still count.
src/components/     Component trait + TextPanel
src/palette.rs      user's chezmoi palette -> egui Visuals + Theme role keys (fallbacks)
src/main.rs         CLI, panic capture, config + palette loading, window
src/crash.rs        every panic -> crash.log in the state directory (mobile's crash.rs; Settings > About)
src/*.rs, layout/, render/, error/   framework (see docs/design/framework.md)
docs/design/        renderers.md (CSS-pseudocode spec of the inspector + tool cards),
                    typography.md (all text: faces, roles, where, colours)
examples/screenshot.rs  headless PNG + .txt report for visual checks (dev-deps only)
examples/profile.rs     headless CPU/wgpu frame & startup profiler (dev-deps only); `--fill` reports overdraw and
                    what keeps frames coming, `--cpu` loops for a sampling profiler
examples/icon.rs    renders the app icon: sky::paint + the Acrux mark, rounded, to assets/icon/; the Nord one from its .svg
assets/icon/        acrux-ai.png (window icon, APP_ICON_PNG) + acrux-ai.ico (.exe, via build.rs);
                    acrux-ai-testing.{png,ico}: Acrux Testing's
build.rs            Windows only: embeds the .ico and "Acrux AI" product name (winresource)
tests/app.rs        headless end-to-end tests (egui::Context::run_ui)
android/            the Android preview app (above)
install.sh, install.ps1, nix/default.nix  user installers for Linux, macOS, Windows and NixOS
config/example.ron  annotated config example
```

Codex Approval only uses app-server v2 in `src/orbit/backend/approval.rs`. Each turn verifies read-only sandbox, untrusted command policy and user review before submitting input. Other modes use exec.
Codex sessions and Settings query the local CLI with `codex debug models`. The picker follows visible catalog entries in CLI order. An unset model delegates selection to Codex.

## Low-end computers

egui redraws the whole window for every frame, so the cost is frames x pixels, not widgets (one
frame's UI code takes 1-2 ms). What keeps it low:

* `ui/pace.rs` finds out what draws the window (`Gpu`: dedicated, integrated, software) and spaces
  the frames of animations. Most animations use `pace::next_frame`. Layout changes, transient cards and
  some effects request a repaint directly. Agent output wakes the window through `pace::news`.
* Without a GPU the effects mode defaults to None (a chosen mode wins) and the text caret
  doesn't blink, so an idle window draws nothing.
* None uses the window's clear colour as its background (`window::clear_to`), not a rectangle.
* `apphost::memory` keeps glibc from holding freed memory in per-thread heaps.

To measure the worst case on any Linux machine, run a release build with `ACRUX_DEMO=streaming`,
`VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json` (software Vulkan) and
`taskset -c 0`, in Xvfb, and watch its CPU time. `harness.render()` times in `profile.rs`
include reading the picture back: don't take them for frame times.

## Data flow

Startup: `setup::config()` or `--config` file → `UserPalette::load_user(<pkg name>)` →
`config.theme = palette.under(config.theme)` → `setup::build(config).with_visuals(palette.visuals())`
→ `App::new` merges the theme over `Theme::default()` → `window::run` → `App::start` →
each frame `App::ui` → `frame_ui` (the first pass installs the visuals and theme mode).
Theme precedence: built-in `Theme::default()` < chezmoi palette < `theme` in the config.

Frame and input flow: see `docs/design/framework.md` ("Mental model").

Acrux: one `ui::Shell` (`Rc<RefCell<Option<Acrux>>>`) is shared by `SkyPass` and every component;
Desktop startup uses `setup::try_build` to prepare the agent runtime before opening a window, so
resource errors reach the process exit code. The shell moves it into Acrux on the first frame
(which needs the egui context). Each frame `SkyPass::before` runs
`Acrux::begin_frame` (time, busy ease, linked-mode hue, `Tokens`) and paints the sky; then the
sidebar reads the focused tab's `AppState` snapshot and turns clicks/keys into `Act`s, applied
after drawing as `orbit::core::Cmd`s to the tab's tokio task (same commands Deck used).
``ACRUX_DEMO=<scenario>` (+ `ACRUX_DEMO_TABS=claude,agy`, `ACRUX_DEMO_ACTIVE=n`) runs canned tabs
with no agents. Demo tabs ignore installed CLI status so screenshots are reproducible. The tests use `setup::build_with(.., Shell::with_demo(..))`.
`ACRUX_THEME=<name>` picks a theme without saving it; `ACRUX_DEMO_LINKED=0` drops the demo's
phone link (normal, unshifted colours).

Stock themes (Deck's + Orbit mobile's): Orbit (dark), Black Hole, Slate, Starlight (light),
Aurora Light and Paper (`Laptop`, warm paper). Custom is no longer a stock theme: Settings →
Look → Your themes → New theme creates a named custom theme, and editing any look option on a
stock theme forks it into a new custom theme (`ui/custom_themes.rs`, stored with stable unique
IDs in `Prefs.custom_themes`, selected by `Prefs.active_custom_theme`). Each custom theme owns
its `LookPrefs`, per-agent colour flag, effects, palette colours and per-agent schemes; custom
themes can be renamed and never overwrite stock themes or each other. `ThemeMode::Custom` remains
only as the palette base of custom themes (seeded from `custom-theme.toml`). Stock themes cycle
through `ThemeMode::ALL`, custom themes through their saved order; Ctrl+T, the sidebar's theme
button and `/theme <name>` (stock id/label or custom theme name) all use Acrux's custom-aware
theme selection. `AppConfig::theme_mode` keeps the base `ThemeMode`.
`orbit::theme::Theme::load(mode)` is loaded once into `Acrux::theme`; each frame
`Tokens::build(&theme, world, hue, sat)` adds the agent (`for_engine` surfaces, the 4-stop ramp,
the sky mesh from `theme_mesh`, nebula strength). `ThemeMode::agent_colors()` is false for
Paper and Custom: they ignore the agent everywhere (tiles too), except that in Custom an agent
with its own scheme (`[agent]` in `custom-theme.toml`) takes those colours, applied in
`Tokens::build_with_look`. The agent-colours switch lives only in Settings > Look. Editor, terminal and files keep the last agent's colours
(`Acrux::last_agent`); their code surface is tinted by it.
Custom theme colour saves validate hex and write the active `CustomTheme` entry in `prefs.toml`
(the legacy `custom-theme.toml` writer remains for non-custom-theme callers). Reloading invalidates
the token cache even for text-only changes. Contrast adjustments
apply to the rendered colours and leave the stored hex values intact. A change of theme or engine (incl. the agent-colours switch) doesn't snap:
`fade::ColorFade` eases the shown `tokens` and the per-agent tile tokens from what is on screen
to the new ones (`Tokens::lerp`; across dark/light the sky's glows and `detail`, and the text
colours, dip to zero at the midpoint where their style swaps, so text never passes grey-on-grey). Text painted in accent/ramp colours goes through `readable` (4.5:1 on every
panel); `ramp_ink` is the ramp for gradient text.

## Windows

A window is a process (`main` calls `windows::claim` before the settings are read; demos, tests and
Meissa claim nothing and behave as if alone). Starting Acrux while it runs opens a fresh window. The first
one to start brings back last time's: those that never closed, and those closed within 10 s of the
last. A window closed while another stays open is gone for good.

* **Settings:** `prefs.toml` is shared. `Prefs::save` writes only what this window changed since it last
  looked (`Prefs::joined`), and `ui::windows::watch` notices other windows' changes to it and
  `config.toml` within half a second. Tabs (`prefs::SESSION`) are only in the window's file; panel
  layout (`prefs::PANELS`) is there too, with the last choice in `prefs.toml` for new windows. A new
  per-window preference belongs in one of those lists.
* **Tabs:** agents and shells are children of their window, so a tab moves as a `SavedTab`: the agent
  exits, then the other window resumes the conversation. Busy tabs, app tabs and tabs on a linked
  computer stay.
* **Conversations:** opening one that another window has open shows it there instead.
* **"New tabs open in: a new window"** (`Prefs::tabs_as_windows`) sends every new-tab command to a new
  window and closes a window with its last tab.

## Colours (chezmoi)

* chezmoi renders `~/.local/share/chezmoi/dot_config/<pkg>/theme.toml.tmpl` to
  `%USERPROFILE%\.config\<pkg>\theme.toml` (`name = "#hex"` lines, `role.<role> = "<name>"`
  overrides). `new-gui` creates and applies it; `chezmoi apply ~/.config/<pkg>` regenerates it.
* `palette::DEFAULT_ROLES` maps roles to palette names; `palette::FALLBACK` (current "blue"
  theme) covers a missing file or name. Problems become one warning popup, never a crash.
* Two outputs: `visuals()` recolours egui itself (panels, popups, buttons, text fields,
  selection), so plain egui widgets and `Palette::*` theme references match; `styles()` fills
  the role keys `keys::ACCENT`, `ACCENT_STRONG`, `PRIMARY`, `SELECTION`, `INFO`, `SUCCESS`,
  `WARNING`, `DANGER` (fg = text, bg = tint, border) plus focus/popup keys.
* Derived colours: surfaces step from `bg` towards `text`; text colours are pushed to 4.5:1
  contrast; text on the accent picks whichever of `text`/near-black reads better.
* Components use `cx.style(keys::…)`; never hard-code `Color32` in components. The one
  primary button: `ui.add(cx.style(keys::PRIMARY).button("Start", ui.style()))`.
* A dark `bg` makes the theme mode Dark (light → Light) unless the config sets a mode.

## Key decisions

* `Config::default().theme` is empty (overrides only), and a file's `theme.styles` defaults
  to empty. A full theme there would hide the palette; `--dump-config` fills it for display.
* Screenshots use `egui_kittest`'s eframe harness with wgpu offscreen rendering: the same
  `App::start`/`App::ui` path and renderer as the window, but no window opens (safe under
  GlazeWM). Missing glyphs render as boxes like in the real app, so look for them.
* Report findings: `outside:` (cut off by the window), `overflow:` (widget sticks out of its
  layout box; expected in scrolling panels, which are marked), `id-clash:`. Widgets on other
  egui layers (popups, tooltips) are not checked against layout boxes.
* `panic = "unwind"` must stay (panics in components become error popups).

* Sidebar, file sidebar and inspector widths come from `Component::measure` (300 pt by default, 52 pt for the sidebar rail). Dragging the inner edge or pressing Shift+- / Shift+= in the corresponding mode saves each width in `prefs.toml`. When the sidebar would fall below 220 pt it becomes a rail with a temporary drawer. Short docks scroll vertically. Layout caps the displayed widths to leave room for the conversation, so Ctrl+Shift+B needs no
  layout edits. `panel_width::Room` gives hidden panels no width (the AI sidebar away from agent tabs in Manual mode). Its lists open as an `egui::Area` under the chip; keyboard and mouse share rows.
* Filled controls use `Tokens::fill`: ramp stops scaled down (not blended to grey) until
  `on_fill` text reads at 4.5:1 after the linked hue shift; a test checks every world and hue.

## Modes

`ui::mode::Mode` says where the keyboard is (composer, conversation, tabs, sidebar, file sidebar, inspector,
files, terminal, editor, settings, usage). It is derived every pass from the overlay, egui's and
the app's focus and the tab kind (`mode::update`, called from the keymap filter), never set by
hand. A command key works only in its section's modes (`commands::key_active`): globals
everywhere, agent commands in composer/conversation/sidebar. A terminal gives up only the mode
switches; the editor's and file manager's own keys still come first. Agent tabs default to
Composer. Conversation mode requires a keyboard shortcut. The tab strip hosts the shared
mode guide using the command table. Pending approvals and questions take priority over the guide.
In short panes the plan and usage banner scroll with chat and a pending card can temporarily
occupy the body, preserving the draft and stop shortcuts.

Mode switching: Ctrl+Shift+Space composer (also Ctrl+L), Ctrl+Shift+M conversation, Ctrl+Space
tabs, Ctrl+B sidebar, Alt+Shift+F file sidebar, Ctrl+I inspector, Ctrl+Shift+F files, Ctrl+` terminal,
Ctrl+Shift+E editor, Alt+H git, Ctrl+, settings; each also a `/<name>-mode` command (`/settings`).

Ctrl+. (`/fold`, every mode but a terminal) expands or collapses what is current: the
inspector's selected tool or its cards, the sidebar's list, the conversation's part.

**AI and Manual mode** (Alt+M, `/layout ai|manual`, Settings > General) are not `Mode`s but what the
window is built around. AI: the AI sidebar, with the file sidebar an extra that starts hidden.
Manual: the file sidebar on the left, agents as one kind of tab, and the AI sidebar only beside an
agent tab; the inspector leads with Document and Build and its AI cards start folded. Each mode
remembers whether the file sidebar shows. Alt+Shift+C / R / T build, run and test;
`/task profile|debug` the rest, and `/task <name>` any other the project lists.

Ctrl+Shift+B, Alt+Shift+B and Ctrl+Shift+I toggle the sidebar, file sidebar and inspector. In Sidebar mode N starts a
session, S syncs the cloud and C saves to it. Tab and Shift+Tab traverse parts, Ctrl+arrows /
Ctrl+HJKL follow positions, and arrows or HJKL move within the workspace/model/mode/effort block.
On a local session row, Ctrl+Enter or right-clicking and choosing Open in new tab opens and
focuses its tab. Ctrl+Shift+Enter or Shift+right-click keeps the current tab focused.

`mode::vim_keys` turns H J K L into arrow events before anything reads them (not in the composer,
terminal, editor or a text field; Ctrl+H J K L also become Ctrl+arrows in Sidebar and Inspector
modes), so components only handle arrows.

## Commands and keys

The sidebar's keys pane (F1) and Settings > Keys show the table's sections in order: mode switching,
globals, then one per mode (`commands::Group`). Keep the table in that order (a test checks).
Settings > Keys saves overrides in Acrux preferences. `ui::shortcuts` checks them against the
configured keymap, then setup applies them on the next frames while keeping each command's mode.

Every action the mouse can do has a `/command` and a key, listed in `ui::commands::COMMANDS`
(F1 or `/keys` shows them in the sidebar's lower pane; Settings > Keys too). A key press becomes `Action::custom(RUN)` with
the command line; `commands::hook` runs it (it can move the app's focus). Composer lines the app
owns are taken in `setup.rs` before they reach the engine; the rest go to the agent.

* Keys avoid text editing: Ctrl+A/C/V/X/Z/Y/H/K/U/W, the Ctrl+arrows (egui's TextEdit), and
  Ctrl+Alt (AltGr on Windows/Polish layouts). Deck's Ctrl+Y (phone) is Ctrl+Shift+L here. A
  test checks the table. Alt shortcuts also drop the text event that follows them (`keymap.rs`).
* Not in the table: keys the composer and menus read themselves (listed as `Info` rows), and the
  menus' own bindings (`Run::Menu`, bound in `setup::keymap`).

## Gotchas

* Never call a `Context` method inside `ctx.data_mut(|d| ..)` or `ctx.input(|i| ..)`: egui's lock isn't
  reentrant, and the window freezes. Read it into a variable first.
* An `egui::Area`'s first pass only measures and paints nothing, so caches of shapes must skip it (`glass.rs`).
* Every demo with content has a phone linked, so its colours are hue-shifted (+36°); add
  `ACRUX_DEMO_LINKED=0` to see a theme's normal colours.

* A newly shown editor/terminal/files tab takes app focus (`setup::Body`), or arrows go to the
  sidebar. Editor highlighting is cached (`highlight.rs`): the line aura repaints every frame.
* egui 0.37: `Rect` has no `Default`; vsync is `wgpu_options.surface.present_mode`; an
  unhandled `TexturesDelta` debug-asserts when dropped (tests clear it).
* Text helpers take a `FontId` (`paint::galley/one_line/path_tail`): pick the face like mobile
  does (`fonts::sans/display/mono`), never `FontId::monospace` for UI text. Glyphs the bundled
  faces lack fall back to Noto Emoji, then Windows' Segoe UI Symbol.
* `TextPanel::wrap(false)` lets long lines run out of the box; add `.truncate(true)` for "…".
* App tabs: the hosted window is native, so it is drawn over everything egui paints. Anything
  floating over the body must either be an `Overlay` (the app steps aside) or stay clear of it
  (the mode guide is cut out). Toasts and notice cards still go under it. The window handle
  comes from `eframe::Frame` each frame (`window::remember_parent`); headless runs get
  `Parent::Unknown` and never embed. On Linux the X11 pref (`Prefs::run_on_x11` ->
  `WindowConfig::x11`) is read only at startup.
* Errors are also printed to stderr (`AppSettings::log_errors`); the screenshot run shows them.
* Desktop Diagnostics opens `~/.config/acrux-ai/events.log`. Acrux appends reported errors,
  raw agent traffic and connection failures there before the per-tab preview buffer trims entries.

## Prompt overlay

Settings → Agents stores runtime_note (default on) and custom_instructions (default empty).
engine/prompts.rs adds trimmed instructions after the optional title request on the first
turn, after recording the original message. Linked prompts carry optional runtimeNote and
customInstructions. Claude's system note follows the host configuration at process launch.

## Linux X11 screen control

The desktop entry point embeds src/screen.py and replaces itself with isolated
/usr/bin/python3 (3.10+) for an explicit --screen invocation. Shell agents learn
the syntax from src/orbit/runtime_env.rs. Requires /usr/bin/zenity, /usr/bin/import
(ImageMagick), /usr/bin/xdotool and libX11. No daemon or remote protocol changes.
Run python3 -B tests/screen.py for validation and refusal tests.

Each invocation holds an abstract socket lock and requests one local decision
through Zenity, even in auto mode. Esc can cancel during the second after approval.
A shot prints original dimensions and a private temporary JPEG path. The caller
must delete it. No continuous capture. X11 focus and geometry checks reduce
accidents but cannot prevent races, synthetic approval or independent shell access.

Screen access requires logind to confirm a local active unlocked X11 session on the
target display before prompting and again before execution. Linux sharing and screen
control bind the same per-user abstract socket in the desktop network namespace.
Failure to acquire it blocks startup. This only coordinates cooperating processes.

## Linux phone hosting

On Linux, RemoteServer::start launches src/orbit/remote/sandbox instead of
sharing the desktop tab. The desktop holds the screen interlock. The launcher
needs /usr/bin/bwrap, /usr/bin/pasta, unprivileged user namespaces and /dev/net/tun.
An outer PID namespace owns the network helper and inner worker, including PTYs.
Only the bridge TCP port is forwarded. The worker has outbound network access,
a new tab using the chosen backend, its own login state, private /tmp, /run and
/proc, and no desktop sockets. Startup failure leaves sharing off.

The separate writable home and pairing store live in isolated/{home,pairing}
under the Acrux state directory. Pair devices again for this host. Install CLI
tools and sign in inside the isolated terminal. Its PATH includes ~/.local/bin.
The starting directory is /home/remote/workspace. Treat these files as untrusted
on the desktop. Compromise can still affect isolated credentials, files, network
services and machine resources. The worker is not a VM.

The phone protocol is unchanged. The desktop receives only validated bounded
pairing status and a connection count, and sends decisions and revocations.
Run cargo build --locked then cargo test --locked --lib isolated_pairing -- --ignored
for a loopback-only test with disposable storage.

Claude Remote Control launched from Linux Settings runs in the same isolated
home with no forwarded ports, holding the same interlock. A Claude session
requested inside a phone host already runs inside that sandbox. The isolation
applies to hosts started by Acrux, not independent processes on the computer.
The global /pet command opens ui/pet.rs. Prefs stores one randomly rolled star spirit across tabs. Species biases new rolls toward curiosity and optimism for star spirits. Existing scores are retained.
The profile and chat share the vector renderer in src/ui/pet/paint.rs. It uses the effects clock for idle motion and holds a still pose in Fast mode, where moods still change its expression. Light themes get a bright body with an outline, since their accent and text are dark.
src/ui/pet/live.rs decides its mood once per frame from every agent tab (working, waiting for an answer, finished, failed), typing, petting and input silence. This is local and session-only. Turns the user stopped are neutral. Its two motion clocks are integrated so that mood changes don't make it jump.
src/ui/pet/chat.rs places it in the conversation. It can be dragged; `Pet::place` keeps the spot as a fraction of the free area. It moves to the corner when transcript text, controls or guide cards reach its spot, and hides when the corner is taken too, or while menus or approvals are open. A click opens the profile, which has the Pet button.
Comments are off until the user ticks "Comment on my work" (`Pet::comments`), because they use the agent's allowance. `Live::ask` offers an instruction every 4 to 14 minutes (by chattiness); the next prompt written on this computer carries it, except commands, the local coder and rollovers. There are no separate requests. `Pet::language` is free text with quick picks; blank follows the conversation. `Core` filters every reply before it is saved, mirrored or shown and puts the comment in `AppState::companion_comment`; `history.rs`, `direct_chat.rs` and `message_breaks.rs` apply the same filter to stored replies. The instruction starts with `[Acrux runtime]`, so whatever strips runtime notes strips it too. The speech bubble's time starts when there is room to show it. "Show in conversations" (`Pet::hidden`) removes the star from the chat and stops the requests. `ACRUX_LIVE_COMPANION=claude|agy cargo test --test companion_live -- --nocapture` checks a signed-in agent and uses a little quota.

### Session visibility
The workspace crate `acrux-core` owns per-provider session rules. Its desktop adapter
`acrux-backend-desktop` sets up Claude and Codex commands and indexes native sessions during discovery, and the remote
adapter filters phone lists separately. Each UTF-8 provider:id key is hex encoded
under ~/.acrux/chats (override ACRUX_CHAT_DIR). @origin records set creation defaults.
This filters listings only. It does not secure transcripts or stop running sessions.
Run cargo test -p acrux-core. Keep the Naron Termux JSON reader compatible.

Local model `zimage` runs `zimg gen` on the PC with a single text prompt. The first JSON image path becomes a Markdown image in chat history and uses the existing linked image reader. The model accepts no image inputs.

### Continue with another agent

The sidebar session context menu opens the agent submenu in `ui/menus/context.rs`. It reuses the sidebar icons and colours. The desktop command `/continue codex` takes the same path. `ui/continuation.rs` reads visible user and assistant text from the source tab or saved session, takes up to 16 recent messages (4,000 characters each, 12,000 total), and opens a fresh tab in the same workspace. Local tabs drain the startup queue when ready. Linked tabs wait for the matching session creation reply and agent before sending. The original conversation stays available.
