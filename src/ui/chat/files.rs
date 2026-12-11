//! Mobile's `.file-row` (`android-egui/src/chat.rs`): action badge, name and line counts over
//! the path, then Visual and Terminal buttons.

use egui::{CornerRadius, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use super::super::files;
use super::super::paint::{fade, mix};
use super::super::style::Tokens;
use super::super::tool::RADIUS;
use super::super::typography::{CODE_LINE, COMMAND, CONTROL, PATH, TAG};
use super::activity::File;

/// Draws the row. A click on the name or "Visual" opens the file in the system's default app;
/// "Terminal" has no terminal editor to go to yet.
pub fn file_row(ui: &mut Ui, file: &File, cwd: &str, t: &Tokens) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin::same(1)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
        let tui = Rect::from_min_max(pos2(rect.right() - 76.0, rect.top()), rect.max);
        let vis = Rect::from_min_max(
            pos2(tui.left() - 58.0, rect.top()),
            pos2(tui.left(), rect.bottom()),
        );
        let main = Rect::from_min_max(rect.min, pos2(vis.left(), rect.bottom()));
        let click = |area: Rect, part: &str| {
            ui.interact(area, ui.scope_id().with((part, &file.path)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
        };
        let main_r = click(main, "open");
        let vis_r = click(vis, "visual");
        let tui_r = click(tui, "terminal");

        let p = ui.painter();
        if main_r.hovered() {
            p.rect_filled(main, 0.0, t.hover);
        }
        let colour = match file.action.as_str() {
            "Written" => t.success,
            "Read" => t.info,
            _ => t.warning,
        };
        let action = TAG.galley(ui, &file.action, colour);
        let size = action.size() + vec2(14.0, 4.0);
        let badge =
            Rect::from_min_size(pos2(main.left() + 10.0, main.center().y - size.y / 2.0), size);
        p.rect_filled(badge, size.y / 2.0, fade(colour, 0.14));
        p.galley(badge.center() - action.size() / 2.0, action, colour);

        let left = badge.right() + 8.0;
        let clip = Rect::from_min_max(
            pos2(left, main.top()),
            pos2((main.right() - 8.0).max(left), main.bottom()),
        );
        let cp = p.with_clip_rect(p.clip_rect().intersect(clip));
        let short = file.path.rsplit(['/', '\\']).next().unwrap_or(&file.path);
        let name = CODE_LINE.galley(ui, short, t.text);
        let path = PATH.galley(ui, &file.path, t.muted);
        let top = main.center().y - (name.size().y + path.size().y + 1.0) / 2.0;
        let line_h = name.size().y;
        let mut x = left + name.size().x + 6.0;
        cp.galley(pos2(left, top), name, t.text);
        for (n, sign, colour) in [(file.added, '+', t.success), (file.removed, '-', t.danger)] {
            if n > 0 {
                let g = PATH.galley(ui, &format!("{sign}{n}"), colour);
                let w = g.size().x;
                cp.galley(pos2(x, top + (line_h - g.size().y) / 2.0), g, colour);
                x += w + 5.0;
            }
        }
        cp.galley(pos2(left, top + line_h + 1.0), path, t.muted);

        let end = CornerRadius { nw: 0, sw: 0, ne: RADIUS as u8 - 1, se: RADIUS as u8 - 1 };
        for (area, resp, label, fill, ink, corners) in [
            (vis, &vis_r, "Visual", mix(t.fx.agent[1], 0.14, t.raised), t.text, CornerRadius::ZERO),
            (tui, &tui_r, "Terminal", t.raised, t.text2, end),
        ] {
            p.rect_filled(area, corners, if resp.hovered() { t.hover } else { fill });
            p.vline(area.left(), area.y_range(), Stroke::new(1.0, t.border));
            let g = if label == "Visual" {
                COMMAND.galley(ui, label, ink)
            } else {
                CONTROL.galley(ui, label, ink)
            };
            p.galley(area.center() - g.size() / 2.0, g, ink);
        }

        if (main_r.clicked() || vis_r.clicked())
            && let Err(error) = files::open(cwd, &file.path)
        {
            eprintln!("{error}");
        }
    });
    let rect = inner.response.rect;
    let r = CornerRadius::same(RADIUS as u8);
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(rect, r, t.fx.glass),
            Shape::rect_stroke(rect, r, Stroke::new(1.0, t.border), StrokeKind::Inside),
        ]),
    );
}
