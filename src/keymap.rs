//! [`Keymap`]: global and focus-scoped key bindings that turn key presses into [`Action`]s.
//!
//! Bindings are checked at the start of every frame, before components draw; a matching key
//! press is *consumed* (removed from egui's input), so widgets don't also react to it.
//! While a text field has keyboard focus, keys that can type text are left alone unless the
//! binding says otherwise (see [`Binding::while_typing`]).

use std::fmt;

use egui::{Event, InputState, Key, Modifiers};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::action::Action;
use crate::error::{AppError, ErrorKind, Result};
use crate::name::Name;

/// Modifier keys of a [`KeySpec`]. `cmd` is the platform's command key: Ctrl on Linux and
/// Windows, ⌘ on macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub cmd: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, cmd: false };
    pub const CTRL: Mods = Mods { ctrl: true, ..Mods::NONE };
    pub const SHIFT: Mods = Mods { shift: true, ..Mods::NONE };
    pub const ALT: Mods = Mods { alt: true, ..Mods::NONE };
    pub const CMD: Mods = Mods { cmd: true, ..Mods::NONE };

    /// Both sets of modifiers.
    pub const fn and(self, other: Mods) -> Mods {
        Mods {
            ctrl: self.ctrl || other.ctrl,
            shift: self.shift || other.shift,
            alt: self.alt || other.alt,
            cmd: self.cmd || other.cmd,
        }
    }

    /// Whether egui's `pressed` modifiers are exactly these.
    pub fn matches(self, pressed: Modifiers) -> bool {
        // Off macOS the command key *is* Ctrl, so `cmd` accepts Ctrl there.
        let ctrl_ok = if self.ctrl {
            pressed.ctrl
        } else {
            !pressed.ctrl || (self.cmd && pressed.command && !pressed.mac_cmd)
        };
        let cmd_ok = if self.cmd { pressed.command } else { !pressed.mac_cmd };
        ctrl_ok && cmd_ok && self.shift == pressed.shift && self.alt == pressed.alt
    }
}

/// A key plus modifiers, written like `"cmd+s"`, `"ctrl+shift+k"`, `"f6"`, `"escape"` (case
/// does not matter). Key names are egui's [`Key::name`]s plus a few aliases (`esc`, `return`,
/// `del`, `ins`, `pgup`, `pgdn`, `up`, `down`, `left`, `right`, and `backtab` for shift+tab).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeySpec {
    pub key: Key,
    pub mods: Mods,
}

impl KeySpec {
    pub const fn new(key: Key, mods: Mods) -> Self {
        Self { key, mods }
    }

    pub fn parse(spec: &str) -> Result<Self> {
        let invalid = |why: &str| AppError::new(ErrorKind::Config, format!("key {spec:?}: {why}"));
        let mut mods = Mods::NONE;
        let mut key = None;
        let parts: Vec<&str> = spec.split('+').map(str::trim).collect();
        // `ctrl++` means ctrl and the plus key.
        let parts: Vec<&str> = if spec.ends_with("++") {
            parts[..parts.len() - 2].iter().copied().chain(["+"]).collect()
        } else {
            parts
        };
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" if !last => mods.ctrl = true,
                "shift" if !last => mods.shift = true,
                "alt" | "option" | "opt" if !last => mods.alt = true,
                "cmd" | "command" | "super" | "meta" | "win" if !last => mods.cmd = true,
                "" => return Err(invalid("empty part")),
                "backtab" if last => {
                    mods.shift = true;
                    key = Some(Key::Tab);
                }
                _ if last => key = Some(parse_key(part).ok_or_else(|| invalid("unknown key"))?),
                _ => return Err(invalid("unknown modifier")),
            }
        }
        key.map(|key| KeySpec { key, mods }).ok_or_else(|| invalid("no key"))
    }

    /// Whether egui's key press `key` with `pressed` modifiers is this spec.
    pub fn matches(&self, key: Key, pressed: Modifiers) -> bool {
        self.key == key && self.mods.matches(pressed)
    }

    /// Whether pressing this can't type text (it has Ctrl/Alt/Cmd, or is a function key), so
    /// it is safe to handle while a text field has focus.
    pub fn is_shortcut(&self) -> bool {
        let name = self.key.name();
        let function_key = name.len() > 1
            && name.starts_with('F')
            && name[1..].bytes().all(|b| b.is_ascii_digit());
        self.mods.ctrl || self.mods.alt || self.mods.cmd || function_key || self.key == Key::Escape
    }
}

