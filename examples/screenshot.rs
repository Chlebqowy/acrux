//! Headless screenshots for visual checks: builds the app exactly like `main.rs` (setup,
//! config, the user's palette), runs it in egui_kittest's offscreen wgpu renderer (no window
//! opens), replays input steps, and writes a PNG plus a `.txt` report next to it.
//!
//! ```text
//! cargo run --example screenshot -- --out screenshots/main.png
//! cargo run --example screenshot -- --out screenshots/grid-small.png --size 480x360 --keys 2
//! cargo run --example screenshot -- --out screenshots/error.png --keys e --config my.ron
//! cargo run --example screenshot -- --out screenshots/warning.png --click "Show a warning"
//! ```
//!
//! Input steps run in the order given, and the app runs until it settles after each one:
//! `--keys "k1 k2"` (keymap syntax: `f6`, `shift+f6`, `cmd+s`, `e`), `--click <label>` (a
//! widget by its visible label: exact match, else the first label containing it),
//! `--click-at X,Y` (points), `--hover <label>`, `--hover-at X,Y`, `--type <text>` (into the
//! focused text field). `--frames N` runs exactly N frames after the last step instead (with
//! `--step-dt S` seconds per frame, default 0.25) to catch an animation mid-way, e.g. the
//! colour fade: `--keys ctrl+t --frames 2 --step-dt 0.05`.
//!
//! The `.txt` report lists the solved layout (every node's box), every labelled widget
//! AccessKit sees (role, label, rect) and the errors on screen. Printed findings:
//! * `outside:` a widget not fully inside the window (it is cut off),
//! * `overflow:` a widget sticking out of its layout box (expected inside scrolling panels,
//!   which are marked),
//! * `id-clash:` egui painted its "Double use of ... ID" warning.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Shape, Vec2, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use acrux::prelude::*;
use acrux::setup;

const HELP: &str = "\
usage: screenshot --out <file.png> [--size WxH] [--scale F] [--config <file.ron>]
                  [--palette <theme.toml> | --no-palette]
                  [--keys \"k1 k2 ...\"] [--click <label>] [--click-at X,Y]
                  [--hover <label>] [--hover-at X,Y] [--type <text>]   (steps run in order)
                  [--frames N] [--step-dt S]   (stop N frames after the last step)";

/// Points of slack before a widget counts as sticking out.
const SLACK: f32 = 0.5;

enum Step {
    Key(KeySpec),
    Click(String),
    ClickAt(Pos2),
    Hover(String),
    HoverAt(Pos2),
    Type(String),
}

struct Args {
    out: PathBuf,
    size: Option<Vec2>,
    scale: f32,
    steps: Vec<Step>,
    config: Option<PathBuf>,
    palette: Option<PathBuf>,
    no_palette: bool,
    frames: Option<usize>,
    step_dt: f32,
}

fn main() -> ExitCode {
    match parse_args().and_then(|args| run(&args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}\n\n{HELP}");
            ExitCode::FAILURE
        }
    }
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        out: PathBuf::new(),
        size: None,
        scale: 1.0,
        steps: Vec::new(),
        config: None,
        palette: None,
        no_palette: false,
        frames: None,
        step_dt: 0.25,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--out" => args.out = PathBuf::from(value()?),
            "--size" => {
                let text = value()?;
                let (w, h) = text.split_once('x').ok_or("size must look like 960x640")?;
                let w: f32 = w.parse().map_err(|_| format!("bad width `{w}`"))?;
                let h: f32 = h.parse().map_err(|_| format!("bad height `{h}`"))?;
                args.size = Some(vec2(w, h));
            }
            "--scale" => {
                let text = value()?;
                args.scale = text.parse().map_err(|_| format!("bad scale `{text}`"))?;
            }
            "--keys" => {
                for spec in value()?.split_whitespace() {
                    let key = KeySpec::parse(spec).map_err(|e| e.to_string())?;
                    args.steps.push(Step::Key(key));
                }
            }
            "--click" => args.steps.push(Step::Click(value()?)),
            "--click-at" => args.steps.push(Step::ClickAt(parse_pos(&value()?)?)),
            "--hover" => args.steps.push(Step::Hover(value()?)),
            "--hover-at" => args.steps.push(Step::HoverAt(parse_pos(&value()?)?)),
            "--type" => args.steps.push(Step::Type(value()?)),
            "--config" => args.config = Some(PathBuf::from(value()?)),
            "--palette" => args.palette = Some(PathBuf::from(value()?)),
            "--no-palette" => args.no_palette = true,
            "--frames" => {
                let text = value()?;
                args.frames = Some(text.parse().map_err(|_| format!("bad frame count `{text}`"))?);
            }
            "--step-dt" => {
                let text = value()?;
                args.step_dt = text.parse().map_err(|_| format!("bad step `{text}`"))?;
            }
            "-h" | "--help" => return Err("help".into()),
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if args.out.as_os_str().is_empty() {
        return Err("--out is required".into());
    }
    Ok(args)
}

