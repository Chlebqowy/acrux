//! Built-in and custom font sets, completely separate from colour themes.
//!
//! Portable font sets (`Orbit`, `Geometric`, `Mono`, `Alpine`, `System`) work on every platform using
//! bundled faces or the OS UI font. Curated PC sets (`Laptop (Iosevka)`, `Editorial`,
//! `Classic Code`) and user-defined custom [`FontSet`]s are **PC only**: they read fonts
//! installed on the local computer or `.ttf`/`.otf` files and are not available on Android.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::fonts::{self, Family};

/// Whether local PC font sets are supported on this platform (desktop only; never Android).
pub const SUPPORTED: bool = !cfg!(target_os = "android");

/// Which typography set Acrux uses (stored in `prefs.toml`, independent of themes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FontMode {
    /// Bundled Orbit set: Inter (body), Space Grotesk (headings), JetBrains Mono (code).
    #[default]
    Orbit,
    /// Bundled geometric set: Space Grotesk (body & headings), JetBrains Mono (code).
    Geometric,
    /// Bundled monospace set: JetBrains Mono across body, headings, and code.
    Mono,
    /// Bundled Alpine set: Barlow (body), Chakra Petch (headings), Geist Mono (code).
    Alpine,
    /// Operating system UI font for body and headings, JetBrains Mono for code.
    System,
    /// Curated PC set (**PC only**): Iosevka across body, headings, and code (dotfiles Laptop).
    LaptopIosevka,
    /// Curated PC set (**PC only**): serif headings + humanist body + classic mono.
    Editorial,
    /// Curated PC set (**PC only**): Cascadia / Fira / Consolas developer set.
    ClassicCode,
    /// User-defined named [`FontSet`] from `prefs.font_sets` (**PC only**).
    Custom,
}

impl FontMode {
    /// Sets that work everywhere (bundled or OS UI font).
    pub const PORTABLE: [Self; 5] = [Self::Orbit, Self::Geometric, Self::Mono, Self::Alpine, Self::System];
    /// Built-in curated sets that read local PC fonts (**PC only**).
    pub const PC_CURATED: [Self; 3] = [Self::LaptopIosevka, Self::Editorial, Self::ClassicCode];

    pub fn is_pc_only(self) -> bool {
        matches!(self, Self::LaptopIosevka | Self::Editorial | Self::ClassicCode | Self::Custom)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Orbit => "Orbit",
            Self::Geometric => "Geometric",
            Self::Mono => "Mono",
            Self::Alpine => "Alpine",
            Self::System => "System",
            Self::LaptopIosevka => "Laptop (Iosevka)",
            Self::Editorial => "Editorial",
            Self::ClassicCode => "Classic Code",
            Self::Custom => "Custom",
        }
    }

    /// Short description of the 3-role font pairing in this set.
    pub fn summary(self) -> &'static str {
        match self {
            Self::Orbit => "Body: Inter · Headings: Space Grotesk · Code: JetBrains Mono",
            Self::Geometric => "Body: Space Grotesk · Headings: Space Grotesk · Code: JetBrains Mono",
            Self::Mono => "Body: JetBrains Mono · Headings: JetBrains Mono · Code: JetBrains Mono",
            Self::Alpine => "Body: Barlow · Headings: Chakra Petch · Code: Geist Mono",
            Self::System => "Body & Headings: OS UI font · Code: JetBrains Mono",
            Self::LaptopIosevka => "PC only · Iosevka Nerd Font / Iosevka across body, headings & code",
            Self::Editorial => "PC only · Humanist body · Serif headings (Georgia / Noto Serif) · Classic mono",
            Self::ClassicCode => "PC only · Cascadia Code / Fira Code / Consolas developer typography",
            Self::Custom => "PC only · Your own saved Body, Headings & Code font sets",
        }
    }

    /// Template used when duplicating a built-in set into an editable custom set.
    pub fn as_template(self) -> FontSet {
        match self {
            Self::LaptopIosevka => FontSet::new("Laptop (Iosevka)", "Iosevka", "Iosevka", "Iosevka"),
            Self::Editorial => FontSet::new("Editorial", "Segoe UI", "Georgia", "Consolas"),
            Self::ClassicCode => FontSet::new("Classic Code", "Cascadia Code", "Cascadia Code", "Cascadia Code"),
            _ => FontSet::new("Custom set", "", "", ""),
        }
    }
}

