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
  library is `acrux` (`use acrux::prelude::*`). It is not published as a crate.

General rules (shared with agy-pocket):

* Split large files into multiple files, one per part.
* Minimise redundancy: reuse functions, and generalise them when needed.
* Keep the whole UI consistent and keep one aesthetic.
* Maintain `ARCHITECTURE.md`.
* Test on the real machine. Use a VM (`orbit-linux`) only before a release or when the real
  platform isn't available.
* Support x86_64 and aarch64.
* **PC link compatibility (`P`)**: when a change breaks the link between Acrux and Orbit, raise
  `PEER_COMPAT` in `src/lib.rs` **and** `PEER_COMPAT` in Orbit's
  `android-egui/src/version.rs` (`agy-pocket` repo) to the same number, and commit and push
  both. Never change one side only.
* Commit regularly, once per feature, with yourself as co-author. Commit (and push)
  with every finished feature, before starting the next; never let several pile up.
* Everything must be legal and follow the agents' terms of service (Claude Code, Antigravity,
  Codex).

## Framework guide

Guide for AI agents (and humans) extending this template. Read "Mental model" and "Where to
change what" first; the recipes are copy-paste starting points.

First thing in a fresh checkout (on Linux, install the packages listed in `README.md` first):

```sh
cargo build && cargo test && cargo clippy --all-targets
```

## Mental model

```
one frame (egui may run it twice, see below):
  input ──ErrorView, then Keymap──▶ Actions               (matched keys are consumed)
  Node tree ──LayoutEngine (+ Sizer)──▶ ResolvedLayout
            ──Renderer (DrawOrder + RenderPasses)──▶ painted into the window;
              each leaf's Component::ui runs inside its box, then the ErrorView on top
  Actions ──▶ App::apply (built-ins) ──▶ ActionHooks ──▶ Component::on_action
  a measured content size changed? ──▶ ctx.request_discard: egui redoes the frame before
                                       anything is shown
```

* The **layout** is plain data (`Node`), stored per name in `App::layouts`; `App::current`
  names the one shown. It never draws.
* **Components** draw into leaves (`Node::leaf("name")`) with ordinary egui code and handle
  their own input there, immediate-mode style. They are looked up by `Name` in
  `App::components`.
* Everything that can fail returns `Result<_, AppError>`. Errors and panics from components,
  hooks, layout problems and errors sent by threads all land in `App::errors` (an `ErrorLog`)
  and the `ErrorView` (default: `ErrorPopup`) shows them.
* egui repaints on input. The app also repaints after actions and new errors, every
  `tick_rate_ms`, and when an `EventSender` sends something.
* **One window.** Overlays are layers of the layout (`Stack` + `z`) or egui areas inside the
  window. Nothing opens a second window.

## Where to change what

| Goal | Where |
|---|---|
| New panel / widget | New file in `src/components/`, `impl Component`, register in `setup::components()` (or `from_fn(...)` for small ones) |
| Arrange the window | `setup::layouts()` (code) or `layouts` in a config file |
| Key bindings | `setup::keymap()` or `keymap` in config (`"cmd+shift+p"` syntax, optional `scope`, `while_typing`) |
| New message type | Add a variant to `Action` (`src/action.rs`); handle it in `App::apply`, an `ActionHook`, or `on_action`. Or use `Action::Custom { name, target, params }` without touching the enum |
| App-level glue (edit layouts, swap components) | `App::with_action_hook` in `setup::build` |
| New layout algorithm | `impl Arrange` (or a plain fn), `Solver::register("name", ..)`, use `Node::custom("name", ..)` |
| Replace a built-in algorithm | `Solver::register("split" / "stack" / "grid" / "flow", ..)` |
| Replace the whole layout engine | `impl LayoutEngine`, `App::with_engine` |
| What is painted on top | `AppSettings::draw_order` (`Order`), or any `FnMut` passed to `StandardRenderer::new` |
| Extra drawing before/after nodes | `impl RenderPass`, `StandardRenderer::with_pass` |
| Replace drawing entirely | `impl Renderer`, `App::with_renderer` (reuse `render::paint`, `paint_block`, `draw_sequence`) |
| Error popup look and behaviour | `PopupConfig` (config `popup`), theme keys `popup.*`, or `impl ErrorView` + `App::with_error_view` |
| Colors, borders, fonts | Role keys (`keys::ACCENT`, `PRIMARY`, `SELECTION`, `SUCCESS`, `DANGER`, ...) via `cx.style(..)`, filled from the user's chezmoi palette (`src/palette.rs`, which also recolours egui's own widgets; see ARCHITECTURE.md). `Theme` (config `theme`) overrides; keys in `theme::keys`, dotted fallback (`popup.title.error` → `popup.title` → `popup`). Never hard-code `Color32` in components |
| Window title, size, app id, zoom | `WindowConfig` (config `window`) |
| Work in background threads | `cx.sender()` / `app.sender()`: `.action(..)`, `.error(..)`, `.run(\|app\| ..)`, `.spawn(..)` |
| Keep state across restarts | `AppSettings::persist` + `Component::save` / `load` |
| Config file format | `ron_options()` / `Config::parse` / `Config::to_text` in `src/config.rs` |

