//! The animated background ("sky") painted behind every panel.
//!
//! STUB: the real painter is being written separately; see `paint` for the contract.

use egui::{Color32, Painter, Rect};

/// Which agent world is shown (each engine has its own planet style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum World {
    #[default]
    Agy,
    Claude,
    Codex,
    Local,
}

/// Colours for one engine in one theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyPalette {
    /// Dark theme (stars, glow) or light theme (pastel dust, soft shadows).
    pub dark: bool,
    /// Three-hue background mesh: left / centre / right hue.
    pub mesh: [Color32; 3],
    /// Hand-authored engine ramp, four close-hue stops (planet, rings, ribbons, glow).
    pub ramp: [Color32; 4],
    /// Star / dust colour.
    pub ink: Color32,
}

/// Paint the sky into `rect`.
///
/// * `stage`: the main content area (the stream); the planet sits in its upper right.
/// * `clock`: animation time in seconds. The caller only advances it while the agent works,
///   so an idle sky is a still frame.
/// * `busy`: 0.0 = idle, 1.0 = working (eased by the caller).
pub fn paint(painter: &Painter, rect: Rect, stage: Rect, pal: &SkyPalette, world: World, clock: f64, busy: f32) {
    let _ = (stage, world, clock, busy);
    painter.rect_filled(rect, 0.0, pal.mesh[1]);
}

/// Demo palettes used until the theme module provides real ones (and by screenshots).
pub fn demo_palette(world: World, dark: bool) -> SkyPalette {
    let h = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    let (mesh_d, mesh_l, ramp) = match world {
        World::Agy => ([0x0c1a3e, 0x07303f, 0x221358], [0xddf1fb, 0xe6e7ff, 0xf1e3fb], [0x7fe3ff, 0x36bdd8, 0x3f8cff, 0x6b6bff]),
        World::Claude => ([0x2c0f33, 0x3d1024, 0x1d1346], [0xffeedd, 0xffe3ea, 0xf1e4fb], [0xffd08a, 0xf0a35e, 0xef7a6b, 0xe0609a]),
        World::Codex => ([0x261044, 0x3e0f35, 0x1b1036], [0xf1e3ff, 0xffe3f2, 0xffe6e8], [0xf0b3ff, 0xc084fc, 0xe879c9, 0xff8fb1]),
        World::Local => ([0x062c2a, 0x08263f, 0x10204a], [0xdcf6ec, 0xdef0fb, 0xe8e9ff], [0xa7f3d0, 0x34d399, 0x22c1c3, 0x3aa0d8]),
    };
    let mesh = if dark { mesh_d } else { mesh_l };
    SkyPalette {
        dark,
        mesh: mesh.map(h),
        ramp: ramp.map(h),
        ink: if dark { Color32::from_rgb(0xf4, 0xf7, 0xff) } else { Color32::from_rgb(0x4a, 0x4f, 0x7a) },
    }
}
