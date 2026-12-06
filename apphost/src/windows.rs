//! Windows: the app's window becomes a frameless child of a container window inside ours.
//!
//! The container uses a dedicated window class (`AcruxAppHostContainer`) instead of `"STATIC"`
//! so it is fully opaque to mouse hit-testing (`HTCLIENT`), blocks `WM_SETCURSOR` from bubbling
//! up to winit (which would overwrite the hosted app's cursor), and hands keyboard focus back
//! to the hosted window when clicked. It is created while the thread allows mixed DPI hosting,
//! so apps of any DPI awareness can go into it. Window titles are read with
//! `InternalGetWindowText`, which sends no message, so a hung app can't hang the UI.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::HiDpi::{DPI_HOSTING_BEHAVIOR_MIXED, SetThreadDpiHostingBehavior};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, GA_PARENT, GA_ROOT, GW_OWNER, GWL_EXSTYLE,
    GWL_STYLE, GWLP_USERDATA, GetAncestor, GetClassNameW, GetClientRect, GetCursorPos, GetForegroundWindow, GetParent,
    GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HTCLIENT, HWND_TOP, IDC_ARROW,
    InternalGetWindowText, IsChild, IsIconic, IsWindow, IsWindowVisible, IsZoomed, LoadCursorW, PostMessageW,
    RegisterClassExW, SW_HIDE, SW_RESTORE, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetCursor, SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    ShowWindowAsync, WM_APP, WM_CLOSE, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_PARENTNOTIFY, WM_RBUTTONDOWN, WM_SETCURSOR, WM_SETFOCUS, WM_XBUTTONDOWN,
    WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE,
    WS_EX_DLGMODALFRAME, WS_EX_STATICEDGE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_WINDOWEDGE, WS_MAXIMIZE,
    WS_MAXIMIZEBOX, WS_MINIMIZE, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE, WindowFromPoint,
};

use crate::{InputCapture, Parent, Place, WindowId, WindowInfo};

#[path = "windows/capture.rs"]
mod capture;

/// Style bits of a top-level frame (plus minimized/maximized state), removed while the window
/// is in a tab.
const FRAME: u32 =
    WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU | WS_MAXIMIZE | WS_MINIMIZE;
const EX_FRAME: u32 =
    WS_EX_APPWINDOW | WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_TOPMOST;
/// Shell and UWP frame windows: not ordinary app windows, and UWP frames can't be moved into
/// another window.
const SKIP_CLASSES: [&str; 6] =
    ["ApplicationFrameWindow", "Windows.UI.Core.CoreWindow", "Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];
/// Posted to the container on mouse activation so focus moves into the hosted window without
/// blocking cross-thread `WM_MOUSEACTIVATE`.
const WM_APP_FOCUS_CHILD: u32 = WM_APP + 1;
/// Maximum fast settle retries for a single target rectangle (bounds retries for apps with a
/// hard `WM_GETMINMAXINFO` minimum size).
const MAX_SETTLE_RETRIES: u8 = 6;

fn container_class_name() -> Vec<u16> {
    "AcruxAppHostContainer\0".encode_utf16().collect()
}

/// Registers the custom container window class once for the process.
unsafe fn ensure_container_class() -> Result<(), u32> {
    static REGISTERED: OnceLock<Result<(), u32>> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        let class = container_class_name();
        // SAFETY: `WNDCLASSEXW` is zero-initialized with `cbSize` set and a valid class name
        // and window procedure.
        unsafe {
            let mut wc: WNDCLASSEXW = zeroed();
            wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
            wc.style = CS_DBLCLKS;
            wc.lpfnWndProc = Some(container_wndproc);
            wc.hInstance = GetModuleHandleW(null());
            wc.lpszClassName = class.as_ptr();
            if RegisterClassExW(&wc) == 0 {
                let err = GetLastError();
                if err != ERROR_CLASS_ALREADY_EXISTS {
                    return Err(err);
                }
            }
            Ok(())
        }
    })
}

