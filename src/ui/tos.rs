//! Terms of Service metadata and AI accuracy/safety notices for agent CLIs and direct APIs.
//!
//! Copied 1:1 from Orbit mobile (`agy-pocket/android-egui/src/tos.rs`).
//! Acrux does not bundle proprietary binaries or proxy accounts; every CLI and direct API key
//! is governed by its respective provider's Terms of Service.

use serde::{Deserialize, Serialize};

use crate::orbit::backend::BackendKind;

pub const AI_WARNING_TITLE: &str = "AI accuracy & safety notice";
pub const AI_WARNING_BODY: &str = "AI models can make mistakes, produce inaccurate or outdated information, generate broken or unsafe code and commands, or favor certain recommendations due to conflicts of interest rather than merit. Always review AI responses before acting on them, and do not rely on them for medical, legal, financial, or safety-critical decisions.";
pub const AI_CHAT_DISCLAIMER: &str = "AI can make mistakes and may favor options due to conflicts of interest rather than merit. Verify important information and code.";

pub const AUTO_MODE_TOS_KEY: &str = "mode:auto";
pub const AUTO_MODE_TITLE: &str = "Enable Auto mode (bypass approvals)?";
pub const AUTO_MODE_SUBTITLE: &str = "Unattended tool & shell execution warning";
pub const AUTO_MODE_POINTS: &[&str] = &[
    "Auto mode automatically approves file edits, shell commands, and tool calls without asking you first.",
    "AI agents can misunderstand instructions and run destructive commands, overwrite files, or expose local data.",
    "You can switch back to manual, accept-edits, or plan mode at any time from the sidebar or mode menu.",
];

/// Direct HTTPS API providers (maps 1:1 to `BackendKind` and Orbit's `ApiProvider`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiProvider {
    #[default]
    Gemini,
    Anthropic,
    OpenAi,
    Kimi,
    Custom,
}

impl ApiProvider {
    pub const ALL: [ApiProvider; 5] = [
        ApiProvider::Gemini,
        ApiProvider::Anthropic,
        ApiProvider::OpenAi,
        ApiProvider::Kimi,
        ApiProvider::Custom,
    ];

    pub fn from_backend(b: BackendKind) -> Self {
        match b {
            BackendKind::Agy => Self::Gemini,
            BackendKind::Claude => Self::Anthropic,
            BackendKind::Codex => Self::OpenAi,
            BackendKind::Kimi => Self::Kimi,
            BackendKind::Local => Self::Custom,
        }
    }

    pub fn backend(self) -> BackendKind {
        match self {
            Self::Gemini => BackendKind::Agy,
            Self::Anthropic => BackendKind::Claude,
            Self::OpenAi => BackendKind::Codex,
            Self::Kimi => BackendKind::Kimi,
            Self::Custom => BackendKind::Local,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Kimi => "kimi",
            Self::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gemini => "Google Gemini API",
            Self::Anthropic => "Anthropic API",
            Self::OpenAi => "OpenAI API",
            Self::Kimi => "Moonshot Kimi API",
            Self::Custom => "Custom OpenAI-compatible API",
        }
    }
}

/// What the user is consenting to before installing a CLI agent or enabling a direct API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TosSubject {
    Cli(BackendKind),
    Api(ApiProvider),
}

/// What should happen immediately after the user agrees to the Terms of Service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TosAction {
    InstallCli { backend: BackendKind, update: bool },
    EnableApi { provider: ApiProvider },
    ReviewOnly,
}

