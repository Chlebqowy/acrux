//! Desktop input for both shell tabs and embedded terminal editors.
use super::{
    Shell, TerminalState,
    prompt::{active_prompt_line, past_prompt_lines},
    wrap,
};
use crate::ui::menus::context::{self, Entry};
use egui::{Key, Modifiers, Pos2, Rect, Response, Ui};
use std::sync::Arc;

pub(super) fn pointer(
    ui: &Ui,
    resp: &Response,
    term: &mut TerminalState,
    host: Rect,
    cell: (f32, f32),
    wrap_slots: &[wrap::RowSlot],
    copy_on_select: bool,
) {
    let (cell_w, cell_h) = cell;
    // Zoom with Ctrl+scroll / pinch while hovering.
    if resp.hovered() || resp.is_pointer_button_down_on() {
        let z = ui.input(|i| i.zoom_delta());
        if (z - 1.0).abs() > 0.01 {
            term.font_size = (term.font_size * z).clamp(8.0, 24.0);
        }
    }

    // Mouse wheel scrollback.
    if resp.hovered() {
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        if dy != 0.0 {
            term.scroll_pixels += dy;
            let lines = (term.scroll_pixels / cell_h).trunc() as isize;
            term.scroll_pixels -= lines as f32 * cell_h;
            term.adjust_scrollback(lines);
        }
    }

    // Mouse drag selection on desktop.
    let cell_at = |pos: Pos2, screen: &vt100::Screen| -> (u16, u16) {
        if !wrap_slots.is_empty() {
            let active = active_prompt_line(screen, true);
            let mut prompts: Vec<(u16, u16)> = past_prompt_lines(screen).collect();
            if let Some(a) = active
                && !prompts.contains(&a)
            {
                prompts.push(a);
            }
            let wrapped = wrap::layout_wrapped(screen, wrap_slots, &prompts, active);
            if let Some(cell) = wrapped.cell_at(pos, cell_w, cell_h) {
                return cell;
            }
        }
        let r = ((pos.y - host.top()) / cell_h)
            .floor()
            .clamp(0.0, f32::from(term.rows.saturating_sub(1))) as u16;
        let c = ((pos.x - host.left()) / cell_w)
            .floor()
            .clamp(0.0, f32::from(term.cols.saturating_sub(1))) as u16;
        (r, c)
    };
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let p = cell_at(pos, term.parser.screen());
        term.selection = Some((p, p));
        term.selecting = true;
    } else if term.selecting
        && resp.dragged_by(egui::PointerButton::Primary)
        && let Some(pos) = resp.interact_pointer_pos()
        && let Some((start, _)) = term.selection
    {
        let p = cell_at(pos, term.parser.screen());
        term.selection = Some((start, p));
    } else if term.selecting && resp.drag_stopped() {
        term.selecting = false;
        if copy_on_select && let Some(text) = term.selected_text() {
            ui.ctx().copy_text(text);
        }
    } else if resp.clicked() {
        term.selection = None;
    }
}

pub(super) fn menu(
    ui: &Ui,
    resp: &Response,
    term: &mut TerminalState,
    running: bool,
) -> Option<String> {
    // Right-click context menu (Copy / Paste / Clear / Restart).
    let has_sel = term.selected_text().is_some();
    let entries = [
        Entry::new("Copy").enabled(has_sel),
        Entry::new("Paste").enabled(running),
        Entry::new("Clear").enabled(running),
        Entry::new("Restart"),
    ];
    let shown = if term.demo { &entries[..3] } else { &entries[..] };
    match context::show(resp, shown).map(|i| shown[i].label) {
        Some("Copy") => {
            if let Some(text) = term.selected_text() {
                ui.ctx().copy_text(text);
                term.selection = None;
            }
        }
        Some("Paste") => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste),
        Some("Clear") => term.send("\x0c"),
        Some("Restart") => {
            let ctx = ui.ctx().clone();
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
            term.restart(wake);
            return Some("Shell restarted".to_owned());
        }
        _ => {}
    }

    None
}

fn paste(text: &str, bracketed: bool) -> String {
    // Embedded escapes must not terminate the paste early.
    let text = text.replace(['\x1b', '\u{9b}'], "").replace("\r\n", "\n");
    if bracketed {
        format!("\x1b[200~{text}\x1b[201~")
    } else {
        text.replace('\n', "\r")
    }
}

