//! The new-tab picker used by Tab mode and the plus button's context action.

use egui::{
    Align, Event, Id, Key, PointerButton, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2,
    vec2,
};

use super::{TabCmd, run};
use crate::orbit::backend::BackendKind;
use crate::orbit::state::AppState;
use crate::ui::fx::{self, Env, Floating, Fx, Motion};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::models;
use crate::ui::paint::{gradient_rect, one_line, text_left};
use crate::ui::style::{S2, S3};
use crate::ui::terminal::Shell;
use crate::ui::typography::{CAPTION, CONTROL};
use crate::ui::widgets::focus_ring;
use crate::ui::{Acrux, Overlay, sidebar};

const TILE_H: f32 = 46.0;
const TITLE_H: f32 = 24.0;

struct Choice {
    name: &'static str,
    shortcut: Option<(Key, &'static str)>,
    command: TabCmd,
}

fn choices() -> Vec<Choice> {
    let agent_keys = [(Key::Num1, "1"), (Key::Num2, "2"), (Key::Num3, "3"), (Key::Num4, "4")];
    let mut rows: Vec<_> = sidebar::AGENTS
        .into_iter()
        .zip(agent_keys)
        .map(|(agent, key)| Choice {
            name: agent.label(),
            shortcut: Some(key),
            command: TabCmd::New(Some(agent)),
        })
        .collect();
    rows.extend([
        Choice { name: "Current agent", shortcut: Some((Key::A, "A")), command: TabCmd::New(None) },
        Choice { name: "Editor", shortcut: Some((Key::E, "E")), command: TabCmd::NewEditor },
    ]);
    rows.extend(Shell::available().into_iter().map(|shell| Choice {
        name: shell.label(),
        shortcut: match shell {
            Shell::Default => Some((Key::T, "T")),
            Shell::GitBash => Some((Key::B, "B")),
            _ => None,
        },
        command: TabCmd::NewTerminal(shell),
    }));
    rows.push(Choice { name: "Files", shortcut: Some((Key::F, "F")), command: TabCmd::NewFiles });
    rows
}

fn width(ui: &Ui) -> f32 {
    ui.max_rect().width().clamp(1.0, 420.0)
}

fn columns(ui: &Ui) -> usize {
    if width(ui) >= 252.0 { 2 } else { 1 }
}

pub(super) fn open(acrux: &mut Acrux, return_to: Option<usize>) {
    crate::ui::commands::close_all(acrux);
    acrux.overlay = Overlay::NewTab { index: 0, return_to };
    acrux.focus_composer = false;
    acrux.ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
    acrux.ctx.data_mut(|d| d.remove::<usize>(reveal_id()));
    acrux.ctx.request_repaint();
}

fn close(acrux: &mut Acrux, return_to: Option<usize>) -> bool {
    if let Some(cursor) = return_to {
        acrux.overlay = Overlay::Tabs { cursor };
        false
    } else {
        acrux.overlay = Overlay::None;
        acrux.focus_composer = acrux.focused().is_some_and(|tab| tab.agent().is_some());
        acrux.tool_focused = None;
        true
    }
}

pub(super) fn keys(ui: &Ui, acrux: &mut Acrux) -> bool {
    let Overlay::NewTab { mut index, return_to } = acrux.overlay else { return false };
    let rows = choices();
    let columns = columns(ui);
    index = index.min(rows.len() - 1);
    let mut keys = Vec::new();
    ui.input_mut(|input| {
        input.events.retain(|event| match event {
            Event::Key { key, pressed: true, modifiers, .. }
                if !modifiers.ctrl && !modifiers.command && !modifiers.alt =>
            {
                keys.push((*key, modifiers.shift));
                false
            }
            Event::Text(_) | Event::Paste(_) => false,
            _ => true,
        })
    });
    for (key, shift) in keys {
        let step = match key {
            Key::ArrowUp | Key::K => -(columns as isize),
            Key::ArrowDown | Key::J => columns as isize,
            Key::ArrowLeft | Key::H if index % columns != 0 => -1,
            Key::ArrowRight | Key::L if index % columns + 1 < columns => 1,
            Key::Tab if shift => -1,
            Key::Tab => 1,
            _ => 0,
        };
        if step != 0 {
            index = index.saturating_add_signed(step).min(rows.len() - 1);
        } else if key == Key::Escape {
            close(acrux, return_to);
            return true;
        } else if let Some(choice) = if key == Key::Enter {
            rows.get(index)
        } else {
            rows.iter().find(|row| row.shortcut.is_some_and(|(direct, _)| direct == key))
        } {
            run(acrux, choice.command.clone());
            return true;
        }
    }
    acrux.overlay = Overlay::NewTab { index, return_to };
    false
}

fn reveal_id() -> Id {
    Id::unique("acrux-new-tab-reveal")
}

pub(super) fn show(ui: &Ui, acrux: &mut Acrux) -> bool {
    let open = matches!(acrux.overlay, Overlay::NewTab { .. });
    let p = fx::presence(ui.ctx(), Id::unique("acrux-new-tab"), open, Motion::Float);
    let Overlay::NewTab { index, return_to } = acrux.overlay else { return false };
    let choices = choices();
    let reveal = ui.data_mut(|data| {
        let changed = data.get_temp::<usize>(reveal_id()) != Some(index);
        data.insert_temp(reveal_id(), index);
        changed
    });
    let t = &acrux.tokens;
    let env =
        Env { t: &t.fx, frost: acrux.frost, busy: false, launching: false, fx: Fx::of(ui.ctx()) };
    let strip = ui.max_rect();
    let screen = ui.ctx().content_rect().shrink(S2);
    let top = strip.bottom() + S2;
    let columns = columns(ui);
    let rows = choices.len().div_ceil(columns);
    let content = rows as f32 * TILE_H + rows.saturating_sub(1) as f32 * S2;
    let height =
        (TITLE_H + content + 2.0 * S3).min(screen.height() / 2.0).min(screen.bottom() - top);
    let panel = Rect::from_min_size(pos2(strip.left(), top), vec2(width(ui), height.max(1.0)));
    let state = acrux.active_state();
    let clicked = egui::Area::new(Id::unique("acrux-new-tab-menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(panel.min)
        .constrain(false)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            ui.set_opacity(p.opacity);
            ui.interact(panel, Id::unique("acrux-new-tab-hit"), Sense::click());
            fx::floating(ui.painter(), panel, Floating::WorkspacePopover, &env);
            let inner = panel.shrink(S3);
            let heading = CONTROL.galley(ui, "New tab", t.text);
            text_left(ui.painter(), heading, inner.left(), inner.top() + TITLE_H / 2.0, t.text);
            let view = Rect::from_min_max(pos2(inner.left(), inner.top() + TITLE_H), inner.max);
            let mut list = ui.new_child(UiBuilder::new().max_rect(view));
            list.set_clip_rect(view);
            egui::ScrollArea::vertical()
                .max_height(view.height())
                .auto_shrink([false, false])
                .show(&mut list, |ui| {
                    let mut clicked = None;
                    ui.spacing_mut().item_spacing = vec2(S2, S2);
                    let tile_w =
                        (ui.available_width() - (columns - 1) as f32 * S2) / columns as f32;
                    for (row, group) in choices.chunks(columns).enumerate() {
                        ui.horizontal(|ui| {
                            for (column, choice) in group.iter().enumerate() {
                                let at = row * columns + column;
                                let (rect, response) =
                                    ui.allocate_exact_size(vec2(tile_w, TILE_H), Sense::click());
                                let selected = at == index;
                                response.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::Button,
                                        true,
                                        selected,
                                        choice.name,
                                    )
                                });
                                paint_tile(
                                    ui,
                                    acrux,
                                    state.as_deref(),
                                    rect,
                                    choice,
                                    selected,
                                    response.hovered(),
                                );
                                if selected && reveal {
                                    response.scroll_to_me(Some(Align::Center));
                                }
                                if response.clicked() {
                                    clicked = Some(at);
                                }
                            }
                        });
                    }
                    clicked
                })
                .inner
        })
        .inner;
    let outside = ui.input(|input| {
        input.pointer.any_pressed()
            && !input.pointer.button_clicked(PointerButton::Secondary)
            && input.pointer.interact_pos().is_some_and(|at| !panel.contains(at))
    });
    if let Some(choice) = clicked.and_then(|selected| choices.get(selected)) {
        run(acrux, choice.command.clone());
        true
    } else if outside {
        close(acrux, return_to)
    } else {
        false
    }
}

