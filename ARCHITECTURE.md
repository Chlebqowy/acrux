# ARCHITECTURE.md

**Purpose:** TODO (one or two lines: what this app does and for whom).

Built from `~/Projects/egui-template` (eframe/egui 0.37). `AGENTS.md` holds the framework's
mental model, "where to change what", recipes and invariants; this file only adds the parts
specific to this machine and this app. Keep it short.

## Build, run, test

```sh
cargo build && cargo test && cargo clippy --all-targets   # must stay clean (no warnings)
cargo run                                                # the app (opens a window)
cargo run -- --config config/example.ron                 # driven by a config file
cargo run -- --dump-config                               # every setting, effective theme included
cargo run --example screenshot -- --out screenshots/main.png [--size 960x640] [--keys "f6 e"]
    [--click "Label"] [--click-at X,Y] [--hover "Label"] [--type "text"] [--scale 1.5]
    [--palette other-theme.toml | --no-palette] [--config file.ron]
```

## Directory map

```
src/setup.rs        ★ the app: components, layouts, keymap, custom algorithms
src/components/     Component trait + TextPanel; put new panels/widgets here
src/palette.rs      user's chezmoi palette -> egui Visuals + Theme role keys (fallbacks)
src/main.rs         CLI, panic capture, config + palette loading, window
src/*.rs, layout/, render/, error/   framework (see AGENTS.md "Mental model")
examples/screenshot.rs  headless PNG + .txt report for visual checks (dev-deps only)
tests/app.rs        headless end-to-end tests (egui::Context::run_ui)
config/example.ron  annotated config example
```

## Data flow

Startup: `setup::config()` or `--config` file → `UserPalette::load_user(<pkg name>)` →
`config.theme = palette.under(config.theme)` → `setup::build(config).with_visuals(palette.visuals())`
→ `App::new` merges the theme over `Theme::default()` → `window::run` → `App::start` →
each frame `App::ui` → `frame_ui` (the first pass installs the visuals and theme mode).
Theme precedence: built-in `Theme::default()` < chezmoi palette < `theme` in the config.

Frame and input flow: see `AGENTS.md` ("Mental model").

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

## Gotchas

* egui 0.37: `Rect` has no `Default`; vsync is `wgpu_options.surface.present_mode`; an
  unhandled `TexturesDelta` debug-asserts when dropped (tests clear it).
* egui's default fonts lack box-drawing characters such as `│`; keep to the glyphs that
  render (check the screenshot) or add a font.
* `TextPanel::wrap(false)` lets long lines run out of the box; add `.truncate(true)` for "…".
* Errors are also printed to stderr (`AppSettings::log_errors`); the screenshot run shows them.
