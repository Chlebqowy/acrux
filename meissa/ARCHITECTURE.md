# Meissa — Architecture

**Purpose:** Meissa (λ Orionis: smaller and dimmer than Acrux) is Acrux's terminal sibling: a
lighter ratatui TUI for coding agents (Antigravity, Claude Code, Codex, Kimi, local LLMs). It started
as a copy of Orbit Deck (`~/Projects/agytui`) and runs Acrux's engine (`acrux::orbit`). One agent
session, no tabs; every Deck navigation (sidebar, inspector, palette, pickers, settings, keys
sheet, agent setup) is kept. The only animation is the composer hairline breathing while the
agent works.

## Build, run, test

```sh
cargo run -p meissa                       # from the acrux repo root
cargo run -p meissa -- --backend claude --cwd <dir> [-c | -r <id>] [--theme slate]
cargo build -p meissa && target/debug/meissa --demo populated --screenshot meissa/screenshots/x.png --size 140x44
    [--palette | --picker model | --settings [--settings-tab agents] | --keys | --setup | --focus sidebar]
    [--links share|pair|peers|join|rc]     # the Links sheet, with demo peers
    [--markdown meissa/assets/sample.md]   # append a reply (markdown checks)
cargo test -p meissa                      # deliberately tiny (one frame, one size)
cargo run --example icon -- --meissa      # (Acrux crate) re-render assets/meissa.png and meissa-<engine>.png
```

`MEISSA_IMAGES=sixel|kitty|iterm2|halfblocks` overrides the image protocol detection.
Desktop packages are built with Acrux's tagged release workflow. The Windows shortcut and
the Linux desktop entry start Meissa in a console, and the macOS app opens it in Terminal.

## Directory map

```
src/main.rs        CLI, terminal setup, the event loop (keys, mouse, engine wake-ups, 100 ms tick)
src/app.rs         ★ App: the engine tab handle + Meissa's UI fields; refresh() / commit()
src/keys.rs        Deck's key handlers on the merged view; engine work becomes `Cmd`s (Effect)
src/mode.rs        Acrux's mode system (Composer, Conversation, Sidebar, Inspector, Settings),
                   derived from state, with `/<name>-mode` commands and the 1-line mode guide strip
src/settings.rs    Acrux's tabbed Settings sheet (General, Look, Conversation, Agents, Sync, About):
                   edits shared `AppConfig` (`config.toml`) and applicable `Prefs` fields (`prefs.toml`
                   via `Prefs::update`)
src/shortcuts.rs   Honours Acrux's saved shortcut overrides (`prefs.toml` `shortcuts`) in Meissa's
                   key dispatch and F1 Keys sheet
src/links.rs       Links sheet state and keys (Ctrl+Y): sharing + pairing, saved peers, Claude RC
src/theme.rs       Acrux's theme with ratatui colours (a mirror struct + wrapped helpers)
src/icon.rs        the icon on the home screen via ratatui-image (thread-local picker + cache)
src/markdown.rs    CommonMark/GFM renderer (pulldown-cmark) + syntect code cards
src/screenshot.rs  TestBackend -> PNG in the terminal font (JetBrainsMono Nerd Font), border audit
src/clipboard.rs   system clipboard through OS tools
src/workspace.rs   Workspace picker path input, disk folder suggestions, and Tab completion
src/ui/            Deck's renderers: mod (shell, breakpoints, COLUMN, BUSY), sidebar, stream,
                   turn (skills / subagents / files modified under each turn), composer,
                   inspector, statusbar, overlays (palette, pickers, setup, keys), settings, links (QR)
assets/meissa.png  the icon (256 px; website, docs); meissa-<engine>.png one per engine, used in the TUI
site/              the Meissa website (static, not deployed)
```

## Data flow

`core::spawn_tab` (Acrux) owns the real `AppState` and the agent on tokio and publishes
`Arc<AppState>` snapshots, waking Meissa through the repaint callback. Deck's renderers and
key handlers expect one mutable `AppState`, so `App` keeps:

* `local`: Meissa's UI fields (focus, composer buffer, scroll, overlays and their indexes,
  theme, should_quit), listed once in the `ui_fields!` macro;
* `view`: rebuilt by `refresh()` each frame = snapshot + UI fields, plus Meissa's toast, a
  pending config, Acrux-only slash commands removed, the link hue snapped (no animation);
* keys edit `view`; `commit()` copies the UI fields back and sends a changed config as
  `Cmd::Config` (and the usage budgets to `Globals::caps`).

Engine-raised overlays (`/settings`, `/model`, `/quit`, `/theme`, ...) are adopted on their
rising edge in `adopt()`, then cleared in the engine (`DismissOverlays`, `ClosePicker`).

## Links (same as Acrux)

* Hosting, approval and revocation are engine commands (`ToggleRemote`, `PairDecision`,
  `ForgetDevices`, `Connect`, `/reconnect`). Joining another computer and the peer list logic are
  `acrux::orbit::remote::peers`, shared with Acrux's Settings > Bridges.
* Peers live in Acrux's `prefs.toml`; Meissa rewrites only `peers` (`Prefs::save_peers`) and
  re-reads them when the sheet opens. Devices are Acrux's `remote-devices.json` (hashes only, so
  they are counted, not named). A running Acrux keeps its own copy of prefs and can overwrite a
  peer Meissa added.
* The sheet never opens by itself on a pairing request (a key meant for the composer must not
  let a device in); a toast and the inspector point to Ctrl+Y.
* `/connect orbit://…` is handled by the sheet, so the invitation stays out of prompt history.

## Key decisions

* A workspace member linking the `acrux` crate, not a copy of the engine: Acrux's fixes reach
  Meissa. The price is that `acrux` (with eframe) is compiled too.
* The engine's config is shared with Acrux (`~/.config/acrux-ai`): theme, agents, budgets.
* Dropped from Deck: tiled panes, the raw protocol log drawer, spinners and the hue transition.
* Tests stay light (one frame at one size): it is developed on a laptop.

## Gotchas

* `ratatui-image` queries the terminal on stdin: `icon::init(true)` must run before the event
  stream starts. Windows ConPTY may not answer; then it falls back to half blocks.
* The terminal font (JetBrainsMono Nerd Font) lacks ✦ ★ ☐ ☑ ∗ ◐ ◑ ⏵ ⏸: stick to glyphs it has
  (◎ ◆ ◇ ◈ ◦ ◌ ▎ ● ✓). Screenshots fall back to Cascadia Mono for missing glyphs.
* Code must compile against committed Acrux: don't rely on engine changes still uncommitted
  in the working tree (e.g. match `ToolCallKind` with a wildcard).
