//! The question card's body, copied 1:1 from Orbit's egui app (`android-egui/src/permissions.rs`
//! `paint_questions_list`): each question with its header badge and its options as rows. It sits
//! in the approval card ([`super::approval`]), which also draws Send answers / Skip.

use std::collections::HashMap;

use egui::{CornerRadius, Id, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use super::super::fonts::{Family, TextStyle, Weight};
use super::super::style::{Tokens, alpha};
use super::approval::paint_title_text;
use crate::orbit::acp::PermissionRequest;
use crate::orbit::question::{Answers, Question, questions};

/// `.question-header`: 11 px 700.
const BADGE_TEXT: TextStyle = TextStyle::new(Family::Sans, Weight::W700, 11.0);
/// An option's label: mobile's `TEXT_SM` 600.
const OPTION: TextStyle = TextStyle::new(Family::Sans, Weight::W600, 14.0);
/// An option's description: mobile's `TEXT_XS` 400.
const DESCRIPTION: TextStyle = TextStyle::new(Family::Sans, Weight::W400, 12.0);

/// The options picked so far, for one request.
#[derive(Debug, Default)]
pub struct Picks {
    request: u64,
    picked: HashMap<usize, Vec<usize>>,
}

impl Picks {
    /// Forgets the picks of another request.
    fn sync(&mut self, req: &PermissionRequest) {
        let request = req.card_id;
        if self.request != request {
            self.request = request;
            self.picked.clear();
        }
    }

    fn toggle(&mut self, question: usize, option: usize, multi: bool) {
        let list = self.picked.entry(question).or_default();
        if !multi {
            *list = vec![option];
        } else if let Some(at) = list.iter().position(|&o| o == option) {
            list.remove(at);
        } else {
            list.push(option);
        }
    }

    /// The answers to send, once every question has a pick.
    pub fn answers(&mut self, req: &PermissionRequest) -> Option<Answers> {
        self.sync(req);
        questions(req)
            .into_iter()
            .enumerate()
            .map(|(qi, q)| {
                let picked = self.picked.get(&qi).filter(|p| !p.is_empty())?;
                let labels = picked.iter().filter_map(|&o| Some(q.options.get(o)?.label.clone())).collect();
                Some((q.question, labels))
            })
            .collect()
    }
}

/// Mobile's `paint_questions_list`: each question (with its header badge beside it when there
/// is room) and its options as rows. `open` is false while the card leaves.
pub fn show(ui: &mut Ui, picks: &mut Picks, req: &PermissionRequest, list: &[Question], open: bool, t: &Tokens) {
    picks.sync(req);
    ui.spacing_mut().item_spacing.y = 12.0;
    for (qi, q) in list.iter().enumerate() {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let question_top = ui.cursor().top();
            // legend.permission-title + optional .question-header badge
            let row_w = ui.available_width().max(1.0);
            if let Some(header) = q.header.as_deref().filter(|s| !s.is_empty()) {
                let badge_max = (row_w - 16.0).max(32.0);
                let hg = BADGE_TEXT.galley_ellipsized(ui, header, t.accent_strong, badge_max);
                let badge_size = vec2(hg.size().x + 16.0, hg.size().y + 4.0);
                if row_w - badge_size.x - 8.0 >= 140.0 {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        paint_badge(ui, badge_size, hg, t);
                        paint_title_text(ui, &q.question, t);
                    });
                } else {
                    paint_badge(ui, badge_size, hg, t);
                    paint_title_text(ui, &q.question, t);
                }
            } else {
                paint_title_text(ui, &q.question, t);
            }

            // .question-options: gap 4px
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (oi, choice) in q.options.iter().enumerate() {
                    let selected = picks.picked.get(&qi).is_some_and(|p| p.contains(&oi));
                    let id = Id::unique(("acrux-question-option", req.card_id, qi, oi));
                    if option(ui, id, choice, selected, (oi == 0).then_some(question_top), t) && open {
                        picks.toggle(qi, oi, q.multi_select);
                    }
                }
            });
        });
    }
}

/// `.question-header`: a small pill in the agent's soft tint.
fn paint_badge(ui: &mut Ui, size: egui::Vec2, hg: std::sync::Arc<egui::Galley>, t: &Tokens) {
    let (r, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, hg.text()));
    ui.painter().rect_filled(r, r.height() / 2.0, alpha(t.fx.agent[1], 0.16));
    ui.painter().galley(r.center() - hg.size() / 2.0, hg, t.accent_strong);
}

/// `.question-option`: label over description, padding 12 8, min height 28; the picked ones are
/// tinted, with a bar.
fn option(ui: &mut Ui, id: Id, choice: &crate::orbit::question::Choice, selected: bool, question_top: Option<f32>, t: &Tokens) -> bool {
    let label = choice.label.as_str();
    let description = choice.description.as_deref();
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        let w = ui.available_width().max(1.0);
        ui.set_min_height(28.0);
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 2.0;
        let lg = OPTION.galley_wrapped(ui, label, t.text, w);
        let (lr, _) = ui.allocate_exact_size(lg.size(), Sense::hover());
        ui.painter().galley(lr.min, lg, t.text);
        if let Some(desc) = description.filter(|s| !s.is_empty()) {
            let dg = DESCRIPTION.galley_wrapped(ui, desc, t.muted, w);
            let (dr, _) = ui.allocate_exact_size(dg.size(), Sense::hover());
            ui.painter().galley(dr.min, dg, t.muted);
        }
    });
    let rect = inner.response.rect;
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| {
        let name = match description.filter(|text| !text.is_empty()) {
            Some(text) => format!("{label} — {text}"),
            None => label.to_owned(),
        };
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, name)
    });
    if resp.gained_focus() {
        let mut target = resp.rect;
        if let Some(top) = question_top {
            target.min.y = top.max(target.bottom() - ui.clip_rect().height());
        }
        ui.scroll_to_rect(target, Some(egui::Align::Center));
    }
    let lit = resp.hovered() || resp.has_focus();
    let bg = if selected {
        alpha(t.fx.agent[1], 0.16)
    } else if lit {
        t.fx.surface_hover
    } else {
        t.fx.surface
    };
    let border = if selected {
        t.fx.agent[1]
    } else if lit {
        t.border_strong
    } else {
        t.border
    };
    let radius = CornerRadius::same(t.surface.ctrl_radius as u8);
    let mut shapes = vec![
        Shape::rect_filled(rect, radius, bg),
        Shape::rect_stroke(rect, radius, Stroke::new(1.0, border), StrokeKind::Inside),
    ];
    if selected {
        let bar = egui::Rect::from_min_max(pos2(rect.left() + 1.0, rect.top() + 3.0), pos2(rect.left() + 4.0, rect.bottom() - 3.0));
        shapes.push(Shape::rect_filled(bar, CornerRadius::same(2), t.fx.agent[0]));
    }
    ui.painter().set(slot, Shape::Vec(shapes));
    resp.clicked()
}
