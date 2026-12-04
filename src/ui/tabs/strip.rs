//! The tab strip above the conversation: Orbit mobile's `.settings-tab` pills
//! (`android-egui/src/settings_ui.rs`), with the agent's dot, a close button and a "+".
//!
//! Mouse: click selects, middle click closes, double click renames, dragging reorders, right
//! click opens a tab's menu (on "+": pick the agent). The row scrolls when the tabs don't fit.

use crate::ui::terminal;
use egui::text::{CCursor, CCursorRange, CharIndex};
use egui::{Color32, Id, Key, Modifiers, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use super::{TabCmd, mode, rename, run, start_rename};
use crate::orbit::backend::BackendKind;
use crate::prelude::*;
use crate::ui::fx::{self, Fx};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{gradient_rect, one_line, text_left};
use crate::ui::style::Tokens;
use crate::ui::commands;
use crate::ui::mode as mode_pill;
use crate::ui::typography::CONTROL;
use crate::ui::{Acrux, Overlay, Shell, sidebar};

/// The strip's height, `.settings-tab`'s.
pub const HEIGHT: f32 = 32.0;
const RADIUS: f32 = 16.0;
const GAP: f32 = 6.0;
const MIN_W: f32 = 108.0;
const MAX_W: f32 = 200.0;
/// The dot's centre and the label's start, from the pill's left edge.
const DOT_X: f32 = 14.0;
const LABEL_X: f32 = 26.0;
const CLOSE: f32 = 20.0;

pub struct TabStrip {
    pub shell: Shell,
}

impl Component for TabStrip {
    fn ui(&mut self, ui: &mut Ui, cx: &mut ComponentCx<'_>) -> Result<()> {
        let ctx = ui.ctx().clone();
        let (focus_body, keys) = self.shell.with(&ctx, |acrux| {
            let left = mode::keys(ui, acrux);
            let clicked = strip(ui, acrux);
            mode::guide(ui, acrux, &acrux.tokens);
            (left || clicked, std::mem::take(&mut acrux.open_keys))
        });
        if keys {
            cx.emit(commands::action("/keys"));
        }
        if focus_body {
            cx.emit(Action::Focus(Name::from_static("body")));
        }
        Ok(())
    }
}

/// What a pill shows, read before drawing so the loop doesn't borrow `acrux`.
struct Chip {
    id: u64,
    label: String,
    colour: Color32,
    /// A turn runs: the dot pulses.
    busy: bool,
    /// Waiting for the user's permission.
    waiting: bool,
    unread: bool,
    editor: bool,
    terminal: bool,
    files: bool,
    dirty: bool,
    /// The Ctrl+number of a pinned tab.
    pin: Option<usize>,
}

fn chips(acrux: &Acrux) -> Vec<Chip> {
    let t = &acrux.tokens;
    acrux
        .tabs
        .iter()
        .enumerate()
        .map(|(index, tab)| {
            let state = tab.state();
            let s = state.as_deref();
            let own = s.map(|s| acrux.agent_tokens(s.backend).ramp[1]);
            let editor = tab.editor();
            let terminal = tab.terminal().is_some();
            let files = tab.files().is_some();
            Chip {
                id: tab.id,
                label: tab.label(),
                colour: own.unwrap_or(t.ramp[1]),
                busy: s.is_some_and(|s| s.turn_active || s.local_status.is_some()),
                waiting: s.is_some_and(|s| s.pending_permission.is_some()),
                unread: tab.unread,
                editor: editor.is_some(),
                terminal,
                files,
                dirty: editor.is_some_and(|ed| ed.is_dirty()),
                pin: tab.pinned.then_some(index + 1),
            }
        })
        .collect()
}

/// What the pointer asked for; applied after the row is drawn.
enum Act {
    /// A command on the tab at this index (it comes to the front first).
    On(usize, TabCmd),
    Select(usize),
    Move(usize, usize),
    New(Option<BackendKind>),
    NewEditor,
    NewTerminal(terminal::Shell),
    NewFiles,
    Rename(usize),
}

fn strip(ui: &mut Ui, acrux: &mut Acrux) -> bool {
    // A tab closed under the editor takes it along.
    if let Overlay::Rename { tab, .. } = acrux.overlay
        && !acrux.tabs.iter().any(|t| t.id == tab)
    {
        acrux.overlay = Overlay::None;
    }
    if !ui.input(|i| i.pointer.primary_down()) {
        acrux.drag_tab = None;
    }

    let area = ui.max_rect();
    let t = acrux.tokens.clone();
    let chips = chips(acrux);
    let plus_w = HEIGHT;
    let room = (area.width() - plus_w - GAP - mode_pill::PILL_W - GAP).max(0.0);
    let count = chips.len().max(1) as f32;
    let width = ((room - GAP * (count - 1.0)) / count).clamp(MIN_W, MAX_W);
    let used = (count * (width + GAP) - GAP).min(room);

    // Bring the active tab into view when it changes (or the strip's width does).
    let shown_id = Id::unique("acrux-tabs-shown");
    let active_id = acrux.tabs.get(acrux.active).map(|tab| tab.id);
    let cursor = match acrux.overlay {
        Overlay::Tabs { cursor, .. } => Some(cursor),
        _ => None,
    };
    let key = (active_id, chips.len() * 1000 + cursor.map_or(0, |c| c + 1), room.round() as i32);
    let reveal = ui.data(|d| d.get_temp::<(Option<u64>, usize, i32)>(shown_id)) != Some(key);
    ui.data_mut(|d| d.insert_temp(shown_id, key));

    let mut acts = Vec::new();
    let view = Rect::from_min_size(area.min, vec2(used, HEIGHT));
    let mut row = ui.new_child(UiBuilder::new().max_rect(view).id_salt("acrux-tabs"));
    row.set_clip_rect(view.intersect(ui.clip_rect()));
    // The wheel scrolls the row without Shift.
    row.style_mut().always_scroll_the_only_direction = true;
    egui::ScrollArea::horizontal()
        .id_salt("acrux-tabs-scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
        .show(&mut row, |ui| {
            let total = count * (width + GAP) - GAP;
            let (all, _) = ui.allocate_exact_size(vec2(total, HEIGHT), Sense::hover());
            for (index, chip) in chips.iter().enumerate() {
                let x = all.left() + index as f32 * (width + GAP);
                let rect = Rect::from_min_size(pos2(x, all.top()), vec2(width, HEIGHT));
                let active = index == acrux.active;
                if index == cursor.unwrap_or(acrux.active) && reveal {
                    ui.scroll_to_rect(rect, None);
                }
                pill(ui, acrux, &t, rect, index, chip, active, &mut acts);
                if cursor == Some(index) {
                    ui.painter().rect_stroke(rect, RADIUS, Stroke::new(2.0, t.accent), StrokeKind::Inside);
                }
            }
        });

    let plus = Rect::from_min_size(pos2(view.right() + GAP, area.top()), vec2(plus_w, HEIGHT));
    plus_button(ui, &t, plus, &mut acts);
    let right = pos2(area.right() - mode_pill::PILL_W, area.top());
    let pill_rect = Rect::from_min_size(right, vec2(mode_pill::PILL_W, HEIGHT));
    if mode_pill::pill(ui, pill_rect, acrux.mode, &t) {
        acrux.open_keys = true;
    }
    mode_pill::guide(ui, acrux, area);

    let mut focus_body = false;
    for act in acts {
        match act {
            Act::Select(index) => {
                run(acrux, TabCmd::Select(index));
                focus_body = acrux.focused().is_some_and(|t| t.files().is_some());
            }
            Act::On(index, cmd) => {
                acrux.select(index);
                run(acrux, cmd);
            }
            Act::New(backend) => run(acrux, TabCmd::New(backend)),
            Act::NewEditor => run(acrux, TabCmd::NewEditor),
            Act::NewTerminal(shell) => run(acrux, TabCmd::NewTerminal(shell)),
            Act::NewFiles => {
                run(acrux, TabCmd::NewFiles);
                focus_body = true;
            }
            Act::Move(from, to) => {
                acrux.move_tab(from, to);
                acrux.drag_tab = Some(to);
            }
            Act::Rename(index) => {
                acrux.select(index);
                start_rename(acrux, index);
            }
        }
    }
    focus_body
}

#[allow(clippy::too_many_arguments)]
fn pill(
    ui: &mut Ui,
    acrux: &mut Acrux,
    t: &Tokens,
    rect: Rect,
    index: usize,
    chip: &Chip,
    active: bool,
    acts: &mut Vec<Act>,
) {
    let id = Id::unique(("acrux-tab", chip.id));
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, &chip.label));
    let renaming = matches!(acrux.overlay, Overlay::Rename { tab, .. } if tab == chip.id);
    let hovered = ui.rect_contains_pointer(rect);

    let p = ui.painter();
    if active {
        // Opaque under the tint: the strip floats on the sky.
        p.rect_filled(rect, RADIUS, t.raised);
        gradient_rect(p, rect, RADIUS, &t.soft_grad());
        p.rect_stroke(rect, RADIUS, Stroke::new(1.0, t.line), StrokeKind::Inside);
    } else {
        let (fill, border) = if hovered { (t.hover, t.border_strong) } else { (t.glass_side, t.border) };
        p.rect(rect, RADIUS, fill, Stroke::new(1.0, border), StrokeKind::Inside);
    }

    let dot = pos2(rect.left() + DOT_X, rect.center().y);
    if chip.editor {
        let col = if chip.dirty { t.warning } else { chip.colour };
        paint_icon(p, Icon::Code, dot, 13.0, col);
    } else if chip.terminal {
        paint_icon(p, Icon::Terminal, dot, 13.0, chip.colour);
    } else if chip.files {
        paint_icon(p, Icon::Folder, dot, 13.0, chip.colour);
    } else if chip.waiting {
        p.circle_filled(dot, 4.0, t.warning);
        p.circle_stroke(dot, 6.0, Stroke::new(1.0, t.warning));
    } else if chip.busy {
        fx::dot_pulse(p, dot, chip.colour, Fx::at(acrux.sky_clock, Fx::mode(ui.ctx())));
    } else {
        p.circle_filled(dot, 4.0, chip.colour);
        if chip.unread {
            p.circle_stroke(dot, 6.0, Stroke::new(1.5, t.info));
        }
    }

    if renaming {
        name_editor(ui, acrux, t, rect, index, chip.id);
        return;
    }

    let closable = active || hovered;
    let right = rect.right() - if closable { CLOSE + 8.0 } else { 10.0 };
    let fg = if active || hovered { t.text } else { t.text2 };
    let label = match chip.pin {
        Some(n) => format!("{n} · {}", chip.label),
        None => chip.label.clone(),
    };
    let galley = one_line(ui, &label, CONTROL, fg, right - rect.left() - LABEL_X);
    text_left(ui.painter(), galley, rect.left() + LABEL_X, rect.center().y, fg);

    // Registered after the pill, so it takes its own clicks.
    if closable {
        let close = Rect::from_center_size(pos2(rect.right() - CLOSE / 2.0 - 6.0, rect.center().y), vec2(CLOSE, CLOSE));
        let button = ui.interact(close, id.with("close"), Sense::click());
        let label = format!("Close {}", chip.label);
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let colour = if button.hovered() {
            ui.painter().circle_filled(close.center(), CLOSE / 2.0, t.hover);
            t.text
        } else {
            t.muted
        };
        paint_icon(ui.painter(), Icon::Close, close.center(), 11.0, colour);
        if button.on_hover_text("Close tab").clicked() {
            acts.push(Act::On(index, TabCmd::Close));
        }
    }

    if resp.double_clicked() {
        acts.push(Act::Rename(index));
    } else if resp.clicked() {
        acts.push(Act::Select(index));
    }
    if resp.middle_clicked() {
        acts.push(Act::On(index, TabCmd::Close));
    }
    if resp.drag_started_by(egui::PointerButton::Primary) {
        acrux.drag_tab = Some(index);
        acts.push(Act::Select(index));
    }
    // The dragged tab swaps with the one under the pointer.
    if let Some(from) = acrux.drag_tab
        && from != index
        && ui.input(|i| i.pointer.interact_pos()).is_some_and(|at| rect.x_range().contains(at.x))
    {
        acts.push(Act::Move(from, index));
    }
    menu(&resp, index, acts);
}