fn parse_pos(text: &str) -> Result<Pos2, String> {
    let (x, y) = text.split_once(',').ok_or("a position looks like 120,80")?;
    let x = x.trim().parse().map_err(|_| format!("bad x `{x}`"))?;
    let y = y.trim().parse().map_err(|_| format!("bad y `{y}`"))?;
    Ok(pos2(x, y))
}

fn run(args: &Args) -> Result<(), String> {
    let mut config = match &args.config {
        Some(path) => Config::load(path).map_err(|e| e.to_string())?,
        None => setup::config(),
    };
    let size =
        args.size.or(config.window.size.map(|[w, h]| vec2(w, h))).unwrap_or(vec2(960.0, 640.0));

    // The same steps as `main.rs`, so the capture shows what the real window shows.
    let mut palette_line = "off (--no-palette)".to_owned();
    let mut visuals = None;
    let mut palette_error = None;
    if !args.no_palette {
        let (palette, problem) = match &args.palette {
            Some(path) => UserPalette::load(path),
            None => UserPalette::load_user(env!("CARGO_PKG_NAME")),
        };
        palette_line = match &palette.source {
            Some(path) => path.display().to_string(),
            None => "compiled-in fallback (no theme.toml)".to_owned(),
        };
        config.theme = palette.under(&config.theme);
        visuals = Some(palette.visuals());
        palette_error = problem;
    }
    let mut app = setup::build(config);
    if let Some(visuals) = visuals {
        app = app.with_visuals(visuals);
    }
    if let Some(error) = palette_error {
        app.report(error);
    }

    // `build_eframe` drives the app through `eframe::App` (`App::start`, then `App::ui` on the
    // bare window), like `window::run` does. Missing glyphs render as boxes, as they would in
    // the real window, instead of panicking.
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(args.scale)
        .with_os(egui::os::OperatingSystem::Windows)
        .with_max_steps(16)
        .with_step_dt(args.step_dt)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .with_render_cursor(false)
        .wgpu()
        .build_eframe(|cc| app.start(cc));
    harness.run_ok();

    for (i, step) in args.steps.iter().enumerate() {
        match step {
            Step::Key(spec) => harness.key_press_modifiers(modifiers(spec.mods), spec.key),
            Step::Click(label) => find(&harness, label)?.click(),
            Step::Hover(label) => find(&harness, label)?.hover(),
            Step::ClickAt(pos) => {
                let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
                harness.event(Event::PointerMoved(*pos));
                harness.event(Event::PointerButton { pos: *pos, button, pressed: true, modifiers });
                harness.event(Event::PointerButton {
                    pos: *pos,
                    button,
                    pressed: false,
                    modifiers,
                });
            }
            Step::HoverAt(pos) => harness.hover_at(*pos),
            Step::Type(text) => harness.event(Event::Text(text.clone())),
        }
        match args.frames {
            Some(n) if i + 1 == args.steps.len() => harness.run_steps(n),
            _ => _ = harness.run_ok(),
        }
    }

    let image = harness.render()?;
    if let Some(dir) = args.out.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    }
    image.save(&args.out).map_err(|e| format!("writing {}: {e}", args.out.display()))?;

    let (report, findings) = report(&harness, size, args.scale, &palette_line);
    let txt = args.out.with_extension("txt");
    std::fs::write(&txt, report).map_err(|e| format!("writing {}: {e}", txt.display()))?;
    println!(
        "wrote {} ({}x{} px) and {}",
        args.out.display(),
        image.width(),
        image.height(),
        file_name(&txt)
    );
    for finding in &findings {
        println!("{finding}");
    }
    Ok(())
}

/// Keymap modifiers as egui reports them on Windows (`cmd` is Ctrl there).
fn modifiers(mods: Mods) -> Modifiers {
    let ctrl = mods.ctrl || mods.cmd;
    Modifiers { alt: mods.alt, ctrl, shift: mods.shift, mac_cmd: false, command: ctrl }
}

fn find<'h>(
    harness: &'h Harness<'_, App>,
    label: &'h str,
) -> Result<egui_kittest::Node<'h>, String> {
    if let Some(node) = harness.query_all_by_label(label).next() {
        return Ok(node);
    }
    if let Some(node) = harness.query_all_by_label_contains(label).next() {
        return Ok(node);
    }
    let labels: Vec<String> = widgets(harness).into_iter().map(|w| w.label).take(40).collect();
    Err(format!("no widget labelled {label:?}; labels on screen: {labels:?}"))
}

struct Widget {
    role: String,
    label: String,
    rect: Rect,
    focused: bool,
}

