//! Orbit mobile's `.slash-menu` (`android-egui/src/composer.rs` `menu`, `menu_item`,
//! `custom_row`, copied): floating glass above the composer with scrolling rows (a mono name and
//! a muted description) and, for models, a custom ID row. Desktop adds the keyboard row's ring.
//! The sidebar's selectors open the same menu under their pill ([`Place::Below`]).

use std::sync::Arc;

use egui::emath::TSTransform;
use egui::{Align, Color32, Id, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

use super::super::fx::{self, Ease, Env, Floating, Presence};
use super::super::style::{S1, S2, S3, Tokens, alpha};
use super::super::paint::path_tail;
use super::super::typography::{CODE_LINE, COMMAND, CONTROL, PATH, TEXT};
use super::super::widgets::{DISABLED, focus_ring};
use crate::orbit::state::PickerKind;

/// `.slash-menu` max-height, `.slash-item` min-height.
const MENU_MAX_H: f32 = 300.0;
const ITEM_MIN_H: f32 = 40.0;
/// `.model-custom-row`: margin-top 4 + border 1 + padding 8 + input 32 + padding 4.
const CUSTOM_ROW_H: f32 = S1 + 1.0 + S2 + 32.0 + S1;

#[derive(Debug, Clone)]
pub struct Row {
    /// The id (command name without `/`, model id...).
    pub key: String,
    pub name: String,
    pub desc: String,
    pub selected: bool,
}

/// Where the menu hangs.
#[derive(Debug, Clone, Copy)]
pub enum Place {
    /// Its bottom edge (above the composer).
    Above(f32),
    /// Its top edge (under a sidebar pill).
    Below(f32),
}

#[derive(Debug, Clone)]
pub struct List {
    pub rows: Vec<Row>,
    /// The keyboard row.
    pub lit: Option<usize>,
    /// With the "Other model ID" row.
    pub custom: bool,
    /// `None` = the slash menu.
    pub kind: Option<PickerKind>,
}

#[derive(Default)]
pub struct Output {
    pub clicked: Option<usize>,
    /// A custom model ID was submitted.
    pub custom: Option<String>,
    /// A press outside the menu.
    pub outside: bool,
}

pub fn custom_id() -> Id {
    Id::unique("acrux-menu-custom-model")
}

type Laid = (Arc<egui::Galley>, Arc<egui::Galley>, f32);

/// Lays out the rows: the description takes at most 48 % of the width.
/// Folder rows keep their path on one line, showing its end.
fn lay(ui: &Ui, rows: &[Row], text_w: f32, paths: bool) -> Vec<Laid> {
    let desc_w = (text_w * 0.48).max(10.0);
    rows.iter()
        .map(|row| {
            let desc = if paths {
                path_tail(ui, &row.desc, PATH, Color32::PLACEHOLDER, desc_w)
            } else {
                ui.fonts_mut(|f| {
                    let mut job = TEXT.job(&row.desc, Color32::PLACEHOLDER, desc_w);
                    job.halign = Align::RIGHT;
                    f.layout_job(job)
                })
            };
            let name_w = (text_w - desc.size().x - S3).max(10.0);
            let name = ui.fonts_mut(|f| f.layout_job(COMMAND.job(&row.name, Color32::PLACEHOLDER, name_w)));
            let h = (2.0 * S2 + name.size().y.max(desc.size().y)).max(ITEM_MIN_H);
            (name, desc, h)
        })
        .collect()
}

/// Draws the menu `w` wide from `left`, hung at `place`. `salt` keeps two menus apart;
/// `tips` shows each row's description on hover (for narrow menus).
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &Ui,
    salt: &str,
    t: &Tokens,
    env: &Env<'_>,
    p: Presence,
    (left, w, place): (f32, f32, Place),
    list: &List,
    reveal: bool,
    tips: bool,
    custom: &mut String,
) -> Output {
    let ctx = &ui.ctx().clone();
    // item width = menu - border - padding 4 x 2; text box = item - padding 12 x 2
    let paths = list.kind == Some(PickerKind::Workspace);
    let laid = lay(ui, &list.rows, w - 2.0 - 2.0 * S1 - 2.0 * S3, paths);
    let footer = if list.custom { CUSTOM_ROW_H } else { 0.0 };
    let content_h = if list.rows.is_empty() { ITEM_MIN_H } else { laid.iter().map(|l| l.2).sum() };
    let screen = ctx.content_rect();
    let avail = match place {
        Place::Above(bottom) => bottom - (screen.top() + 8.0),
        Place::Below(top) => screen.bottom() - 8.0 - top,
    }
    .max(96.0);
    let h = (content_h + footer + 2.0 * S1 + 2.0).min(MENU_MAX_H).min(avail);
    let top = match place {
        Place::Above(bottom) => bottom - h,
        Place::Below(top) => top,
    };
    let rect = Rect::from_min_size(pos2(left, top), vec2(w, h));
    let mut out = Output::default();
    let area_id = Id::unique(("acrux-menu", salt));
    egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ctx.set_transform_layer(ui.layer_id(), p.transform(rect));
            ui.set_opacity(p.opacity);
            if p.exiting {
                ui.disable();
            }
            ui.set_clip_rect(rect.expand(60.0));
            ui.interact(rect, area_id.with("swallow"), Sense::click());
            fx::floating(ui.painter(), rect, Floating::SlashMenu, env);
            let (pr, _) = fx::padding_box(rect, 14.0, 1.0);
            let mut scroll_ui = ui.new_child(egui::UiBuilder::new().max_rect(pr));
            scroll_ui.set_clip_rect(pr);
            egui::ScrollArea::vertical()
                .id_salt(("acrux-menu-scroll", list.kind.map(PickerKind::title)))
                .max_height(pr.height())
                .auto_shrink([false, false])
                .show(&mut scroll_ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.add_space(S1);
                    if list.rows.is_empty() {
                        let (r, _) = ui.allocate_exact_size(vec2(pr.width(), ITEM_MIN_H), Sense::hover());
                        let g = TEXT.galley(ui, "Nothing to choose yet", t.muted);
                        ui.painter().galley(pos2(r.left() + S1 + S3, r.center().y - g.size().y / 2.0), g, t.muted);
                    }
                    for (i, (row, (name, desc, ih))) in list.rows.iter().zip(&laid).enumerate() {
                        let (r, _) = ui.allocate_exact_size(vec2(pr.width(), *ih), Sense::hover());
                        let item = Rect::from_min_max(pos2(r.left() + S1, r.top()), pos2(r.right() - S1, r.bottom()));
                        let resp = ui.interact(item, area_id.with(("item", &row.key)), Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, row.selected, &row.name));
                        let lit = list.lit == Some(i);
                        if lit && reveal {
                            ui.scroll_to_rect(item, None);
                        }
                        menu_item(ui, t, item, row.selected || lit, name.clone(), desc.clone(), &resp);
                        let resp = if tips && !row.desc.is_empty() { resp.on_hover_text(&row.desc) } else { resp };
                        if lit {
                            focus_ring(ui, item.shrink(2.0), fx::RADIUS_SM, t);
                        }
                        if resp.clicked() && !p.exiting {
                            out.clicked = Some(i);
                        }
                    }
                    if list.custom {
                        let (r, _) = ui.allocate_exact_size(vec2(pr.width(), CUSTOM_ROW_H), Sense::hover());
                        let row = Rect::from_min_max(pos2(r.left() + S1, r.top()), pos2(r.right() - S1, r.bottom()));
                        out.custom = custom_row(ui, t, row, custom);
                    }
                    ui.add_space(S1);
                });
        });
    if !p.animating {
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground, area_id), TSTransform::IDENTITY);
    }
    out.outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !rect.contains(at)));
    out
}

