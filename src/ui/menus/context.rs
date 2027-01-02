//! Right-click menus: egui's context menu behaviour with Orbit mobile's `.slash-menu` surface and
//! rows (`menus::list`), so they look like every other menu.

use egui::{Color32, Frame, Popup, Rect, Response, Sense, Vec2, pos2, vec2};

use crate::orbit::backend::BackendKind;
use crate::ui::sidebar::{AGENTS, agent_short};
use crate::ui::tip::Tip;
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
    show_inner(response, entries, None).0
}

pub fn conversation(
    response: &Response, entries: &[Entry<'_>], index: usize, source: BackendKind,
    agent: impl Fn(BackendKind) -> (Color32, bool),
) -> (Option<usize>, Option<BackendKind>) {
    show_inner(response, entries, Some((index, source, &agent)))
}

type AgentStyle<'a> = &'a dyn Fn(BackendKind) -> (Color32, bool);
type Branch<'a> = (usize, BackendKind, AgentStyle<'a>);

fn show_inner(response: &Response, entries: &[Entry<'_>], branch: Option<Branch<'_>>) -> (Option<usize>, Option<BackendKind>) {
    let mut clicked = None;
    let mut target = None;
    let id = response.id.with("continue");
    if response.secondary_clicked() {
        response.ctx.data_mut(|d| d.remove::<bool>(id));
    }
    let mut popup = Popup::context_menu(response).frame(Frame::NONE);
    if branch.is_some() {
        popup = popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    }
    popup.show(|ui| {
        draw(ui, entries, &[], |row, resp| {
            if let Some((index, source, color)) = branch {
                if resp.hovered() || resp.clicked() {
                    resp.ctx.data_mut(|d| d.insert_temp(id, row == index));
                }
                if row == index {
                    if resp.ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or_default() {
                        target = agent_menu(resp, source, color);
                    }
                    return;
                }
            }
            if resp.clicked() { clicked = Some(row); }
        });
        if clicked.is_some() || target.is_some() { ui.close(); }
    });
    (clicked, target)
}

fn agent_menu(response: &Response, source: BackendKind, style: AgentStyle<'_>) -> Option<BackendKind> {
    let mut target = None;
    let mut agents = Vec::new();
    let mut choices = Vec::new();
    for agent in AGENTS.into_iter().filter(|a| *a != source) {
        let (color, enabled) = style(agent);
        agents.push((agent, color));
        choices.push(Entry::new(agent_short(agent)).enabled(enabled));
    }
    Popup::from_response(response).align(egui::RectAlign::RIGHT_START).open(true)
        .frame(Frame::NONE).show(|ui| {
            draw(ui, &choices, &agents, |i, r| {
                r.clone().tip("Share recent messages in a new chat. Keep this chat intact.");
                if r.clicked() { target = Some(agents[i].0); }
            });
        });
    target
}

fn draw(ui: &mut egui::Ui, entries: &[Entry<'_>], agents: &[(BackendKind, Color32)], mut visit: impl FnMut(usize, &Response)) {
    let ctx = &ui.ctx().clone();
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
    let size = vec2(text_w.ceil() + if agents.is_empty() { 0.0 } else { 18.0 } + 2.0 * (S3 + pad), ITEM_MIN_H * rows.len() as f32 + 2.0 * pad);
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
        menu_item(&ui, t, item, false, false, name, keys, &resp, agents.get(i).copied(), None);
        if resp.has_focus() {
            focus_ring(&ui, item.shrink(2.0), t.surface.ctrl_radius, t);
        }
        visit(i, &resp);
    }
}
