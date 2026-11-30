//! Agent usage tracking lifted from `~/Projects/telemetry-ui` (Claude Code + Antigravity
//! transcripts: tokens, cost, chats, subagents, categories, over time).
//!
//! STUB: being lifted separately; the public API below is the contract Acrux's UI uses.

/// Chart and accent colours handed in by Acrux's theme.
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetryColors {
    /// Categorical series colours, in order.
    pub series: Vec<egui::Color32>,
    pub neutral: egui::Color32,
    pub warning: egui::Color32,
    pub critical: egui::Color32,
}

/// The usage view: loads transcripts on a background thread and draws the screens.
pub struct Telemetry {}

impl Telemetry {
    /// Start loading from the default roots (`~/.claude/projects`, Antigravity brain dir).
    pub fn new(ctx: &egui::Context) -> Self {
        let _ = ctx;
        Self {}
    }

    /// Reload every source.
    pub fn reload(&mut self, ctx: &egui::Context) {
        let _ = ctx;
    }

    /// Draw the usage view into `ui` (no full-area background fill: Acrux paints its own panel).
    pub fn ui(&mut self, ui: &mut egui::Ui, colors: &TelemetryColors) {
        let _ = colors;
        ui.label("Usage");
    }
}
