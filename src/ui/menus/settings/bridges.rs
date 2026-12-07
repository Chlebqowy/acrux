//! Bridges (mobile's tab): the machines running Orbit's bridge, quick pairing, Claude Remote
//! Control and this computer's pairing link.

use egui::{Color32, Rect, Sense, Ui, pos2, vec2};

use super::Ask;
use super::form::{Form, full_url, parse_pairing};
use super::kit::{
    Input, boxed, button, checkbox, field, hint, inline_form, input, note, pill, pre, row, section, segmented,
};
use crate::orbit::remote::{PairClient, PairEvent};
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
    joining: &mut Option<Joining>,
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
            form.add_peer(Peer { name, url: "https://192.168.1.100:8787".into(), ..Peer::default() });
        }
        field(ui, "Link type", t, |ui| {
            segmented(ui, &["Orbit bridge", "Claude Remote Control"], &mut form.link_type, t);
        });
        if form.link_type == 0 {
            field(ui, "Quick pair (paste a pairing link from another device)", t, |ui| {
                if inline_form(ui, "Pairing link", &mut form.pair, "orbit://pair?url=https://…", "Apply", t) {
                    match parse_pairing(&form.pair) {
                        Some((mut peer, invite)) => {
                            if peer.name.is_empty() {
                                peer.name = format!("Peer {}", form.peers.len());
                            }
                            error.clear();
                            match invite {
                                Some(invite) => match Joining::start(ui.ctx(), peer, &invite) {
                                    Ok(request) => {
                                        *joining = Some(request);
                                        form.pair.clear();
                                    }
                                    Err(problem) => *error = problem,
                                },
                                None => {
                                    form.add_peer(peer);
                                    form.pair.clear();
                                }
                            }
                        }
                        None => *error = "Paste an orbit://pair?… link or a \"<url> <token>\" line.".into(),
                    }
                }
            });
        } else {
            field(ui, "Claude Remote Control link", t, |ui| {
                hint(ui, "Run /rc in Claude Code on the other computer, then paste the session link. It opens in your browser.", t);
                if inline_form(ui, "Remote Control link", &mut form.rc_link, "https://claude.ai/code/…", "Join session", t) {
                    match super::actions::join_remote_control(ui.ctx(), &form.rc_link) {
                        Ok(()) => error.clear(),
                        Err(problem) => *error = problem.into(),
                    }
                }
            });
        }
        if joining_box(ui, form, joining, error, t) {
            asked = Some(Ask::SavePaired);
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
                    if input(ui, "Bridge URL", &mut peer.url, "https://100.64.0.12:8787", Input::Code, t).changed() {
                        error.clear();
                    }
                });
                field(ui, "Auth token (from the pairing link or the bridge's start script)", t, |ui| {
                    input(ui, "Auth token", &mut peer.token, "Paste bearer token", Input::Secret, t);
                });
                field(ui, "Default workspace path (optional)", t, |ui| {
                    input(ui, "Default workspace", &mut peer.default_workspace, "Bridge default", Input::Code, t);
                });
                checkbox(ui, &mut peer.hide_url, "Hide this address in the sidebar", t);
                row(ui, |ui| {
                    let ready = state.is_some() && full_url(&peer.url) && !peer.token.trim().contains(char::is_whitespace);
                    if button(ui, Btn::Primary, None, "Use", ready, t) {
                        asked = Some(Ask::Connect {
                            url: peer.url.trim().to_owned(),
                            token: peer.token.trim().to_owned(),
                            workspace: peer.default_workspace.trim().to_owned(),
                            fingerprint: peer.fingerprint.clone(),
                        });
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
    claude_rc_section(ui, &mut asked, error, t);
    section(ui, Category::Web, Icon::Phone, "Pair another device", "Let a phone or PC connect to this computer", t, |ui| {
        let shared = state.and_then(|s| s.remote_url.as_deref());
        match shared {
            Some(url) => pre(ui, &format!("Sharing this tab on {url}"), t),
            None => pre(ui, "Start sharing (Ctrl+Shift+L) to get a pairing link.", t),
        }
        note(ui, PAIRING_WARNING, t.warning);
        if let Some(code) = state.and_then(|s| s.remote_pair_code.as_deref()) {
            boxed(ui, t, |ui| {
                pre(ui, &format!("A device wants to pair. Code: {code}"), t);
                hint(ui, "Accept only if that device shows the same code.", t);
                row(ui, |ui| {
                    if button(ui, Btn::Primary, None, "Codes match", true, t) {
                        asked = Some(Ask::PairDecision(true));
                    }
                    if button(ui, Btn::Danger, None, "Reject", true, t) {
                        asked = Some(Ask::PairDecision(false));
                    }
                });
            });
        }
        row(ui, |ui| {
            let text = if shared.is_some() { "Stop sharing" } else { "Start sharing" };
            if button(ui, Btn::Secondary, Some(Icon::Phone), text, state.is_some(), t) {
                asked = Some(Ask::ToggleShare);
            }
            let link = state.and_then(|s| s.remote_link.as_deref());
            if button(ui, Btn::Ghost, Some(Icon::Copy), "Copy pairing link", link.is_some(), t) {
                asked = Some(Ask::CopyPairing);
            }
            if button(ui, Btn::Danger, Some(Icon::Trash), "Forget phones", state.is_some(), t) {
                asked = Some(Ask::ForgetDevices);
            }
        });
        hint(ui, "Each link pairs one device. Forget phones revokes every linked phone and computer.", t);
        if let Some(link) = state.and_then(|s| s.remote_link.as_deref()) {
            field(ui, "Pair another device (QR code)", t, |ui| paint_qr_code(ui, link, t));
        }
    });
    asked
}

/// What whoever holds the link can do; Orbit shows the same words.
const PAIRING_WARNING: &str = "A paired device gets full control of this computer: it can run commands, read and     change files and use your signed-in agents. Pair only your own devices and keep the link private.";

/// This computer's request to be let in by another one.
pub struct Joining {
    client: PairClient,
    peer: Peer,
    code: Option<String>,
    confirmed: bool,
}

impl std::fmt::Debug for Joining {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Joining").field("peer", &self.peer.name).finish_non_exhaustive()
    }
}

impl Joining {
    fn start(ctx: &egui::Context, peer: Peer, invite: &str) -> Result<Self, String> {
        let repaint = ctx.clone();
        let fingerprint = peer.fingerprint.as_deref().unwrap_or_default();
        let client = PairClient::start(&peer.url, invite, fingerprint, move || repaint.request_repaint())?;
        Ok(Self { client, peer, code: None, confirmed: false })
    }
}

/// Orbit's "Confirm on both devices" box. True once the new peer is in the form.
fn joining_box(ui: &mut Ui, form: &mut Form, joining: &mut Option<Joining>, error: &mut String, t: &Tokens) -> bool {
    let Some(request) = joining.as_mut() else { return false };
    let mut token = None;
    let mut over = false;
    for event in request.client.poll() {
        match event {
            PairEvent::Code(code) => request.code = Some(code),
            PairEvent::Linked(new) => token = Some(new),
            PairEvent::Error(problem) => {
                *error = problem;
                over = true;
            }
        }
    }
    if let Some(token) = token {
        let mut peer = joining.take().expect("checked above").peer;
        peer.token = token;
        // Pairing again with a known address renews that peer.
        match form.peers.iter().position(|known| known.url == peer.url && !known.builtin) {
            Some(index) => {
                form.peers[index].token = peer.token;
                form.peers[index].fingerprint = peer.fingerprint;
                form.peer = index;
            }
            None => form.add_peer(peer),
        }
        return true;
    }
    boxed(ui, t, |ui| {
        match &request.code {
            Some(code) => {
                pre(ui, &format!("Confirm on both devices. Code: {code}"), t);
                let waiting = if request.confirmed { "Waiting for the other computer to confirm." } else { "Check that the other computer shows the same code." };
                hint(ui, waiting, t);
            }
            None => hint(ui, "Connecting…", t),
        }
        row(ui, |ui| {
            let ready = request.code.is_some() && !request.confirmed;
            if button(ui, Btn::Primary, None, "Confirm", ready, t) {
                request.client.confirm();
                request.confirmed = true;
            }
            over |= button(ui, Btn::Ghost, None, "Cancel pairing", true, t);
        });
    });
    if over {
        *joining = None;
    }
    false
}

/// Orbit mobile's QR drawing, with a white quiet zone for scanners.
fn paint_qr_code(ui: &mut Ui, data: &str, t: &Tokens) {
    let Ok(code) = qrcode::QrCode::new(data.as_bytes()) else {
        note(ui, "Could not encode QR code", t.danger);
        return;
    };
    let n = code.width();
    let quiet = 4;
    let total = n + quiet * 2;
    let side = ui.available_width().clamp(140.0, 210.0);
    let cell = (side / total as f32).floor().max(1.0);
    let exact = cell * total as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(exact, exact), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, Color32::WHITE);
    for y in 0..n {
        for x in 0..n {
            if code[(x, y)] == qrcode::Color::Dark {
                let min = pos2(
                    rect.left() + (x + quiet) as f32 * cell,
                    rect.top() + (y + quiet) as f32 * cell,
                );
                painter.rect_filled(Rect::from_min_size(min, vec2(cell, cell)), 0.0, Color32::BLACK);
            }
        }
    }
}

