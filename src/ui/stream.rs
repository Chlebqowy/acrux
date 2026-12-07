//! The conversation of one agent tab over the whole section above the composer: prompts
//! (mobile's right-aligned user bubble) and agent messages (mobile's `.msg`: 28 px glowing
//! circular avatar, author name, and 2 px left accent line — or muted `System` for notes-only
//! turns) containing thinking (folds), collapsible skills/tools used (`chat_fold::FoldPill` +
//! `ui::tool`'s cards), replies (formatted markdown via `ui::markdown`), sub-agents, collapsible
//! files modified (`chat_files` + mobile's `files_block`/`file_row`), streaming dots, notes and
//! errors. Conversation mode's cursor rings one part and can open its text in a read-only field
//! (`ui::conversation`). All text is selectable.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::text_selection::LabelSelectionState;
use egui::{Align, Color32, CornerRadius, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use super::chat_files::{self, FileTouch};
use super::chat_fold::{self, FilesFoldMode, FoldBadge, FoldDefaults, FoldPill};
use super::chat_subagents::{self, ToolPartition};
use super::conversation::{self, Kind, Part, Reading, parts, select_id};
use super::fonts::{Family, TextStyle, Weight};
use super::fx::{self, BoxShadow, Corners, Fill, Fx};
use super::home;
use super::icons::{Icon, paint_icon};
use super::look::{BubbleAlign, BubbleShape, BubbleStyle};
use super::markdown;
use super::paint::{fade, gradient_circle, mix, one_line, text_left};
use super::style::{S2, S3, S4, Tokens};
use super::tool::{self, Category};
use super::typography::{BODY, CONTROL, Ink, META, TITLE};
use super::widgets::{Btn, focus_ring, xs_button, xs_width};
use crate::orbit::backend::BackendKind;
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, StreamItem, ToolCallRecord};
use crate::orbit::theme::contrast_ratio;

const RADIUS_SM: f32 = tool::RADIUS;
const TEXT_XS: f32 = 12.0;

/// How a file row in the conversation should open when clicked (matches Orbit mobile `chat.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOpenMode {
    /// Row body click: Markdown opens rendered in an editor tab, anything else in the system's
    /// default app.
    Default,
    /// Right-hand `Edit` button: open in an Acrux Editor tab.
    Visual,
    /// File context menu: run the configured editor in a terminal tab.
    Terminal,
}

/// Request emitted when the user clicks a file row or its `Edit` button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOpenRequest {
    pub path: String,
    pub mode: FileOpenMode,
}

/// Output of drawing the conversation stream for one frame.
#[derive(Debug, Default)]
pub struct StreamOutput {
    pub cmds: Vec<Cmd>,
    pub open_file: Option<FileOpenRequest>,
    pub queue_edit_expired: bool,
}

#[derive(Clone)]
struct QueueEdit {
    id: String,
    text: String,
    focus: bool,
}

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

/// Left margin of `.msg-body` inside [`agent_message`].
const AGENT_INDENT: f32 = 25.0;
/// Minimum readable column width inside an agent message body to wrap beside the mode guide;
/// narrower bodies place the conversation cleanly below the guide instead.
const MIN_BESIDE_GUIDE: f32 = 180.0;

/// True when the conversation body (including [`agent_message`]'s left indent) has enough room
/// to wrap beside a floating mode-guide card whose left edge is `guide_left`.
pub(super) fn fits_beside_guide(stream_left: f32, guide_left: f32) -> bool {
    guide_left - S2 - (stream_left + S3 + AGENT_INDENT) >= MIN_BESIDE_GUIDE
}

/// Narrow `ui` for a block that overlaps any floating mode-guide card vertically, so text
/// wraps cleanly to its left instead of running underneath it.
/// Callers only pass non-empty `guide_cards` when [`fits_beside_guide`] is true.
pub(super) fn avoid_guide<R>(ui: &mut Ui, guide_cards: &[Rect], add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let top = ui.cursor().top();
    let max_w = guide_cards
        .iter()
        .filter(|g| top < g.bottom() + S2)
        .map(|g| g.left() - S2 - ui.cursor().left())
        .reduce(f32::min)
        .filter(|&w| w < ui.available_width())
        .map(|w| w.max(60.0));
    if let Some(w) = max_w {
        ui.allocate_ui(vec2(w, 0.0), |ui| {
            ui.set_width(w);
            add(ui)
        })
    } else {
        ui.scope(add)
    }
}

