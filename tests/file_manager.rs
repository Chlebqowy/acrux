//! Headless end-to-end test for the file manager tab and its arrow-key navigation.

use egui::{Event, FullOutput, Key, Modifiers, Pos2, RawInput, Rect, pos2};

use acrux::prelude::*;
use acrux::setup;
use acrux::ui::Shell;

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: pos2(1280.0, 800.0) };

fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) -> FullOutput {
    let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
    let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
    output.textures_delta.clear();
    output
}

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

#[test]
fn open_files_tab_and_navigate_with_arrow_keys() {
    let ctx = egui::Context::default();
    let shell = Shell::with_demo(Some("populated".to_owned()));
    let mut app = setup::build_with(setup::config(), shell.clone());

    // Initial frame builds Acrux.
    frame(&ctx, &mut app, Vec::new());

    // Alt+F opens the Files tab and moves focus to `body`.
    frame(&ctx, &mut app, vec![press(Key::F, Modifiers::ALT)]);
    frame(&ctx, &mut app, Vec::new());

    assert_eq!(app.focus(), Some(Name::from_static("body")));
    let mut is_files = false;
    let mut initial_sel = String::new();
    shell.with_loaded(|acrux| {
        if let Some(fm) = acrux.focused().and_then(|t| t.files()) {
            is_files = true;
            initial_sel = fm.selected_entry().map(|(e, _)| e.name.clone()).unwrap_or_default();
        }
    });
    assert!(is_files, "Alt+F should open and focus a Files tab");
    assert_eq!(initial_sel, "android");

    // ArrowDown moves selection through the directory list (`android` -> `assets` -> ... -> `src`).
    for _ in 0..5 {
        frame(&ctx, &mut app, vec![press(Key::ArrowDown, Modifiers::NONE)]);
    }
    let mut after_down = String::new();
    shell.with_loaded(|acrux| {
        if let Some(fm) = acrux.focused().and_then(|t| t.files()) {
            after_down = fm.selected_entry().map(|(e, _)| e.name.clone()).unwrap_or_default();
        }
    });
    assert_eq!(after_down, "src");

    // ArrowRight enters `src`.
    frame(&ctx, &mut app, vec![press(Key::ArrowRight, Modifiers::NONE)]);
    let mut inside_src = String::new();
    shell.with_loaded(|acrux| {
        if let Some(fm) = acrux.focused().and_then(|t| t.files()) {
            inside_src = fm.path_input.clone();
        }
    });
    assert_eq!(inside_src, "~/projects/acrux/src");

    // ArrowLeft goes back up to `~/projects/acrux` and keeps `src` selected.
    frame(&ctx, &mut app, vec![press(Key::ArrowLeft, Modifiers::NONE)]);
    let mut back_dir = String::new();
    let mut back_sel = String::new();
    shell.with_loaded(|acrux| {
        if let Some(fm) = acrux.focused().and_then(|t| t.files()) {
            back_dir = fm.path_input.clone();
            back_sel = fm.selected_entry().map(|(e, _)| e.name.clone()).unwrap_or_default();
        }
    });
    assert_eq!(back_dir, "~/projects/acrux");
    assert_eq!(back_sel, "src");

    // ArrowUp moves back to `examples`.
    frame(&ctx, &mut app, vec![press(Key::ArrowUp, Modifiers::NONE)]);
    let mut after_up = String::new();
    shell.with_loaded(|acrux| {
        if let Some(fm) = acrux.focused().and_then(|t| t.files()) {
            after_up = fm.selected_entry().map(|(e, _)| e.name.clone()).unwrap_or_default();
        }
    });
    assert_eq!(after_up, "examples");
}

#[test]
fn open_file_manager_folder_in_terminal_with_shortcuts_and_buttons() {
    let ctx = egui::Context::default();
    let shell = Shell::with_demo(Some("populated".to_owned()));
    let mut app = setup::build_with(setup::config(), shell.clone());

    frame(&ctx, &mut app, Vec::new());
    frame(&ctx, &mut app, vec![press(Key::F, Modifiers::ALT)]);
    frame(&ctx, &mut app, Vec::new());

    // Select `src` (index 5) and enter it.
    for _ in 0..5 {
        frame(&ctx, &mut app, vec![press(Key::ArrowDown, Modifiers::NONE)]);
    }
    frame(&ctx, &mut app, vec![press(Key::ArrowRight, Modifiers::NONE)]);

    // `T` opens a new terminal tab in the current directory (`~/projects/acrux/src`).
    frame(&ctx, &mut app, vec![press(Key::T, Modifiers::NONE)]);
    frame(&ctx, &mut app, Vec::new());
    let mut term_cwd = String::new();
    shell.with_loaded(|acrux| {
        if let Some(term) = acrux.focused().and_then(|t| t.terminal()) {
            term_cwd = term.cwd().to_owned();
        }
    });
    assert_eq!(term_cwd, "~/projects/acrux/src");

    // Return to Files with Ctrl+Shift+F, go up so `src` is selected, and press Shift+T.
    let ctrl_shift = Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE };
    frame(&ctx, &mut app, vec![press(Key::F, ctrl_shift)]);
    frame(&ctx, &mut app, Vec::new());
    frame(&ctx, &mut app, vec![press(Key::ArrowLeft, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![press(Key::T, Modifiers::SHIFT)]);
    frame(&ctx, &mut app, Vec::new());
    shell.with_loaded(|acrux| {
        term_cwd = acrux.focused().and_then(|t| t.terminal()).map(|t| t.cwd().to_owned()).unwrap_or_default();
    });
    assert_eq!(term_cwd, "~/projects/acrux/src");

    // Return to Files and press F5 (global New terminal tab): also uses the Files tab's cwd.
    frame(&ctx, &mut app, vec![press(Key::F, ctrl_shift)]);
    frame(&ctx, &mut app, Vec::new());
    frame(&ctx, &mut app, vec![press(Key::F5, Modifiers::NONE)]);
    frame(&ctx, &mut app, Vec::new());
    shell.with_loaded(|acrux| {
        term_cwd = acrux.focused().and_then(|t| t.terminal()).map(|t| t.cwd().to_owned()).unwrap_or_default();
    });
    assert_eq!(term_cwd, "~/projects/acrux");
}
