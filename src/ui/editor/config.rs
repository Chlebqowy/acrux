//! Micro-compatible editor settings (`settings.json`) and keybindings (`bindings.json`).
//!
//! Defaults mirror the user's current `~/.config/micro/settings.json` and `bindings.json`, and
//! [`MicroSettings::load`] / [`MicroBindings::load`] overlay the live files from
//! `$MICRO_CONFIG_HOME` or `~/.config/micro` (falling back to `~/.config/acrux-ai/`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use egui::{Key, Modifiers};
use serde_json::Value;

/// Per-filetype overrides from `"ft:<lang>": { ... }` blocks in `settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FtSettings {
    pub tabsize: Option<usize>,
    pub tabstospaces: Option<bool>,
    pub showchars: Option<String>,
    pub softwrap: Option<bool>,
}

/// Subset of micro's `settings.json` honoured by Acrux's editor tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicroSettings {
    pub tabsize: usize,
    pub tabstospaces: bool,
    pub autoindent: bool,
    pub softwrap: bool,
    pub colorscheme: String,
    pub basename: bool,
    pub diffgutter: bool,
    pub matchbracestyle: String,
    pub multiopen: String,
    pub showchars: String,
    pub ruler: bool,
    pub statusformatl: String,
    pub statusformatr: String,
    pub ft_overrides: BTreeMap<String, FtSettings>,
}

impl Default for MicroSettings {
    fn default() -> Self {
        let mut ft_overrides = BTreeMap::new();
        ft_overrides.insert(
            "python".to_owned(),
            FtSettings {
                tabsize: Some(4),
                showchars: Some("tab".to_owned()),
                ..FtSettings::default()
            },
        );
        Self {
            tabsize: 4,
            tabstospaces: false,
            autoindent: true,
            softwrap: false,
            colorscheme: "chlebqowy".to_owned(),
            basename: true,
            diffgutter: true,
            matchbracestyle: "highlight".to_owned(),
            multiopen: "vsplit".to_owned(),
            showchars: String::new(),
            ruler: true,
            statusformatl: " $(filename) >> L$(line) C$(col) ❱❱❱".to_owned(),
            statusformatr: "❰$(modified) $(opt:filetype) ".to_owned(),
            ft_overrides,
        }
    }
}

impl MicroSettings {
    /// Loads from `$MICRO_CONFIG_HOME/settings.json`, `~/.config/micro/settings.json`, or
    /// `~/.config/acrux-ai/settings.json`, overlaying onto [`Self::default`].
    pub fn load() -> Self {
        let mut settings = Self::default();
        for path in candidate_paths("settings.json") {
            if let Ok(text) = std::fs::read_to_string(&path)
                && let Ok(parsed) = Self::parse_overlay(&settings, &text)
            {
                settings = parsed;
                break;
            }
        }
        settings
    }