/// What is wrong with the session as a whole (paused, errors).
/// Usage warnings and limit-reached errors are shown in the mobile `.usage-notice` banner above the composer.
fn problems(ui: &mut Ui, s: &AppState, t: &Tokens, guide_cards: &[Rect]) {
    if s.paused {
        avoid_guide(ui, guide_cards, |ui| line(ui, "Paused and saved. Alt+Z resumes.", t.warning));
    }
    if let Some(err) = &s.error_banner {
        avoid_guide(ui, guide_cards, |ui| line(ui, err.clone(), t.danger));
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
fn fold_line(ui: &mut Ui, id: egui::Id, label: &str, open: bool, ink: Color32) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 24.0));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let cy = rect.center().y;
    let chevron = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    paint_icon(ui.painter(), chevron, pos2(rect.left() + 6.0, cy), 12.0, ink);
    let g = one_line(ui, label, CONTROL, ink, rect.width() - 20.0);
    text_left(ui.painter(), g, rect.left() + 16.0, cy, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The row under a queued message: `.btn-xs` buttons (first one leftmost) after an optional
/// `note`, on the side the user's bubbles are on. The label of the clicked button.
fn queued_actions(
    ui: &mut Ui,
    t: &Tokens,
    note: Option<&str>,
    buttons: &[(Btn, &'static str, bool)],
) -> Option<&'static str> {
    const GAP: f32 = 8.0;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let note = note.map(|text| META.galley(ui, text, t.ink(Ink::Muted)));
    let widths: Vec<f32> = buttons.iter().map(|&(kind, label, _)| xs_width(ui, None, label, kind)).collect();
    let gaps = (widths.len() + usize::from(note.is_some())).saturating_sub(1) as f32 * GAP;
    let total = widths.iter().sum::<f32>() + note.as_ref().map_or(0.0, |g| g.size().x) + gaps;
    let mut x = match t.surface.bubble_align {
        BubbleAlign::Left => row.left(),
        BubbleAlign::Right | BubbleAlign::Full => row.right() - total,
    };
    if let Some(g) = note {
        let width = g.size().x;
        ui.painter().galley(pos2(x, row.center().y - g.size().y / 2.0), g, t.ink(Ink::Muted));
        x += width + GAP;
    }
    let mut clicked = None;
    for (&(kind, label, enabled), width) in buttons.iter().zip(widths) {
        let rect = Rect::from_min_size(pos2(x, row.top()), vec2(width, row.height()));
        if xs_button(ui, rect, kind, None, label, enabled, t).clicked() && enabled {
            clicked = Some(label);
        }
        x += width + GAP;
    }
    clicked
}

/// Readable ink colour (`white` or deep near-black) over `bg`.
fn ink_on(bg: Color32) -> Color32 {
    let rgb = (bg.r(), bg.g(), bg.b());
    let light = (0xf6, 0xf7, 0xfb);
    let dark = (0x0a, 0x05, 0x0f);
    if contrast_ratio(rgb, light) >= contrast_ratio(rgb, dark) {
        Color32::from_rgb(light.0, light.1, light.2)
    } else {
        Color32::from_rgb(dark.0, dark.1, dark.2)
    }
}

/// `.msg.msg-user` + `.bubble` (Orbit mobile default, customisable via `t.surface`: shape,
/// fill style, alignment, and custom colour). Shared by the conversation stream and the live
/// preview in Settings > Look.
pub fn show_user_bubble(ui: &mut Ui, text: &str, t: &Tokens, interactive: bool) {
    let surface = t.surface;
    let shape = surface.bubble_shape;
    let style = surface.bubble_style;
    let align = surface.bubble_align;
    let custom = surface.bubble_color;

    let accent = custom.unwrap_or(if surface.paper_trim { t.fx.border_strong } else { t.fx.agent[1] });
    let is_light_fill = shape == BubbleShape::Minimal || matches!(style, BubbleStyle::Soft | BubbleStyle::Outlined);
    let (stops, text_color): (Vec<(f32, Color32)>, Color32) = if is_light_fill {
        (Vec::new(), t.text)
    } else if let Some(c) = custom {
        let c2 = mix(c, 0.72, Color32::from_rgb(0x14, 0x12, 0x1c));
        let ink = ink_on(c);
        match style {
            BubbleStyle::Solid => (vec![(0.0, c), (1.0, c)], ink),
            _ => (vec![(0.0, c), (1.0, c2)], ink),
        }
    } else {
        match style {
            BubbleStyle::Agent => (vec![(0.0, t.fill[0]), (1.0, t.fill[1])], t.on_fill),
            BubbleStyle::Solid => {
                let c = t.user_grad.first();
                (vec![(0.0, c), (1.0, c)], ink_on(c))
            }
            _ => {
                let s: Vec<(f32, Color32)> = t.user_grad.stops().iter().map(|s| (s.pos, s.color)).collect();
                let ink = if surface.paper_trim { Color32::from_rgb(0xe7, 0xe3, 0xe0) } else { Color32::WHITE };
                (s, ink)
            }
        }
    };

    // The diagonal trim only fits square-ish corners; on round ones it pokes past the outline.
    let trim = surface.paper_trim && matches!(shape, BubbleShape::Sharp | BubbleShape::Card);
    let avail_w = ui.available_width().max(80.0);
    let pad_x = if shape == BubbleShape::Minimal { 14.0 } else { 16.0 };
    let pad_y = if shape == BubbleShape::Minimal { 10.0 } else { 12.0 };
    let max_bubble_w = match align {
        BubbleAlign::Full => avail_w,
        BubbleAlign::Right | BubbleAlign::Left => (avail_w * 0.88).max(120.0).min(avail_w),
    };
    let galley = BODY.galley_wrapped(ui, text, text_color, (max_bubble_w - 2.0 * pad_x).max(40.0));
    let bubble_w = match align {
        BubbleAlign::Full => avail_w,
        BubbleAlign::Right | BubbleAlign::Left => (galley.size().x + 2.0 * pad_x).min(max_bubble_w),
    };
    let bubble_h = galley.size().y + 2.0 * pad_y;
    let (row_rect, _) = ui.allocate_exact_size(vec2(avail_w, bubble_h), Sense::hover());
    let bx = match align {
        BubbleAlign::Right => row_rect.right() - bubble_w,
        BubbleAlign::Left | BubbleAlign::Full => row_rect.left(),
    };
    let bubble = Rect::from_min_size(pos2(bx, row_rect.top()), vec2(bubble_w, bubble_h));
    let corners = match shape {
        BubbleShape::Theme | BubbleShape::Chat => match align {
            BubbleAlign::Right => Corners { nw: 18.0, ne: 18.0, se: 6.0, sw: 18.0 },
            BubbleAlign::Left => Corners { nw: 18.0, ne: 18.0, se: 18.0, sw: 6.0 },
            BubbleAlign::Full => Corners::from(14.0),
        },
        BubbleShape::Pill => Corners::from(20.0),
        BubbleShape::Card => Corners::from(10.0),
        BubbleShape::Sharp => Corners::from(4.0),
        BubbleShape::Minimal => Corners::from(surface.ctrl_radius.min(6.0)),
    };

    let p = ui.painter();
    let bw = surface.border_width.max(1.5);
    if shape == BubbleShape::Minimal {
        let wash = fade(accent, if t.dark { 0.14 } else { 0.11 });
        fx::fill_rrect(p, bubble, corners, Fill::Solid(wash));
        let bar = match align {
            BubbleAlign::Right => Rect::from_min_max(pos2(bubble.right() - 3.5, bubble.top()), bubble.max),
            BubbleAlign::Left | BubbleAlign::Full => Rect::from_min_max(bubble.min, pos2(bubble.left() + 3.5, bubble.bottom())),
        };
        p.rect_filled(bar, 1.5, accent);
    } else if style == BubbleStyle::Soft {
        fx::fill_rrect(p, bubble, corners, Fill::Solid(t.fx.glass));
        fx::fill_rrect(p, bubble, corners, Fill::Solid(fade(accent, if t.dark { 0.18 } else { 0.12 })));
        fx::ring(p, bubble, corners, bw, |_| fade(accent, 0.55));
        if trim {
            fx::paper_slash_trim(p, bubble.shrink(bw), t.fx.agent[0], align == BubbleAlign::Right);
        }
    } else if style == BubbleStyle::Outlined {
        fx::fill_rrect(p, bubble, corners, Fill::Solid(fade(t.fx.glass_strong, 0.72)));
        fx::ring(p, bubble, corners, bw, |_| accent);
        if trim {
            fx::paper_slash_trim(p, bubble.shrink(bw), t.fx.agent[0], align == BubbleAlign::Right);
        }
    } else {
        let shadow = if let Some(tint) = surface.shadow_tint {
            let [ox, oy] = surface.shadow_offset;
            BoxShadow::new(ox, oy, 14.0, 0.0, tint)
        } else {
            let glow = custom.unwrap_or_else(|| {
                if style == BubbleStyle::Agent { t.fx.agent[1] } else { Color32::from_rgb(70, 50, 210) }
            });
            BoxShadow::new(0.0, 6.0, 20.0, 0.0, fade(glow, 0.30))
        };
        fx::box_shadows(p, bubble, corners, &[shadow]);
        if style == BubbleStyle::Solid || stops.len() < 2 {
            let fill = stops.first().map_or(accent, |s| s.1);
            fx::fill_rrect(p, bubble, corners, Fill::Solid(fill));
        } else {
            fx::fill_rrect(p, bubble, corners, Fill::Linear(t.user_grad.angle, &stops));
        }
        if trim {
            fx::paper_slash_trim(p, bubble.shrink(bw), t.fx.agent[0], align == BubbleAlign::Right);
            fx::ring(p, bubble, corners, bw, |_| t.fx.border_strong);
        } else if surface.glass_strength > 0.05 {
            fx::inset_highlight(p, bubble, corners, 1.0, Color32::from_white_alpha(46));
        }
    }

    let text_pos = pos2(bubble.left() + pad_x, bubble.top() + pad_y);
    if interactive {
        let sel_id = ui.make_persistent_id("user-bubble-text");
        let response = ui.interact(bubble, sel_id, Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
        ui.scope(|ui| {
            ui.visuals_mut().selection.bg_fill = if is_light_fill {
                fade(accent, 0.35)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 96)
            };
            LabelSelectionState::label_text_selection(ui, &response, text_pos, galley, text_color, Stroke::NONE);
        });
    } else {
        p.galley(text_pos, galley, text_color);
    }
}

fn show_user_message(ui: &mut Ui, text: &str, t: &Tokens) {
    show_user_bubble(ui, text, t, true);
}

/// Who an agent message is from: the tab's agent, or `System` for a turn of notes only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Author {
    Agent(BackendKind),
    System,
}

/// Space between messages (mobile `chat.rs:show`, landscape).
const MSG_GAP: f32 = 14.0;

/// `.msg` for everything an agent does in one turn (copied 1:1 from Orbit mobile
/// `android-egui/src/chat.rs:message_view`): `.msg-meta` (28x28 circular avatar + Display 700
/// 14px author), then `.msg-body` 25 px in, with the 2 px `--agent-line` 13 px in on its left.
fn agent_message<R>(ui: &mut Ui, t: &Tokens, author: Author, body: impl FnOnce(&mut Ui) -> R) -> R {
    let is_system = author == Author::System;
    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;

        // .msg-meta: 28x28 circular avatar + Display 700 14px author
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (av_rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            let p = ui.painter();
            let name = match author {
                Author::System => {
                    p.circle_filled(av_rect.center(), 14.0, t.fx.surface_raised);
                    paint_icon(p, Icon::Wrench, av_rect.center(), 14.0, t.ink(Ink::Muted));
                    "System"
                }
                Author::Agent(kind) => {
                    fx::glow_circle(p, av_rect.center(), 14.0, 12.0, fade(t.fx.agent[1], 0.45));
                    gradient_circle(p, av_rect.center(), 14.0, &t.fill_grad());
                    paint_icon(p, Icon::agent(kind), av_rect.center(), 15.0, t.on_fill);
                    kind.label()
                }
            };
            let author_col = if is_system { t.ink(Ink::Muted) } else { t.ink(Ink::Accent) };
            let ag = TITLE.galley(ui, name, author_col);
            let (ar, _) = ui.allocate_exact_size(ag.size(), Sense::hover());
            ui.painter().galley(ar.min, ag, author_col);
        });

        // .msg-body: margin-left 13px, padding-left 12px, border-left 2px --agent-line
        let line_slot = ui.painter().add(Shape::Noop);
        let body_inner = egui::Frame::new()
            .inner_margin(egui::Margin { left: 25, right: 0, top: 0, bottom: 0 })
            .show(ui, |ui| {
                ui.set_width((ui.available_width()).max(60.0));
                ui.spacing_mut().item_spacing.y = 8.0;
                body(ui)
            });

        let brect = body_inner.response.rect;
        let line_x = brect.left() + 13.0;
        let line_col = if is_system { t.border_strong } else { t.line };
        ui.painter().set(
            line_slot,
            Shape::rect_filled(Rect::from_min_max(pos2(line_x, brect.top()), pos2(line_x + 2.0, brect.bottom())), 1.0, line_col),
        );
        body_inner.inner
    })
    .inner
}

