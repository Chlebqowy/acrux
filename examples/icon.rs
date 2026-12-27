//! Renders the Acrux AI app icon: the app's own sky (`sky::paint`, idle, default Acrux colours)
//! with the Acrux mark on top, clipped to a rounded square. Offscreen (wgpu), no window.
//!
//! ```sh
//! cargo run --example icon     # writes assets/icon/acrux-ai{,-<engine>,-testing}.png (256 px) and acrux-ai{,-testing}.ico
//! ```
//!
//! `acrux-ai-nord.png` is drawn from `acrux-ai-nord.svg` instead.
//!
//! The window icon (`APP_ICON_PNG`) and the .exe icon (`build.rs`) use these files, so rerun
//! this after changing the sky, the mark or the default colours, and commit the results.

// egui_kittest needs `accesskit`, which Android builds don't have (see Cargo.toml).
#[cfg(not(target_os = "android"))]
#[path = "icon/headless.rs"]
mod headless;

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    headless::main()
}

#[cfg(target_os = "android")]
fn main() {
    eprintln!("the icon is rendered on a desktop");
}
