//! What the Settings window edits until "Save settings": a draft of Deck's `AppConfig`
//! (agents, budgets, sync) and of the bridges and editor in Acrux's `Prefs`. Cancel and closing
//! drop it. (General and Look apply at once and are not here, except the custom colours.)

use crate::orbit::backend::BackendKind;
use crate::orbit::cloud::CloudLocation;
use crate::orbit::config::AppConfig;
use crate::orbit::engine::parse_token_cap;
use crate::orbit::sync::SetupAgent;
use crate::ui::prefs::{Peer, Prefs};
use crate::ui::sidebar::AGENTS;

pub const EDITORS: [(&str, &str); 5] = [("auto", "Auto"), ("micro", "micro"), ("nano", "nano"), ("nvim", "nvim"), ("vim", "vim")];
pub const EFFORTS: [&str; 5] = ["Low", "Medium", "High", "XHigh", "Max"];
/// The per-model effort that means "use the default".
pub const INHERIT: &str = "Inherit";
/// Deck's quick picks per agent, in `AGENTS` order.
pub const MODEL_PICKS: [&[&str]; 4] = [
    crate::orbit::backend::AGY_MODEL_IDS,
    crate::orbit::backend::CLAUDE_MODEL_IDS,
    crate::orbit::backend::CODEX_MODEL_IDS,
    &["gemma4:12b", "coder"],
];
/// The smallest usage budget (Deck's).
const MIN_CAP: u64 = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    // Agents
    pub agent: BackendKind,
    pub effort: String,
    /// The focused session's model, and its own effort ([`INHERIT`] = the default).
    pub model: String,
    pub model_effort: String,
    /// Default model per agent, in `AGENTS` order (empty = the agent's own).
    pub models: [String; 4],
    /// Explicit default mode per agent, in `AGENTS` order.
    pub startup_modes: [Option<String>; 4],
    pub ollama_url: String,
    /// Token budgets: agy 5h, agy 7d, Claude 5h, Claude 7d (`25M`, `500k` or a number).
    pub caps: [String; 4],
    // Bridges
    pub peers: Vec<Peer>,
    pub peer: usize,
    /// 0 = Orbit bridge, 1 = Claude Remote Control.
    pub link_type: usize,
    pub pair: String,
    pub rc_link: String,
    // Editor
    pub editor: String,
    pub shortcuts: crate::ui::shortcuts::Overrides,
    // Look: the custom theme's colours, and as they were when the window opened.
    pub palette: [String; 4],
    pub palette_was: [String; 4],
    /// Each agent's own colours in the Custom theme (and as they were), and the one shown.
    pub schemes: crate::orbit::theme::Schemes,
    pub schemes_was: crate::orbit::theme::Schemes,
    pub scheme_agent: usize,
    // Sync
    pub cloud: bool,
    pub locations: Vec<CloudLocation>,
    /// The location shown and used.
    pub location: usize,
    pub config_sync: bool,
    pub sync_repo: String,
    pub claude_branch: String,
    pub gemini_branch: String,
    pub codex_branch: String,
    pub sync_base: SetupAgent,
    pub sync_enabled: [bool; 3],
    pub sync_merge_branch: String,
    pub lite_branches: bool,
}

/// `19200000` as `19.2M`.
fn show_cap(value: u64) -> String {
    if value.is_multiple_of(100_000) {
        format!("{}M", value as f64 / 1e6)
    } else {
        value.to_string()
    }
}

impl Form {
    pub fn new(c: &AppConfig, prefs: &Prefs, model: &str, palette: [String; 4]) -> Self {
        let mut peers = prefs.peers.clone();
        if !peers.iter().any(|p| p.builtin) {
            let url = "http://127.0.0.1:8787".into();
            peers.insert(0, Peer { name: "This computer".into(), url, builtin: true, ..Peer::default() });
        }
        Self {
            agent: c.backend,
            effort: c.effort.clone(),
            model: model.to_owned(),
            model_effort: c.model_efforts.get(model).cloned().unwrap_or_else(|| INHERIT.to_owned()),
            models: AGENTS.map(|k| c.default_model_for(k).unwrap_or_default()),
            startup_modes: AGENTS.map(|k| c.startup_mode_for(k)),
            ollama_url: c.ollama_url.clone(),
            caps: crate::orbit::core::caps_of(c).map(show_cap),
            peers,
            peer: 0,
            link_type: 0,
            pair: String::new(),
            rc_link: String::new(),
            editor: prefs.editor.clone(),
            shortcuts: prefs.shortcuts.clone(),
            palette: palette.clone(),
            palette_was: palette,
            schemes: Default::default(),
            schemes_was: Default::default(),
            scheme_agent: 0,
            cloud: c.auto_sync_cloud,
            locations: c.locations(),
            location: c.locations().iter().position(|l| l.id == c.active_location().id).unwrap_or(0),
            config_sync: c.auto_sync_agent_setup,
            sync_repo: c.setup_repo_url.clone(),
            claude_branch: c.claude_branch.clone(),
            gemini_branch: c.gemini_branch.clone(),
            codex_branch: c.codex_branch.clone(),
            sync_base: c.setup_base_agent,
            sync_enabled: [c.sync_claude, c.sync_gemini, c.sync_codex],
            sync_merge_branch: c.setup_merge_branch.clone(),
            lite_branches: c.auto_publish_lite_branches,
        }
    }

