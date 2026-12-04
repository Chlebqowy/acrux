//! The icon renderer itself (see `../icon.rs`).

use std::path::Path;

use acrux::sky;
use acrux::ui::icons::paint_acrux_mark;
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

/// Meissa's sky: Acrux's, turned from warm to cool and dimmed.
const MEISSA_HUE: f32 = 200.0;
const MEISSA_SAT: f32 = 0.5;

pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    let meissa = std::env::args().any(|a| a == "--meissa");
    let tokens = if meissa {
        Tokens::build(&Theme::deep_space(), None, MEISSA_HUE, MEISSA_SAT)
    } else {
        Tokens::build(&Theme::deep_space(), None, 0.0, 1.0)
    };
    let mut harness = Harness::builder()
        .with_size(vec2(RENDER, RENDER))
        .with_max_steps(4)
        .wgpu()
        .build_ui(move |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(RENDER, RENDER));
            sky::paint(ui.painter(), rect, rect, &tokens.sky, 0.0, 0.0);
            if meissa {
                super::meissa::paint_mark(ui.painter(), rect.center(), RENDER * MARK, &tokens);
            } else {
                paint_acrux_mark(ui.painter(), rect.center(), RENDER * MARK, &tokens);
            }
        });
    harness.run_ok();
    let mut full = harness.render()?;
    round_corners(&mut full, CORNER);

    let full = DynamicImage::ImageRgba8(full);
    if meissa {
        // The TUI shows it through ratatui-image; no .ico needed.
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("meissa/assets/meissa.png");
        full.resize_exact(256, 256, FilterType::Lanczos3).save(&out)?;
        println!("wrote {}", out.display());
        return Ok(());
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon");
    std::fs::create_dir_all(&dir)?;
    full.resize_exact(256, 256, FilterType::Lanczos3).save(dir.join("acrux-ai.png"))?;

    let frames = ICO_SIZES
        .iter()
        .map(|&size| {
            let img = full.resize_exact(size, size, FilterType::Lanczos3).into_rgba8();
            IcoFrame::as_png(img.as_raw(), size, size, ExtendedColorType::Rgba8)
        })
        .collect::<Result<Vec<_>, _>>()?;
    IcoEncoder::new(std::fs::File::create(dir.join("acrux-ai.ico"))?).encode_images(&frames)?;
    println!("wrote {}", dir.display());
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