/// One `.slash-item`.
fn menu_item(ui: &Ui, t: &Tokens, item: Rect, selected: bool, name: Arc<egui::Galley>, desc: Arc<egui::Galley>, resp: &egui::Response) {
    let painter = ui.painter();
    let active = selected || resp.hovered() || resp.is_pointer_button_down_on();
    // transition: background var(--ease), padding-left 140ms ease
    let k = fx::tween(ui.ctx(), resp.id.with("active"), if active { 1.0 } else { 0.0 }, 0.14, Ease::EASE);
    if k > 0.0 {
        fx::fill_rrect(painter, item, fx::RADIUS_SM, fx::Fill::Solid(t.soft[0].gamma_multiply(k)));
        // box-shadow: inset 3px 0 0 agent-1 (clipped by the 8 px radius)
        let strip = Rect::from_min_max(item.min, pos2(item.left() + 3.0, item.bottom()));
        let bar = fx::clip_to_rect(&fx::rrect_path(item, fx::RADIUS_SM), strip);
        if bar.len() >= 3 {
            painter.add(Shape::convex_polygon(bar, t.fx.agent[0].gamma_multiply(k), Stroke::NONE));
        }
    }
    let left = item.left() + S3 + 6.0 * k;
    let cy = item.center().y;
    // `.slash-name` is agent ink
    painter.galley(pos2(left, cy - name.size().y / 2.0), name, t.accent_strong);
    // the right-aligned galley's own rect starts left of 0
    let dx = item.right() - S3 - desc.size().x - desc.rect.left();
    painter.galley(pos2(dx, cy - desc.size().y / 2.0), desc, t.muted);
}