    /// Parses a JSONC `settings.json` string on top of `base`.
    pub fn parse_overlay(base: &Self, raw: &str) -> Result<Self, String> {
        let cleaned = strip_jsonc(raw);
        let root: Value = serde_json::from_str(&cleaned).map_err(|e| format!("settings.json: {e}"))?;
        let Some(map) = root.as_object() else {
            return Err("settings.json: top level must be a JSON object".into());
        };
        let mut out = base.clone();
        if let Some(v) = map.get("tabsize").and_then(Value::as_u64) {
            out.tabsize = (v as usize).clamp(1, 16);
        }
        if let Some(v) = map.get("tabstospaces").and_then(Value::as_bool) {
            out.tabstospaces = v;
        }
        if let Some(v) = map.get("autoindent").and_then(Value::as_bool) {
            out.autoindent = v;
        }
        if let Some(v) = map.get("softwrap").and_then(Value::as_bool) {
            out.softwrap = v;
        }
        if let Some(v) = map.get("colorscheme").and_then(Value::as_str) {
            out.colorscheme = v.to_owned();
        }
        if let Some(v) = map.get("basename").and_then(Value::as_bool) {
            out.basename = v;
        }
        if let Some(v) = map.get("diffgutter").and_then(Value::as_bool) {
            out.diffgutter = v;
        }
        if let Some(v) = map.get("matchbracestyle").and_then(Value::as_str) {
            out.matchbracestyle = v.to_owned();
        }
        if let Some(v) = map.get("multiopen").and_then(Value::as_str) {
            out.multiopen = v.to_owned();
        }
        if let Some(v) = map.get("showchars").and_then(Value::as_str) {
            out.showchars = v.to_owned();
        }
        if let Some(v) = map.get("ruler").and_then(Value::as_bool) {
            out.ruler = v;
        }
        if let Some(v) = map.get("statusformatl").and_then(Value::as_str) {
            out.statusformatl = v.to_owned();
        }
        if let Some(v) = map.get("statusformatr").and_then(Value::as_str) {
            out.statusformatr = v.to_owned();
        }
        for (k, v) in map {
            if let Some(ft) = k.strip_prefix("ft:")
                && let Some(obj) = v.as_object()
            {
                let entry = out.ft_overrides.entry(ft.to_ascii_lowercase()).or_default();
                if let Some(ts) = obj.get("tabsize").and_then(Value::as_u64) {
                    entry.tabsize = Some((ts as usize).clamp(1, 16));
                }
                if let Some(tts) = obj.get("tabstospaces").and_then(Value::as_bool) {
                    entry.tabstospaces = Some(tts);
                }
                if let Some(sc) = obj.get("showchars").and_then(Value::as_str) {
                    entry.showchars = Some(sc.to_owned());
                }
                if let Some(sw) = obj.get("softwrap").and_then(Value::as_bool) {
                    entry.softwrap = Some(sw);
                }
            }
        }
        Ok(out)
    }

    /// Effective tab width for `filetype` (case-insensitive, e.g. `"Python"` → `"python"`).
    pub fn tabsize_for(&self, filetype: &str) -> usize {
        self.ft_overrides
            .get(&filetype.to_ascii_lowercase())
            .and_then(|ft| ft.tabsize)
            .unwrap_or(self.tabsize)
            .clamp(1, 16)
    }

    /// Whether tabs should be drawn visibly for `filetype` (`showchars` contains `"tab"`).
    pub fn show_tabs_for(&self, filetype: &str) -> bool {
        let chars = self
            .ft_overrides
            .get(&filetype.to_ascii_lowercase())
            .and_then(|ft| ft.showchars.as_deref())
            .unwrap_or(self.showchars.as_str());
        chars.split(',').any(|part| {
            let p = part.trim();
            p == "tab" || p.starts_with("tab=")
        })
    }

    /// Whether matching brackets should be highlighted in the buffer (`matchbracestyle == "highlight"`).
    pub fn highlight_matching_brace(&self) -> bool {
        self.matchbracestyle.eq_ignore_ascii_case("highlight")
    }

    /// Indentation string for one indent level for `filetype`.
    pub fn indent_unit(&self, filetype: &str) -> String {
        let use_spaces = self
            .ft_overrides
            .get(&filetype.to_ascii_lowercase())
            .and_then(|ft| ft.tabstospaces)
            .unwrap_or(self.tabstospaces);
        if use_spaces {
            " ".repeat(self.tabsize_for(filetype))
        } else {
            "\t".to_owned()
        }
    }

    /// Expands a micro `statusformatl` / `statusformatr` template.
    pub fn format_status(
        &self,
        template: &str,
        filename: &str,
        line: usize,
        col: usize,
        dirty: bool,
        filetype: &str,
    ) -> String {
        template
            .replace("$(filename)", filename)
            .replace("$(line)", &line.to_string())
            .replace("$(col)", &col.to_string())
            .replace("$(modified)", if dirty { "+" } else { "" })
            .replace("$(opt:filetype)", filetype)
            .replace("$(opt:tabsize)", &self.tabsize_for(filetype).to_string())
    }

