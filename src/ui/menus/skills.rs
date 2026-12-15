//! The skills menu (`/skills`): the focused agent's skills in the shared list menu. Choosing one
//! puts its invocation in the composer; nothing is sent until the user sends it.

use super::{Acrux, MenuState, Overlay, close, list};
use crate::orbit::backend::BackendKind;
use crate::orbit::remote::peer_skills::{Fetch, Loaded};
use crate::orbit::skills::{Skill, discover};
use crate::orbit::state::AppState;

/// Longest description shown in a row.
const DESC_CHARS: usize = 64;

/// The scanned skills, and whose they are.
#[derive(Debug, Default)]
pub struct Skills {
    of: Option<(BackendKind, String)>,
    found: Vec<Skill>,
    /// A peer tab's skills are asked of the linked computer.
    asking: Option<Fetch>,
    /// Why there is nothing to list (the peer didn't answer).
    failed: Option<String>,
}

/// Opens (or closes) the menu, reading the skills afresh.
pub fn toggle(acrux: &mut Acrux) {
    if matches!(acrux.overlay, Overlay::Skills { .. }) {
        return close(acrux);
    }
    let Some(state) = acrux.active_state() else { return };
    acrux.menus.skills.of = None;
    refresh(acrux, &state);
    // A peer's list is still on its way: the menu opens with a loading row.
    if acrux.menus.skills.found.is_empty() && acrux.menus.skills.asking.is_none() {
        acrux.set_toast(format!("No skills found for {}", state.backend.label()));
        return;
    }
    acrux.overlay = Overlay::Skills { index: 0 };
    acrux.menus.reveal = true;
}

/// Rescans when the agent or folder changed; on a peer tab it asks the linked computer and
/// takes the answer when it comes.
pub(super) fn refresh(acrux: &mut Acrux, s: &AppState) {
    let of = Some((s.backend, s.cwd.clone()));
    if acrux.menus.skills.of != of {
        let asking = if s.remote_peer { acrux.tab_link(s).map(|link| Fetch::start(&link, s.backend, &s.cwd)) } else { None };
        let failed = (s.remote_peer && asking.is_none()).then(|| "This tab isn't linked to a computer".to_owned());
        let found = if s.remote_peer { Vec::new() } else { discover(s.backend, &s.cwd) };
        acrux.menus.skills = Skills { found, of, asking, failed };
    }
    let skills = &mut acrux.menus.skills;
    if let Some(fetch) = skills.asking.as_mut() {
        match fetch.poll().clone() {
            Loaded::Loading => acrux.ctx.request_repaint_after(std::time::Duration::from_millis(500)),
            Loaded::Ready(found) => {
                skills.found = found;
                skills.asking = None;
            }
            Loaded::Failed(why) => {
                skills.failed = Some(why);
                skills.asking = None;
            }
        }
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
    let note = |name: &str, desc: &str| {
        vec![list::Row { key: String::new(), name: name.to_owned(), desc: desc.to_owned(), selected: false, restricted: false }]
    };
    if menus.skills.asking.is_some() {
        return note("Loading skills…", "Asking the linked computer");
    }
    if let Some(why) = menus.skills.failed.as_deref().filter(|_| menus.skills.found.is_empty()) {
        return note("Skills unavailable", why);
    }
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
