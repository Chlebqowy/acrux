//! Right-click menus: egui's context menu behaviour with Orbit mobile's `.slash-menu` surface and
//! rows (`menus::list`), so they look like every other menu.

use egui::{Color32, Frame, Popup, Rect, Response, Sense, Vec2, pos2, vec2};

use super::super::fx::{self, Floating, Motion};
use super::super::style::{Current, S1, S3};
use super::super::typography::{COMMAND, TEXT};
use super::super::widgets::{DISABLED, focus_ring};
use super::list::{ITEM_MIN_H, menu_item};

/// How far an active row's name moves to the right (`.slash-item`).
const SHIFT: f32 = 6.0;

/// One row of a right-click menu.
#[derive(Debug, Clone, Copy)]
pub struct Entry<'a> {
    pub label: &'a str,
    /// Its keys, at the right; may be empty.
    pub keys: &'a str,
    pub enabled: bool,
}

impl<'a> Entry<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, keys: "", enabled: true }
    }
    pub fn keys(self, keys: &'a str) -> Self {
        Self { keys, ..self }
    }
    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }
}

/// Shows `entries` when `response` is right-clicked. Returns the index of the clicked one; a
/// click anywhere closes the menu.
pub fn show(response: &Response, entries: &[Entry<'_>]) -> Option<usize> {
    let ctx = &response.ctx;
    let mut clicked = None;
    // `show` is also what opens the menu on a right-click: call it while closed too.
    Popup::context_menu(response).frame(Frame::NONE).show(|ui| {
        let Some(look) = Current::of(ctx) else { return };
        let t = &*look.t;
        let rows: Vec<_> = entries
            .iter()
            .map(|e| (COMMAND.galley(ui, e.label, Color32::PLACEHOLDER), TEXT.galley(ui, e.keys, Color32::PLACEHOLDER)))
            .collect();
        let text_w = rows.iter().fold(0.0f32, |w, (name, keys)| {
            let gap = if keys.size().x > 0.0 { S3 } else { 0.0 };
            w.max(name.size().x + SHIFT + gap + keys.size().x)
        });
        // border 1 and padding 4 around the rows, 12 beside their text
        let pad = 1.0 + S1;
        let size = vec2(text_w.ceil() + 2.0 * (S3 + pad), ITEM_MIN_H * rows.len() as f32 + 2.0 * pad);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let p = fx::entry(ctx, ui.layer_id().id, Motion::Float);
        ctx.set_transform_layer(ui.layer_id(), p.transform(rect));
        ui.set_opacity(p.opacity);
        ui.set_clip_rect(rect.expand(60.0));
        fx::floating(ui.painter(), rect, Floating::SlashMenu, &look.env(ctx));
        for (i, (entry, (name, keys))) in entries.iter().zip(rows).enumerate() {
            let min = pos2(rect.left() + pad, rect.top() + pad + ITEM_MIN_H * i as f32);
            let item = Rect::from_min_size(min, Vec2::new(rect.width() - 2.0 * pad, ITEM_MIN_H));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(item));
            if !entry.enabled {
                ui.disable();
                // The app's own disabled look, not egui's fade.
                ui.set_opacity(p.opacity * DISABLED);
            }
            let resp = ui.interact(item, ui.layer_id().id.with(("item", i)), Sense::click());
            let spoken = format!("{} {}", entry.label, entry.keys);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, entry.enabled, spoken.trim()));
            menu_item(&ui, t, item, false, false, name, keys, &resp);
            if resp.has_focus() {
                focus_ring(&ui, item.shrink(2.0), t.surface.ctrl_radius, t);
            }
            if resp.clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}
