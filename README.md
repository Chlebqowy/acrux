<div align="center">

<img src="site/acrux-ai.png" alt="" width="112">

# Acrux AI

**The desktop home for your coding agents.**

Claude Code, Codex, Antigravity, Kimi and local LLMs in one window, under a living sky.

[![Release](https://img.shields.io/github/v/release/Chlebqowy/acrux?color=c8553d&label=release)](https://github.com/Chlebqowy/acrux/releases/latest)
[![Platforms](https://img.shields.io/badge/Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-x86__64%20%26%20ARM64-5b3a8c)](#install)
[![Built with Rust and egui](https://img.shields.io/badge/Rust-egui-b7410e?logo=rust)](docs/development.md)
[![MIT licence](https://img.shields.io/badge/licence-MIT-3d7ea6)](LICENSE)

**[Download](https://github.com/Chlebqowy/acrux/releases/latest)** ·
**[Website](https://chlebqowy.github.io/acrux/)** ·
**[Features](#features)** ·
**[Install](#install)** ·
**[Build from source](#build-and-install-from-source)**

<img src="site/shots/chat.webp" alt="Acrux with a Claude Code session at work: agents and sessions on the left, the conversation with a running sub-agent in the middle, and the plan, active sessions and usage limits on the right.">

</div>

> [!WARNING]
> **Acrux is vibe-coded:** written by AI coding agents. Not every line has been read by a person.

Your agents live in separate terminals, and you keep switching between them to see who is done, who
is stuck and who wants permission. Acrux puts them side by side in tabs, with the plan, the tool
calls, the changed files and your usage limits in view. An editor, terminals, a file manager and Git
are one key away. It runs each agent's own official tool, with your own sign-in.

## A look inside

| | |
| :---: | :---: |
| <img src="site/shots/home.webp" alt="A new Antigravity tab: a ringed planet over a blue sky, with four suggested prompts."><br>**Every agent has its own sky.** The window takes its colours. | <img src="site/shots/approve.webp" alt="An approval card for a cargo test command, with Allow once, Always allow and Deny."><br>**You stay in charge.** Allow once, always, or deny. |
| <img src="site/shots/question.webp" alt="A question card from Codex with single and multiple choice answers."><br>**Agents can ask.** Answer with a click. | <img src="site/shots/git.webp" alt="A pull request with an agent's review, its findings and the diff."><br>**Issues and pull requests**, reviewed with your agent. *On `main`, after 1.2.0.* |
| <img src="site/shots/manual.webp" alt="Manual mode: a file manager on the left, the code editor in the middle and build, run and test buttons on the right."><br>**Manual mode.** Files and code first, agents in tabs. | <img src="site/shots/terminal.webp" alt="A terminal tab with git status and cargo test output, beside the terminal's key guide."><br>**Real terminals** next to your agents. |
| <img src="site/shots/usage.webp" alt="The token analyser with estimated cost, token types and a list of models."><br>**Where did the tokens go?** Usage and estimated cost. | <img src="site/shots/app.webp" alt="Firefox running inside an Acrux tab."><br>**App tabs.** Put another program's window in a tab (on Linux: X11 and XWayland apps). |

<details>
<summary><b>More screenshots:</b> editor and files</summary>
<br>

| | |
| :---: | :---: |
| <img src="site/shots/editor.webp" alt="The code editor with highlighted Rust code and its key guide."><br>**Code and hex editor** | <img src="site/shots/files.webp" alt="The file manager showing the folders and files of a project."><br>**File manager** |

</details>

### Six themes, or your own

<img src="site/shots/themes.webp" alt="One Acrux window cut into six slanted strips, one per theme: Orbit, Black Hole, Slate, Starlight, Aurora Light and Paper.">

From left to right: Orbit, Black Hole, Slate, Starlight, Aurora Light and Paper. `Ctrl+T` switches,
and **Settings → Look → Your themes** makes new ones.

## Features

**Agents**
* **Five kinds in one window:** Claude Code, Codex, Antigravity, Kimi and local LLMs. Provider APIs
  work too, with your own key (text only).
* **See what they do:** plan steps, tool calls with diffs, sub-agents, the files each turn changed,
  and your 5-hour, 7-day and monthly limits.
* **Token analyser** (`F3`): token counts and estimated API costs from local Claude Code, Antigravity,
  Gemini CLI and Codex transcripts, by provider, project, date or chat.
* **Voice:** dictate offline with Whisper and have replies read aloud. Dictation isn't available on
  Windows ARM.

**Workspace**
* **Tabs for everything:** agents, code and hex editor, terminals, files, usage, Git and other apps.
* **Manual mode** (`Alt+M`) for when you don't want the AI in front: a file manager on the left, and
  buttons to build, run, test, debug and profile the project.
* **Several windows** (`Alt+Shift+W`), with tabs you can move between them. Prefer your window manager
  to arrange things? Set **Settings → General → New tabs open in** to **A new window**.
* **Keyboard first:** every action has a key and a `/command`, and `F1` lists them all.

**Everywhere**
* **Your phone as a remote:** share a session to [Naron](https://chlebqowy.github.io/naron/) on Android
  (`Ctrl+Shift+L`), then approve and reply from the couch.
* **Conversations in your own Git repository**, along with your agents' rules and Acrux's settings.

### Meet your star spirit

<img src="site/shots/pet.webp" align="right" width="340" alt="The star spirit's profile: a smiling pixel-art star, its name, its mood, its personality scores and its two quirks.">

`/pet` gives you one companion for all your tabs, with its own random personality. Yours might
celebrate green builds, distrust regexes or nap during compilation.

It reacts when your agents work, wait, finish or fail. Pet it, drag it around or hide it. If you allow
it, it also comments on your work through your current agent, in the language you pick. That's off by
default and uses a little extra usage.

<br clear="both">

## Keys to start with

| | |
| --- | --- |
| New Antigravity / Claude / Codex / local tab | `F7` `F8` `F9` `F10` |
| Usage / editor / terminal / files | `F3` `F4` `F5` `Alt+F` |
| Quick commands | `Ctrl+Shift+P` |
| Resume a session | `Ctrl+S` |
| AI or Manual mode | `Alt+M` |
| Every key and command | `F1` |

## Install

> [!IMPORTANT]
> **On a phone or tablet? Don't install this.** Get [Naron](https://chlebqowy.github.io/naron/), the
> Android app (there is no iOS version). It can also control Acrux on your computer
> (Settings → Bridges).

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

From this checkout, on x86_64 or aarch64. Phones: see the note under [Install](#install).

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

## App tabs on Windows

* On Windows, focusing an embedded app captures the pointer in its window. The game receives
  keyboard input directly. Press `Ctrl+Alt+F12` to release capture and return to Acrux, then
  click the embedded app to capture again. OS shortcuts remain under system control.
* The Windows App tab's **Fullscreen** button fills Acrux's client area at its current size.
  Press `Ctrl+Alt+F11` to toggle fullscreen independently of input capture.

## Development

```sh
cargo run    # the app
cargo test   # headless, no window needed
```

Rust 1.95+. See [`docs/development.md`](docs/development.md) for the framework, the configuration file,
Linux build packages and the Android preview, and [`ARCHITECTURE.md`](ARCHITECTURE.md) for how the app
is put together. `bash site/render-shots.sh` renders every screenshot on this page.

Found a bug? [Open an issue](https://github.com/Chlebqowy/acrux/issues).

## About

Acrux (α Crucis) is the brightest star of the Southern Cross. Settings live in the per-user config
directory under `acrux-ai`.

Acrux isn't affiliated with Anthropic, OpenAI, Google or Moonshot AI. Claude is a trademark of
Anthropic, Codex of OpenAI, Antigravity and Gemini of Google, and Kimi of Moonshot AI.

[MIT licence](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.txt)