    /// Sets one option at runtime (from `> set <name> <value>` in the command bar).
    pub fn set_option(&mut self, key: &str, value: &str) -> Result<String, String> {
        let parse_bool = |v: &str| match v.to_ascii_lowercase().as_str() {
            "true" | "on" | "1" => Ok(true),
            "false" | "off" | "0" => Ok(false),
            _ => Err(format!("Expected true or false for {key}")),
        };
        match key.to_ascii_lowercase().as_str() {
            "tabsize" => {
                let n: usize = value.parse().map_err(|_| "tabsize must be a number".to_owned())?;
                self.tabsize = n.clamp(1, 16);
                Ok(format!("tabsize = {}", self.tabsize))
            }
            "tabstospaces" => {
                self.tabstospaces = parse_bool(value)?;
                Ok(format!("tabstospaces = {}", self.tabstospaces))
            }
            "autoindent" => {
                self.autoindent = parse_bool(value)?;
                Ok(format!("autoindent = {}", self.autoindent))
            }
            "softwrap" => {
                self.softwrap = parse_bool(value)?;
                Ok(format!("softwrap = {}", self.softwrap))
            }
            "basename" => {
                self.basename = parse_bool(value)?;
                Ok(format!("basename = {}", self.basename))
            }
            "diffgutter" => {
                self.diffgutter = parse_bool(value)?;
                Ok(format!("diffgutter = {}", self.diffgutter))
            }
            "ruler" => {
                self.ruler = parse_bool(value)?;
                Ok(format!("ruler = {}", self.ruler))
            }
            "matchbracestyle" => {
                self.matchbracestyle = value.to_owned();
                Ok(format!("matchbracestyle = {}", self.matchbracestyle))
            }
            "multiopen" => {
                self.multiopen = value.to_owned();
                Ok(format!("multiopen = {}", self.multiopen))
            }
            "showchars" => {
                self.showchars = value.to_owned();
                Ok(format!("showchars = {}", self.showchars))
            }
            _ => Err(format!("Unknown option: {key}")),
        }
    }
}

/// Key combination in micro's binding table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MicroKey {
    pub key: Key,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl MicroKey {
    pub const fn new(key: Key, ctrl: bool, alt: bool, shift: bool) -> Self {
        Self { key, ctrl, alt, shift }
    }

    pub fn matches(self, key: Key, mods: Modifiers) -> bool {
        let ctrl_pressed = mods.ctrl || mods.command;
        self.key == key && self.ctrl == ctrl_pressed && self.alt == mods.alt && self.shift == mods.shift
    }

    pub fn label(self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        s.push_str(match self.key {
            Key::ArrowUp => "↑",
            Key::ArrowDown => "↓",
            Key::ArrowLeft => "←",
            Key::ArrowRight => "→",
            Key::Equals => "=",
            Key::Plus => "+",
            Key::Minus => "-",
            Key::Slash => "/",
            Key::CloseBracket => "}",
            Key::OpenBracket => "{",
            Key::Num0 => "0",
            other => other.name(),
        });
        s
    }
}

/// Actions supported by the micro keybinding layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MicroAction {
    Save,
    Quit,
    OpenFile,
    Reload,
    Undo,
    Redo,
    CutLine,
    DuplicateLine,
    DeleteLine,
    MoveLinesUp,
    MoveLinesDown,
    IndentSelection,
    OutdentSelection,
    ToggleComment,
    Find,
    FindNext,
    FindPrevious,
    JumpLine,
    JumpToMatchingBrace,
    SelectAll,
    PreviousSplit,
    NextSplit,
    VSplit,
    HSplit,
    SpawnMultiCursorDown,
    SpawnMultiCursorUp,
    RemoveAllMultiCursors,
    CommandMode,
    ShellMode,
    ToggleHelp,
    ToggleSoftWrap,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    Escape,
}

