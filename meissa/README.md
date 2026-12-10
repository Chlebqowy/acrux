# Meissa

A light terminal home for coding agents: Antigravity, Claude Code, Codex, Kimi and local LLMs.
Meissa is Acrux AI's terminal sibling: the same engine, one session, no tabs, in a ratatui TUI.
It is named after λ Orionis, the head of Orion: a star smaller and dimmer than Acrux, inside a
ring of dust.

Install Meissa from [GitHub Releases](https://github.com/Chlebqowy/acrux/releases). The Windows
setup and macOS installer include Acrux AI and Meissa. On Linux, download Meissa's `.deb`,
the `.rpm` for your distribution, or the portable `.AppImage`. Installed packages make
`meissa` available from the app menu and the terminal.

To run it from source, use the Acrux repo:

```sh
cargo run -p meissa                      # in the current folder
cargo run -p meissa -- --backend claude --cwd ~/code/app
cargo run -p meissa -- -c                # continue the latest session
```

Keys: F1 shows them all. Ctrl+P palette, Ctrl+G agent, Ctrl+M model, Ctrl+O mode, Ctrl+E effort,
Ctrl+S sessions, Ctrl+D workspace, Ctrl+B / Ctrl+I sidebar and inspector, Tab moves focus,
Ctrl+, settings, Ctrl+U agent setup, Ctrl+T theme, Ctrl+Y phone link, Esc / Alt+X stop,
Ctrl+Q quit.

Settings are shared with Acrux AI (`~/.config/acrux-ai`). The icon is drawn with sixel, kitty or
iTerm2 graphics where the terminal has them (`MEISSA_IMAGES=halfblocks` to turn them off).

MIT licence (the TUI started as Orbit Deck).
