//! Acrux's own preferences and the open tabs, in `~/.config/acrux-ai/prefs.toml`. Agent settings stay
//! in Orbit Deck's `config.toml` format next to it (`orbit::config::AppConfig`).

use serde::{Deserialize, Serialize};

pub use crate::orbit::remote::peers::Peer;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    #[serde(alias = "buddy")]
    pub pet: Option<super::pet::Pet>,
    /// Set by [`Prefs::demo`]; never stored.
    #[serde(skip)]
    pub ephemeral: bool,
    /// Accent colours and sky follow the active tab's engine; off = Acrux gold everywhere.
    pub per_agent_colors: bool,
    /// Window and launcher icon, in any agent's colours.
    pub app_icon: super::app_icon::AppIcon,
    /// Selecting text copies it, like a terminal.
    pub copy_on_select: bool,
    /// Cards in the conversation's corner when an agent in another tab finishes or waits.
    pub notify_in_app: bool,
    /// Seconds a card stays on screen before it fades out by itself; 0 = until dismissed.
    pub notify_timeout_secs: u32,
    /// Desktop notifications (Windows toasts, libnotify) while Acrux isn't focused.
    pub notify_system: bool,
    /// Reopen the tabs (and their sessions) from last time.
    pub restore_tabs: bool,
    /// Replies are read aloud (the loudspeaker in the composer).
    pub read_aloud: bool,
    /// A dictated message is sent when the speaker stops.
    pub speech_auto_send: bool,
    /// The speech model and the spoken language.
    pub speech: crate::voice::Config,
    /// Continue interrupted turns when reopening the saved sessions.
    pub autoresume: bool,
    /// Written by a restart in place, so the new copy restores the tabs even with
    /// `restore_tabs` off.
    pub restarting: bool,
    /// Manual mode: files on the left, agents as one kind of tab (`ui::manual`).
    pub manual_mode: bool,
    pub show_sidebar: bool,
    pub show_inspector: bool,
    /// The file sidebar, remembered for each mode: an extra in AI mode, the main one in Manual.
    pub show_files_ai: bool,
    pub show_files_manual: bool,
    pub sidebar_width: f32,
    pub inspector_width: f32,
    pub files_width: f32,
    /// The folder the file sidebar was in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub files_dir: String,
    /// The Markdown file pinned to the inspector.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspector_doc: Option<String>,
    /// Keep the mode-switch shortcuts on screen, even while typing.
    pub show_mode_tips: bool,
    /// How panes adjust around floating mode-guide cards (`morph` or `shrink`).
    pub guide_fit: super::fx::GuideFit,
    /// Share of the sidebar's list area that sessions get (commands get the rest).
    pub sidebar_split: f32,
    /// Share of what is below the sessions that cloud gets (commands get the rest).
    pub cloud_split: f32,
    /// The computer's own UI font instead of Acrux's (legacy switch; superseded by `font_mode`).
    pub system_font: bool,
    /// Active font selection (`orbit`, `system`, or `custom` PC-only font set).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_mode: Option<super::font_sets::FontMode>,
    /// Name of the active custom font set when `font_mode == Custom` (PC only).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub active_font_set: String,
    /// User-defined custom font sets (PC only; separate from colour themes).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub font_sets: Vec<super::font_sets::FontSet>,
    /// Visual customisation overrides (shapes, surfaces, borders, sky, scale, accent, speech bubble).
    pub look: super::look::LookPrefs,
    /// Saved user themes, separate from the built-in themes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_themes: Vec<super::custom_themes::CustomTheme>,
    /// Selected entry in `custom_themes`; `None` selects a stock theme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_custom_theme: Option<String>,
    /// Dotfiles used only inside Acrux (`ui::dotfiles`); empty = the usual ones.
    pub dotfiles: String,
    /// Where the whole config is hosted (`orbit::config_host`); empty = the agent setup repo.
    pub config_repo: String,
    pub config_branch: String,
    /// Still sky and decoration, no frost: for slower machines.
    pub fast_effects: bool,
    /// Full, Fast, or flat surfaces. Old files only stored `fast_effects`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects: Option<super::fx::Effects>,
    /// Falling snow overlay; also offered seasonally (`snow.rs`).
    pub snow: bool,
    pub snow_season_offered: bool,
    pub snow_offseason_offered: bool,
    /// Whether skills/tools used lists in chat messages start expanded (`true`) or collapsed (`false`).
    pub expand_tools_by_default: bool,
    /// Which sub-agents are shown when their section follows the settings.
    pub subagent_visibility: super::chat_subagents::SubagentVisibility,
    /// Default collapse and filter for chat message file lists.
    pub files_fold_default: super::chat_fold::FilesFoldMode,
    /// The terminal editor for conversation files.
    pub editor: String,
    /// Settings overrides indexed by the original shortcut.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub shortcuts: std::collections::BTreeMap<String, String>,
    /// Other machines running Orbit's bridge (their tokens included).
    pub peers: Vec<Peer>,
    /// `peers` as last read or written, to tell Meissa's changes from this app's.
    #[serde(skip)]
    peers_seen: Vec<Peer>,
    /// Recently opened files shown in the file manager toolbar.
    pub recent_files: Vec<String>,
    /// The repository chosen for a folder in the Git tab, where that isn't the folder's own.
    pub git_repos: std::collections::BTreeMap<String, String>,
    /// Repositories chosen there before, newest first.
    pub recent_repos: Vec<String>,
    /// Commands app tabs started, newest first (the app picker offers them again).
    pub recent_apps: Vec<String>,
    /// Linux: Acrux's window on X11 (XWayland), so app tabs can hold other apps' windows.
    /// Read at startup.
    pub run_on_x11: bool,
    /// Record what terminal tabs print to `terminal.log` (Settings → About).
    pub terminal_log: bool,
    /// Terms of Service & safety consent keys the user has accepted (`cli:claude`, `api:anthropic`, `mode:auto`, ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepted_tos: Vec<String>,
    /// Announcements the user closed or used (`ui::news`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dismissed_news: Vec<String>,
    pub tabs: Vec<SavedTab>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parked_sessions: Vec<SavedTab>,
    pub active: usize,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            ephemeral: false,
            pet: None,
            per_agent_colors: true,
            app_icon: Default::default(),
            copy_on_select: true,
            notify_in_app: true,
            notify_timeout_secs: 10,
            notify_system: true,
            restore_tabs: true,
            read_aloud: false,
            speech_auto_send: true,
            speech: Default::default(),
            autoresume: false,
            restarting: false,
            manual_mode: false,
            show_sidebar: true,
            show_inspector: true,
            show_files_ai: false,
            show_files_manual: true,
            sidebar_width: super::sidebar::WIDTH,
            inspector_width: super::sidebar::WIDTH,
            files_width: super::sidebar::WIDTH,
            files_dir: String::new(),
            inspector_doc: None,
            show_mode_tips: true,
            guide_fit: super::fx::GuideFit::Morph,
            sidebar_split: 0.45,
            cloud_split: 0.5,
            system_font: false,
            font_mode: None,
            active_font_set: String::new(),
            font_sets: Vec::new(),
            look: super::look::LookPrefs::default(),
            custom_themes: Vec::new(),
            active_custom_theme: None,
            dotfiles: String::new(),
            config_repo: String::new(),
            config_branch: crate::orbit::config_host::DEFAULT_BRANCH.to_owned(),
            fast_effects: false,
            effects: None,
            snow: false,
            snow_season_offered: cfg!(test),
            snow_offseason_offered: false,
            expand_tools_by_default: false,
            subagent_visibility: Default::default(),
            files_fold_default: Default::default(),
            editor: "auto".to_owned(),
            shortcuts: Default::default(),
            peers: Vec::new(),
            peers_seen: Vec::new(),
            recent_files: Vec::new(),
            git_repos: Default::default(),
            recent_repos: Vec::new(),
            recent_apps: Vec::new(),
            run_on_x11: false,
            terminal_log: false,
            accepted_tos: Vec::new(),
            dismissed_news: Vec::new(),
            tabs: Vec::new(),
            parked_sessions: Vec::new(),
            active: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    /// `agent`, `usage`, `editor`, `terminal`, `files`, or `app` (its command line in `path`,
    /// its folder in `cwd`).
    pub kind: String,
    pub backend: String,
    pub cwd: String,
    pub session_id: Option<String>,
    pub path: Option<String>,
    pub title: Option<String>,
    pub pinned: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer_url: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub draft: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub stash: String,
    pub interrupted: bool,
    /// A restart stopped this turn: continue it, whatever `autoresume` says.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cut_off: bool,
    pub waiting_for_input: bool,
    /// Fallback queued prompts for tabs closed before receiving a real session ID.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<String>,
}