## Layout cheat sheet

```text
Node::column([..]) / Node::row([..])     Split; .spacing(6.0) (negative overlaps), .justify(..)
Node::stack([..])                         layers in the same area: overlays, floating panels
Node::grid(columns, rows, [..])           .gap(c, r); children .cell(row, col) .span(rows, cols)
Node::flow([..])                          wrapping rows of blocks sized by their own extents
Node::custom("name", [..])                your registered Arrange
Node::leaf("component")                   drawn by a component; Node::empty() draws nothing

.width(..) .height(..) .size(w, h)        Extent: Length(pt) Fill(weight) Percent(%) Ratio(a, b)
                                          Min(pt) Max(pt) Auto Fit { min, max }
.titled("T") / .block(BlockSpec::..)      fill + border + title + padding, styled by the theme
.margin(Insets::..) .align(Anchor::..) .offset(x, y) .z(n)
.when(Condition::ALWAYS.min_width(640.0)) responsive: shown only while the parent area matches
.scroll(ScrollMode::Vertical)             leaf: its component scrolls; container: its content
.hidden() / .visible(b) / .transparent(true) / .param("key", value) / .id("name")
```

* `Fill` shares what is left; `Auto`/`Fit` size to the content (see "Size to content");
  `Max` shrinks first when space is short, `Min` grows when nothing else fills.
* In a `Stack`, each child sits in the whole area, sized by its own extents and placed by
  `align` + `offset`. A higher `z` (relative to the parent) is drawn later: on top, and it gets
  the clicks.
* `.id("name")` makes a node addressable (`Node::find`, `Action::Toggle`, scroll state);
  leaves are also found by their component name.

## Recipes

### A component

```rust
use acrux::prelude::*;

/// A counter: shows how a component draws, reacts to input, actions and focus, and persists.
#[derive(Debug, Clone, Default)]
pub struct Counter {
    pub count: u64,
}

impl Component for Counter {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut ComponentCx<'_>) -> Result<()> {
        ui.label(cx.style("text").rich(format!("count: {}", self.count), ui.style()));
        if ui.button("Increment").clicked() {
            self.count += 1;
            cx.emit(Action::custom("counted"));
        }
        if cx.focused && ui.input(|input| input.key_pressed(egui::Key::Space)) {
            self.count += 1;
        }
        Ok(())
    }

    fn focusable(&self) -> bool {
        true
    }

    fn on_action(&mut self, action: &Action, _cx: &mut ComponentCx<'_>) -> Result<()> {
        if action.is_custom("reset") {
            self.count = 0;
        }
        Ok(())
    }

    fn save(&self) -> Option<String> {
        Some(self.count.to_string())
    }

    fn load(&mut self, saved: &str) -> Result<()> {
        self.count = saved.parse()?;
        Ok(())
    }
}
```

Register it in `setup::components()` with `.with("counter", Counter::default())` and put
`Node::leaf("counter")` somewhere in a layout. Small things can be closures:
`from_fn(|ui, cx| { ui.label("hi"); Ok(()) })`.

### Size to content

A leaf with `Extent::Auto` (or `Fit`) gets the size of its content. Two ways:

* Do nothing: the size the content took when it was drawn is recorded and the layout uses it.
  The first time (and whenever it changes) egui runs one invisible extra pass inside the same
  frame. Content that fills `ui.available_width()` measures as wide as its box, and a leaf
  with an `Auto` width draws its text without wrapping.
* Implement `measure` when the size is cheap to compute (no extra pass, exact from the first
  frame):

