//! The question card's body, copied from Orbit's egui app (`android-egui/src/permissions.rs`):
//! each question with its header badge and its options as rows, then Send answers / Skip. It sits
//! in the approval card's surface ([`super::approval`]).

use std::collections::HashMap;

use egui::{CornerRadius, Id, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use super::super::fx;
use super::super::style::{S2, S3, Tokens, alpha};
use super::super::typography::{ITEM, META};
use super::super::widgets::{Btn, R_CTRL};
use super::approval::{action_button, paragraph};
use crate::orbit::acp::PermissionRequest;
use crate::orbit::core::Cmd;
use crate::orbit::question::{Answers, Question, questions};

/// The tallest the questions get before they scroll.
const MAX_H: f32 = 320.0;

/// The options picked so far, for one request.
#[derive(Debug, Default)]
pub struct Picks {
    request: String,
    picked: HashMap<usize, Vec<usize>>,
}

impl Picks {
    /// Forgets the picks of another request.
    fn sync(&mut self, req: &PermissionRequest) {
        let request = format!("{}{}", req.rpc_id, req.raw_input);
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

pub fn show(ui: &mut Ui, picks: &mut Picks, req: &PermissionRequest, list: &[Question], max_h: f32, t: &Tokens) -> Option<Cmd> {
    picks.sync(req);
    egui::ScrollArea::vertical()
        .id_salt(("acrux-questions", &picks.request))
        .max_height(max_h.clamp(60.0, MAX_H))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = S2;
            for (qi, q) in list.iter().enumerate() {
                if qi > 0 {
                    ui.add_space(S2);
                }
                if let Some(header) = q.header.as_deref().filter(|h| !h.is_empty()) {
                    badge(ui, header, t);
                }
                paragraph(ui, ITEM, &q.question, t.text);
                if q.multi_select {
                    paragraph(ui, META, "Pick any number", t.muted);
                }
                for (oi, choice) in q.options.iter().enumerate() {
                    let selected = picks.picked.get(&qi).is_some_and(|p| p.contains(&oi));
                    let id = Id::unique(("acrux-question-option", qi, oi));
                    if option(ui, id, &choice.label, choice.description.as_deref(), selected, t) {
                        picks.toggle(qi, oi, q.multi_select);
                    }
                }
            }
        });
    ui.add_space(S3 - S2);
    let answers = picks.answers(req);
    let mut out = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(S2, S2);
        if action_button(ui, Btn::Primary, "Send answers", answers.is_some(), t)
            .on_hover_text("Alt+Y")
            .on_disabled_hover_text("Pick an answer for every question")
            .clicked()
            && let Some(answers) = answers
        {
            out = Some(Cmd::Answer(answers));
        }
        if action_button(ui, Btn::Secondary, "Skip", true, t).on_hover_text("Alt+N").clicked() {
            out = Some(Cmd::Permission(vec!["reject_once"]));
        }
    });
    out
}

/// `.question-header`: a small pill.
fn badge(ui: &mut Ui, text: &str, t: &Tokens) {
    let g = META.galley(ui, text, t.text);
    let (r, _) = ui.allocate_exact_size(vec2((g.size().x + 16.0).min(ui.available_width()), g.size().y + 4.0), Sense::hover());
    ui.painter().rect_filled(r, r.height() / 2.0, alpha(t.accent, 0.18));
    ui.painter().with_clip_rect(r).galley(pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, t.text);
}

/// `.question-option`: label over description; the picked ones are tinted, with a bar.
fn option(ui: &mut Ui, id: Id, label: &str, description: Option<&str>, selected: bool, t: &Tokens) -> bool {
    let width = ui.available_width();
    let text_w = (width - 24.0).max(1.0);
    let name = ITEM.galley_wrapped(ui, label, t.text, text_w);
    let desc = description
        .filter(|d| !d.is_empty())
        .map(|d| META.galley_wrapped(ui, d, t.muted, text_w));
    let text_h = name.size().y + desc.as_ref().map_or(0.0, |d| d.size().y + 2.0);
    let (r, _) = ui.allocate_exact_size(vec2(width, (text_h + 16.0).max(36.0)), Sense::hover());
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let lit = resp.hovered() || resp.has_focus();
    let fill = if selected { alpha(t.accent, 0.18) } else if lit { alpha(t.text, 0.08) } else { t.code };
    let border = if selected || resp.has_focus() { t.accent } else { t.border };
    let radius = CornerRadius::same(R_CTRL as u8);
    let painter = ui.painter();
    painter.add(Shape::rect_filled(r, radius, fill));
    painter.add(Shape::rect_stroke(r, radius, Stroke::new(1.0, border), StrokeKind::Inside));
    if selected {
        let bar = egui::Rect::from_min_max(pos2(r.left() + 1.0, r.top() + 3.0), pos2(r.left() + 4.0, r.bottom() - 3.0));
        painter.rect_filled(bar, fx::RADIUS_SM, t.accent);
    }
    let top = pos2(r.left() + 12.0, r.center().y - text_h / 2.0);
    let name_h = name.size().y;
    painter.galley(top, name, t.text);
    if let Some(desc) = desc {
        painter.galley(top + vec2(0.0, name_h + 2.0), desc, t.muted);
    }
    resp.clicked()
}