impl MicroAction {
    pub fn parse(name: &str) -> Option<Self> {
        // Micro allows chained actions like `"Save,Quit"`; take the first known action.
        let primary = name.split(',').next().unwrap_or(name).trim();
        let norm: String = primary.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        Some(match norm.as_str() {
            "save" => Self::Save,
            "quit" | "quitall" | "forcequit" => Self::Quit,
            "openfile" => Self::OpenFile,
            "reload" => Self::Reload,
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            "cutline" => Self::CutLine,
            "duplicateline" => Self::DuplicateLine,
            "deleteline" => Self::DeleteLine,
            "movelinesup" => Self::MoveLinesUp,
            "movelinesdown" => Self::MoveLinesDown,
            "indentselection" | "indentline" => Self::IndentSelection,
            "outdentselection" | "outdentline" => Self::OutdentSelection,
            "togglecomment" | "comment" => Self::ToggleComment,
            "find" | "findliteral" => Self::Find,
            "findnext" => Self::FindNext,
            "findprevious" => Self::FindPrevious,
            "jumpline" | "goto" => Self::JumpLine,
            "jumptomatchingbrace" => Self::JumpToMatchingBrace,
            "selectall" => Self::SelectAll,
            "previoussplit" => Self::PreviousSplit,
            "nextsplit" => Self::NextSplit,
            "vsplit" => Self::VSplit,
            "hsplit" => Self::HSplit,
            "spawnmulticursordown" | "spawnmulticursor" => Self::SpawnMultiCursorDown,
            "spawnmulticursorup" => Self::SpawnMultiCursorUp,
            "removeallmulticursors" | "removemulticursor" => Self::RemoveAllMultiCursors,
            "commandmode" => Self::CommandMode,
            "shellmode" => Self::ShellMode,
            "togglehelp" => Self::ToggleHelp,
            "togglesoftwrap" => Self::ToggleSoftWrap,
            "zoomin" => Self::ZoomIn,
            "zoomout" => Self::ZoomOut,
            "resetzoom" => Self::ResetZoom,
            "escape" => Self::Escape,
            _ => return None,
        })
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Save => "Save file",
            Self::Quit => "Close pane / tab",
            Self::OpenFile => "Open file",
            Self::Reload => "Reload from disk",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::CutLine => "Cut line",
            Self::DuplicateLine => "Duplicate line",
            Self::DeleteLine => "Delete line",
            Self::MoveLinesUp => "Move line up",
            Self::MoveLinesDown => "Move line down",
            Self::IndentSelection => "Indent line",
            Self::OutdentSelection => "Dedent line",
            Self::ToggleComment => "Toggle line comment",
            Self::Find => "Find / :line",
            Self::FindNext => "Next match",
            Self::FindPrevious => "Previous match",
            Self::JumpLine => "Go to line",
            Self::JumpToMatchingBrace => "Jump to matching bracket",
            Self::SelectAll => "Select all",
            Self::PreviousSplit => "Previous split",
            Self::NextSplit => "Next split",
            Self::VSplit => "Vertical split",
            Self::HSplit => "Horizontal split",
            Self::SpawnMultiCursorDown => "Add cursor below",
            Self::SpawnMultiCursorUp => "Add cursor above",
            Self::RemoveAllMultiCursors => "Clear extra cursors",
            Self::CommandMode => "Command bar (>)",
            Self::ShellMode => "Shell command ($)",
            Self::ToggleHelp => "Toggle keybindings help",
            Self::ToggleSoftWrap => "Toggle line wrap",
            Self::ZoomIn => "Zoom in",
            Self::ZoomOut => "Zoom out",
            Self::ResetZoom => "Reset zoom",
            Self::Escape => "Dismiss bar / cursors",
        }
    }
}

/// One binding entry (with `custom = true` for bindings from the user's `bindings.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicroBinding {
    pub key: MicroKey,
    pub action: MicroAction,
    pub custom: bool,
}

/// Active micro keybinding table (defaults + user's `bindings.json`).
#[derive(Debug, Clone)]
pub struct MicroBindings {
    pub entries: Vec<MicroBinding>,
}

