//! Agent tabs: what keys, commands and the strip ([`TabStrip`]) can do with them. The tabs
//! themselves live in [`Acrux`] (`ui::Tab`, `new_tab`, `close_tab`, ...). No tiling yet.
//!
//! Everything goes through [`run`]. [`parse`] reads the command form ([`USAGE`]).

mod apps;
mod mode;
mod new_tab;
mod strip;

pub use strip::{HEIGHT, TabStrip};

use super::{Acrux, Overlay, windows};
use crate::orbit::backend::BackendKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabCmd {
    /// A tab next to the active one, in the same folder. `None`: what the mode opens by default
    /// (the same agent; an editor in Manual mode away from agents).
    New(Option<BackendKind>),
    /// The same agent again, or the last one used.
    NewAgent,
    /// A new editor tab.
    NewEditor,
    /// A new terminal tab.
    NewTerminal(super::terminal::Shell),
    /// A new file manager tab.
    NewFiles,
    /// A new Git commit graph tab.
    NewGit,
    /// Open or focus the token analyser.
    NewUsage,
    /// The new-tab picker's app list: a command to run or an open window to take over.
    PickApp,
    /// A tab holding another app's window.
    NewApp(crate::ui::app_tab::Source),
    Close,
    CloseOthers,
    CloseRight,
    /// Same agent, folder and session.
    Duplicate,
    Next,
    Prev,
    /// 0-based.
    Select(usize),
    Last,
    /// Move the active tab by this many places.
    Move(i32),
    /// `None` opens the editor in the strip; an empty name goes back to the derived one.
    Rename(Option<String>),
    /// Tab mode (`mode`).
    Mode,
    /// Pin or unpin the active tab.
    Pin,
    /// A new window with the tab this command would open.
    NewWindow(Box<TabCmd>),
    /// Move the active tab to that window; `None`: to a new one.
    ToWindow(Option<u32>),
}

pub const USAGE: &str = "/new-tab [claude|agy|codex|local|editor|terminal|files|git|usage|app [command]], /close-tab, /close-other-tabs, /close-tabs-right, \
                         /duplicate-tab, /tab-mode, /pin-tab, /next-tab, /prev-tab, /tab <number>, /move-tab left|right, /rename-tab [name], \
                         /new-window [claude|agy|codex|local|editor|terminal|files|git|usage], /move-to-window [number]";

/// Applies `cmd` to the active tab. An open menu closes: it belonged to the tab in front.
pub fn run(acrux: &mut Acrux, cmd: TabCmd) {
    let len = acrux.tabs.len();
    if len == 0 {
        return;
    }
    let active = acrux.active.min(len - 1);
    acrux.overlay = Overlay::None;
    acrux.focus_composer = true;
    acrux.read_conversation = false;
    if windows::instead(acrux, &cmd) {
        return;
    }
    match cmd {
        TabCmd::NewWindow(tab) => {
            windows::open(acrux, &tab);
        }
        TabCmd::ToWindow(window) => windows::move_tab(acrux, active, window),
        TabCmd::New(None) => acrux.new_default_tab(),
        TabCmd::New(backend) => acrux.new_tab(backend),
        TabCmd::NewAgent => acrux.new_tab(None),
        TabCmd::NewEditor => acrux.open_editor(None, None),
        TabCmd::NewTerminal(shell) => acrux.open_terminal(None, shell),
        TabCmd::NewFiles => acrux.open_files(None),
        TabCmd::NewGit => acrux.open_git(None),
        TabCmd::NewUsage => acrux.open_usage(&acrux.ctx.clone()),
        TabCmd::PickApp => new_tab::open(acrux, None, false, true),
        TabCmd::NewApp(source) => acrux.open_app(source),
        TabCmd::Close => acrux.close_tab(active),
        TabCmd::CloseOthers => acrux.close_others(active),
        TabCmd::CloseRight => acrux.close_to_right(active),
        TabCmd::Duplicate => acrux.duplicate_tab(active),
        TabCmd::Next => acrux.select((active + 1).min(len - 1)),
        TabCmd::Prev => acrux.select(active.saturating_sub(1)),
        TabCmd::Select(index) => acrux.select(index),
        TabCmd::Last => acrux.select(len - 1),
        TabCmd::Move(by) => {
            let to = (active as i64 + i64::from(by)).clamp(0, len as i64 - 1) as usize;
            acrux.move_tab(active, to);
        }
        TabCmd::Rename(Some(name)) => rename(acrux, active, &name),
        TabCmd::Rename(None) => start_rename(acrux, active),
        TabCmd::Mode => mode::enter(acrux),
        TabCmd::Pin => {
            acrux.toggle_pin(active);
        }
    }
}

/// Opens the name editor on tab `index`.
fn start_rename(acrux: &mut Acrux, index: usize) {
    let Some(tab) = acrux.tabs.get(index) else { return };
    acrux.overlay = Overlay::Rename { tab: tab.id, text: tab.label() };
    acrux.focus_composer = false;
}

fn rename(acrux: &mut Acrux, index: usize, name: &str) {
    let Some(tab) = acrux.tabs.get_mut(index) else { return };
    let name = name.trim();
    tab.title = (!name.is_empty()).then(|| name.to_owned());
    acrux.save_tabs();
}

