//! Remote: sharing this session to the phone (Orbit's bridge). Deck's ◌ Remote ("● Listening
//! (N phones)" and the URL, or "○ Off · Ctrl+Shift+L"; Ctrl+Shift+L toggles); look from Orbit mobile (the
//! connection chip with a live pulse, a mono URL field, a secondary button with the Phone icon).

use egui::{Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::card::{self, Head, put, put_right};
use super::{Act, Row, Section, View};
use crate::orbit::core::Cmd;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::tool::{self, Lead};
use crate::ui::typography::{CODE_LINE, Ink, META};
use crate::ui::widgets::{self, Btn};

pub fn card(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let s = v.state.as_deref();
    let url = s.and_then(|s| s.remote_url.clone());
    let phones = s.map_or(0, |s| s.remote_clients);
    let phones_label = format!("{phones} phone{}", if phones == 1 { "" } else { "s" });
    let head = Head {
        section: Section::Remote,
        icon: Icon::Phone,
        title: "Remote",
        meta: if url.is_some() { phones_label.clone() } else { "Off".into() },
        meta_ink: if url.is_some() && phones > 0 { Ink::Success } else { Ink::Muted },
        progress: None,
    };
    card::card(ui, v, acts, head, |ui, acts| {
        let t = v.t;
        // status line: chip on the left, phones on the right
        let (rect, _) = card::row(ui, 26.0, Sense::hover());
        let cy = rect.center().y;
        let (label, ink, lead) = if url.is_some() { ("Listening", Ink::Success, Lead::Pulse) } else { ("Off", Ink::Muted, Lead::None) };
        tool::chip(ui, rect.left() + tool::chip_width(ui, label, lead), cy, label, ink, lead, t, v.fx);
        let p = ui.painter();
        if url.is_some() {
            let x = put_right(p, META.galley(ui, &phones_label, t.ink(Ink::Muted)), rect.right(), cy);
            paint_icon(p, Icon::Phone, pos2(x - 10.0, cy), 12.0, t.ink(Ink::Muted));
        }
        if let Some(url) = &url {
            // the URL, copyable
            let (field, _) = card::row(ui, 30.0, Sense::hover());
            let p = ui.painter();
            p.rect(field, t.surface.ctrl_radius, t.code, Stroke::new(1.0, t.fx.border), StrokeKind::Inside);
            let copy = egui::Rect::from_center_size(pos2(field.right() - 15.0, field.center().y), vec2(24.0, 24.0));
            let g = CODE_LINE.galley_ellipsized(ui, url, t.ink(Ink::Secondary), copy.left() - 4.0 - (field.left() + 8.0));
            put(ui.painter(), g, field.left() + 8.0, field.center().y);
            v.ring(ui, Row::CopyUrl, copy, t.surface.ctrl_radius);
            if widgets::icon_button(ui, copy, "Copy URL", Icon::Copy, 13.0, true, t).clicked() {
                acts.push(Act::Copy(url.clone()));
            }
        } else {
            let text = if cfg!(target_os = "linux") {
                "Share an isolated workspace with your phone."
            } else {
                "Share this session to Naron on your phone."
            };
            card::empty(ui, text, t);
        }
        if let Some(code) = s.and_then(|s| s.remote_pair_code.as_deref()) {
            card::empty(ui, &format!("Pairing code {code}. Same on that device?"), t);
            let (rect, _) = card::row(ui, 32.0, Sense::hover());
            let mut left = rect.left();
            for (label, kind, accept) in [("Codes match", Btn::Primary, true), ("Reject", Btn::Secondary, false)] {
                let w = widgets::button_width(ui, None, label);
                let btn = egui::Rect::from_min_size(pos2(left, rect.top()), vec2(w, rect.height()));
                if widgets::button(ui, btn, kind, t.surface.ctrl_radius, None, label, true, t).clicked() {
                    acts.push(Act::Send(Cmd::PairDecision(accept)));
                }
                left = btn.right() + 8.0;
            }
        }
        // the action
        let (rect, _) = card::row(ui, 32.0, Sense::hover());
        let label = if url.is_some() { "Stop sharing" } else { "Share to phone" };
        let w = widgets::button_width(ui, Some(14.0), label);
        let btn = egui::Rect::from_min_size(rect.min, vec2(w, rect.height()));
        let kind = if url.is_some() { Btn::Secondary } else { Btn::Primary };
        v.ring(ui, Row::Share, btn, t.surface.ctrl_radius);
        if widgets::button(ui, btn, kind, t.surface.ctrl_radius, Some((Icon::Phone, 14.0)), label, s.is_some(), t).tip("Ctrl+Shift+L").clicked() {
            acts.push(Act::Send(Cmd::ToggleRemote));
        }
        put_right(ui.painter(), META.galley(ui, "Ctrl+Shift+L", t.ink(Ink::Muted)), rect.right(), rect.center().y);
    });
}
