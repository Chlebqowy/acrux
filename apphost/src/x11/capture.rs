//! The reserved shortcuts while an embedded window is on screen: passive key grabs on that
//! window, which the server delivers to us only while the keyboard is inside it. A small thread
//! on its own connection reads them, so they work while egui sleeps.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{ConnectionExt as _, GrabMode, ModMask, Window};
use x11rb::rust_connection::RustConnection;

use super::focused;
use crate::InputCapture;

/// The keysyms of F11 (fullscreen) and F12 (release).
const KEYSYMS: [u32; 2] = [0xffc8, 0xffc9];
const INTERVAL: Duration = Duration::from_millis(30);

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    release: AtomicBool,
    toggle_fullscreen: AtomicBool,
}

pub(super) struct Capture {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// `None` when another client already holds one of the shortcuts.
    pub(super) fn new(window: Window, wake: impl Fn() + Send + 'static) -> Option<Self> {
        let (conn, _) = x11rb::connect(None).ok()?;
        let codes = grab(&conn, window)?;
        let shared = Arc::new(Shared::default());
        let theirs = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("app-tab-keys".to_owned())
            .spawn(move || watch(&conn, window, codes, &theirs, &wake))
            .ok()?;
        Some(Self { shared, thread: Some(thread) })
    }

    pub(super) fn poll(&self, active: bool) -> InputCapture {
        InputCapture {
            ready: true,
            active,
            released: self.shared.release.swap(false, Ordering::Relaxed),
            toggle_fullscreen: self.shared.toggle_fullscreen.swap(false, Ordering::Relaxed),
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // Joined, so the grabs are gone before the same window may be captured again.
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Grabs Ctrl+Alt+Shift+F11 and F12 (with and without Caps Lock and Num Lock) and returns
/// their keycodes. Shift: plain Ctrl+Alt+Fn switches virtual terminals.
fn grab(conn: &RustConnection, window: Window) -> Option<[u8; 2]> {
    let setup = conn.setup();
    let (first, count) = (setup.min_keycode, setup.max_keycode - setup.min_keycode + 1);
    let map = conn.get_keyboard_mapping(first, count).ok()?.reply().ok()?;
    let code = |keysym| {
        let index = map.keysyms.chunks(usize::from(map.keysyms_per_keycode).max(1)).position(|k| k.contains(&keysym))?;
        u8::try_from(index).ok().map(|i| first + i)
    };
    let codes = [code(KEYSYMS[0])?, code(KEYSYMS[1])?];
    let base = ModMask::CONTROL | ModMask::M1 | ModMask::SHIFT;
    for locks in [ModMask::default(), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2] {
        for code in codes {
            conn.grab_key(false, window, base | locks, code, GrabMode::ASYNC, GrabMode::ASYNC).ok()?.check().ok()?;
        }
    }
    Some(codes)
}

fn watch(conn: &RustConnection, window: Window, codes: [u8; 2], shared: &Shared, wake: &dyn Fn()) {
    let mut had_focus = false;
    // When each shortcut was last let go: auto-repeat sends a release and a press at one time.
    let mut released_at = [None; 2];
    let mut held = [false; 2];
    while !shared.stop.load(Ordering::Relaxed) {
        loop {
            let event = match conn.poll_for_event() {
                Ok(Some(event)) => event,
                Ok(None) => break,
                Err(_) => return,
            };
            match event {
                Event::KeyPress(key) => {
                    let Some(slot) = codes.iter().position(|&c| c == key.detail) else { continue };
                    let repeat = held[slot] || released_at[slot] == Some(key.time);
                    held[slot] = true;
                    if repeat || !focused(conn, window) {
                        continue;
                    }
                    if slot == 0 {
                        shared.toggle_fullscreen.fetch_xor(true, Ordering::Relaxed);
                    } else {
                        shared.release.store(true, Ordering::Relaxed);
                    }
                    wake();
                }
                Event::KeyRelease(key) => {
                    if let Some(slot) = codes.iter().position(|&c| c == key.detail) {
                        held[slot] = false;
                        released_at[slot] = Some(key.time);
                    }
                }
                _ => {}
            }
        }
        let has_focus = focused(conn, window);
        if has_focus != had_focus {
            had_focus = has_focus;
            wake();
        }
        std::thread::sleep(INTERVAL);
    }
}
