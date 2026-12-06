//! Orbit mobile's `.slash-menu` (`android-egui/src/composer.rs` `menu`, `menu_item`,
//! `custom_row`, copied): floating glass above the composer with drifting blobs. The slash menu
//! has plain rows (a mono name and a muted description). The pickers (model, mode, effort, agent,
//! session, workspace, skills) look as mobile's model menu: a title with Close, every option a
//! bordered card (name and description flowing together in the UI font, the current one in the
//! agent colour) and, for models, a custom ID field under them. Desktop adds the keyboard row's
//! ring. The sidebar's selectors open the same menu under their pill ([`Place::Below`]).

use std::sync::Arc;

use egui::emath::TSTransform;
use egui::{Align, Color32, Id, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

use super::super::fx::{self, Ease, Env, Floating, Presence};
use super::super::icons::{Icon, paint_icon};
use super::super::paint::path_tail;
use super::super::style::{S1, S2, S3, Tokens};
use super::super::typography::{CODE_LINE, COMMAND, CONTROL, INPUT, ITEM, PATH, TEXT};
use super::super::widgets::{DISABLED, focus_ring, secondary_fill};
use crate::orbit::state::PickerKind;

/// `.slash-menu` max-height, `.slash-item` min-height.
const MENU_MAX_H: f32 = 300.0;
pub(super) const ITEM_MIN_H: f32 = 40.0;
/// A picker's title row, side padding, card gap and padding, and bottom padding.
const HEADER_H: f32 = 40.0;
const SIDE: f32 = 14.0;
const CARD_GAP: f32 = 8.0;
const CARD_PAD: egui::Vec2 = vec2(12.0, 9.0);
const CARD_MIN_H: f32 = 36.0;
const BOTTOM: f32 = 12.0;
/// `.model-custom-row`: margin-top 4 + border 1 + padding 8 + input 32 + padding 4.
const CUSTOM_ROW_H: f32 = S1 + 1.0 + S2 + 32.0 + S1;

#[derive(Debug, Clone, Default)]
pub struct Row {
    /// The id (command name without `/`, model id...).
    pub key: String,
    pub name: String,
    pub desc: String,
    pub selected: bool,
    /// True for restricted models (e.g. verified organizations only).
    pub restricted: bool,
}

/// Where the menu hangs.
#[derive(Debug, Clone, Copy)]
pub enum Place {
    /// Its bottom edge (above the composer).
    Above(f32),
    /// Its top edge (under a sidebar pill).
    Below(f32),
}

#[derive(Debug, Clone, Default)]
pub struct List {
    pub rows: Vec<Row>,
    /// The keyboard row.
    pub lit: Option<usize>,
    /// With the "Other model ID" row.
    pub custom: bool,
    /// `None` = the slash menu or the skills menu.
    pub kind: Option<PickerKind>,
    /// A picker's heading; `None` = the slash menu.
    pub title: Option<&'static str>,
    /// Optional height cap in points. Defaults to the model picker's cap.
    pub max_height: Option<f32>,
    pub hide_close: bool,
    /// The custom row's placeholder; `None` = "Other model ID…".
    pub custom_hint: Option<&'static str>,
}

#[derive(Default)]
pub struct Output {
    pub clicked: Option<usize>,
    /// A custom model ID was submitted.
    pub custom: Option<String>,
    /// A press outside the menu.
    pub outside: bool,
    /// The title row's Close button.
    pub close: bool,
}

pub fn custom_id() -> Id {
    Id::unique("acrux-menu-custom-model")
}

type Laid = (Arc<egui::Galley>, Arc<egui::Galley>, f32, bool);

/// Lays out the rows: the description takes at most 48 % of the width (copied from Orbit
/// mobile's `composer.rs` `menu`). Folder rows keep their path on one line, showing its end.
fn lay(ui: &Ui, rows: &[Row], text_w: f32, paths: bool) -> Vec<Laid> {
    let max_desc = (text_w * 0.48).max(10.0);
    rows.iter()
        .map(|row| {
            let restricted = row.restricted
                || row.name.to_ascii_lowercase().contains("verified organizations only")
                || row.desc.to_ascii_lowercase().contains("verified organizations only");
            let icon_w = if restricted { 11.0 + 4.0 } else { 0.0 };
            let desc = if paths {
                path_tail(ui, &row.desc, PATH, Color32::PLACEHOLDER, max_desc)
            } else {
                ui.fonts_mut(|f| {
                    let mut job = TEXT.job(&row.desc, Color32::PLACEHOLDER, (max_desc - icon_w).max(10.0));
                    job.halign = Align::RIGHT;
                    f.layout_job(job)
                })
            };
            let desc_w = (desc.size().x + icon_w).min(max_desc);
            let name_w = (text_w - desc_w - S3).max(10.0);
            let name = ui.fonts_mut(|f| f.layout_job(COMMAND.job(&row.name, Color32::PLACEHOLDER, name_w)));
            let h = (2.0 * S2 + name.size().y.max(desc.size().y)).max(ITEM_MIN_H);
            (name, desc, h, restricted)
        })
        .collect()
}

/// A picker card's text: the name, then the description flowing on from it. Folder rows put
/// their path under the name, showing its end.
fn lay_cards(ui: &Ui, t: &Tokens, rows: &[Row], text_w: f32, paths: bool) -> Vec<Card> {
    rows.iter()
        .map(|row| {
            let ink = if row.selected { t.accent_strong } else { t.text };
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = text_w;
            job.append(&row.name, 0.0, ITEM.format(ink));
            let path = (paths && !row.desc.is_empty()).then(|| path_tail(ui, &row.desc, PATH, t.muted, text_w));
            if path.is_none() && !row.desc.is_empty() {
                job.append(&row.desc, S2, TEXT.format(t.muted));
            }
            let text = ui.fonts_mut(|f| f.layout_job(job));
            let path_h = path.as_ref().map_or(0.0, |g| g.size().y + 2.0);
            let h = (2.0 * CARD_PAD.y + text.size().y + path_h).max(CARD_MIN_H);
            Card { text, path, h }
        })
        .collect()
}

struct Card {
    text: Arc<egui::Galley>,
    path: Option<Arc<egui::Galley>>,
    h: f32,
}

/// Draws the menu `w` wide from `left`, hung at `place`. `salt` keeps two menus apart.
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
    custom: &mut String,
) -> Output {
    let ctx = &ui.ctx().clone();
    // item width = menu - border - padding 4 x 2; text box = item - padding 12 x 2
    let paths = list.kind == Some(PickerKind::Workspace);
    let picker = list.title.is_some();
    let (laid, cards) = if picker {
        (Vec::new(), lay_cards(ui, t, &list.rows, w - 2.0 - 2.0 * SIDE - 2.0 * CARD_PAD.x, paths))
    } else {
        (lay(ui, &list.rows, w - 2.0 - 2.0 * S1 - 2.0 * S3, paths), Vec::new())
    };
    let header = if picker { HEADER_H } else { S1 };
    let footer = match (list.custom, picker) {
        (true, true) => CUSTOM_ROW_H,
        (true, false) => CUSTOM_ROW_H + S1,
        (false, true) => BOTTOM,
        (false, false) => S1,
    };
    let content_h = if list.rows.is_empty() {
        ITEM_MIN_H
    } else if picker {
        cards.iter().map(|c| c.h + CARD_GAP).sum::<f32>() - CARD_GAP
    } else {
        laid.iter().map(|l| l.2).sum()
    };
    let screen = ctx.content_rect();
    let avail = match place {
        Place::Above(bottom) => bottom - (screen.top() + 8.0),
        Place::Below(top) => screen.bottom() - 8.0 - top,
    }
    .max(96.0);
    let h = (header + content_h + footer + 2.0).min(list.max_height.unwrap_or(MENU_MAX_H)).min(avail);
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
            if let Some(title) = list.title {
                out.close = title_row(ui, t, pr, title, area_id, !list.hide_close) && !p.exiting;
            }
            // The title and the custom field stay put; the rows scroll between them.
            let view = Rect::from_min_max(
                pos2(pr.left(), pr.top() + if picker { HEADER_H } else { 0.0 }),
                pos2(pr.right(), (pr.bottom() - if picker { footer } else { 0.0 }).max(pr.top())),
            );
            let mut scroll_ui = ui.new_child(egui::UiBuilder::new().max_rect(view));
            scroll_ui.set_clip_rect(view);
            egui::ScrollArea::vertical()
                .id_salt(("acrux-menu-scroll", list.kind.map(PickerKind::title)))
                .max_height(view.height())
                .auto_shrink([false, false])
                .show(&mut scroll_ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    if !picker {
                        ui.add_space(S1);
                    }
                    if list.rows.is_empty() {
                        let (r, _) = ui.allocate_exact_size(vec2(view.width(), ITEM_MIN_H), Sense::hover());
                        let g = TEXT.galley(ui, "Nothing to choose yet", t.muted);
                        ui.painter().galley(pos2(r.left() + SIDE, r.center().y - g.size().y / 2.0), g, t.muted);
                    }
                    for (i, row) in list.rows.iter().enumerate() {
                        let item_h = if picker { cards[i].h } else { laid[i].2 };
                        if picker && i > 0 {
                            ui.add_space(CARD_GAP);
                        }
                        let (r, _) = ui.allocate_exact_size(vec2(view.width(), item_h), Sense::hover());
                        let side = if picker { SIDE } else { S1 };
                        let item = Rect::from_min_max(pos2(r.left() + side, r.top()), pos2(r.right() - side, r.bottom()));
                        let resp = ui.interact(item, area_id.with(("item", &row.key)), Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, row.selected, &row.name));
                        let lit = list.lit == Some(i);
                        if lit && reveal {
                            ui.scroll_to_rect(item, None);
                        }
                        if picker {
                            card_item(ui, t, item, row.selected, &cards[i], &resp);
                        } else {
                            let (name, desc, _, restricted) = &laid[i];
                            menu_item(ui, t, item, row.selected || lit, *restricted, name.clone(), desc.clone(), &resp);
                        }
                        if lit {
                            focus_ring(ui, item.shrink(2.0), fx::RADIUS_SM, t);
                        }
                        if resp.clicked() && !p.exiting {
                            out.clicked = Some(i);
                        }
                    }
                    if list.custom && !picker {
                        let (r, _) = ui.allocate_exact_size(vec2(view.width(), CUSTOM_ROW_H), Sense::hover());
                        let row = Rect::from_min_max(pos2(r.left() + S1, r.top()), pos2(r.right() - S1, r.bottom()));
                        out.custom = custom_row(ui, t, row, custom, list.custom_hint.unwrap_or("Other model ID…"));
                    }
                    if !picker {
                        ui.add_space(S1);
                    }
                });
            if list.custom && picker {
                let row = Rect::from_min_max(pos2(pr.left() + SIDE, view.bottom()), pos2(pr.right() - SIDE, view.bottom() + CUSTOM_ROW_H));
                out.custom = custom_row(ui, t, row, custom, list.custom_hint.unwrap_or("Other model ID…"));
            }
        });
    if !p.animating {
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground, area_id), TSTransform::IDENTITY);
    }
    out.outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !rect.contains(at)));
    out
}