impl Default for MicroBindings {
    fn default() -> Self {
        let mut b = Self { entries: Vec::new() };
        // Standard micro defaults
        let defaults: &[(&str, MicroAction)] = &[
            ("Ctrl-s", MicroAction::Save),
            ("Ctrl-q", MicroAction::Quit),
            ("Ctrl-o", MicroAction::OpenFile),
            ("Ctrl-r", MicroAction::Reload),
            ("Ctrl-z", MicroAction::Undo),
            ("Ctrl-y", MicroAction::Redo),
            ("Ctrl-Shift-z", MicroAction::Redo),
            ("Ctrl-k", MicroAction::CutLine),
            ("Ctrl-d", MicroAction::DuplicateLine),
            ("Ctrl-a", MicroAction::SelectAll),
            ("Ctrl-f", MicroAction::Find),
            ("Ctrl-n", MicroAction::FindNext),
            ("Ctrl-p", MicroAction::FindPrevious),
            ("Ctrl-l", MicroAction::JumpLine),
            ("Ctrl-e", MicroAction::CommandMode),
            ("Ctrl-g", MicroAction::ToggleHelp),
            ("Ctrl-w", MicroAction::NextSplit),
            ("Alt-Up", MicroAction::MoveLinesUp),
            ("Alt-Down", MicroAction::MoveLinesDown),
            ("Alt-/", MicroAction::ToggleComment),
            ("Ctrl-/", MicroAction::ToggleComment),
            ("Alt-}", MicroAction::JumpToMatchingBrace),
            ("Alt-c", MicroAction::RemoveAllMultiCursors),
            ("Alt-z", MicroAction::ToggleSoftWrap),
            ("Ctrl-=", MicroAction::ZoomIn),
            ("Ctrl-+", MicroAction::ZoomIn),
            ("Ctrl--", MicroAction::ZoomOut),
            ("Ctrl-0", MicroAction::ResetZoom),
            ("Shift-Tab", MicroAction::OutdentSelection),
            ("Escape", MicroAction::Escape),
        ];
        for &(spec, action) in defaults {
            if let Some(key) = parse_micro_key(spec) {
                b.set(key, action, false);
            }
        }
        // User's current ~/.config/micro/bindings.json defaults
        let user_defaults: &[(&str, MicroAction)] = &[
            ("Ctrl-a", MicroAction::PreviousSplit),
            ("Ctrl-d", MicroAction::NextSplit),
            ("Alt-s", MicroAction::SpawnMultiCursorDown),
            ("Alt-w", MicroAction::SpawnMultiCursorUp),
            ("Alt-e", MicroAction::ShellMode),
        ];
        for &(spec, action) in user_defaults {
            if let Some(key) = parse_micro_key(spec) {
                b.set(key, action, true);
            }
        }
        b
    }
}

impl MicroBindings {
    /// Loads defaults and overlays `$MICRO_CONFIG_HOME/bindings.json` / `~/.config/micro/bindings.json`.
    pub fn load() -> Self {
        let mut bindings = Self::default();
        for path in candidate_paths("bindings.json") {
            if let Ok(text) = std::fs::read_to_string(&path)
                && bindings.apply_jsonc(&text).is_ok()
            {
                break;
            }
        }
        bindings
    }

    /// Overlays a micro `bindings.json` (JSONC) string onto this table.
    pub fn apply_jsonc(&mut self, raw: &str) -> Result<(), String> {
        let cleaned = strip_jsonc(raw);
        let root: Value = serde_json::from_str(&cleaned).map_err(|e| format!("bindings.json: {e}"))?;
        let Some(map) = root.as_object() else {
            return Err("bindings.json: top level must be a JSON object".into());
        };
        for (spec, val) in map {
            let Some(action_name) = val.as_str() else { continue };
            let Some(key) = parse_micro_key(spec) else { continue };
            if action_name.eq_ignore_ascii_case("UnbindKey") {
                self.entries.retain(|e| e.key != key);
                continue;
            }
            if let Some(action) = MicroAction::parse(action_name) {
                self.set(key, action, true);
            }
        }
        Ok(())
    }

    pub fn set(&mut self, key: MicroKey, action: MicroAction, custom: bool) {
        if let Some(existing) = self.entries.iter_mut().find(|e| e.key == key) {
            existing.action = action;
            existing.custom = custom;
        } else {
            self.entries.push(MicroBinding { key, action, custom });
        }
    }

