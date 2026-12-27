//! Multi-step commands. The exhaustive Run match stays alongside the command table.
use super::*;

pub(super) fn leave(acrux: &mut Acrux) {
    close_all(acrux);
    acrux.focus_composer = acrux.focused().is_some_and(|t| t.agent().is_some());
    acrux.tool_focused = None;
}

/// Manual mode docks the AI sidebar with agent tabs only: goes to one (or opens it).
pub(super) fn agent_for_sidebar(acrux: &mut Acrux) {
    if !acrux.has_sidebar() {
        agent_tab(acrux);
    }
}

pub(super) fn focus_conversation(acrux: &mut Acrux) {
    agent_tab(acrux);
    leave_text(acrux);
    acrux.read_conversation = true;
}

fn tool_position(acrux: &Acrux, count: usize) -> Option<(usize, usize)> {
    let last = count.checked_sub(1)?;
    Some((acrux.inspector.tool.unwrap_or(last).min(last), last))
}

pub(super) fn step_tool(acrux: &mut Acrux, step: isize) {
    let Some(state) = acrux.active_state() else { return };
    if let Some((current, last)) = tool_position(acrux, state.tools.len()) {
        acrux.inspector.tool = Some(current.saturating_add_signed(step).min(last));
        acrux.inspector.reveal = true;
    }
}

pub(super) fn toggle_tool(acrux: &mut Acrux) {
    let Some(state) = acrux.active_state() else { return };
    if let Some((index, _)) = tool_position(acrux, state.tools.len()) {
        acrux.send(Cmd::ToggleTool(state.tools[index].id.clone()));
    }
}

pub(super) fn show_keys(acrux: &mut Acrux) {
    close_all(acrux);
    leave_text(acrux);
    acrux.sidebar.show_keys = true;
    sidebar::focus_section(acrux, Section::Commands, false);
}

pub(super) fn focus_files(acrux: &mut Acrux) {
    let cycle = acrux.mode == Mode::Files;
    go_tab(acrux, |t| t.files().is_some(), |a| a.open_files(None), cycle);
    leave_text(acrux);
    acrux.mode_card = true;
}

pub(super) fn focus_terminal(acrux: &mut Acrux) {
    let cycle = acrux.mode == Mode::Terminal;
    go_tab(acrux, |t| t.terminal().is_some(), |a| a.open_terminal(None, terminal::Shell::Default), cycle);
    leave_text(acrux);
    if let Some(term) = acrux.focused_mut().and_then(|t| t.terminal_mut()) {
        term.focus_requested = true;
    }
    acrux.mode_card = true;
}

pub(super) fn focus_editor(acrux: &mut Acrux) {
    let cycle = acrux.mode == Mode::Editor;
    go_tab(acrux, |t| t.editor().is_some(), |a| a.open_editor(None, None), cycle);
    acrux.focus_composer = false;
    acrux.mode_card = true;
}

pub(super) fn focus_git(acrux: &mut Acrux) {
    let cycle = acrux.mode == Mode::Git;
    // From another tab, the Git tab on the same folder comes before the others.
    if acrux.focused().is_some_and(|t| t.git().is_none())
        && let Some(index) = acrux.git_folder().and_then(|folder| acrux.git_tab_in(&folder))
    {
        acrux.select(index);
    }
    go_tab(acrux, |t| t.git().is_some(), Acrux::open_git, cycle);
    leave_text(acrux);
    acrux.mode_card = true;
}

pub(super) fn rename_session(acrux: &mut Acrux) {
    acrux.overlay = Overlay::None;
    leave_text(acrux);
    if !sidebar::rename_current(acrux) {
        acrux.focus_composer = true;
        acrux.set_toast(NO_SESSION);
    }
}

pub(super) fn workspace(acrux: &mut Acrux) {
    // The picker belongs to an agent or Git tab: from another tool tab or the usage view, go to one.
    if acrux.active_state().is_none() && acrux.focused().is_none_or(|t| t.git().is_none()) {
        agent_tab(acrux);
    }
    menus::open_workspace(acrux);
}

pub(super) fn copy_reply(acrux: &mut Acrux) {
    let reply = acrux.active_state().as_ref().and_then(|s| {
        s.items.iter().rev().find_map(|item| match item {
            StreamItem::Assistant { markdown, .. } if !markdown.is_empty() => Some(markdown.to_string()),
            _ => None,
        })
    });
    match reply {
        Some(text) => {
            acrux.ctx.copy_text(text);
            acrux.set_toast("Copied the last reply");
        }
        None => acrux.set_toast("No reply to copy yet"),
    }
}

/// Opens the conversation's latest image, a reply's or a prompt's.
pub(super) fn open_image(acrux: &mut Acrux) {
    let found = acrux.active_state().and_then(|s| {
        s.items.iter().rev().find_map(|item| match item {
            StreamItem::Assistant { markdown, .. } => crate::ui::markdown::last_image(markdown),
            StreamItem::User { text, .. } => crate::orbit::images::split(text).1.pop().map(|(_, path)| path),
            _ => None,
        })
    });
    match found {
        Some(path) => crate::ui::images::open(&acrux.ctx, &path),
        None => acrux.set_toast("No image in this conversation yet"),
    }
}

pub(super) fn permission(acrux: &mut Acrux, kinds: [&'static str; 2]) {
    if let Some(req) = acrux.active_state().as_ref().and_then(|s| s.pending_permission.as_ref()) {
        // On a question, "Allow" sends the picks.
        let allows = kinds[0].starts_with("allow");
        match acrux.menus.picks.answers(req) {
            Some(answers) if allows && !answers.is_empty() => acrux.send(Cmd::Answer(req.card_id, answers)),
            _ => acrux.send(Cmd::Permission(req.card_id, kinds.to_vec())),
        }
    }
}

pub(super) fn toggle_guide_fit(acrux: &mut Acrux) {
    let next = acrux.toggle_guide_fit();
    let desc = match next {
        crate::ui::fx::GuideFit::Morph => "Morph around mode guide",
        crate::ui::fx::GuideFit::Shrink => "Shrink clear of mode guide",
    };
    acrux.set_toast(desc);
}

pub(super) fn panel_zoom(acrux: &mut Acrux, delta: f32) {
    if let Some(tab) = acrux.focused_mut() {
        if let Some(term) = tab.terminal_mut() {
            if delta == 0.0 {
                term.reset_zoom();
            } else {
                term.zoom_by(delta);
            }
        } else if let Some(ed) = tab.editor_mut() {
            if delta == 0.0 {
                ed.active_mut().reset_zoom();
            } else {
                ed.active_mut().zoom_by(delta);
            }
        }
    }
}
