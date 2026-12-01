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

// egui_kittest needs `accesskit`, which Android builds don't have (see Cargo.toml).
#[cfg(not(target_os = "android"))]
#[path = "screenshot/headless.rs"]
mod headless;

#[cfg(not(target_os = "android"))]
fn main() -> std::process::ExitCode {
    headless::main()
}

#[cfg(target_os = "android")]
fn main() {
    eprintln!("screenshots need a desktop; on Android use the preview app (android/build.sh)");
}
