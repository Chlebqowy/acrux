//! Micro's command bar (`Ctrl-E`): the commands of micro's `commands.go` that make sense in
//! Acrux, plus hex commands in a hex tab. Any micro action name (`togglecomment`, `selectall`, ...)
//! also works as a command, as it does with micro's `bind`.

use std::path::Path;

use super::config::MicroAction;
use super::hex::{MAX_HEX_BYTES, parse_bytes, parse_hex_bytes, parse_offset};
use super::highlight::leaf_name;
use super::{EditorMode, EditorState, Message, SaveOutcome};

/// Commands of the text editor, for completion and help.
pub const TEXT_COMMANDS: &[&str] = &[
    "save", "quit", "wq", "open", "diff", "vsplit", "hsplit", "goto", "find", "findnext", "findprevious", "replace",
    "replaceall", "set", "setlocal", "toggle", "undo", "redo", "reload", "discard", "term", "run", "hex", "help",
];

/// Commands of a hex tab.
pub const HEX_COMMANDS: &[&str] = &[
    "save", "quit", "wq", "open", "diff", "vsplit", "hsplit", "goto", "find", "findnext", "findprevious", "insert", "fill",
    "delete", "truncate", "undo", "redo", "reload", "discard", "term", "run", "text", "help",
];

impl EditorState {
    pub(super) fn save_command(&mut self, path: Option<&str>, demo: bool, close: bool) -> Option<Message> {
        if let Some(destination) = path
            && self.destination_in_use(destination)
        {
            return Some(Message::Error(format!("Already open in another document: {destination}")));
        }
        match self.active_mut().save_as(path, demo, close) {
            Ok(SaveOutcome::Saved(_)) if close => self.close_active_pane().map(Message::Error),
            Ok(SaveOutcome::Saved(path)) => Some(Message::Info(format!("Saved {}", leaf_name(&path)))),
            Ok(SaveOutcome::Pending(status)) => Some(Message::Info(status)),
            Err(error) => Some(Message::Error(error)),
        }
    }

    pub(super) fn open_feedback(&self, verb: &str, path: &str) -> Option<Message> {
        if let Some(error) = &self.active().file_error {
            return Some(Message::Error(error.clone()));
        }
        self.active().remote.is_none().then(|| Message::Info(format!("{verb} {}", leaf_name(path))))
    }

