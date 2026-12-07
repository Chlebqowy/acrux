//! The reserved shortcuts while a docked window is on screen: an event tap on the main run loop
//! (the UI thread) that takes Control+Option+F11/F12 only while that window has the keyboard.
//! The Accessibility permission docking needs covers the tap too.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::take;
use std::ptr::NonNull;

use objc2_application_services::AXUIElement;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy,
    CGEventType,
};

use super::focused;
use crate::InputCapture;

/// The virtual key codes of F11 (fullscreen) and F12 (release).
const KEYCODES: [i64; 2] = [103, 111];

struct State {
    pid: i32,
    window: CFRetained<AXUIElement>,
    tap: CFRetained<CFMachPort>,
    release: bool,
    toggle_fullscreen: bool,
    held: [bool; 2],
    wake: Box<dyn Fn()>,
}

thread_local! {
    static CAPTURE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub(super) struct Capture {
    tap: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
}

impl Capture {
    pub(super) fn new(pid: i32, window: CFRetained<AXUIElement>, wake: impl Fn() + 'static) -> Option<Self> {
        if CAPTURE.with_borrow(Option::is_some) {
            return None;
        }
        let mask = (1u64 << CGEventType::KeyDown.0) | (1u64 << CGEventType::KeyUp.0);
        // SAFETY: the callback matches the tap's signature and ignores the null user data.
        let tap = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                mask,
                Some(keyboard),
                std::ptr::null_mut(),
            )
        }?;
        let source = CFMachPort::new_run_loop_source(None, Some(&tap), 0)?;
        // SAFETY: a constant CoreFoundation provides.
        CFRunLoop::main()?.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        CAPTURE.with_borrow_mut(|state| {
            *state = Some(State {
                pid,
                window,
                tap: tap.clone(),
                release: false,
                toggle_fullscreen: false,
                held: [false; 2],
                wake: Box::new(wake),
            });
        });
        Some(Self { tap, source })
    }

    pub(super) fn poll(&self, active: bool) -> InputCapture {
        CAPTURE.with_borrow_mut(|state| {
            state.as_mut().map_or_else(InputCapture::default, |state| InputCapture {
                ready: true,
                active,
                released: take(&mut state.release),
                toggle_fullscreen: take(&mut state.toggle_fullscreen),
            })
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.tap.invalidate();
        if let Some(run_loop) = CFRunLoop::main() {
            // SAFETY: a constant CoreFoundation provides.
            run_loop.remove_source(Some(&self.source), unsafe { kCFRunLoopCommonModes });
        }
        let _ = CAPTURE.try_with(|state| state.replace(None));
    }
}

/// Whether the event was one of the shortcuts, and is ours to swallow.
fn handle(state: &mut State, kind: CGEventType, event: &CGEvent) -> bool {
    let code = CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode);
    let Some(slot) = KEYCODES.iter().position(|&k| k == code) else { return false };
    if kind == CGEventType::KeyUp {
        return take(&mut state.held[slot]);
    }
    if state.held[slot] {
        return true;
    }
    let flags = CGEvent::flags(Some(event));
    let wanted = CGEventFlags::MaskControl | CGEventFlags::MaskAlternate;
    let others = CGEventFlags::MaskShift | CGEventFlags::MaskCommand;
    if !flags.contains(wanted) || flags.intersects(others) || !focused(state.pid, &state.window) {
        return false;
    }
    state.held[slot] = true;
    if slot == 0 {
        state.toggle_fullscreen = !state.toggle_fullscreen;
    } else {
        state.release = true;
    }
    (state.wake)();
    true
}

unsafe extern "C-unwind" fn keyboard(
    _: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _: *mut c_void,
) -> *mut CGEvent {
    let swallow = CAPTURE.try_with(|state| {
        let Ok(mut state) = state.try_borrow_mut() else { return false };
        let Some(state) = state.as_mut() else { return false };
        // The system switches a slow tap off; switch it back on.
        if kind == CGEventType::TapDisabledByTimeout {
            CGEvent::tap_enable(&state.tap, true);
            return false;
        }
        // SAFETY: the system passes a live event for the length of the call.
        (kind == CGEventType::KeyDown || kind == CGEventType::KeyUp) && handle(state, kind, unsafe { event.as_ref() })
    });
    if swallow == Ok(true) { std::ptr::null_mut() } else { event.as_ptr() }
}