/// A named user-defined typography set overriding Body (`sans`), Headings (`display`), and/or
/// Code (`mono`). Each field accepts an installed PC font family name or a `.ttf`/`.otf` path;
/// empty keeps the bundled default. `extended` covers characters those three lack.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FontSet {
    pub name: String,
    pub sans: String,
    pub display: String,
    pub mono: String,
    /// For characters the other three don't include; empty = bundled Noto Sans SC.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub extended: String,
}

impl FontSet {
    pub fn new(
        name: impl Into<String>,
        sans: impl Into<String>,
        display: impl Into<String>,
        mono: impl Into<String>,
    ) -> Self {
        Self { name: name.into(), sans: sans.into(), display: display.into(), mono: mono.into(), extended: String::new() }
    }
}

/// Resolved font payload handed to [`crate::ui::fonts::definitions_with_custom`].
#[derive(Debug, Clone)]
pub struct LoadedFontSet {
    /// Custom loaded bytes `(weight, bytes)` per role; empty = use `bundled_map` below.
    pub sans: Vec<(u16, Vec<u8>)>,
    pub display: Vec<(u16, Vec<u8>)>,
    pub mono: Vec<(u16, Vec<u8>)>,
    /// Behind every role, for characters it lacks; empty = the bundled face.
    pub extended: Vec<(u16, Vec<u8>)>,
    /// Which bundled family backs `[Sans, Display, Mono]` when no custom bytes override it.
    pub bundled_map: [Family; 3],
}

impl Default for LoadedFontSet {
    fn default() -> Self {
        Self {
            sans: Vec::new(),
            display: Vec::new(),
            mono: Vec::new(),
            extended: Vec::new(),
            bundled_map: [Family::Sans, Family::Display, Family::Mono],
        }
    }
}

/// Result of resolving a font mode or custom [`FontSet`].
#[derive(Debug, Clone, Default)]
pub struct LoadReport {
    pub loaded: LoadedFontSet,
    /// Human-readable warnings for slots that didn't match an installed font or readable file.
    pub missing: Vec<String>,
}

#[derive(Debug, Clone)]
struct InstalledFace {
    family: String,
    weight: u16,
    italic: bool,
    path: PathBuf,
}

/// TrueType/OpenType header magic check (egui panics on non-font data).
pub fn is_valid_font_bytes(bytes: &[u8]) -> bool {
    matches!(bytes.get(..4), Some([0, 1, 0, 0] | b"OTTO" | b"true" | b"ttcf"))
}

/// Opens a native desktop file dialog to choose a `.ttf` or `.otf` font file (PC only).
#[cfg(not(target_os = "android"))]
pub fn pick_font_file() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Choose a font file (PC only)")
        .add_filter("Fonts", &["ttf", "otf"])
        .pick_file()
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(target_os = "android")]
pub fn pick_font_file() -> Option<String> {
    None
}

/// Sorted, unique names of font families installed on this PC (cached after first scan).
pub fn installed_families() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut set = BTreeSet::new();
        for face in catalog() {
            if !face.family.is_empty() {
                set.insert(face.family.clone());
            }
        }
        set.into_iter().collect()
    })
}

