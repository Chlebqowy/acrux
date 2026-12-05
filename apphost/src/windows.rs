//! Windows: the app's window becomes a frameless child of a container window inside ours.
//!
//! The container is created while the thread allows mixed DPI hosting, so apps of any DPI
//! awareness can go into it. Window titles are read with `InternalGetWindowText`, which sends
//! no message, so a hung app can't hang the UI.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HWND, INVALID_HANDLE_VALUE, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::HiDpi::{DPI_HOSTING_BEHAVIOR_MIXED, SetThreadDpiHostingBehavior};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumWindows, GA_PARENT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
    GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_TOP, InternalGetWindowText, IsIconic,
    IsWindow, IsWindowVisible, IsZoomed, PostMessageW, SW_HIDE, SW_RESTORE, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetParent, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WM_CLOSE, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE,
    WS_EX_DLGMODALFRAME, WS_EX_STATICEDGE, WS_EX_TOOLWINDOW, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP,
    WS_SYSMENU, WS_THICKFRAME,
};

use crate::{Parent, Place, WindowId, WindowInfo};

/// Style bits of a top-level frame, removed while the window is in a tab.
const FRAME: u32 = WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU;
const EX_FRAME: u32 = WS_EX_APPWINDOW | WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE;
/// Shell and UWP frame windows: not ordinary app windows, and UWP frames can't be moved into
/// another window.
const SKIP_CLASSES: [&str; 6] =
    ["ApplicationFrameWindow", "Windows.UI.Core.CoreWindow", "Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

fn hwnd(id: WindowId) -> HWND {
    id as usize as HWND
}

fn id_of(h: HWND) -> WindowId {
    h as usize as WindowId
}

/// An app window inside one of our tabs, and how to give it back.
pub struct Embedded {
    window: HWND,
    container: HWND,
    style: isize,
    ex_style: isize,
    rect: RECT,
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
        let before = SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED);
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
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
            null_mut(),
            null(),
        );
        SetThreadDpiHostingBehavior(before);
        if container.is_null() {
            return Err(format!("Couldn't make the tab's window (error {}).", GetLastError()));
        }
        SetWindowLongPtrW(window, GWL_STYLE, (style & !(FRAME as isize)) | WS_CHILD as isize);
        SetWindowLongPtrW(window, GWL_EXSTYLE, ex_style & !(EX_FRAME as isize));
        SetParent(window, container);
        if GetAncestor(window, GA_PARENT) != container {
            let error = GetLastError();
            SetWindowLongPtrW(window, GWL_STYLE, style);
            SetWindowLongPtrW(window, GWL_EXSTYLE, ex_style);
            refresh_frame(window);
            DestroyWindow(container);
            return Err(format!(
                "Windows wouldn't let Acrux hold this window (error {error}). Apps running as administrator can't be held."
            ));
        }
        refresh_frame(window);
        Ok(Embedded { window, container, style, ex_style, rect })
    }
}

/// Makes Windows redraw the frame after a style change.
unsafe fn refresh_frame(window: HWND) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE;
    // SAFETY: the caller passes a window handle; a stale one just fails.
    unsafe { SetWindowPos(window, null_mut(), 0, 0, 0, 0, flags) };
}

pub fn place(e: &mut Embedded, _parent: Parent, place: Option<Place>) {
    // SAFETY: positions our container and the app's window; stale handles just fail. The app
    // is resized asynchronously, so a hung app can't stall the UI.
    unsafe {
        match place {
            Some(Place { client: [x, y, w, h], .. }) => {
                let (w, h) = (w.max(1), h.max(1));
                SetWindowPos(e.container, HWND_TOP, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS | SWP_SHOWWINDOW;
                SetWindowPos(e.window, null_mut(), 0, 0, w, h, flags);
            }
            None => {
                ShowWindow(e.container, SW_HIDE);
            }
        }
    }
}

pub fn focus(e: &Embedded) {
    // SAFETY: our thread's input is attached to the app's through the parent chain.
    unsafe { SetFocus(e.window) };
}

pub fn unfocus(parent: Parent) {
    if let Parent::Win32(parent) = parent {
        // SAFETY: our own window.
        unsafe { SetFocus(parent as HWND) };
    }
}

pub fn release(e: Embedded) {
    // SAFETY: restores the saved styles and position; the container is ours to destroy.
    unsafe {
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
