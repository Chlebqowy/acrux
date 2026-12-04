//! Sessions above Orbit's drag handle (its local / cloud split); cloud conversations
//! (`cloud.rs`) and quick commands below it, in one scroll. Sessions are Orbit's rows (avatar, title, folder, agent tag,
//! time); commands are Deck's `/name description` rows.

use crate::ui::typography::{CODE_LINE, INITIALS, ITEM, META, PATH, TEXT};
use egui::{Align, Color32, CursorIcon, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::{Act, Section, View, session_option};
use crate::orbit::acp::{SessionSummary, SlashCommandInfo};
use crate::orbit::state::{ConnectionState, PickerKind};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{Gradient, galley, gradient_rect, hsl, one_line, path_tail, text_left};
use crate::ui::style::Tokens;
use crate::ui::widgets::{Btn, button, button_width, focus_ring, section_label, tag};

pub(super) const HEAD_H: f32 = 28.0;
const SESSION_H: f32 = 54.0;
const COMMAND_H: f32 = 28.0;
const HANDLE_H: f32 = 18.0;
pub(super) const ROW_R: f32 = 12.0;

pub fn draw(ui: &mut Ui, area: Rect, v: &View<'_>, acts: &mut Vec<Act>) {
    let t = v.t;
    let s = v.state.as_deref();
    let sessions: &[SessionSummary] = s.map(|s| s.sessions.as_slice()).unwrap_or_default();
    let commands: &[SlashCommandInfo] = s.map(|s| s.slash_commands.as_slice()).unwrap_or_default();

    // Sessions heading + New.
    let head = Rect::from_min_size(area.min, vec2(area.width(), HEAD_H));
    let label = format!("Sessions  {}", sessions.len());
    section_label(ui, head.left(), head.center().y, Some(Icon::Chat), &label, v.kb(Section::Sessions).is_some(), t);
    let new_w = button_width(ui, Some(12.0), "New");
    let new = Rect::from_min_max(pos2(head.right() - new_w, head.top() + 1.0), pos2(head.right(), head.bottom() - 1.0));
    let hint = match s {
        Some(s) => format!("Start a new {} session in this tab", s.backend.label()),
        None => "Open a new agent tab".to_owned(),
    };
    if button(ui, new, Btn::Secondary, 13.0, Some((Icon::Plus, 12.0)), "New", true, t).on_hover_text(hint).clicked() {
        acts.push(Act::NewSession);
    }

    // Split between the two lists.
    let list_top = head.bottom() + 6.0;
    let room = area.bottom() - list_top - HANDLE_H - HEAD_H;
    if room < SESSION_H {
        let list = Rect::from_min_max(pos2(area.left(), list_top), area.max);
        session_list(ui, list, sessions, v, acts);
        return;
    }
    let min_sessions = SESSION_H.min(room * 0.4);
    let max_sessions = room - (SESSION_H + 36.0).min(room * 0.5);
    let mut height = (room * v.split).clamp(min_sessions, max_sessions);
    let handle_at = |h: f32| Rect::from_min_size(pos2(area.left(), list_top + h), vec2(area.width(), HANDLE_H));
    let handle = ui
        .interact(handle_at(height), ui.scope_id().with("acrux-sidebar-split"), Sense::drag())
        .on_hover_and_drag_cursor(CursorIcon::ResizeVertical)
        .on_hover_text("Drag to resize sessions and commands");
    if handle.dragged() && handle.drag_delta().y != 0.0 {
        height = (height + handle.drag_delta().y).clamp(min_sessions, max_sessions);
        acts.push(Act::SetSplit(height / room));
    }
    let bar = handle_at(height);
    let hot = handle.hovered() || handle.dragged();
    ui.painter().hline(bar.x_range(), bar.center().y.round() + 0.5, Stroke::new(1.0, t.border));
    let grip = Rect::from_center_size(bar.center(), vec2(32.0, 4.0));
    let grip_fill = if hot { Gradient::even(90.0, &[t.ramp[0], t.ramp[2]]) } else { Gradient::solid(t.muted) };
    gradient_rect(ui.painter(), grip, 2.0, &grip_fill);

    let list = Rect::from_min_size(pos2(area.left(), list_top), vec2(area.width(), height));
    session_list(ui, list, sessions, v, acts);

    let lower = Rect::from_min_max(pos2(area.left(), bar.bottom()), area.max);
    scroll_list(ui, lower, "acrux-sidebar-lower", |ui| {
        super::cloud::show(ui, v, acts);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_H), Sense::hover());
        let label = format!("Commands  {}", commands.len());
        section_label(ui, head.left(), head.center().y, Some(Icon::Slash), &label, v.kb(Section::Commands).is_some(), t);
        command_list(ui, commands, v, acts);
    });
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
    let s = v.state.as_deref();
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
        for (i, x) in sessions.iter().enumerate() {
            let selected = s.session_id.as_deref() == Some(x.id.as_str());
            let entry = Row {
                id: &x.id,
                title: match x.title.trim() {
                    "" => "Untitled session",
                    title => title,
                },
                sub: &x.cwd,
                folder: true,
                agent: super::agent_short(s.backend),
                tag: (t.soft_grad(), t.accent_strong),
                age: &x.updated_at,
            };
            let r = row(ui, entry, selected, v);
            if kb == Some(i) {
                focus_ring(ui, r.rect, ROW_R, t);
            }
            let r = r.on_hover_text(format!("{}\n{}", x.title, x.cwd));
            if kb == Some(i) && v.nav.reveal {
                r.scroll_to_me(Some(Align::Center));
            }
            if r.clicked() {
                acts.push(Act::Select(Section::Sessions, i));
                if !selected {
                    acts.push(Act::Pick(PickerKind::Session, session_option(x)));
                }
            }
        }
    });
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
    let t = v.t;
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), SESSION_H), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, x.title));
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let title = x.title;
    let p = ui.painter();
    if selected {
        gradient_rect(p, rect, ROW_R, &t.soft_grad());
        p.rect_stroke(rect, ROW_R, Stroke::new(1.0, t.line), StrokeKind::Inside);
    } else if r.hovered() {
        p.rect_filled(rect, ROW_R, t.hover);
    }
    let cy = rect.center().y;
    // Avatar: a stable hue per session id.
    let avatar = Rect::from_min_size(pos2(rect.left() + 8.0, cy - 17.0), Vec2::splat(34.0));
    let hue = session_hue(x.id);
    gradient_rect(p, avatar, 10.0, &Gradient::even(135.0, &[hsl(hue, 0.70, 0.48), hsl(hue + 40.0, 0.65, 0.38)]));
    p.rect_stroke(avatar, 10.0, Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
    let g = galley(ui, &session_initials(title), INITIALS, Color32::WHITE);
    p.galley(avatar.center() - g.size() / 2.0, g, Color32::WHITE);

    let text_l = avatar.right() + 10.0;
    let side_r = rect.right() - 8.0;
    let title_c = cy - 9.0;
    let sub_c = cy + 9.0;
    let tag_rect = tag(ui, side_r, title_c, x.agent, &x.tag.0, x.tag.1);
    let time = galley(ui, x.age, META, t.muted);
    let time_l = side_r - time.size().x;
    text_left(p, time, time_l, sub_c, t.muted);
    let name = one_line(ui, title, ITEM, t.text, tag_rect.left() - 8.0 - text_l);
    text_left(p, name, text_l, title_c, t.text);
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
    r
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
                gradient_rect(p, row, 8.0, &t.soft_grad());
            } else if r.hovered() {
                p.rect_filled(row, 8.0, t.hover);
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
                focus_ring(ui, row, 8.0, t);
                if v.nav.reveal {
                    r.scroll_to_me(Some(Align::Center));
                }
            }
            let r = if c.description.is_empty() { r } else { r.on_hover_text(&c.description) };
            if r.clicked() {
                acts.push(Act::Select(Section::Commands, i));
                acts.push(Act::Command(i));
            }
        }
    });
}

/// A stable hue per id (Orbit's `sessionHue`).
fn session_hue(id: &str) -> f32 {
    id.encode_utf16().fold(0u32, |h, c| (h * 31 + u32::from(c)) % 360) as f32
}

/// First letters of the first two words (Orbit's `sessionInitials`).
fn session_initials(title: &str) -> String {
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