/// Resolves any built-in [`FontMode`] (or custom [`FontSet`] when `mode == FontMode::Custom`).
pub fn load_mode(mode: FontMode, custom: Option<&FontSet>, system_ui_font: Option<Vec<u8>>) -> LoadReport {
    match mode {
        FontMode::Orbit => LoadReport::default(),
        FontMode::Geometric => LoadReport {
            loaded: LoadedFontSet {
                bundled_map: [Family::Display, Family::Display, Family::Mono],
                ..LoadedFontSet::default()
            },
            missing: Vec::new(),
        },
        FontMode::Mono => LoadReport {
            loaded: LoadedFontSet {
                bundled_map: [Family::Mono, Family::Mono, Family::Mono],
                ..LoadedFontSet::default()
            },
            missing: Vec::new(),
        },
        FontMode::Alpine => {
            let [sans, display, mono] = fonts::ALPINE.map(|faces| faces.map(|(w, bytes)| (w, bytes.to_vec())).into());
            LoadReport {
                loaded: LoadedFontSet { sans, display, mono, ..LoadedFontSet::default() },
                missing: Vec::new(),
            }
        }
        FontMode::System => {
            let mut report = LoadReport::default();
            if let Some(bytes) = system_ui_font {
                report.loaded.sans = vec![(400, bytes.clone())];
                report.loaded.display = vec![(400, bytes)];
            } else {
                report.missing.push("System UI font".to_owned());
            }
            report
        }
        FontMode::LaptopIosevka => {
            if !SUPPORTED {
                return LoadReport::default();
            }
            let candidates = ["Iosevka Nerd Font", "Iosevka Nerd Font Mono", "Iosevka", "Iosevka Term"];
            let faces = resolve_any(&candidates);
            if faces.is_empty() {
                LoadReport {
                    loaded: LoadedFontSet {
                        bundled_map: [Family::Mono, Family::Mono, Family::Mono],
                        ..LoadedFontSet::default()
                    },
                    missing: vec!["Iosevka (not installed on this PC — using bundled Mono)".to_owned()],
                }
            } else {
                LoadReport {
                    loaded: LoadedFontSet {
                        sans: faces.clone(),
                        display: faces.clone(),
                        mono: faces,
                        bundled_map: [Family::Mono, Family::Mono, Family::Mono],
                        ..LoadedFontSet::default()
                    },
                    missing: Vec::new(),
                }
            }
        }
        FontMode::Editorial => {
            if !SUPPORTED {
                return LoadReport::default();
            }
            let mut report = LoadReport::default();
            let body = resolve_any(&["Segoe UI", "SF Pro Text", "Noto Sans", "Liberation Sans", "DejaVu Sans"]);
            let head = resolve_any(&["Georgia", "Palatino Linotype", "Liberation Serif", "Noto Serif", "Times New Roman"]);
            let mono = resolve_any(&["Consolas", "Menlo", "Liberation Mono", "DejaVu Sans Mono"]);
            if head.is_empty() {
                report.missing.push("Serif heading font".to_owned());
            }
            report.loaded.sans = body;
            report.loaded.display = head;
            report.loaded.mono = mono;
            report
        }
        FontMode::ClassicCode => {
            if !SUPPORTED {
                return LoadReport::default();
            }
            let mut report = LoadReport::default();
            let mono = resolve_any(&[
                "Cascadia Code",
                "Cascadia Mono",
                "Fira Code",
                "Consolas",
                "Menlo",
                "DejaVu Sans Mono",
            ]);
            if mono.is_empty() {
                report.missing.push("Cascadia / Fira / Consolas".to_owned());
                report.loaded.bundled_map = [Family::Mono, Family::Mono, Family::Mono];
            } else {
                report.loaded.sans = mono.clone();
                report.loaded.display = mono.clone();
                report.loaded.mono = mono;
            }
            report
        }
        FontMode::Custom => match custom {
            Some(set) => load_set(set),
            None => LoadReport::default(),
        },
    }
}

/// Resolves a custom [`FontSet`] into loaded font bytes for [`crate::ui::fonts::install_custom`].
pub fn load_set(set: &FontSet) -> LoadReport {
    if !SUPPORTED {
        return LoadReport::default();
    }
    let mut report = LoadReport::default();
    let sans_spec = set.sans.trim();
    let display_spec = set.display.trim();
    let mono_spec = set.mono.trim();

    if !sans_spec.is_empty() {
        let faces = resolve_spec(sans_spec);
        if faces.is_empty() {
            report.missing.push(format!("Body: {sans_spec}"));
        } else {
            report.loaded.sans = faces;
        }
    }
    if !display_spec.is_empty() {
        let faces = resolve_spec(display_spec);
        if faces.is_empty() {
            report.missing.push(format!("Headings: {display_spec}"));
        } else {
            report.loaded.display = faces;
        }
    } else if !report.loaded.sans.is_empty() {
        // When Headings is left blank while Body is customised, let Headings follow Body
        // so the whole UI stays cohesive unless the user pairs a separate display face.
        report.loaded.display = report.loaded.sans.clone();
    }
    if !mono_spec.is_empty() {
        let faces = resolve_spec(mono_spec);
        if faces.is_empty() {
            report.missing.push(format!("Code: {mono_spec}"));
        } else {
            report.loaded.mono = faces;
        }
    }
    let extended_spec = set.extended.trim();
    if !extended_spec.is_empty() {
        let faces = resolve_spec(extended_spec);
        if faces.is_empty() {
            report.missing.push(format!("Extended characters: {extended_spec}"));
        } else {
            report.loaded.extended = faces;
        }
    }
    report
}