/// `.streaming-hint` `.typing-dots` (mobile `message_view`): the agent is working but hasn't
/// answered yet.
fn streaming_hint(ui: &mut Ui, t: &Tokens, fx: Fx, label: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(vec2(30.0, 16.0), Sense::hover());
        fx::typing_dots(ui.painter(), pos2(r.left() + 3.5, r.center().y), t.fx.agent, fx);
        let g = TextStyle::new(Family::Sans, Weight::W400, TEXT_XS).galley(ui, label, t.ink(Ink::Muted));
        let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
        ui.painter().galley(tr.min, g, t.ink(Ink::Muted));
    });
}

/// A turn's tool calls and their parent -> children tree, so a tool part draws its nested
/// sub-agent calls inside its card (mobile `chat.rs:show_tool`).
#[derive(Clone, Copy)]
struct TurnTools<'a> {
    calls: &'a [&'a ToolCallRecord],
    tree: &'a [Vec<usize>],
}

/// One part, open or folded. True when a folded paragraph was clicked open.
#[allow(clippy::too_many_arguments)]
fn part_ui(
    ui: &mut Ui,
    s: &AppState,
    part: Part,
    fold_id: egui::Id,
    folded: bool,
    t: &Tokens,
    fx: Fx,
    guide_cards: &[Rect],
    tools: Option<TurnTools<'_>>,
    cmds: &mut Vec<Cmd>,
) -> bool {
    if let (Kind::Prompt, StreamItem::User { text, delivered, .. }) = (part.kind, &s.items[part.item]) {
        if folded {
            let first = format!("{} …", text.lines().next().unwrap_or_default());
            let color = if *delivered { t.ink(Ink::Accent) } else { t.ink(Ink::Muted) };
            return fold_line(ui, fold_id, &first, false, color);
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
            return fold_line(ui, fold_id, &first, false, t.ink(Ink::Primary));
        }
        markdown::show_avoiding(ui, reply, !*streaming, t, guide_cards);
        return false;
    }
    let paragraph_of = match (part.kind, &s.items[part.item]) {
        (Kind::Note, StreamItem::SystemNote { text, is_error }) => {
            Some((text.clone(), if *is_error { t.danger } else { t.ink(Ink::Muted) }))
        }
        (Kind::Thought, StreamItem::Assistant { thought_expanded, .. }) => {
            // Contiguous thinking between text, one block per gap (see `conversation::parts`).
            let (thought, thought_seconds) = s.thought_group(part.item);
            let label = thought_seconds.map_or_else(|| "Thinking".to_owned(), |secs| format!("Thought for {secs:.1}s"));
            // Mobile's `.thinking-block`: the fold pill, then the tinted box.
            let tone = tool::tone(Category::Search, t).0;
            if chat_fold::show_fold_pill_at(ui, fold_id, *thought_expanded, Icon::Spark, tone, &label) {
                cmds.push(Cmd::ToggleThought(part.item));
            }
            if *thought_expanded {
                egui::Frame::new()
                    .fill(fade(tone, 0.07))
                    .corner_radius(fx::RADIUS_SM)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let style = TextStyle::new(Family::Sans, Weight::W400, TEXT_XS).line_height(1.5);
                        let mut format = style.format(t.ink(Ink::Secondary));
                        format.italics = true;
                        let job = egui::text::LayoutJob::single_section(thought.to_string(), format);
                        ui.add(egui::Label::new(job).wrap());
                    });
            }
            None
        }
        (Kind::Tool(i), _) => {
            let tc = &s.tools[i];
            let nested = tools.and_then(|tt| tt.calls.iter().position(|c| std::ptr::eq(*c, tc)).map(|at| (tt, at)));
            match nested {
                Some((tt, at)) => cmds.extend(tool::card_tree(ui, tt.calls, tt.tree, at, t, fx)),
                None => cmds.extend(tool::card(ui, tc, t, fx)),
            }
            None
        }
        _ => None,
    };
    match paragraph_of {
        Some((text, color)) if folded => {
            let first = format!("{} …", text.lines().next().unwrap_or_default());
            fold_line(ui, fold_id, &first, false, color)
        }
        Some((text, color)) => {
            paragraph(ui, text, color);
            false
        }
        None => false,
    }
}

