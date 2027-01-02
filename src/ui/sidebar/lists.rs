//! Sessions above Orbit's drag handle (its local / cloud split); cloud conversations
//! (`cloud.rs`) and quick commands below, each in its own pane with a drag border. Sessions are Orbit's rows (avatar, title, folder, agent tag,
//! time); commands are Deck's `/name description` rows.

use crate::ui::typography::{CODE_LINE, INITIALS, ITEM, META, PATH, TEXT};
use egui::{Align, Color32, CursorIcon, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::super::tip::Tip;
use super::{Act, Section, View};
use crate::orbit::acp::{SessionSummary, SlashCommandInfo};
use crate::orbit::state::ConnectionState;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::menus::context::{self, Entry};
use crate::ui::paint::{Gradient, galley, gradient_rect, hsl, one_line, path_tail, text_left};
use crate::ui::style::Tokens;
use crate::ui::widgets::{Btn, focus_ring, section_label, tag, xs_button, xs_width};

pub(super) const HEAD_H: f32 = 28.0;
const SESSION_H: f32 = 54.0;
const COMMAND_H: f32 = 28.0;
const HANDLE_H: f32 = 18.0;

fn list_metrics(area: Rect) -> (f32, f32) {
    let start = area.top() + HEAD_H + 6.0;
    (start, area.bottom() - start - HANDLE_H * 2.0 - HEAD_H)
}

fn compact_commands_top(area: Rect, list_top: f32) -> f32 {
    (list_top + area.bottom() - HEAD_H) / 2.0
}

fn split_height(split: f32, room: f32, (min, max): (f32, f32)) -> f32 {
    (split * room).clamp(min, max.max(min))
}

/// Bounds of Sessions, Cloud and Commands for directional focus.
pub(super) fn part_bounds(area: Rect, split: (f32, f32), cloud_focused: bool) -> [Option<Rect>; 3] {
    let (start, room) = list_metrics(area);
    let slice = |top, bottom| Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), bottom));
    if room < SESSION_H * 2.0 {
        let commands = compact_commands_top(area, start);
        return [
            Some(slice(area.top(), if cloud_focused { start } else { commands })),
            cloud_focused.then(|| slice(start, commands)),
            Some(slice(commands, area.bottom())),
        ];
    }
    let min = SESSION_H.min(room * 0.25);
    let sessions = split_height(split.0, room, (min, room - min * 2.0));
    let rest = room - sessions;
    let cloud_min = min.min(rest * 0.5);
    let cloud = split_height(split.1, rest, (cloud_min, rest - cloud_min));
    let cloud_top = start + sessions + HANDLE_H;
    let commands_top = cloud_top + cloud + HANDLE_H;
    [
        Some(slice(area.top(), start + sessions)),
        Some(slice(cloud_top, cloud_top + cloud)),
        Some(slice(commands_top, area.bottom())),
    ]
}

pub fn draw(ui: &mut Ui, area: Rect, v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let s = v.state.as_deref();
    let listed = v.listed.as_deref();
    let sessions: &[SessionSummary] = listed.map(|s| s.sessions.as_slice()).unwrap_or_default();
    let commands: &[SlashCommandInfo] = s.map(|s| s.slash_commands.as_slice()).unwrap_or_default();

    // Sessions heading + New (Orbit mobile's .section-row).
    let head = Rect::from_min_size(area.min, vec2(area.width(), HEAD_H));
    let label = format!("SESSIONS ({})", sessions.len());
    section_label(ui, head.left(), head.center().y + 2.0, None, &label, v.kb(Section::Sessions).is_some(), t);
    let new_w = xs_width(ui, Some(13.0), "New", Btn::Secondary);
    let new = Rect::from_min_max(pos2(head.right() - new_w, head.top()), head.max);
    let hint = match listed {
        Some(s) => format!("Create a new {} session", s.backend.label()),
        None => "Open a new agent tab".to_owned(),
    };
    if xs_button(ui, new, Btn::Secondary, Some((Icon::Plus, 13.0)), "New", true, t).tip(hint).clicked() {
        acts.push(Act::NewSession);
    }

    // Three panes (sessions | cloud | commands) with a draggable border between each.
    let (list_top, room) = list_metrics(area);
    if room < SESSION_H * 2.0 {
        let commands_top = compact_commands_top(area, list_top);
        let list = Rect::from_min_max(pos2(area.left(), list_top), pos2(area.right(), commands_top));
        if v.kb(Section::Cloud).is_some() {
            scroll_list(ui, list, "acrux-sidebar-cloud", |ui| super::cloud::show(ui, v, acts));
        } else {
            session_list(ui, list, sessions, v, acts);
        }
        let lower = Rect::from_min_max(pos2(area.left(), commands_top), area.max);
        commands_pane(ui, lower, commands, v, acts);
        return;
    }
    let min = SESSION_H.min(room * 0.25);
    let (bar, height) = border(ui, area, list_top, v.split, room, (min, room - min * 2.0), "sessions", t, |split| {
        acts.push(Act::SetSplit(split));
    });
    session_list(ui, Rect::from_min_size(pos2(area.left(), list_top), vec2(area.width(), height)), sessions, v, acts);

    let cloud_top = bar.bottom();
    let rest = room - height;
    let (second, cloud_h) = border(ui, area, cloud_top, v.cloud_split, rest, (min.min(rest * 0.5), rest - min.min(rest * 0.5)), "cloud", t, |split| {
        acts.push(Act::SetCloudSplit(split));
    });
    let cloud = Rect::from_min_size(pos2(area.left(), cloud_top), vec2(area.width(), cloud_h));
    scroll_list(ui, cloud, "acrux-sidebar-cloud", |ui| super::cloud::show(ui, v, acts));

    let lower = Rect::from_min_max(pos2(area.left(), second.bottom()), area.max);
    commands_pane(ui, lower, commands, v, acts);
}