fn resolve_any(candidates: &[&str]) -> Vec<(u16, Vec<u8>)> {
    for candidate in candidates {
        let found = resolve_spec(candidate);
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// Resolves a single slot (`family name` or `.ttf`/`.otf` path) into `(weight, bytes)` pairs.
fn resolve_spec(spec: &str) -> Vec<(u16, Vec<u8>)> {
    let path = expand_tilde(spec);
    if path.is_file() {
        if let Ok(bytes) = fs::read(&path)
            && is_valid_font_bytes(&bytes)
        {
            let weight = parse_sfnt_meta(&path).map_or(400, |(_, w, _)| w);
            return vec![(weight, bytes)];
        }
        return Vec::new();
    }

    let needle = spec.to_ascii_lowercase();
    let all = catalog();
    // 1. Exact case-insensitive family match.
    let mut matches: Vec<&InstalledFace> = all
        .iter()
        .filter(|f| !f.italic && f.family.to_ascii_lowercase() == needle)
        .collect();
    // 2. Prefix match (e.g. "Iosevka" -> "Iosevka Nerd Font").
    if matches.is_empty() {
        matches = all
            .iter()
            .filter(|f| !f.italic && f.family.to_ascii_lowercase().starts_with(&needle))
            .collect();
        if let Some(best_family) = matches.iter().map(|f| &f.family).min_by_key(|n| n.len()).cloned() {
            matches.retain(|f| f.family == best_family);
        }
    }
    // 3. Substring match on family or filename stem.
    if matches.is_empty() {
        matches = all
            .iter()
            .filter(|f| {
                !f.italic
                    && (f.family.to_ascii_lowercase().contains(&needle)
                        || f.path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .is_some_and(|s| s.to_ascii_lowercase().contains(&needle)))
            })
            .collect();
        if let Some(best_family) = matches.iter().map(|f| &f.family).min_by_key(|n| n.len()).cloned() {
            matches.retain(|f| f.family == best_family);
        }
    }

    if !matches.is_empty() {
        // Pick up to 3 representative weights (closest to 400, 600, 700).
        let mut chosen_paths: Vec<(u16, PathBuf)> = Vec::new();
        for target in [400u16, 600, 700] {
            if let Some(best) = matches.iter().min_by_key(|f| f.weight.abs_diff(target))
                && !chosen_paths.iter().any(|(_, p)| p == &best.path)
            {
                chosen_paths.push((best.weight, best.path.clone()));
            }
        }
        let mut loaded = Vec::new();
        for (weight, p) in chosen_paths {
            if let Ok(bytes) = fs::read(&p)
                && is_valid_font_bytes(&bytes)
            {
                loaded.push((weight, bytes));
            }
        }
        if !loaded.is_empty() {
            return loaded;
        }
    }

    // 4. Linux fontconfig fallback (`fc-match`).
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        // fc-match succeeds even for a missing family. Only generic aliases
        // intentionally accept an unrelated substitute.
        if let Ok(out) = std::process::Command::new("fc-match")
            .args(["-f", "%{family}\n%{file}", "--", spec])
            .output()
            && out.status.success()
            && let Ok(result) = std::str::from_utf8(&out.stdout)
            && let Some((families, file)) = result.split_once('\n')
            && fontconfig_matches(&needle, families)
        {
            let p = PathBuf::from(file);
            if p.is_file()
                && let Ok(bytes) = fs::read(&p)
                && is_valid_font_bytes(&bytes)
            {
                return vec![(400, bytes)];
            }
        }
    }

    Vec::new()
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
fn fontconfig_matches(requested: &str, families: &str) -> bool {
    matches!(requested, "sans" | "sans-serif" | "serif" | "monospace" | "cursive" | "fantasy" | "system-ui")
        || families.split(',').any(|name| name.trim().eq_ignore_ascii_case(requested))
}

fn expand_tilde(spec: &str) -> PathBuf {
    if let Some(rest) = spec.strip_prefix("~/").or_else(|| spec.strip_prefix("~\\"))
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(spec)
}

fn catalog() -> &'static [InstalledFace] {
    static CATALOG: OnceLock<Vec<InstalledFace>> = OnceLock::new();
    CATALOG.get_or_init(scan_pc_fonts)
}

fn font_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_owned());
        out.push(PathBuf::from(format!(r"{windir}\Fonts")));
        if let Some(local) = dirs::data_local_dir() {
            out.push(local.join("Microsoft").join("Windows").join("Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        out.push(PathBuf::from("/System/Library/Fonts"));
        out.push(PathBuf::from("/Library/Fonts"));
        if let Some(home) = dirs::home_dir() {
            out.push(home.join("Library").join("Fonts"));
        }
    } else if !cfg!(target_os = "android") {
        out.push(PathBuf::from("/usr/share/fonts"));
        out.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(data) = dirs::data_local_dir() {
            out.push(data.join("fonts"));
        }
        if let Some(home) = dirs::home_dir() {
            out.push(home.join(".fonts"));
        }
    }
    out
}

fn scan_pc_fonts() -> Vec<InstalledFace> {
    if !SUPPORTED {
        return Vec::new();
    }
    let mut faces = Vec::new();
    for dir in font_dirs() {
        scan_dir(&dir, 0, &mut faces);
    }
    faces
}

fn scan_dir(dir: &Path, depth: usize, out: &mut Vec<InstalledFace>) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_dir(&path, depth + 1, out);
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        if !matches!(ext.as_deref(), Some("ttf" | "otf")) {
            continue;
        }
        if let Some((family, weight, italic)) = parse_sfnt_meta(&path) {
            out.push(InstalledFace { family, weight, italic, path });
        }
    }
}

