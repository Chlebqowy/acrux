//! Acrux's typography: every piece of text the app paints uses one of these roles, a
//! [`TextStyle`] (face, weight, size, tracking, line height) and an [`Ink`] (its colour role,
//! resolved from the theme by [`Tokens::ink`]). The roles are Orbit mobile's choices
//! (`AESTHETIC.md`, `android-egui` drawer/chat/composer); `docs/design/typography.md` explains
//! which role goes where. Don't build a `FontId` or pick a text colour anywhere else.
//!
//! ```
//! # use acrux::{orbit::theme::Theme, ui::{style::Tokens, typography::{Ink, META}}};
//! # let t = Tokens::build(&Theme::deep_space(), None, 0.0, 1.0);
//! # let mut output = egui::Context::default().run_ui(Default::default(), |ui| {
//! let g = META.galley(ui, "2h ago", t.ink(Ink::Muted));
//! assert_eq!(g.text(), "2h ago");
//! # });
//! # output.textures_delta.clear();
//! ```

use egui::Color32;

use super::fonts::{Family::*, TextStyle, Weight::*};
use super::style::Tokens;

// ---------------------------------------------------------------------------------------------
// Display (Space Grotesk): names of things you look for first.

/// The wordmark in the sidebar head (ramp gradient).
pub const BRAND: TextStyle = TextStyle::new(Display, W700, 20.0).tracking(-0.02);
/// The engine name on an empty conversation (ramp gradient).
pub const HERO: TextStyle = TextStyle::new(Display, W700, 26.0).tracking(-0.02);
/// A panel's header ("Inspector").
pub const HEADING: TextStyle = TextStyle::new(Display, W700, 16.0);
/// A card's title ("Plan", "Tools", "Usage").
pub const TITLE: TextStyle = TextStyle::new(Display, W700, 14.0);
/// Uppercase section labels in the sidebar ("SESSIONS", "CLOUD", "COMMANDS"). Upper-case the text.
pub const LABEL: TextStyle = TextStyle::new(Display, W700, 12.0).tracking(0.06);
/// A figure that is the point of its card ("37%").
pub const NUMBER: TextStyle = TextStyle::new(Display, W700, 20.0);
/// Markdown headings inside the conversation.
pub const BODY_HEADING: TextStyle = TextStyle::new(Display, W700, 16.0).line_height(1.4);
/// Initials on a session avatar (white on the avatar's gradient).
pub const INITIALS: TextStyle = TextStyle::new(Display, W700, 12.0);

// ---------------------------------------------------------------------------------------------
// Sans (Inter): reading text and controls.

/// Conversation text (messages, markdown paragraphs).
pub const BODY: TextStyle = TextStyle::new(Sans, W400, 14.0).line_height(1.5);
/// What the user types in the composer.
pub const INPUT: TextStyle = TextStyle::new(Sans, W400, 14.0);
/// Emphasis inside [`BODY`] (markdown bold, the message author).
pub const BODY_STRONG: TextStyle = TextStyle::new(Sans, W600, 14.0).line_height(1.5);
/// The title of a list row (sessions, dropdown options).
pub const ITEM: TextStyle = TextStyle::new(Sans, W500, 13.0);
/// Controls and names: buttons, chips, agent tiles, status chips, subagent names.
pub const CONTROL: TextStyle = TextStyle::new(Sans, W600, 12.0);
/// Short paragraphs inside cards: plan steps, notices, empty states.
pub const TEXT: TextStyle = TextStyle::new(Sans, W400, 12.0).line_height(1.45);
/// The emphasised line among [`TEXT`] (the current plan step).
pub const TEXT_STRONG: TextStyle = TextStyle::new(Sans, W600, 12.0).line_height(1.45);
/// Bold [`TEXT`]: a notice's title.
pub const TEXT_BOLD: TextStyle = TextStyle::new(Sans, W700, 12.0).line_height(1.45);
/// Secondary facts: timestamps, durations, descriptions, counts, hints.
pub const META: TextStyle = TextStyle::new(Sans, W400, 11.0);
/// The second line of an agent tile ("Ready", the model).
pub const CAPTION: TextStyle = TextStyle::new(Sans, W500, 10.5);
/// Upper-case field labels inside cards ("INPUT", "OUTPUT", "5H", "IN"). Upper-case the text.
pub const KICKER: TextStyle = TextStyle::new(Sans, W700, 10.5).tracking(0.06);
/// Pill tags on rows ("Claude") and small percentages.
pub const TAG: TextStyle = TextStyle::new(Sans, W600, 10.5);
/// The tiniest badge ("Alpha" on a tile).
pub const BADGE: TextStyle = TextStyle::new(Sans, W600, 9.5);

// ---------------------------------------------------------------------------------------------
// Mono (JetBrains Mono): things a machine reads back.

/// Code blocks, tool input/output, tool titles, slash commands, URLs.
pub const CODE: TextStyle = TextStyle::new(Mono, W400, 12.0).line_height(1.5);
/// Orbit mobile's one-time sign-in code.
pub const DEVICE_CODE: TextStyle = TextStyle::new(Mono, W700, 16.0).tracking(0.08);
/// One line of code-like text in a row (tool titles, commands, a URL field).
pub const CODE_LINE: TextStyle = TextStyle::new(Mono, W400, 12.0);
/// The name column of a menu row (slash commands, models).
pub const COMMAND: TextStyle = TextStyle::new(Mono, W700, 12.0);
/// `inline code` inside [`BODY`].
pub const CODE_INLINE: TextStyle = TextStyle::new(Mono, W400, 13.0).line_height(1.5);
/// Paths in compact rows and chips (the end of the path stays visible).
pub const PATH: TextStyle = TextStyle::new(Mono, W400, 10.5);
/// The workspace path in its chip (a bit larger: it is the chip's value).
pub const PATH_VALUE: TextStyle = TextStyle::new(Mono, W400, 11.5);

/// A text colour role. Every role reads at 4.5:1 on the panels it is used on (the theme
/// tests check `Primary`, `Muted`, `Accent`, `AccentStrong` and the fills).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// Titles, names, message text, values.
    Primary,
    /// Supporting text: code text, pending steps, chip values that are paths.
    Secondary,
    /// Meta, captions, descriptions, timestamps, done steps, empty states.
    Muted,
    /// Agent-coloured text (the agent's name in the stream).
    Accent,
    /// Interactive accent text: slash commands, links, inline code, open controls.
    AccentStrong,
    /// Text on the primary fill (`fill_grad`: primary buttons, badges, the active step).
    OnFill,
    /// Text on a solid accent.
    OnAccent,
    /// Status: running, connecting.
    Info,
    /// Status: done, listening, added lines.
    Success,
    /// Status: near a limit, unsent message, edits.
    Warning,
    /// Status: failed, at a limit, removed lines.
    Danger,
}

impl Tokens {
    /// The colour of `ink` in this theme (already linked-hue shifted and faded like the rest).
    pub fn ink(&self, ink: Ink) -> Color32 {
        match ink {
            Ink::Primary => self.text,
            Ink::Secondary => self.text2,
            Ink::Muted => self.muted,
            Ink::Accent => self.accent,
            Ink::AccentStrong => self.accent_strong,
            Ink::OnFill => self.on_fill,
            Ink::OnAccent => self.on_accent,
            Ink::Info => self.info,
            Ink::Success => self.success,
            Ink::Warning => self.warning,
            Ink::Danger => self.danger,
        }
    }
}