impl Prefs {
    /// Whether the file sidebar is docked in the current mode.
    pub fn show_files(&self) -> bool {
        if self.manual_mode { self.show_files_manual } else { self.show_files_ai }
    }

    pub fn set_show_files(&mut self, show: bool) {
        if self.manual_mode {
            self.show_files_manual = show;
        } else {
            self.show_files_ai = show;
        }
    }

    pub fn has_accepted_tos(&self, key: &str) -> bool {
        self.accepted_tos.iter().any(|k| k == key)
    }

    pub fn accept_tos(&mut self, key: &str) {
        if !self.has_accepted_tos(key) {
            self.accepted_tos.push(key.to_owned());
        }
    }

    /// The chosen effects mode. Until one is chosen: Full, or None where the processor would have
    /// to draw them.
    pub fn effects(&self) -> super::fx::Effects {
        use super::fx::Effects;
        self.effects.unwrap_or(match () {
            () if self.fast_effects => Effects::Fast,
            () if super::pace::software() => Effects::None,
            () => Effects::Full,
        })
    }

    /// Active font mode (migrates legacy `system_font = true` when `font_mode` isn't set).
    pub fn font_mode(&self) -> super::font_sets::FontMode {
        let mode = self.font_mode.unwrap_or(if self.system_font {
            super::font_sets::FontMode::System
        } else {
            super::font_sets::FontMode::Orbit
        });
        if mode.is_pc_only() && !super::font_sets::SUPPORTED {
            super::font_sets::FontMode::Orbit
        } else {
            mode
        }
    }