/// Reads `(family_name, usWeightClass, is_italic)` from a TrueType/OpenType file's `name` and
/// `OS/2` tables without loading the whole font file into memory.
fn parse_sfnt_meta(path: &Path) -> Option<(String, u16, bool)> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header).ok()?;
    if !matches!(&header[0..4], [0, 1, 0, 0] | b"OTTO" | b"true") {
        return None;
    }
    let num_tables = u16::from_be_bytes([header[4], header[5]]) as usize;
    if num_tables == 0 || num_tables > 256 {
        return None;
    }
    let mut dir = vec![0u8; num_tables * 16];
    file.read_exact(&mut dir).ok()?;

    let mut name_loc = None;
    let mut os2_loc = None;
    for chunk in dir.as_chunks::<16>().0 {
        let tag = &chunk[0..4];
        let offset = u32::from_be_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as u64;
        let len = u32::from_be_bytes([chunk[12], chunk[13], chunk[14], chunk[15]]) as usize;
        if tag == b"name" {
            name_loc = Some((offset, len));
        } else if tag == b"OS/2" {
            os2_loc = Some((offset, len));
        }
    }

    let (name_off, name_len) = name_loc?;
    if name_len > 2 * 1024 * 1024 {
        return None;
    }
    file.seek(SeekFrom::Start(name_off)).ok()?;
    let mut name_buf = vec![0u8; name_len];
    file.read_exact(&mut name_buf).ok()?;
    let family = parse_name_table(&name_buf)?;

    let mut weight = 400u16;
    let mut italic = false;
    if let Some((os2_off, os2_len)) = os2_loc
        && os2_len >= 64
        && file.seek(SeekFrom::Start(os2_off)).is_ok()
    {
        let mut os2 = [0u8; 64];
        if file.read_exact(&mut os2).is_ok() {
            let w = u16::from_be_bytes([os2[4], os2[5]]);
            if (100..=1000).contains(&w) {
                weight = w;
            }
            let fs_selection = u16::from_be_bytes([os2[62], os2[63]]);
            italic = (fs_selection & 0x0001) != 0 || (fs_selection & 0x0200) != 0;
        }
    }
    if !italic
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
    {
        let lower = stem.to_ascii_lowercase();
        if lower.contains("italic") || lower.contains("oblique") {
            italic = true;
        }
    }
    Some((family, weight, italic))
}