    /// Writes the draft into the settings (the custom colours are saved apart).
    pub fn apply(&self, c: &mut AppConfig, prefs: &mut Prefs) {
        c.backend = self.agent;
        c.effort.clone_from(&self.effort);
        if !self.model.is_empty() {
            if self.model_effort == INHERIT {
                c.model_efforts.remove(&self.model);
            } else {
                c.model_efforts.insert(self.model.clone(), self.model_effort.clone());
            }
        }
        for (kind, model) in AGENTS.into_iter().zip(&self.models) {
            let key = kind.short_label().to_owned();
            match model.trim() {
                "" => {
                    c.default_models.remove(&key);
                }
                model => {
                    c.default_models.insert(key, model.to_owned());
                }
            }
        }
        for (kind, mode) in AGENTS.into_iter().zip(&self.startup_modes) {
            let key = kind.short_label();
            if let Some(mode) = mode {
                c.startup_modes.insert(key.to_owned(), mode.clone());
            } else {
                c.startup_modes.remove(key);
            }
        }
        let keep = |new: &str, old: &mut String| {
            if !new.trim().is_empty() {
                *old = new.trim().to_owned();
            }
        };
        keep(&self.ollama_url, &mut c.ollama_url);
        let caps = [&mut c.agy_5h_cap, &mut c.agy_7d_cap, &mut c.claude_5h_cap, &mut c.claude_7d_cap];
        for (text, cap) in self.caps.iter().zip(caps) {
            if let Some(value) = parse_token_cap(text) {
                *cap = value.max(MIN_CAP);
            }
        }
        c.auto_sync_cloud = self.cloud;
        let locations = self.clean_locations();
        let active = locations.get(self.location).map_or_else(String::new, |l| l.id.clone());
        // Untouched, the file keeps just Deck's two fields.
        if locations != c.locations() || active != c.active_location().id {
            c.set_locations(locations, &active);
        }
        c.auto_sync_agent_setup = self.config_sync;
        c.setup_repo_url = self.sync_repo.trim().to_owned();
        keep(&self.claude_branch, &mut c.claude_branch);
        keep(&self.gemini_branch, &mut c.gemini_branch);
        keep(&self.codex_branch, &mut c.codex_branch);
        c.setup_base_agent = self.sync_base;
        [c.sync_claude, c.sync_gemini, c.sync_codex] = self.sync_enabled;
        c.setup_merge_branch = self.sync_merge_branch.trim().to_owned();
        c.auto_publish_lite_branches = self.lite_branches;
        prefs.editor.clone_from(&self.editor);
        prefs.peers.clone_from(&self.peers);
    }

    /// Trimmed, with names and branches filled in.
    fn clean_locations(&self) -> Vec<CloudLocation> {
        let or = |s: &str, d: &str| if s.trim().is_empty() { d.to_owned() } else { s.trim().to_owned() };
        self.locations
            .iter()
            .map(|l| CloudLocation {
                name: or(&l.name, "Primary"),
                branch: or(&l.branch, "main"),
                repo_url: l.repo_url.trim().to_owned(),
                local_path: l.local_path.trim().to_owned(),
                ..l.clone()
            })
            .collect()
    }

    /// The shown location, cleaned (what the buttons act on).
    pub fn active_location(&self) -> CloudLocation {
        self.clean_locations().into_iter().nth(self.location).unwrap_or_default()
    }

    pub fn add_location(&mut self) {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let n = self.locations.len() + 1;
        self.locations.push(CloudLocation {
            id: format!("loc-{stamp:x}"),
            name: format!("Location {n}"),
            ..CloudLocation::default()
        });
        self.location = self.locations.len() - 1;
    }

    pub fn remove_location(&mut self) {
        if self.locations.len() > 1 {
            self.locations.remove(self.location);
            self.location = 0;
        }
    }

    /// Adds a bridge and selects it.
    pub fn add_peer(&mut self, peer: Peer) {
        self.peers.push(peer);
        self.peer = self.peers.len() - 1;
    }

    /// Why the form can't be saved, and the tab to show it on.
    pub fn problem(&self) -> Option<(super::SettingsTab, &'static str)> {
        if self.palette != self.palette_was && !self.palette.iter().all(|c| super::kit::hex_colour(c).is_some()) {
            return Some((super::SettingsTab::Look, "Custom colours are #rrggbb hex values (e.g. #1a1b26)."));
        }
        let hex = |c: &String| c.trim().is_empty() || super::kit::hex_colour(c).is_some();
        if self.schemes != self.schemes_was && !self.schemes.iter().flatten().all(hex) {
            return Some((super::SettingsTab::Look, "Agent colours are #rrggbb hex values, or empty for the default."));
        }
        if !self.peers.iter().all(|p| full_url(&p.url)) {
            let text = "Enter a full URL starting with http:// or https:// (e.g. http://100.64.0.12:8787).";
            return Some((super::SettingsTab::Bridges, text));
        }
        if self.caps.iter().any(|c| parse_token_cap(c).is_none()) {
            return Some((super::SettingsTab::Agents, "Usage budgets are numbers, like 25M, 500k or 19200000."));
        }
        None
    }
}

