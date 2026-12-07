//! About (mobile's tab): diagnostics, versions, the settings folder and where Orbit is.

use egui::Ui;

use super::Ask;
use super::kit::{button, checkbox, hint, pair, pre, row, section};
use super::versions;
use crate::ui::Acrux;
use crate::orbit::state::AppState;
use crate::ui::icons::Icon;
use crate::ui::sidebar::AGENTS;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::widgets::Btn;

pub fn show(ui: &mut Ui, acrux: &mut Acrux, state: Option<&AppState>, t: &Tokens) -> Option<Ask> {
    let mut asked = None;
    if versions::result().is_none() && !versions::running() {
        versions::refresh(ui.ctx());
    }
    let (fps, worst) = frame_stats(ui);
    section(ui, Category::Search, Icon::Terminal, "Diagnostics", "", t, |ui| {
        hint(
            ui,
            "The event log contains agent traffic and app errors. The crash log keeps Acrux's crashes. The terminal log (off by default) records what terminal tabs printed.",
            t,
        );
        if checkbox(ui, &mut acrux.prefs.terminal_log, "Record terminal tabs to a separate log", t) {
            crate::terminal_log::set_enabled(acrux.prefs.terminal_log);
            if acrux.demo.is_none() {
                acrux.prefs.save();
            }
        }
        if log_buttons(ui, acrux.prefs.terminal_log, t) {
            asked = Some(Ask::OpenEventLog);
        }
    });
    section(ui, Category::Read, Icon::Orbit, "System & versions", "", t, |ui| {
        pair(ui, crate::APP_TITLE, &format!("v{} · P{}", env!("CARGO_PKG_VERSION"), crate::PEER_COMPAT), t);
        let peer = state.filter(|s| s.remote_peer);
        if let Some(bridge) = peer.and_then(|s| s.peer_versions(None)) {
            pair(ui, "Linked computer", bridge, t);
        }
        for kind in AGENTS {
            let status = state.and_then(|s| s.availability(kind)).map_or("Not checked", |a| a.label());
            let version = match peer {
                Some(s) => s.peer_versions(Some(kind)).map(str::to_owned),
                None => versions::TOOLS
                    .iter()
                    .position(|(_, bin)| *bin == kind.short_label())
                    .and_then(|i| versions::result().and_then(|v| v.get(i).cloned().flatten())),
            };
            pair(ui, kind.label(), &version.map_or_else(|| status.to_owned(), |v| format!("{v} · {status}")), t);
        }
        if let Some(found) = versions::result()
            && let Some(i) = versions::TOOLS.iter().position(|(_, bin)| *bin == "micro")
        {
            pair(ui, versions::TOOLS[i].0, found.get(i).cloned().flatten().as_deref().unwrap_or("Not installed"), t);
        }
        if fps > 0.0 {
            pair(ui, "Renderer", &format!("{fps:.0} fps · worst {worst:.0} ms"), t);
        }
        pair(ui, "Platform", &format!("{} {}", std::env::consts::OS, std::env::consts::ARCH), t);
        let dir = crate::config_dir().map(|d| d.display().to_string()).unwrap_or_default();
        pair(ui, "Settings folder", &dir, t);
        row(ui, |ui| {
            if button(ui, Btn::Ghost, Some(Icon::Refresh), "Refresh", state.is_some(), t) {
                asked = Some(Ask::CheckAgents);
                versions::refresh(ui.ctx());
            }
            if button(ui, Btn::Ghost, Some(Icon::Copy), "Copy folder path", true, t) {
                asked = Some(Ask::CopyFolder);
            }
        });
    });
    section(ui, Category::Web, Icon::Phone, "On a phone or tablet?", "Acrux is for desktops only", t, |ui| {
        hint(ui, "Get Orbit, the mobile app (Android). It can connect to this computer: see Bridges.", t);
        if button(ui, Btn::Primary, Some(Icon::Globe), "Get Orbit", true, t) {
            asked = Some(Ask::OpenUrl(crate::ui::system::ORBIT_URL.to_owned()));
        }
    });
    asked
}

/// Mobile's Diagnostics log view: a button per log, and the log with Copy once opened.
fn log_buttons(ui: &mut Ui, terminal_log: bool, t: &Tokens) -> bool {
    // The log opened (`crash` or `terminal`) and the text read when it opened.
    let id = egui::Id::unique("acrux-crash-log");
    let mut open: Option<(&'static str, String)> = ui.data(|d| d.get_temp(id));
    let mut open_events = false;
    row(ui, |ui| {
        let available = crate::event_log::is_available();
        open_events = button(ui, Btn::Secondary, None, "Open event log", available, t);
        for (kind, label) in [("terminal", "Terminal log"), ("crash", "Crash log")] {
            if button(ui, Btn::Secondary, None, label, true, t) {
                open = match open {
                    Some((current, _)) if current == kind => None,
                    _ => {
                        let dir = crate::state_dir();
                        let read = |f: fn(&std::path::Path) -> String| dir.as_deref().map(f).unwrap_or_default();
                        let text = if kind == "crash" { read(crate::crash::read) } else { read(crate::terminal_log::read) };
                        Some((kind, text))
                    }
                };
            }
        }
    });
    if let Some((kind, log)) = &open {
        let (empty, copy) = if *kind == "crash" {
            ("Nothing has crashed.", "Copy crash log")
        } else if terminal_log {
            ("Nothing recorded yet. Use a terminal tab.", "Copy terminal log")
        } else {
            ("Terminal logging is off. Turn it on above, then use a terminal tab.", "Copy terminal log")
        };
        if log.is_empty() {
            hint(ui, empty, t);
        } else {
            pre(ui, log, t);
            if button(ui, Btn::Ghost, Some(Icon::Copy), copy, true, t) {
                ui.ctx().copy_text(log.clone());
            }
        }
    }
    ui.data_mut(|d| {
        if let Some(open) = open {
            d.insert_temp(id, open);
        } else {
            d.remove::<(&'static str, String)>(id);
        }
    });
    open_events
}

/// Frames per second and the slowest frame (ms) over the last 120 frames, while the app draws.
fn frame_stats(ui: &Ui) -> (f32, f32) {
    let id = egui::Id::unique("acrux-frame-dts");
    let dt = ui.input(|i| i.unstable_dt);
    let mut dts: Vec<f32> = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    // egui only repaints on input, so a long gap is idle time, not a slow frame.
    if dt > 0.0 && dt < 0.25 {
        dts.push(dt);
    }
    if dts.len() > 120 {
        dts.remove(0);
    }
    let result = if dts.is_empty() {
        (0.0, 0.0)
    } else {
        (dts.len() as f32 / dts.iter().sum::<f32>(), dts.iter().copied().fold(0.0, f32::max) * 1000.0)
    };
    ui.data_mut(|d| d.insert_temp(id, dts));
    result
}
