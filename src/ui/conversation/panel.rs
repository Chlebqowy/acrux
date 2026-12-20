//! The card of skills used and files changed, for the turn (or tool call) under the cursor or
//! the whole conversation. ↑/↓ choose a file, Enter opens it in an editor tab, O in the default
//! app.

use egui::{Align, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::touched::{self, Changed};
use super::{Kind, parts};
use crate::orbit::remote::peer_skills::{Fetch, Loaded};
use crate::orbit::skills::discover;
use crate::orbit::state::{AppState, StreamItem, ToolCallRecord};
use crate::ui::icons::Icon;
use crate::ui::paint::{path_tail, text_left};
use crate::ui::style::{S2, Tokens};
use crate::ui::typography::{CODE_LINE, Ink, META, PATH, TEXT, TITLE};
use crate::ui::widgets::{self, Btn, focus_ring, section_label};
use crate::ui::{Acrux, files};

const WIDTH: f32 = 360.0;
const ROW: f32 = 26.0;

#[derive(Debug, Default)]
pub struct Panel {
    /// The whole conversation rather than what the cursor is on.
    whole: bool,
    /// The keyboard's file row.
    index: usize,
    reveal: bool,
    /// The agent's skill names, read when the card opened.
    known: Vec<String>,
    /// On a peer tab the names are asked of the linked computer, and arrive later.
    asking: Option<Fetch>,
    /// Why the skills can't be told (the linked computer didn't answer).
    note: Option<String>,
}

pub fn open(acrux: &mut Acrux, s: &AppState, whole: bool) {
    let mut panel = Panel { whole, ..Panel::default() };
    if s.remote_peer {
        match acrux.tab_link(s) {
            Some(link) => panel.asking = Some(Fetch::start(&link, s.backend, &s.cwd)),
            None => panel.note = Some("This tab isn't linked to a computer".to_owned()),
        }
    } else {
        panel.known = discover(s.backend, &s.cwd).into_iter().map(|k| k.name).collect();
    }
    acrux.reading.panel = Some(panel);
}

/// What the card lists: (scope, skills, files). A tool call is its own scope; anything else
/// stands for its turn (the prompt and all that followed it).
fn content(acrux: &Acrux, s: &AppState, panel: &Panel) -> (&'static str, Vec<String>, Vec<Changed>) {
    let list = parts(s);
    let part = acrux.reading.at(list.len()).map(|i| list[i]);
    let mut only = None;
    let (scope, range) = match part {
        _ if panel.whole => ("Whole conversation", 0..s.items.len()),
        Some(p) => match p.kind {
            Kind::Tool(i) => {
                only = Some(i);
                ("This tool call", 0..0)
            }
            _ => {
                let prompt = |item: &StreamItem| matches!(item, StreamItem::User { .. });
                let start = s.items[..=p.item].iter().rposition(prompt).unwrap_or(0);
                let end = s.items[start + 1..].iter().position(prompt).map_or(s.items.len(), |i| start + 1 + i);
                ("This turn", start..end)
            }
        },
        None => ("This turn", 0..0),
    };
    let items = &s.items[range];
    let prompts = items.iter().filter_map(|item| match item {
        StreamItem::User { text, .. } => Some(text.as_str()),
        _ => None,
    });
    let tools: Vec<&ToolCallRecord> = match only {
        Some(i) => s.tools.get(i).into_iter().collect(),
        None if panel.whole => s.tools.iter().collect(),
        None => items
            .iter()
            .filter_map(|item| match item {
                StreamItem::ToolInline { tool_call_id } => s.tools.iter().find(|t| &t.id == tool_call_id),
                _ => None,
            })
            .collect(),
    };
    let skills = touched::skills(prompts, tools.iter().copied(), &panel.known);
    (scope, skills, touched::files(tools.into_iter()))
}

/// Opens a changed file: in an editor tab, or with `external` in the default app.
fn open_file(acrux: &mut Acrux, cwd: &str, file: &Changed, external: bool) {
    let path = files::resolve(cwd, &file.path);
    if acrux.demo.is_some() {
        acrux.set_toast(format!("Open {}", path.display()));
    } else if acrux.active_state().is_some_and(|s| s.remote_peer) {
        // The other computer's file: nothing here may stand in for it.
        let path = std::path::PathBuf::from(&file.path);
        if external {
            acrux.open_on_peer(&file.path);
        } else {
            acrux.reading.panel = None;
            if crate::ui::editor::is_previewable(&file.path) {
                acrux.open_preview(path);
            } else {
                acrux.open_editor(Some(path), file.line.map(|n| n as usize));
            }
        }
    } else if !path.is_file() {
        acrux.set_toast(format!("{} doesn't exist any more", path.display()));
    } else if external {
        if let Err(err) = files::open(cwd, &file.path) {
            acrux.set_toast(err);
        }
    } else {
        acrux.reading.panel = None;
        if crate::ui::editor::is_previewable(&path.to_string_lossy()) {
            acrux.open_preview(path);
        } else {
            acrux.open_editor(Some(path), file.line.map(|n| n as usize));
        }
    }
}

pub(super) fn keys(ui: &Ui, acrux: &mut Acrux, s: &AppState) {
    let take = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    if take(Key::Escape) {
        acrux.reading.panel = None;
        return;
    }
    let Some(mut panel) = acrux.reading.panel.take() else { return };
    if take(Key::F) {
        panel.whole = !panel.whole;
        panel.index = 0;
    }
    let (_, _, files) = content(acrux, s, &panel);
    let last = files.len().saturating_sub(1);
    panel.index = panel.index.min(last);
    if take(Key::ArrowUp) {
        panel.index = panel.index.saturating_sub(1);
        panel.reveal = true;
    }
    if take(Key::ArrowDown) {
        panel.index = (panel.index + 1).min(last);
        panel.reveal = true;
    }
    let external = take(Key::O);
    let chosen = (external || take(Key::Enter)).then(|| files.get(panel.index)).flatten();
    acrux.reading.panel = Some(panel);
    if let Some(file) = chosen {
        open_file(acrux, &s.cwd, file, external);
    }
}

/// Draws the card in the top right corner of the conversation `area`.
pub fn show(ui: &Ui, acrux: &mut Acrux, s: &AppState, area: Rect) {
    let Some(mut panel) = acrux.reading.panel.take() else { return };
    let t = acrux.tokens.clone();
    if let Some(fetch) = panel.asking.as_mut() {
        match fetch.poll().clone() {
            Loaded::Loading => ui.ctx().request_repaint_after(std::time::Duration::from_millis(500)),
            Loaded::Ready(found) => {
                panel.known = found.into_iter().map(|k| k.name).collect();
                panel.asking = None;
            }
            Loaded::Failed(why) => {
                panel.note = Some(why);
                panel.asking = None;
            }
        }
    }
    let (scope, skills, files) = content(acrux, s, &panel);
    panel.index = panel.index.min(files.len().saturating_sub(1));
    let width = WIDTH.min(area.width() - 2.0 * S2);
    let mut chosen = None;
    let mut edit_terminal = None;
    let mut close = false;
    egui::Area::new(egui::Id::unique("acrux-touched"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(area.right_top() + vec2(-S2, S2))
        .show(ui.ctx(), |ui| {
            let frame = egui::Frame::new()
                .fill(t.overlay)
                .stroke(egui::Stroke::new(1.0, t.line))
                .corner_radius(t.surface.card_radius)
                .inner_margin(14);
            frame.show(ui, |ui| {
                ui.set_width(width - 28.0);
                ui.spacing_mut().item_spacing = vec2(S2, 4.0);
                header(ui, &mut panel, scope, &mut close, &t);
                heading(ui, &format!("Skills  {}", skills.len()), &t);
                if panel.asking.is_some() {
                    ui.label(TEXT.rich("Asking the linked computer for its skills…").color(t.ink(Ink::Muted)));
                } else if let Some(note) = panel.note.as_deref().filter(|_| skills.is_empty()) {
                    ui.add(egui::Label::new(TEXT.rich(note).color(t.ink(Ink::Muted))).wrap());
                } else if skills.is_empty() {
                    ui.label(TEXT.rich("No skill used").color(t.ink(Ink::Muted)));
                } else {
                    ui.add(egui::Label::new(CODE_LINE.rich(skills.join(", ")).color(t.accent_strong)).wrap());
                }
                heading(ui, &format!("Files changed  {}", files.len()), &t);
                if files.is_empty() {
                    ui.label(TEXT.rich("No file changed").color(t.ink(Ink::Muted)));
                }
                egui::ScrollArea::vertical().max_height((area.height() - 190.0).max(ROW * 2.0)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, file) in files.iter().enumerate() {
                        let response = file_row(ui, file, i == panel.index, &t, s.remote_peer.then_some(s.peer_url.as_str()));
                        if i == panel.index && panel.reveal {
                            response.scroll_to_me(Some(Align::Center));
                        }
                        if files::terminal_editor_menu(&response) {
                            edit_terminal = Some(file.clone());
                        }
                        let hint = format!("{}\nOpen in an editor tab (Enter; O: default app)", file.path);
                        if response.tip(hint).clicked() {
                            panel.index = i;
                            chosen = Some(file.clone());
                        }
                    }
                });
                ui.add_space(S2);
                ui.label(META.rich("↑ ↓ choose · Enter edit · O app · F scope · Esc close").color(t.ink(Ink::Muted)));
            });
        });
    panel.reveal = false;
    if !close {
        acrux.reading.panel = Some(panel);
    }
    if let Some(file) = edit_terminal {
        acrux.reading.panel = None;
        if s.remote_peer {
            acrux.open_terminal_editor(std::path::Path::new(&file.path), file.line);
        } else {
            acrux.open_terminal_editor(&files::resolve(&s.cwd, &file.path), file.line);
        }
    } else if let Some(file) = chosen {
        open_file(acrux, &s.cwd, &file, false);
    }
}

/// The scope's name with the buttons that switch it and close the card.
fn header(ui: &mut Ui, panel: &mut Panel, scope: &str, close: &mut bool, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let title = TITLE.galley(ui, scope, t.ink(Ink::Primary));
    text_left(ui.painter(), title, rect.left(), rect.center().y, t.text);
    let x = Rect::from_min_max(pos2(rect.right() - 28.0, rect.top()), rect.max);
    if widgets::icon_button(ui, x, "Close (Esc)", Icon::Close, 14.0, true, t).clicked() {
        *close = true;
    }
    let label = if panel.whole { "Here" } else { "All" };
    let w = widgets::button_width(ui, None, label);
    let swap = Rect::from_min_max(pos2(x.left() - 4.0 - w, rect.top() + 2.0), pos2(x.left() - 4.0, rect.bottom() - 2.0));
    if widgets::button(ui, swap, Btn::Secondary, t.surface.ctrl_radius, None, label, true, t).tip("Switch scope (F)").clicked() {
        panel.whole = !panel.whole;
        panel.index = 0;
    }
}

fn heading(ui: &mut Ui, text: &str, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    section_label(ui, rect.left(), rect.center().y + 2.0, None, text, false, t);
}

/// The path's end, then the lines added and removed.
fn file_row(ui: &mut Ui, file: &Changed, lit: bool, t: &Tokens, peer: Option<&str>) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &file.path));
    if response.hovered() {
        ui.painter().rect_filled(rect, t.surface.ctrl_radius, t.hover);
    }
    let cy = rect.center().y;
    let mut right = rect.right() - 6.0;
    for (n, sign, ink) in [(file.removed, '−', Ink::Danger), (file.added, '+', Ink::Success)] {
        if n > 0 {
            let g = META.galley(ui, &format!("{sign}{n}"), t.ink(ink));
            right -= g.size().x;
            text_left(ui.painter(), g, right, cy, t.ink(ink));
            right -= 6.0;
        }
    }
    let fg = crate::ui::file_manager::filename(&file.path, peer, t).unwrap_or(t.ink(Ink::Primary));
    let path = path_tail(ui, &file.path, PATH, fg, (right - rect.left() - 12.0).max(16.0));
    text_left(ui.painter(), path, rect.left() + 6.0, cy, t.text);
    if lit {
        focus_ring(ui, rect.shrink(1.5), t.surface.ctrl_radius, t);
    }
    response
}
