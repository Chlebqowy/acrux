//! Linux (X11, XWayland too): the app's window is reparented into ours with x11rb's safe
//! protocol API. A native Wayland parent can't hold anything; `Parent::unsupported` says so
//! before this module is reached.

use std::sync::OnceLock;
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, InputFocus, MapState,
    UNMAP_NOTIFY_EVENT, UnmapNotifyEvent, Window,
};
use x11rb::rust_connection::RustConnection;
use x11rb::{CURRENT_TIME, atom_manager};

use crate::{InputCapture, Parent, Place, WindowId, WindowInfo};

#[path = "x11/capture.rs"]
mod capture;

atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_WM_PID,
        _NET_WM_NAME,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_DIALOG,
        UTF8_STRING,
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
    }
}

struct X {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
}

/// One connection for the life of the process (`None` without an X server).
fn x() -> Option<&'static X> {
    static X: OnceLock<Option<X>> = OnceLock::new();
    X.get_or_init(|| {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let atoms = Atoms::new(&conn).ok()?.reply().ok()?;
        Some(X { conn, root, atoms })
    })
    .as_ref()
}

/// An app window inside one of our tabs, and where it was before.
pub struct Embedded {
    window: Window,
    at: (i16, i16, u16, u16),
    capture: Option<capture::Capture>,
}

impl Embedded {
    pub fn id(&self) -> WindowId {
        WindowId::from(self.window)
    }
}

fn property32(x: &X, window: Window, atom: u32) -> Vec<u32> {
    x.conn
        .get_property(false, window, atom, AtomEnum::ANY, 0, 4096)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().map(Iterator::collect))
        .unwrap_or_default()
}

fn text(x: &X, window: Window, atom: u32, kind: impl Into<u32>) -> Option<String> {
    let reply = x.conn.get_property(false, window, atom, kind, 0, 1024).ok()?.reply().ok()?;
    (!reply.value.is_empty()).then(|| String::from_utf8_lossy(&reply.value).into_owned())
}

pub fn list() -> Vec<WindowInfo> {
    let Some(x) = x() else { return Vec::new() };
    let mut windows = property32(x, x.root, x.atoms._NET_CLIENT_LIST);
    if windows.is_empty() {
        // No EWMH window manager: the mapped children of the root.
        windows = x.conn.query_tree(x.root).ok().and_then(|c| c.reply().ok()).map(|r| r.children).unwrap_or_default();
        windows.retain(|&w| {
            x.conn.get_window_attributes(w).ok().and_then(|c| c.reply().ok()).is_some_and(|a| a.map_state == MapState::VIEWABLE)
        });
    }
    let me = std::process::id();
    windows
        .into_iter()
        .filter(|&w| {
            let types = property32(x, w, x.atoms._NET_WM_WINDOW_TYPE);
            types.is_empty()
                || types.contains(&x.atoms._NET_WM_WINDOW_TYPE_NORMAL)
                || types.contains(&x.atoms._NET_WM_WINDOW_TYPE_DIALOG)
        })
        .filter_map(|w| {
            let pid = property32(x, w, x.atoms._NET_WM_PID).first().copied().unwrap_or(0);
            let title = name(x, w);
            (pid != me && !title.trim().is_empty()).then(|| WindowInfo {
                id: WindowId::from(w),
                title,
                pid,
                program: program(pid),
            })
        })
        .collect()
}

fn program(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .map(|exe| crate::process::stem(&exe.to_string_lossy()))
        .or_else(|| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|c| c.trim().to_lowercase()))
        .unwrap_or_default()
}

/// Every process: `(pid, parent pid)`, from `/proc`.
pub fn processes() -> Vec<(u32, u32)> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    dir.flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            // `pid (name) state ppid ...`; the name may hold spaces and parentheses.
            let after = &stat[stat.rfind(')')? + 1..];
            let ppid = after.split_whitespace().nth(1)?.parse().ok()?;
            Some((pid, ppid))
        })
        .collect()
}

fn window(id: WindowId) -> Window {
    id as Window
}

pub fn alive(e: &Embedded) -> bool {
    x().is_some_and(|x| x.conn.get_window_attributes(e.window).ok().and_then(|c| c.reply().ok()).is_some())
}

pub fn title(e: &Embedded) -> String {
    x().map(|x| name(x, e.window)).unwrap_or_default()
}

fn name(x: &X, w: Window) -> String {
    text(x, w, x.atoms._NET_WM_NAME, x.atoms.UTF8_STRING)
        .or_else(|| text(x, w, AtomEnum::WM_NAME.into(), AtomEnum::STRING))
        .unwrap_or_default()
}

