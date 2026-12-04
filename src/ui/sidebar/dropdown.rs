//! The list a sidebar pill opens under itself (workspaces, models, modes, effort): the same
//! rows for the mouse and the keyboard (Deck's pickers), drawn as mobile's menu
//! (`ui::menus::list`).

use egui::{Id, Ui};

use super::{Act, Section, View, options};
use crate::orbit::state::PickerOption;
use crate::ui::fx::{Env, Fx, Motion, presence};
use crate::ui::menus::list::{self, List, Place, Row};
use crate::ui::style::S1;

/// The row that picks another folder.
const OPEN_FOLDER: &str = "Open folder…";

/// Shows the list of the `open` section under its pill; `inner` is the sidebar's padded area.
/// Call it every frame: a closed list sinks out first.
pub fn show(ui: &Ui, inner: egui::Rect, open: Option<Section>, v: &View<'_>, acts: &mut Vec<Act>) {
    let kept = Id::unique("acrux-sidebar-list-kept");
    let state = v.state.as_deref();
    let open = open.filter(|s| s.picker().is_some() && state.is_some());
    let p = presence(ui.ctx(), Id::unique("acrux-sidebar-list"), open.is_some(), Motion::Float);
    if let Some(section) = open {
        ui.data_mut(|d| d.insert_temp(kept, section));
    }
    if !p.mounted {
        return;
    }
    let Some(section) = open.or_else(|| ui.data(|d| d.get_temp::<Section>(kept))) else { return };
    let (Some(s), Some(kind)) = (state, section.picker()) else { return };
    let Some(anchor) = super::top::layout(inner).fit(ui, state).anchor(section) else { return };
    let mut picks = options(section, s);
    let folder = section == Section::Workspace;
    if folder {
        picks.push(PickerOption { id: String::new(), label: OPEN_FOLDER.to_owned(), description: String::new(), active: false });
    }
    // Keyboard highlight: shown whenever this list is the keyboard section.
    let lit = (v.nav.section == section).then_some(v.nav.index);
    let rows = picks
        .iter()
        .map(|o| Row { key: o.id.clone(), name: o.label.clone(), desc: o.description.clone(), selected: o.active })
        .collect();
    let custom_field = Id::unique("acrux-sidebar-custom-model");
    let mut custom = ui.data(|data| data.get_temp::<String>(custom_field)).unwrap_or_default();
    let menu = List { rows, lit, custom: kind == PickerKind::Model, kind: Some(kind), title: Some(kind.title()) };
    let t = v.t;
    let env = Env { t: &t.fx, frost: None, busy: false, launching: false, fx: Fx::at(ui.input(|i| i.time), Fx::mode(ui.ctx())) };
    let place = (inner.left(), inner.width(), Place::Below(anchor.bottom() + S1));
    let reveal = lit.is_some() && v.nav.reveal;
    let out = list::show(ui, "sidebar", t, &env, p, place, &menu, reveal, &mut custom);
    ui.data_mut(|data| data.insert_temp(custom_field, custom));
    if open.is_none() {
        return;
    }
    if let Some(i) = out.clicked
        && let Some(row) = picks.get(i)
    {
        acts.push(Act::Select(section, i));
        acts.push(if folder && row.id.is_empty() { Act::ChooseFolder } else { Act::Pick(kind, row.clone()) });
    }
    if let Some(id) = out.custom {
        ui.data_mut(|data| data.remove::<String>(custom_field));
        acts.push(Act::Pick(kind, PickerOption { id: id.clone(), label: id, description: String::new(), active: false }));
    }
    // Close, or a click anywhere else, closes the list (the pill's own click toggles it).
    if out.close {
        acts.push(Act::Open(None));
    } else if out.outside && !ui.input(|i| i.pointer.interact_pos().is_some_and(|at| anchor.contains(at))) {
        acts.push(Act::Open(None));
    }
}
