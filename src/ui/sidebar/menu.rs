//! "Commands & keys": a settings-style menu that takes over the sidebar (F1, `/keys`). It lists
//! `ui::commands` by group, then the agent's own commands; type to filter, ↑/↓ and Enter run a
//! row, Esc closes.

use egui::{Align, Id, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{Act, View};
use crate::ui::commands::{self, COMMANDS, Group, Run};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{galley, gradient_rect, one_line, text_left};
use crate::ui::typography::{CODE_LINE, HEADING, INPUT, ITEM, META, TAG};
use crate::ui::widgets::{R_CTRL, focus_ring, hairline, icon_button, section_label};

const HEAD_H: f32 = 56.0;
const SEARCH_H: f32 = 34.0;
const ROW_H: f32 = 42.0;
const GROUP_H: f32 = 26.0;

/// What the open menu remembers.
#[derive(Debug, Clone)]
pub struct Menu {
    pub query: String,
    /// The keyboard row among the runnable ones.
    pub index: usize,
    /// Focus the filter field on the next frame (once: asking again would drop egui's lock on
    /// the arrow keys).
    grab: bool,
    reveal: bool,
}

impl Default for Menu {
    fn default() -> Self {
        Self { query: String::new(), index: 0, grab: true, reveal: false }
    }
}

struct Row {
    /// `None` for the agent's own commands.
    group: Option<Group>,
    title: String,
    slash: String,
    key: String,
    /// What Enter or a click does; `None` rows only inform.
    act: Option<Act>,
}

fn rows(v: &View<'_>, query: &str) -> Vec<Row> {
    let needle = query.trim().to_lowercase();
    let matches = |parts: [&str; 3]| needle.is_empty() || parts.iter().any(|p| p.to_lowercase().contains(&needle));
    let app = COMMANDS.iter().filter_map(|c| {
        let key = commands::key_label(c);
        matches([c.title, c.slash, &key]).then(|| Row {
            group: Some(c.group),
            title: c.title.to_owned(),
            slash: c.slash.to_owned(),
            key,
            act: (c.run != Run::Info && c.run != Run::Keys).then(|| Act::RunApp(c.slash.to_owned())),
        })
    });
    let agent = v.state.as_deref().map(|s| s.slash_commands.as_slice()).unwrap_or_default();
    let agent = agent.iter().enumerate().filter_map(|(i, c)| {
        let slash = format!("/{}", c.name);
        (commands::find(&slash).is_none() && matches([&c.description, &slash, ""])).then(|| Row {
            group: None,
            title: c.description.clone(),
            slash,
            key: String::new(),
            act: Some(Act::Command(i)),
        })
    });
    app.chain(agent).collect()
}

fn search_id() -> Id {
    Id::unique("acrux-keys-search")
}

/// The menu's keys, read before its filter field. `focused`: the sidebar has the app's focus.
pub fn keys(ui: &Ui, menu: &mut Menu, v: &View<'_>, focused: bool) -> Vec<Act> {
    let typing_here = ui.memory(|m| m.has_focus(search_id()));
    // Escape has already taken egui's focus off the field by now.
    if !(typing_here || focused && !ui.ctx().egui_wants_keyboard_input()) {
        return Vec::new();
    }
    let take = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    if take(Key::Escape) {
        return vec![Act::CloseMenu];
    }
    let rows = rows(v, &menu.query);
    let runnable: Vec<&Act> = rows.iter().filter_map(|r| r.act.as_ref()).collect();
    let last = runnable.len().saturating_sub(1);
    if take(Key::ArrowUp) {
        menu.index = menu.index.min(last).saturating_sub(1);
        menu.reveal = true;
    }
    if take(Key::ArrowDown) {
        menu.index = (menu.index + 1).min(last);
        menu.reveal = true;
    }
    match runnable.get(menu.index.min(last)) {
        Some(act) if take(Key::Enter) => vec![(*act).clone()],
        _ => Vec::new(),
    }
}

/// Draws the menu over the whole panel (`inner` is its padded area).
pub fn draw(ui: &mut Ui, inner: Rect, menu: &mut Menu, v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), HEAD_H));
    let title = HEADING.galley(ui, "Commands & keys", t.text);
    text_left(ui.painter(), title, head.left(), head.center().y, t.text);
    let close = Rect::from_center_size(pos2(head.right() - 15.0, head.center().y), vec2(32.0, 32.0));
    if icon_button(ui, close, "Close (Esc or F1)", Icon::Menu, 17.0, true, t).clicked() {
        acts.push(Act::CloseMenu);
    }

    let search = Rect::from_min_size(pos2(inner.left(), head.bottom()), vec2(inner.width(), SEARCH_H));
    ui.painter().rect_filled(search, R_CTRL, t.raised);
    ui.painter().rect_stroke(search, R_CTRL, Stroke::new(1.0, t.border), StrokeKind::Inside);
    paint_icon(ui.painter(), Icon::Search, pos2(search.left() + 15.0, search.center().y), 13.0, t.muted);
    let field = Rect::from_min_max(pos2(search.left() + 28.0, search.top() + 8.0), pos2(search.right() - 8.0, search.bottom() - 6.0));
    let edit = egui::TextEdit::singleline(&mut menu.query)
        .id(search_id())
        .font(INPUT.font_id())
        .text_color(t.text)
        .hint_text(egui::RichText::new("Filter").font(INPUT.font_id()).color(t.muted))
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .desired_width(field.width());
    if ui.put(field, edit).changed() {
        menu.index = 0;
        menu.reveal = true;
    }
    if std::mem::take(&mut menu.grab) {
        ui.memory_mut(|m| m.request_focus(search_id()));
    }

    let top = search.bottom() + 8.0;
    hairline(ui, inner.left()..=inner.right(), top, t);
    let body = Rect::from_min_max(pos2(inner.left(), top + 1.0), inner.max);
    let rows = rows(v, &menu.query);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("acrux-keys-body"));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("acrux-keys-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        if rows.is_empty() {
            ui.add_space(8.0);
            ui.label(egui::RichText::new("No command matches").font(META.font_id()).color(t.muted));
        }
        let mut group = None;
        let mut runnable = 0;
        for (i, row) in rows.iter().enumerate() {
            if i == 0 || row.group != group {
                group = row.group;
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), GROUP_H), Sense::hover());
                let label = group.map_or("Agent commands", Group::label);
                section_label(ui, rect.left() + 4.0, rect.center().y + 3.0, None, label, false, t);
            }
            let lit = row.act.is_some() && runnable == menu.index;
            runnable += usize::from(row.act.is_some());
            let sense = if row.act.is_some() { Sense::click() } else { Sense::hover() };
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 2.0, ROW_H), sense);
            if lit && menu.reveal {
                r.scroll_to_me(Some(Align::Center));
            }
            if ui.is_rect_visible(rect) {
                paint_row(ui, rect, row, lit, row.act.is_some() && r.hovered(), v);
            }
            let r = r.on_hover_text(format!("{}\n{} {}", row.title, row.slash, row.key).trim().to_owned());
            if r.clicked() && let Some(act) = &row.act {
                acts.push(act.clone());
            }
        }
        ui.add_space(8.0);
    });
    menu.reveal = false;
}

