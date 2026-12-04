//! The conversation of one agent tab over the whole section above the composer: prompts
//! (mobile's right-aligned user bubble), thinking (folds), replies (formatted markdown via
//! `ui::markdown`), tool calls and subagents (`ui::tool`'s cards), notes and errors. Conversation
//! mode's cursor rings one part and can open its text in a read-only field (`ui::conversation`).
//! All text is selectable.

use egui::text_selection::LabelSelectionState;
use egui::{Align, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::conversation::{self, Kind, Part, Reading, parts, select_id};
use super::fx::{self, BoxShadow, Corners, Fill, Fx};
use super::home;
use super::icons::{Icon, paint_icon};
use super::markdown;
use super::paint::{one_line, text_left};
use super::style::{S1, S2, S3, S4, Tokens};
use super::tool;
use super::typography::{BODY, CONTROL, Ink, META, TEXT};
use super::widgets::focus_ring;
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, StreamItem};

pub fn conn_color(s: &AppState, t: &Tokens) -> Color32 {
    use crate::orbit::state::ConnectionState as C;
    match s.connection {
        C::Connected => t.success,
        C::Connecting | C::Reconnecting => t.warning,
        C::Error => t.danger,
        C::Demo => t.info,
    }
}

/// One paragraph.
fn paragraph(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(BODY.rich(text).color(color)).wrap());
}

fn line(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    paragraph(ui, text, color);
    ui.add_space(S3);
}

/// Narrow `ui` for a block that overlaps the floating mode-guide card vertically, so text
/// wraps cleanly to its left instead of running underneath it.
fn avoid_guide<R>(ui: &mut Ui, guide: Option<Rect>, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let max_w = guide
        .filter(|g| ui.cursor().top() < g.bottom() + S2)
        .map(|g| g.left() - S2 - ui.cursor().left())
        .filter(|&w| w >= 180.0 && w < ui.available_width());
    if let Some(w) = max_w {
        ui.allocate_ui(vec2(w, 0.0), |ui| {
            ui.set_width(w);
            add(ui)
        })
    } else {
        ui.scope(add)
    }
}

/// What is wrong with the session as a whole (paused, out of tokens, errors).
fn problems(ui: &mut Ui, s: &AppState, t: &Tokens, guide: Option<Rect>) {
    if s.paused {
        avoid_guide(ui, guide, |ui| line(ui, "Paused and saved. Alt+Z resumes.", t.warning));
    }
    if let Some((title, detail)) = s.out_of_tokens_notice() {
        avoid_guide(ui, guide, |ui| line(ui, format!("{title}\n{detail}"), t.danger));
    }
    if let Some(err) = &s.error_banner {
        avoid_guide(ui, guide, |ui| line(ui, err.clone(), t.danger));
    }
}

/// A buffer that shows a caret and selects like a text field but never changes.
struct Locked(String);

impl egui::TextBuffer for Locked {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        &self.0
    }

    fn insert_text(&mut self, _text: &str, _at: egui::text::CharIndex) -> usize {
        0
    }

    fn delete_char_range(&mut self, _range: std::ops::Range<egui::text::CharIndex>) {}

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Self>()
    }
}

/// The part's text in a read-only field with the keyboard: arrows move, Shift selects, Ctrl+C
/// copies, Esc ends.
fn selectable(ui: &mut Ui, text: String, grab: &mut bool, t: &Tokens) {
    let mut buffer = Locked(text);
    let field = egui::TextEdit::multiline(&mut buffer)
        .id(select_id())
        .font(BODY.font_id())
        .text_color(t.text)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .desired_rows(1)
        .desired_width(f32::INFINITY);
    ui.add(field);
    if std::mem::take(grab) {
        let mut state = egui::TextEdit::load_state(ui.ctx(), select_id()).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::default())));
        egui::TextEdit::store_state(ui.ctx(), select_id(), state);
        ui.memory_mut(|m| m.request_focus(select_id()));
    }
}

