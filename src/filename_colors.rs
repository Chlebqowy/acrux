//! Shared with Naron. Resolve only filename styles, never icon or metadata colours.
use lscolors::{Color, LsColors, Style};
use serde_yaml_ng::Value;
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct Rules {
    overrides: HashMap<String, Style>,
    theme: HashMap<String, Style>,
    pub ls: Option<LsColors>,
}

fn color(v: &Value) -> Option<Color> {
    let s = v.as_str().unwrap_or_default();
    if let Some(hex) = s.strip_prefix('#').filter(|s| s.len() == 6) {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return Some(Color::RGB((n >> 16) as u8, (n >> 8) as u8, n as u8));
    }
    let names = [
        "black",
        "red",
        "green",
        "yellow",
        "blue",
        "purple",
        "cyan",
        "white",
        "darkgray",
        "lightred",
        "lightgreen",
        "lightyellow",
        "lightblue",
        "lightpurple",
        "lightcyan",
        "lightgray",
    ];
    let key = s.to_ascii_lowercase().replace("magenta", "purple").replace("grey", "gray");
    let idx = names
        .iter()
        .position(|x| *x == key)
        .map(|i| i as u8)
        .or_else(|| s.parse().ok())
        .or_else(|| v.as_u64()?.try_into().ok())?;
    Some(Color::Fixed(idx))
}

fn yaml_style(v: &Value) -> Option<Style> {
    let v = v.get("filename").unwrap_or(v);
    let mut style = Style {
        foreground: color(&v["foreground"]),
        background: color(&v["background"]),
        ..Default::default()
    };
    let flag = |k: &str| v[k].as_bool() == Some(true);
    let f = &mut style.font_style;
    f.bold = flag("is_bold");
    f.dimmed = flag("is_dimmed");
    f.italic = flag("is_italic");
    f.underline = flag("is_underline");
    f.strikethrough = flag("is_strikethrough");
    (style != Style::default()).then_some(style)
}

impl Rules {
    pub fn from_reply(v: &serde_json::Value) -> Self {
        let field = |key: &str| v[key].as_str().unwrap_or_default();
        Self::new(field("ezaColors"), field("ezaTheme"), field("lsColors"))
    }

    pub fn new(eza: &str, yaml: &str, ls: &str) -> Self {
        let mut rules = Self {
            ls: (!ls.trim().is_empty()).then(|| LsColors::from_string(ls)),
            ..Default::default()
        };
        for pair in eza.split(':') {
            if let Some((key, value)) = pair.split_once('=')
                && !key.is_empty()
                && let Some(style) = Style::from_ansi_sequence(value)
            {
                rules.overrides.insert(key.to_owned(), style);
            }
        }
        if yaml.len() <= 65536
            && let Ok(root) = serde_yaml_ng::from_str::<Value>(yaml)
        {
            for section in ["extensions", "filenames", "filekinds", "file_type"] {
                if let Some(map) = root[section].as_mapping() {
                    for (key, val) in map {
                        if let (Some(key), Some(style)) = (key.as_str(), yaml_style(val)) {
                            rules.theme.insert(format!("{section}/{key}"), style);
                        }
                    }
                }
            }
        }
        rules
    }

    pub fn eza(&self, path: &str, kind: &str) -> Option<&Style> {
        let name = path.rsplit(['/', '\\']).next()?;
        let (kind_name, category, code) = match kind {
            "di" => ("directory", "", ""),
            "ln" => ("symlink", "", ""),
            "ex" => ("executable", "", ""),
            _ => {
                let (category, code) = category(name);
                ("normal", category, code)
            }
        };
        let o = &self.overrides;
        let t = &self.theme;
        if kind == "fi" {
            if name.len() > 2
                && let Some(s) = o.get(name)
            {
                return Some(s);
            }
            for (i, _) in name.match_indices('.') {
                if let Some(s) = o.get(&format!("*{}", &name[i..])) {
                    return Some(s);
                }
            }
        }
        o.get(code)
            .or_else(|| o.get(kind))
            .or_else(|| t.get(&format!("filenames/{name}")))
            .or_else(|| {
                if kind == "fi" {
                    name.rsplit_once('.').and_then(|(_, ext)| t.get(&format!("extensions/{ext}")))
                } else {
                    None
                }
            })
            .or_else(|| t.get(&format!("file_type/{category}")))
            .or_else(|| t.get(&format!("filekinds/{kind_name}")))
    }
}

