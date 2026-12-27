# Acrux AI

> [!WARNING]
> **Acrux is vibe-coded:** written by AI coding agents. Not every line has been read by a person.

Website and downloads: **https://chlebqowy.github.io/acrux/**

![Acrux AI showing a streaming demo session](screenshots/release.png)

> [!IMPORTANT]
> **On a phone or tablet? Don't install this. Get [Naron](https://chlebqowy.github.io/orbit/)**, the
> mobile app (Android only; there is no iOS version). Acrux is for desktops: Linux, macOS and
> Windows. It can still be controlled *from* Orbit (Settings > Bridges).

The desktop home for coding agents (Antigravity, Claude Code, Codex, Kimi and local LLMs), with tabs,
an animated sky and usage tracking. Named after Acrux (α Crucis), the brightest star of the
Southern Cross. Settings live in the per-user config directory under `acrux-ai`.

Don't want the AI in front? **Manual mode** (`Alt+M`) puts a file manager on the left and makes agents
just another kind of tab. The inspector then leads with a Markdown file of your choice and buttons to
build, run, test, debug and profile the project.

It is built on a general-purpose [egui](https://github.com/emilk/egui) / eframe framework
(from `egui-template`) that assumes nothing about the app: the window is a data-driven layout tree of blocks (any
of which can size itself to its content), every algorithm (layout, draw order, rendering,
error presentation) is a swappable trait object with a working default, and every plain-data
type is `serde`, so layouts, themes, key bindings and even solved layouts can be stored and
loaded.

```sh
cargo run                                  # demo of the framework features
cargo run -- --config config/example.ron   # same, driven by a config file
cargo run -- --dump-config > my.ron        # every setting with its default
cargo test                                 # headless: no window needed
cargo run --example screenshot -- --out screenshots/main.png --keys "f6"   # headless PNG
```

Demo keys: `1`–`4` switch layouts (split, grid, flow, custom algorithm), `F6`/`Shift+F6` move
focus (clicking a panel focuses it too), `S` toggles the sidebar, `F` the floating panel, `E`
shows a sample error, `F12` labels every layout node, `Ctrl+Q` quits (`⌘Q` on macOS).

New project from this template: `new-gui <kebab-name>` (script in `scripts/new-gui.ps1`):
copies, renames the crate and window title, sets up the chezmoi palette, `git init`, builds.

To start a project by hand: replace `src/setup.rs` (the only app-specific file), rename the package in
`Cargo.toml` and the `acrux::` paths in `src/main.rs` and `tests/`.

## Features

**Windows.** Start Acrux again, or press **Alt+Shift+W**, for another window. Each has its own tabs
and panels; they share the settings. A tab's right-click menu moves it to a new or another open window
(**W** in Tab mode), and a conversation open in one window is shown there instead of being opened
twice. To leave arranging to your window manager altogether, set **Settings → General → New tabs open
in** to **A new window**.

**Star spirit.** `/pet` gives you one companion for all tabs, with its own random personality. It reacts
to your agents working, waiting, finishing or failing, and you can pet it, drag it around or hide it.
If you allow it, it also comments on your work through your current agent (a little extra usage), in
the language you pick.

**Voice.** Dictate messages offline with Whisper and have replies read aloud.

**Token analyser.** Select **+ → Usage** (or press **U** in the picker). F3, `/usage` and
`/new-tab usage` open the same tab. It shows token counts and estimated API costs
from local Claude Code, Antigravity, Gemini CLI and Codex transcripts. Filter by provider, project,
date or chat and inspect the overview, categories, subagents and hourly, daily or weekly totals.
The Subagents view can copy the filtered report as CSV.

**Layout** (`src/layout/`)
* A tree of `Node`s: `Split` (rows/columns), `Stack` (layers, floating panels, overlays),
  `Grid` (cell placement and spans), `Flow` (blocks of different sizes wrapping onto rows),
  `Custom` (your algorithm), nested to any depth.
* Sizes (`Extent`, in points): `Length`, `Fill` (weighted), `Percent`, `Ratio`, `Min`, `Max`,
  `Auto` and `Fit { min, max }`. Content-sized blocks ask the component's `measure`, or are
  measured from what they actually drew: egui runs an invisible extra pass within the same
  frame, so a new size never shows up late or flickers.
* Per node: margin, alignment, offset, z, visibility, responsive `when` conditions, scrolling
  (a leaf's component, or a container's whole content), free-form `params`, and an optional
  block (fill, border, title, padding) styled by the theme.
* The algorithm is pluggable at two levels: register an `Arrange` for one container (or
  replace a built-in one), or swap the whole `LayoutEngine`.

**Drawing** (`src/render/`)
* `DrawOrder` decides what is painted on top (and therefore what gets the clicks): tree order,
  by z, focused-last, or your own function.
* `RenderPass`es run before/after the nodes (a debug overlay is included); the whole
  `Renderer` can be replaced.
* Everything lives in the one native window: overlays and popups are layers inside it, never
  extra windows or viewports.

**Components** (`src/components/`)
* `Component` trait: `ui` (plain egui code), plus optional `measure`, `init`, `on_action`,
  `on_focus`, `tick`, `save`/`load`. Closures work too: `from_fn(|ui, cx| ...)`.
* Looked up by name, downcast to the concrete type when app code needs it.

**Errors** (`src/error/`)
* One `AppError` type with kind, severity, causes, origin, location and details; `?` works on
  any `std::error::Error`.
* Errors and panics from components, hooks, layout, background threads and the config file all
  end up in the error popup instead of crashing. Repeats are collapsed; dismissed errors are
  muted for a while so an error raised every frame can't lock the UI.
* The popup is an overlay inside the window; configurable (size, position, modal, which
  details, keys, auto-dismiss) or replaceable through the `ErrorView` trait.

**Input and events**
* On Windows, focusing an embedded app captures the pointer in its window. The game receives
  keyboard input directly. Press `Ctrl+Alt+F12` to release capture and return to Acrux, then
  click the embedded app to capture again. OS shortcuts remain under system control.
* The Windows App tab's **Fullscreen** button fills Acrux's client area at its current size.
  Press `Ctrl+Alt+F11` to toggle fullscreen independently of input capture.
* `Keymap` with `"cmd+shift+k"` syntax, focus-scoped bindings, later-wins overrides, and
  sensible behaviour while a text field has focus. Matched keys are consumed, so widgets don't
  see them too.
* `Action`s for everything the app can do; hooks see every action; components receive them.
* `EventSender` (clone it into any thread): actions, errors, or closures that run on the UI
  thread with full access to the app. Sending wakes the UI.

**Config and persistence**
* Everything above can come from a RON file (`config/example.ron`); every field is optional.
* Opt-in persistence (`app.persist`): layout, focus and component state through eframe's
  storage.

## Structure

```text
src/
├── main.rs          CLI: --config, --dump-config; runs the window
├── lib.rs           module list + prelude
├── setup.rs         ★ your app: components, layouts, key bindings, algorithms
├── app.rs           App: owns everything, runs one frame (input → layout → draw → actions)
├── window.rs        WindowConfig → eframe NativeOptions, run()
├── action.rs        Action: everything the app can be told to do
├── event.rs         EventSender / EventQueue: messages from other threads
├── keymap.rs        KeySpec ("cmd+s"), Binding, Keymap
├── theme.rs         Theme, StyleSpec, Color (hex or palette), dotted fallback, role keys
├── palette.rs       the user's chezmoi palette -> egui Visuals + role keys, with fallbacks
├── config.rs        Config + AppSettings, RON load/save
├── name.rs          Name: interned Copy string used as an identifier everywhere
├── params.rs        Params / Value: free-form data on nodes and actions
├── components/      Component trait, registry, TextPanel
├── layout/          Node tree, Extent, BlockSpec, engine, built-in algorithms, ResolvedLayout
├── render/          Renderer, StandardRenderer, paint helpers, DrawOrder
└── error/           AppError, ErrorLog, panic capture, ErrorView + ErrorPopup
tests/app.rs         headless tests (egui::Context::run_ui)
examples/screenshot.rs  headless PNG + .txt report (egui_kittest, wgpu offscreen; no window)
scripts/new-gui.ps1  scaffold a new project from this template (not copied into it)
config/example.ron   annotated example config
AGENTS.md            guide and recipes for extending the template
ARCHITECTURE.md      machine-specific parts: palette, screenshots, decisions, gotchas
```

## Configuration

`cargo run -- --dump-config` prints every setting with its default; `config/example.ron`
shows the syntax for each kind of value with comments. Layouts in a config file replace the
built-in layouts of the same name; the theme is merged over the default one; the keymap
replaces the default bindings.

## Install

Download the package for your system from [GitHub Releases](https://github.com/Chlebqowy/acrux/releases).

| System | Download and install |
|---|---|
| Windows 10/11 | Run the `-setup.exe` for x64 or ARM64. It installs Acrux for your account, creates a Start menu shortcut, and makes `acrux-ai` available in new terminals. Standalone executables are also available. |
| macOS | Open the `.pkg` for Apple Silicon (`arm64`) or Intel (`x86_64`). It installs the app in Applications and the `acrux-ai` command in `/usr/local/bin`. |
| Ubuntu / Debian | Install the downloaded `amd64` or `arm64` packages with `sudo apt install ./acrux-ai_*.deb`. Ubuntu 22.04 is the build and test baseline. |
| Fedora | Run `sudo dnf install ./*.fedora.*.rpm` with the downloaded packages for `x86_64` or `aarch64`. |
| openSUSE (OBS repo) | Add the [OBS repository](https://build.opensuse.org/package/show/home:Chlebqowy7/acrux-ai) (Tumbleweed, Slowroll, Leap 16.0) below and run `sudo zypper install acrux-ai`, or install the release `.opensuse.*.rpm` with `sudo zypper install --allow-unsigned-rpm`. |
| Portable Linux | Download the `.AppImage` for `x86_64` or `aarch64`, mark it executable, and run it. Use `--appimage-extract-and-run` if FUSE is unavailable. |

The `.deb` and `.rpm`
packages install the command on PATH and add entries to the desktop application menu. Windows installers
are unsigned, and macOS packages are unsigned and
unnotarized. Windows SmartScreen or macOS Gatekeeper may prompt or block installation.

### openSUSE (OBS repository)

Signed RPMs with automatic updates are built on [openSUSE Build Service](https://build.opensuse.org/package/show/home:Chlebqowy7/acrux-ai) (`home:Chlebqowy7/acrux-ai`):

```sh
# Tumbleweed (replace openSUSE_Tumbleweed with openSUSE_Slowroll or 16.0 for Leap 16.0)
sudo zypper addrepo https://download.opensuse.org/repositories/home:/Chlebqowy7/openSUSE_Tumbleweed/home:Chlebqowy7.repo
sudo zypper refresh
sudo zypper install acrux-ai
```

### Build and install from source

From this checkout, on x86_64 or aarch64. Phones: see the note at the top.

```sh
./install.sh              # Linux and macOS
./install.sh --dry-run    # only print what it would do
./install.sh --skip-deps  # you installed the packages yourself
./install.sh --uninstall  # settings are kept
```

```powershell
powershell -ExecutionPolicy Bypass -File install.ps1              # Windows 10/11 (-DryRun, -Uninstall)
```

| System | Notes |
|---|---|
| Arch, Debian, Fedora, openSUSE, Void and their forks; Alpine, Gentoo | packages are installed for you (asks first) |
| NixOS | built with `nix/default.nix` (needs rustc 1.95+) |
| macOS | needs `xcode-select --install`; installs `~/Applications/Acrux AI.app` |
| Windows | offers the MSVC build tools and Rust through winget |

#### Acrux Testing

Acrux Testing is a **separate app, not a nightly build**. It installs next to Acrux without
replacing or updating it, and is for trying changes before a release.

```sh
./install.sh --testing               # installs "Acrux AI Testing" (command: acrux-ai-testing)
./install.sh --testing --uninstall   # removes only that; settings are kept
```

On Windows: `install.ps1 -Testing` (and `-Testing -Uninstall`). It is built from the checkout, so
there are no release packages of it, and it isn't available on NixOS.

* **Separate:** settings, sessions, windows, logs, speech files (`acrux-ai-testing` folders), cloud
  checkouts (`naron-testing`), the bridge port (8797 instead of 8787), the icon and the menu entry.
* **Shared, so it can break things:** the agent CLIs with their sign-ins, settings and
  conversations. On Linux only one of the two can share itself with a phone or computer at a time.

**Unsupported distribution:** install a C compiler, pkg-config, git, Rust 1.95+ and the
development files of libxkbcommon, wayland, libX11, libXcursor, libXi, libXrandr and fontconfig,
then run `./install.sh --skip-deps`. **Immutable distributions** (Silverblue, SteamOS, MicroOS, …)
are not supported: use a Distrobox container, e.g.
`distrobox create -n acrux -i archlinux && distrobox enter acrux && ./install.sh`.

## Android preview

`android/build.sh --open`, run in Termux, builds and offers to install two APKs that show the UI
with demo data: landscape (wide monitors) and portrait (vertical monitors). See
`ARCHITECTURE.md`.

## Linux

Nothing in the template is platform-specific (`cmd` in key bindings is Ctrl on Linux and
Windows). eframe's default features include both X11 and Wayland. To build, install the
development packages eframe needs:

```sh
# Debian / Ubuntu
sudo apt-get install libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev libasound2-dev cmake libclang-dev
# Fedora
sudo dnf install cmake alsa-lib-devel clang clang-devel clang-tools-extra libxkbcommon-devel pkg-config openssl-devel libxcb-devel gtk3-devel atk fontconfig-devel
```

On NixOS, run inside a shell that puts the window-system and graphics libraries on the
library path:

```nix
# shell.nix
{ pkgs ? import <nixpkgs> { } }:
pkgs.mkShell rec {
  nativeBuildInputs = [ pkgs.pkg-config ];
  buildInputs = with pkgs; [
    libxkbcommon libGL vulkan-loader wayland
    xorg.libX11 xorg.libXcursor xorg.libXi xorg.libXrandr
  ];
  LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath buildInputs;
}
```

`window.app_id` in the config sets the X11 window class / Wayland app id, for window manager
rules (floating, workspace, size). If the default wgpu renderer has trouble with your GPU
driver, switch eframe to the OpenGL renderer (`glow` feature, see the comment in
`Cargo.toml`).

## Serde, Clone and Copy

Every plain-data type derives `Debug`, `Clone`, `PartialEq`, `Serialize` and `Deserialize`, plus
`Copy`, `Eq`, `Hash` and `Default` wherever all fields allow it (`f32` fields rule out `Eq` and
`Hash`). Types that own trait objects, channels, closures or borrows (`App`, `Components`,
`Solver`, `StandardRenderer`, `EventQueue`, `EventSender`, `Event`, and the per-call contexts
`ComponentCx`, `MeasureCx`, `LayoutCx`, `Scene`) don't, because serializing or copying them has
no meaning; `ErrorPopup` and `ContentSizes` only hold per-frame state and are just `Clone`.
No `#[serde(tag)]`, `untagged` or `flatten` is used, so the types work with any
self-describing serde format.

## Requirements

Rust 1.95+. Dependencies: eframe 0.37 and egui 0.37 (with `serde`), serde 1, ron 0.12.
