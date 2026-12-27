//! About (mobile's tab): diagnostics, versions, the settings folder and Naron on mobile.

use egui::Ui;

use super::Ask;
use super::kit::{button, checkbox, hint, pair, pre, row, section};
use super::versions;
use crate::ui::Acrux;
use crate::orbit::backend::BackendKind;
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
    const SUPPORT_EMAIL: Option<&str> = None;
    const TRACKER: &str = "https://github.com/Chlebqowy/acrux/issues";
    if crate::TESTING {
        section(ui, Category::Web, Icon::Alert, "Acrux Testing", "", t, |ui| {
            hint(ui, "This is a separate app, not a nightly of Acrux. It installs next to Acrux and keeps its own settings, sessions, cloud checkouts and bridge port, so Acrux keeps working as it is.", t);
            hint(ui, "It can still break things. The agent CLIs with their sign-ins, settings and conversations are shared with Acrux. Changing them here changes them there too.", t);
        });
    }
    section(ui, Category::Web, Icon::Globe, "Report an issue", "", t, |ui| {
        if SUPPORT_EMAIL.is_none() {
            hint(ui, "Email reporting is not configured yet.", t);
        }
        row(ui, |ui| {
            if button(ui, Btn::Primary, None, "Report on GitHub", true, t) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!("{TRACKER}/new")));
            }
            if button(ui, Btn::Secondary, None, "View issues", true, t) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(TRACKER));
            }
            if button(ui, Btn::Secondary, None, "Email", SUPPORT_EMAIL.is_some(), t)
                && let Some(address) = SUPPORT_EMAIL
            {
                let version = env!("CARGO_PKG_VERSION");
                let body = format!("Acrux {version} ({} {})\r\n\r\nWhat happened?\r\n\r\nSteps to reproduce\r\n\r\nExpected result\r\n", std::env::consts::OS, std::env::consts::ARCH);
                let body = url::form_urlencoded::byte_serialize(body.as_bytes()).collect::<String>().replace('+', "%20");
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!("mailto:{address}?subject=Acrux%20issue&body={body}")));
            }
        });
    });
    section(ui, Category::Web, Icon::Phone, "Naron on mobile", "Explore Naron, the Android companion for Acrux.", t, |ui| {
        if button(ui, Btn::Secondary, None, "Visit Naron", true, t) {
            asked = Some(Ask::OpenUrl(crate::ui::system::NARON_URL.to_owned()));
        }
    });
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
                None if kind == BackendKind::Local => versions::local(),
                None => versions::of(kind.short_label()),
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
