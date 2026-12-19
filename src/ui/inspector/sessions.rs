//! Active sessions: every open agent tab in Acrux, rendered with Orbit mobile's session row
//! (`android-egui/src/drawer.rs` / `sidebar/lists.rs`: 34 px stable-hue avatar, title + agent
//! tag, folder + live status). Clicking a row (or pressing Enter with keyboard focus) switches
//! straight to that tab. The usage line shows conversation and context counts through fixed-size
//! dots using Orbit mobile's usage colours, with details in the tip.

use egui::{Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::super::tip::Tip;
use super::card::{self, Head};
use super::{Act, Row, Section, View};
use crate::orbit::backend::BackendKind;
use crate::orbit::question;
use crate::orbit::session_usage::{self, UsageText};
use crate::orbit::state::{AppState, ConnectionState};
use crate::ui::fx;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{Gradient, galley, gradient_rect, hsl, one_line, path_tail, text_left};
use crate::ui::sidebar::{agent_short, lists::{session_hue, session_initials}};
use crate::ui::style::{S2, Tokens};
use crate::ui::typography::{INITIALS, ITEM, Ink, META, PATH};
use crate::ui::usage::usage_colour;
use crate::ui::widgets::tag;

const ROW_H: f32 = 54.0;
/// The usage line under a session that has used something.
const USAGE_H: f32 = 18.0;
const USAGE_DOT_R: f32 = 3.0;
const USAGE_DOT_CEILING: f32 = 1_000_000.0;
const USAGE_DOT_LOG_UNIT: f32 = 1_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    Approval,
    Question,
    OutOfUsage,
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
        } else if s.out_of_tokens_notice().is_some() {
            Self::OutOfUsage
        } else if s.is_working() {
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
            Self::OutOfUsage => "Out of usage",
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
            Self::OutOfUsage | Self::Error => Ink::Danger,
            Self::Idle => Ink::Muted,
        }
    }
}

/// Snapshot of one open agent tab for the Active Sessions card.
#[derive(Clone)]
pub struct ActiveSession {
    pub tab_id: u64,
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub backend: BackendKind,
    pub active: bool,
    pub status: SessionStatus,
    pub usage: Option<UsageText>,
    pub tag_bg: Gradient,
    pub tag_fg: Color32,
}

impl ActiveSession {
    pub fn collect(acrux: &crate::ui::Acrux) -> Vec<Self> {
        let focused = acrux.focused().map(|tab| tab.id);
        let mut sessions: Vec<Self> = acrux
            .session_tabs()
            .filter_map(|tab| {
                let s = tab.state()?;
                let wt = acrux.agent_tokens(s.backend);
                let id = s.session_id.clone().unwrap_or_else(|| format!("tab-{}", tab.id));
                let title = tab
                    .title
                    .clone()
                    .or_else(|| s.session_title().map(str::to_owned))
                    .unwrap_or_else(|| s.workspace_short_name());
                Some(Self {
                    tab_id: tab.id,
                    id,
                    title,
                    cwd: s.cwd.clone(),
                    backend: s.backend,
                    active: Some(tab.id) == focused,
                    status: SessionStatus::from_state(&s, tab.unread),
                    usage: session_usage::describe(&s),
                    tag_bg: wt.soft_grad(),
                    tag_fg: wt.accent_strong,
                })
            })
            .collect();
        // Keep a stable order across parked/active tab swaps so picking a session never reorders it.
        sessions.sort_by_key(|s| s.tab_id);
        sessions
    }
}

pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let working = v.sessions.iter().filter(|s| s.status == SessionStatus::Working).count();
    let limited = v.sessions.iter().filter(|s| s.status == SessionStatus::OutOfUsage).count();
    let attention = v
        .sessions
        .iter()
        .filter(|s| matches!(s.status, SessionStatus::Approval | SessionStatus::Question))
        .count();
    let (meta, meta_ink) = if attention > 0 {
        (format!("{attention} waiting"), Ink::Warning)
    } else if limited > 0 {
        (format!("{limited} out of usage"), Ink::Danger)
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
        ui.spacing_mut().item_spacing.y = 4.0;
        for (i, sess) in v.sessions.iter().enumerate() {
            let r = ui.push_id(sess.tab_id, |ui| session_row(ui, sess, v.t, v.fx)).inner;
            v.ring(ui, Row::Session(i), r.rect, v.t.surface.row_radius());
            let mut hover = format!("{} · {}\n{}", sess.title, sess.status.label(), sess.cwd);
            if let Some(usage) = sess.usage.as_ref().filter(|usage| !usage.tooltip.is_empty()) {
                hover.push_str("\n\n");
                hover.push_str(&usage.tooltip);
            }
            if r.tip(hover).clicked() {
                acts.push(Act::Select(Section::Sessions, i + 1));
                acts.push(Act::SwitchTab(sess.tab_id));
            }
        }
    });
}