/// Renders one conversation part with cursor selection, focus ring, and scroll reveal.
#[allow(clippy::too_many_arguments)]
fn draw_part(
    ui: &mut Ui,
    s: &AppState,
    t: &Tokens,
    fx: Fx,
    i: usize,
    part: Part,
    cursor: Option<usize>,
    clicked: bool,
    reading: &mut Reading,
    reading_mode: bool,
    guide_cards: &[Rect],
    tools: Option<TurnTools<'_>>,
    cmds: &mut Vec<Cmd>,
) {
    let lit = cursor == Some(i);
    let folded = reading.folded.contains(&part.item);
    let per_block_markdown = part.kind == Kind::Reply && !folded && !(lit && reading.select.is_some());
    // Keep the click target stable when earlier turns are culled between press and release.
    let fold_id = ui.make_persistent_id(("part-fold", part.item, std::mem::discriminant(&part.kind)));
    let drawn = ui.push_id(("part", i), |ui| {
        if per_block_markdown {
            part_ui(ui, s, part, fold_id, folded, t, fx, guide_cards, tools, cmds)
        } else {
            avoid_guide(ui, guide_cards, |ui| match reading.select.as_mut() {
                Some(grab) if lit => {
                    selectable(ui, conversation::text(s, part), grab, t);
                    false
                }
                _ => part_ui(ui, s, part, fold_id, folded, t, fx, &[], tools, cmds),
            })
            .inner
        }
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
}

/// Opens the fold `id_salt` when conversation-mode navigation lands on one of `parts`.
fn reveal_into(ui: &Ui, id_salt: &str, parts: &[usize], cursor: Option<usize>, reading: &Reading, reading_mode: bool, default_open: bool) {
    if reading_mode && reading.reveal && cursor.is_some_and(|c| parts.contains(&c)) {
        chat_fold::set_open(ui.ctx(), ui.make_persistent_id(id_salt), default_open, true);
    }
}

/// Collapsible skills/tools used section for an assistant turn: regular tools only, sub-agents
/// render in [`subagents_block`] (copied 1:1 from Orbit mobile
/// `agy-pocket/android-egui/src/chat.rs:tools_block`).
#[allow(clippy::too_many_arguments)]
fn tools_block(
    ui: &mut Ui,
    s: &AppState,
    t: &Tokens,
    fx: Fx,
    tool_parts: &[(usize, Part, &ToolCallRecord)],
    tools: TurnTools<'_>,
    split: &ToolPartition,
    cursor: Option<usize>,
    clicked: bool,
    reading: &mut Reading,
    reading_mode: bool,
    guide_cards: &[Rect],
    default_open: bool,
    cmds: &mut Vec<Cmd>,
) {
    let summary = chat_fold::summarize_tool_indices(tools.calls, &split.regular_all);
    let running_tag = (summary.running > 0).then(|| format!("{} running", summary.running));
    let failed_tag = (summary.failed > 0).then(|| format!("{} failed", summary.failed));
    let mut badges = Vec::with_capacity(2);
    if let Some(tag) = &running_tag {
        badges.push(FoldBadge { text: tag, color: t.info });
    }
    if let Some(tag) = &failed_tag {
        badges.push(FoldBadge { text: tag, color: t.danger });
    }
    let parts: Vec<usize> = split.regular_all.iter().map(|&i| tool_parts[i].0).collect();
    reveal_into(ui, "tools-open", &parts, cursor, reading, reading_mode, default_open);
    let open = avoid_guide(ui, guide_cards, |ui| {
        FoldPill {
            id_salt: "tools-open",
            default_open,
            icon: Icon::Wrench,
            tone: tool::tone(Category::Other, t).0,
            label: &summary.label,
            badges: &badges,
            pulse: (summary.running > 0).then_some((t.info, fx)),
        }
        .show(ui)
    })
    .inner;

    if open {
        ui.add_space(8.0);
        tool_cards(ui, s, t, fx, tool_parts, tools, &split.regular_roots, cursor, clicked, reading, reading_mode, guide_cards, cmds);
    }
}

/// Sub-agents section for an assistant turn: active sub-agents always stay visible, finished
/// ones fold under the pill (copied 1:1 from Orbit mobile `chat.rs:subagents_block`).
#[allow(clippy::too_many_arguments)]
fn subagents_block(
    ui: &mut Ui,
    s: &AppState,
    t: &Tokens,
    fx: Fx,
    tool_parts: &[(usize, Part, &ToolCallRecord)],
    tools: TurnTools<'_>,
    split: &ToolPartition,
    cursor: Option<usize>,
    clicked: bool,
    reading: &mut Reading,
    reading_mode: bool,
    guide_cards: &[Rect],
    default_finished_open: bool,
    cmds: &mut Vec<Cmd>,
) {
    let summary = split.subagents_summary(tools.calls);
    let parts: Vec<usize> = split.finished_subagents.iter().map(|&i| tool_parts[i].0).collect();
    reveal_into(ui, "subagents-open", &parts, cursor, reading, reading_mode, default_finished_open);
    let finished_open = avoid_guide(ui, guide_cards, |ui| {
        chat_subagents::show_subagents_fold_header(ui, t, &summary, default_finished_open, fx)
    })
    .inner;
    let visible = split.visible_subagents(finished_open);
    if !visible.is_empty() {
        ui.add_space(8.0);
        tool_cards(ui, s, t, fx, tool_parts, tools, &visible, cursor, clicked, reading, reading_mode, guide_cards, cmds);
    }
}

/// The root tool cards `roots` (indices into the turn's calls), each with its nested calls.
#[allow(clippy::too_many_arguments)]
fn tool_cards(
    ui: &mut Ui,
    s: &AppState,
    t: &Tokens,
    fx: Fx,
    tool_parts: &[(usize, Part, &ToolCallRecord)],
    tools: TurnTools<'_>,
    roots: &[usize],
    cursor: Option<usize>,
    clicked: bool,
    reading: &mut Reading,
    reading_mode: bool,
    guide_cards: &[Rect],
    cmds: &mut Vec<Cmd>,
) {
    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;
        for &root in roots {
            let (part_idx, part, _) = tool_parts[root];
            draw_part(ui, s, t, fx, part_idx, part, cursor, clicked, reading, reading_mode, guide_cards, Some(tools), cmds);
        }
    });
}

/// Collapsible files modified/touched section for an assistant turn (copied 1:1 from Orbit mobile
/// `agy-pocket/android-egui/src/chat.rs:files_block`).
fn files_block(
    ui: &mut Ui,
    t: &Tokens,
    touched: &[FileTouch],
    guide_cards: &[Rect],
    default_mode: FilesFoldMode,
) -> Option<FileOpenRequest> {
    let summary = chat_fold::summarize_files(touched);
    let mode = avoid_guide(ui, guide_cards, |ui| chat_fold::show_files_fold_header(ui, t, &summary, default_mode)).inner;

    let mut open_file = None;
    if mode.shows_any(&summary) {
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            for f in touched.iter().filter(|f| mode.shows_file(f)) {
                if let Some(req) = avoid_guide(ui, guide_cards, |ui| file_row(ui, t, f)).inner {
                    open_file = Some(req);
                }
            }
        });
    }
    open_file
}