    /// The currently selected custom font set (PC only).
    pub fn current_font_set(&self) -> Option<&super::font_sets::FontSet> {
        self.font_sets
            .iter()
            .find(|s| s.name == self.active_font_set)
            .or_else(|| self.font_sets.first())
    }

    fn path() -> Option<std::path::PathBuf> {
        crate::config_dir().map(|d| d.join("prefs.toml"))
    }

    pub fn load() -> Self {
        let mut prefs = Self::stored().unwrap_or_default();
        prefs.peers_seen.clone_from(&prefs.peers);
        prefs
    }

    fn stored() -> Option<Self> {
        let text = std::fs::read_to_string(Self::path()?).ok()?;
        toml::from_str(&text).ok()
    }

    /// Takes in the peers another process (Meissa) saved since this one last looked.
    pub fn sync_peers(&mut self) {
        if self.ephemeral {
            return;
        }
        // Or a queued write of our own would look like their change.
        if let Err(error) = Self::flush() { eprintln!("{error}"); }
        let Some(stored) = Self::stored() else { return };
        self.peers = crate::orbit::remote::peers::merge(&self.peers_seen, &self.peers, &stored.peers);
        self.peers_seen.clone_from(&self.peers);
    }

    /// Defaults that [`Prefs::save`] never writes: demo runs and tests leave the user's file alone.
    /// `ACRUX_DEMO_EFFECTS=full|fast|none` picks the effects mode (screenshots, measurements).
    pub fn demo() -> Self {
        let effects = std::env::var("ACRUX_DEMO_EFFECTS").ok().and_then(|v| match v.as_str() {
            "full" => Some(super::fx::Effects::Full),
            "fast" => Some(super::fx::Effects::Fast),
            "none" => Some(super::fx::Effects::None),
            _ => None,
        });
        Self { ephemeral: true, effects, ..Self::default() }
    }

    pub fn save(&mut self) {
        if self.ephemeral {
            return;
        }
        self.sync_peers();
        if let Err(error) = self.write() { eprintln!("{error}"); }
    }

    pub(crate) fn save_checked(&mut self) -> Result<(), String> {
        if self.ephemeral { return Ok(()); }
        self.sync_peers();
        self.write()?;
        Self::flush()
    }

    fn write(&self) -> Result<(), String> {
        if self.ephemeral { return Ok(()); }
        let path = Self::path().ok_or("No config folder")?;
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(tx) = prefs_writer() {
            tx.send(SaveMsg::Write { path, text }).map_err(|_| "Preferences writer stopped".into())
        } else {
            crate::file_io::write_settings::<Self>(&path, &text)
        }
    }

    /// Read-modify-write helper for Meissa (and other callers that only own a slice of `prefs.toml`).
    /// A file that can't be read is left alone rather than overwritten with defaults.
    pub fn update(f: impl FnOnce(&mut Self)) -> Result<(), String> {
        let path = Self::path().ok_or("No config folder")?;
        let mut prefs: Self = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| format!("prefs.toml is not readable: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(format!("Could not read prefs.toml: {e}")),
        };
        f(&mut prefs);
        prefs.write()?;
        Self::flush()
    }