    pub fn lookup(&self, key: Key, mods: Modifiers) -> Option<MicroAction> {
        self.entries.iter().rev().find(|e| e.key.matches(key, mods)).map(|e| e.action)
    }

    /// Whether the editor wants to claim this key press instead of Acrux's global keymap.
    pub fn handles(&self, key: Key, mods: Modifiers) -> bool {
        self.lookup(key, mods).is_some()
    }
}

/// Parses micro key notation (`"Ctrl-a"`, `"Alt-s"`, `"Ctrl-Shift-z"`, `"Alt-Up"`, `"Ctrl--"`).
pub fn parse_micro_key(spec: &str) -> Option<MicroKey> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;

    // Handle trailing `-` (e.g. `Ctrl--`).
    let (prefix, key_part) = if let Some(rest) = spec.strip_suffix("--") {
        (rest, "-")
    } else if spec == "-" {
        ("", "-")
    } else if let Some((p, k)) = spec.rsplit_once('-') {
        (p, k)
    } else {
        ("", spec)
    };

    if !prefix.is_empty() {
        for part in prefix.split('-') {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" | "meta" => alt = true,
                "shift" => shift = true,
                "" => {}
                _ => return None,
            }
        }
    }

    // Micro aliases like `CtrlUnderscore`
    if key_part.eq_ignore_ascii_case("ctrlunderscore") {
        return Some(MicroKey::new(Key::Minus, true, alt, true));
    }

    let key = match key_part.to_ascii_lowercase().as_str() {
        "a" => Key::A,
        "b" => Key::B,
        "c" => Key::C,
        "d" => Key::D,
        "e" => Key::E,
        "f" => Key::F,
        "g" => Key::G,
        "h" => Key::H,
        "i" => Key::I,
        "j" => Key::J,
        "k" => Key::K,
        "l" => Key::L,
        "m" => Key::M,
        "n" => Key::N,
        "o" => Key::O,
        "p" => Key::P,
        "q" => Key::Q,
        "r" => Key::R,
        "s" => Key::S,
        "t" => Key::T,
        "u" => Key::U,
        "v" => Key::V,
        "w" => Key::W,
        "x" => Key::X,
        "y" => Key::Y,
        "z" => Key::Z,
        "0" => Key::Num0,
        "1" => Key::Num1,
        "2" => Key::Num2,
        "3" => Key::Num3,
        "4" => Key::Num4,
        "5" => Key::Num5,
        "6" => Key::Num6,
        "7" => Key::Num7,
        "8" => Key::Num8,
        "9" => Key::Num9,
        "up" | "arrowup" => Key::ArrowUp,
        "down" | "arrowdown" => Key::ArrowDown,
        "left" | "arrowleft" => Key::ArrowLeft,
        "right" | "arrowright" => Key::ArrowRight,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "pgup" => Key::PageUp,
        "pagedown" | "pgdn" => Key::PageDown,
        "tab" => Key::Tab,
        "backtab" => {
            shift = true;
            Key::Tab
        }
        "enter" | "return" => Key::Enter,
        "esc" | "escape" => Key::Escape,
        "backspace" | "backspace2" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "space" => Key::Space,
        "/" | "slash" => Key::Slash,
        "+" | "plus" => Key::Plus,
        "-" | "minus" => Key::Minus,
        "=" | "equals" => Key::Equals,
        "}" | "]" | "closebracket" => Key::CloseBracket,
        "{" | "[" | "openbracket" => Key::OpenBracket,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        _ => return None,
    };
    Some(MicroKey::new(key, ctrl, alt, shift))
}

fn candidate_paths(filename: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    out.extend(crate::ui::dotfiles::find(".config/micro").map(|d| d.join(filename)));
    if let Ok(dir) = std::env::var("MICRO_CONFIG_HOME")
        && !dir.trim().is_empty()
    {
        out.push(PathBuf::from(dir).join(filename));
    }
    if let Some(home) = dirs::home_dir() {
        out.push(home.join(".config").join("micro").join(filename));
    }
    if let Some(cfg) = crate::config_dir() {
        out.push(cfg.join(filename));
    }
    out
}

