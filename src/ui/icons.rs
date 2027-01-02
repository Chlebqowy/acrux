//! Orbit's icon set, copied from `agy-pocket/android-egui/src/icons.rs` with its SVGs
//! (`assets/icons/`: 24-unit viewBox, 1.75 stroke, round caps). Each icon is rasterised by resvg
//! as a white mask at the exact physical pixel size, cached per (icon, size) and tinted when
//! drawn, so icons stay crisp at any zoom and take any colour.
//!
//! `paint_icon(painter, Icon::Settings, center, 16.0, t.text)`; `Icon::agent(backend)` is the
//! agent's own icon. [`paint_acrux_mark`] is Acrux's brand mark (a sun), drawn with meshes so it
//! follows the live ramp.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{Color32, Painter, Pos2, Rect, Response, Sense, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};

use super::paint::{Gradient, fade, gradient_circle};
use super::style::Tokens;
use crate::orbit::backend::BackendKind;

macro_rules! icons {
    ($($(#[$doc:meta])* $variant:ident => $file:literal, $size:literal;)*) => {
        /// Every icon of `Icons.tsx`, named like its web component (`MenuIcon` -> `Icon::Menu`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($(#[$doc])* $variant,)*
        }

        impl Icon {
            pub const ALL: &'static [Icon] = &[$(Icon::$variant,)*];

            /// The web component's name (`"MenuIcon"`).
            pub fn web_name(self) -> &'static str {
                match self { $(Icon::$variant => concat!(stringify!($variant), "Icon"),)* }
            }

            /// The SVG source (white strokes/fills).
            pub fn svg(self) -> &'static str {
                match self { $(Icon::$variant => include_str!(concat!("../../assets/icons/", $file, ".svg")),)* }
            }

            /// The web component's default `size` prop in px.
            pub fn default_size(self) -> f32 {
                match self { $(Icon::$variant => $size as f32,)* }
            }
        }
    };
}

icons! {
    /// `MenuIcon`: three lines.
    Menu => "menu", 18;
    Close => "close", 18;
    /// `SendIcon`: arrow right.
    Send => "send", 18;
    /// `StopIcon`: filled rounded square.
    Stop => "stop", 16;
    Plus => "plus", 18;
    /// `TerminalIcon`: `>_` prompt.
    Terminal => "terminal", 16;
    /// `ChatIcon`: speech bubble (Chat tab).
    Chat => "chat", 16;
    Phone => "phone", 16;
    Laptop => "laptop", 16;
    Settings => "settings", 18;
    ChevronDown => "chevron-down", 16;
    ChevronRight => "chevron-right", 16;
    Check => "check", 14;
    Alert => "alert", 16;
    Wrench => "wrench", 14;
    Copy => "copy", 14;
    Refresh => "refresh", 16;
    Slash => "slash", 16;
    Folder => "folder", 15;
    Shield => "shield", 16;
    File => "file", 14;
    Pencil => "pencil", 14;
    Pin => "pin", 14;
    Search => "search", 14;
    Globe => "globe", 14;
    /// Acrux: the star spirit.
    Star => "star", 16;
    /// `SparkIcon`: Claude's agent icon.
    Spark => "spark", 14;
    /// `OrbitIcon`: Antigravity's agent icon (planet + ring + moon).
    Orbit => "orbit", 14;
    /// `CodexIcon`: Codex's agent icon (hexagon + chevrons).
    Codex => "codex", 14;
    /// `CpuIcon`: Local LLM's agent icon.
    Cpu => "cpu", 14;
    Bolt => "bolt", 14;
    Clock => "clock", 12;
    Sun => "sun", 14;
    Moon => "moon", 14;
    Branch => "branch", 14;
    Palette => "palette", 14;
    Trash => "trash", 16;
    Eye => "eye", 16;
    EyeOff => "eye-off", 16;
    /// `CodeIcon`: code brackets (Editor tab).
    Code => "code", 16;
    /// `ShellIcon`: prompt in a window (Shell tab).
    Shell => "shell", 16;
    /// Arrow leaving a box (open in another app).
    External => "external", 16;
    /// Picture frame (attach and show images).
    Image => "image", 16;
    Mic => "mic", 18;
    Speaker => "speaker", 18;
    SpeakerOff => "speaker-off", 18;
    /// Envelope (the letter).
    Mail => "mail", 16;
    /// Acrux: a panel with a side column (show / hide the sidebar).
    Sidebar => "sidebar", 16;
    /// Acrux: bars on a baseline (the usage view).
    Chart => "chart", 16;
}

impl Icon {
    /// `AgentIcon` (`agents.tsx`): agy = Orbit, Claude = Spark, Codex = Codex, Local = Cpu.
    pub fn agent(backend: BackendKind) -> Icon {
        match backend {
            BackendKind::Agy => Icon::Orbit,
            BackendKind::Claude => Icon::Spark,
            BackendKind::Codex => Icon::Codex,
            BackendKind::Kimi => Icon::Moon,
            BackendKind::Local => Icon::Cpu,
        }
    }
}