/// Orbit's "Claude Remote Control on PC (`claude rc`)" box, for this computer: start or stop
/// `claude remote-control`, then join its session or copy the link.
fn claude_rc_section(ui: &mut Ui, asked: &mut Option<Ask>, error: &mut String, t: &Tokens) {
    use crate::orbit::claude_rc;
    let rc = claude_rc::status();
    let state = if rc.running { "Running" } else { "Stopped" };
    section(ui, Category::Exec, Icon::Terminal, "Claude Remote Control", &format!("claude remote-control · {state}"), t, |ui| {
        hint(ui, "Lets you continue a Claude Code session from the Claude app or claude.ai/code. It stops when Acrux closes.", t);
        row(ui, |ui| {
            if rc.running {
                if button(ui, Btn::Danger, None, "Stop claude rc", true, t) {
                    *asked = Some(Ask::RemoteControl(false));
                }
            } else if button(ui, Btn::Primary, None, "Start claude rc", claude_rc::available(), t) {
                *asked = Some(Ask::RemoteControl(true));
            }
            if !rc.url.is_empty() {
                if button(ui, Btn::Secondary, None, "Join session", true, t) {
                    match super::actions::join_remote_control(ui.ctx(), &rc.url) {
                        Ok(()) => error.clear(),
                        Err(problem) => *error = problem.into(),
                    }
                }
                if button(ui, Btn::Ghost, Some(Icon::Copy), "Copy URL", true, t) {
                    *asked = Some(Ask::CopyRcLink(rc.url.clone()));
                }
            }
        });
        if !rc.log.is_empty() {
            pre(ui, &rc.log, t);
        }
    });
}