/// `.model-custom-row`: border-top, a mono field and a "Use" pill. Returns the submitted ID.
fn custom_row(ui: &mut Ui, t: &Tokens, row: Rect, value: &mut String) -> Option<String> {
    let painter = ui.painter().clone();
    let border_y = row.top() + S1;
    painter.rect_filled(Rect::from_min_max(pos2(row.left(), border_y), pos2(row.right(), border_y + 1.0)), 0.0, t.border);
    let inner = Rect::from_min_max(pos2(row.left() + S2, border_y + 1.0 + S2), pos2(row.right() - S2, row.bottom() - S1));
    let label = CONTROL.galley(ui, "Use", t.text);
    let use_w = 2.0 + 2.0 * S3 + label.size().x;
    let cy = inner.center().y;
    let use_rect = Rect::from_center_size(pos2(inner.right() - use_w / 2.0, cy), vec2(use_w, 28.0));
    let input = Rect::from_min_max(pos2(inner.left(), cy - 16.0), pos2(use_rect.left() - S2, cy + 16.0));
    let focused = ui.memory(|m| m.has_focus(custom_id()));
    if focused {
        fx::box_shadows(&painter, input, fx::RADIUS_SM, &[fx::BoxShadow::new(0.0, 0.0, 0.0, 3.0, t.soft[0])]);
    }
    fx::fill_rrect(&painter, input, fx::RADIUS_SM, fx::Fill::Solid(alpha(t.text, 0.05)));
    let line = if focused { t.fx.agent[1] } else { t.border };
    fx::ring(&painter, input, fx::RADIUS_SM, 1.0, |_| line);
    let h = CODE_LINE.galley(ui, " ", t.text).size().y;
    let field = Rect::from_center_size(input.center(), vec2(input.width() - 2.0 * S3, h));
    let edit = egui::TextEdit::singleline(value)
        .id(custom_id())
        .font(CODE_LINE.font_id())
        .text_color(t.text)
        .hint_text(egui::RichText::new("Other model ID…").font(CODE_LINE.font_id()).color(t.muted))
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .desired_width(field.width());
    let response = ui.put(field, edit);
    let submitted = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let enabled = !value.trim().is_empty();
    let resp = ui.interact(use_rect, custom_id().with("use"), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Use"));
    let mut p = painter.clone();
    if !enabled {
        p.multiply_opacity(DISABLED);
    }
    super::super::widgets::secondary_fill(&p, use_rect, 14.0, enabled && resp.hovered(), 1.0, t);
    p.galley(use_rect.center() - label.size() / 2.0, label, t.text);
    ((resp.clicked() || submitted) && enabled).then(|| value.trim().to_owned())
}
