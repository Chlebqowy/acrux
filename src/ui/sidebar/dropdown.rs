//! The model list a sidebar pill opens under itself: the same
//! rows for the mouse and the keyboard (Deck's pickers), drawn as mobile's menu
//! (`ui::menus::list`).

use egui::{Id, Ui};

use super::{Act, Section, View, options};
use crate::orbit::state::{PickerKind, PickerOption};
use crate::ui::fx::{Env, Fx, Motion, presence};
use crate::ui::menus::list::{self, List, Place, Row};
use crate::ui::style::S1;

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
    let picks = options(section, s);
    // Keyboard highlight: shown whenever this list is the keyboard section.
    let lit = v.kb(section);
    let rows = picks
        .iter()
        .map(|o| Row {
            key: o.id.clone(),
            name: o.label.clone(),
            desc: if o.description.is_empty() { o.id.clone() } else { o.description.clone() },
            selected: o.active,
            restricted: o.restricted,
        })
        .collect();
    let custom_field = Id::unique("acrux-sidebar-custom-model");
    let mut custom = ui.data(|data| data.get_temp::<String>(custom_field)).unwrap_or_default();
    let model = kind == PickerKind::Model;
    let menu = List {
        rows,
        lit,
        custom: model,
        kind: Some(kind),
        effort_model: (kind == PickerKind::Effort).then(|| s.current_model.clone()),
        ..Default::default()
    };
    let t = v.t;
    let env = Env { t: &t.fx, frost: None, busy: false, launching: false, fx: Fx::at(ui.input(|i| i.time), Fx::mode(ui.ctx())) };
    let width = inner.width().max(340.0).min(ui.ctx().content_rect().right() - inner.left() - 4.0);
    let screen = ui.ctx().content_rect();
    let below = screen.bottom() - anchor.bottom();
    let placement = if below < 246.0 && below < anchor.top() - screen.top() {
        Place::Above(anchor.top() - S1)
    } else {
        Place::Below(anchor.bottom() + S1)
    };
    let place = (inner.left(), width, placement);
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
        acts.push(Act::Pick(kind, row.clone()));
    }
    if let Some(id) = out.custom {
        ui.data_mut(|data| data.remove::<String>(custom_field));
        acts.push(Act::Pick(kind, PickerOption { id: id.clone(), label: id, description: String::new(), active: false, restricted: false }));
    }
    // Close, or a click anywhere else, closes the list (the pill's own click toggles it).
    if out.close || (out.outside && !ui.input(|i| i.pointer.interact_pos().is_some_and(|at| anchor.contains(at)))) {
        acts.push(Act::Open(None));
    }
}