/// The lower pane: its heading with the commands / keys switch, then either list.
fn commands_pane(ui: &mut Ui, area: Rect, commands: &[SlashCommandInfo], v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let head = Rect::from_min_size(area.min, vec2(area.width(), HEAD_H));
    let keys = v.nav.show_keys;
    let label = format!("COMMANDS ({})", commands.len());
    section_label(ui, head.left(), head.center().y + 2.0, Some(Icon::Slash), &label, v.kb(Section::Commands).is_some(), t);
    let (icon, text, hint) = if keys {
        (Icon::Slash, "Commands", "Show the commands (B in Sidebar mode)")
    } else {
        (Icon::Menu, "Keys", "Show the keys (B in Sidebar mode, F1)")
    };
    let w = xs_width(ui, Some(13.0), text, Btn::Secondary);
    let switch = Rect::from_min_max(pos2(head.right() - w, head.top()), head.max);
    if xs_button(ui, switch, Btn::Secondary, Some((icon, 13.0)), text, true, t).tip(hint).clicked() {
        acts.push(Act::ToggleKeys);
    }
    let list = Rect::from_min_max(pos2(area.left(), head.bottom() + 4.0), area.max);
    if keys {
        scroll_list(ui, list, "acrux-sidebar-keys", |ui| super::keylist::show(ui, v, acts));
    } else {
        scroll_list(ui, list, "acrux-sidebar-commands", |ui| command_list(ui, commands, v, acts));
    }
}

/// A drag handle under a pane of `split * room` points starting at `top` (kept within
/// `limits`). Returns the handle's box and the pane's height.
#[allow(clippy::too_many_arguments)]
fn border(
    ui: &mut Ui,
    area: Rect,
    top: f32,
    split: f32,
    room: f32,
    limits: (f32, f32),
    salt: &str,
    t: &Tokens,
    mut set: impl FnMut(f32),
) -> (Rect, f32) {
    let t_height = split_height(split, room, limits);
    let at = |h: f32| Rect::from_min_size(pos2(area.left(), top + h), vec2(area.width(), HANDLE_H));
    let handle = ui
        .interact(at(t_height), ui.scope_id().with(("acrux-sidebar-split", salt)), Sense::drag())
        .on_hover_and_drag_cursor(CursorIcon::ResizeVertical)
        .tip(format!("Drag to resize {salt}"));
    let mut height = t_height;
    if handle.dragged() && handle.drag_delta().y != 0.0 {
        height = (height + handle.drag_delta().y).clamp(limits.0, limits.1.max(limits.0));
        set(height / room);
    }
    let bar = at(height);
    let hot = handle.hovered() || handle.dragged();
    ui.painter().hline(bar.x_range(), bar.center().y.round() + 0.5, Stroke::new(1.0, t.border));
    let grip = Rect::from_center_size(bar.center(), vec2(32.0, 4.0));
    let grip_fill = if hot { Gradient::even(90.0, &[t.ramp[0], t.ramp[2]]) } else { Gradient::solid(t.muted) };
    gradient_rect(ui.painter(), grip, 2.0, &grip_fill);
    (bar, height)
}

