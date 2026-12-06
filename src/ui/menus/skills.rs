//! The skills menu (`/skills`): the focused agent's skills in the shared list menu. Choosing one
//! puts its invocation in the composer; nothing is sent until the user sends it.

use super::{Acrux, MenuState, Overlay, close, list};
use crate::orbit::backend::BackendKind;
use crate::orbit::skills::{Skill, discover};
use crate::orbit::state::AppState;

/// Longest description shown in a row.
const DESC_CHARS: usize = 64;

/// The scanned skills, and whose they are.
#[derive(Debug, Default)]
pub struct Skills {
    of: Option<(BackendKind, String)>,
    found: Vec<Skill>,
}

/// Opens (or closes) the menu, reading the skills afresh.
pub fn toggle(acrux: &mut Acrux) {
    if matches!(acrux.overlay, Overlay::Skills { .. }) {
        return close(acrux);
    }
    let Some(state) = acrux.active_state() else { return };
    acrux.menus.skills.of = None;
    refresh(&mut acrux.menus, &state);
    if acrux.menus.skills.found.is_empty() {
        acrux.set_toast(format!("No skills found for {}", state.backend.label()));
        return;
    }
    acrux.overlay = Overlay::Skills { index: 0 };
    acrux.menus.reveal = true;
}

/// Rescans when the agent or folder changed.
pub(super) fn refresh(menus: &mut MenuState, s: &AppState) {
    let of = Some((s.backend, s.cwd.clone()));
    if menus.skills.of != of {
        menus.skills = Skills { found: discover(s.backend, &s.cwd), of };
    }
}

/// The first sentence, cut to fit one or two lines.
fn short(text: &str) -> String {
    let first = text.split_once(". ").map_or(text, |(a, _)| a);
    match first.char_indices().nth(DESC_CHARS) {
        Some((end, _)) => format!("{}…", first[..end].trim_end()),
        None => first.to_owned(),
    }
}

pub(super) fn rows(menus: &MenuState) -> Vec<list::Row> {
    menus
        .skills
        .found
        .iter()
        .map(|s| list::Row {
            key: s.name.clone(),
            name: s.name.clone(),
            desc: if s.project { format!("project · {}", short(&s.description)) } else { short(&s.description) },
            selected: false,
            restricted: false,
        })
        .collect()
}

/// Puts skill `i`'s invocation in front of the draft.
pub(super) fn choose(acrux: &mut Acrux, i: usize) {
    let Some(state) = acrux.active_state() else { return };
    let Some(skill) = acrux.menus.skills.found.get(i) else { return };
    let advertised = state.slash_commands.iter().any(|c| c.name == skill.name);
    let text = skill.invocation(state.backend, advertised);
    let index = acrux.focused_index();
    if let Some(tab) = acrux.tabs.get_mut(index) {
        tab.draft.insert_str(0, &text);
    }
    close(acrux);
}
