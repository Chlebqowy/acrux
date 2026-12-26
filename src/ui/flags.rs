//! Small colour pictures for language choices: flags (and a pig) from Twemoji (`assets/flags`),
//! rasterised like the icons and cached per size.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{Color32, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2};

macro_rules! flags {
    ($($name:ident => $file:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Flag { $($name,)* }
        impl Flag {
            pub const ALL: &[Flag] = &[$(Flag::$name,)*];
            fn svg(self) -> &'static str {
                match self {
                    $(Flag::$name => include_str!(concat!("../../assets/flags/", $file, ".svg")),)*
                }
            }
        }
    };
}

flags! {
    UnitedStates => "us";
    UnitedKingdom => "gb";
    Poland => "pl";
    Germany => "de";
    France => "fr";
    Italy => "it";
    Spain => "es";
    Mexico => "mx";
    Portugal => "pt";
    Brazil => "br";
    China => "cn";
    Taiwan => "tw";
    Pig => "pig";
}

#[derive(Clone, Default)]
struct Cache(Arc<Mutex<HashMap<(Flag, u32), TextureHandle>>>);

/// Paints `flag` centred on `center` in a square of `size` points, on whole pixels.
pub fn paint(painter: &Painter, flag: Flag, center: Pos2, size: f32) {
    let ppp = painter.pixels_per_point();
    let px = (size * ppp).round().max(1.0) as u32;
    let ctx = painter.ctx();
    let id = egui::Id::unique("acrux-flag-cache");
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(id).clone());
    let texture = cache
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry((flag, px))
        .or_insert_with(|| {
            let image = super::icons::rasterize_svg(flag.svg(), px);
            ctx.load_texture(format!("flag-{flag:?}-{px}"), image, TextureOptions::LINEAR)
        })
        .id();
    let min = (center.to_vec2() * ppp - Vec2::splat(px as f32 / 2.0)).round() / ppp;
    let rect = Rect::from_min_size(min.to_pos2(), Vec2::splat(px as f32 / ppp));
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(texture, rect, uv, Color32::WHITE);
}

#[test]
fn every_flag_draws_something() {
    for flag in Flag::ALL {
        let image = super::icons::rasterize_svg(flag.svg(), 32);
        let filled = image.pixels.iter().filter(|p| p.a() > 0).count();
        assert!(filled > 400, "{flag:?}: {filled}");
    }
}