/// Every AccessKit node with a label or value, in tree order.
fn widgets(harness: &Harness<'_, App>) -> Vec<Widget> {
    let mut out = Vec::new();
    for node in harness.root().children_recursive() {
        let access = node.accesskit_node();
        let Some(label) = access.label().or_else(|| access.value()) else { continue };
        // Text runs repeat their parent label line by line.
        let text_run = access.role() == egui::accesskit::Role::TextRun;
        if text_run || label.trim().is_empty() || access.bounding_box().is_none() {
            continue;
        }
        out.push(Widget {
            role: format!("{:?}", access.role()),
            label,
            rect: node.rect(),
            focused: access.is_focused(),
        });
    }
    out
}

fn report(
    harness: &Harness<'_, App>,
    size: Vec2,
    scale: f32,
    palette: &str,
) -> (String, Vec<String>) {
    let app = harness.state();
    let window = Rect::from_min_size(Pos2::ZERO, size);
    let layout = app.layout();
    let mut text = String::new();
    let mut findings = Vec::new();
    let name = |item: &Placed| {
        item.id.or(item.component).map_or_else(|| format!("#{}", item.node), |n| n.to_string())
    };

    let _ = writeln!(text, "window {}x{} pt, scale {scale}", size.x, size.y);
    let focus = app.focus().map_or_else(|| "none".to_owned(), |f| f.to_string());
    let _ = writeln!(
        text,
        "layout {:?}, focus {focus}, debug overlay {}",
        app.current.as_str(),
        app.is_debug()
    );
    let _ = writeln!(text, "palette {palette}");

    let errors = app.shown_errors();
    let _ = writeln!(text, "\nerrors on screen: {}", errors.len());
    for report in &errors {
        let _ = writeln!(text, "  [{:?}] {}", report.error.severity, report.error.message);
    }

    let _ = writeln!(text, "\nlayout nodes (x y w h in points; * = scrolls):");
    for item in &layout.items {
        let a = item.area;
        let scroll = if item.scroll.any() { " *" } else { "" };
        let indent = "  ".repeat(usize::from(item.depth) + 1);
        let _ = writeln!(
            text,
            "{indent}{:<24} {:>6.0} {:>6.0} {:>6.0} {:>6.0}{scroll}",
            name(item),
            a.min.x,
            a.min.y,
            a.width(),
            a.height()
        );
    }

    let widgets = widgets(harness);
    let _ = writeln!(text, "\nwidgets (AccessKit; x y w h; > = focused):");
    for widget in &widgets {
        let r = widget.rect;
        let mark = if widget.focused { ">" } else { " " };
        let _ = writeln!(
            text,
            " {mark}{:<12} {:>6.0} {:>6.0} {:>6.0} {:>6.0}  {}",
            widget.role,
            r.min.x,
            r.min.y,
            r.width(),
            r.height(),
            short(&widget.label)
        );
        if !window.expand(SLACK).contains_rect(r) {
            findings.push(format!(
                "outside: {} {:?} at {}",
                widget.role,
                short(&widget.label),
                fmt_rect(r)
            ));
            continue;
        }
        // Widgets on another egui layer (the error popup, menus, tooltips) aren't inside any
        // layout box.
        let corner = r.min + vec2(1.0, 1.0);
        let layer = harness.ctx.layer_id_at(corner);
        if layer.is_some_and(|layer| layer.order != egui::Order::Background) {
            continue;
        }
        // The topmost drawn leaf under the widget's top-left corner (the one it belongs to).
        let leaf = app
            .drawn()
            .iter()
            .rev()
            .filter(|drawn| drawn.rect.contains(corner))
            .filter_map(|drawn| layout.get(drawn.index))
            .find(|item| item.component.is_some());
        if let Some(leaf) = leaf
            && !leaf.inner.expand(SLACK).contains_rect(r)
        {
            let scrolls = leaf.scroll.any() || leaf.scroller.is_some();
            let note = if scrolls { " (scrolling panel)" } else { "" };
            findings.push(format!(
                "overflow: {} {:?} at {} leaves {} {}{note}",
                widget.role,
                short(&widget.label),
                fmt_rect(r),
                name(leaf),
                fmt_rect(leaf.inner)
            ));
        }
    }

    for line in painted_texts(harness).into_iter().filter(|t| t.contains("Double use of")) {
        findings.push(format!("id-clash: {line}"));
    }

    let _ = writeln!(text, "\nfindings: {}", findings.len());
    for finding in &findings {
        let _ = writeln!(text, "  {finding}");
    }
    (text, findings)
}

fn painted_texts(harness: &Harness<'_, App>) -> Vec<String> {
    fn walk(shape: &Shape, out: &mut Vec<String>) {
        match shape {
            Shape::Text(text) => out.push(text.galley.text().to_owned()),
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &harness.output().shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

fn short(label: &str) -> String {
    let line = label.lines().next().unwrap_or_default();
    let mut short: String = line.chars().take(60).collect();
    if short.len() < label.len() {
        short.push('…');
    }
    short
}

fn fmt_rect(r: Rect) -> String {
    format!("[{:.0},{:.0} {:.0}x{:.0}]", r.min.x, r.min.y, r.width(), r.height())
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into())
}