/// `.file-row` (copied 1:1 from Orbit mobile `agy-pocket/android-egui/src/chat.rs:file_row`):
/// badge + name/diff + path on left, Edit button on right.
/// Scrolls horizontally inside the pill when the filename/path and action exceed available width.
fn file_row(ui: &mut Ui, t: &Tokens, f: &FileTouch) -> Option<FileOpenRequest> {
    let mut req = None;
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin::same(1)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let avail_w = ui.available_width().max(1.0);
        let row_h = 44.0;

        // Pre-measure text so the row can expand beyond `avail_w` inside a horizontal ScrollArea.
        let (badge_bg, badge_fg) = match f.action {
            "Written" => (fade(t.success, 0.14), t.success),
            "Edited" | "Changed" => (fade(t.warning, 0.14), t.warning),
            _ => (fade(t.info, 0.14), t.info),
        };
        let badge_g = TextStyle::new(Family::Sans, Weight::W600, 11.0).galley(ui, f.action, badge_fg);
        let bw = badge_g.size().x + 14.0;
        let bh = badge_g.size().y + 4.0;

        let name_g = TextStyle::new(Family::Mono, Weight::W600, TEXT_XS).galley(ui, &f.name, t.text);
        let added_g = (f.added > 0).then(|| TextStyle::new(Family::Mono, Weight::W600, 11.0).galley(ui, &format!("+{}", f.added), t.success));
        let removed_g = (f.removed > 0).then(|| TextStyle::new(Family::Mono, Weight::W600, 11.0).galley(ui, &format!("-{}", f.removed), t.danger));
        let path_g = TextStyle::new(Family::Mono, Weight::W400, 11.0).galley(ui, &f.path, t.muted);

        let mut top_w = name_g.size().x;
        if let Some(ag) = &added_g {
            top_w += 6.0 + ag.size().x;
        }
        if let Some(dg) = &removed_g {
            top_w += if added_g.is_some() { 5.0 } else { 6.0 } + dg.size().x;
        }
        let meta_w = top_w.max(path_g.size().x);

        let edit_w = 54.0;
        let content_w = avail_w.max(10.0 + bw + 8.0 + meta_w + 10.0 + edit_w);

        let (viewport, _) = ui.allocate_exact_size(vec2(avail_w, row_h), Sense::hover());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(viewport));
        egui::ScrollArea::horizontal()
            .id_salt(("file-row-scroll", &f.path))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false, true])
            .show(&mut child, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(content_w, row_h), Sense::hover());

                let edit_rect = Rect::from_min_max(pos2(rect.right() - edit_w, rect.top()), rect.max);
                let open_rect = Rect::from_min_max(rect.min, pos2(edit_rect.left(), rect.bottom()));

                let open_resp = ui.interact(open_rect, ui.scope_id().with(("file-open", &f.path)), Sense::click());
                open_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &f.path));
                let edit_resp = ui.interact(edit_rect, ui.scope_id().with(("file-vis", &f.path)), Sense::click());
                edit_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Edit {}", f.name)));

                let p = ui.painter();
                let inner_r = (RADIUS_SM - 1.0) as u8;
                if open_resp.hovered() {
                    p.rect_filled(open_rect, CornerRadius { nw: inner_r, sw: inner_r, ne: 0, se: 0 }, t.fx.surface_raised);
                }

                // .file-badge
                let brect = Rect::from_min_size(pos2(open_rect.left() + 10.0, open_rect.center().y - bh / 2.0), vec2(bw, bh));
                p.rect_filled(brect, bh / 2.0, badge_bg);
                p.galley(brect.center() - badge_g.size() / 2.0, badge_g, badge_fg);

                // .file-meta: name + diffs on top line, path on bottom line
                let meta_left = brect.right() + 8.0;
                let top_y = open_rect.center().y - (name_g.size().y + path_g.size().y + 1.0) / 2.0;

                p.galley(pos2(meta_left, top_y), name_g.clone(), t.text);
                let mut dx = meta_left + name_g.size().x + 6.0;
                if let Some(ag) = added_g {
                    let aw = ag.size().x;
                    let ah = ag.size().y;
                    p.galley(pos2(dx, top_y + (name_g.size().y - ah) / 2.0), ag, t.success);
                    dx += aw + 5.0;
                }
                if let Some(dg) = removed_g {
                    let dh = dg.size().y;
                    p.galley(pos2(dx, top_y + (name_g.size().y - dh) / 2.0), dg, t.danger);
                }
                p.galley(pos2(meta_left, top_y + name_g.size().y + 1.0), path_g, t.muted);

                // Edit button (opens Editor tab)
                let edit_bg = if edit_resp.hovered() { t.fx.surface_hover } else { mix(t.fx.agent[1], 0.14, t.fx.surface) };
                p.rect_filled(edit_rect, CornerRadius { nw: 0, sw: 0, ne: inner_r, se: inner_r }, edit_bg);
                p.vline(edit_rect.left(), edit_rect.y_range(), Stroke::new(1.0, t.line));
                let eg = TextStyle::new(Family::Mono, Weight::W600, TEXT_XS).galley(ui, "Edit", t.accent);
                p.galley(edit_rect.center() - eg.size() / 2.0, eg, t.accent);

                if super::files::terminal_editor_menu(&open_resp.union(edit_resp.clone())) {
                    req = Some(FileOpenRequest { path: f.path.clone(), mode: FileOpenMode::Terminal });
                } else if open_resp.clicked() {
                    req = Some(FileOpenRequest { path: f.path.clone(), mode: FileOpenMode::Default });
                } else if edit_resp.clicked() {
                    req = Some(FileOpenRequest { path: f.path.clone(), mode: FileOpenMode::Visual });
                }
            });
    });

    let rect = inner.response.rect;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(rect, CornerRadius::same(RADIUS_SM as u8), t.fx.surface),
            Shape::rect_stroke(rect, CornerRadius::same(RADIUS_SM as u8), Stroke::new(1.0, t.fx.border), StrokeKind::Inside),
        ]),
    );
    req
}

/// Cached per-turn derived structures (tool partition + extracted file touches with Myers diffs).
struct TurnDerived {
    split: ToolPartition,
    touched: Vec<FileTouch>,
}