/// A tab's right-click menu.
fn menu(resp: &Response, index: usize, acts: &mut Vec<Act>) {
    resp.context_menu(|ui| {
        if ui.button("Rename").clicked() {
            acts.push(Act::Rename(index));
        }
        let items = [
            ("Pin or unpin", TabCmd::Pin),
            ("Duplicate", TabCmd::Duplicate),
            ("Move left", TabCmd::Move(-1)),
            ("Move right", TabCmd::Move(1)),
            ("Close", TabCmd::Close),
            ("Close others", TabCmd::CloseOthers),
            ("Close to the right", TabCmd::CloseRight),
        ];
        for (label, cmd) in items {
            if ui.button(label).clicked() {
                acts.push(Act::On(index, cmd));
            }
        }
    });
}

/// The name field in a pill's place: Enter or clicking away keeps it, Esc drops it.
fn name_editor(ui: &mut Ui, acrux: &mut Acrux, t: &Tokens, rect: Rect, index: usize, tab: u64) {
    let id = Id::unique(("acrux-tab-name", tab));
    let started = id.with("started");
    // Read before the field, and before the composer would take them.
    let (enter, escape) = ui.input_mut(|i| {
        (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape))
    });
    let Overlay::Rename { text, .. } = &mut acrux.overlay else { return };
    let field = Rect::from_min_max(pos2(rect.left() + LABEL_X, rect.top() + 6.0), pos2(rect.right() - 10.0, rect.bottom() - 6.0));
    let response = ui.put(
        field,
        egui::TextEdit::singleline(text)
            .id(id)
            .font(CONTROL.font_id())
            .text_color(t.text)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_width(field.width()),
    );
    // Ask for the focus once: asking again would take the arrow keys from the field.
    if !ui.data(|d| d.get_temp::<bool>(started).unwrap_or(false)) {
        response.request_focus();
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let at = |n| CCursor { index: CharIndex(n), prefer_next_row: false };
        state.cursor.set_char_range(Some(CCursorRange::two(at(0), at(text.chars().count()))));
        egui::TextEdit::store_state(ui.ctx(), id, state);
        ui.data_mut(|d| d.insert_temp(started, true));
        return;
    }
    if !(enter || escape || response.lost_focus()) {
        return;
    }
    let name = std::mem::take(text);
    ui.data_mut(|d| d.remove::<bool>(started));
    acrux.overlay = Overlay::None;
    acrux.focus_composer = true;
    // An untouched derived name stays derived (it follows the folder).
    if !escape && acrux.tabs.get(index).is_some_and(|tab| tab.label() != name) {
        rename(acrux, index, &name);
    }
}

