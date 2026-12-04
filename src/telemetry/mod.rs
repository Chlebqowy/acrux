//! Agent usage tracking lifted from `~/Projects/telemetry-ui` (Claude Code + Antigravity
//! transcripts: tokens, cost, chats, subagents, categories, over time).
//!
//! * `data.rs` (telemetry-ui `claude.rs`): loader, pricing, categories, aggregation.
//! * `screens.rs` (`claude_ui.rs`): the screens and `ClaudeState`.
//! * `timefilter.rs`, `util.rs`: shared time-range bar, formatting, tables, chart colours.
//! * `buckets.rs` (`rbx.rs`): time-bucket helpers.

#[allow(dead_code)]
mod buckets;
pub mod data;
#[allow(dead_code)]
mod screens;
mod timefilter;
#[allow(dead_code)]
mod util;

use std::sync::Arc;

use data::Provider;
use screens::{ClaudeState, Screen};

/// Chart and accent colours handed in by Sol's theme.
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetryColors {
    /// Categorical series colours, in order.
    pub series: Vec<egui::Color32>,
    pub neutral: egui::Color32,
    pub warning: egui::Color32,
    pub critical: egui::Color32,
}

/// Cost (USD at API list price) and tokens for one provider.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ProviderUsage {
    pub cost_today: f64,
    pub tokens_today: u64,
    pub cost_7d: f64,
    pub tokens_7d: u64,
}

/// Totals for the status bar.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UsageSummary {
    pub claude: ProviderUsage,
    pub gemini: ProviderUsage,
    /// API calls in the whole dataset.
    pub calls: u64,
}

/// The usage view: loads transcripts on a background thread and draws the screens.
pub struct Telemetry {
    state: ClaudeState,
    screen: Screen,
}

impl Telemetry {
    /// Start loading from the default roots (`~/.claude/projects`, Antigravity brain dir).
    /// `SOL_CLAUDE_DIR` / `SOL_AGY_DIR` override them (for tests and screenshots).
    pub fn new(ctx: &egui::Context) -> Self {
        let env_dir = |k| std::env::var_os(k).map(std::path::PathBuf::from);
        let mut state = ClaudeState::new(env_dir("SOL_CLAUDE_DIR"), env_dir("SOL_AGY_DIR"));
        state.reload(ctx);
        Self {
            state,
            screen: Screen::Overview,
        }
    }

    /// Reload every source.
    pub fn reload(&mut self, ctx: &egui::Context) {
        self.state.reload(ctx);
    }

    /// Draw the usage view into `ui` (no full-area background fill: Sol paints its own panel).
    pub fn ui(&mut self, ui: &mut egui::Ui, colors: &TelemetryColors) {
        let shared = util::SeriesColors {
            series: Arc::new(colors.series.clone()),
            neutral: colors.neutral,
            warning: colors.warning,
            critical: colors.critical,
        };
        ui.ctx().data_mut(|d| {
            if shared.series.is_empty() {
                d.remove::<util::SeriesColors>(util::series_id());
            } else {
                d.insert_temp(util::series_id(), shared);
            }
        });
        self.state.poll();
        // Headless screenshots step frames faster than the loader runs: with this set, each
        // frame while loading waits a little so the data can arrive.
        if !self.state.loaded() && std::env::var_os("SOL_USAGE_WAIT").is_some() {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        ui.horizontal_wrapped(|ui| {
            for s in Screen::LIST {
                ui.selectable_value(&mut self.screen, s, s.tab_label());
            }
        });
        ui.separator();
        self.state.ui(ui, self.screen);
    }

    /// Select the detail view of the costliest chat (screenshots).
    pub fn select_costliest_chat(&mut self) {
        self.state.select_costliest_chat();
    }

    /// True once a load finished (data or error).
    pub fn loaded(&self) -> bool {
        self.state.loaded()
    }

    /// Per-provider cost and tokens for today (local time) and the last 7 days.
    /// `None` while loading or when the load failed.
    pub fn summary(&self) -> Option<UsageSummary> {
        let d = self.state.data()?;
        let now = jiff::Timestamp::now();
        let today = now
            .to_zoned(jiff::tz::TimeZone::system())
            .start_of_day()
            .map_or(now.as_second() - 86_400, |z| z.timestamp().as_second());
        let week = now.as_second() - 7 * 86_400;
        let mut s = UsageSummary {
            calls: d.calls.len() as u64,
            ..Default::default()
        };
        for c in d.calls.iter().rev().take_while(|c| c.t >= week) {
            let a = &d.agents[c.agent as usize];
            let u = match d.provider_of(a) {
                Provider::Claude => &mut s.claude,
                _ => &mut s.gemini,
            };
            let tokens: u64 = c.tokens().iter().sum();
            u.cost_7d += c.total_cost();
            u.tokens_7d += tokens;
            if c.t >= today {
                u.cost_today += c.total_cost();
                u.tokens_today += tokens;
            }
        }
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_none_before_load() {
        let t = Telemetry {
            state: ClaudeState::new(None, None),
            screen: Screen::Overview,
        };
        assert!(t.summary().is_none());
    }
}
