//! Translates Acrux's saved shortcut overrides (`prefs.toml` `shortcuts`) onto Meissa's
//! crossterm [`KeyEvent`]s and formats overridden labels for the F1 Keys sheet.

use std::collections::BTreeMap;

use acrux::keymap::{KeySpec, Mods};
use acrux::prelude::egui::Key;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// If `key` matches a user override (`original -> custom`) in `overrides`, return the original
/// [`KeyEvent`] so Meissa's key dispatch runs the overridden command. If `key` matches an
/// original key that was rebound elsewhere (and not itself the target of another override),
/// return `None` so the old key stops firing.
pub fn remap(key: KeyEvent, overrides: &BTreeMap<String, String>) -> Option<KeyEvent> {
    if overrides.is_empty() {
        return Some(key);
    }
    let Some(pressed) = from_crossterm(key) else {
        return Some(key);
    };
    let mut old_rebound = false;
    for (orig_str, custom_str) in overrides {
        let Ok(orig) = KeySpec::parse(orig_str) else { continue };
        let Ok(custom) = KeySpec::parse(custom_str.trim()) else { continue };
        if same_spec(pressed, custom) {
            return Some(to_crossterm(orig).unwrap_or(key));
        }
        if same_spec(pressed, orig) && !same_spec(orig, custom) {
            old_rebound = true;
        }
    }
    if old_rebound { None } else { Some(key) }
}

/// Replaces any single key spec token matching an entry in `overrides` with its custom label.
pub fn display_key(raw: &str, overrides: &BTreeMap<String, String>) -> String {
    if overrides.is_empty() {
        return raw.to_string();
    }
    if let Ok(spec) = KeySpec::parse(raw) {
        let key = spec.to_string();
        if let Some(custom) = overrides.get(&key)
            && let Ok(parsed) = KeySpec::parse(custom.trim())
        {
            return parsed.to_string();
        }
    }
    raw.to_string()
}

fn same_spec(a: KeySpec, b: KeySpec) -> bool {
    a.key == b.key
        && (a.mods.ctrl || a.mods.cmd) == (b.mods.ctrl || b.mods.cmd)
        && a.mods.alt == b.mods.alt
        && a.mods.shift == b.mods.shift
}

fn from_crossterm(ev: KeyEvent) -> Option<KeySpec> {
    let mut shift = ev.modifiers.contains(KeyModifiers::SHIFT);
    let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
    let alt = ev.modifiers.contains(KeyModifiers::ALT);
    let key = match ev.code {
        KeyCode::Char(c) => {
            if c.is_ascii_uppercase() {
                shift = true;
            }
            char_to_egui_key(c.to_ascii_lowercase())?
        }
        KeyCode::F(n) => f_to_egui_key(n)?,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Up => Key::ArrowUp,
        KeyCode::Down => Key::ArrowDown,
        KeyCode::Left => Key::ArrowLeft,
        KeyCode::Right => Key::ArrowRight,
        KeyCode::Enter => Key::Enter,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => {
            shift = true;
            Key::Tab
        }
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Esc => Key::Escape,
        _ => return None,
    };
    let mods = Mods { ctrl, shift, alt, cmd: false };
    Some(KeySpec::new(key, mods))
}

fn to_crossterm(spec: KeySpec) -> Option<KeyEvent> {
    let mut mods = KeyModifiers::empty();
    if spec.mods.ctrl || spec.mods.cmd {
        mods |= KeyModifiers::CONTROL;
    }
    if spec.mods.alt {
        mods |= KeyModifiers::ALT;
    }
    if spec.mods.shift {
        mods |= KeyModifiers::SHIFT;
    }
    let code = match spec.key {
        Key::Space => KeyCode::Char(' '),
        Key::Comma => KeyCode::Char(','),
        Key::Period => KeyCode::Char('.'),
        Key::Minus => KeyCode::Char('-'),
        Key::Equals => KeyCode::Char('='),
        Key::PageUp => KeyCode::PageUp,
        Key::PageDown => KeyCode::PageDown,
        Key::Home => KeyCode::Home,
        Key::End => KeyCode::End,
        Key::ArrowUp => KeyCode::Up,
        Key::ArrowDown => KeyCode::Down,
        Key::ArrowLeft => KeyCode::Left,
        Key::ArrowRight => KeyCode::Right,
        Key::Enter => KeyCode::Enter,
        Key::Tab => if spec.mods.shift { KeyCode::BackTab } else { KeyCode::Tab },
        Key::Backspace => KeyCode::Backspace,
        Key::Delete => KeyCode::Delete,
        Key::Escape => KeyCode::Esc,
        k => egui_key_to_code(k, spec.mods.shift)?,
    };
    Some(KeyEvent::new(code, mods))
}