/// Title over its `/command`, the key in a cap on the right.
fn paint_row(ui: &Ui, rect: Rect, row: &Row, lit: bool, hovered: bool, v: &View<'_>) {
    let t = v.t;
    let p = ui.painter();
    if lit {
        gradient_rect(p, rect, R_CTRL, &t.soft_grad());
    } else if hovered {
        p.rect_filled(rect, R_CTRL, t.hover);
    }
    let cy = rect.center().y;
    let left = rect.left() + 6.0;
    let mut right = rect.right() - 6.0;
    if !row.key.is_empty() {
        let g = galley(ui, &row.key, TAG, t.text2);
        let cap = Rect::from_min_max(pos2(right - g.size().x - 12.0, cy - 10.0), pos2(right, cy + 10.0));
        p.rect_filled(cap, 5.0, t.raised);
        p.rect_stroke(cap, 5.0, Stroke::new(1.0, t.border_strong), StrokeKind::Inside);
        text_left(p, g, cap.left() + 6.0, cy, t.text2);
        right = cap.left() - 8.0;
    }
    let two = !row.slash.is_empty();
    let title = one_line(ui, &row.title, ITEM, t.text, right - left);
    text_left(p, title, left, if two { cy - 8.0 } else { cy }, t.text);
    if two {
        let slash = one_line(ui, &row.slash, CODE_LINE, t.accent_strong, right - left);
        text_left(p, slash, left, cy + 9.0, t.accent_strong);
    }
    if lit {
        focus_ring(ui, rect, R_CTRL, t);
    }
}