pub(super) fn keyboard(ui: &Ui, term: &mut TerminalState, running: bool) {
    let has_sel = term.selected_text().is_some();
    let mut to_send = Vec::new();
    let mut scroll_delta: isize = 0;
    let mut copy_now = false;
    // Bash-like shells at their prompt (full-screen programs read the modifiers).
    let readline = term.editor.is_none()
        && term.shell != Shell::Cmd
        && (term.shell != Shell::Default || !cfg!(windows))
        && !term.parser.screen().alternate_screen();
    ui.input(|i| {
        for ev in &i.events {
            match ev {
                egui::Event::Paste(text) if !text.is_empty() => {
                    to_send.push(paste(text, term.parser.screen().bracketed_paste()));
                }
                egui::Event::Text(text) if !text.is_empty() => {
                    to_send.push(text.clone());
                }
                // egui turns Ctrl+C / Ctrl+X into these, with no key event: without a
                // selection they are the shell's interrupt and ^X.
                egui::Event::Copy => {
                    if has_sel {
                        copy_now = true;
                    } else if i.modifiers.ctrl && !i.modifiers.shift {
                        to_send.push("\x03".to_owned());
                    }
                }
                egui::Event::Cut => to_send.push("\x18".to_owned()),
                egui::Event::Key { key, pressed: true, modifiers, .. } => {
                    if modifiers.ctrl && modifiers.shift && *key == Key::C {
                        copy_now = true;
                        continue;
                    }
                    if modifiers.ctrl && !modifiers.shift && *key == Key::C && has_sel {
                        copy_now = true;
                        continue;
                    }
                    if modifiers.shift && !modifiers.ctrl && !modifiers.alt {
                        match key {
                            Key::PageUp => {
                                scroll_delta += term.rows.saturating_sub(1).max(1) as isize;
                                continue;
                            }
                            Key::PageDown => {
                                scroll_delta -= term.rows.saturating_sub(1).max(1) as isize;
                                continue;
                            }
                            _ => {}
                        }
                    }
                    if modifiers.ctrl
                        && !modifiers.alt
                        && let Some(byte) = ctrl_key_byte(*key)
                    {
                        to_send.push(String::from(byte as char));
                        continue;
                    }
                    let mut mods = *modifiers;
                    if readline && is_arrow(*key) {
                        mods.shift = false;
                        // Only Left/Right have word moves; Up/Down stay history.
                        if matches!(key, Key::ArrowUp | Key::ArrowDown) {
                            mods = Modifiers::NONE;
                        }
                    }
                    if let Some(seq) = special_key_seq(*key, mods) {
                        to_send.push(seq);
                    }
                }
                _ => {}
            }
        }
    });
    if copy_now && let Some(text) = term.selected_text() {
        ui.ctx().copy_text(text);
        term.selection = None;
    }
    if scroll_delta != 0 {
        term.adjust_scrollback(scroll_delta);
    }
    if running {
        for chunk in to_send {
            term.send(&chunk);
        }
    }
}

fn is_arrow(key: Key) -> bool {
    matches!(key, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight)
}

/// The bytes of an editing or navigation key, xterm's way: modified arrows, Home, End and
/// Delete carry the modifiers (word jumps, shell selection).
fn special_key_seq(key: Key, mods: Modifiers) -> Option<String> {
    let code = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let cursor = match key {
        Key::ArrowUp => Some('A'),
        Key::ArrowDown => Some('B'),
        Key::ArrowRight => Some('C'),
        Key::ArrowLeft => Some('D'),
        Key::Home => Some('H'),
        Key::End => Some('F'),
        _ => None,
    };
    if let Some(c) = cursor {
        return Some(if code == 1 { format!("\x1b[{c}") } else { format!("\x1b[1;{code}{c}") });
    }
    let tilde = match key {
        Key::Delete => Some(3),
        Key::PageUp => Some(5),
        Key::PageDown => Some(6),
        _ => None,
    };
    if let Some(n) = tilde {
        return Some(if code == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{code}~") });
    }
    let seq = match key {
        // Delete the word before the cursor.
        Key::Backspace if mods.ctrl => "\x17",
        Key::Backspace if mods.alt => "\x1b\x7f",
        Key::Backspace => "\x7f",
        Key::Tab if mods.shift => "\x1b[Z",
        _ if mods.ctrl || mods.alt => return None,
        // The function keys, as xterm sends them: the app takes none of them from a shell.
        Key::F1 => "\x1bOP",
        Key::F2 => "\x1bOQ",
        Key::F3 => "\x1bOR",
        Key::F4 => "\x1bOS",
        Key::F5 => "\x1b[15~",
        Key::F6 => "\x1b[17~",
        Key::F7 => "\x1b[18~",
        Key::F8 => "\x1b[19~",
        Key::F9 => "\x1b[20~",
        Key::F10 => "\x1b[21~",
        Key::F11 => "\x1b[23~",
        Key::F12 => "\x1b[24~",
        Key::Enter => "\r",
        Key::Tab => "\t",
        Key::Escape => "\x1b",
        _ => return None,
    };
    Some(seq.to_owned())
}

fn ctrl_key_byte(key: Key) -> Option<u8> {
    Some(match key {
        Key::A => 1,
        Key::B => 2,
        Key::C => 3,
        Key::D => 4,
        Key::E => 5,
        Key::F => 6,
        Key::G => 7,
        Key::H => 8,
        Key::J => 10,
        Key::K => 11,
        Key::L => 12,
        Key::M => 13,
        Key::N => 14,
        Key::O => 15,
        Key::P => 16,
        Key::Q => 17,
        Key::R => 18,
        Key::S => 19,
        Key::U => 21,
        Key::W => 23,
        Key::X => 24,
        Key::Y => 25,
        Key::Z => 26,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_respects_application_mode() {
        assert_eq!(super::paste("a\r\nb\n", true), "\x1b[200~a\nb\n\x1b[201~");
        assert_eq!(super::paste("a\r\nb", false), "a\rb");
        assert_eq!(super::paste("\x1b[201~\n", true).matches("\x1b[201~").count(), 1);
    }

    #[test]
    fn editing_keys_send_xterm_sequences() {
        let seq = |k, m| special_key_seq(k, m).unwrap();
        assert_eq!(seq(Key::ArrowLeft, Modifiers::NONE), "\x1b[D");
        assert_eq!(seq(Key::ArrowLeft, Modifiers::CTRL), "\x1b[1;5D");
        assert_eq!(seq(Key::End, Modifiers::SHIFT), "\x1b[1;2F");
        assert_eq!(seq(Key::Delete, Modifiers::CTRL), "\x1b[3;5~");
        assert_eq!(seq(Key::Backspace, Modifiers::CTRL), "\x17");
    }
}
