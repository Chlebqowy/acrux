//! Effort map, kept identical in Naron and Acrux. Sizes are decorative, not benchmarks.
use egui::{
    Align2, Color32, ColorImage, FontId, Id, Mesh, Painter, Pos2, Rect, Sense, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};

// Only the artwork grows. Keep the label space and the seven-level layout fixed.
const ART_HEIGHT: f32 = 58.0;
const LABEL_HEIGHT: f32 = 26.0;

fn art_scale(width: f32, count: usize) -> f32 {
    let desired: f32 = match count {
        1 | 2 => 1.75,
        3 => 1.55,
        4 => 1.35,
        5 => 1.25,
        6 => 1.10,
        _ => 1.0,
    };
    // Allow room for the widest sprite (62 pt), its pulse and a small gap.
    desired.min((width / columns(width, count) as f32 / 68.0).max(0.0))
}

fn row_height(width: f32, count: usize) -> f32 {
    ART_HEIGHT * art_scale(width, count) + LABEL_HEIGHT
}

fn columns(width: f32, count: usize) -> usize {
    let cap = ((width / 69.0) as usize).clamp(1, 4);
    let count = count.max(1);
    count.div_ceil(count.div_ceil(cap))
}

pub fn height(width: f32, count: usize) -> f32 {
    56.0 + row_height(width, count) * count.div_ceil(columns(width, count)) as f32
}

pub struct Map<'a> {
    pub model: &'a str,
    pub levels: &'a [String],
    pub selected: Option<usize>,
    pub focus: Option<usize>,
    pub accent: Color32,
    pub text: Color32,
    pub time: f32,
}

fn hint(level: &str) -> &'static str {
    match level {
        "minimal" | "low" => "Quick responses",
        "medium" => "Balanced for everyday tasks",
        "high" => "Deeper reasoning for complex tasks",
        "xhigh" => "Extra reasoning for difficult problems",
        "max" => "Maximum reasoning depth",
        "ultra" => "Maximum reasoning with automatic delegation",
        "persistent" => "Keep working on long-running tasks",
        _ => "Choose reasoning effort",
    }
}

impl Map<'_> {
    pub fn show(&self, ui: &mut Ui, rect: Rect) -> Option<usize> {
        let p = ui.painter_at(rect);
        let accent = self.accent;
        let atlas = atlas(ui, accent);
        let mut preview = self.focus.or(self.selected);
        let mut pick = None;
        let title = rect.left_top() + vec2(10.0, 14.0);
        p.text(
            title,
            Align2::LEFT_CENTER,
            "Reasoning effort",
            FontId::proportional(14.0),
            self.text,
        );
        let model = p.layout_no_wrap(self.model.to_owned(), FontId::monospace(11.0), self.text);
        if model.size().x + 155.0 < rect.width() {
            p.galley(
                pos2(
                    rect.right() - 10.0 - model.size().x,
                    title.y - model.size().y / 2.0,
                ),
                model,
                self.text,
            );
        }
        let cols = columns(rect.width(), self.levels.len());
        let zoom = art_scale(rect.width(), self.levels.len());
        let row = row_height(rect.width(), self.levels.len());
        let id = self.model.to_ascii_lowercase();
        let scale = if ["luna", "flash", "haiku", "mini"]
            .iter()
            .any(|name| id.contains(name))
        {
            0.61
        } else if ["astra", "opus"].iter().any(|name| id.contains(name)) {
            1.0
        } else {
            0.82
        };
        for (i, key) in self.levels.iter().enumerate() {
            let count = cols.min(self.levels.len() - i / cols * cols);
            let width = rect.width() / count as f32;
            let cell = Rect::from_min_size(
                rect.min + vec2(width * (i % cols) as f32, 28.0 + row * (i / cols) as f32),
                vec2(width, row),
            );
            let r = ui.interact(cell, ui.scope_id().with(("effort", i)), Sense::click());
            let active = self.selected == Some(i);
            let focused = self.focus == Some(i);
            let mut label = key.clone();
            if let Some(first) = label.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            if key == "xhigh" {
                label = "XHigh".into();
            }
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::ListItem, true, active, &label)
            });
            if r.hovered() || r.is_pointer_button_down_on() {
                preview = Some(i);
            }
            if r.clicked() {
                pick = Some(i);
            }
            if focused {
                r.scroll_to_me(None);
            }
            let c = cell.center_top() + vec2(0.0, ART_HEIGHT * zoom / 2.0);
            if active || focused || r.hovered() {
                p.circle_stroke(
                    c,
                    25.0 * zoom,
                    Stroke::new(
                        if active { 1.8 } else { 1.0 },
                        if active { accent } else { self.text },
                    ),
                );
            }
            if let Some(texture) = &atlas {
                star(&p, c, key, scale * zoom, texture, self.time);
            }
            let font = FontId::monospace(
                12.0_f32.min((width - 10.0) / (label.len().max(1) as f32 * 0.62)),
            );
            let galley = p.layout_no_wrap(label, font, self.text);
            let origin = cell.center_bottom() - vec2(0.0, 16.0) - galley.size() * 0.5;
            if active {
                p.rect_filled(
                    Rect::from_min_size(origin, galley.size()).expand2(vec2(5.0, 3.0)),
                    10.0,
                    accent.gamma_multiply(0.32),
                );
            }
            p.galley(origin, galley, self.text);
        }
        let y = rect.bottom() - 28.0;
        p.hline(
            rect.x_range().shrink(8.0),
            y,
            Stroke::new(1.0, self.text.gamma_multiply(0.2)),
        );
        if let Some(level) = preview.and_then(|i| self.levels.get(i)) {
            let g = p.layout(
                hint(level).into(),
                FontId::proportional(11.0),
                self.text,
                rect.width() - 12.0,
            );
            p.galley(
                pos2(rect.center().x, y + 14.0) - g.size() * 0.5,
                g,
                self.text,
            );
        }
        pick
    }
}

