//! [`Config`]: everything that can be set from a file. Every field is optional in the file;
//! missing ones take their defaults. `cargo run -- --dump-config` prints a complete example.
//!
//! The format is RON (Rusty Object Notation), which mirrors the Rust types 1:1: structs are
//! `(field: value)`, enum variants are written by name (`Fill(1.0)`, `Split(axis: Horizontal,
//! children: [...])`), `Option`s can be written without `Some(...)`. To use JSON or TOML
//! instead, swap the two functions at the bottom of this file.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::popup::PopupConfig;
use crate::error::{AppError, ErrorKind, Result, ResultExt};
use crate::keymap::Keymap;
use crate::layout::Node;
use crate::name::Name;
use crate::render::Order;
use crate::theme::Theme;
use crate::window::WindowConfig;

/// App behaviour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Call every component's `tick` this often (milliseconds), waking the app for it; `0`
    /// disables ticks (purely input/event driven).
    pub tick_rate_ms: u64,
    /// Name of the layout shown at startup (a key of `Config::layouts`).
    pub start_layout: Name,
    /// Painting sequence of the default renderer.
    pub draw_order: Order,
    /// Clicking a focusable component focuses it.
    pub mouse_focus: bool,
    /// Start with the layout debug overlay on.
    pub debug: bool,
    /// How many error reports to keep.
    pub error_capacity: usize,
    /// Quit when a `Fatal` error is dismissed.
    pub quit_on_fatal: bool,
    /// Also print every new error to stderr.
    pub log_errors: bool,
    /// Save the current layout, focus and component state (`Component::save`) on exit and
    /// restore them on start (eframe's storage).
    pub persist: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            tick_rate_ms: 0,
            start_layout: Name::from_static("main"),
            draw_order: Order::default(),
            mouse_focus: true,
            debug: false,
            error_capacity: 256,
            quit_on_fatal: true,
            log_errors: true,
            persist: false,
        }
    }
}

/// The whole configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub app: AppSettings,
    pub window: WindowConfig,
    /// Replaces the default bindings when present.
    pub keymap: Keymap,
    /// Overrides only, merged over the default theme and the user's palette (list just the
    /// styles you change). Empty by default: a full theme here would hide the palette.
    pub theme: Theme,
    pub popup: PopupConfig,
    /// Named layout trees. `app.start_layout` picks the first one shown; `Action::SetLayout`
    /// switches between them.
    pub layouts: BTreeMap<Name, Node>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            app: AppSettings::default(),
            window: WindowConfig::default(),
            keymap: Keymap::default(),
            theme: Theme::empty(),
            popup: PopupConfig::default(),
            layouts: BTreeMap::new(),
        }
    }
}

impl Config {
    /// Read a config file.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading {}", path.display()))
            .kind(ErrorKind::Config)?;
        Self::parse(&text).map_err(|error| error.context(format!("parsing {}", path.display())))
    }

    /// Write this config to a file.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        std::fs::write(path, self.to_text()?)
            .with_context(|| format!("writing {}", path.display()))
            .kind(ErrorKind::Config)
    }

    /// Parse config text.
    pub fn parse(text: &str) -> Result<Self> {
        ron_options().from_str(text).map_err(|error| AppError::from(error).kind(ErrorKind::Config))
    }

    /// Serialize to config text.
    pub fn to_text(&self) -> Result<String> {
        ron_options()
            .to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|error| AppError::from(error).kind(ErrorKind::Config))
    }
}

/// `Option`s may be written without `Some(...)`; deep layout trees are allowed.
fn ron_options() -> ron::Options {
    ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .with_recursion_limit(1024)
}