/// Gives keyboard focus to the container's hosted child only when focus is currently on Acrux
/// (or the container itself), never stealing focus from a sub-control or popup menu already
/// focused inside the hosted app.
unsafe fn focus_child_if_parent(container: HWND) {
    // SAFETY: Win32 handle queries on our own container and its child.
    unsafe {
        let child = GetWindowLongPtrW(container, GWLP_USERDATA) as HWND;
        if child.is_null() || IsWindow(child) == 0 {
            return;
        }
        let parent = GetParent(container);
        let root = GetAncestor(container, GA_ROOT);
        let cur = GetFocus();
        if cur == parent || cur == container || (cur.is_null() && GetForegroundWindow() == root) {
            SetFocus(child);
        }
    }
}

unsafe extern "system" fn container_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: standard Win32 window procedure for our container window.
    unsafe {
        match msg {
            // Opaque to mouse hit-testing (unlike `"STATIC"`, which returns `HTTRANSPARENT`
            // and leaks clicks/moves through to Acrux).
            WM_NCHITTEST => HTCLIENT as LRESULT,
            // Never bubble `WM_SETCURSOR` up to winit's parent window (winit unconditionally
            // calls `SetCursor` for `HTCLIENT`). Returning 0 for a child window tells its
            // `DefWindowProc` to apply its own class/window cursor.
            WM_SETCURSOR => {
                if wparam as HWND != hwnd {
                    0
                } else if (lparam as u32 & 0xFFFF) == HTCLIENT {
                    SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
                    1
                } else {
                    0
                }
            }
            WM_MOUSEACTIVATE => {
                let res = DefWindowProcW(hwnd, msg, wparam, lparam);
                PostMessageW(hwnd, WM_APP_FOCUS_CHILD, 0, 0);
                res
            }
            WM_PARENTNOTIFY => {
                let event = (wparam as u32) & 0xFFFF;
                if matches!(event, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN) {
                    PostMessageW(hwnd, WM_APP_FOCUS_CHILD, 0, 0);
                }
                0
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
                focus_child_if_parent(hwnd);
                0
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let child = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
                if !child.is_null() && IsWindow(child) != 0 {
                    PostMessageW(child, msg, wparam, lparam);
                }
                0
            }
            WM_SETFOCUS => {
                let child = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
                if !child.is_null() && IsWindow(child) != 0 {
                    SetFocus(child);
                }
                0
            }
            WM_APP_FOCUS_CHILD => {
                focus_child_if_parent(hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn hwnd(id: WindowId) -> HWND {
    id as usize as HWND
}

fn id_of(h: HWND) -> WindowId {
    h as usize as WindowId
}

fn same_rect(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Clamps `[x, y, w, h]` to the parent's physical client area so rounding never overflows it.
unsafe fn clamp_to_parent(parent: Parent, x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (w, h) = (w.max(1), h.max(1));
    let Parent::Win32(parent) = parent else { return (x, y, w, h) };
    let mut pr: RECT = unsafe { zeroed() };
    if unsafe { GetClientRect(parent as HWND, &mut pr) } == 0 || pr.right <= 0 || pr.bottom <= 0 {
        return (x, y, w, h);
    }
    let x0 = x.clamp(0, (pr.right - 1).max(0));
    let y0 = y.clamp(0, (pr.bottom - 1).max(0));
    let x1 = (x + w).clamp(x0 + 1, pr.right.max(x0 + 1));
    let y1 = (y + h).clamp(y0 + 1, pr.bottom.max(y0 + 1));
    (x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
}

/// An app window inside one of our tabs, and how to give it back.
pub struct Embedded {
    capture: Option<capture::Capture>,
    window: HWND,
    container: HWND,
    style: isize,
    ex_style: isize,
    rect: RECT,
    last_client: Option<[i32; 4]>,
    last_screen: Option<(i32, i32)>,
    retries: u8,
    frame_dirty: bool,
}

impl Embedded {
    pub fn id(&self) -> WindowId {
        id_of(self.window)
    }
}

pub fn list() -> Vec<WindowInfo> {
    unsafe extern "system" fn each(window: HWND, out: LPARAM) -> i32 {
        // SAFETY: `out` is the `Vec` passed to `EnumWindows` below, alive for the whole call.
        let out = unsafe { &mut *(out as *mut Vec<HWND>) };
        out.push(window);
        1
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the callback only pushes into `all`, which outlives the call.
    unsafe { EnumWindows(Some(each), &mut all as *mut Vec<HWND> as LPARAM) };
    // SAFETY: no arguments.
    let me = unsafe { GetCurrentProcessId() };
    all.into_iter()
        .filter(|&w| listed(w))
        .filter_map(|w| {
            let pid = pid_of(w);
            let title = text(w);
            (pid != me && !title.trim().is_empty()).then(|| WindowInfo { id: id_of(w), title, pid, program: program(pid) })
        })
        .collect()
}

/// A visible, unowned, uncloaked app window (what the taskbar shows).
fn listed(w: HWND) -> bool {
    // SAFETY: plain queries on a window handle; a stale handle just fails.
    unsafe {
        if IsWindowVisible(w) == 0 || !GetWindow(w, GW_OWNER).is_null() {
            return false;
        }
        if GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        let got = DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as *mut c_void, 4);
        if got == 0 && cloaked != 0 {
            return false;
        }
    }
    let class = class_of(w);
    !SKIP_CLASSES.contains(&class.as_str())
}

fn class_of(w: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: the buffer's length is passed with it.
    let n = unsafe { GetClassNameW(w, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn pid_of(w: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: writes the process id into `pid`.
    unsafe { GetWindowThreadProcessId(w, &mut pid) };
    pid
}

/// The executable's stem (`code`, `notepad`), empty when Windows won't tell.
fn program(pid: u32) -> String {
    // SAFETY: the handle is checked, closed once, and the buffer's length passed with it.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return String::new();
        }
        crate::process::stem(&String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Every process: `(pid, parent pid)`.
pub fn processes() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is checked and closed; the entry's size is set as required.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        while more {
            out.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
    out
}

pub fn alive(e: &Embedded) -> bool {
    // SAFETY: a query; a stale handle returns 0.
    unsafe { IsWindow(e.window) != 0 }
}

pub fn title(e: &Embedded) -> String {
    text(e.window)
}

fn text(w: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: the buffer's length is passed with it; sends no message to the window.
    let n = unsafe { InternalGetWindowText(w, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn embed(parent: Parent, id: WindowId) -> Result<Embedded, String> {
    let Parent::Win32(parent) = parent else { return Err("Not a Windows window.".to_owned()) };
    let parent = parent as HWND;
    let window = hwnd(id);
    // SAFETY: Win32 calls on handles checked with `IsWindow`; every failure path puts the
    // window back as it was and destroys the container.
    unsafe {
        if IsWindow(window) == 0 {
            return Err("That window is gone.".to_owned());
        }
        if IsIconic(window) != 0 || IsZoomed(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        let mut rect: RECT = zeroed();
        GetWindowRect(window, &mut rect);
        let style = GetWindowLongPtrW(window, GWL_STYLE);
        let ex_style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        // Our own drawing must leave the app's area alone.
        let own = GetWindowLongPtrW(parent, GWL_STYLE);
        if own & WS_CLIPCHILDREN as isize == 0 {
            SetWindowLongPtrW(parent, GWL_STYLE, own | WS_CLIPCHILDREN as isize);
        }
        if let Err(err) = ensure_container_class() {
            return Err(format!("Couldn't register the tab's window class (error {err})."));
        }
        let before = SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED);
        let class = container_class_name();
        let container = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            parent,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        SetThreadDpiHostingBehavior(before);
        if container.is_null() {
            return Err(format!("Couldn't make the tab's window (error {}).", GetLastError()));
        }
        SetWindowLongPtrW(container, GWLP_USERDATA, window as isize);
        SetWindowLongPtrW(window, GWL_STYLE, (style & !(FRAME as isize)) | WS_CHILD as isize);
        SetWindowLongPtrW(window, GWL_EXSTYLE, ex_style & !(EX_FRAME as isize));
        SetParent(window, container);
        if GetAncestor(window, GA_PARENT) != container {
            let error = GetLastError();
            SetWindowLongPtrW(container, GWLP_USERDATA, 0);
            SetWindowLongPtrW(window, GWL_STYLE, style);
            SetWindowLongPtrW(window, GWL_EXSTYLE, ex_style);
            refresh_frame(window);
            DestroyWindow(container);
            return Err(format!(
                "Windows wouldn't let Acrux hold this window (error {error}). Apps running as administrator can't be held."
            ));
        }
        refresh_frame(window);
        Ok(Embedded {
            capture: None,
            window,
            container,
            style,
            ex_style,
            rect,
            last_client: None,
            last_screen: None,
            retries: 0,
            frame_dirty: true,
        })
    }
}

/// Makes Windows redraw the frame after a style change.
unsafe fn refresh_frame(window: HWND) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: the caller passes a window handle; a stale one just fails.
    unsafe { SetWindowPos(window, null_mut(), 0, 0, 0, 0, flags) };
}

pub fn place(e: &mut Embedded, parent: Parent, place: Option<Place>) {
    if place.is_none() {
        e.capture = None;
    }
    // SAFETY: positions our container and the app's window; stale handles just fail. The app
    // is resized asynchronously, so a hung app can't stall the UI.
    unsafe {
        match place {
            Some(Place { client: [x, y, w, h], .. }) => {
                let (x, y, w, h) = clamp_to_parent(parent, x, y, w, h);
                let client = [x, y, w, h];
                let rect_changed = e.last_client != Some(client);
                let container_hidden = GetWindowLongPtrW(e.container, GWL_STYLE) as u32 & WS_VISIBLE == 0;
                if rect_changed || container_hidden {
                    SetWindowPos(e.container, HWND_TOP, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                }
                let mut crect: RECT = zeroed();
                let (cw, ch, screen_origin) = if GetWindowRect(e.container, &mut crect) != 0 {
                    ((crect.right - crect.left).max(1), (crect.bottom - crect.top).max(1), Some((crect.left, crect.top)))
                } else {
                    (w, h, None)
                };
                let moved_on_screen = screen_origin.is_some() && e.last_screen != screen_origin;
                let mut frame_changed = e.frame_dirty;
                if IsIconic(e.window) != 0 || IsZoomed(e.window) != 0 {
                    ShowWindowAsync(e.window, SW_RESTORE);
                    frame_changed = true;
                }
                let cur_style = GetWindowLongPtrW(e.window, GWL_STYLE);
                let cur_ex = GetWindowLongPtrW(e.window, GWL_EXSTYLE);
                let want_style = (cur_style & !(FRAME as isize)) | WS_CHILD as isize;
                let want_ex = cur_ex & !(EX_FRAME as isize);
                if cur_style != want_style {
                    SetWindowLongPtrW(e.window, GWL_STYLE, want_style);
                    frame_changed = true;
                }
                if cur_ex != want_ex {
                    SetWindowLongPtrW(e.window, GWL_EXSTYLE, want_ex);
                    frame_changed = true;
                }
                let mut wrect: RECT = zeroed();
                let size_drifted = screen_origin.is_some()
                    && GetWindowRect(e.window, &mut wrect) != 0
                    && !same_rect(wrect, crect);
                if rect_changed || !size_drifted {
                    e.retries = 0;
                } else {
                    e.retries = e.retries.saturating_add(1);
                }
                let settle_size = size_drifted && e.retries <= MAX_SETTLE_RETRIES;
                let show_child = cur_style as u32 & WS_VISIBLE == 0;
                if frame_changed || rect_changed || moved_on_screen || settle_size || show_child {
                    let mut flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS | SWP_SHOWWINDOW;
                    // `SWP_FRAMECHANGED` forces `WM_NCCALCSIZE` + `WM_WINDOWPOSCHANGED` even
                    // when parent-relative `(0, 0, cw, ch)` didn't change (e.g. Acrux moved on
                    // screen, so the hosted app refreshes its cached screen coordinates).
                    if frame_changed || moved_on_screen || settle_size {
                        flags |= SWP_FRAMECHANGED;
                    }
                    SetWindowPos(e.window, null_mut(), 0, 0, cw, ch, flags);
                }
                e.last_client = Some(client);
                if screen_origin.is_some() {
                    e.last_screen = screen_origin;
                }
                e.frame_dirty = false;
                if e.capture.is_some() && (rect_changed || moved_on_screen) {
                    capture::refresh_focus();
                }
            }
            None => {
                let cur = GetFocus();
                let had_focus = !cur.is_null() && (cur == e.container || IsChild(e.container, cur) != 0);
                ShowWindow(e.container, SW_HIDE);
                if had_focus && let Parent::Win32(p) = parent {
                    SetFocus(p as HWND);
                }
                e.last_client = None;
                e.last_screen = None;
                e.retries = 0;
            }
        }
    }
}

/// Whether the hosted window has drifted from the container (moved parent, re-applied frame
/// styles, or startup/async resize mismatch) and should be re-placed promptly.
pub fn needs_place(e: &Embedded) -> bool {
    // SAFETY: read-only window queries; stale handles fail safely.
    unsafe {
        if IsWindow(e.window) == 0 || IsWindowVisible(e.container) == 0 {
            return false;
        }
        let mut crect: RECT = zeroed();
        if GetWindowRect(e.container, &mut crect) == 0 {
            return false;
        }
        if e.last_screen != Some((crect.left, crect.top)) {
            return true;
        }
        let cur_style = GetWindowLongPtrW(e.window, GWL_STYLE);
        let cur_ex = GetWindowLongPtrW(e.window, GWL_EXSTYLE);
        if (cur_style & (FRAME as isize)) != 0
            || (cur_style & (WS_CHILD as isize)) == 0
            || (cur_ex & (EX_FRAME as isize)) != 0
        {
            return true;
        }
        if e.retries < MAX_SETTLE_RETRIES {
            let mut wrect: RECT = zeroed();
            if GetWindowRect(e.window, &mut wrect) != 0 && !same_rect(wrect, crect) {
                return true;
            }
        }
        false
    }
}

/// Whether the hosted app currently owns the OS cursor (either via mouse capture during a drag,
/// or because the cursor is physically over the container or one of its child windows).
pub fn cursor_inside(e: &Embedded) -> bool {
    // SAFETY: read-only Win32 cursor and window hierarchy queries.
    unsafe {
        if IsWindowVisible(e.container) == 0 {
            return false;
        }
        let capture = GetCapture();
        if !capture.is_null() {
            return capture == e.container || IsChild(e.container, capture) != 0;
        }
        let mut pt: POINT = zeroed();
        if GetCursorPos(&mut pt) == 0 {
            return false;
        }
        let over = WindowFromPoint(pt);
        over == e.container || (!over.is_null() && IsChild(e.container, over) != 0)
    }
}

pub fn focus(e: &Embedded) {
    // SAFETY: our thread's input is attached to the app's through the parent chain.
    unsafe { SetFocus(e.window) };
}

pub fn has_keyboard_focus(e: &Embedded) -> bool {
    capture::focused(e.container)
}

pub fn capture_input(e: &mut Embedded, parent: Parent, wake: impl Fn() + 'static) -> InputCapture {
    if e.capture.is_none() {
        e.capture = capture::Capture::new(e.container, wake);
    }
    let input = e.capture.as_ref().map_or_else(InputCapture::default, capture::Capture::poll);
    if input.released && has_keyboard_focus(e) {
        unfocus(parent);
    }
    input
}

pub fn unfocus(parent: Parent) {
    if let Parent::Win32(parent) = parent {
        // SAFETY: our own window.
        unsafe { SetFocus(parent as HWND) };
        capture::refresh_focus();
    }
}

pub fn release(mut e: Embedded) {
    e.capture = None;
    // SAFETY: restores the saved styles and position; the container is ours to destroy.
    unsafe {
        SetWindowLongPtrW(e.container, GWLP_USERDATA, 0);
        if IsWindow(e.window) != 0 {
            SetParent(e.window, null_mut());
            SetWindowLongPtrW(e.window, GWL_STYLE, e.style);
            SetWindowLongPtrW(e.window, GWL_EXSTYLE, e.ex_style);
            let RECT { left, top, right, bottom } = e.rect;
            let flags = SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW;
            SetWindowPos(e.window, null_mut(), left, top, right - left, bottom - top, flags);
        }
        DestroyWindow(e.container);
    }
}

pub fn close(id: WindowId) {
    // SAFETY: posts (doesn't send) a message; a stale handle just fails.
    unsafe { PostMessageW(hwnd(id), WM_CLOSE, 0, 0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_CONTEXT_UNAWARE, SetThreadDpiAwarenessContext,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SendMessageW, TranslateMessage, WM_WINDOWPOSCHANGING, WS_OVERLAPPEDWINDOW,
    };

    static PARENT_SAW_SETCURSOR: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn test_parent_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_SETCURSOR {
            PARENT_SAW_SETCURSOR.store(true, Ordering::SeqCst);
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    static CHILD_POSITION_CHANGES: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn test_child_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_WINDOWPOSCHANGING {
            CHILD_POSITION_CHANGES.fetch_add(1, Ordering::SeqCst);
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    unsafe fn register_test_class(name: &str, proc: Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT>) -> Vec<u16> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut wc: WNDCLASSEXW = zeroed();
            wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
            wc.lpfnWndProc = proc;
            wc.hInstance = GetModuleHandleW(null());
            wc.lpszClassName = wide.as_ptr();
            RegisterClassExW(&wc);
        }
        wide
    }

    unsafe fn pump_messages() {
        unsafe {
            let mut msg: MSG = zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    #[test]
    fn container_captures_cursor_and_sizes_child_accurately() {
        unsafe {
            let prev_dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let pclass = register_test_class("AcruxTestParentClass", Some(test_parent_wndproc));
            let cclass = register_test_class("AcruxTestChildClass", Some(test_child_wndproc));
            let parent = CreateWindowExW(
                0,
                pclass.as_ptr(),
                null(),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                800,
                600,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!parent.is_null());
            let child = CreateWindowExW(
                0,
                cclass.as_ptr(),
                null(),
                WS_OVERLAPPEDWINDOW,
                250,
                200,
                300,
                200,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!child.is_null());

            let parent_handle = Parent::Win32(parent as isize);
            let mut embedded = embed(parent_handle, id_of(child)).expect("embed should succeed");

            // 1. Place child at exact client coordinates and verify 1:1 physical rect match.
            let target = Place { client: [24, 36, 420, 310], screen: None };
            place(&mut embedded, parent_handle, Some(target));
            pump_messages();

            let mut origin = POINT { x: 24, y: 36 };
            ClientToScreen(parent, &mut origin);
            let mut crect: RECT = zeroed();
            let mut wrect: RECT = zeroed();
            let mut wclient: RECT = zeroed();
            assert_ne!(GetWindowRect(embedded.container, &mut crect), 0);
            assert_ne!(GetWindowRect(embedded.window, &mut wrect), 0);
            assert_ne!(GetClientRect(embedded.window, &mut wclient), 0);
            assert_eq!((crect.left, crect.top, crect.right - crect.left, crect.bottom - crect.top), (origin.x, origin.y, 420, 310));
            assert!(same_rect(wrect, crect), "window rect {:?} != container rect {:?}", (wrect.left, wrect.top, wrect.right, wrect.bottom), (crect.left, crect.top, crect.right, crect.bottom));
            assert_eq!((wclient.right, wclient.bottom), (420, 310));

            CHILD_POSITION_CHANGES.store(0, Ordering::SeqCst);
            place(&mut embedded, parent_handle, Some(target));
            pump_messages();
            assert_eq!(CHILD_POSITION_CHANGES.load(Ordering::SeqCst), 0);

            // 2. Container is opaque to hit-testing (HTCLIENT, never HTTRANSPARENT).
            let hit = SendMessageW(embedded.container, WM_NCHITTEST, 0, 0);
            assert_eq!(hit, HTCLIENT as LRESULT);

            // 3. WM_SETCURSOR never bubbles up to parent (winit).
            PARENT_SAW_SETCURSOR.store(false, Ordering::SeqCst);
            let child_cursor_res = SendMessageW(embedded.container, WM_SETCURSOR, embedded.window as WPARAM, HTCLIENT as LPARAM);
            assert_eq!(child_cursor_res, 0, "must return FALSE so child applies its own cursor");
            assert!(!PARENT_SAW_SETCURSOR.load(Ordering::SeqCst), "WM_SETCURSOR leaked to parent");

            let own_cursor_res = SendMessageW(embedded.container, WM_SETCURSOR, embedded.container as WPARAM, HTCLIENT as LPARAM);
            assert_eq!(own_cursor_res, 1, "container handles its own cursor directly");
            assert!(!PARENT_SAW_SETCURSOR.load(Ordering::SeqCst), "WM_SETCURSOR leaked to parent");

            // 4. Self-resize / style-reapplication drift is corrected cleanly on re-place.
            let drifted_style = GetWindowLongPtrW(embedded.window, GWL_STYLE) | WS_CAPTION as isize;
            SetWindowLongPtrW(embedded.window, GWL_STYLE, drifted_style);
            SetWindowPos(embedded.window, null_mut(), 12, 18, 200, 150, SWP_NOZORDER | SWP_NOACTIVATE);
            pump_messages();
            place(&mut embedded, parent_handle, Some(target));
            pump_messages();
            assert_ne!(GetWindowRect(embedded.window, &mut wrect), 0);
            assert!(same_rect(wrect, crect), "drifted window was not snapped back");
            assert_eq!(GetWindowLongPtrW(embedded.window, GWL_STYLE) & WS_CAPTION as isize, 0);

            // 5. Clamping keeps the container inside the parent's client area.
            let mut pr: RECT = zeroed();
            GetClientRect(parent, &mut pr);
            place(&mut embedded, parent_handle, Some(Place { client: [0, 0, pr.right + 50, pr.bottom + 50], screen: None }));
            pump_messages();
            assert_ne!(GetWindowRect(embedded.container, &mut crect), 0);
            assert_eq!((crect.right - crect.left, crect.bottom - crect.top), (pr.right, pr.bottom));

            release(embedded);
            DestroyWindow(child);
            DestroyWindow(parent);
            if !prev_dpi.is_null() {
                SetThreadDpiAwarenessContext(prev_dpi);
            }
        }
    }

    #[test]
    fn mixed_dpi_child_matches_container_physical_rect() {
        unsafe {
            let prev_dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let pclass = register_test_class("AcruxTestDpiParent", Some(DefWindowProcW));
            let cclass = register_test_class("AcruxTestDpiChild", Some(DefWindowProcW));
            let parent = CreateWindowExW(
                0,
                pclass.as_ptr(),
                null(),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                900,
                700,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!parent.is_null());

            // Create a DPI-unaware child window to host inside our Per-Monitor-V2 parent.
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE);
            let child = CreateWindowExW(
                0,
                cclass.as_ptr(),
                null(),
                WS_OVERLAPPEDWINDOW,
                150,
                150,
                320,
                240,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            assert!(!child.is_null());

            let parent_handle = Parent::Win32(parent as isize);
            let mut embedded = embed(parent_handle, id_of(child)).expect("mixed-DPI embed should succeed");
            place(&mut embedded, parent_handle, Some(Place { client: [20, 30, 500, 360], screen: None }));
            pump_messages();

            let mut crect: RECT = zeroed();
            let mut wrect: RECT = zeroed();
            assert_ne!(GetWindowRect(embedded.container, &mut crect), 0);
            assert_ne!(GetWindowRect(embedded.window, &mut wrect), 0);
            assert!(
                same_rect(wrect, crect),
                "mixed-DPI window rect {:?} != container rect {:?}",
                (wrect.left, wrect.top, wrect.right, wrect.bottom),
                (crect.left, crect.top, crect.right, crect.bottom),
            );

            release(embedded);
            DestroyWindow(child);
            DestroyWindow(parent);
            if !prev_dpi.is_null() {
                SetThreadDpiAwarenessContext(prev_dpi);
            }
        }
    }

    #[test]
    fn cross_thread_embed_resizes_accurately() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let (tx, rx) = mpsc::channel::<isize>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let worker = std::thread::spawn(move || unsafe {
            let class = register_test_class("AcruxTestCrossThreadChild", Some(DefWindowProcW));
            let child = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                WS_OVERLAPPEDWINDOW,
                200,
                200,
                320,
                240,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            tx.send(child as isize).unwrap();
            let mut msg: MSG = zeroed();
            while stop_rx.try_recv().is_err() {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            DestroyWindow(child);
        });

        let child = rx.recv().unwrap() as HWND;
        assert!(!child.is_null());

        unsafe {
            let pclass = register_test_class("AcruxTestCrossThreadParent", Some(DefWindowProcW));
            let parent = CreateWindowExW(
                0,
                pclass.as_ptr(),
                null(),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                800,
                600,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!parent.is_null());

            let parent_handle = Parent::Win32(parent as isize);
            let mut embedded = embed(parent_handle, id_of(child)).expect("cross-thread embed");
            place(&mut embedded, parent_handle, Some(Place { client: [30, 40, 480, 320], screen: None }));

            let mut crect: RECT = zeroed();
            let mut wrect: RECT = zeroed();
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                pump_messages();
                GetWindowRect(embedded.container, &mut crect);
                GetWindowRect(embedded.window, &mut wrect);
                if same_rect(wrect, crect) && (crect.right - crect.left, crect.bottom - crect.top) == (480, 320) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "cross-thread child never settled: window={:?} container={:?}",
                    (wrect.left, wrect.top, wrect.right, wrect.bottom),
                    (crect.left, crect.top, crect.right, crect.bottom),
                );
                std::thread::sleep(Duration::from_millis(10));
            }

            // Resize again and confirm the cross-thread child follows 1:1.
            place(&mut embedded, parent_handle, Some(Place { client: [10, 15, 610, 410], screen: None }));
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                pump_messages();
                GetWindowRect(embedded.container, &mut crect);
                GetWindowRect(embedded.window, &mut wrect);
                if same_rect(wrect, crect) && (crect.right - crect.left, crect.bottom - crect.top) == (610, 410) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "cross-thread resize never settled: window={:?} container={:?}",
                    (wrect.left, wrect.top, wrect.right, wrect.bottom),
                    (crect.left, crect.top, crect.right, crect.bottom),
                );
                std::thread::sleep(Duration::from_millis(10));
            }

            release(embedded);
            DestroyWindow(parent);
        }
        let _ = stop_tx.send(());
        worker.join().unwrap();
    }
}
