use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::take;
use std::ptr::{NonNull, null_mut};

use objc2_application_services::AXUIElement;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, CFType, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
};

use super::attribute;
use crate::Shortcut;

struct Capture {
    app: CFRetained<AXUIElement>,
    window: CFRetained<AXUIElement>,
    held: [bool; 18],
    pending: Vec<Shortcut>,
    wake: Box<dyn Fn()>,
}

pub(super) struct Shortcuts {
    tap: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
    capture: Box<RefCell<Capture>>,
}

impl Shortcuts {
    pub(super) fn new(pid: i32, window: CFRetained<AXUIElement>, wake: impl Fn() + 'static) -> Option<Self> {
        let run_loop = CFRunLoop::current()?;
        let app = unsafe { AXUIElement::new_application(pid) };
        let _ = unsafe { app.set_messaging_timeout(0.1) };
        let capture = Box::new(RefCell::new(Capture {
            app, window, held: [false; 18], pending: Vec::new(), wake: Box::new(wake),
        }));
        let mask = (1 << CGEventType::KeyDown.0) | (1 << CGEventType::KeyUp.0);
        let tap = unsafe {
            CGEvent::tap_create_for_pid(pid, CGEventTapPlacement::HeadInsertEventTap, CGEventTapOptions::Default,
                mask, Some(keyboard), (&raw const *capture).cast_mut().cast())
        }?;
        let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap), 0) else {
            tap.invalidate();
            return None;
        };
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        Some(Self { tap, source, capture })
    }

    pub(super) fn take(&self) -> Vec<Shortcut> {
        if !CGEvent::tap_is_enabled(&self.tap) {
            self.capture.borrow_mut().held.fill(false);
            CGEvent::tap_enable(&self.tap, true);
        }
        take(&mut self.capture.borrow_mut().pending)
    }
}

impl Drop for Shortcuts {
    fn drop(&mut self) {
        self.source.invalidate();
        self.tap.invalidate();
    }
}

pub(super) fn window_focused(app: &AXUIElement, window: &AXUIElement) -> bool {
    let target: &CFType = window;
    attribute(app, "AXFocusedWindow").is_some_and(|focused| *focused == *target)
}

fn shortcut(key: i64) -> Option<(usize, Shortcut)> {
    let numbers = [18, 19, 20, 21, 23, 22, 26, 28, 83, 84, 85, 86, 87, 88, 89, 91];
    match key {
        49 => Some((16, Shortcut::Tabs)),
        34 => Some((17, Shortcut::Inspector)),
        _ => {
            let index = numbers.iter().position(|&code| code == key)?;
            Some((index, Shortcut::Tab((index % 8 + 1) as u8)))
        }
    }
}

unsafe extern "C-unwind" fn keyboard(
    _proxy: CGEventTapProxy, kind: CGEventType, event: NonNull<CGEvent>, data: *mut c_void,
) -> *mut CGEvent {
    if !matches!(kind, CGEventType::KeyDown | CGEventType::KeyUp) {
        return event.as_ptr();
    }
    let input = Some(unsafe { event.as_ref() });
    let Some((index, shortcut)) = shortcut(CGEvent::integer_value_field(input, CGEventField::KeyboardEventKeycode))
        else { return event.as_ptr() };
    let Ok(mut capture) = (unsafe { &*data.cast::<RefCell<Capture>>() }).try_borrow_mut()
        else { return event.as_ptr() };
    let mods = CGEventFlags::MaskControl | CGEventFlags::MaskShift | CGEventFlags::MaskAlternate | CGEventFlags::MaskCommand;
    let handled = if kind == CGEventType::KeyUp {
        take(&mut capture.held[index])
    } else if CGEvent::flags(input) & mods == CGEventFlags::MaskControl && window_focused(&capture.app, &capture.window) {
        if !capture.held[index] {
            capture.held[index] = true;
            capture.pending.push(shortcut);
            (capture.wake)();
        }
        true
    } else {
        false
    };
    if handled { null_mut() } else { event.as_ptr() }
}
