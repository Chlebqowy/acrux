use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Allow, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode, ModMask,
    Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::{COPY_DEPTH_FROM_PARENT, NONE};

use super::x;
use crate::Shortcut;

pub(super) struct Shortcuts {
    stop: Window,
    events: Receiver<Shortcut>,
    thread: Option<JoinHandle<()>>,
}

impl Shortcuts {
    pub(super) fn new(window: Window, wake: impl Fn() + Send + 'static) -> Option<Self> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let stop = conn.generate_id().ok()?;
        conn.create_window(COPY_DEPTH_FROM_PARENT, stop, root, 0, 0, 1, 1, 0,
            WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new()).ok()?.check().ok()?;
        let (keys, locks) = keymap(&conn)?;
        for &key in keys.keys() {
            for &lock in &locks {
                if let Ok(cookie) = conn.grab_key(false, window, ModMask::CONTROL | lock, key, GrabMode::ASYNC, GrabMode::SYNC) {
                    let _ = cookie.check();
                }
            }
        }
        let (send, events) = mpsc::channel();
        let thread = thread::Builder::new().name("acrux-app-shortcuts".into()).spawn(move || {
            while let Ok(event) = conn.wait_for_event() {
                match event {
                    Event::ClientMessage(event) if event.window == stop => break,
                    Event::KeyPress(event) if event.event == window => {
                        let requested = keys.get(&event.detail).filter(|_| focused(&conn, window));
                        if let Some(&shortcut) = requested {
                            let _ = conn.allow_events(Allow::ASYNC_KEYBOARD, event.time);
                            let _ = conn.ungrab_keyboard(event.time);
                            let _ = conn.flush();
                            if send.send(shortcut).is_err() {
                                break;
                            }
                            wake();
                        } else {
                            let _ = conn.allow_events(Allow::REPLAY_KEYBOARD, event.time);
                            let _ = conn.flush();
                        }
                    }
                    _ => {}
                }
            }
        }).ok()?;
        Some(Self { stop, events, thread: Some(thread) })
    }

    pub(super) fn take(&self) -> Vec<Shortcut> {
        self.events.try_iter().collect()
    }

}

impl Drop for Shortcuts {
    fn drop(&mut self) {
        let Some(x) = x() else { return };
        let event = ClientMessageEvent::new(32, self.stop, NONE, [0; 5]);
        if x.conn.send_event(false, self.stop, EventMask::NO_EVENT, event)
            .is_ok_and(|cookie| cookie.check().is_ok())
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

pub(super) fn focused(conn: &RustConnection, window: Window) -> bool {
    let Some(mut focus) = conn.get_input_focus().ok().and_then(|cookie| cookie.reply().ok()).map(|reply| reply.focus)
        else { return false };
    while focus > 1 {
        if focus == window {
            return true;
        }
        let Some(tree) = conn.query_tree(focus).ok().and_then(|cookie| cookie.reply().ok())
            else { return false };
        focus = tree.parent;
    }
    false
}

fn keymap(conn: &RustConnection) -> Option<(BTreeMap<u8, Shortcut>, Vec<ModMask>)> {
    let setup = conn.setup();
    let first = setup.min_keycode;
    let mapping = conn.get_keyboard_mapping(first, setup.max_keycode.checked_sub(first)?.checked_add(1)?).ok()?.reply().ok()?;
    let width = usize::from(mapping.keysyms_per_keycode);
    if width == 0 {
        return None;
    }
    let keysyms: Vec<_> = mapping.keysyms.chunks_exact(width).collect();
    let keys = keysyms.iter().enumerate().filter_map(|(offset, syms)| {
        let shortcut = syms.iter().find_map(|&sym| match sym {
            0x31..=0x38 => Some(Shortcut::Tab((sym - 0x30) as u8)),
            0xffb1..=0xffb8 => Some(Shortcut::Tab((sym - 0xffb0) as u8)),
            0x20 => Some(Shortcut::Tabs),
            0x49 | 0x69 => Some(Shortcut::Inspector),
            _ => None,
        })?;
        Some((first + offset as u8, shortcut))
    }).collect();
    let modifiers = conn.get_modifier_mapping().ok()?.reply().ok()?;
    let mut locks = vec![ModMask::default()];
    let modifier_width = usize::from(modifiers.keycodes_per_modifier());
    if modifier_width != 0 {
        for (index, codes) in modifiers.keycodes.chunks_exact(modifier_width).enumerate() {
            let lock = codes.iter().filter_map(|code| keysyms.get(usize::from(code.checked_sub(first)?)))
                .any(|syms| syms.iter().any(|sym| matches!(sym, 0xff14 | 0xff7f | 0xffe5 | 0xffe6)));
            if lock {
                let mask = ModMask::from(1u16 << index);
                locks.extend(locks.clone().into_iter().map(|lock| lock | mask));
            }
        }
    }
    Some((keys, locks))
}