impl TosSubject {
    /// Stable key stored in `Prefs::accepted_tos`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Cli(BackendKind::Agy) => "cli:agy",
            Self::Cli(BackendKind::Claude) => "cli:claude",
            Self::Cli(BackendKind::Codex) => "cli:codex",
            Self::Cli(BackendKind::Kimi) => "cli:kimi",
            Self::Cli(BackendKind::Local) => "cli:local",
            Self::Api(ApiProvider::Gemini) => "api:gemini",
            Self::Api(ApiProvider::Anthropic) => "api:anthropic",
            Self::Api(ApiProvider::OpenAi) => "api:openai",
            Self::Api(ApiProvider::Kimi) => "api:kimi",
            Self::Api(ApiProvider::Custom) => "api:custom",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Cli(BackendKind::Agy) => "Antigravity CLI (Google)",
            Self::Cli(BackendKind::Claude) => "Claude Code (Anthropic)",
            Self::Cli(BackendKind::Codex) => "OpenAI Codex CLI",
            Self::Cli(BackendKind::Kimi) => "Moonshot Kimi API",
            Self::Cli(BackendKind::Local) => "Local LLM",
            Self::Api(ApiProvider::Gemini) => "Google Gemini API",
            Self::Api(ApiProvider::Anthropic) => "Anthropic API",
            Self::Api(ApiProvider::OpenAi) => "OpenAI API",
            Self::Api(ApiProvider::Kimi) => "Moonshot Kimi API",
            Self::Api(ApiProvider::Custom) => "Custom OpenAI-Compatible API",
        }
    }

    pub fn vendor(self) -> &'static str {
        match self {
            Self::Cli(BackendKind::Agy) | Self::Api(ApiProvider::Gemini) => "Google",
            Self::Cli(BackendKind::Claude) | Self::Api(ApiProvider::Anthropic) => "Anthropic",
            Self::Cli(BackendKind::Codex) | Self::Api(ApiProvider::OpenAi) => "OpenAI",
            Self::Cli(BackendKind::Kimi) | Self::Api(ApiProvider::Kimi) => "Moonshot AI",
            Self::Cli(BackendKind::Local) | Self::Api(ApiProvider::Custom) => "Third-party provider",
        }
    }

    pub fn tos_url(self) -> Option<&'static str> {
        match self {
            Self::Cli(BackendKind::Agy) => Some("https://antigravity.google/terms"),
            Self::Cli(BackendKind::Claude) => Some("https://www.anthropic.com/legal/consumer-terms"),
            Self::Cli(BackendKind::Codex) => Some("https://openai.com/policies/terms-of-use/"),
            Self::Cli(BackendKind::Local) => None,
            Self::Cli(BackendKind::Kimi) | Self::Api(ApiProvider::Kimi) => Some("https://platform.moonshot.ai/docs/agreement/modeluse"),
            Self::Api(ApiProvider::Gemini) => Some("https://ai.google.dev/gemini-api/terms"),
            Self::Api(ApiProvider::Anthropic) => Some("https://www.anthropic.com/legal/commercial-terms"),
            Self::Api(ApiProvider::OpenAi) => Some("https://openai.com/policies/business-terms/"),
            Self::Api(ApiProvider::Custom) => None,
        }
    }

    pub fn tos_label(self) -> &'static str {
        match self {
            Self::Cli(BackendKind::Agy) => "Open Google Antigravity Terms",
            Self::Cli(BackendKind::Claude) => "Open Anthropic Terms of Service",
            Self::Cli(BackendKind::Codex) => "Open OpenAI Terms of Use",
            Self::Cli(BackendKind::Local) => "",
            Self::Cli(BackendKind::Kimi) | Self::Api(ApiProvider::Kimi) => "Open Moonshot API Terms",
            Self::Api(ApiProvider::Gemini) => "Open Gemini API Terms",
            Self::Api(ApiProvider::Anthropic) => "Open Anthropic Commercial Terms",
            Self::Api(ApiProvider::OpenAi) => "Open OpenAI API Terms",
            Self::Api(ApiProvider::Custom) => "",
        }
    }

    pub fn summary_points(self) -> &'static [&'static str] {
        match self {
            Self::Cli(BackendKind::Agy) => &[
                "Installs Google's official Antigravity CLI locally on your device.",
                "Your usage and account are governed by the Google Terms of Service and Antigravity Additional Terms.",
                "Acrux is an independent open-source client and is not affiliated with Google.",
            ],
            Self::Cli(BackendKind::Claude) => &[
                "Installs Anthropic's official Claude Code CLI locally on your device without modifying the binary.",
                "Your usage and subscription are governed by Anthropic's Terms of Service and Usage Policy.",
                "Acrux is an independent open-source client and is not affiliated with Anthropic.",
            ],
            Self::Cli(BackendKind::Codex) => &[
                "Installs OpenAI's official Codex CLI locally on your device.",
                "Your usage and account are governed by OpenAI's Terms of Use and Usage Policies.",
                "Acrux is an independent open-source client and is not affiliated with OpenAI.",
            ],
            Self::Cli(BackendKind::Kimi) | Self::Api(ApiProvider::Kimi) => &[
                "Sends chat messages directly from Acrux to Moonshot's official Kimi API using your own API key.",
                "Your API key is stored locally on this device and never sent to a third-party proxy or bridge.",
                "API usage and billing are governed by Moonshot AI's Terms of Service.",
            ],
            Self::Cli(BackendKind::Local) => &[
                "Connects to a local model runtime you manage on your own hardware.",
                "You are responsible for the licences and terms of any models you run.",
            ],
            Self::Api(ApiProvider::Gemini) => &[
                "Sends chat messages directly from Acrux to Google's Gemini API using your own API key.",
                "Your API key is stored locally on this device and never sent to a third-party proxy or bridge.",
                "API usage and billing are governed by the Gemini API Additional Terms of Service.",
            ],
            Self::Api(ApiProvider::Anthropic) => &[
                "Sends chat messages directly from Acrux to Anthropic's Messages API using your own API key.",
                "Your API key is stored locally on this device and never sent to a third-party proxy or bridge.",
                "API usage and billing are governed by Anthropic's Commercial Terms of Service.",
            ],
            Self::Api(ApiProvider::OpenAi) => &[
                "Sends chat messages directly from Acrux to OpenAI's API using your own API key.",
                "Your API key is stored locally on this device and never sent to a third-party proxy or bridge.",
                "API usage and billing are governed by OpenAI's Business / API Terms.",
            ],
            Self::Api(ApiProvider::Custom) => &[
                "Sends chat messages directly from Acrux to the OpenAI-compatible endpoint you configure.",
                "Your API key is stored locally on this device. Remote endpoints must use HTTPS.",
                "You are responsible for complying with your chosen provider's Terms of Service and privacy policy.",
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tos_keys_and_urls_match_orbit_mobile() {
        assert_eq!(TosSubject::Cli(BackendKind::Agy).key(), "cli:agy");
        assert_eq!(TosSubject::Cli(BackendKind::Claude).key(), "cli:claude");
        assert_eq!(TosSubject::Cli(BackendKind::Codex).key(), "cli:codex");
        assert_eq!(TosSubject::Cli(BackendKind::Local).key(), "cli:local");
        assert_eq!(TosSubject::Api(ApiProvider::Gemini).key(), "api:gemini");
        assert_eq!(TosSubject::Api(ApiProvider::Anthropic).key(), "api:anthropic");
        assert_eq!(TosSubject::Api(ApiProvider::OpenAi).key(), "api:openai");
        assert_eq!(TosSubject::Api(ApiProvider::Kimi).key(), "api:kimi");
        assert_eq!(TosSubject::Api(ApiProvider::Custom).key(), "api:custom");
        assert!(TosSubject::Cli(BackendKind::Claude).tos_url().is_some());
        assert!(TosSubject::Api(ApiProvider::Custom).tos_url().is_none());
    }
}