fn char_to_egui_key(c: char) -> Option<Key> {
    Some(match c {
        'a' => Key::A, 'b' => Key::B, 'c' => Key::C, 'd' => Key::D, 'e' => Key::E,
        'f' => Key::F, 'g' => Key::G, 'h' => Key::H, 'i' => Key::I, 'j' => Key::J,
        'k' => Key::K, 'l' => Key::L, 'm' => Key::M, 'n' => Key::N, 'o' => Key::O,
        'p' => Key::P, 'q' => Key::Q, 'r' => Key::R, 's' => Key::S, 't' => Key::T,
        'u' => Key::U, 'v' => Key::V, 'w' => Key::W, 'x' => Key::X, 'y' => Key::Y,
        'z' => Key::Z,
        '0' => Key::Num0, '1' => Key::Num1, '2' => Key::Num2, '3' => Key::Num3,
        '4' => Key::Num4, '5' => Key::Num5, '6' => Key::Num6, '7' => Key::Num7,
        '8' => Key::Num8, '9' => Key::Num9,
        ' ' => Key::Space,
        ',' => Key::Comma,
        '.' => Key::Period,
        '-' => Key::Minus,
        '=' => Key::Equals,
        _ => return None,
    })
}

fn f_to_egui_key(n: u8) -> Option<Key> {
    Some(match n {
        1 => Key::F1, 2 => Key::F2, 3 => Key::F3, 4 => Key::F4,
        5 => Key::F5, 6 => Key::F6, 7 => Key::F7, 8 => Key::F8,
        9 => Key::F9, 10 => Key::F10, 11 => Key::F11, 12 => Key::F12,
        _ => return None,
    })
}

fn egui_key_to_code(k: Key, shift: bool) -> Option<KeyCode> {
    let ch = match k {
        Key::A => 'a', Key::B => 'b', Key::C => 'c', Key::D => 'd', Key::E => 'e',
        Key::F => 'f', Key::G => 'g', Key::H => 'h', Key::I => 'i', Key::J => 'j',
        Key::K => 'k', Key::L => 'l', Key::M => 'm', Key::N => 'n', Key::O => 'o',
        Key::P => 'p', Key::Q => 'q', Key::R => 'r', Key::S => 's', Key::T => 't',
        Key::U => 'u', Key::V => 'v', Key::W => 'w', Key::X => 'x', Key::Y => 'y',
        Key::Z => 'z',
        Key::Num0 => '0', Key::Num1 => '1', Key::Num2 => '2', Key::Num3 => '3',
        Key::Num4 => '4', Key::Num5 => '5', Key::Num6 => '6', Key::Num7 => '7',
        Key::Num8 => '8', Key::Num9 => '9',
        Key::F1 => return Some(KeyCode::F(1)),
        Key::F2 => return Some(KeyCode::F(2)),
        Key::F3 => return Some(KeyCode::F(3)),
        Key::F4 => return Some(KeyCode::F(4)),
        Key::F5 => return Some(KeyCode::F(5)),
        Key::F6 => return Some(KeyCode::F(6)),
        Key::F7 => return Some(KeyCode::F(7)),
        Key::F8 => return Some(KeyCode::F(8)),
        Key::F9 => return Some(KeyCode::F(9)),
        Key::F10 => return Some(KeyCode::F(10)),
        Key::F11 => return Some(KeyCode::F(11)),
        Key::F12 => return Some(KeyCode::F(12)),
        _ => return None,
    };
    let c = if shift && ch.is_ascii_alphabetic() { ch.to_ascii_uppercase() } else { ch };
    Some(KeyCode::Char(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaps_custom_shortcut_and_blocks_rebound_original() {
        let overrides = BTreeMap::from([("Ctrl+T".to_string(), "F8".to_string())]);
        let f8 = KeyEvent::new(KeyCode::F(8), KeyModifiers::NONE);
        let mapped = remap(f8, &overrides).unwrap();
        assert_eq!(mapped.code, KeyCode::Char('t'));
        assert!(mapped.modifiers.contains(KeyModifiers::CONTROL));

        let old = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL);
        assert!(remap(old, &overrides).is_none());
        assert_eq!(display_key("Ctrl+T", &overrides), "F8");
    }
}
