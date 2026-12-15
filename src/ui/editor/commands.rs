//! Micro's command bar (`Ctrl-E`): the commands of micro's `commands.go` that make sense in
//! Acrux, plus hex commands in a hex tab. Any micro action name (`togglecomment`, `selectall`, ...)
//! also works as a command, as it does with micro's `bind`.

use std::path::Path;

use super::config::MicroAction;
use super::hex::{parse_bytes, parse_hex_bytes, parse_offset};
use super::highlight::{find_matches, leaf_name};
use super::{EditorMode, EditorState};

/// Commands of the text editor, for completion and help.
pub const TEXT_COMMANDS: &[&str] = &[
    "save", "quit", "wq", "open", "vsplit", "hsplit", "goto", "find", "findnext", "findprevious", "replace",
    "replaceall", "set", "setlocal", "toggle", "undo", "redo", "reload", "discard", "term", "run", "hex", "help",
];

/// Commands of a hex tab.
pub const HEX_COMMANDS: &[&str] = &[
    "save", "quit", "wq", "open", "vsplit", "hsplit", "goto", "find", "findnext", "findprevious", "insert", "fill",
    "delete", "truncate", "undo", "redo", "reload", "discard", "term", "run", "text", "help",
];

/// Whether an info message is an error (shown red in the info bar).
pub fn is_error(msg: &str) -> bool {
    ["Could not", "Unknown", "Usage", "No match", "Save changes", "Only one", "Not ", "Invalid", "Failed", "No file"]
        .iter()
        .any(|p| msg.starts_with(p))
}

impl EditorState {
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

    pub(super) fn run_micro_command(&mut self, line: &str, ctx: &egui::Context, demo: bool) -> Option<String> {
        let (cmd, rest) = line.trim_start_matches('>').trim_start().split_once(char::is_whitespace).unwrap_or((line, ""));
        let arg = rest.trim();
        let cmd = cmd.trim_start_matches('>').to_ascii_lowercase();
        let hex = self.active().mode == EditorMode::Hex;
        match cmd.as_str() {
            "save" | "w" => {
                if !arg.is_empty() {
                    self.active_mut().open_path = Some(arg.to_owned());
                }
                match self.active_mut().save_file(demo) {
                    Ok(p) => Some(format!("Saved {}", leaf_name(&p))),
                    Err(e) => Some(e),
                }
            }
            "quit" | "q" | "quitall" | "qa" => self.close_active_pane(),
            "discard" if arg.is_empty() => self.active_mut().discard(),
            "wq" => {
                // A pane that couldn't save (or is still saving) stays.
                let res = self.active_mut().save_file(demo);
                if res.is_ok() {
                    self.close_active_pane();
                }
                res.err()
            }
            "open" | "e" => {
                if let Some(reason) = self.active().protected() {
                    return Some(reason);
                }
                if arg.is_empty() {
                    self.pick_and_open_file()
                } else {
                    self.open_file(Path::new(arg), None);
                    self.active().remote.is_none().then(|| format!("Opened {}", leaf_name(arg)))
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
                    return Some(format!("Already in a {} tab", if want_hex { "hex" } else { "text" }));
                }
                let Some(path) = self.active().open_path.clone() else {
                    return Some("No file open".into());
                };
                if self.active().is_dirty() {
                    return Some("Save changes before reopening the file".into());
                }
                self.pending_open = Some((path.into(), want_hex));
                None
            }
            _ if hex => self.run_hex_command(&cmd, arg),
            "goto" => {
                let (line, col) = arg.split_once(':').unwrap_or((arg, ""));
                match line.trim().parse::<usize>() {
                    Ok(n) => {
                        self.active_mut().goto_line(n);
                        if let Ok(c) = col.trim().parse::<usize>() {
                            self.active_mut().active_col = c.max(1);
                        }
                        None
                    }
                    Err(_) => Some("Usage: goto <line>[:col]".into()),
                }
            }
            "find" => {
                if arg.is_empty() {
                    return Some("Usage: find <text>".into());
                }
                let p = self.active_mut();
                p.find_query = arg.to_owned();
                p.find_open = true;
                p.match_idx = 0;
                match find_matches(&p.draft, arg).first() {
                    Some(hit) => {
                        let ln = hit.0;
                        p.goto_line(ln);
                        None
                    }
                    None => Some(format!("No match: {arg}")),
                }
            }
            "findnext" => self.apply_action(MicroAction::FindNext, ctx, demo),
            "findprevious" | "findprev" => self.apply_action(MicroAction::FindPrevious, ctx, demo),
            "set" | "setlocal" => {
                let Some((k, v)) = arg.split_once(char::is_whitespace) else {
                    return Some(format!("Usage: {cmd} <option> <value>"));
                };
                match self.settings.set_option(k.trim(), v.trim()) {
                    Ok(msg) => {
                        if k.eq_ignore_ascii_case("softwrap") {
                            let w = self.settings.softwrap;
                            self.active_mut().wrap = w;
                        }
                        Some(msg)
                    }
                    Err(e) => Some(e),
                }
            }
            "toggle" => match arg.to_ascii_lowercase().as_str() {
                "softwrap" => self.apply_action(MicroAction::ToggleSoftWrap, ctx, demo),
                _ => Some("Usage: toggle softwrap".into()),
            },
            "replace" | "replaceall" => {
                let Some((from, to)) = arg.split_once(char::is_whitespace) else {
                    return Some("Usage: replace <old> <new>".into());
                };
                let n = self.active_mut().replace_all(from.trim(), to.trim());
                Some(format!("Replaced {n} occurrence(s)"))
            }
            other => match MicroAction::parse(other) {
                Some(action) => self.apply_action(action, ctx, demo),
                None => Some(format!("Unknown command: {other}")),
            },
        }
    }

    fn run_hex_command(&mut self, cmd: &str, arg: &str) -> Option<String> {
        let hex = &mut self.active_mut().hex;
        let need = |what: &str| Some(format!("Usage: {what}"));
        match cmd {
            "goto" => match parse_offset(arg, hex.cursor) {
                Some(at) if at < hex.bytes.len() => {
                    hex.goto(at);
                    None
                }
                Some(_) => Some("Invalid offset: past the end of the file".into()),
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
                (!hex.find(&pattern, true)).then(|| "No match".to_owned())
            }
            "findnext" | "findprevious" | "findprev" => {
                (!hex.find_again(cmd == "findnext")).then(|| "No match (use find first)".to_owned())
            }
            "insert" => match parse_hex_bytes(arg) {
                Some(bytes) => {
                    hex.insert(&bytes, false);
                    Some(format!("Inserted {} byte(s)", bytes.len()))
                }
                None => need("insert <hex bytes>"),
            },
            "fill" => {
                let (value, count) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
                let Some(value) = parse_bytes(value, false).first().copied().filter(|_| !value.is_empty()) else {
                    return need("fill <byte> [count]");
                };
                let count = count.trim().parse::<usize>().unwrap_or_else(|_| hex.selection().count());
                hex.overwrite_with(&vec![value; count.max(1)]);
                None
            }
            "delete" => {
                let count = arg.parse::<usize>().unwrap_or_else(|_| hex.selection().count());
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
            "set" | "setlocal" | "toggle" => Some("Not available in a hex tab".into()),
            other => Some(format!("Unknown command: {other}")),
        }
    }
}