/// An http(s) URL with a host, and nothing a command line would split.
pub fn full_url(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    !url.contains(char::is_whitespace) && ["http://", "https://"].iter().any(|p| url.starts_with(p) && url.len() > p.len())
}

/// `orbit://pair?url=…&token=…&label=…` or a `<url> <token>` line (mobile's `parse_pairing`).
pub fn parse_pairing(text: &str) -> Option<Peer> {
    let text = text.trim();
    let mut peer = Peer::default();
    if let Some(query) = text.strip_prefix("orbit://pair?") {
        for (key, value) in query.split('&').filter_map(|kv| kv.split_once('=')) {
            let value = percent_decode(value);
            match key {
                "url" => peer.url = value,
                "token" => peer.token = value,
                "fingerprint" => peer.fingerprint = Some(value),
                "label" => peer.name = value,
                _ => {}
            }
        }
    } else {
        let mut parts = text.split_whitespace();
        peer.url = parts.next().unwrap_or_default().to_owned();
        peer.token = parts.next().unwrap_or_default().to_owned();
    }
    full_url(&peer.url).then_some(peer)
}

/// The link that lets Orbit pair with this computer (mobile's `pairing_link`).
pub fn pairing_link(url: &str, token: &str, fingerprint: Option<&str>) -> String {
    let encode = |s: &str| {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect::<String>()
    };
    let token = if token.is_empty() { String::new() } else { format!("&token={}", encode(token)) };
    let fingerprint = fingerprint.map_or_else(String::new, |pin| format!("&fingerprint={}", encode(pin)));
    format!("orbit://pair?url={}{token}&kind=pc{fingerprint}", encode(url))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(config: &AppConfig, prefs: &Prefs, model: &str) -> Form {
        Form::new(config, prefs, model, std::array::from_fn(|_| "#000000".to_owned()))
    }

    #[test]
    fn pairing_links_and_lines_parse() {
        let p = parse_pairing("orbit://pair?url=http%3A%2F%2F10.0.0.2%3A8787&token=a%20b&label=Work").unwrap();
        assert_eq!((p.url.as_str(), p.token.as_str(), p.name.as_str()), ("http://10.0.0.2:8787", "a b", "Work"));
        assert_eq!(parse_pairing("http://pc:1 tok").unwrap().token, "tok");
        assert!(parse_pairing("nonsense").is_none());
        let fingerprint = "ab".repeat(32);
        let back = parse_pairing(&pairing_link("http://10.0.0.2:8787", "a b", Some(&fingerprint))).unwrap();
        assert_eq!(back.fingerprint, Some(fingerprint));
        assert_eq!((back.url.as_str(), back.token.as_str()), ("http://10.0.0.2:8787", "a b"));
    }

    #[test]
    fn bad_urls_and_budgets_block_saving() {
        let mut f = form(&AppConfig::default(), &Prefs::default(), "");
        assert_eq!(f.problem(), None);
        f.caps[0] = "lots".to_owned();
        assert!(f.problem().is_some());
        f.caps[0] = "25M".to_owned();
        f.palette[0] = "not-a-hex".to_owned();
        assert_eq!(f.problem().map(|(tab, _)| tab), Some(super::super::SettingsTab::Look));
        f.palette[0] = "#000000".to_owned();
        f.add_peer(Peer { url: "pc:8787".into(), ..Peer::default() });
        assert!(f.problem().is_some());
    }

    #[test]
    fn an_untouched_form_changes_nothing_and_edits_are_saved() {
        let mut config = AppConfig::default();
        let mut prefs = Prefs::default();
        let before = toml::to_string(&config).unwrap();
        let mut f = form(&config, &prefs, "sonnet");
        f.apply(&mut config, &mut prefs);
        assert_eq!(toml::to_string(&config).unwrap(), before);

        f.models[1] = " opus ".to_owned();
        f.startup_modes[1] = Some("manual".to_owned());
        f.model_effort = "Max".to_owned();
        f.caps[2] = "500k".to_owned();
        f.locations[0].repo_url = " https://example.com/c.git ".to_owned();
        f.apply(&mut config, &mut prefs);
        assert_eq!(config.default_model_for(BackendKind::Claude).as_deref(), Some("opus"));
        let mut reopened = form(&config, &prefs, "sonnet");
        assert_eq!(reopened.startup_modes[1].as_deref(), Some("manual"));
        reopened.startup_modes[1] = None;
        reopened.apply(&mut config, &mut prefs);
        assert_eq!(config.startup_mode_for(BackendKind::Claude), None);
        assert_eq!(config.effort_for_model("sonnet"), "Max");
        assert_eq!(config.claude_5h_cap, 500_000);
        assert_eq!(config.cloud_repo_url, "https://example.com/c.git");
        assert_eq!(prefs.peers.len(), 1);
    }
}
