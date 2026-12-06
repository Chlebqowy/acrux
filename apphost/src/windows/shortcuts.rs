use std::cell::RefCell;
use std::mem::{size_of, take};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GUITHREADINFO, GetGUIThreadInfo, HC_ACTION, HHOOK, IsChild, IsWindowVisible,
    KBDLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::Shortcut;

struct Capture {
    window: HWND,
    held: [bool; 18],
    pending: Vec<Shortcut>,
    wake: Box<dyn Fn()>,
}

thread_local! {
    static CAPTURE: RefCell<Option<Capture>> = const { RefCell::new(None) };
}

pub(super) struct Shortcuts(HHOOK);

impl Shortcuts {
    pub(super) fn new(window: HWND, wake: impl Fn() + 'static) -> Option<Self> {
        CAPTURE.with_borrow_mut(|capture| {
            if capture.is_some() {
                return None;
            }
            let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), GetModuleHandleW(null()), 0) };
            if hook.is_null() {
                return None;
            }
            *capture = Some(Capture { window, held: [false; 18], pending: Vec::new(), wake: Box::new(wake) });
            Some(Self(hook))
        })
    }

    pub(super) fn take(&self) -> Vec<Shortcut> {
        CAPTURE.with_borrow_mut(|capture| capture.as_mut().map_or_else(Vec::new, |capture| take(&mut capture.pending)))
    }
}

impl Drop for Shortcuts {
    fn drop(&mut self) {
        unsafe { UnhookWindowsHookEx(self.0) };
        let _ = CAPTURE.try_with(|capture| capture.replace(None));
    }
}

fn shortcut(key: u32) -> Option<(usize, Shortcut)> {
    match key {
        0x31..=0x38 => Some(((key - 0x31) as usize, Shortcut::Tab((key - 0x30) as u8))),
        0x61..=0x68 => Some(((key - 0x61) as usize + 8, Shortcut::Tab((key - 0x60) as u8))),
        0x20 => Some((16, Shortcut::Tabs)),
        0x49 => Some((17, Shortcut::Inspector)),
        _ => None,
    }
}

unsafe extern "system" fn keyboard(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let key = unsafe { (*(data as *const KBDLLHOOKSTRUCT)).vkCode };
        if let Some((index, shortcut)) = shortcut(key) {
            let handled = CAPTURE.try_with(|capture| {
                let Ok(mut capture) = capture.try_borrow_mut() else { return false };
                let Some(capture) = capture.as_mut() else { return false };
                match message as u32 {
                    WM_KEYUP | WM_SYSKEYUP => take(&mut capture.held[index]),
                    WM_KEYDOWN | WM_SYSKEYDOWN if capture.held[index] => focused(capture.window),
                    WM_KEYDOWN | WM_SYSKEYDOWN if ctrl_only() && focused(capture.window) => {
                        capture.held[index] = true;
                        capture.pending.push(shortcut);
                        (capture.wake)();
                        true
                    }
                    _ => false,
                }
            });
            if matches!(handled, Ok(true)) {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, message, data) }
}

fn ctrl_only() -> bool {
    let down = |key| unsafe { GetAsyncKeyState(i32::from(key)) < 0 };
    down(VK_CONTROL) && ![VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(down)
}

pub(super) fn focused(window: HWND) -> bool {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        IsWindowVisible(window) != 0 && GetGUIThreadInfo(0, &mut info) != 0 &&
            (info.hwndFocus == window || IsChild(window, info.hwndFocus) != 0)
    }
}