    fn command_names(&self) -> &'static [&'static str] {
        if self.hex_tab { HEX_COMMANDS } else { TEXT_COMMANDS }
    }

    /// Tab completion of the command word in `input`: the longest prefix shared by all matches.
    pub fn complete_command(&self, input: &str) -> Option<String> {
        if input.contains(char::is_whitespace) {
            return None;
        }
        let names: Vec<&str> = self.command_names().iter().copied().filter(|n| n.starts_with(input)).collect();
        let first = *names.first()?;
        let mut common = first.len();
        for n in &names {
            common = common.min(first.bytes().zip(n.bytes()).take_while(|(a, b)| a == b).count());
        }
        Some(if names.len() == 1 { format!("{first} ") } else { first[..common].to_owned() })
    }

    pub(super) fn run_micro_command(&mut self, line: &str, ctx: &egui::Context, demo: bool) -> Option<Message> {
        let (cmd, rest) = line.trim_start_matches('>').trim_start().split_once(char::is_whitespace).unwrap_or((line, ""));
        let arg = rest.trim();
        let cmd = cmd.trim_start_matches('>').to_ascii_lowercase();
        let hex = self.active().mode == EditorMode::Hex;
        match cmd.as_str() {
            "save" | "w" => self.save_command((!arg.is_empty()).then_some(arg), demo, false),
            "quit" | "q" | "quitall" | "qa" => self.close_active_pane().map(Message::Error),
            "discard" if arg.is_empty() => self.active_mut().discard(),
            "wq" => self.save_command(None, demo, true),
            "open" | "e" => {
                if let Some(reason) = self.active().protected() {
                    return Some(Message::Error(reason));
                }
                if arg.is_empty() {
                    self.pick_and_open_file()
                } else {
                    self.open_file(Path::new(arg), None);
                    self.open_feedback("Opened", arg)
                }
            }
            "vsplit" | "hsplit" => {
                let path = (!arg.is_empty()).then(|| Path::new(arg));
                self.split_pane(cmd == "vsplit", path);
                None
            }
            "reload" => self.apply_action(MicroAction::Reload, ctx, demo),
            "undo" => self.apply_action(MicroAction::Undo, ctx, demo),
            "redo" => self.apply_action(MicroAction::Redo, ctx, demo),
            "help" => {
                self.help_open = !self.help_open;
                None
            }
            // micro's `term` / `run`: the shell bar (`$`), or run `<command>` at once.
            "term" | "terminal" | "run" | "shell" => {
                if arg.is_empty() {
                    self.cmd_bar = Some(super::CommandBar {
                        kind: super::BarKind::Shell,
                        input: String::new(),
                        focus_requested: true,
                        hist: None,
                    });
                    return None;
                }
                self.run_bar_command(super::BarKind::Shell, arg, ctx, demo)
            }
            "hex" | "text" => {
                let want_hex = cmd == "hex";
                if self.hex_tab == want_hex {
                    return Some(Message::Info(format!("Already in a {} tab", if want_hex { "hex" } else { "text" })));
                }
                let Some(path) = self.active().open_path.clone() else {
                    return Some(Message::Error("No file open".into()));
                };
                if self.active().is_dirty() {
                    return Some(Message::Error("Save changes before reopening the file".into()));
                }
                self.pending_open = Some((path.into(), want_hex));
                None
            }
            "diff" => {
                if self.hex_tab {
                    return Some(Message::Error("Diff mode is only available in text tabs (use > text)".into()));
                }
                self.active_mut().switch_text_mode(EditorMode::Diff);
                match arg.to_ascii_lowercase().as_str() {
                    "" => None,
                    "head" => {
                        self.active_mut().diff.source = super::diff::DiffSource::Auto;
                        None
                    }
                    "saved" | "disk" => {
                        self.active_mut().diff.source = super::diff::DiffSource::Saved;
                        None
                    }
                    _ => self.compare_file(arg),
                }
            }
            _ if self.active().unreadable && matches!(cmd.as_str(), "replace" | "replaceall" | "insert" | "fill" | "delete" | "truncate") => {
                Some(Message::Error("File unavailable for editing".into()))
            }
            _ if hex => self.run_hex_command(&cmd, arg),
            "goto" => {
                let (line, col) = arg.split_once(':').unwrap_or((arg, ""));
                match line.trim().parse::<usize>() {
                    Ok(n) => {
                        self.active_mut().goto_position(n, col.trim().parse().unwrap_or(1));
                        None
                    }
                    Err(_) => Some(Message::Error("Usage: goto <line>[:col]".into())),
                }
            }
            "find" => {
                if arg.is_empty() {
                    return Some(Message::Error("Usage: find <text>".into()));
                }
                let p = self.active_mut();
                p.find_query = arg.to_owned();
                p.find_open = true;
                (!p.find_first()).then(|| Message::Error(format!("No match: {arg}")))
            }
            "findnext" => self.apply_action(MicroAction::FindNext, ctx, demo),
            "findprevious" | "findprev" => self.apply_action(MicroAction::FindPrevious, ctx, demo),
            "set" | "setlocal" => {
                let Some((k, v)) = arg.split_once(char::is_whitespace) else {
                    return Some(Message::Error(format!("Usage: {cmd} <option> <value>")));
                };
                match self.settings.set_option(k.trim(), v.trim()) {
                    Ok(msg) => {
                        if k.eq_ignore_ascii_case("softwrap") {
                            let w = self.settings.softwrap;
                            self.active_mut().wrap = w;
                        }
                        Some(Message::Info(msg))
                    }
                    Err(e) => Some(Message::Error(e)),
                }
            }
            "toggle" => match arg.to_ascii_lowercase().as_str() {
                "softwrap" => self.apply_action(MicroAction::ToggleSoftWrap, ctx, demo),
                _ => Some(Message::Error("Usage: toggle softwrap".into())),
            },
            "replace" | "replaceall" => {
                let Some((from, to)) = arg.split_once(char::is_whitespace) else {
                    return Some(Message::Error("Usage: replace <old> <new>".into()));
                };
                let n = self.active_mut().replace_all(from.trim(), to.trim());
                Some(Message::Info(format!("Replaced {n} occurrence(s)")))
            }
            other => match MicroAction::parse(other) {
                Some(action) => self.apply_action(action, ctx, demo),
                None => Some(Message::Error(format!("Unknown command: {other}"))),
            },
        }
    }

    fn run_hex_command(&mut self, cmd: &str, arg: &str) -> Option<Message> {
        let hex = &mut self.active_mut().hex;
        let need = |what: &str| Some(Message::Error(format!("Usage: {what}")));
        match cmd {
            "goto" => match parse_offset(arg, hex.cursor) {
                Some(at) if at < hex.bytes.len() => {
                    hex.goto(at);
                    None
                }
                Some(_) => Some(Message::Error("Invalid offset: past the end of the file".into())),
                None => need("goto <offset>  (255, 0xFF, +16, -16)"),
            },
            "find" => {
                if arg.is_empty() {
                    return need("find <hex bytes | \"text\">");
                }
                let pattern = match arg.strip_prefix('"').and_then(|a| a.strip_suffix('"')) {
                    Some(text) => text.bytes().collect(),
                    None => parse_hex_bytes(arg).unwrap_or_else(|| arg.bytes().collect()),
                };
                (!hex.find(&pattern, true)).then(|| Message::Error("No match".to_owned()))
            }
            "findnext" | "findprevious" | "findprev" => {
                (!hex.find_again(cmd == "findnext")).then(|| Message::Error("No match (use find first)".to_owned()))
            }
            "insert" => match parse_hex_bytes(arg) {
                Some(bytes) if bytes.len() > MAX_HEX_BYTES.saturating_sub(hex.bytes.len()) => {
                    Some(Message::Error("Insert exceeds the hex file size limit".into()))
                }
                Some(bytes) => {
                    hex.insert(&bytes, false);
                    Some(Message::Info(format!("Inserted {} byte(s)", bytes.len())))
                }
                None => need("insert <hex bytes>"),
            },
            "fill" => {
                let (value, count) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
                let Some(value) = parse_bytes(value, false).first().copied().filter(|_| !value.is_empty()) else {
                    return need("fill <byte> [count]");
                };
                let count = if count.trim().is_empty() {
                    hex.selection().count()
                } else {
                    let Ok(count) = count.trim().parse::<usize>() else { return need("fill <byte> [count]") };
                    count
                };
                if count == 0 || count > MAX_HEX_BYTES.saturating_sub(hex.cursor) {
                    return Some(Message::Error("Fill count is outside the hex file size limit".into()));
                }
                hex.overwrite_with(&vec![value; count]);
                None
            }
            "delete" => {
                let count = if arg.is_empty() {
                    hex.selection().count()
                } else {
                    let Ok(count) = arg.parse::<usize>() else { return need("delete [count]") };
                    count
                };
                hex.delete_count(count);
                None
            }
            "truncate" => match parse_offset(arg, 0) {
                Some(len) if len <= super::hex::MAX_HEX_BYTES => {
                    hex.truncate(len);
                    None
                }
                _ => need("truncate <length>"),
            },
            "set" | "setlocal" | "toggle" => Some(Message::Error("Not available in a hex tab".into())),
            other => Some(Message::Error(format!("Unknown command: {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_hex_counts_do_not_allocate_or_wrap() {
        let mut ed = EditorState::new_hex();
        ed.active_mut().hex.load(vec![1, 2]);
        ed.active_mut().hex.goto(1);
        for count in [MAX_HEX_BYTES, usize::MAX] {
            assert!(matches!(ed.run_hex_command("fill", &format!("ff {count}")), Some(Message::Error(_))));
        }
        assert!(matches!(ed.run_hex_command("delete", "invalid"), Some(Message::Error(_))));
        assert_eq!(ed.active().hex.bytes, [1, 2]);
        ed.run_hex_command("delete", &usize::MAX.to_string());
        assert_eq!(ed.active().hex.bytes, [1]);
    }
}