fn category(name: &str) -> (&'static str, &'static str) {
    if matches!(
        name,
        "Makefile"
            | "README.md"
            | "README"
            | "Dockerfile"
            | "Cargo.toml"
            | "CMakeLists.txt"
            | "build.gradle"
            | "package.json"
    ) {
        return ("build", "bu");
    }
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "svg" | "ico" | "avif" | "tiff" => {
            ("image", "im")
        }
        "mp4" | "webm" | "mkv" | "avi" | "mov" => ("video", "vi"),
        "mp3" | "ogg" | "opus" | "m4a" => ("music", "mu"),
        "wav" | "flac" | "alac" => ("lossless", "lo"),
        "pem" | "key" | "gpg" | "asc" => ("crypto", "cr"),
        "pdf" | "doc" | "docx" | "odt" | "xlsx" | "pptx" => ("document", "do"),
        "zip" | "tar" | "gz" | "xz" | "bz2" | "7z" | "rar" | "zst" => ("compressed", "co"),
        "tmp" | "bak" | "swp" => ("temp", "tm"),
        "o" | "class" | "so" | "dll" | "pyc" | "rlib" => ("compiled", "cm"),
        "rs" | "py" | "cpp" | "c" | "h" | "hpp" | "go" | "js" | "ts" | "jsx" | "tsx" | "java"
        | "kt" | "sh" | "rb" | "lua" | "cs" | "swift" | "php" | "zig" => ("source", "sc"),
        _ => ("", ""),
    }
}

pub(crate) fn snapshot() -> serde_json::Value {
    use std::{env, fs, path::PathBuf};
    let dir = env::var_os("EZA_CONFIG_DIR").map(PathBuf::from).or_else(|| {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|p| p.join(".config")))
            .map(|p| p.join("eza"))
    });
    let theme = dir.and_then(|dir| {
        ["theme.yml", "theme.yaml"].iter().find_map(|name| {
            let file = dir.join(name);
            let meta = fs::metadata(&file).ok()?;
            if !meta.is_file() || meta.len() > 65536 {
                return None;
            }
            Some(
                fs::read_to_string(file)
                    .ok()?
                    .lines()
                    .filter(|l| !l.trim_start().starts_with('#'))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        })
    });
    serde_json::json!({"ezaTheme":theme,"ezaColors":env::var("EZA_COLORS").unwrap_or_default(),"lsColors":env::var("LS_COLORS").unwrap_or_default()})
}

use std::sync::{Arc, LazyLock, RwLock};
static LOCAL: LazyLock<Arc<Rules>> = LazyLock::new(|| Arc::new(Rules::from_reply(&snapshot())));
static PEERS: LazyLock<RwLock<HashMap<String, Arc<Rules>>>> = LazyLock::new(Default::default);

pub(crate) fn remember(url: &str, value: &serde_json::Value) -> Arc<Rules> {
    let rules = Arc::new(Rules::from_reply(value));
    PEERS.write().unwrap().insert(url.to_owned(), rules.clone());
    rules
}

pub(crate) fn rules(url: Option<&str>) -> Option<Arc<Rules>> {
    match url {
        None => Some(LOCAL.clone()),
        Some(url) => PEERS.read().ok()?.get(url).cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filename_colors_precedence() {
        let r = Rules::new(
            "*.rs=31:im=35:*.py=bad",
            "extensions:\n  rs: {filename: {foreground: Yellow}}\n  py: {filename: {foreground: LightYellow}}\nfilenames:\n  main.py: {filename: {foreground: '#123456'}}",
            "*.md=32",
        );
        let fg = |n| r.eza(n, "fi").unwrap().foreground;
        assert_eq!(fg("lib.rs"), Some(Color::Red));
        assert_eq!(fg("a.py"), Some(Color::Fixed(11)));
        assert_eq!(fg("src/main.py"), Some(Color::RGB(18, 52, 86)));
        assert_eq!(fg("photo.png"), Some(Color::Magenta));
        assert!(r.eza("a.md", "fi").is_none());
        assert_eq!(r.ls.unwrap().style_for_str("a.md").unwrap().foreground, Some(Color::Green));
        assert!(Rules::new("", "[bad", "").eza("", "fi").is_none());
    }
}
