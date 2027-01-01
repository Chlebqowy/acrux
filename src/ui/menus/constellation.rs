//! Effort map, kept identical in Naron and Acrux. Sizes are decorative, not benchmarks.
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

const ROW: f32 = 84.0;

fn columns(width: f32, count: usize) -> usize {
    let cap = ((width / 69.0) as usize).clamp(1, 4);
    let count = count.max(1);
    count.div_ceil(count.div_ceil(cap))
}

pub fn height(width: f32, count: usize) -> f32 {
    56.0 + ROW * count.div_ceil(columns(width, count)) as f32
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
                rect.min + vec2(width * (i % cols) as f32, 28.0 + ROW * (i / cols) as f32),
                vec2(width, ROW),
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
            let c = cell.center_top() + vec2(0.0, 29.0);
            if active || focused || r.hovered() {
                p.circle_stroke(
                    c,
                    25.0,
                    Stroke::new(
                        if active { 1.8 } else { 1.0 },
                        if active { accent } else { self.text },
                    ),
                );
            }
            star(&p, c, key, scale, accent, self.time);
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

fn glow(p: &Painter, c: Pos2, r: f32, color: Color32) {
    for i in (1..=8).rev() {
        p.circle_filled(c, r * (1.0 + i as f32 * 0.18), color.gamma_multiply(0.07));
    }
    p.circle_filled(c, r, color);
    for i in 1..=5 {
        p.circle_filled(
            c,
            r * (1.0 - i as f32 * 0.16),
            Color32::WHITE.gamma_multiply(0.21),
        );
    }
}

fn star(p: &Painter, c: Pos2, key: &str, scale: f32, color: Color32, t: f32) {
    let s = scale * (1.0 + 0.035 * (t * 2.0).sin());
    let line = Stroke::new(1.2, color);
    match key {
        "max" => {
            // Petal-shaped jets with a bright core and independently moving filaments.
            for i in 0..96 {
                let a = i as f32 * std::f32::consts::TAU / 96.0;
                let wave = (a * 4.0 + t * 0.28).sin().abs();
                let length = (11.0 + wave.powi(5) * 13.0 + (i as f32 * 2.4 + t).sin() * 3.0) * s;
                let tip = c + Vec2::angled(a) * length;
                let bend = c + Vec2::angled(a + 0.12 * (a * 8.0 + t).sin()) * length * 0.64;
                p.line_segment([c, bend], line);
                p.line_segment([bend, tip], Stroke::new(1.0, color.gamma_multiply(0.65)));
            }
            glow(p, c, 9.0 * s, color);
            glow(p, c, 5.0 * s, Color32::WHITE);
        }
        "ultra" => {
            let points = [0, 1, 2].map(|i| {
                c + Vec2::angled(t * 0.32 - 1.57 + i as f32 * std::f32::consts::TAU / 3.0)
                    * 15.0
                    * s
            });
            for i in 0..3 {
                p.line_segment([points[i], points[(i + 1) % 3]], line);
                glow(p, points[i], if i == 0 { 8.0 * s } else { 5.5 * s }, color);
            }
        }
        "persistent" => {
            for i in 0..100 {
                let a = t + i as f32 * std::f32::consts::TAU / 100.0;
                let point = c + vec2(a.sin() * 26.0, (2.0 * a).sin() * 10.0) * s;
                p.circle_filled(point, 1.3, color.gamma_multiply(0.35 + i as f32 * 0.006));
                if i == 99 {
                    glow(p, point, 2.0, color);
                }
            }
            glow(p, c, 3.0, color);
        }
        _ => {
            let r = s * match key {
                "minimal" => 1.0,
                "low" => 1.8,
                "medium" => 3.4,
                "high" => 7.0,
                "xhigh" => 10.0,
                _ => 4.0,
            };
            if matches!(key, "medium" | "xhigh") {
                let rays = if key == "medium" { 4 } else { 48 };
                for i in 0..rays {
                    let a = i as f32 * std::f32::consts::TAU / rays as f32;
                    let dir = Vec2::angled(a);
                    let length = if rays == 4 {
                        12.0 * s
                    } else {
                        r * (1.36 + 0.38 * (a * 13.0 + t * 1.7).sin())
                    };
                    p.line_segment([c + dir * r * 0.8, c + dir * length], line);
                }
            }
            glow(p, c, r, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn astra_fits_two_rows_on_a_small_phone() {
        let width = 320.0 - 24.0 - 10.0;
        assert_eq!(columns(width, 7), 4);
        assert!(height(width, 7) + 10.0 <= 300.0);
        assert_eq!(columns(0.0, 0), 1);
    }
}
