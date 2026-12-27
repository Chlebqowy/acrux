# AGENTS.md

## Acrux project rules (read first)

Acrux is the desktop sibling of the Orbit apps (named after α Crucis, the brightest star of the
Southern Cross). Its behaviour (features, keys, flows, the engine in `src/orbit/`) is its own;
its look has one source app to copy from:

* **UI (look, components, sizes, rows, controls)** comes from **Orbit's mobile egui app**
  (`~/Projects/agy-pocket/android-egui`). **Follow the mobile app as closely as possible and do
  not make your own stylistic decisions at all.** Always inspect the corresponding file in
  `~/Projects/agy-pocket/android-egui` first and copy its egui code **1:1** (layout, sizing,
  spacing, rounding, borders, fills, typography, controls, and surface effects). Only deviate
  where strictly required for desktop input/docking (hover, keyboard, a docked panel instead of
  a sliding drawer), Acrux's palette tokens (`src/ui/style.rs`), and Acrux's sky background
  (`src/sky.rs`). Never invent new visual treatments, proportions, or widgets of your own.
* **Orbit's web UI (`agy-pocket/web`) is no longer supported.** Never use it as a reference,
  even where the egui code comments cite a CSS rule.
* **Acrux keeps its own background** (`src/sky.rs`). Don't bring in Orbit's backdrop (nebula,
  mesh, decor blobs). Panels use Orbit's own surface effects (glass, ribbons, sheen, flowing
  edge; `src/ui/glass.rs`) over Acrux's sky.
* **Every tool tab looks like Files, Terminal and Editor.** This has gone wrong repeatedly, so check
  it for every new or changed tab, mode or page:
  * Background: only `fx::work_surface` / `work_surface_fit`. They pick the colour and border
    themselves; never add a colour parameter back, and never paint a tab's surface with `t.code`,
    `fx::glass` or a plain rectangle. `t.code` is for fields and code blocks *inside* a surface.
  * Layout: the 30 pt pill toolbar (`tui_key::toolbar`), a gap of `terminal::view::GAP`, then the surface
    with 10 pt inside. Selected rows use `paint_selected_line`. Empty and loading messages sit in
    the middle of the free space.
  * Before committing, take a screenshot of it **and of the Files tab** at the same size and theme,
    and compare the two. Fix any difference in background, border, gap or padding.
* **Copy code 1:1 freely** from the mobile app — prefer direct 1:1 copying over rewriting or
  reinterpreting; don't share a crate. Note in the commit message what was copied from where.
* **Commit with every feature.** Commit (and push) immediately after finishing each feature,
  before starting the next one — never batch multiple features into one commit or leave a
  finished feature uncommitted. Include yourself as co-author unless you don't support that,
  then add '(AI)' in the commit message.
* A request about one area ("do the sidebar") means: finish that area properly, and keep the
  rest compiling with minimal placeholders.

* **Naming:** inside the app (UI text, code, comments) it is **Acrux**. Outside the app it is
  **Acrux AI**: window title (`APP_TITLE`) and README. The repo and checkout directory are
  `acrux`. The binary/app id/config folder is
  `acrux-ai` (`APP_ID`, `config_dir()` = `~/.config/acrux-ai`, all in `src/lib.rs`). The
  library is `acrux` (`use acrux::prelude::*`). The `testing` feature builds the separate app
  **Acrux Testing** (outside: **Acrux AI Testing**, `acrux-ai-testing`). It is not published as a crate.

General rules (shared with agy-pocket):

* Split large files into multiple files, one per part.
* Minimise redundancy: reuse functions, and generalise them when needed.
* Keep the whole UI consistent and keep one aesthetic.
* Maintain `ARCHITECTURE.md`.
* Test on the real machine. Use a VM (`orbit-linux`) only before a release or when the real
  platform isn't available.
* Support x86_64 and aarch64.
* **PC link compatibility (`P`)**: when a change breaks the link between Acrux and Orbit or adds a
  feature to it, raise
  `PEER_COMPAT` in `src/lib.rs` **and** `PEER_COMPAT` in Orbit's
  `android-egui/src/version.rs` (`agy-pocket` repo) to the same number, and commit and push
  both. Never change one side only.
* Commit regularly, once per feature, with yourself as co-author. Commit (and push)
  with every finished feature, before starting the next; never let several pile up.
* Everything must be legal and follow the agents' terms of service (Claude Code, Antigravity,
  Codex).

## Working in this repository

* Read `ARCHITECTURE.md` first and use it as the main guide to the app's structure, data flow,
  commands and testing. Consult the source files it names before designing a change.
* For changes to the underlying egui framework, read `docs/design/framework.md` on demand;
  it contains the mental model, recipes, layout reference and invariants.
* Run `cargo build && cargo test && cargo clippy --all-targets` in a fresh checkout and keep
  clippy clean. UI changes require the headless screenshot checks described in `ARCHITECTURE.md`.
* Work directly on the existing branch in `Chlebqowy/acrux`; don't create feature worktrees.
* Close the app before recompiling when necessary, unless the session is running inside it.
* Prefer adapting an established permissively licensed FOSS implementation (normally 50+
  GitHub stars, or equivalent elsewhere) over building the same feature from scratch.
* Keep premium checks light and trust-based; no strong DRM or source-integrity checks. Premium
  functionality may be a separate proprietary extension binary.