fn parse_key(name: &str) -> Option<Key> {
    let alias = match name.to_ascii_lowercase().as_str() {
        "esc" => "Escape",
        "return" => "Enter",
        "del" => "Delete",
        "ins" => "Insert",
        "pgup" => "PageUp",
        "pgdn" | "pgdown" => "PageDown",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "+" => "Plus",
        "-" => "Minus",
        "=" => "Equals",
        "," => "Comma",
        "." => "Period",
        "/" => "Slash",
        _ => name,
    };
    // egui's own parser first, then a case-insensitive match on `Key::name`, for the alias and
    // the name as written.
    let by_name =
        |name: &str| Key::ALL.iter().copied().find(|key| key.name().eq_ignore_ascii_case(name));
    Key::from_name(alias)
        .or_else(|| by_name(alias))
        .or_else(|| Key::from_name(name))
        .or_else(|| by_name(name))
}

impl fmt::Display for KeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Mods { ctrl, shift, alt, cmd } = self.mods;
        for (on, name) in [(ctrl, "Ctrl+"), (cmd, "Cmd+"), (alt, "Alt+"), (shift, "Shift+")] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(self.key.name())
    }
}

impl Serialize for KeySpec {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for KeySpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        KeySpec::parse(&text).map_err(|error| serde::de::Error::custom(error.message))
    }
}

/// One key binding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub key: KeySpec,
    pub action: Action,
    /// Only while this component has focus.
    #[serde(default)]
    pub scope: Option<Name>,
    /// Also fire while a text field has keyboard focus. `None` = only if the key is a
    /// shortcut ([`KeySpec::is_shortcut`]).
    #[serde(default)]
    pub while_typing: Option<bool>,
}

/// An ordered list of bindings. When several match, scoped bindings beat global ones and
/// later bindings beat earlier ones (so appending overrides).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keymap {
    pub bindings: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::empty()
            .bind("cmd+q", Action::Quit)
            .bind("f6", Action::FocusNext)
            .bind("shift+f6", Action::FocusPrev)
            .bind("f12", Action::ToggleDebug)
    }
}

impl Keymap {
    pub fn empty() -> Self {
        Keymap { bindings: Vec::new() }
    }

    /// Add a global binding. Panics on an invalid key (use [`Keymap::try_bind`] for input
    /// from users).
    pub fn bind(mut self, key: &str, action: Action) -> Self {
        self.try_bind(key, action).unwrap_or_else(|error| panic!("{}", error.message));
        self
    }

    /// Add a binding active only while `scope` has focus. Panics on an invalid key.
    pub fn bind_in(mut self, scope: impl Into<Name>, key: &str, action: Action) -> Self {
        let key = KeySpec::parse(key).unwrap_or_else(|error| panic!("{}", error.message));
        self.push(key, action, Some(scope.into()));
        self
    }

    pub fn try_bind(&mut self, key: &str, action: Action) -> Result<&mut Self> {
        let key = KeySpec::parse(key)?;
        Ok(self.push(key, action, None))
    }

    pub fn push(&mut self, key: KeySpec, action: Action, scope: Option<Name>) -> &mut Self {
        self.bindings.push(Binding { key, action, scope, while_typing: None });
        self
    }

    /// Remove every binding of `key`.
    pub fn unbind(&mut self, key: KeySpec) -> &mut Self {
        self.bindings.retain(|binding| binding.key != key);
        self
    }

    /// The action for a key press, if any. `typing` is whether a text field has keyboard
    /// focus (egui's `egui_wants_keyboard_input`).
    pub fn lookup(
        &self,
        key: Key,
        pressed: Modifiers,
        focus: Option<Name>,
        typing: bool,
    ) -> Option<&Action> {
        let usable = |binding: &&Binding| {
            binding.key.matches(key, pressed)
                && (!typing || binding.while_typing.unwrap_or_else(|| binding.key.is_shortcut()))
        };
        let scoped = self
            .bindings
            .iter()
            .rev()
            .filter(usable)
            .find(|binding| binding.scope.is_some() && binding.scope == focus);
        let global = || self.bindings.iter().rev().filter(usable).find(|b| b.scope.is_none());
        scoped.or_else(global).map(|binding| &binding.action)
    }