/// A scrolling column of rows inside `rect` (rows may draw their ring 2 pt outside).
fn scroll_list(ui: &mut Ui, rect: Rect, salt: &str, add: impl FnOnce(&mut Ui)) {
    let clip = rect.expand2(vec2(3.0, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(clip.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical()
            .id_salt(salt)
            .max_height(rect.height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
                add(ui);
                ui.add_space(6.0);
            });
    });
}

/// A muted line for an empty list.
pub(super) fn note(ui: &mut Ui, text: &str, t: &Tokens) {
    ui.add_space(6.0);
    let g = TEXT.galley_wrapped(ui, text, t.muted, ui.available_width() - 8.0);
    let (rect, _) = ui.allocate_exact_size(g.size() + vec2(8.0, 0.0), Sense::hover());
    ui.painter().galley(rect.min + vec2(4.0, 0.0), g, t.muted);
}

fn session_list(ui: &mut Ui, rect: Rect, sessions: &[SessionSummary], v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let s = v.listed.as_deref();
    // Another tab's list: no row is the one shown, and clicking any goes to its tab.
    let shown = v.state.is_some();
    scroll_list(ui, rect, "acrux-sidebar-sessions", |ui| {
        let Some(s) = s else {
            note(ui, "Pick an agent above to open a tab with its sessions.", t);
            return;
        };
        if sessions.is_empty() {
            let loading = matches!(s.connection, ConnectionState::Connecting | ConnectionState::Reconnecting);
            let text = if loading { "Loading sessions…" } else { "No sessions in this folder yet. Start one with New." };
            note(ui, text, t);
            return;
        }
        let kb = v.kb(Section::Sessions);
        let selected_id = s.selected_session_id().filter(|_| shown);
        let selected_key = sessions.first().filter(|row| row.matches(s.backend, selected_id)).map(SessionSummary::key);
        let scroll_id = ui.make_persistent_id("selected-session");
        let reveal_selected = ui.data_mut(|data| {
            let previous = data.get_temp::<Option<String>>(scroll_id).flatten();
            let changed = selected_key != previous;
            if changed {
                data.insert_temp(scroll_id, selected_key.clone());
            }
            changed
        });
        let armed = &v.nav.armed_delete;
        if let Some((_, when)) = armed
            && let Some(left) = super::session_row::DELETE_WINDOW.checked_sub(when.elapsed())
        {
            ui.ctx().request_repaint_after(left);
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        let has_rename = v.nav.rename.is_some();
        for (i, x) in sessions.iter().enumerate() {
            let selected = x.matches(s.backend, selected_id);
            let row_rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), SESSION_H));
            if !ui.is_rect_visible(row_rect) && !selected && kb != Some(i) && !has_rename && armed.is_none() {
                ui.allocate_space(vec2(ui.available_width(), SESSION_H));
                continue;
            }
            let key = x.key();
            ui.push_id(&key, |ui| {
                if let Some(rename) = v.nav.rename.as_ref().filter(|r| r.id == key) {
                    super::session_row::rename_row(ui, rename, selected, kb == Some(i), v, acts);
                    return;
                }
                let is_armed = super::session_row::armed(armed, &key);
                if !ui.is_rect_visible(row_rect) && !selected && kb != Some(i) && !is_armed {
                    ui.allocate_space(vec2(ui.available_width(), SESSION_H));
                    return;
                }
                let entry = Row {
                    id: &x.id,
                    title: match x.title.trim() {
                        "" => "Untitled session",
                        title => title,
                    },
                    sub: &x.cwd,
                    folder: true,
                    agent: super::agent_short(x.backend),
                    tag: (v.world(x.backend).soft_grad(), v.world(x.backend).accent_strong),
                    age: &x.updated_at,
                };
                let r = super::session_row::session_row(ui, &key, entry, selected, x.pinned, is_armed, kb == Some(i), v, acts);
                if ui.is_rect_visible(r.rect) {
                    if s.remote_peer {
                        let entries = [
                            Entry::new(if x.pinned { "Unpin" } else { "Pin" }),
                            Entry::new("Rename"),
                        ];
                        match context::show(&r, &entries) {
                            Some(0) => acts.push(Act::Pin(x.key(), !x.pinned)),
                            Some(1) => acts.push(Act::RenameStart(x.key(), x.title.clone())),
                            _ => {}
                        }
                    } else {
                        session_tab_menu(&r, x, v, acts);
                    }
                }
                let r = if r.hovered() && !r.context_menu_opened() {
                    r.tip(format!("{}\n{}", x.title, x.cwd))
                } else {
                    r
                };
                if selected && reveal_selected {
                    r.scroll_to_me(Some(Align::TOP));
                } else if kb == Some(i) && v.nav.reveal {
                    r.scroll_to_me(Some(Align::Center));
                }
                if r.clicked() {
                    acts.push(Act::Select(Section::Sessions, i));
                    if !selected {
                        acts.push(Act::OpenSession(x.clone()));
                    }
                }
            });
        }
    });
}