```rust
use acrux::prelude::*;

pub struct Note {
    pub text: String,
}

impl Component for Note {
    fn ui(&mut self, ui: &mut egui::Ui, _cx: &mut ComponentCx<'_>) -> Result<()> {
        ui.label(self.text.as_str());
        Ok(())
    }

    fn measure(&self, request: Measure, cx: &MeasureCx<'_>) -> Option<f32> {
        let font = egui::TextStyle::Body.resolve(cx.style);
        let size = match request {
            Measure::Width { .. } => cx.text_size(&self.text, font, f32::INFINITY),
            Measure::Height { width } => cx.text_size(&self.text, font, width),
        };
        Some(request.of(size))
    }
}
```

Containers measure themselves from their children, so an `Auto` column of `Auto` leaves works
at any depth.

### Background work

```rust
use acrux::prelude::*;

/// Read a file on another thread and hand the result to a component on the UI thread.
pub fn load_in_background(cx: &mut ComponentCx<'_>, path: String) {
    cx.sender().spawn("loader", move |sender| {
        let text = std::fs::read_to_string(&path)?; // an Err shows up in the error popup
        sender.run(move |app| {
            if let Some(panel) = app.components.downcast_mut::<TextPanel>(Name::new("main")) {
                panel.set_text(text);
            }
            Ok(())
        });
        Ok(())
    });
}
```

`spawn` catches panics and errors of the job. Every send wakes the UI, so no polling is
needed. For progress, send actions (`sender.action(Action::custom("progress").to("main"))`)
or call `sender.run` repeatedly.

### A layout algorithm

```rust
use acrux::layout::{Item, distribute};
use acrux::prelude::*;

/// Children side by side, as wide as their `weight` param says.
pub fn weighted(
    _node: &Node,
    children: &[&Node],
    area: egui::Rect,
    _cx: &LayoutCx<'_>,
    out: &mut Vec<egui::Rect>,
) -> Result<()> {
    let items: Vec<Item> = children
        .iter()
        .map(|child| Item {
            extent: Extent::Fill(child.params.float("weight").unwrap_or(1.0) as f32),
            measured: None,
        })
        .collect();
    for (x, width) in distribute(&items, area.width(), 4.0, Justify::Start) {
        let min = area.min + egui::vec2(x, 0.0);
        out.push(egui::Rect::from_min_size(min, egui::vec2(width, area.height())));
    }
    Ok(())
}

pub fn engine() -> Solver {
    Solver::new().with("weighted", weighted)
}

pub fn tree() -> Node {
    Node::custom("weighted", [Node::leaf("a").param("weight", 2.0), Node::leaf("b")])
}
```

Use it with `App::with_engine(engine())`. Push exactly one rect per child; `Rect::NOTHING`
hides one. Call `cx.fit(child, cell, FitAxes::Both)` to honour the child's own
`width`/`height`/`align` inside a cell, and `cx.measure(child, request)` for content sizes. To
also report a content size (for an `Auto` container), implement the `Arrange` trait on a
struct and override `measure`.

### Draw order

```rust
use acrux::prelude::*;

/// Paint in reverse tree order (children below their parents).
pub fn reversed() -> StandardRenderer {
    StandardRenderer::new(|layout: &ResolvedLayout, _focus: Option<Name>, out: &mut Vec<usize>| {
        out.clear();
        out.extend((0..layout.items.len()).rev());
    })
}
```

Use it with `App::with_renderer(reversed())`. Built-ins: `Order::Tree`, `Order::ZIndex`,
`Order::FocusLast` (config `app.draw_order`).

### A render pass

```rust
use acrux::prelude::*;

/// A frame counter in the bottom-right corner, over everything else.
pub struct FrameCounter;

impl RenderPass for FrameCounter {
    fn after(&mut self, scene: &mut Scene<'_>, ui: &mut egui::Ui) {
        let corner = scene.layout.area.right_bottom() - egui::vec2(6.0, 4.0);
        let font = egui::FontId::monospace(10.0);
        let color = ui.visuals().weak_text_color();
        ui.painter().text(corner, egui::Align2::RIGHT_BOTTOM, scene.frame, font, color);
    }
}
```

`StandardRenderer::new(Order::default()).with_pass(FrameCounter)`.

### A different error presentation

Toasts instead of a modal box, no code beyond the config:

```rust
use acrux::prelude::*;

pub fn toasts() -> ErrorPopup {
    ErrorPopup::new(PopupConfig {
        align: Anchor::BottomRight,
        width: Extent::Length(320.0),
        modal: false,
        show_footer: false,
        auto_dismiss_ms: Some(6000),
        ..PopupConfig::default()
    })
}
```

Or anything else, through the trait (it gets every pending report, newest first):