/// One `.slash-item` (copied from Orbit mobile's `composer.rs` `menu_item`).
#[allow(clippy::too_many_arguments)]
pub(super) fn menu_item(
    ui: &Ui,
    t: &Tokens,
    item: Rect,
    selected: bool,
    restricted: bool,
    name: Arc<egui::Galley>,
    desc: Arc<egui::Galley>,
    resp: &egui::Response,
) {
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
    let desc_col = if restricted { t.warning } else { t.muted };
    // the right-aligned galley's own rect starts left of 0
    let dx = item.right() - S3 - desc.size().x - desc.rect.left();
    painter.galley(pos2(dx, cy - desc.size().y / 2.0), desc.clone(), desc_col);
    if restricted {
        let first_line_left = desc.rows.first().map_or(0.0, |r| r.rect().left()) + dx;
        let first_line_y = cy - desc.size().y / 2.0 + desc.rows.first().map_or(desc.size().y, |r| r.rect().height()) / 2.0;
        paint_icon(painter, Icon::Alert, pos2(first_line_left - 4.0 - 5.5, first_line_y), 11.0, desc_col);
    }
}

/// A picker's heading and its Close pill. Returns whether Close was clicked.
fn title_row(ui: &Ui, t: &Tokens, pr: Rect, title: &str, id: Id, show_close: bool) -> bool {
    let cy = pr.top() + HEADER_H / 2.0 + 1.0;
    let painter = ui.painter();
    let (right, clicked) = if show_close {
        let label = CONTROL.galley(ui, "Close", t.text2);
        let close = Rect::from_min_size(pos2(pr.right() - SIDE - label.size().x - 20.0, cy - 12.0), vec2(label.size().x + 20.0, 24.0));
        let resp = ui.interact(close, id.with("close"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
        painter.rect_filled(close, 12.0, if resp.hovered() { t.hover } else { t.raised });
        painter.galley(close.center() - label.size() / 2.0, label, t.text2);
        (close.left() - S3, resp.clicked())
    } else {
        (pr.right() - SIDE, false)
    };
    let g = INPUT.galley_ellipsized(ui, title, t.text, (right - pr.left() - SIDE).max(10.0));
    painter.galley(pos2(pr.left() + SIDE, cy - g.size().y / 2.0), g, t.text);
    clicked
}

/// One picker option: a bordered rounded card, tinted in the agent colour when current.
fn card_item(ui: &Ui, t: &Tokens, item: Rect, selected: bool, card: &Card, resp: &egui::Response) {
    let painter = ui.painter();
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    let k = fx::tween(ui.ctx(), resp.id.with("active"), if hot { 1.0 } else { 0.0 }, 0.14, Ease::EASE);
    let (fill, border) = if selected {
        (t.soft[0], t.line)
    } else {
        (t.raised.lerp_to_gamma(t.hover, k), t.border.lerp_to_gamma(t.border_strong, k))
    };
    fx::fill_rrect(painter, item, fx::RADIUS_SM, fx::Fill::Solid(fill));
    fx::ring(painter, item, fx::RADIUS_SM, 1.0, |_| border);
    let path_h = card.path.as_ref().map_or(0.0, |g| g.size().y + 2.0);
    let left = item.left() + CARD_PAD.x;
    let top = item.center().y - (card.text.size().y + path_h) / 2.0;
    painter.galley(pos2(left, top), card.text.clone(), t.text);
    if let Some(path) = &card.path {
        painter.galley(pos2(left, top + card.text.size().y + 2.0), path.clone(), t.muted);
    }
}

/// `.model-custom-row` (copied from Orbit mobile's `composer.rs` `custom_row`): border-top,
/// a mono `.text-input` and a `.btn-secondary .btn-xs` "Use". Returns the submitted ID.
fn custom_row(ui: &mut Ui, t: &Tokens, row: Rect, value: &mut String, hint: &str) -> Option<String> {
    let painter = ui.painter().clone();
    let border_y = row.top() + S1;
    painter.rect_filled(Rect::from_min_max(pos2(row.left(), border_y), pos2(row.right(), border_y + 1.0)), 0.0, t.fx.border);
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
    fx::fill_rrect(&painter, input, fx::RADIUS_SM, fx::Fill::Solid(t.fx.surface));
    let line = if focused { t.fx.agent[1] } else { t.fx.border };
    fx::ring(&painter, input, fx::RADIUS_SM, 1.0, |_| line);
    let h = CODE_LINE.galley(ui, " ", t.text).size().y;
    let field = Rect::from_center_size(input.center(), vec2(input.width() - 2.0 * S3, h));
    let edit = egui::TextEdit::singleline(value)
        .id(custom_id())
        .font(CODE_LINE.font_id())
        .text_color(t.text)
        .hint_text(egui::RichText::new(hint).font(CODE_LINE.font_id()).color(t.muted))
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
    secondary_fill(&p, use_rect, 14.0, enabled && resp.hovered(), 1.0, t);
    p.galley(use_rect.center() - label.size() / 2.0, label, t.text);
    ((resp.clicked() || submitted) && enabled).then(|| value.trim().to_owned())
}
