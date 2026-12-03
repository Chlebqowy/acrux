//! About (mobile's tab): versions, the settings folder, diagnostics and where Orbit is.

use egui::Ui;

use super::Ask;
use super::kit::{button, hint, pair, row, section, wip_buttons, wip_row};
use crate::orbit::state::AppState;
use crate::ui::icons::Icon;
use crate::ui::sidebar::AGENTS;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::widgets::Btn;

pub fn show(ui: &mut Ui, state: Option<&AppState>, t: &Tokens) -> Option<Ask> {
    let mut asked = None;
    section(ui, Category::Web, Icon::Phone, "On a phone or tablet?", "Acrux is for desktops only", t, |ui| {
        hint(ui, "Get Orbit, the mobile app (Android). It can connect to this computer: see Bridges.", t);
        if button(ui, Btn::Primary, Some(Icon::Globe), "Get Orbit", true, t) {
            asked = Some(Ask::OpenUrl(crate::ui::system::ORBIT_URL.to_owned()));
        }
    });
    section(ui, Category::Read, Icon::Orbit, "System & versions", "", t, |ui| {
        pair(ui, crate::APP_TITLE, concat!("v", env!("CARGO_PKG_VERSION")), t);
        pair(ui, "Platform", &format!("{} {}", std::env::consts::OS, std::env::consts::ARCH), t);
        let dir = crate::config_dir().map(|d| d.display().to_string()).unwrap_or_default();
        pair(ui, "Settings folder", &dir, t);
        for kind in AGENTS {
            let status = state.and_then(|s| s.agent_registry.get(kind)).map_or("Not checked", |a| a.availability.label());
            pair(ui, kind.label(), status, t);
        }
        row(ui, |ui| {
            if button(ui, Btn::Ghost, Some(Icon::Refresh), "Refresh", state.is_some(), t) {
                asked = Some(Ask::CheckAgents);
            }
            if button(ui, Btn::Ghost, Some(Icon::Copy), "Copy folder path", true, t) {
                asked = Some(Ask::CopyFolder);
            }
        });
    });
    section(ui, Category::Search, Icon::Terminal, "Diagnostics", "", t, |ui| {
        wip_buttons(ui, &["Event log"], "Acrux keeps no event log yet; errors are printed to the terminal.", t);
        wip_row(ui, "Terminal log", "Acrux has no terminal of its own to record.", t);
    });
    asked
}