fn session_tab_menu(row: &Response, session: &SessionSummary, v: &View<'_>, acts: &mut Vec<Act>) {
    let id = row.id.with("open in background");
    if row.secondary_clicked() {
        // Keep the modifier from the right-click even when Shift is released before choosing.
        let background = row.ctx.input(|input| {
            input.events.iter().rev().find_map(|event| match event {
                egui::Event::PointerButton { button: egui::PointerButton::Secondary, pressed: false, modifiers, .. } => Some(modifiers.shift),
                _ => None,
            }).unwrap_or(input.modifiers.shift)
        });
        row.ctx.data_mut(|data| data.insert_temp(id, background));
    }
    let background = row.ctx.data(|data| data.get_temp::<bool>(id)).unwrap_or_default();
    let shortcut = if background { "Ctrl+Shift+Enter" } else { "Ctrl+Enter" };
    let entries = [
        Entry::new("Open in new tab").keys(shortcut),
        Entry::new("Open in new window"),
        Entry::new(if session.pinned { "Unpin" } else { "Pin" }),
        Entry::new("Rename"),
        Entry::new("Continue with…").keys("›"),
    ];
    let (clicked, target) = context::conversation(row, &entries, 4, session.backend, |a| {
        let available = v.listed.as_ref().and_then(|s| s.availability(a));
        (v.world(a).accent_strong, available != Some(crate::orbit::agents::AgentAvailability::NotInstalled))
    });
    if let Some(target) = target { acts.push(Act::Continue(session.clone(), target)); }
    match clicked {
        Some(0) => acts.push(Act::OpenSessionInTab { session: session.clone(), background }),
        Some(1) => acts.push(Act::OpenSessionInWindow(session.clone())),
        Some(2) => acts.push(Act::Pin(session.key(), !session.pinned)),
        Some(3) => acts.push(Act::RenameStart(session.key(), session.title.clone())),
        Some(_) | None => {}
    }
}

/// What an Orbit session row shows (local sessions and cloud conversations).
pub(super) struct Row<'a> {
    /// Picks the avatar's colour.
    pub id: &'a str,
    pub title: &'a str,
    pub sub: &'a str,
    /// `sub` is a folder: icon, and shortened from the front.
    pub folder: bool,
    pub agent: &'a str,
    pub tag: (Gradient, Color32),
    pub age: &'a str,
}

/// An Orbit session row: avatar, title over folder, agent tag over time.
pub(super) fn row(ui: &mut Ui, x: Row<'_>, selected: bool, v: &View<'_>) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), SESSION_H), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, x.title));
    if ui.is_rect_visible(rect) {
        row_back(ui, rect, selected, r.hovered(), v.t);
        let _ = row_content(ui, rect, rect.right() - 8.0, x, false, v.t);
    }
    r
}

/// A row's background: the agent's soft sweep when selected, raised when hovered.
pub(super) fn row_back(ui: &Ui, rect: Rect, selected: bool, hovered: bool, t: &Tokens) {
    let p = ui.painter();
    if selected {
        gradient_rect(p, rect, t.surface.row_radius(), &t.soft_grad());
        p.rect_stroke(rect, t.surface.row_radius(), Stroke::new(1.0, t.line), StrokeKind::Inside);
    } else if hovered {
        p.rect_filled(rect, t.surface.row_radius(), t.hover);
    }
}