/// A clickable fold line: chevron and one line of `label`. True when clicked.
fn fold_line(ui: &mut Ui, label: &str, open: bool, ink: Color32) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let cy = rect.center().y;
    let chevron = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    paint_icon(ui.painter(), chevron, pos2(rect.left() + 6.0, cy), 12.0, ink);
    let g = one_line(ui, label, CONTROL, ink, rect.width() - 20.0);
    text_left(ui.painter(), g, rect.left() + 16.0, cy, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// `.msg.msg-user` + `.bubble` (copied from Orbit mobile `android-egui/src/chat.rs`):
/// right-aligned, max 88% width, radius `18 18 6 18`, `--user-grad`, drop shadow + top inset
/// highlight, white text.
fn show_user_message(ui: &mut Ui, text: &str, t: &Tokens) {
    let avail_w = ui.available_width();
    let max_bubble_w = (avail_w * 0.88).max(120.0);
    let galley = BODY.galley_wrapped(ui, text, Color32::WHITE, (max_bubble_w - 32.0).max(40.0));
    let bubble_w = (galley.size().x + 32.0).min(max_bubble_w);
    let bubble_h = galley.size().y + 24.0;
    let (row_rect, _) = ui.allocate_exact_size(vec2(avail_w, bubble_h), Sense::hover());
    let bubble = Rect::from_min_size(pos2(row_rect.right() - bubble_w, row_rect.top()), vec2(bubble_w, bubble_h));
    let corners = Corners { nw: 18.0, ne: 18.0, se: 6.0, sw: 18.0 };
    let p = ui.painter();

    fx::box_shadows(p, bubble, corners, &[BoxShadow::new(0.0, 6.0, 20.0, 0.0, Color32::from_rgba_unmultiplied(70, 50, 210, 77))]);
    let stops: Vec<(f32, Color32)> = t.user_grad.stops().iter().map(|s| (s.pos, s.color)).collect();
    fx::fill_rrect(p, bubble, corners, Fill::Linear(t.user_grad.angle, &stops));
    fx::inset_highlight(p, bubble, corners, 1.0, Color32::from_white_alpha(46));

    let text_pos = pos2(bubble.left() + 16.0, bubble.top() + 12.0);
    let sel_id = ui.make_persistent_id("user-bubble-text");
    let response = ui.interact(bubble, sel_id, Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.scope(|ui| {
        ui.visuals_mut().selection.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 96);
        LabelSelectionState::label_text_selection(ui, &response, text_pos, galley, Color32::WHITE, Stroke::NONE);
    });
}

/// One part, open or folded. True when a folded paragraph was clicked open.
fn part_ui(ui: &mut Ui, s: &AppState, part: Part, folded: bool, t: &Tokens, fx: Fx, cmds: &mut Vec<Cmd>) -> bool {
    if let (Kind::Prompt, StreamItem::User { text, delivered, .. }) = (part.kind, &s.items[part.item]) {
        if folded {
            let first = format!("{} …", text.lines().next().unwrap_or_default());
            let color = if *delivered { t.ink(Ink::Accent) } else { t.ink(Ink::Muted) };
            return fold_line(ui, &first, false, color);
        }
        if *delivered {
            show_user_message(ui, text, t);
        } else {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                show_user_message(ui, text, t);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    ui.label(META.rich("(not seen by the agent; Alt+Enter resends)").color(t.ink(Ink::Muted)));
                });
            });
        }
        return false;
    }
    if let (Kind::Reply, StreamItem::Assistant { markdown: md, streaming, .. }) = (part.kind, &s.items[part.item]) {
        let reply = md.trim_matches('\n');
        if folded {
            let first = format!("{} …", reply.lines().next().unwrap_or_default());
            return fold_line(ui, &first, false, t.ink(Ink::Primary));
        }
        markdown::show(ui, reply, !*streaming, t);
        return false;
    }
    let paragraph_of = match (part.kind, &s.items[part.item]) {
        (Kind::Note, StreamItem::SystemNote { text, is_error }) => {
            Some((text.clone(), if *is_error { t.danger } else { t.ink(Ink::Muted) }))
        }
        (Kind::Thought, StreamItem::Assistant { thought, thought_expanded, thought_seconds, .. }) => {
            let label = thought_seconds.map_or_else(|| "Thinking".to_owned(), |secs| format!("Thought for {secs:.1}s"));
            if fold_line(ui, &label, *thought_expanded, t.ink(Ink::Muted)) {
                cmds.push(Cmd::ToggleThought(part.item));
            }
            if *thought_expanded {
                ui.add_space(S1);
                ui.add(egui::Label::new(TEXT.rich(thought.trim()).color(t.ink(Ink::Secondary))).wrap());
            }
            None
        }
        (Kind::Tool(i), _) => {
            cmds.extend(tool::card(ui, &s.tools[i], t, fx));
            None
        }
        _ => None,
    };
    match paragraph_of {
        Some((text, color)) if folded => {
            let first = format!("{} …", text.lines().next().unwrap_or_default());
            fold_line(ui, &first, false, color)
        }
        Some((text, color)) => {
            paragraph(ui, text, color);
            false
        }
        None => false,
    }
}