    /// Turn this frame's key presses into actions, removing the matched presses from `input`.
    pub fn take_actions(
        &self,
        input: &mut InputState,
        focus: Option<Name>,
        typing: bool,
        out: &mut Vec<Action>,
    ) {
        self.take_actions_filtered(input, focus, typing, out, |_, _| false);
    }

    /// Like [`Self::take_actions`], leaving keys alone when `bypass(key, modifiers)` returns true.
    pub fn take_actions_filtered(
        &self,
        input: &mut InputState,
        focus: Option<Name>,
        typing: bool,
        out: &mut Vec<Action>,
        mut bypass: impl FnMut(Key, Modifiers) -> bool,
    ) {
        // An Alt shortcut also arrives as text on some platforms: that must not be typed.
        let mut swallow_text = false;
        input.events.retain(|event| {
            let swallow = std::mem::take(&mut swallow_text);
            let Event::Key { key, pressed: true, modifiers, .. } = event else {
                return !(swallow && matches!(event, Event::Text(_)));
            };
            if bypass(*key, *modifiers) {
                return true;
            }
            match self.lookup(*key, *modifiers, focus, typing) {
                Some(action) => {
                    out.push(action.clone());
                    swallow_text = modifiers.alt && !modifiers.ctrl;
                    false
                }
                None => true,
            }
        });
    }

    /// Every key bound to `action` (for help texts).
    pub fn keys_for<'a>(&'a self, action: &'a Action) -> impl Iterator<Item = KeySpec> + 'a {
        self.bindings.iter().filter(move |b| &b.action == action).map(|binding| binding.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(ctrl: bool, shift: bool, command: bool) -> Modifiers {
        Modifiers { ctrl, shift, command, ..Modifiers::NONE }
    }

    #[test]
    fn parse_and_print() {
        let spec = KeySpec::parse("Ctrl+Shift+k").unwrap();
        assert_eq!(spec, KeySpec::new(Key::K, Mods::CTRL.and(Mods::SHIFT)));
        assert_eq!(spec.to_string(), "Ctrl+Shift+K");
        assert_eq!(KeySpec::parse("esc").unwrap().key, Key::Escape);
        assert_eq!(KeySpec::parse("backtab").unwrap(), KeySpec::new(Key::Tab, Mods::SHIFT));
        assert_eq!(KeySpec::parse("ctrl++").unwrap(), KeySpec::new(Key::Plus, Mods::CTRL));
        assert!(KeySpec::parse("hyper+x").is_err());
        assert!(KeySpec::parse("ctrl+").is_err());
        assert!(KeySpec::parse("nosuchkey").is_err());
    }

    #[test]
    fn cmd_means_ctrl_off_mac_and_matching_is_exact() {
        let save = KeySpec::parse("cmd+s").unwrap();
        assert!(save.matches(Key::S, mods(true, false, true)));
        assert!(!save.matches(Key::S, mods(true, true, true)));
        let plain = KeySpec::parse("s").unwrap();
        assert!(!plain.matches(Key::S, mods(true, false, true)));
    }

    #[test]
    fn scoped_and_later_bindings_win_and_typing_is_respected() {
        let keymap = Keymap::empty()
            .bind("x", Action::custom("first"))
            .bind("x", Action::custom("second"))
            .bind_in("editor", "x", Action::custom("scoped"))
            .bind("f2", Action::custom("shortcut"));
        let lookup = |focus: Option<&str>, typing: bool| {
            keymap.lookup(Key::X, Modifiers::NONE, focus.map(Name::new), typing).cloned()
        };
        assert_eq!(lookup(None, false), Some(Action::custom("second")));
        assert_eq!(lookup(Some("editor"), false), Some(Action::custom("scoped")));
        assert_eq!(lookup(None, true), None);
        let f2 = keymap.lookup(Key::F2, Modifiers::NONE, None, true);
        assert_eq!(f2, Some(&Action::custom("shortcut")));
    }
}
