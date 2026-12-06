//! The new-tab picker's second page: what an app tab holds. Recent commands, then the windows
//! other apps show now, and a field for any command (the model picker's custom row).

use egui::{Context, Id};

use super::TabCmd;
use crate::ui::app_tab::Source;
use crate::ui::menus::list::Row;
use crate::ui::Acrux;

/// How often the open windows are listed again while the page is up.
const RELIST_SECS: f64 = 1.0;

/// One row of the page.
#[derive(Debug, Clone)]
pub(super) struct Pick {
    pub row: Row,
    pub command: TabCmd,
}

fn windows_id() -> Id {
    Id::unique("acrux-app-picker-windows")
}

fn field_id() -> Id {
    Id::unique("acrux-app-picker-command")
}

fn focus_id() -> Id {
    Id::unique("acrux-app-picker-focus")
}

/// Forgets the listed windows and the typed command (the page was opened anew); the command
/// field takes the keyboard once it is drawn.
pub(super) fn reset(ctx: &Context) {
    ctx.data_mut(|d| {
        d.remove::<(f64, Vec<apphost::WindowInfo>)>(windows_id());
        d.remove::<String>(field_id());
        d.insert_temp(focus_id(), true);
    });
}

/// Whether the command field should take the keyboard now (once per opening).
pub(super) fn take_focus(ctx: &Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(focus_id())).unwrap_or(false)
}

/// The open windows, listed again every [`RELIST_SECS`] (none in demos).
fn windows(acrux: &Acrux) -> Vec<apphost::WindowInfo> {
    if acrux.demo.is_some() {
        return Vec::new();
    }
    let now = acrux.ctx.input(|i| i.time);
    let cached = acrux.ctx.data(|d| d.get_temp::<(f64, Vec<apphost::WindowInfo>)>(windows_id()));
    match cached {
        Some((at, list)) if now - at < RELIST_SECS => list,
        _ => {
            let list = apphost::windows();
            acrux.ctx.data_mut(|d| d.insert_temp(windows_id(), (now, list.clone())));
            acrux.ctx.request_repaint_after(std::time::Duration::from_secs_f64(RELIST_SECS));
            list
        }
    }
}

pub(super) fn picks(acrux: &Acrux) -> Vec<Pick> {
    let recent = acrux.prefs.recent_apps.iter().filter_map(|line| {
        let launch = apphost::Launch::parse(line)?;
        let row = Row { key: format!("run:{line}"), name: line.clone(), desc: "Start".to_owned(), selected: false, ..Default::default() };
        Some(Pick { row, command: TabCmd::NewApp(Source::Launch(launch)) })
    });
    let open = windows(acrux).into_iter().map(|w| {
        let row = Row { key: format!("window:{}", w.id), name: w.title.clone(), desc: w.program.clone(), selected: false, ..Default::default() };
        Pick { row, command: TabCmd::NewApp(Source::Window { id: w.id, title: w.title, program: w.program }) }
    });
    recent.chain(open).collect()
}

/// The typed command, kept across frames.
pub(super) fn typed(ctx: &Context) -> String {
    ctx.data(|d| d.get_temp::<String>(field_id())).unwrap_or_default()
}

pub(super) fn set_typed(ctx: &Context, text: String) {
    ctx.data_mut(|d| d.insert_temp(field_id(), text));
}

/// The command for a submitted line, if it reads as one.
pub(super) fn run_line(line: &str) -> Option<TabCmd> {
    apphost::Launch::parse(line).map(|launch| TabCmd::NewApp(Source::Launch(launch)))
}