/// The parts, with the cursor (`reading_mode`) and the open selection.
fn stream_parts(
    ui: &mut Ui,
    s: &AppState,
    t: &Tokens,
    reading: &mut Reading,
    reading_mode: bool,
    guide: Option<Rect>,
    cmds: &mut Vec<Cmd>,
) {
    let fx = Fx::at(ui.input(|i| i.time), Fx::mode(ui.ctx()));
    let list = parts(s);
    let cursor = reading.at(list.len());
    let clicked = ui.input(|i| i.pointer.primary_clicked());
    for (i, part) in list.into_iter().enumerate() {
        let lit = cursor == Some(i);
        let folded = reading.folded.contains(&part.item);
        let drawn = ui.push_id(("part", i), |ui| {
            avoid_guide(ui, guide, |ui| match reading.select.as_mut() {
                Some(grab) if lit => {
                    selectable(ui, conversation::text(s, part), grab, t);
                    false
                }
                _ => part_ui(ui, s, part, folded, t, fx, cmds),
            })
            .inner
        });
        if drawn.inner {
            reading.folded.remove(&part.item);
        }
        let rect = drawn.response.rect;
        if clicked && ui.rect_contains_pointer(rect) {
            reading.cursor = Some(i);
        }
        if lit && reading_mode {
            focus_ring(ui, rect.expand(4.0), tool::RADIUS, t);
        }
        if lit && std::mem::take(&mut reading.reveal) {
            let align = (rect.height() > ui.clip_rect().height()).then_some(Align::TOP);
            ui.scroll_to_rect(rect, align);
        }
        ui.add_space(S3);
    }
}

/// Whether the agent is working but hasn't started to answer.
fn waiting(s: &AppState) -> bool {
    s.turn_active
        && !matches!(s.items.last(), Some(StreamItem::Assistant { markdown, .. }) if !markdown.trim().is_empty())
}

/// Draw the conversation over all of `ui`. Returns commands for clicks (folds, the home screen).
pub fn conversation(
    ui: &mut Ui,
    s: &AppState,
    t: &Tokens,
    follow_id: egui::Id,
    reading: &mut Reading,
    reading_mode: bool,
) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    let guide = super::mode::guide_rect(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt(follow_id)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(S3 as i8, 0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                super::commands::scroll_conversation(ui);
                ui.add_space(S4);
                problems(ui, s, t, guide);
                if s.items.is_empty() && s.queued_prompts.is_empty() {
                    cmds.extend(home::show(ui, s, t));
                }
                stream_parts(ui, s, t, reading, reading_mode, guide, &mut cmds);
                if waiting(s) {
                    avoid_guide(ui, guide, |ui| line(ui, s.thinking_label(), t.ink(Ink::Muted)));
                }
                // Queued prompts (copied from Orbit mobile `android-egui/src/chat.rs`).
                for (q_idx, queued) in s.queued_prompts.iter().enumerate() {
                    ui.push_id(("queued", q_idx), |ui| {
                        avoid_guide(ui, guide, |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                show_user_message(ui, &queued.text, t);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                    ui.label(META.rich("Queued").color(t.ink(Ink::Muted)));
                                });
                            });
                        });
                    });
                    ui.add_space(S3);
                }
                ui.add_space(S2);
            });
        });
    cmds
}
