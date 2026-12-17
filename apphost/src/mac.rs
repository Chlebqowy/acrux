//! macOS: no app may hold another app's window, so the window is *docked*: the Accessibility
//! API keeps it on the tab's rectangle (screen points), hides its app with the tab and raises
//! it when the tab comes back. Needs the Accessibility permission (System Settings > Privacy
//! & Security > Accessibility); without it, embedding fails with that hint and the pane opens.

use std::ptr::NonNull;

use objc2_app_kit::{NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use objc2_application_services::{AXError, AXIsProcessTrusted, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType, CGPoint, CGSize};

use crate::{InputCapture, Parent, Place, WindowId, WindowInfo};

#[path = "mac/capture.rs"]
mod capture;

const SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";

/// A docked window, and its frame before it was docked.
pub struct Embedded {
    id: WindowId,
    pid: i32,
    window: CFRetained<AXUIElement>,
    shown: bool,
    frame: Option<[f32; 4]>,
    before: Option<(CGPoint, CGSize)>,
    capture: Option<capture::Capture>,
}

impl Embedded {
    pub fn id(&self) -> WindowId {
        self.id
    }
}

// AXWindows changes order when focus changes. Retain the last listing on the UI
// thread, matching by CFEqual, and never recycle an ID for a different window.
type Listed = (WindowId, i32, CFRetained<AXUIElement>);
thread_local! {
    static LISTED: std::cell::RefCell<Vec<Listed>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn window_id(pid: i32, window: &AXUIElement) -> WindowId {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let target: &CFType = window;
    LISTED.with_borrow(|entries| {
        entries.iter().find_map(|(id, owner, prior)| {
            let previous: &CFType = prior;
            (*owner == pid && previous == target).then_some(*id)
        }).unwrap_or_else(|| NEXT.fetch_add(1, Ordering::Relaxed))
    })
}

fn attribute(element: &AXUIElement, name: &str) -> Option<CFRetained<CFType>> {
    let name = CFString::from_str(name);
    let mut out: *const CFType = std::ptr::null();
    // SAFETY: `out` is a valid place for the result; a copied value is ours to release.
    let error = unsafe { element.copy_attribute_value(&name, NonNull::from(&mut out)) };
    if error != AXError::Success {
        return None;
    }
    // SAFETY: a non-null result of a Copy function is owned (+1).
    NonNull::new(out.cast_mut()).map(|value| unsafe { CFRetained::from_raw(value) })
}

fn string(element: &AXUIElement, name: &str) -> Option<String> {
    attribute(element, name)?.downcast::<CFString>().ok().map(|s| s.to_string())
}

fn set(element: &AXUIElement, name: &str, value: &CFType) -> bool {
    // SAFETY: both are valid CF objects.
    unsafe { element.set_attribute_value(&CFString::from_str(name), value) == AXError::Success }
}

fn perform(element: &AXUIElement, action: &str) {
    // SAFETY: a valid element and action name; failure is ignored.
    unsafe { element.perform_action(&CFString::from_str(action)) };
}

fn value<T: Copy + Default>(element: &AXUIElement, name: &str, kind: AXValueType) -> Option<T> {
    let value = attribute(element, name)?.downcast::<AXValue>().ok()?;
    let mut out = T::default();
    // SAFETY: `kind` matches `T` (CGPoint / CGSize) at every call site.
    unsafe { value.value(kind, NonNull::from(&mut out).cast()) }.then_some(out)
}

fn ax_value<T>(kind: AXValueType, mut v: T) -> Option<CFRetained<AXValue>> {
    // SAFETY: `kind` matches `T` (CGPoint / CGSize) at every call site; the value is copied.
    unsafe { AXValue::new(kind, NonNull::from(&mut v).cast()) }
}

fn windows_of(pid: i32) -> Vec<CFRetained<AXUIElement>> {
    // SAFETY: an element for a pid; a wrong pid only makes later calls fail.
    let app = unsafe { AXUIElement::new_application(pid) };
    let Some(list) = attribute(&app, "AXWindows").and_then(|v| v.downcast::<CFArray>().ok()) else { return Vec::new() };
    // SAFETY: `AXWindows` is an array of AXUIElements.
    let list: &CFArray<AXUIElement> = unsafe { list.cast_unchecked() };
    list.to_vec()
}

fn app(pid: i32) -> Option<objc2::rc::Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
}

fn trusted() -> bool {
    // SAFETY: no arguments.
    unsafe { AXIsProcessTrusted() }
}

/// An app bundle to start with `open`: a `.app` path, or a name in /Applications.
pub fn bundle(program: &str) -> Option<String> {
    let trimmed = program.trim_end_matches('/');
    if trimmed.to_ascii_lowercase().ends_with(".app") {
        return Some(trimmed.to_owned());
    }
    if program.contains('/') {
        return None;
    }
    ["/Applications", "/System/Applications", "/System/Applications/Utilities", "/Applications/Utilities"]
        .iter()
        .map(|dir| format!("{dir}/{program}.app"))
        .find(|path| std::path::Path::new(path).is_dir())
}

pub fn list() -> Vec<WindowInfo> {
    if !trusted() {
        return Vec::new();
    }
    let me = std::process::id() as i32;
    let mut out = Vec::new();
    let mut listed = Vec::new();
    for app in NSWorkspace::sharedWorkspace().runningApplications().to_vec() {
        let pid = app.processIdentifier();
        if pid == me || app.activationPolicy() != NSApplicationActivationPolicy::Regular {
            continue;
        }
        let program = app
            .executableURL()
            .and_then(|url| url.lastPathComponent())
            .map(|name| crate::process::stem(&name.to_string()))
            .or_else(|| app.localizedName().map(|name| name.to_string().to_lowercase()))
            .unwrap_or_default();
        for window in &windows_of(pid) {
            let title = string(window, "AXTitle").unwrap_or_default();
            let standard = string(window, "AXSubrole").is_none_or(|role| role == "AXStandardWindow");
            if standard && !title.trim().is_empty() {
                let id = window_id(pid, window);
                listed.push((id, pid, window.clone()));
                out.push(WindowInfo { id, title, pid: pid as u32, program: program.clone() });
            }
        }
    }
    LISTED.set(listed);
    out
}

pub fn processes() -> Vec<(u32, u32)> {
    Vec::new()
}

pub fn alive(e: &Embedded) -> bool {
    app(e.pid).is_some_and(|a| !a.isTerminated()) && string(&e.window, "AXRole").is_some()
}

pub fn title(e: &Embedded) -> String {
    string(&e.window, "AXTitle").unwrap_or_default()
}

pub fn embed(_parent: Parent, id: WindowId) -> Result<Embedded, String> {
    if !trusted() {
        let _ = std::process::Command::new("open").arg(SETTINGS).spawn();
        return Err("Allow Acrux in System Settings > Privacy & Security > Accessibility, then try again.".to_owned());
    }
    let (_, pid, window) = LISTED.with_borrow(|entries| entries.iter().find(|e| e.0 == id).cloned())
        .filter(|(_, _, w)| string(w, "AXRole").is_some()).ok_or("That window is gone.")?;
    let before = value::<CGPoint>(&window, "AXPosition", AXValueType::CGPoint)
        .zip(value::<CGSize>(&window, "AXSize", AXValueType::CGSize));
    Ok(Embedded { id, pid, window, shown: false, frame: None, before, capture: None })
}

fn frame(window: &AXUIElement, origin: CGPoint, size: CGSize) {
    // Size, position, size again: a window can't grow past the screen edge before it moves.
    for (name, v) in [
        ("AXSize", ax_value(AXValueType::CGSize, size)),
        ("AXPosition", ax_value(AXValueType::CGPoint, origin)),
        ("AXSize", ax_value(AXValueType::CGSize, size)),
    ] {
        if let Some(v) = v {
            set(window, name, &v);
        }
    }
}

pub fn place(e: &mut Embedded, _parent: Parent, place: Option<Place>) {
    if place.is_none() {
        e.capture = None;
    }
    match place.and_then(|p| p.screen) {
        Some(rect) => {
            if !e.shown && let Some(app) = app(e.pid) {
                app.unhide();
            }
            if e.frame != Some(rect) {
                let [x, y, w, h] = rect.map(f64::from);
                frame(&e.window, CGPoint { x, y }, CGSize { width: w, height: h });
                e.frame = Some(rect);
            }
            if !e.shown {
                perform(&e.window, "AXRaise");
                e.shown = true;
            }
        }
        None if e.shown => {
            if let Some(app) = app(e.pid) {
                app.hide();
            }
            e.shown = false;
        }
        None => {}
    }
}

#[allow(deprecated)]
fn activate(app: &NSRunningApplication) {
    app.activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps);
}