/// A row's inside, its tag and time ending at `side_r`. Returns `true` if the inline pin icon was clicked.
pub(super) fn row_content(ui: &Ui, rect: Rect, side_r: f32, x: Row<'_>, pinned: bool, t: &Tokens) -> bool {
    let title = x.title;
    let p = ui.painter();
    let cy = rect.center().y;
    // Avatar: a stable hue per session id.
    let avatar = Rect::from_min_size(pos2(rect.left() + 8.0, cy - 17.0), Vec2::splat(34.0));
    let hue = session_hue(x.id);
    gradient_rect(p, avatar, t.surface.tile_radius(), &Gradient::even(135.0, &[hsl(hue, 0.70, 0.48), hsl(hue + 40.0, 0.65, 0.38)]));
    p.rect_stroke(avatar, t.surface.tile_radius(), Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
    let g = galley(ui, &session_initials(title), INITIALS, Color32::WHITE);
    p.galley(avatar.center() - g.size() / 2.0, g, Color32::WHITE);

    let text_l = avatar.right() + 10.0;
    let title_c = cy - 9.0;
    let sub_c = cy + 9.0;
    let tag_rect = tag(ui, side_r, title_c, x.agent, &x.tag.0, x.tag.1);
    let time = galley(ui, x.age, META, t.muted);
    let time_l = side_r - time.size().x;
    text_left(p, time, time_l, sub_c, t.muted);
    let mut unpin_clicked = false;
    let pin_indent = if pinned {
        let pin_center = pos2(text_l + 5.0, title_c);
        let hit = Rect::from_center_size(pin_center, vec2(18.0, 20.0));
        let r = crate::ui::widgets::interact(ui, hit, ("unpin", x.id), &format!("Unpin {title}"), true, None)
            .tip("Unpin session");
        let colour = if r.hovered() { t.text } else { t.accent_strong };
        paint_icon(p, Icon::Pin, pin_center, 10.5, colour);
        unpin_clicked = r.clicked();
        14.0
    } else {
        0.0
    };
    let name = one_line(ui, title, ITEM, t.text, tag_rect.left() - 8.0 - (text_l + pin_indent));
    text_left(p, name, text_l + pin_indent, title_c, t.text);
    let indent = if x.folder { 14.0 } else { 0.0 };
    let room = time_l - 8.0 - (text_l + indent);
    if !x.sub.is_empty() && room > 16.0 {
        let sub = if x.folder {
            paint_icon(p, Icon::Folder, pos2(text_l + 5.0, sub_c), 10.5, t.muted);
            path_tail(ui, x.sub, PATH, t.muted, room)
        } else {
            one_line(ui, x.sub, META, t.muted, room)
        };
        text_left(p, sub, text_l + indent, sub_c, t.muted);
    }
    unpin_clicked
}

fn command_list(ui: &mut Ui, commands: &[SlashCommandInfo], v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    ui.scope(|ui| {
        if commands.is_empty() {
            note(ui, "Commands appear once the agent connects.", t);
            return;
        }
        ui.spacing_mut().item_spacing.y = 1.0;
        let kb = v.kb(Section::Commands);
        for (i, c) in commands.iter().enumerate() {
            let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), COMMAND_H), Sense::click());
            if !ui.is_rect_visible(row) {
                continue;
            }
            let p = ui.painter();
            let lit = kb == Some(i);
            if lit {
                gradient_rect(p, row, t.surface.ctrl_radius, &t.soft_grad());
            } else if r.hovered() {
                p.rect_filled(row, t.surface.ctrl_radius, t.hover);
            }
            let name = galley(ui, &format!("/{}", c.name), CODE_LINE, t.accent_strong);
            let name_w = name.size().x;
            text_left(p, name, row.left() + 8.0, row.center().y, t.accent_strong);
            let desc_l = row.left() + 8.0 + name_w + 8.0;
            if row.right() - 8.0 - desc_l > 24.0 {
                let desc = one_line(ui, &c.description, META, t.muted, row.right() - 8.0 - desc_l);
                text_left(p, desc, desc_l, row.center().y, t.muted);
            }
            if lit {
                focus_ring(ui, row, t.surface.ctrl_radius, t);
                if v.nav.reveal {
                    r.scroll_to_me(Some(Align::Center));
                }
            }
            let r = if c.description.is_empty() { r } else { r.tip(&c.description) };
            if r.clicked() {
                acts.push(Act::Select(Section::Commands, i));
                acts.push(Act::Command(i));
            }
        }
    });
}

/// A stable hue per id (Orbit's `sessionHue`).
pub(crate) fn session_hue(id: &str) -> f32 {
    id.encode_utf16().fold(0u32, |h, c| (h * 31 + u32::from(c)) % 360) as f32
}

/// First letters of the first two words (Orbit's `sessionInitials`).
pub(crate) fn session_initials(title: &str) -> String {
    let mut words = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    let mut s = String::new();
    s.push(words.next().and_then(|w| w.chars().next()).unwrap_or('?').to_ascii_uppercase());
    if let Some(b) = words.next().and_then(|w| w.chars().next()) {
        s.push(b.to_ascii_uppercase());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_and_hues_match_orbit() {
        assert_eq!(session_initials("ACP reconnect & border merge"), "AR");
        assert_eq!(session_initials("  "), "?");
        assert_eq!(session_hue("ab"), ((97 * 31 + 98) % 360) as f32);
    }
}