/// Rasterises `icon` to a `px` x `px` white mask (premultiplied RGBA).
pub fn rasterize(icon: Icon, px: u32) -> egui::ColorImage {
    rasterize_svg(icon.svg(), px)
}

/// Rasterises a bundled square SVG to `px` x `px` (premultiplied RGBA).
pub(super) fn rasterize_svg(svg: &str, px: u32) -> egui::ColorImage {
    let px = px.max(1);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px).expect("non-zero pixmap");
    match resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()) {
        Ok(tree) => {
            let s = px as f32 / tree.size().width();
            resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(s, s), &mut pixmap.as_mut());
        }
        Err(e) => eprintln!("bundled SVG: {e}"),
    }
    egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pixmap.data())
}

#[derive(Clone, Default)]
struct Cache(Arc<Mutex<HashMap<(Icon, u32), TextureHandle>>>);

/// The cached mask texture of `icon` at `px` physical pixels.
fn texture(ctx: &egui::Context, icon: Icon, px: u32) -> TextureHandle {
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(egui::Id::unique("acrux-icon-cache")).clone());
    let mut map = cache.0.lock().unwrap_or_else(|e| e.into_inner());
    map.entry((icon, px))
        .or_insert_with(|| ctx.load_texture(format!("icon-{}-{px}", icon.web_name()), rasterize(icon, px), TextureOptions::LINEAR))
        .clone()
}

/// Paints `icon` centred on `center`, `size` points square (the web's `size` prop), in `colour`.
/// Snapped to the physical pixel grid so 1:1 texels stay crisp.
pub fn paint_icon(painter: &Painter, icon: Icon, center: Pos2, size: f32, colour: Color32) {
    if size <= 0.0 || colour.a() == 0 {
        return;
    }
    let ppp = painter.pixels_per_point();
    let px = (size * ppp).round().max(1.0) as u32;
    let tex = texture(painter.ctx(), icon, px);
    let min_px = (center.to_vec2() * ppp - Vec2::splat(px as f32 / 2.0)).round();
    let rect = Rect::from_min_size(pos2(min_px.x / ppp, min_px.y / ppp), Vec2::splat(px as f32 / ppp));
    painter.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), colour);
}

/// Paints `icon` centred in `rect` at `size` points.
pub fn paint_icon_in(painter: &Painter, icon: Icon, rect: Rect, size: f32, colour: Color32) {
    paint_icon(painter, icon, rect.center(), size, colour);
}

/// An icon as a widget: allocates `size` x `size` and paints it (`<XIcon size={size} />`).
pub fn icon(ui: &mut Ui, icon: Icon, size: f32, colour: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_icon(ui.painter(), icon, rect.center(), size, colour);
    resp
}

/// Acrux's mark at `size` points: a sun disc in the ramp's warm end, a corona of twelve rays that
/// alternate long and short, and one small planet on its orbit.
pub fn paint_acrux_mark(painter: &Painter, center: Pos2, size: f32, t: &Tokens) {
    let u = size / 32.0;
    let glow = Rect::from_center_size(center, Vec2::splat(size));
    gradient_circle(painter, center, 13.0 * u, &Gradient::even(135.0, &[fade(t.ramp[0], 0.22), fade(t.ramp[2], 0.0)]));
    for k in 0..12 {
        let a = k as f32 / 12.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let dir = vec2(a.cos(), a.sin());
        let (r0, r1) = if k % 2 == 0 { (9.0, 14.5) } else { (9.5, 12.0) };
        let colour = Gradient::even(135.0, &[t.ramp[0], t.ramp[3]]).color_at(glow, center + dir * 12.0 * u);
        painter.line_segment([center + dir * r0 * u, center + dir * r1 * u], egui::Stroke::new(1.6 * u, colour));
    }
    gradient_circle(painter, center, 7.0 * u, &Gradient::even(135.0, &[t.ramp[0], t.ramp[2]]));
    painter.circle_stroke(center, 11.0 * u, egui::Stroke::new(0.8 * u, fade(t.ramp[1], 0.45)));
    painter.circle_filled(center + vec2(7.8, -7.8) * u, 1.9 * u, t.text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_renders_as_a_white_mask() {
        for &icon in Icon::ALL {
            let img = rasterize(icon, 48);
            let lit = img.pixels.iter().filter(|p| p.a() > 0).count();
            assert!(lit > 40 && lit < 48 * 48, "{} drew {lit} pixels", icon.web_name());
            assert!(img.pixels.iter().all(|p| p.r() == p.a()), "{} is not a white mask", icon.web_name());
        }
    }
}
