//! Sol: components, layouts, keymap and the background pass.
//!
//! SKELETON: the real shell (tabs, deck, status) replaces the placeholders below. The sky and
//! usage view can already be previewed headlessly:
//!
//! ```text
//! SOL_SKY_WORLD=claude SOL_SKY_DARK=1 SOL_SKY_BUSY=1 SOL_SKY_CLOCK=12.5 \
//!     cargo run --example screenshot -- --out screenshots/sky.png --size 1600x1000
//! SOL_VIEW=usage cargo run --example screenshot -- --out screenshots/usage.png --size 1600x1000
//! ```

use std::collections::BTreeMap;

use crate::prelude::*;
use crate::sky::{self, World};
use crate::telemetry::{Telemetry, TelemetryColors};

pub fn config() -> Config {
    let mut config = Config { layouts: layouts(), keymap: keymap(), ..Config::default() };
    config.window.title = "Sol".to_owned();
    config.window.size = Some([1440.0, 900.0]);
    config.window.min_size = Some([720.0, 480.0]);
    config
}

pub fn build(config: Config) -> App {
    let renderer = StandardRenderer::new(Order::default()).with_pass(SkyPass::from_env());
    let mut app = App::new(config).with_components(components()).with_renderer(renderer);
    for (name, root) in layouts() {
        app.layouts.entry(name).or_insert(root);
    }
    app
}

pub fn keymap() -> Keymap {
    Keymap::default()
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Paints the sky behind every node, using env overrides until the theme is wired in.
pub struct SkyPass {
    world: World,
    dark: bool,
    busy: f32,
    clock: f64,
}

impl SkyPass {
    pub fn from_env() -> Self {
        let world = match env("SOL_SKY_WORLD").as_deref() {
            Some("claude") => World::Claude,
            Some("codex") => World::Codex,
            Some("local") => World::Local,
            _ => World::Agy,
        };
        Self {
            world,
            dark: env("SOL_SKY_DARK").map(|v| v != "0").unwrap_or(true),
            busy: env("SOL_SKY_BUSY").and_then(|v| v.parse().ok()).unwrap_or(0.0),
            clock: env("SOL_SKY_CLOCK").and_then(|v| v.parse().ok()).unwrap_or(0.0),
        }
    }
}

impl RenderPass for SkyPass {
    fn before(&mut self, scene: &mut Scene<'_>, ui: &mut egui::Ui) {
        let rect = scene.layout.area;
        let stage = scene
            .layout
            .items
            .iter()
            .find(|item| item.component == Some(Name::from_static("body")))
            .map(|item| item.inner)
            .unwrap_or(rect);
        let pal = sky::demo_palette(self.world, self.dark);
        // Animate in real time only while busy (env SOL_SKY_BUSY > 0 and no fixed clock).
        let clock = if self.busy > 0.0 && env("SOL_SKY_CLOCK").is_none() {
            ui.ctx().request_repaint();
            scene.time
        } else {
            self.clock
        };
        sky::paint(ui.painter(), rect, stage, &pal, self.world, clock, self.busy);
    }
}

pub fn components() -> Components {
    let usage = env("SOL_VIEW").as_deref() == Some("usage");
    let mut telemetry: Option<Telemetry> = None;
    Components::new().with(
        "body",
        from_fn(move |ui, _cx| {
            if usage {
                let t = telemetry.get_or_insert_with(|| Telemetry::new(ui.ctx()));
                let colors = TelemetryColors {
                    series: vec![
                        egui::Color32::from_rgb(0x36, 0xbd, 0xd8),
                        egui::Color32::from_rgb(0xf0, 0xa3, 0x5e),
                        egui::Color32::from_rgb(0xc0, 0x84, 0xfc),
                        egui::Color32::from_rgb(0x34, 0xd3, 0x99),
                        egui::Color32::from_rgb(0xef, 0x7a, 0x6b),
                        egui::Color32::from_rgb(0x3f, 0x8c, 0xff),
                    ],
                    neutral: egui::Color32::from_rgb(0x99, 0x9e, 0xab),
                    warning: egui::Color32::from_rgb(0xbe, 0x9a, 0x2a),
                    critical: egui::Color32::from_rgb(0xed, 0x76, 0x65),
                };
                t.ui(ui, &colors);
            }
            Ok(())
        }),
    )
}

pub fn layouts() -> BTreeMap<Name, Node> {
    let main = Node::column([
        Node::empty().height(Extent::Length(36.0)),
        Node::leaf("body").margin(Insets::all(12.0)),
        Node::empty().height(Extent::Length(26.0)),
    ]);
    BTreeMap::from([(Name::from_static("main"), main)])
}
