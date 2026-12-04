//! Bridges (mobile's tab): the machines running Orbit's bridge, quick pairing, Claude Remote
//! Control and this computer's pairing link.

use egui::Ui;

use super::Ask;
use super::form::{Form, parse_peer};
use super::kit::{
    Input, boxed, button, field, hint, inline_form, input, note, pill, pre, row, section, segmented, wip_row,
};
use crate::orbit::remote::link::{PairLink, full_url};
use crate::orbit::state::AppState;
use crate::ui::icons::Icon;
use crate::ui::prefs::Peer;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::widgets::Btn;

pub fn show(
    ui: &mut Ui,
    form: &mut Form,
    state: Option<&AppState>,
    error: &mut String,
    t: &Tokens,
) -> Option<Ask> {
    let mut asked = None;
    form.peer = form.peer.min(form.peers.len() - 1);
    section(ui, Category::Read, Icon::Orbit, "Bridge peers & pairing", "Other machines running Orbit", t, |ui| {
        let mut add = false;
        row(ui, |ui| {
            for (i, peer) in form.peers.iter().enumerate() {
                let name = if peer.name.is_empty() { "Unnamed" } else { &peer.name };
                if pill(ui, None, name, i == form.peer, t) {
                    form.peer = i;
                }
            }
            add = pill(ui, Some(Icon::Plus), "Peer", false, t);
        });
        if add {
            let name = format!("Peer {}", form.peers.len());
            form.add_peer(Peer { name, url: "https://192.168.1.100:8788".into(), ..Peer::default() });
        }
        field(ui, "Link type", t, |ui| {
            segmented(ui, &["Orbit bridge", "Claude Remote Control"], &mut form.link_type, t);
        });
        if form.link_type == 0 {
            field(ui, "Quick pair (paste a pairing link from another device)", t, |ui| {
                if inline_form(ui, "Pairing link", &mut form.pair, "orbit://pair?url=https://…&token=…", "Apply", t) {
                    match parse_peer(&form.pair) {
                        Ok(mut peer) => {
                            if peer.name.is_empty() {
                                peer.name = format!("Peer {}", form.peers.len());
                            }
                            form.add_peer(peer);
                            form.pair.clear();
                            error.clear();
                        }
                        Err(why) => *error = why.into(),
                    }
                }
            });
        } else {
            field(ui, "Claude Remote Control link", t, |ui| {
                hint(ui, "Run /rc in Claude Code on the other computer, then paste the session link. It opens in your browser.", t);
                if inline_form(ui, "Remote Control link", &mut form.rc_link, "https://claude.ai/code/…", "Join session", t) {
                    let link = form.rc_link.trim();
                    if link.starts_with("https://claude.ai/") {
                        asked = Some(Ask::OpenUrl(link.to_owned()));
                        error.clear();
                    } else {
                        *error = "A Remote Control link starts with https://claude.ai/".into();
                    }
                }
                wip_row(ui, "Joining inside Acrux", "Claude only offers Remote Control through claude.ai.", t);
            });
        }
        if !error.is_empty() {
            note(ui, error, t.danger);
        }

        let index = form.peer;
        let builtin = form.peers[index].builtin;
        let mut remove = false;
        ui.push_id(("peer", index), |ui| {
            boxed(ui, t, |ui| {
                let peer = &mut form.peers[index];
                if !builtin {
                    field(ui, "Peer name", t, |ui| {
                        input(ui, "Peer name", &mut peer.name, "Work PC / Phone", Input::Text, t);
                    });
                }
                field(ui, "Bridge URL", t, |ui| {
                    if input(ui, "Bridge URL", &mut peer.url, "https://100.64.0.12:8788", Input::Code, t).changed() {
                        // The certificate belonged to the old address.
                        peer.fingerprint.clear();
                        error.clear();
                    }
                });
                field(ui, "Auth token (from the pairing link or the bridge's start script)", t, |ui| {
                    input(ui, "Auth token", &mut peer.token, "Paste bearer token", Input::Secret, t);
                });
                wip_row(ui, "Default workspace", "A peer chooses its own folder; Acrux can't set it yet.", t);
                wip_row(ui, "Hide this address", "The sidebar doesn't show peer addresses yet.", t);
                row(ui, |ui| {
                    let ready = state.is_some() && full_url(&peer.url) && !peer.token.trim().contains(char::is_whitespace);
                    if button(ui, Btn::Primary, None, "Use", ready, t) {
                        asked = Some(Ask::Connect(PairLink {
                            url: peer.url.trim().to_owned(),
                            token: peer.token.trim().to_owned(),
                            fingerprint: peer.fingerprint.clone(),
                            ..PairLink::default()
                        }));
                    }
                    if button(ui, Btn::Secondary, Some(Icon::Refresh), "Disconnect", state.is_some(), t) {
                        asked = Some(Ask::Disconnect);
                    }
                    if !builtin {
                        remove = button(ui, Btn::Danger, Some(Icon::Trash), "Remove peer", true, t);
                    }
                });
                hint(ui, "Use drives the peer's agent in the focused tab; Disconnect returns to this computer's.", t);
            });
        });
        if remove {
            form.peers.remove(index);
            form.peer = 0;
        }
    });
    section(ui, Category::Web, Icon::Phone, "Pair a phone", "Drive this tab from Orbit on your phone", t, |ui| {
        let shared = state.and_then(|s| s.remote_url.as_deref());
        match shared {
            Some(url) => pre(ui, &format!("Sharing this tab on {url}"), t),
            None => pre(ui, "Start sharing (Ctrl+Shift+L) to get a pairing link.", t),
        }
        if let Some(code) = state.and_then(|s| s.remote_pair_code.as_deref()) {
            pre(ui, &format!("A phone wants to pair. Code: {code}"), t);
            hint(ui, "Accept only if your phone shows the same code.", t);
            row(ui, |ui| {
                if button(ui, Btn::Primary, None, "Codes match", true, t) {
                    asked = Some(Ask::Pair(true));
                }
                if button(ui, Btn::Danger, None, "Reject", true, t) {
                    asked = Some(Ask::Pair(false));
                }
            });
        }
        row(ui, |ui| {
            let text = if shared.is_some() { "Stop sharing" } else { "Start sharing" };
            if button(ui, Btn::Secondary, Some(Icon::Phone), text, state.is_some(), t) {
                asked = Some(Ask::ToggleShare);
            }
            if button(ui, Btn::Ghost, Some(Icon::Copy), "Copy pairing link", shared.is_some(), t) {
                asked = Some(Ask::CopyPairing);
            }
            if button(ui, Btn::Danger, Some(Icon::Trash), "Forget phones", state.is_some(), t) {
                asked = Some(Ask::ForgetPhones);
            }
        });
        hint(ui, "In Orbit: Settings > Bridges > Quick pair, paste the link, then compare the codes. Each link works once.", t);
        wip_row(ui, "QR code", "Acrux can't draw one yet: send the link to your phone and paste it.", t);
    });
    asked
}
