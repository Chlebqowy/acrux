//! About (mobile's tab): diagnostics, versions, the settings folder and where Orbit is.

use egui::Ui;

use super::Ask;
use super::kit::{button, hint, pair, pre, row, section};
use crate::orbit::state::AppState;
use crate::ui::icons::Icon;
use crate::ui::sidebar::AGENTS;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::widgets::Btn;

pub fn show(ui: &mut Ui, state: Option<&AppState>, t: &Tokens) -> Option<Ask> {
    let mut asked = None;
    section(ui, Category::Search, Icon::Terminal, "Diagnostics", "", t, |ui| {
        hint(ui, "The event log contains agent traffic and app errors. The crash log keeps Acrux's crashes.", t);
        if log_buttons(ui, t) {
            asked = Some(Ask::OpenEventLog);
        }
    });
    section(ui, Category::Read, Icon::Orbit, "System & versions", "", t, |ui| {
        pair(ui, crate::APP_TITLE, &format!("v{} · P{}", env!("CARGO_PKG_VERSION"), crate::PEER_COMPAT), t);
        for kind in AGENTS {
            let status = state.and_then(|s| s.agent_registry.get(kind)).map_or("Not checked", |a| a.availability.label());
            pair(ui, kind.label(), status, t);
        }
        pair(ui, "Platform", &format!("{} {}", std::env::consts::OS, std::env::consts::ARCH), t);
        let dir = crate::config_dir().map(|d| d.display().to_string()).unwrap_or_default();
        pair(ui, "Settings folder", &dir, t);
        row(ui, |ui| {
            if button(ui, Btn::Ghost, Some(Icon::Refresh), "Refresh", state.is_some(), t) {
                asked = Some(Ask::CheckAgents);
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

/// Mobile's Diagnostics log view: the crash log button, and the log with Copy once opened.
fn log_buttons(ui: &mut Ui, t: &Tokens) -> bool {
    // The text read when the view was opened; `None` while it is closed.
    let id = egui::Id::unique("acrux-crash-log");
    let mut text: Option<String> = ui.data(|d| d.get_temp(id));
    let mut open_events = false;
    row(ui, |ui| {
        let available = crate::event_log::is_available();
        open_events = button(ui, Btn::Secondary, None, "Open event log", available, t);
        if button(ui, Btn::Secondary, None, "Crash log", true, t) {
            text = match text {
                Some(_) => None,
                None => Some(crate::state_dir().map(|d| crate::crash::read(&d)).unwrap_or_default()),
            };
        }
    });
    if let Some(log) = &text {
        if log.is_empty() {
            hint(ui, "Nothing has crashed.", t);
        } else {
            pre(ui, log, t);
            if button(ui, Btn::Ghost, Some(Icon::Copy), "Copy crash log", true, t) {
                ui.ctx().copy_text(log.clone());
            }
        }
    }
    ui.data_mut(|d| {
        if let Some(text) = text {
            d.insert_temp(id, text);
        } else {
            d.remove::<String>(id);
        }
    });
    open_events
}