    /// Replaces only the peers in the stored file (for Meissa, which owns nothing else in it).
    /// A file that can't be read is left alone rather than overwritten with defaults.
    pub fn save_peers(peers: &[Peer]) -> Result<(), String> {
        Self::update(|prefs| prefs.peers = peers.to_vec())
    }

    /// Waits for any queued background `prefs.toml` writes to finish (called on shutdown).
    pub fn flush() -> Result<(), String> {
        let Some(tx) = prefs_writer() else { return Ok(()) };
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
        tx.send(SaveMsg::Flush(done_tx)).map_err(|_| "Preferences writer stopped")?;
        done_rx.recv_timeout(std::time::Duration::from_secs(2))
            .map_err(|_| "Preferences save not confirmed")?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_save_preserves_invalid_files_and_reports_failures() {
        if crate::test_profile::isolated(|_, _| {}) { return; }
        let path = Prefs::path().unwrap();
        let mut prefs = Prefs::default();
        prefs.save_checked().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        }
        std::fs::write(&path, "broken = [").unwrap();
        assert!(prefs.save_checked().is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "broken = [");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(prefs.save_checked().is_err());
    }

    #[test]
    fn startup_preferences_preserve_parked_conversations_and_load_older_files() {
        let legacy: Prefs = toml::from_str("restore_tabs = true\nactive = 0").unwrap();
        assert!(legacy.restore_tabs);
        assert!(!legacy.autoresume);
        assert!(legacy.parked_sessions.is_empty());

        let saved = Prefs {
            autoresume: true,
            parked_sessions: vec![SavedTab {
                kind: "agent".into(),
                backend: "claude".into(),
                session_id: Some("session-id".into()),
                title: Some("Background work".into()),
                draft: "come back to this".into(),
                stash: "another draft".into(),
                interrupted: true,
                waiting_for_input: true,
                ..Default::default()
            }],
            ..legacy
        };
        let restored: Prefs = toml::from_str(&toml::to_string(&saved).unwrap()).unwrap();
        assert_eq!(restored, saved);
    }
}

enum SaveMsg {
    Write { path: std::path::PathBuf, text: String },
    Flush(std::sync::mpsc::SyncSender<Result<(), String>>),
}

fn prefs_writer() -> Option<&'static std::sync::mpsc::Sender<SaveMsg>> {
    static TX: std::sync::OnceLock<Option<std::sync::mpsc::Sender<SaveMsg>>> = std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<SaveMsg>();
        std::thread::Builder::new()
            .name("acrux-prefs-writer".into())
            .spawn(move || {
                let mut last = Ok(());
                while let Ok(msg) = rx.recv() {
                    let mut latest: Option<(std::path::PathBuf, String)> = None;
                    let mut flushers = Vec::new();
                    match msg {
                        SaveMsg::Write { path, text } => latest = Some((path, text)),
                        SaveMsg::Flush(done) => flushers.push(done),
                    }
                    // Coalesce bursty writes (e.g. dragging sidebar split or opening tabs).
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            SaveMsg::Write { path, text } => latest = Some((path, text)),
                            SaveMsg::Flush(done) => flushers.push(done),
                        }
                    }
                    if let Some((path, text)) = latest {
                        last = crate::file_io::write_settings::<Prefs>(&path, &text);
                        if let Err(error) = &last { eprintln!("{error}"); }
                    }
                    for done in flushers {
                        let _ = done.send(last.clone());
                    }
                }
            })
            .ok()
            .map(|_| tx)
    })
    .as_ref()
}

#[cfg(test)]
mod conversation_prefs_tests {
    use super::*;
    use crate::ui::{chat_fold::FilesFoldMode, chat_subagents::SubagentVisibility};

    #[test]
    fn conversation_preferences_round_trip_in_toml() {
        let defaults: Prefs = toml::from_str("").unwrap();
        assert_eq!(defaults.files_fold_default, FilesFoldMode::CollapsedChangedOnly);
        assert_eq!(defaults.subagent_visibility, SubagentVisibility::ActiveOrIdle);

        let saved: Prefs = toml::from_str("files_fold_default = \"expanded\"\nsubagent_visibility = \"active-only\"").unwrap();
        let reloaded: Prefs = toml::from_str(&toml::to_string(&saved).unwrap()).unwrap();
        assert_eq!(reloaded.files_fold_default, FilesFoldMode::Expanded);
        assert_eq!(reloaded.subagent_visibility, SubagentVisibility::ActiveOnly);
    }
}