fn session_row(ui: &mut Ui, x: &ActiveSession, t: &Tokens, clock: fx::Fx) -> egui::Response {
    let h = if x.usage.is_some() { ROW_H + USAGE_H } else { ROW_H };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    crate::ui::remember_focus(ui.ctx(), x.tab_id, r.id);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &x.title));
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let p = ui.painter();
    if x.active {
        gradient_rect(p, rect, t.surface.row_radius(), &t.soft_grad());
        p.rect_stroke(rect, t.surface.row_radius(), Stroke::new(1.0, t.line), StrokeKind::Inside);
    } else if r.hovered() {
        p.rect_filled(rect, t.surface.row_radius(), t.hover);
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let cy = rect.top() + ROW_H / 2.0;
    let avatar = Rect::from_min_size(pos2(rect.left() + 8.0, cy - 17.0), Vec2::splat(34.0));
    let hue = session_hue(&x.id);
    gradient_rect(p, avatar, t.surface.tile_radius(), &Gradient::even(135.0, &[hsl(hue, 0.70, 0.48), hsl(hue + 40.0, 0.65, 0.38)]));
    p.rect_stroke(avatar, t.surface.tile_radius(), Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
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
    let dot_space = if matches!(
        x.status,
        SessionStatus::Working | SessionStatus::Approval | SessionStatus::Question
            | SessionStatus::Unread | SessionStatus::OutOfUsage
    ) {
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
    if let Some(usage) = &x.usage {
        usage_line(ui, usage, avatar.left(), side_r, sub_c + USAGE_H, t);
    }
    r
}

/// Token counts share one absolute, logarithmic colour scale across all context windows.
fn usage_line(ui: &Ui, usage: &UsageText, left: f32, right: f32, cy: f32, t: &Tokens) {
    let p = ui.painter();
    let ink = t.ink(Ink::Muted);
    let separator = META.galley(ui, " · ", ink);
    let dot_width = 2.0 * USAGE_DOT_R + S2;
    let parts = [
        usage.total.as_ref().map(|r| (r.label.as_str(), Some(r.tokens))),
        usage.context.as_ref().map(|r| (r.label.as_str(), Some(r.tokens))),
        usage.speed.as_deref().map(|label| (label, None)),
    ];
    let mut x = left;
    for (index, (label, tokens)) in parts.into_iter().flatten().enumerate() {
        let separator_width = if index == 0 { 0.0 } else { separator.size().x };
        let start = x + separator_width + if tokens.is_some() { dot_width } else { 0.0 };
        if right - start < S2 {
            break;
        }
        let text = META.galley_ellipsized(ui, label, ink, right - start);
        if index > 0 {
            card::put(p, separator.clone(), x, cy);
        }
        if let Some(tokens) = tokens {
            let scaled = (tokens as f32 / USAGE_DOT_LOG_UNIT).ln_1p();
            let ceiling = (USAGE_DOT_CEILING / USAGE_DOT_LOG_UNIT).ln_1p();
            let color = usage_colour(t.dark, scaled / ceiling);
            p.circle_filled(pos2(x + separator_width + USAGE_DOT_R, cy), USAGE_DOT_R, color);
        }
        x = start + text.size().x;
        let elided = text.elided;
        card::put(p, text, start, cy);
        if elided {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::usage::{UsageLevel, now_ms};

    #[test]
    fn quota_errors_override_working_and_unread_but_warnings_do_not() {
        let mut state = AppState::new(String::new(), Default::default());
        state.backend = BackendKind::Claude;
        state.connection = ConnectionState::Connected;
        state.limits.claude.exact = true;
        state.limits.claude.pct_5h = Some(0.92);
        assert_eq!(state.usage_view().notice.unwrap().level, UsageLevel::Warn);
        assert_eq!(SessionStatus::from_state(&state, true), SessionStatus::Unread);

        state.turn_active = true;
        assert_eq!(SessionStatus::from_state(&state, true), SessionStatus::Working);
        state.token_limit_error = Some("Usage limit reached".into());
        assert_eq!(state.usage_view().notice.unwrap().level, UsageLevel::Limit);
        assert_eq!(SessionStatus::from_state(&state, true), SessionStatus::OutOfUsage);

        state.token_limit_error = None;
        state.limits.claude.pct_5h = Some(1.0);
        assert_eq!(SessionStatus::from_state(&state, true), SessionStatus::OutOfUsage);
        state.limits.claude.resets_5h_at = Some(now_ms() - 1_000.0);
        assert_eq!(SessionStatus::from_state(&state, true), SessionStatus::Working);
    }

    #[test]
    fn picking_a_parked_session_does_not_reorder_active_sessions() {
        let ctx = egui::Context::default();
        let mut acrux = crate::ui::Acrux::new(&ctx, Some("empty".to_owned()));
        // Give the current tab a draft so `new_session` parks it instead of shutting it down.
        let first_id = acrux.focused().unwrap().id;
        acrux.focused_mut().unwrap().draft = "keep me parked".to_owned();
        acrux.new_session();
        let new_id = acrux.focused().unwrap().id;
        acrux.focused_mut().unwrap().draft = "keep new parked too".to_owned();

        let order = |a: &crate::ui::Acrux| -> Vec<u64> {
            ActiveSession::collect(a).into_iter().map(|s| s.tab_id).collect()
        };
        let before = order(&acrux);
        assert!(before.contains(&first_id) && before.contains(&new_id));
        assert!(acrux.select_session_tab(first_id));
        assert_eq!(order(&acrux), before);
        assert!(acrux.select_session_tab(new_id));
        assert_eq!(order(&acrux), before);
    }
}