fn paint_tile(
    ui: &Ui,
    acrux: &Acrux,
    state: Option<&AppState>,
    rect: Rect,
    choice: &Choice,
    selected: bool,
    hovered: bool,
) {
    let agent = match choice.command {
        TabCmd::New(kind) => {
            Some(kind.unwrap_or_else(|| state.map_or(acrux.config.backend, |s| s.backend)))
        }
        _ => None,
    };
    let t = &acrux.tokens;
    let world = agent.map(|kind| acrux.agent_tokens(kind));
    let own = world.as_ref().unwrap_or(t);
    let icon = match choice.command {
        TabCmd::New(_) => Icon::agent(agent.unwrap_or(BackendKind::Agy)),
        TabCmd::NewEditor => Icon::Code,
        TabCmd::NewFiles => Icon::Folder,
        _ => Icon::Terminal,
    };
    let p = ui.painter();
    if selected {
        gradient_rect(p, rect, 8.0, &own.fill_grad());
        focus_ring(ui, rect, 8.0, own);
    } else {
        gradient_rect(
            p,
            rect,
            8.0,
            &own.soft_grad().gamma_multiply(if hovered { 1.0 } else { 0.62 }),
        );
        p.rect_stroke(rect, 8.0, Stroke::new(1.0, own.border), StrokeKind::Inside);
    }
    let caption = agent.map(|kind| models::agent_caption(&acrux.config, state, kind));
    let left = rect.left() + S2;
    let title_y = if caption.is_some() { rect.center().y - 7.0 } else { rect.center().y };
    let fg = if selected { own.on_fill } else { own.accent_strong };
    paint_icon(p, icon, pos2(left + 7.0, title_y), 14.0, fg);
    let name = one_line(ui, choice.name, CONTROL, fg, rect.width() - 3.0 * S2 - 20.0);
    text_left(p, name, left + 20.0, title_y, fg);
    if let Some(caption) = caption {
        let fg = if selected { own.on_fill } else { t.muted };
        let text = one_line(ui, &caption, CAPTION, fg, rect.width() - 2.0 * S2);
        text_left(p, text, left, rect.center().y + 9.0, fg);
    }
    if let Some((_, label)) = choice.shortcut {
        let ink = if selected { own.on_fill } else { t.muted };
        let galley = CAPTION.galley(ui, label, ink);
        let x = rect.right() - S2 - galley.size().x;
        text_left(p, galley, x, title_y, ink);
    }
}