pub fn focus(e: &Embedded) {
    if let Some(app) = app(e.pid) {
        activate(&app);
    }
    perform(&e.window, "AXRaise");
}

fn window_focused(app: &AXUIElement, window: &AXUIElement) -> bool {
    let target: &CFType = window;
    attribute(app, "AXFocusedWindow").is_some_and(|focused| *focused == *target)
}

pub fn has_keyboard_focus(e: &Embedded) -> bool {
    e.shown && focused(e.pid, &e.window)
}

/// Whether `window` of the app `pid` has the keyboard.
fn focused(pid: i32, window: &AXUIElement) -> bool {
    if NSWorkspace::sharedWorkspace().frontmostApplication().is_none_or(|app| app.processIdentifier() != pid) {
        return false;
    }
    // SAFETY: an element for a pid; a wrong pid only makes later calls fail.
    let app = unsafe { AXUIElement::new_application(pid) };
    window_focused(&app, window)
}

pub fn capture_input(e: &mut Embedded, parent: Parent, wake: impl Fn() + 'static) -> InputCapture {
    if e.capture.is_none() {
        e.capture = capture::Capture::new(e.pid, e.window.clone(), wake);
    }
    let focus = has_keyboard_focus(e);
    // Without the tap nothing could release it, so it never counts as captured.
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

pub fn unfocus(_parent: Parent) {
    activate(&NSRunningApplication::currentApplication());
}

pub fn release(e: Embedded) {
    if let Some(app) = app(e.pid) {
        app.unhide();
    }
    if let Some((origin, size)) = e.before {
        frame(&e.window, origin, size);
    }
}

pub fn close(e: Embedded) {
    let window = e.window.clone();
    release(e);
    if let Some(button) = attribute(&window, "AXCloseButton").and_then(|b| b.downcast::<AXUIElement>().ok()) {
        perform(&button, "AXPress");
    }
}
