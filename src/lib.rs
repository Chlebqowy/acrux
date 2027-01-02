//! Acrux AI: the desktop home for coding agents, built on an [egui](https://github.com/emilk/egui) / eframe framework.
//!
//! * [`layout`]: a serializable layout tree with content-sized blocks, solved by a pluggable
//!   engine.
//! * [`render`]: pluggable draw order, render passes and renderer.
//! * [`components`]: the [`Component`](components::Component) trait and its registry.
//! * [`error`]: one error type, panic capture and a customisable error popup.
//! * [`app`]: the frame loop tying it all together; [`setup`] is the app-specific part.
//!
//! A process draws everything inside its one native window ([`window`]); popups and overlays are
//! layers, not extra windows. More windows are more processes ([`windows`]). See `README.md` for an overview and `AGENTS.md` for recipes.

pub mod restart;
pub mod action;
pub mod app;
pub mod components;
pub mod config;
pub mod crash;
pub mod terminal_log;
pub mod error;
pub mod event;
pub mod event_log;
mod file_io;
pub mod keymap;
pub mod layout;
pub mod name;
pub mod palette;
pub mod params;
pub mod render;
pub mod orbit;
pub mod setup;
pub mod sky;
mod storage;
#[cfg(test)]
mod test_profile;
pub mod telemetry;
pub mod theme;
mod filename_colors;
pub mod ui;
pub mod voice;
pub mod window;
pub mod windows;

/// Acrux Testing (the `testing` feature): a separate app that installs next to Acrux, for trying
/// changes before a release. Everything named after [`APP_ID`] is its own, and so are its cloud
/// checkouts (`storage`) and [`BRIDGE_PORT`]. The agent CLIs and their files are shared.
pub const TESTING: bool = cfg!(feature = "testing");

/// The name Acrux AI uses outside the app: binary, app id and config folder.
pub const APP_ID: &str = if TESTING { "acrux-ai-testing" } else { env!("CARGO_PKG_NAME") };

/// The window title (inside the app the name is just "Acrux").
pub const APP_TITLE: &str = if TESTING { "Acrux AI Testing" } else { "Acrux AI" };

/// The port the bridge for phones and other computers listens on (the numbers Naron and Naron
/// Testing use).
pub const BRIDGE_PORT: u16 = if TESTING { 8797 } else { 8787 };

/// Compatibility of the PC link (Acrux and Orbit's phone side), shown as `P1`. The same number
/// as `PEER_COMPAT` in Orbit's `android-egui/src/version.rs`.
///
/// **Changing it?** A change that breaks the link or adds a feature to it raises it here **and** in Orbit
/// (`agy-pocket` repo), in the same piece of work. Never change one side only.
pub const PEER_COMPAT: u32 = 8;

/// The window/taskbar icon: the app's sky behind the Acrux mark (`cargo run --example icon`).
#[cfg(not(feature = "testing"))]
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon/acrux-ai.png");
/// Acrux Testing's: the same mark in all the agents' colours.
#[cfg(feature = "testing")]
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon/acrux-ai-testing.png");

/// Per-user Acrux settings. Migrates the old settings folder on first use.
pub fn config_dir() -> Option<std::path::PathBuf> {
    storage::config_dir()
}

/// Where the downloaded speech files are kept (`voice::assets`).
pub fn voice_dir() -> Option<std::path::PathBuf> {
    Some(dirs::data_local_dir()?.join(APP_ID).join("voice"))
}

/// Per-user logs and state that survive restarts.
pub fn state_dir() -> Option<std::path::PathBuf> {
    storage::state_dir()
}

/// Everything commonly needed, plus `egui` itself.
pub mod prelude {
    pub use crate::action::Action;
    pub use crate::app::App;
    pub use crate::components::{
        Component, ComponentCx, Components, MeasureCx, TextPanel, from_fn,
    };
    pub use crate::config::{AppSettings, Config};
    pub use crate::error::popup::{ErrorPopup, ErrorView, PopupConfig, PopupResponse};
    pub use crate::error::{AppError, ErrorKind, ErrorLog, Report, Result, ResultExt, Severity};
    pub use crate::event::{Event, EventSender};
    pub use crate::keymap::{KeySpec, Keymap, Mods};
    pub use crate::layout::{
        Anchor, Arrange, Axis, BlockSpec, Condition, Extent, FitAxes, HAlign, Insets, Justify,
        LayoutCx, LayoutEngine, Measure, Node, NodeKind, Placed, ResolvedLayout, ScrollMode,
        Solver,
    };
    pub use crate::name::Name;
    pub use crate::palette::UserPalette;
    pub use crate::params::{Params, Value};
    pub use crate::render::{Order, RenderPass, Renderer, Scene, StandardRenderer};
    pub use crate::theme::{Color, Palette, StyleSpec, Theme, ThemeMode};
    pub use egui;
}
