//! The icon renderer itself (see `../icon.rs`).

use std::path::Path;

use acrux::sky;
use acrux::ui::icons::paint_acrux_mark;
use acrux::orbit::backend::BackendKind;
use acrux::orbit::theme::Theme;
use acrux::ui::style::Tokens;
use egui::{Rect, pos2, vec2};
use egui_kittest::Harness;
use image::imageops::FilterType;
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{DynamicImage, ExtendedColorType, RgbaImage};

/// Rendered at 4x the largest icon, then scaled down (smooth edges at every size).
const RENDER: f32 = 1024.0;
/// Corner radius as a fraction of the side.
const CORNER: f32 = 0.22;
/// Mark diameter as a fraction of the side.
const MARK: f32 = 0.74;
const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

/// The engines the icons are drawn for, and the file suffix of each.
const ENGINES: [(BackendKind, &str); 5] =
    [(BackendKind::Agy, "agy"), (BackendKind::Claude, "claude"), (BackendKind::Codex, "codex"), (BackendKind::Kimi, "kimi"), (BackendKind::Local, "local")];

pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    let full = render(Tokens::build(&Theme::deep_space(), None, 0.0, 1.0))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon");
    std::fs::create_dir_all(&dir)?;
    save_256(full.clone(), &dir.join("acrux-ai.png"))?;
    // The same icon in each engine's colours (Settings -> Look -> App icon).
    for (kind, name) in ENGINES {
        let tokens = Tokens::build(&Theme::deep_space(), Some(kind), 0.0, 1.0);
        save_256(render(tokens)?, &dir.join(format!("acrux-ai-{name}.png")))?;
    }

    save_256(render_svg(&std::fs::read_to_string(dir.join("acrux-ai-nord.svg"))?)?, &dir.join("acrux-ai-nord.png"))?;

    save_ico(&full, &dir.join("acrux-ai.ico"))?;

    // Acrux Testing: the default icon with every agent's colour in the mark (as Naron Testing's).
    let mut tokens = Tokens::build(&Theme::deep_space(), None, 0.0, 1.0);
    tokens.ramp = [BackendKind::Agy, BackendKind::Claude, BackendKind::Codex, BackendKind::Kimi]
        .map(|kind| Tokens::build(&Theme::deep_space(), Some(kind), 0.0, 1.0).ramp[1]);
    let testing = render(tokens)?;
    save_256(testing.clone(), &dir.join("acrux-ai-testing.png"))?;
    save_ico(&testing, &dir.join("acrux-ai-testing.ico"))?;
    println!("wrote {}", dir.display());
    Ok(())
}

fn save_ico(full: &DynamicImage, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let frames = ICO_SIZES
        .iter()
        .map(|&size| {
            let img = full.resize_exact(size, size, FilterType::Lanczos3).into_rgba8();
            IcoFrame::as_png(img.as_raw(), size, size, ExtendedColorType::Rgba8)
        })
        .collect::<Result<Vec<_>, _>>()?;
    IcoEncoder::new(std::fs::File::create(out)?).encode_images(&frames)?;
    Ok(())
}

/// The sky with the Acrux mark, clipped to a rounded square, at `RENDER` px.
fn render(tokens: Tokens) -> Result<DynamicImage, Box<dyn std::error::Error>> {
    let mut harness = Harness::builder()
        .with_size(vec2(RENDER, RENDER))
        .with_max_steps(4)
        .wgpu()
        .build_ui(move |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(RENDER, RENDER));
            sky::paint(ui.painter(), rect, rect, &tokens.sky, 0.0, 0.0);
            paint_acrux_mark(ui.painter(), rect.center(), RENDER * MARK, &tokens);
        });
    harness.run_ok();
    let mut full = harness.render()?;
    round_corners(&mut full, CORNER);
    Ok(DynamicImage::ImageRgba8(full))
}

/// A square SVG at `RENDER` px.
fn render_svg(svg: &str) -> Result<DynamicImage, Box<dyn std::error::Error>> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default())?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(RENDER as u32, RENDER as u32).ok_or("empty pixmap")?;
    let scale = RENDER / tree.size().width();
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let pixels = pixmap.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    let img = RgbaImage::from_raw(RENDER as u32, RENDER as u32, pixels.collect()).ok_or("wrong pixel count")?;
    Ok(DynamicImage::ImageRgba8(img))
}

fn save_256(img: DynamicImage, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    img.resize_exact(256, 256, FilterType::Lanczos3).save(out)?;
    Ok(())
}

/// Makes everything outside a rounded square transparent (one pixel of anti-aliasing).
fn round_corners(img: &mut RgbaImage, corner: f32) {
    let side = img.width() as f32;
    let r = corner * side;
    for (x, y, px) in img.enumerate_pixels_mut() {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let dx = (r - fx).max(fx - (side - r)).max(0.0);
        let dy = (r - fy).max(fy - (side - r)).max(0.0);
        let outside = (dx * dx + dy * dy).sqrt() - r;
        let cover = (0.5 - outside).clamp(0.0, 1.0);
        px.0[3] = (px.0[3] as f32 * cover).round() as u8;
    }
}
