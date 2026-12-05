//! Renders Acrux's sky (`sky::paint`: mesh, nebula ribbons, stars) to a PNG for the website's
//! background. Offscreen (wgpu), no window.
//!
//! ```sh
//! cargo run --example site_sky -- --out site/.shots/sky.png [--size 1600x3600] [--world claude] [--clock 12.5] [--dim 0.4]
//! ```
//!
//! `--dim` darkens only the base (mesh, glows, ribbons) by that fraction; the stars stay as in the app.

// egui_kittest needs `accesskit`, which Android builds don't have (see Cargo.toml).
#[cfg(not(target_os = "android"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use acrux::sky::{self, World};
    use egui::{Rect, pos2, vec2};
    use egui_kittest::Harness;

    let mut out = String::from("sky.png");
    let (mut w, mut h) = (1600.0f32, 3600.0f32);
    let mut world = World::Claude;
    let mut clock = 12.5f64;
    let mut dim = 0.0f32;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--out" => out = value()?,
            "--size" => {
                let v = value()?;
                let (a, b) = v.split_once('x').ok_or("size is WxH")?;
                (w, h) = (a.parse()?, b.parse()?);
            }
            "--world" => {
                world = match value()?.as_str() {
                    "agy" => World::Agy,
                    "codex" => World::Codex,
                    "local" => World::Local,
                    _ => World::Claude,
                }
            }
            "--clock" => clock = value()?.parse()?,
            "--dim" => dim = value()?.parse()?,
            other => return Err(format!("unknown flag {other}").into()),
        }
    }
    let mut pal = sky::demo_palette(world, true);
    let k = (1.0 - dim).clamp(0.0, 1.0);
    pal.mesh = pal.mesh.map(|c| egui::Color32::from_rgb((c.r() as f32 * k) as u8, (c.g() as f32 * k) as u8, (c.b() as f32 * k) as u8));
    pal.nebula *= 1.0 - 0.5 * dim;
    let mut harness = Harness::builder()
        .with_size(vec2(w, h))
        .with_max_steps(4)
        .wgpu()
        .build_ui(move |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
            sky::paint(ui.painter(), rect, rect, &pal, clock, 0.0);
        });
    harness.run_ok();
    harness.render()?.save(&out)?;
    println!("wrote {out} ({w}x{h})");
    Ok(())
}

#[cfg(target_os = "android")]
fn main() {
    eprintln!("the sky image is rendered on a desktop");
}