fn turn_content_hash(
    s: &AppState,
    turn: &[(usize, Part)],
    tool_parts: &[(usize, Part, &ToolCallRecord)],
) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.backend.hash(&mut h);
    turn.len().hash(&mut h);
    for &(_, part) in turn {
        std::mem::discriminant(&part.kind).hash(&mut h);
        part.item.hash(&mut h);
        if let Some(item) = s.items.get(part.item) {
            match item {
                StreamItem::User { text, delivered, .. } => {
                    text.len().hash(&mut h);
                    text.as_bytes().get(..32).hash(&mut h);
                    delivered.hash(&mut h);
                }
                StreamItem::Assistant { thought, thought_expanded, markdown, streaming, .. } => {
                    if part.kind == Kind::Thought {
                        let (grouped, secs) = s.thought_group(part.item);
                        grouped.len().hash(&mut h);
                        secs.map(f32::to_bits).hash(&mut h);
                    } else {
                        thought.len().hash(&mut h);
                    }
                    thought_expanded.hash(&mut h);
                    markdown.len().hash(&mut h);
                    markdown.as_bytes().get(markdown.len().saturating_sub(32)..).hash(&mut h);
                    streaming.hash(&mut h);
                }
                StreamItem::SystemNote { text, is_error } => {
                    text.len().hash(&mut h);
                    is_error.hash(&mut h);
                }
                StreamItem::ToolInline { .. } => {}
            }
        }
    }
    tool_parts.len().hash(&mut h);
    for &(_, _, tc) in tool_parts {
        tc.id.hash(&mut h);
        tc.title.hash(&mut h);
        std::mem::discriminant(&tc.kind).hash(&mut h);
        std::mem::discriminant(&tc.status).hash(&mut h);
        tc.raw_input.len().hash(&mut h);
        tc.raw_output.len().hash(&mut h);
        tc.diff_preview.as_deref().map(str::len).hash(&mut h);
        tc.locations.len().hash(&mut h);
        tc.parent_id.hash(&mut h);
        tc.agent_text.as_deref().map(str::len).hash(&mut h);
        tc.expanded.hash(&mut h);
    }
    let turn_key = turn
        .iter()
        .find(|(_, p)| p.kind == Kind::Prompt)
        .map(|(_, p)| p.item)
        .unwrap_or(usize::MAX);
    if let Some(changed) = s.turn_changed_files.get(&turn_key) {
        changed.hash(&mut h);
    }
    h.finish()
}

/// The parts grouped into turns, with collapsible skills/tools and files modified sections.
#[allow(clippy::too_many_arguments)]
fn stream_parts(
    ui: &mut Ui,
    s: &AppState,
    t: &Tokens,
    reading: &mut Reading,
    reading_mode: bool,
    guide_cards: &[Rect],
    fold: FoldDefaults,
    out: &mut StreamOutput,
) {
    let fx = Fx::at(ui.input(|i| i.time), Fx::mode(ui.ctx()));
    let list = parts(s);
    let cursor = reading.at(list.len());
    let clicked = ui.input(|i| i.pointer.primary_clicked());

    // Split `list` into turns: every `Kind::Prompt` starts a new turn.
    let mut turns: Vec<Vec<(usize, Part)>> = Vec::new();
    for (idx, part) in list.into_iter().enumerate() {
        if part.kind == Kind::Prompt || turns.is_empty() {
            turns.push(Vec::new());
        }
        turns.last_mut().expect("non-empty").push((idx, part));
    }

    let hint = waiting(s).then(|| s.thinking_label());
    if turns.is_empty()
        && let Some(label) = hint
    {
        avoid_guide(ui, guide_cards, |ui| agent_message(ui, t, Author::Agent(s.backend), |ui| streaming_hint(ui, t, fx, label)));
        ui.add_space(MSG_GAP);
    }
    let last_turn = turns.len().saturating_sub(1);
    let clip = ui.clip_rect();
    let avail_w = ui.available_width();
    let avail_w_q = (avail_w * 2.0).round() as i32;
    let fold_key = (fold.tools_expanded, fold.subagents_expanded, fold.files_mode as u8);
    let guide_sig = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for g in guide_cards {
            ((g.left() * 2.0).round() as i32).hash(&mut h);
            ((g.bottom() * 2.0).round() as i32).hash(&mut h);
        }
        h.finish()
    };

    for (turn_idx, turn) in turns.into_iter().enumerate() {
        let mut tool_parts: Vec<(usize, Part, &ToolCallRecord)> = Vec::new();
        let mut cursor_in_turn = false;
        let mut folded_bits = 0u64;
        for (bit, &(part_idx, part)) in turn.iter().enumerate() {
            if cursor == Some(part_idx) {
                cursor_in_turn = true;
            }
            if reading.folded.contains(&part.item) {
                folded_bits |= 1u64 << (bit.min(63));
            }
            if let Kind::Tool(ti) = part.kind
                && let Some(tc) = s.tools.get(ti)
            {
                tool_parts.push((part_idx, part, tc));
            }
        }

        let content_hash = turn_content_hash(s, &turn, &tool_parts);
        let height_id = ui.scope_id().with(("turn-height", turn_idx));
        let top = ui.cursor().top();
        let height_key = (content_hash, avail_w_q, fold_key, t.dark, folded_bits, guide_sig);
        let is_live = (turn_idx == last_turn && s.turn_active) || (reading_mode && cursor_in_turn) || (cursor_in_turn && reading.select.is_some());

        // Viewport culling for completed off-screen turns: preserve exact scroll height without
        // rebuilding bubbles, shadows, markdown, tool cards, or file lists outside the viewport.
        if !is_live
            && let Some((cached_key, cached_h)) =
                ui.data(|d| d.get_temp::<((u64, i32, (bool, bool, u8), bool, u64, u64), f32)>(height_id))
            && cached_key == height_key
            && cached_h > 0.0
        {
            let bottom = top + cached_h;
            if bottom < clip.top() - 240.0 || top > clip.bottom() + 240.0 {
                ui.allocate_space(vec2(avail_w, cached_h));
                continue;
            }
        }

        let turn_key = turn
            .iter()
            .find(|(_, p)| p.kind == Kind::Prompt)
            .map(|(_, p)| p.item)
            .unwrap_or(usize::MAX);
        let turn_start_y = ui.cursor().top();
        let mut body_parts = Vec::new();

        for (part_idx, part) in turn {
            match part.kind {
                Kind::Prompt => {
                    draw_part(ui, s, t, fx, part_idx, part, cursor, clicked, reading, reading_mode, guide_cards, None, &mut out.cmds);
                    ui.add_space(MSG_GAP);
                }
                Kind::Tool(_) => {}
                Kind::Thought | Kind::Reply | Kind::Note => body_parts.push((part_idx, part)),
            }
        }

        let hint = hint.filter(|_| turn_idx == last_turn);
        let notes_only = tool_parts.is_empty()
            && hint.is_none()
            && body_parts.iter().all(|(_, p)| p.kind == Kind::Note);
        if notes_only && body_parts.is_empty() {
            let total_h = (ui.cursor().top() - turn_start_y).max(0.0);
            ui.data_mut(|d| d.insert_temp(height_id, (height_key, total_h)));
            continue;
        }
        let author = if notes_only { Author::System } else { Author::Agent(s.backend) };

        let records: Vec<&ToolCallRecord> = tool_parts.iter().map(|(_, _, tc)| *tc).collect();
        let derived_id = ui.scope_id().with(("turn-derived", turn_idx));
        let derived = if let Some((cached_hash, cached)) =
            ui.data(|d| d.get_temp::<(u64, Arc<TurnDerived>)>(derived_id))
            && cached_hash == content_hash
        {
            cached
        } else {
            let mut turn_markdown = String::new();
            for &(_, part) in &body_parts {
                if part.kind == Kind::Reply
                    && let Some(StreamItem::Assistant { markdown, .. }) = s.items.get(part.item)
                {
                    if !turn_markdown.is_empty() {
                        turn_markdown.push('\n');
                    }
                    turn_markdown.push_str(markdown);
                }
            }
            let split = ToolPartition::partition(&records);
            let shell_changed = s
                .turn_changed_files
                .get(&turn_key)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let touched =
                chat_files::extract_from_records_with_changed(&records, &turn_markdown, shell_changed);
            let val = Arc::new(TurnDerived { split, touched });
            ui.data_mut(|d| d.insert_temp(derived_id, (content_hash, val.clone())));
            val
        };
        let split = &derived.split;
        let touched = &derived.touched;
        let tools = TurnTools { calls: &records, tree: &split.tree };

        // Everything the agent did in the turn, under its avatar and name, along its line.
        let message = ui.push_id(("turn-message", turn_idx), |ui| {
            agent_message(ui, t, author, |ui| {
                if split.has_regular_tools() {
                    ui.push_id(("turn-tools", turn_idx), |ui| {
                        tools_block(
                            ui,
                            s,
                            t,
                            fx,
                            &tool_parts,
                            tools,
                            split,
                            cursor,
                            clicked,
                            reading,
                            reading_mode,
                            guide_cards,
                            fold.tools_expanded,
                            &mut out.cmds,
                        );
                    });
                }

                for (part_idx, part) in body_parts {
                    draw_part(ui, s, t, fx, part_idx, part, cursor, clicked, reading, reading_mode, guide_cards, None, &mut out.cmds);
                }

                if split.has_subagents() {
                    ui.push_id(("turn-subagents", turn_idx), |ui| {
                        subagents_block(
                            ui,
                            s,
                            t,
                            fx,
                            &tool_parts,
                            tools,
                            split,
                            cursor,
                            clicked,
                            reading,
                            reading_mode,
                            guide_cards,
                            fold.subagents_expanded,
                            &mut out.cmds,
                        );
                    });
                }

                let mut open_file = None;
                if !touched.is_empty() {
                    open_file = ui
                        .push_id(("turn-files", turn_idx), |ui| files_block(ui, t, touched, guide_cards, fold.files_mode))
                        .inner;
                }

                if let Some(label) = hint {
                    avoid_guide(ui, guide_cards, |ui| streaming_hint(ui, t, fx, label));
                }
                open_file
            })
        });
        if let Some(req) = message.inner {
            out.open_file = Some(req);
        }
        ui.add_space(MSG_GAP);
        let total_h = (ui.cursor().top() - turn_start_y).max(0.0);
        ui.data_mut(|d| d.insert_temp(height_id, (height_key, total_h)));
    }
}