/// "+": a tab with the same agent; right click picks the agent.
fn plus_button(ui: &mut Ui, t: &Tokens, rect: Rect, acts: &mut Vec<Act>) {
    let resp = ui.interact(rect, Id::unique("acrux-tab-new"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "New tab"));
    let (fill, colour) = if resp.hovered() { (t.hover, t.text) } else { (t.glass_side, t.text2) };
    ui.painter().rect(rect, RADIUS, fill, Stroke::new(1.0, t.border), StrokeKind::Inside);
    paint_icon(ui.painter(), Icon::Plus, rect.center(), 14.0, colour);
    resp.context_menu(|ui| {
        for kind in sidebar::AGENTS {
            if ui.button(kind.label()).clicked() {
                acts.push(Act::New(Some(kind)));
            }
        }
        ui.separator();
        if ui.button("Editor").clicked() {
            acts.push(Act::NewEditor);
        }
        for shell in terminal::Shell::available() {
            if ui.button(shell.label()).clicked() {
                acts.push(Act::NewTerminal(shell));
            }
        }
        if ui.button("Files").clicked() {
            acts.push(Act::NewFiles);
        }
    });
    if resp.on_hover_text("New tab (right click: pick the agent)").clicked() {
        acts.push(Act::New(None));
    }
}
