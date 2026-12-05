//! Headless keyboard tests for the editor tab's hex mode.

use egui::{Event, FullOutput, Key, Modifiers, OutputCommand, Pos2, RawInput, Rect, pos2};

use acrux::prelude::*;
use acrux::setup;
use acrux::ui::Shell;
use acrux::ui::editor::{EditorMode, EditorPane};

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: pos2(1440.0, 900.0) };

struct Hex {
    ctx: egui::Context,
    app: App,
    shell: Shell,
}

impl Hex {
    /// A demo editor tab in hex mode over bytes `0, 1, 2, ... 255` four times.
    fn new() -> Self {
        let shell = Shell::with_demo(Some("populated".to_owned()));
        let app = setup::build_with(setup::config(), shell.clone());
        let mut hex = Self { ctx: egui::Context::default(), app, shell };
        hex.frame(Vec::new());
        hex.press(Key::F4, Modifiers::NONE);
        hex.with(|pane| {
            pane.hex.load((0..1024).map(|i| i as u8).collect());
            pane.mode = EditorMode::Hex;
            pane.focus_editor = true;
        });
        hex.frame(Vec::new());
        hex.frame(Vec::new());
        hex
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.frame_ui(ui));
        output.textures_delta.clear();
        output
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.frame(Vec::new());
    }

    fn key(&mut self, key: Key) {
        self.press(key, Modifiers::NONE);
    }

    fn text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.to_owned())]);
        self.frame(Vec::new());
    }

    fn with<R>(&self, f: impl FnOnce(&mut EditorPane) -> R) -> R {
        let mut out = None;
        self.shell.with_loaded(|acrux| {
            let ed = acrux.focused_mut().and_then(|t| t.editor_mut()).expect("an editor tab");
            out = Some(f(ed.active_mut()));
        });
        out.expect("Acrux is built")
    }

    fn cursor(&self) -> usize {
        self.with(|pane| pane.hex.cursor)
    }
}

#[test]
fn moves_the_cursor_with_arrows_paging_and_hjkl() {
    let mut hex = Hex::new();
    hex.key(Key::ArrowRight);
    assert_eq!(hex.cursor(), 1);
    hex.key(Key::ArrowDown);
    let cols = hex.cursor() - 1;
    assert!(cols == 8 || cols == 16, "one row down, got {cols}");
    hex.key(Key::ArrowUp);
    hex.key(Key::ArrowLeft);
    assert_eq!(hex.cursor(), 0);

    hex.text("l");
    hex.text("j");
    assert_eq!(hex.cursor(), 1 + cols);
    hex.text("k");
    hex.text("h");
    assert_eq!(hex.cursor(), 0);

    hex.key(Key::End);
    assert_eq!(hex.cursor(), cols - 1);
    hex.key(Key::Home);
    assert_eq!(hex.cursor(), 0);
    hex.key(Key::PageDown);
    let page = hex.cursor();
    assert!(page > cols && page.is_multiple_of(cols), "a page down, got {page}");
    hex.key(Key::PageUp);
    assert_eq!(hex.cursor(), 0);
    hex.press(Key::End, Modifiers::CTRL);
    assert_eq!(hex.cursor(), 1023);
    // The view follows the cursor to the last row.
    let output = hex.frame(Vec::new());
    let last_row = format!("{:06X}", 1023 / cols * cols);
    let shown = output.shapes.iter().any(|s| {
        matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == last_row && s.clip_rect.contains(t.pos))
    });
    assert!(shown, "row {last_row} is scrolled into view");
    hex.press(Key::Home, Modifiers::CTRL);
    assert_eq!(hex.cursor(), 0);
}

#[test]
fn types_hex_and_ascii_then_undoes_redoes_and_saves() {
    let mut hex = Hex::new();
    hex.text("a");
    hex.text("b");
    assert_eq!(hex.with(|p| (p.hex.bytes[0], p.hex.cursor)), (0xAB, 1));

    // Tab switches to the ASCII side, where hjkl and hex letters are just text.
    hex.key(Key::Tab);
    assert!(hex.with(|p| p.hex.focus_ascii));
    hex.text("h");
    hex.text("j");
    assert_eq!(hex.with(|p| (p.hex.bytes[1], p.hex.bytes[2], p.hex.cursor)), (b'h', b'j', 3));

    hex.press(Key::Z, Modifiers::CTRL);
    assert_eq!(hex.with(|p| p.hex.bytes[2]), 2);
    hex.press(Key::Y, Modifiers::CTRL);
    assert_eq!(hex.with(|p| p.hex.bytes[2]), b'j');
    assert!(hex.with(|p| p.is_dirty()));
    hex.press(Key::S, Modifiers::CTRL);
    assert!(!hex.with(|p| p.is_dirty()));

    // Still focused after the shortcuts, and Shift+Tab comes back to the hex side.
    hex.press(Key::Tab, Modifiers::SHIFT);
    assert!(!hex.with(|p| p.hex.focus_ascii));
    hex.key(Key::ArrowLeft);
    assert_eq!(hex.cursor(), 2);
}

#[test]
fn selects_copies_and_deletes_a_range() {
    let mut hex = Hex::new();
    hex.press(Key::ArrowRight, Modifiers::SHIFT);
    hex.text("L");
    assert_eq!(hex.with(|p| p.hex.selection()), 0..=2);
    let output = hex.frame(vec![Event::Copy]);
    assert!(output.platform_output.commands.contains(&OutputCommand::CopyText("00 01 02".to_owned())));

    hex.key(Key::Escape);
    assert_eq!(hex.with(|p| p.hex.selection()), 2..=2);
    // Escape must not take the keyboard away from the grid.
    hex.press(Key::ArrowLeft, Modifiers::SHIFT);
    hex.key(Key::Delete);
    assert_eq!(hex.with(|p| (p.hex.bytes.len(), p.hex.bytes[1], p.hex.cursor)), (1022, 3, 1));

    hex.press(Key::A, Modifiers::CTRL);
    assert_eq!(hex.with(|p| p.hex.selection()), 0..=1021);
}

#[test]
fn line_editing_keys_leave_a_hex_buffer_alone() {
    let mut hex = Hex::new();
    let draft = hex.with(|p| p.draft.clone());
    hex.press(Key::K, Modifiers::CTRL);
    hex.press(Key::ArrowDown, Modifiers::ALT);
    assert_eq!(hex.with(|p| p.draft.clone()), draft);
}

#[test]
fn keys_stay_with_the_panel_that_has_the_app_focus() {
    let mut hex = Hex::new();
    hex.press(Key::B, Modifiers::CTRL | Modifiers::SHIFT);
    hex.key(Key::ArrowDown);
    hex.text("f");
    hex.text("f");
    assert_eq!(hex.with(|p| (p.hex.cursor, p.hex.bytes[0])), (0, 0));
}
