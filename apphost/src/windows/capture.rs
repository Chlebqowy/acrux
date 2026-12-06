use std::cell::RefCell;
use std::mem::{size_of, take};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_F11, VK_F12, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, ClipCursor, GUITHREADINFO, GetClipCursor, GetGUIThreadInfo, GetSystemMetrics,
    GetWindowRect, HC_ACTION, HHOOK, IsChild, IsWindowVisible, KBDLLHOOKSTRUCT, KillTimer,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

use super::same_rect;
use crate::InputCapture;

const FOCUS_TIMER: usize = 1;
const FOCUS_INTERVAL_MS: u32 = 32;

struct State {
    window: HWND,
    clip: Option<RECT>,
    active: bool,
    release: bool,
    suspended: bool,
    toggle_fullscreen: bool,
    held_shortcuts: [bool; 2],
    wake: Box<dyn Fn()>,
}

impl State {
    fn refresh(&mut self) {
        let focused = focused(self.window);
        if !focused {
            self.suspended = false;
        }
        let was_active = self.active;
        if focused && !self.suspended && !self.release {
            self.active = self.confine();
        } else {
            self.unclip();
        }
        if was_active != self.active {
            (self.wake)();
        }
    }

    fn confine(&mut self) -> bool {
        unsafe {
            let mut bounds = RECT::default();
            let mut current = RECT::default();
            if GetWindowRect(self.window, &mut bounds) == 0 || GetClipCursor(&mut current) == 0 {
                self.unclip();
                return false;
            }
            let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let desktop = RECT {
                left,
                top,
                right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN),
                bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN),
            };
            bounds.left = bounds.left.max(desktop.left);
            bounds.top = bounds.top.max(desktop.top);
            bounds.right = bounds.right.min(desktop.right);
            bounds.bottom = bounds.bottom.min(desktop.bottom);
            if bounds.left >= bounds.right || bounds.top >= bounds.bottom {
                self.unclip();
                return false;
            }
            let own_clip = self.clip.is_some_and(|clip| same_rect(current, clip));
            if !own_clip && !same_rect(current, desktop) {
                // A game can install its own clip as part of relative mouse mode.
                self.clip = None;
                return true;
            }
            if own_clip && same_rect(current, bounds) {
                return true;
            }
            if ClipCursor(&bounds) != 0 {
                self.clip = Some(bounds);
                return true;
            }
            self.unclip();
            false
        }
    }

    fn unclip(&mut self) {
        self.active = false;
        if let Some(clip) = self.clip.take() {
            let mut current = RECT::default();
            unsafe {
                if GetClipCursor(&mut current) != 0 && same_rect(clip, current) {
                    ClipCursor(null());
                }
            }
        }
    }
}

thread_local! {
    static CAPTURE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub(super) struct Capture {
    keyboard: HHOOK,
    window: HWND,
}

impl Capture {
    pub(super) fn new(window: HWND, wake: impl Fn() + 'static) -> Option<Self> {
        if CAPTURE.with_borrow(Option::is_some) {
            return None;
        }
        let keyboard = unsafe {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), GetModuleHandleW(null()), 0)
        };
        if keyboard.is_null() {
            return None;
        }
        // Some hosted windows do not emit accessibility focus events. Track native focus
        // from the container's message queue without driving egui's frame loop.
        if unsafe { SetTimer(window, FOCUS_TIMER, FOCUS_INTERVAL_MS, Some(check_focus)) } == 0 {
            unsafe { UnhookWindowsHookEx(keyboard) };
            return None;
        }
        CAPTURE.with_borrow_mut(|state| {
            *state = Some(State {
                window,
                clip: None,
                active: false,
                release: false,
                suspended: false,
                toggle_fullscreen: false,
                held_shortcuts: [false; 2],
                wake: Box::new(wake),
            });
        });
        Some(Self { keyboard, window })
    }

    pub(super) fn poll(&self) -> InputCapture {
        with_state(|state| {
            state.refresh();
            InputCapture {
                ready: true,
                active: state.active,
                released: take(&mut state.release),
                toggle_fullscreen: take(&mut state.toggle_fullscreen),
            }
        })
        .unwrap_or_default()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        with_state(State::unclip);
        unsafe {
            KillTimer(self.window, FOCUS_TIMER);
            UnhookWindowsHookEx(self.keyboard);
        }
        let _ = CAPTURE.try_with(|state| state.replace(None));
    }
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    CAPTURE.try_with(|state| state.try_borrow_mut().ok()?.as_mut().map(f)).ok().flatten()
}

pub(super) fn refresh_focus() {
    with_state(State::refresh);
}

unsafe extern "system" fn check_focus(window: HWND, _: u32, _: usize, _: u32) {
    with_state(|state| {
        if state.window == window && (state.suspended || focused(window) != state.active) {
            state.refresh();
        }
    });
}

unsafe extern "system" fn keyboard(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let key = unsafe { (*(data as *const KBDLLHOOKSTRUCT)).vkCode };
        if let Some(slot) = [VK_F11, VK_F12].iter().position(|&shortcut| u32::from(shortcut) == key)
            && with_state(|state| match message as u32 {
                WM_KEYUP | WM_SYSKEYUP => take(&mut state.held_shortcuts[slot]),
                WM_KEYDOWN | WM_SYSKEYDOWN if state.held_shortcuts[slot] => true,
                WM_KEYDOWN | WM_SYSKEYDOWN
                    if (slot == 0 || state.active)
                        && shortcut_modifiers()
                        && focused(state.window) =>
                {
                    state.held_shortcuts[slot] = true;
                    if slot == 0 {
                        state.toggle_fullscreen = !state.toggle_fullscreen;
                    } else {
                        state.release = true;
                        state.suspended = true;
                        state.unclip();
                    }
                    (state.wake)();
                    true
                }
                _ => false,
            }) == Some(true)
        {
            return 1;
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, message, data) }
}

fn shortcut_modifiers() -> bool {
    let down = |key| unsafe { GetAsyncKeyState(i32::from(key)) < 0 };
    down(VK_CONTROL) && down(VK_MENU) && ![VK_SHIFT, VK_LWIN, VK_RWIN].into_iter().any(down)
}

pub(super) fn focused(window: HWND) -> bool {
    let mut info =
        GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        IsWindowVisible(window) != 0
            && GetGUIThreadInfo(0, &mut info) != 0
            && (info.hwndFocus == window || IsChild(window, info.hwndFocus) != 0)
    }
}