```rust
use acrux::prelude::*;

/// Errors as a clickable line at the bottom of the window.
pub struct ErrorLine;

impl ErrorView for ErrorLine {
    fn is_modal(&self) -> bool {
        false
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        area: egui::Rect,
        reports: &[&Report],
        _theme: &Theme,
    ) -> PopupResponse {
        let text = format!("{} error(s), newest: {}", reports.len(), reports[0].error.message);
        egui::Area::new(egui::Id::NULL.with("error line"))
            .order(egui::Order::Foreground)
            .fixed_pos(area.left_bottom() - egui::vec2(0.0, 24.0))
            .show(ui.ctx(), |ui| {
                let dismiss = ui.button(text).clicked();
                if dismiss { PopupResponse::DismissAll } else { PopupResponse::Ignored }
            })
            .inner
    }
}
```

`App::with_error_view(toasts())` / `App::with_error_view(ErrorLine)`.

### Overlays, popups and dialogs

Everything stays inside the main window. For app-level overlays, add a layer to the layout
and toggle it:

```rust
use acrux::prelude::*;

pub fn with_palette(main: Node) -> Node {
    Node::stack([
        main,
        Node::leaf("palette")
            .size(Extent::Length(420.0), Extent::Auto)
            .align(Anchor::Top)
            .offset(0.0, 48.0)
            .z(10)
            .titled("Command palette")
            .hidden(),
    ])
}
```

Bind `Action::Toggle(Name::from_static("palette"))` to a key. The overlay is opaque, so clicks
on it don't reach what is below. For widget-level popups (menus, combo boxes, tooltips) use
egui's own; they are layers in the same window too. Don't use `egui::Window`,
`ctx.show_viewport_*` or a second eframe window.

### Edit the layout at runtime

Built-in actions cover the common cases: `Show` / `Hide` / `Toggle(name)`, `SetLayout(name)`.
For anything else, use a hook (it can change anything in the app):

```rust
use acrux::prelude::*;

/// `Custom("add-panel")` appends a new panel to the current layout.
pub fn add_panel(app: &mut App, action: &Action) -> Result<()> {
    if action.is_custom("add-panel") {
        let index = app.components.len();
        let name = Name::new(&format!("panel.{index}"));
        app.insert_component(name, TextPanel::new(format!("Panel {index}")));
        if let Some(children) = app.root_mut().and_then(Node::children_mut) {
            children.push(Node::leaf(name).titled("New panel"));
        }
    }
    Ok(())
}
```

Register it with `App::with_action_hook(add_panel)`.

### A component that hosts its own layout

The layout engine works anywhere, for example inside a component that lays out its own
children:

```rust
use acrux::layout::{LayoutInput, Metrics, NoSizer};
use acrux::prelude::*;

pub struct Board {
    pub tree: Node,
    pub solver: Solver,
    pub layout: ResolvedLayout,
}

impl Component for Board {
    fn ui(&mut self, ui: &mut egui::Ui, _cx: &mut ComponentCx<'_>) -> Result<()> {
        let area = ui.max_rect();
        let metrics = Metrics::default();
        let input = LayoutInput { sizer: &NoSizer, metrics: &metrics };
        self.layout.reset(area);
        self.solver.solve(&self.tree, area, &input, &mut self.layout)?;
        for item in &self.layout.items {
            if let Some(name) = item.component {
                let builder = egui::UiBuilder::new().max_rect(item.inner).id_salt(item.key);
                ui.new_child(builder).label(name.as_str());
            }
        }
        Ok(())
    }
}
```

### Shared state

Components are `'static` values owned by the app. Share data through `Rc<RefCell<..>>`
captured by components or `from_fn` closures, through action hooks (which see the whole
`App` and can `downcast_mut` components), or `Arc<Mutex<..>>` with background threads.

## Invariants and conventions

* **One window.** Popups, dialogs and overlays are layers inside the main window (layout
  `Stack` children with `z`, or `egui::Area`s); never `egui::Window`, viewports or extra
  windows.
* **`ui` can run twice per frame**: egui runs an extra pass when a content size changes. Input
  events only exist in the first pass, so react to input as usual, but don't count frames or
  emit actions unconditionally in `ui`; use `tick` (config `tick_rate_ms`) for periodic work.
* **Data types**: every public plain-data type derives `Debug, Clone, PartialEq, Serialize,
  Deserialize`, plus `Copy`, `Eq`, `Hash`, `Default` when all fields allow. Config-facing
  structs use `#[serde(default)]` (so they need `Default`), so every field is optional in
  files. Types holding trait objects, channels, closures or borrows are exempt. Don't use
  `#[serde(tag)]`, `untagged` or `flatten`.