/// Whether the agent is working but hasn't started to answer.
fn waiting(s: &AppState) -> bool {
    s.turn_active
        && !matches!(s.items.last(), Some(StreamItem::Assistant { markdown, .. }) if !markdown.trim().is_empty())
}

pub fn id(tab: u64) -> egui::Id {
    egui::Id::unique("acrux-stream").with(tab)
}

/// Draw the conversation over all of `ui`. Returns commands and any clicked file open request.
#[allow(clippy::too_many_arguments)]
pub fn conversation(
    ui: &mut Ui,
    s: &AppState,
    t: &Tokens,
    follow_id: egui::Id,
    reading: &mut Reading,
    reading_mode: bool,
    fold: FoldDefaults,
    show_inline_plan: bool,
) -> StreamOutput {
    let mut out = StreamOutput::default();
    let edit_state_id = follow_id.with("queue-edit");
    let mut queue_edit = ui.ctx().data(|data| data.get_temp::<QueueEdit>(edit_state_id));
    if queue_edit.as_ref().is_some_and(|edit| !s.queued_prompts.iter().any(|q| q.id == edit.id && !q.steered)) {
        queue_edit = None;
        out.queue_edit_expired = true;
    }
    let area = ui.max_rect();
    let fit = super::mode::guide_fit(ui.ctx());
    let overlapping: Vec<Rect> = super::mode::guide_cards(ui.ctx())
        .into_iter()
        .filter(|g| g.expand(S2).intersects(area))
        .collect();
    let min_guide_left = overlapping.iter().map(|g| g.left()).reduce(f32::min);
    let guide_bottom = overlapping.iter().map(|g| g.bottom()).fold(area.top(), f32::max);
    let shrink_mode = fit == fx::GuideFit::Shrink && !overlapping.is_empty();
    let below_guide = !shrink_mode && min_guide_left.is_some_and(|left| !fits_beside_guide(area.left(), left));
    let mut view = area;
    if shrink_mode {
        view = fx::largest_clear_rect(area, &overlapping, S2);
    } else if below_guide {
        view.min.y = (guide_bottom + S2).min(area.bottom());
    }
    let active_guide: &[Rect] = if shrink_mode || below_guide { &[] } else { &overlapping };
    let layer_id = ui.painter().layer_id();
    let start_idx = ui.ctx().graphics(|g| g.get(layer_id).map_or(0, |l| l.next_idx().0));
    let mut queue_top = None;
    let mut view_ui = ui.new_child(egui::UiBuilder::new().max_rect(view));
    view_ui.set_clip_rect(view.intersect(ui.clip_rect()));
    if show_inline_plan && !s.plan.is_empty() {
        let fx = Fx::at(view_ui.input(|i| i.time), Fx::mode(view_ui.ctx()));
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: S3 as i8,
                right: S3 as i8,
                top: if below_guide || shrink_mode { S2 as i8 } else { S3 as i8 },
                bottom: S2 as i8,
            })
            .show(&mut view_ui, |ui| {
                ui.set_width(ui.available_width());
                avoid_guide(ui, active_guide, |ui| {
                    super::inspector::inline_steps(ui, &s.plan, t, fx, follow_id);
                });
            });
    }
    egui::ScrollArea::vertical()
        .id_salt(follow_id)
        .auto_shrink([false, false])
        .stick_to_bottom(!s.items.is_empty())
        .show(&mut view_ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(S3 as i8, 0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                super::commands::scroll_conversation(ui);
                ui.add_space(if below_guide || shrink_mode { S2 } else { S4 });
                problems(ui, s, t, active_guide);
                if s.items.is_empty() {
                    if let Some(left) = min_guide_left.filter(|_| !active_guide.is_empty()) {
                        let left_w = left - S2 - ui.cursor().left();
                        if left_w >= 420.0 {
                            let cmds = ui
                                .allocate_ui(vec2(left_w, 0.0), |ui| {
                                    ui.set_width(left_w);
                                    home::show(ui, s, t)
                                })
                                .inner;
                            out.cmds.extend(cmds);
                        } else {
                            let pad = (guide_bottom + S2 - ui.cursor().top()).max(0.0);
                            ui.add_space(pad);
                            out.cmds.extend(home::show(ui, s, t));
                        }
                    } else {
                        out.cmds.extend(home::show(ui, s, t));
                    }
                }
                stream_parts(ui, s, t, reading, reading_mode, active_guide, fold, &mut out);
                for (index, prompt) in s.queued_prompts.iter().enumerate() {
                    let editing = queue_edit.as_ref().is_some_and(|edit| edit.id == prompt.id);
                    let row = ui
                        .push_id(("queued", &prompt.id), |ui| {
                            avoid_guide(ui, active_guide, |ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    if let Some(edit) = queue_edit.as_mut().filter(|edit| edit.id == prompt.id) {
                                        let field = egui::Frame::new()
                                            .inner_margin(egui::Margin::symmetric(12, 10))
                                            .corner_radius(8)
                                            .fill(t.raised)
                                            .stroke(Stroke::new(1.0, t.ramp[1]))
                                            .shadow(egui::Shadow { offset: [0, 0], blur: 0, spread: 3, color: t.soft[0] })
                                            .show(ui, |ui| {
                                                ui.add(egui::TextEdit::multiline(&mut edit.text)
                                                    .id_salt("queue-editor")
                                                    .hint_text(egui::RichText::new("Queued message").color(t.muted))
                                                    .font(egui::FontId::proportional(15.0))
                                                    .text_color(t.text)
                                                    .desired_width(f32::INFINITY)
                                                    .desired_rows(2)
                                                    .frame(egui::Frame::NONE))
                                            }).inner;
                                        if std::mem::take(&mut edit.focus) {
                                            field.request_focus();
                                        }
                                        let actions = [
                                            (Btn::Primary, "Save", !edit.text.trim().is_empty()),
                                            (Btn::Ghost, "Cancel", true),
                                        ];
                                        let clicked = queued_actions(ui, t, None, &actions);
                                        let (save, cancel) = (clicked == Some("Save"), clicked == Some("Cancel"));
                                        if save {
                                            out.cmds.push(Cmd::EditQueued { id: edit.id.clone(), text: edit.text.clone() });
                                        }
                                        if save || cancel {
                                            queue_edit = None;
                                        }
                                    } else {
                                        show_user_message(ui, &prompt.text, t);
                                        let edit = (Btn::Secondary, "Edit", queue_edit.is_none());
                                        let actions: &[_] = if prompt.steered { &[] } else { std::slice::from_ref(&edit) };
                                        if queued_actions(ui, t, Some("Queued"), actions).is_some() {
                                            queue_edit = Some(QueueEdit { id: prompt.id.clone(), text: prompt.text.clone(), focus: true });
                                            ui.ctx().request_repaint();
                                        }
                                    }
                                });
                            })
                            .response
                            .rect
                        })
                        .inner
                        .intersect(ui.clip_rect());
                    if row.is_positive() && queue_top.is_none() {
                        queue_top = Some(row.top().floor());
                    }
                    if !editing || index + 1 < s.queued_prompts.len() {
                        ui.add_space(MSG_GAP);
                    }
                }
                ui.add_space(S2);
            });
        });
    if !active_guide.is_empty() {
        let notched = fx::NotchedSurface::compute(area, active_guide, 0.0);
        if notched.is_notched() || notched.bands.len() > 1 {
            fx::clip_shapes_to_bands(ui.ctx(), layer_id, start_idx, &notched.bands);
        }
    }
    super::mode::set_stream_bounds(ui.ctx(), follow_id, area.bottom(), queue_top);
    ui.ctx().data_mut(|data| {
        if let Some(edit) = queue_edit {
            data.insert_temp(edit_state_id, edit);
        } else {
            data.remove::<QueueEdit>(edit_state_id);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::{config::AppConfig, theme::Theme};

    #[test]
    fn thought_click_survives_changes_to_widget_order() {
        let ctx = egui::Context::default();
        let tokens = Tokens::build(&Theme::deep_space(), None, 0.0, 1.0);
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.items.push(StreamItem::Assistant {
            thought: "Check the transcript.".into(),
            thought_expanded: false,
            thought_seconds: Some(1.0),
            markdown: String::new(),
            streaming: true,
            elapsed_secs: None,
        });
        let part = Part { item: 0, kind: Kind::Thought };
        let mut reading = Reading::default();
        let pos = pos2(28.0, 16.0);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut time = 0.0;
        let mut frame = |state: &AppState, id_offset, events| {
            time += 0.025;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640.0, 480.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut cmds = Vec::new();
            ctx.run_ui(input, |ui| {
                ui.skip_ahead_auto_ids(id_offset);
                draw_part(ui, state, &tokens, Fx::at(time, Fx::mode(ui.ctx())), 0, part, None, false, &mut reading, false, &[], None, &mut cmds);
            })
            .textures_delta
            .clear();
            cmds
        };

        for open in [false, true] {
            let StreamItem::Assistant { thought_expanded, .. } = &mut state.items[0] else { unreachable!() };
            *thought_expanded = open;
            frame(&state, 0, vec![egui::Event::PointerMoved(pos)]);
            assert!(frame(&state, 0, vec![button(true)]).is_empty());
            assert!(frame(&state, 1, vec![]).is_empty());
            assert!(matches!(frame(&state, 1, vec![button(false)]).as_slice(), [Cmd::ToggleThought(0)]));
        }
    }

    fn collect_text_y(shape: &Shape, out: &mut Vec<(String, f32)>) {
        match shape {
            Shape::Text(t) => out.push((t.galley.text().to_owned(), t.pos.y)),
            Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_text_y(s, out)),
            _ => {}
        }
    }

    #[test]
    fn thinking_windows_render_after_tools_and_between_text() {
        use crate::orbit::acp::{ToolCallKind, ToolCallStatus};
        use std::time::Instant;

        let ctx = egui::Context::default();
        let tokens = Tokens::build(&Theme::deep_space(), None, 0.0, 1.0);
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.tools.push(ToolCallRecord {
            id: "tool-1".into(),
            title: "Read file".into(),
            kind: ToolCallKind::Read,
            status: ToolCallStatus::Completed,
            raw_input: String::new(),
            raw_output: String::new(),
            diff_preview: None,
            locations: Vec::new(),
            parent_id: None,
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: Some(12),
            expanded: false,
        });
        state.items = vec![
            StreamItem::User { text: "check it".into(), timestamp: String::new(), delivered: true },
            StreamItem::Assistant {
                thought: "initial thought".into(),
                thought_expanded: false,
                thought_seconds: Some(1.5),
                markdown: "First reply paragraph".into(),
                streaming: false,
                elapsed_secs: None,
            },
            StreamItem::ToolInline { tool_call_id: "tool-1".into() },
            StreamItem::Assistant {
                thought: "follow-up thought".into(),
                thought_expanded: false,
                thought_seconds: Some(0.8),
                markdown: "Second reply paragraph".into(),
                streaming: false,
                elapsed_secs: None,
            },
        ];

        let mut reading = Reading::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(720.0, 600.0))),
            time: Some(0.1),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let mut stream_out = StreamOutput::default();
            stream_parts(ui, &state, &tokens, &mut reading, false, &[], FoldDefaults::default(), &mut stream_out);
        });
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            collect_text_y(&clipped.shape, &mut texts);
        }
        out.textures_delta.clear();

        let y_of = |needle: &str| {
            texts
                .iter()
                .find(|(text, _)| text.contains(needle))
                .map(|(_, y)| *y)
                .unwrap_or_else(|| panic!("missing {needle:?} in {texts:?}"))
        };

        let tools_y = y_of("1 tool used");
        let thought_1_y = y_of("Thought for 1.5s");
        let reply_1_y = y_of("First reply paragraph");
        let thought_2_y = y_of("Thought for 0.8s");
        let reply_2_y = y_of("Second reply paragraph");

        assert!(tools_y < thought_1_y, "tools ({tools_y}) should sit above first thinking ({thought_1_y})");
        assert!(thought_1_y < reply_1_y, "first thinking ({thought_1_y}) should sit above first reply ({reply_1_y})");
        assert!(reply_1_y < thought_2_y, "second thinking ({thought_2_y}) should sit below first reply ({reply_1_y})");
        assert!(thought_2_y < reply_2_y, "second thinking ({thought_2_y}) should sit above second reply ({reply_2_y})");
    }
}
