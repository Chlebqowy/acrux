//! Settings overrides for the app's configured keymap.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{Context, Id, Key};

use crate::keymap::{KeySpec, Keymap};

pub type Overrides = BTreeMap<String, String>;

const ID: &str = "acrux.configured-shortcuts";

pub fn remember(ctx: &Context, map: &Arc<Keymap>) {
    ctx.data_mut(|data| {
        let id = Id::unique(ID);
        if data.get_temp::<Arc<Keymap>>(id).is_none() {
            data.insert_temp(id, Arc::clone(map));
        }
    });
}

pub fn configured(ctx: &Context) -> Arc<Keymap> {
    ctx.data(|data| data.get_temp(Id::unique(ID))).unwrap_or_else(|| Arc::new(crate::setup::keymap()))
}

fn overlaps(a: KeySpec, b: KeySpec) -> bool {
    if cfg!(target_os = "macos") {
        return a == b;
    }
    a.key == b.key
        && (a.mods.ctrl || a.mods.cmd) == (b.mods.ctrl || b.mods.cmd)
        && a.mods.alt == b.mods.alt
        && a.mods.shift == b.mods.shift
}

/// Returns the effective keymap and the original key behind each changed binding.
pub fn apply(base: &Keymap, overrides: &Overrides) -> Result<(Keymap, Vec<(KeySpec, KeySpec)>), String> {
    let mut map = base.clone();
    let mut changed = Vec::new();
    if overrides.is_empty() {
        return Ok((map, changed));
    }
    for (old, new) in base.bindings.iter().zip(&mut map.bindings) {
        let Some(text) = overrides.get(&old.key.to_string()) else { continue };
        let key = KeySpec::parse(text.trim()).map_err(|error| error.message)?;
        if key == old.key {
            continue;
        }
        if key.key == Key::Escape || !key.is_shortcut() {
            return Err(format!("{key} is reserved for navigation or typing. Use a modifier or a function key."));
        }
        new.key = key;
        changed.push((key, old.key));
    }
    for (i, new) in map.bindings.iter().enumerate() {
        for (original, other) in base.bindings[i + 1..].iter().zip(&map.bindings[i + 1..]) {
            if overlaps(new.key, other.key) && !overlaps(base.bindings[i].key, original.key) {
                return Err(format!("{} is assigned to more than one shortcut.", new.key));
            }
        }
    }
    Ok((map, changed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::Action;

    #[test]
    fn overrides_keep_the_original_action_and_scope() {
        let base = Keymap::empty().bind_in("body", "ctrl+k", Action::FocusNext);
        let (map, changed) = apply(&base, &Overrides::from([("Ctrl+K".into(), "F8".into())])).unwrap();
        assert_eq!(map.bindings[0].scope, base.bindings[0].scope);
        assert_eq!(map.bindings[0].action, base.bindings[0].action);
        assert_eq!(changed, [(KeySpec::parse("F8").unwrap(), base.bindings[0].key)]);
    }

    #[test]
    fn conflicts_and_invalid_keys_are_rejected() {
        let base = Keymap::empty().bind("ctrl+k", Action::FocusNext).bind("f8", Action::FocusPrev);
        for key in ["f8", "escape", "k", "ctrl+made-up"] {
            assert!(apply(&base, &Overrides::from([("Ctrl+K".into(), key.into())])).is_err());
        }
        #[cfg(not(target_os = "macos"))]
        assert!(apply(&base, &Overrides::from([("F8".into(), "cmd+k".into())])).is_err());
    }
}