// Two rows of four transparent sprites, ordered from Minimal to Persistent.
const PNG: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/effort.png"));
const TILE: usize = 160;

fn atlas(ui: &Ui, accent: Color32) -> Option<TextureHandle> {
    let ctx = ui.ctx();
    let hue = egui::ecolor::Hsva::from(accent).h;
    // Keep a single texture per context. Ignore small colour changes during transitions.
    let key = Id::unique("effort-atlas");
    let band = (hue * 24.0).round() as u8;
    if let Some((cached, handle)) = ctx.data(|d| d.get_temp::<(u8, TextureHandle)>(key))
        && cached == band
    {
        return Some(handle);
    }
    let mut image = image::load_from_memory_with_format(PNG, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let target = f32::from(band) / 24.0;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let [r, g, b, a] = pixel.0;
        if a == 0 {
            continue;
        }
        // Feather the outside of each tile so the exported halos have no square edges.
        let edge = |v: u32| {
            let i = v as usize % TILE;
            i.min(TILE - 1 - i)
        };
        let fade = edge(x).min(edge(y)).min(12) as f32 / 12.0;
        let mut hsv = egui::ecolor::Hsva::from_srgb([r, g, b]);
        // Keep warm agents in the red-to-gold range even on the pink flares.
        let delta = (hsv.h - 0.75).clamp(-0.09, 0.15);
        hsv.h = if !(0.18..=0.94).contains(&target) {
            (target - 0.45 * delta).rem_euclid(1.0)
        } else if (0.44..=0.60).contains(&target) {
            // Keep the violet highlights in the atlas within the cyan agent palette.
            (target + 0.22 * delta).clamp(0.46, 0.59)
        } else {
            (target + delta).rem_euclid(1.0)
        };
        let [r, g, b] = hsv.to_srgb();
        pixel.0 = [r, g, b, (f32::from(a) * fade) as u8];
    }
    let data = ColorImage::from_rgba_unmultiplied([TILE * 4, TILE * 2], &image);
    let handle = ctx.load_texture("effort-atlas", data, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, (band, handle.clone())));
    Some(handle)
}

fn star(p: &Painter, c: Pos2, key: &str, scale: f32, texture: &TextureHandle, t: f32) {
    let (index, size, speed) = match key {
        "minimal" => (0, 25.0, 0.0),
        "low" => (1, 32.0, 0.0),
        "medium" => (2, 33.0, 0.0),
        "high" => (3, 38.0, 0.05),
        "xhigh" => (4, 48.0, -0.07),
        "max" => (5, 58.0, 0.04),
        "ultra" => (6, 51.0, 0.18),
        "persistent" => (7, 62.0, 0.0),
        _ => (2, 30.0, 0.0),
    };
    let uv = Rect::from_min_size(
        pos2((index % 4) as f32 / 4.0, (index / 4) as f32 / 2.0),
        vec2(0.25, 0.5),
    );
    let pulse = 1.0 + 0.035 * (t * 2.0 + index as f32).sin();
    let rect = Rect::from_center_size(c, Vec2::splat(size * scale * pulse));
    let mut mesh = Mesh::with_texture(texture.id());
    mesh.add_rect_with_uv(rect, uv, Color32::WHITE);
    mesh.rotate(egui::emath::Rot2::from_angle(t * speed), c);
    p.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tile_has_art_and_transparency() {
        let image = image::load_from_memory(PNG).unwrap().into_rgba8();
        let tile = TILE as u32;
        assert_eq!(image.dimensions(), (4 * tile, 2 * tile));
        for n in 0..8 {
            let cell = image::imageops::crop_imm(&image, n % 4 * tile, n / 4 * tile, tile, tile)
                .to_image();
            assert!(cell.pixels().any(|pixel| pixel[3] > 220));
            assert!(cell.pixels().any(|pixel| pixel[3] < 8));
        }
    }

    #[test]
    fn smaller_sets_fill_the_available_space() {
        for (n, expected) in [
            (2, 1.75),
            (3, 1.55),
            (4, 1.35),
            (5, 1.25),
            (6, 1.10),
            (7, 1.0),
        ] {
            assert_eq!(art_scale(378.0, n), expected);
            for w in [286.0, 330.0, 378.0] {
                assert!(art_scale(w, n) * 66.0 <= w / columns(w, n) as f32);
                assert!(height(w, n) + 10.0 <= 300.0);
            }
        }
        assert_eq!(height(378.0, 7), 224.0);
        assert!(art_scale(286.0, 4) < 1.35);
    }

    #[test]
    fn astra_fits_two_rows_on_a_small_phone() {
        let width = 320.0 - 24.0 - 10.0;
        assert_eq!(columns(width, 7), 4);
        assert!(height(width, 7) + 10.0 <= 300.0);
        assert_eq!(columns(0.0, 0), 1);
    }
}