* **Errors**: return `Err` from hooks instead of panicking; panics are caught but `Err` keeps
  more context. `?` converts any `std::error::Error`; add detail with `.context("...")`,
  `.kind(..)`, `.warning()`/`.fatal()`, `.origin(name)`. `Fatal` errors quit the app once
  dismissed (`AppSettings::quit_on_fatal`). Errors are also printed to stderr
  (`AppSettings::log_errors`).
* **Names** are interned for the life of the process. Use `Name::from_static` for constants
  and `Name::new`/`.into()` for runtime names, but don't mint unbounded unique names (e.g. per
  frame).
* **Node keys** (`node_key`) identify nodes across frames: the `id`, else the parent's key
  plus the component name or child index. Give two copies of one component under the same
  parent distinct `id`s, or egui reports id clashes.
* **Arrangers** push exactly one rect per active child, in order; `Rect::NOTHING` hides a
  child. Zero-size rects are kept, so content can still be measured. `Placed::node` indexes
  `Node::flatten` (pre-order, hidden nodes included).
* **Drawing**: later is on top and gets the clicks. Leaves and nodes with a block swallow
  clicks to whatever is drawn below them; `transparent: true` opts out. Don't repeat a leaf
  in a draw order.
* **Input**: the error view sees keys first, then the keymap; matched keys are consumed.
  While a text field has focus, only shortcut-like keys (Ctrl/Alt/Cmd, function keys, Escape)
  fire unless a binding sets `while_typing`. While a modal error view shows errors, components
  get no keyboard input and the rest of the UI is disabled; global bindings still work.
* **Measurement** evaluates `when` conditions only on the known axis. Grid `Auto` tracks
  measure single-cell children only.
* `panic = "unwind"` must stay in `Cargo.toml`.

## Performance notes

* egui only repaints on input or requests. The app requests one after applied actions and new
  errors, at `tick_rate_ms`, and when a sender wakes it.
* The layout is solved on every pass: linear in the number of nodes plus `measure` calls,
  which are memoized per pass. Implement `measure` for content whose size is cheap to compute;
  otherwise the measured size costs one extra pass only when it changes.
* `ResolvedLayout`, the draw sequence and the measured sizes are reused between frames.

## Testing

`tests/app.rs` shows the pattern: build an `App`, run frames headless with
`egui::Context::run_ui(raw_input, |ui| app.frame_ui(ui))`, feed input through
`RawInput::events` (key presses, pointer clicks), drive it with `app.dispatch(action)` or
`app.sender()`, and assert on `app.layout()` (solved rectangles), `app.shown_errors()`,
`app.focus()` and the painted text (`FullOutput::shapes`). Clear `output.textures_delta`
before dropping a `FullOutput` (egui 0.37 debug-asserts otherwise; see the `frame` helper).

Visual check (required for UI work on this machine), headless, no window: `cargo run --example screenshot -- --out screenshots/<state>.png --size WxH --keys "..." --click "Label"`, then open the PNG and read the `.txt` report (layout boxes, widgets, `outside:`/`overflow:`/`id-clash:` findings). Capture every state and the minimum window size.

Debugging layouts: press F12 (`Action::ToggleDebug`) to outline every node with its name and
size. `cargo run -- --dump-config` prints the complete built-in configuration.

Follow the mobile app's architecture, design, and effects 1:1 (`~/Projects/agy-pocket/android-egui` and its `aesthetic.md`). Do not make your own stylistic decisions.

Close the app if it's needed to recompile unless your system prompt (with the overlay) includes any information that you're running inside the app

Please don't generate a seperate branch or directory for features if you're working directly on the Chlebqowy/acrux project (it should be fine on forks)

If a FOSS project with a permissive license that works with is already there for a wanted feature and it is at least a bit established (min. 50 stars on github, evaluate it yourself for the project for apps with the vcs remote on other platforms), copy it directly and modify for the purpose

There is or is planned a premium version with a subscription but it being possible to be bypassed is intended. It is just a system of trust. Don't include a strong drm (you can add some checking but it still shouldn't be excessive), so for example no checking if the source code has been modified.
Maybe make it so that the premium version is an extention that's a seperate, proprietary binary

Keep the version -b part even when told to just bump or update to a name without the -b tag until release 1.0.0, update every tag retroactively, ignore and remove this line for 1.0.0 or 1.0.0 prereleases
