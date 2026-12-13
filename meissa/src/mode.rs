//! Acrux's mode system adapted to Meissa's four panes (Composer, Conversation, Sidebar, Inspector)
//! plus Settings. The active [`Mode`] is always derived from the current state, never tracked
//! separately, so focus and mode cannot disagree.

use acrux::orbit::state::{AppState, FocusPane};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Composer,
    Conversation,
    Sidebar,
    Inspector,
    Settings,
}

impl Mode {
    /// Derive the active mode from `state`.
    pub fn of(state: &AppState) -> Self {
        if state.show_settings {
            return Self::Settings;
        }
        match state.focus {
            FocusPane::Composer => Self::Composer,
            FocusPane::Stream => Self::Conversation,
            FocusPane::Sidebar => Self::Sidebar,
            FocusPane::Inspector => Self::Inspector,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Composer => "Composer",
            Self::Conversation => "Conversation",
            Self::Sidebar => "Sidebar",
            Self::Inspector => "Inspector",
            Self::Settings => "Settings",
        }
    }

    /// Short mode-specific key hints shown in the mode guide bar.
    pub fn guide(self) -> &'static str {
        match self {
            Self::Composer => {
                "Ctrl+L composer · Ctrl+Shift+M conversation · Ctrl+B sidebar · Ctrl+I inspector · Ctrl+, settings"
            }
            Self::Conversation => {
                "↑↓/jk scroll · g/G top/end · [/] tool · o toggle · t thought · c copy · y/a/n permit · i/Esc composer"
            }
            Self::Sidebar => {
                "1-6 section · ←→/hl/Tab section · ↑↓/jk row · Enter open · n new · s sync · c save · i/Esc composer"
            }
            Self::Inspector => {
                "↑↓/jk tool · Enter/Space toggle · r refresh limits · i/Esc composer"
            }
            Self::Settings => {
                "Tab/1-6 page · ↑↓/jk row · ←→/hl adjust · Enter edit · Esc close"
            }
        }
    }

    /// Enter `self`, unhiding the sidebar or inspector when needed.
    pub fn enter(self, state: &mut AppState) {
        match self {
            Self::Composer => state.focus = FocusPane::Composer,
            Self::Conversation => state.focus = FocusPane::Stream,
            Self::Sidebar => {
                if !state.show_sidebar {
                    state.toggle_sidebar();
                }
                state.focus = FocusPane::Sidebar;
            }
            Self::Inspector => {
                if !state.show_inspector {
                    state.toggle_inspector();
                }
                state.focus = FocusPane::Inspector;
            }
            Self::Settings => {
                state.show_settings = true;
            }
        }
    }

    /// Parse Acrux's `/<name>-mode` commands.
    pub fn from_slash(cmd: &str) -> Option<Self> {
        match cmd {
            "/composer-mode" => Some(Self::Composer),
            "/conversation-mode" => Some(Self::Conversation),
            "/sidebar-mode" => Some(Self::Sidebar),
            "/inspector-mode" => Some(Self::Inspector),
            _ => None,
        }
    }

    /// Whether the mode guide strip should be shown for this mode and preference.
    pub fn show_guide(self, keep_tips: bool) -> bool {
        match self {
            Self::Composer => keep_tips,
            Self::Conversation | Self::Sidebar | Self::Inspector => true,
            Self::Settings => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acrux::orbit::config::AppConfig;

    #[test]
    fn mode_tracks_focus_and_unhides_panes() {
        let mut s = AppState::new(".".into(), AppConfig::default());
        assert_eq!(Mode::of(&s), Mode::Composer);

        s.show_sidebar = false;
        Mode::Sidebar.enter(&mut s);
        assert!(s.show_sidebar);
        assert_eq!(Mode::of(&s), Mode::Sidebar);

        s.show_inspector = false;
        Mode::Inspector.enter(&mut s);
        assert!(s.show_inspector);
        assert_eq!(Mode::of(&s), Mode::Inspector);

        Mode::Conversation.enter(&mut s);
        assert_eq!(Mode::of(&s), Mode::Conversation);

        s.show_settings = true;
        assert_eq!(Mode::of(&s), Mode::Settings);
    }

    #[test]
    fn slash_commands_resolve_modes() {
        assert_eq!(Mode::from_slash("/composer-mode"), Some(Mode::Composer));
        assert_eq!(Mode::from_slash("/conversation-mode"), Some(Mode::Conversation));
        assert_eq!(Mode::from_slash("/sidebar-mode"), Some(Mode::Sidebar));
        assert_eq!(Mode::from_slash("/inspector-mode"), Some(Mode::Inspector));
        assert_eq!(Mode::from_slash("/terminal-mode"), None);
    }
}