/// Reads a tab command line. `None`: not a tab command; `Err`: one with a bad argument (the
/// message says how to write it).
pub fn parse(line: &str) -> Option<Result<TabCmd, String>> {
    let line = line.trim();
    let (name, arg) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let arg = arg.trim();
    let usage = |form: &str| Err(format!("Usage: {form}"));
    let bare = |cmd: TabCmd| if arg.is_empty() { Ok(cmd) } else { usage(name) };
    Some(match name {
        "/new-tab" if arg.is_empty() => Ok(TabCmd::New(None)),
        "/new-tab" if arg.eq_ignore_ascii_case("editor") => Ok(TabCmd::NewEditor),
        "/new-tab" if arg.eq_ignore_ascii_case("terminal") || arg.eq_ignore_ascii_case("shell") => {
            Ok(TabCmd::NewTerminal(super::terminal::Shell::Default))
        }
        "/new-tab" if arg.eq_ignore_ascii_case("files") || arg.eq_ignore_ascii_case("fm") => {
            Ok(TabCmd::NewFiles)
        }
        "/new-tab" if arg.eq_ignore_ascii_case("git") => Ok(TabCmd::NewGit),
        "/new-tab" if arg.eq_ignore_ascii_case("usage") => Ok(TabCmd::NewUsage),
        "/new-tab" if arg.eq_ignore_ascii_case("app") => Ok(TabCmd::PickApp),
        "/new-tab" if arg.get(..4).is_some_and(|w| w.eq_ignore_ascii_case("app ")) => {
            match apphost::Launch::parse(&arg[4..]) {
                Some(launch) => Ok(TabCmd::NewApp(crate::ui::app_tab::Source::Launch(launch))),
                None => usage("/new-tab app [command]"),
            }
        }
        "/new-tab" => match BackendKind::parse(arg) {
            Some(kind) => Ok(TabCmd::New(Some(kind))),
            None => usage("/new-tab [claude|agy|codex|local|editor|terminal|files|usage|app [command]]"),
        },
        "/new-window" => match parse(format!("/new-tab {arg}").trim_end()) {
            Some(Ok(tab)) if !matches!(tab, TabCmd::PickApp | TabCmd::NewApp(_)) => Ok(TabCmd::NewWindow(Box::new(tab))),
            _ => usage("/new-window [claude|agy|codex|local|editor|terminal|files|git|usage]"),
        },
        "/move-to-window" if arg.is_empty() => Ok(TabCmd::ToWindow(None)),
        "/move-to-window" => arg.parse().map(|id| TabCmd::ToWindow(Some(id))).or_else(|_| usage("/move-to-window [number]")),
        "/close-tab" | "/close" => bare(TabCmd::Close),
        "/close-other-tabs" => bare(TabCmd::CloseOthers),
        "/close-tabs-right" => bare(TabCmd::CloseRight),
        "/duplicate-tab" => bare(TabCmd::Duplicate),
        "/tab-mode" => bare(TabCmd::Mode),
        "/pin-tab" => bare(TabCmd::Pin),
        "/next-tab" => bare(TabCmd::Next),
        "/prev-tab" => bare(TabCmd::Prev),
        "/tab" => match arg.parse::<usize>() {
            Ok(n) if n > 0 => Ok(TabCmd::Select(n - 1)),
            _ => usage("/tab <number>"),
        },
        "/move-tab" => match arg {
            "left" => Ok(TabCmd::Move(-1)),
            "right" => Ok(TabCmd::Move(1)),
            _ => usage("/move-tab left|right"),
        },
        "/rename-tab" => Ok(TabCmd::Rename((!arg.is_empty()).then(|| arg.to_owned()))),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse() {
        let ok = |line| parse(line).unwrap().unwrap();
        assert_eq!(ok("/new-tab"), TabCmd::New(None));
        assert_eq!(ok("/new-tab codex "), TabCmd::New(Some(BackendKind::Codex)));
        assert_eq!(ok("/new-tab Usage "), TabCmd::NewUsage);
        assert!(parse("/new-tab usage extra").unwrap().is_err());
        assert_eq!(ok("/tab 3"), TabCmd::Select(2));
        assert_eq!(ok("/move-tab left"), TabCmd::Move(-1));
        assert_eq!(ok("/rename-tab fix the build"), TabCmd::Rename(Some("fix the build".to_owned())));
        assert_eq!(ok("/rename-tab"), TabCmd::Rename(None));
        assert_eq!(ok("/new-window"), TabCmd::NewWindow(Box::new(TabCmd::New(None))));
        assert_eq!(ok("/new-window files"), TabCmd::NewWindow(Box::new(TabCmd::NewFiles)));
        assert_eq!(ok("/move-to-window"), TabCmd::ToWindow(None));
        assert_eq!(ok("/move-to-window 2"), TabCmd::ToWindow(Some(2)));
        assert!(parse("/new-window app").unwrap().is_err());
        assert!(parse("/tab 0").unwrap().is_err());
        assert!(parse("/close-tab now").unwrap().is_err());
        // The engine's own commands are left to it.
        assert!(parse("/new").is_none());
        assert!(parse("/rename x").is_none());
        assert!(parse("hello").is_none());
    }

    #[test]
    fn usage_lists_every_command() {
        for word in USAGE.split_whitespace().filter(|word| word.starts_with('/')) {
            assert!(parse(word.trim_end_matches(',')).is_some(), "{word}");
        }
    }
}
