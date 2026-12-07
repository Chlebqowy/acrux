//! X11 check of app-tab capture, run under any X server with `xterm` and `xdotool`:
//! hosts an xterm, presses the reserved shortcuts and prints what the capture saw.

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
fn main() {
    use std::process::Command;
    use std::time::{Duration, Instant};

    use apphost::{Hosted, InputCapture, Launch, Parent, Place, Status};
    use x11rb::COPY_DEPTH_FROM_PARENT;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, WindowClass};

    let (conn, screen) = x11rb::connect(None).expect("an X server");
    let root = conn.setup().roots[screen].root;
    let window = conn.generate_id().unwrap();
    let aux = CreateWindowAux::new();
    conn.create_window(COPY_DEPTH_FROM_PARENT, window, root, 0, 0, 800, 600, 0, WindowClass::INPUT_OUTPUT, 0, &aux).unwrap();
    conn.map_window(window).unwrap();
    conn.flush().unwrap();

    let parent = Parent::X11(window);
    let place = Place { client: [0, 0, 640, 480], screen: None };
    let mut app = Hosted::launch(parent, &Launch::parse("xterm").unwrap()).expect("xterm starts");
    let started = Instant::now();
    while *app.status() != Status::Shown {
        assert!(started.elapsed() < Duration::from_secs(10), "no xterm window: {:?}", app.status());
        app.update(parent, Some(place));
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(300));
    app.update(parent, Some(place));

    let wait = || std::thread::sleep(Duration::from_millis(200));
    let press = |chord: &str| {
        assert!(Command::new("xdotool").args(["key", chord]).status().expect("xdotool").success());
        wait();
    };
    let capture = |app: &mut Hosted| -> InputCapture { app.capture_input(parent, || {}) };
    let check = |name: &str, got: InputCapture, active: bool, released: bool, toggle: bool| {
        let want = InputCapture { ready: true, active, released, toggle_fullscreen: toggle };
        println!("{}: {name}: {got:?}", if got == want { "ok" } else { "FAIL" });
        assert_eq!(got, want);
    };

    app.focus();
    wait();
    check("focused", capture(&mut app), true, false, false);
    press("ctrl+alt+shift+F11");
    check("fullscreen chord", capture(&mut app), true, false, true);
    press("ctrl+alt+shift+F12");
    check("release chord", capture(&mut app), true, true, false);
    wait();
    assert!(!app.has_keyboard_focus(), "released");
    check("after release", capture(&mut app), false, false, false);
    app.focus();
    wait();
    check("focused again", capture(&mut app), true, false, false);
    app.update(parent, None);
    app.update(parent, Some(place));
    app.focus();
    wait();
    check("hidden and shown", capture(&mut app), true, false, false);
    press("ctrl+alt+shift+F11");
    check("grabs taken again", capture(&mut app), true, false, true);
}

#[cfg(not(all(unix, not(target_os = "macos"), not(target_os = "android"))))]
fn main() {
    println!("X11 only.");
}