pub fn embed(parent: Parent, id: WindowId) -> Result<Embedded, String> {
    let Parent::X11(parent) = parent else { return Err("Not an X11 window.".to_owned()) };
    let x = x().ok_or("No X server.")?;
    let w = window(id);
    let fail = |e: &dyn std::fmt::Display| format!("X11 refused: {e}");
    let geometry = x.conn.get_geometry(w).map_err(|e| fail(&e))?.reply().map_err(|e| fail(&e))?;
    let origin = x.conn.translate_coordinates(w, x.root, 0, 0).map_err(|e| fail(&e))?.reply().map_err(|e| fail(&e))?;
    // Withdraw it (ICCCM: unmap, plus a synthetic UnmapNotify to the root), so the window
    // manager lets go of it, then move it into ours.
    x.conn.unmap_window(w).map_err(|e| fail(&e))?;
    let unmap = UnmapNotifyEvent { response_type: UNMAP_NOTIFY_EVENT, sequence: 0, event: x.root, window: w, from_configure: false };
    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
    x.conn.send_event(false, x.root, mask, unmap).map_err(|e| fail(&e))?;
    x.conn.get_input_focus().map_err(|e| fail(&e))?.reply().map_err(|e| fail(&e))?;
    std::thread::sleep(Duration::from_millis(30));
    x.conn.reparent_window(w, parent, 0, 0).map_err(|e| fail(&e))?;
    x.conn.map_window(w).map_err(|e| fail(&e))?;
    x.conn.get_input_focus().map_err(|e| fail(&e))?.reply().map_err(|e| fail(&e))?;
    Ok(Embedded { window: w, at: (origin.dst_x, origin.dst_y, geometry.width, geometry.height), capture: None })
}

pub fn place(e: &mut Embedded, _parent: Parent, place: Option<Place>) {
    let Some(x) = x() else { return };
    let _ = match place {
        Some(Place { client: [left, top, w, h], .. }) => {
            let aux = ConfigureWindowAux::new().x(left).y(top).width(w.max(1) as u32).height(h.max(1) as u32);
            x.conn.configure_window(e.window, &aux).and_then(|_| x.conn.map_window(e.window))
        }
        None => {
            e.capture = None;
            x.conn.unmap_window(e.window)
        }
    };
    let _ = x.conn.flush();
}

pub fn focus(e: &Embedded) {
    if let Some(x) = x() {
        let _ = x.conn.set_input_focus(InputFocus::PARENT, e.window, CURRENT_TIME);
        let _ = x.conn.flush();
    }
}

fn focused(conn: &RustConnection, window: Window) -> bool {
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

pub fn has_keyboard_focus(e: &Embedded) -> bool {
    x().is_some_and(|x| focused(&x.conn, e.window))
}

pub fn capture_input(e: &mut Embedded, parent: Parent, wake: impl Fn() + Send + 'static) -> InputCapture {
    if e.capture.is_none() {
        e.capture = capture::Capture::new(e.window, wake);
    }
    let focus = has_keyboard_focus(e);
    // Without the grabs nothing could release it, so it never counts as captured.
    let input = e.capture.as_ref().map_or(InputCapture { ready: true, ..Default::default() }, |c| c.poll(focus));
    if input.released && focus {
        unfocus(parent);
    }
    input
}

pub fn needs_place(_: &Embedded) -> bool {
    false
}

pub fn cursor_inside(_: &Embedded) -> bool {
    false
}

pub fn unfocus(parent: Parent) {
    if let (Parent::X11(parent), Some(x)) = (parent, x()) {
        let _ = x.conn.set_input_focus(InputFocus::PARENT, parent, CURRENT_TIME);
        let _ = x.conn.flush();
    }
}

pub fn release(e: Embedded) {
    let Some(x) = x() else { return };
    let (left, top, w, h) = e.at;
    // Unmapped first, so mapping it at the root goes through the window manager again.
    let _ = x.conn.unmap_window(e.window);
    let _ = x.conn.reparent_window(e.window, x.root, left, top);
    let aux = ConfigureWindowAux::new().width(u32::from(w.max(1))).height(u32::from(h.max(1)));
    let _ = x.conn.configure_window(e.window, &aux);
    let _ = x.conn.map_window(e.window);
    let _ = x.conn.flush();
}

pub fn close(id: WindowId) {
    let Some(x) = x() else { return };
    let w = window(id);
    if property32(x, w, x.atoms.WM_PROTOCOLS).contains(&x.atoms.WM_DELETE_WINDOW) {
        let data = [x.atoms.WM_DELETE_WINDOW, CURRENT_TIME, 0, 0, 0];
        let message = ClientMessageEvent::new(32, w, x.atoms.WM_PROTOCOLS, data);
        let _ = x.conn.send_event(false, w, EventMask::NO_EVENT, message);
    } else {
        let _ = x.conn.kill_client(w);
    }
    let _ = x.conn.flush();
}