/// The text of the first readable `settings.json` / `bindings.json` (as the editor looks for it).
pub fn raw_text(filename: &str) -> Option<String> {
    candidate_paths(filename).iter().find_map(|path| std::fs::read_to_string(path).ok())
}

/// Strips `//` comments, `/* ... */` comments, and trailing commas before `}` or `]`
/// while preserving string literals (micro's relaxed JSON format).
pub fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut no_comments = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            no_comments.push(b);
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1;
                no_comments.push(bytes[i]);
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            no_comments.push(b);
            i += 1;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            no_comments.push(b);
            i += 1;
        }
    }

    // Second pass: drop trailing commas before `}` or `]`.
    let mut out = Vec::with_capacity(no_comments.len());
    let mut j = 0;
    in_str = false;
    while j < no_comments.len() {
        let b = no_comments[j];
        if in_str {
            out.push(b);
            if b == b'\\' && j + 1 < no_comments.len() {
                j += 1;
                out.push(no_comments[j]);
            } else if b == b'"' {
                in_str = false;
            }
            j += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push(b);
            j += 1;
        } else if b == b',' {
            let mut k = j + 1;
            while k < no_comments.len() && no_comments[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < no_comments.len() && (no_comments[k] == b'}' || no_comments[k] == b']') {
                j += 1;
            } else {
                out.push(b);
                j += 1;
            }
        } else {
            out.push(b);
            j += 1;
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_users_micro_settings_json_with_trailing_commas() {
        let raw = r#"{
            "tabsize": 4,
            "colorscheme": "chlebqowy",
            "basename": true,
            "diffgutter": true,
            "matchbracestyle": "highlight",
            "multiopen": "vsplit",
            "ft:python": {
                "showchars": "tab",
                "tabsize": 4,
            },
            "statusformatl": " $(filename) >> L$(line) C$(col) ❱❱❱",
            "statusformatr": "❰$(modified) $(opt:filetype) ",
        }"#;
        let s = MicroSettings::parse_overlay(&MicroSettings::default(), raw).unwrap();
        assert_eq!(s.tabsize, 4);
        assert_eq!(s.colorscheme, "chlebqowy");
        assert!(s.basename);
        assert!(s.diffgutter);
        assert!(s.highlight_matching_brace());
        assert_eq!(s.multiopen, "vsplit");
        assert!(s.show_tabs_for("Python"));
        assert!(!s.show_tabs_for("Rust"));
        assert_eq!(
            s.format_status(&s.statusformatl, "main.rs", 12, 5, true, "Rust"),
            " main.rs >> L12 C5 ❱❱❱"
        );
        assert_eq!(
            s.format_status(&s.statusformatr, "main.rs", 12, 5, true, "Rust"),
            "❰+ Rust "
        );
    }

    #[test]
    fn parses_users_micro_bindings_json() {
        let raw = r#"{
            "Ctrl-a": "PreviousSplit",
            "Ctrl-d": "NextSplit",
            "Alt-s": "SpawnMultiCursorDown",
            "Alt-w": "SpawnMultiCursorUp",
            "Alt-e": "ShellMode",
        }"#;
        let mut b = MicroBindings::default();
        b.apply_jsonc(raw).unwrap();
        assert_eq!(b.lookup(Key::A, Modifiers::CTRL), Some(MicroAction::PreviousSplit));
        assert_eq!(b.lookup(Key::D, Modifiers::CTRL), Some(MicroAction::NextSplit));
        assert_eq!(b.lookup(Key::S, Modifiers::ALT), Some(MicroAction::SpawnMultiCursorDown));
        assert_eq!(b.lookup(Key::W, Modifiers::ALT), Some(MicroAction::SpawnMultiCursorUp));
        assert_eq!(b.lookup(Key::E, Modifiers::ALT), Some(MicroAction::ShellMode));
        assert_eq!(b.lookup(Key::S, Modifiers::CTRL), Some(MicroAction::Save));
    }
}
