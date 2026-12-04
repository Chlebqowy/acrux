//! Active sessions: every open agent tab in Acrux, rendered with Orbit mobile's session row
//! (`android-egui/src/drawer.rs` / `sidebar/lists.rs`: 34 px stable-hue avatar, title + agent
//! tag, folder + live status). Clicking a row (or pressing Enter with keyboard focus) switches
//! straight to that tab.

use egui::{Align, Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::card::{self, Head};
use super::{Act, Section, View};
use crate::orbit::backend::BackendKind;
use crate::orbit::question;
use crate::orbit::state::{AppState, ConnectionState};
use crate::ui::fx;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{Gradient, galley, gradient_rect, hsl, one_line, path_tail, text_left};
use crate::ui::sidebar::{agent_short, lists::{session_hue, session_initials}};
use crate::ui::style::Tokens;
use crate::ui::typography::{INITIALS, ITEM, Ink, META, PATH};
use crate::ui::widgets::{focus_ring, tag};

const ROW_H: f32 = 54.0;
const ROW_R: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    Approval,
    Question,
    Working,
    Unread,
    Connecting,
    Error,
    Idle,
}

impl SessionStatus {
    fn from_state(s: &AppState, unread: bool) -> Self {
        if let Some(req) = &s.pending_permission {
            if !question::questions(req).is_empty() || question::is_choice(req) {
                Self::Question
            } else {
                Self::Approval
            }
        } else if s.turn_active {
            Self::Working
        } else if unread {
            Self::Unread
        } else {
            match s.connection {
                ConnectionState::Connecting | ConnectionState::Reconnecting => Self::Connecting,
                ConnectionState::Error => Self::Error,
                ConnectionState::Connected | ConnectionState::Demo => Self::Idle,
            }
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Approval => "Approval",
            Self::Question => "Question",
            Self::Working => "Working",
            Self::Unread => "Unread",
            Self::Connecting => "Connecting",
            Self::Error => "Error",
            Self::Idle => "Idle",
        }
    }

    fn ink(self) -> Ink {
        match self {
            Self::Approval | Self::Question | Self::Connecting => Ink::Warning,
            Self::Working => Ink::Success,
            Self::Unread => Ink::AccentStrong,
            Self::Error => Ink::Danger,
            Self::Idle => Ink::Muted,
        }
    }
}

/// Snapshot of one open agent tab for the Active Sessions card.
#[derive(Clone)]
pub struct ActiveSession {
    pub tab_index: usize,
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub backend: BackendKind,
    pub active: bool,
    pub status: SessionStatus,
    pub tag_bg: Gradient,
    pub tag_fg: Color32,
}

impl ActiveSession {
    pub fn collect(acrux: &crate::ui::Acrux) -> Vec<Self> {
        let focused = acrux.focused_index();
        acrux
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(tab_index, tab)| {
                let s = tab.state()?;
                let wt = acrux.agent_tokens(s.backend);
                let id = s.session_id.clone().unwrap_or_else(|| format!("tab-{}", tab.id));
                let title = tab
                    .title
                    .clone()
                    .or_else(|| {
                        s.session_id.as_deref().and_then(|sid| {
                            s.sessions
                                .iter()
                                .find(|sess| sess.id == sid)
                                .map(|sess| sess.title.trim().to_owned())
                                .filter(|t| !t.is_empty() && t != "Current session")
                        })
                    })
                    .unwrap_or_else(|| s.workspace_short_name());
                Some(Self {
                    tab_index,
                    id,
                    title,
                    cwd: s.cwd.clone(),
                    backend: s.backend,
                    active: tab_index == focused,
                    status: SessionStatus::from_state(&s, tab.unread),
                    tag_bg: wt.soft_grad(),
                    tag_fg: wt.accent_strong,
                })
            })
            .collect()
    }
}

pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let working = v.sessions.iter().filter(|s| s.status == SessionStatus::Working).count();
    let attention = v
        .sessions
        .iter()
        .filter(|s| matches!(s.status, SessionStatus::Approval | SessionStatus::Question))
        .count();
    let (meta, meta_ink) = if attention > 0 {
        (format!("{attention} waiting"), Ink::Warning)
    } else if working > 0 {
        (format!("{working} working"), Ink::Success)
    } else if v.sessions.is_empty() {
        (String::new(), Ink::Muted)
    } else {
        (v.sessions.len().to_string(), Ink::Muted)
    };
    let head = Head {
        section: Section::Sessions,
        icon: Icon::Chat,
        title: "Active sessions",
        meta,
        meta_ink,
        progress: None,
    };
    card::card(ui, v, acts, head, |ui, acts| {
        if v.sessions.is_empty() {
            card::empty(ui, "No active sessions", v.t);
            return;
        }
        let selected = v.selected_session();
        ui.spacing_mut().item_spacing.y = 4.0;
        for (i, sess) in v.sessions.iter().enumerate() {
            let r = session_row(ui, sess, v.t, v.fx);
            if v.ring && selected == Some(i) {
                focus_ring(ui, r.rect, ROW_R, v.t);
                if v.nav.reveal {
                    r.scroll_to_me(Some(Align::Center));
                }
            }
            let hover = format!("{} · {}\n{}", sess.title, sess.status.label(), sess.cwd);
            if r.on_hover_text(hover).clicked() {
                acts.push(Act::SelectSession(i));
                acts.push(Act::SwitchTab(sess.tab_index));
            }
        }
    });
}

fn session_row(ui: &mut Ui, x: &ActiveSession, t: &Tokens, clock: fx::Fx) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &x.title));
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let p = ui.painter();
    if x.active {
        gradient_rect(p, rect, ROW_R, &t.soft_grad());
        p.rect_stroke(rect, ROW_R, Stroke::new(1.0, t.line), StrokeKind::Inside);
    } else if r.hovered() {
        p.rect_filled(rect, ROW_R, t.hover);
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let cy = rect.center().y;
    let avatar = Rect::from_min_size(pos2(rect.left() + 8.0, cy - 17.0), Vec2::splat(34.0));
    let hue = session_hue(&x.id);
    gradient_rect(p, avatar, 10.0, &Gradient::even(135.0, &[hsl(hue, 0.70, 0.48), hsl(hue + 40.0, 0.65, 0.38)]));
    p.rect_stroke(avatar, 10.0, Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
    let g = galley(ui, &session_initials(&x.title), INITIALS, Color32::WHITE);
    p.galley(avatar.center() - g.size() / 2.0, g, Color32::WHITE);

    let text_l = avatar.right() + 10.0;
    let side_r = rect.right() - 8.0;
    let title_c = cy - 9.0;
    let sub_c = cy + 9.0;
    let tag_rect = tag(ui, side_r, title_c, agent_short(x.backend), &x.tag_bg, x.tag_fg);
    let name = one_line(ui, &x.title, ITEM, t.text, (tag_rect.left() - 8.0 - text_l).max(16.0));
    text_left(p, name, text_l, title_c, t.text);

    // Status on bottom right (with pulsing dot while working).
    let status_color = t.ink(x.status.ink());
    let status = galley(ui, x.status.label(), META, status_color);
    let status_l = side_r - status.size().x;
    text_left(p, status, status_l, sub_c, status_color);
    let dot_space = if matches!(x.status, SessionStatus::Working | SessionStatus::Approval | SessionStatus::Question | SessionStatus::Unread) {
        let dot_c = pos2(status_l - 7.0, sub_c);
        if x.status == SessionStatus::Working {
            fx::dot_pulse(p, dot_c, status_color, clock);
        }
        p.circle_filled(dot_c, 3.0, status_color);
        14.0
    } else {
        0.0
    };

    let indent = 14.0;
    let room = status_l - dot_space - 6.0 - (text_l + indent);
    if !x.cwd.is_empty() && room > 16.0 {
        paint_icon(p, Icon::Folder, pos2(text_l + 5.0, sub_c), 10.5, t.muted);
        let sub = path_tail(ui, &x.cwd, PATH, t.muted, room);
        text_left(p, sub, text_l + indent, sub_c, t.muted);
    }
    r
}