fn parse_name_table(buf: &[u8]) -> Option<String> {
    if buf.len() < 6 {
        return None;
    }
    let count = u16::from_be_bytes([buf[2], buf[3]]) as usize;
    let str_offset = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let mut preferred: Option<String> = None; // nameID 16 (Typographic Family)
    let mut legacy: Option<String> = None; // nameID 1 (Font Family)
    for i in 0..count {
        let base = 6 + i * 12;
        if base + 12 > buf.len() {
            break;
        }
        let platform = u16::from_be_bytes([buf[base], buf[base + 1]]);
        let name_id = u16::from_be_bytes([buf[base + 6], buf[base + 7]]);
        if name_id != 1 && name_id != 16 {
            continue;
        }
        let len = u16::from_be_bytes([buf[base + 8], buf[base + 9]]) as usize;
        let off = u16::from_be_bytes([buf[base + 10], buf[base + 11]]) as usize;
        let start = str_offset.checked_add(off)?;
        let end = start.checked_add(len)?;
        let raw = buf.get(start..end)?;
        let decoded = match platform {
            3 | 0 => {
                let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
                String::from_utf16(&units).ok()
            }
            1 => Some(raw.iter().map(|&b| b as char).collect()),
            _ => None,
        };
        let Some(text) = decoded.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) else {
            continue;
        };
        if name_id == 16 && (preferred.is_none() || platform == 3) {
            preferred = Some(text);
        } else if name_id == 1 && (legacy.is_none() || platform == 3) {
            legacy = Some(text);
        }
    }
    preferred.or(legacy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bundled_inter_and_jetbrains_headers() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts");
        let (inter_family, inter_w, inter_it) = parse_sfnt_meta(&dir.join("Inter-Regular.ttf")).unwrap();
        assert!(inter_family.contains("Inter"), "{inter_family}");
        assert_eq!(inter_w, 400);
        assert!(!inter_it);

        let (mono_family, mono_w, _) = parse_sfnt_meta(&dir.join("JetBrainsMono-Bold.ttf")).unwrap();
        assert!(mono_family.contains("JetBrains"), "{mono_family}");
        assert_eq!(mono_w, 700);
    }

    #[test]
    fn portable_font_sets_remap_bundled_families_without_missing_warnings() {
        let geo = load_mode(FontMode::Geometric, None, None);
        assert!(geo.missing.is_empty());
        assert_eq!(geo.loaded.bundled_map, [Family::Display, Family::Display, Family::Mono]);

        let mono = load_mode(FontMode::Mono, None, None);
        assert!(mono.missing.is_empty());
        assert_eq!(mono.loaded.bundled_map, [Family::Mono, Family::Mono, Family::Mono]);

        let alpine = load_mode(FontMode::Alpine, None, None);
        assert!(alpine.missing.is_empty());
        for faces in [&alpine.loaded.sans, &alpine.loaded.display, &alpine.loaded.mono] {
            assert_eq!(faces.len(), 2);
            assert!(faces.iter().all(|(_, bytes)| is_valid_font_bytes(bytes)));
        }
    }

    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[test]
    fn fontconfig_accepts_aliases_but_rejects_unrelated_substitutions() {
        assert!(fontconfig_matches("monospace", "DejaVu Sans Mono"));
        assert!(fontconfig_matches("iosevka", "Iosevka Regular,Iosevka"));
        assert!(!fontconfig_matches("missing", "DejaVu Sans Mono"));
    }

    #[test]
    fn load_set_resolves_direct_font_paths_and_reports_missing() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts");
        let set = FontSet::new(
            "Test",
            dir.join("Inter-SemiBold.ttf").to_string_lossy().into_owned(),
            "",
            "DefinitelyNotARealFontXYZ999",
        );
        let report = load_set(&set);
        assert_eq!(report.loaded.sans.len(), 1);
        assert_eq!(report.loaded.display.len(), 1);
        assert!(report.loaded.mono.is_empty());
        assert_eq!(report.missing.len(), 1);
        assert!(report.missing[0].contains("Code:"));
    }
}
