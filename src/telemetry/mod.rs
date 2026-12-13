//! Local token analysis adapted from telemetry-ui. The Usage tab owns the scan and filters.

pub(crate) mod data;
mod screens;

use std::sync::mpsc::{self, Receiver, TryRecvError};

use chrono::{DateTime, NaiveDate, Utc};
use egui::{Context, ScrollArea, Ui};

use self::data::{ClaudeData, Provider};
use self::screens::{Analysis, Screen, ScreenState};
use crate::ui::{icons::Icon, menus::settings::kit, style::Tokens, widgets::Btn};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Range {
    #[default]
    All,
    Week,
    Month,
    Custom,
}

impl Range {
    const OPTIONS: [(Self, &'static str); 4] = [
        (Self::All, "All time"),
        (Self::Week, "Last 7 days"),
        (Self::Month, "Last 30 days"),
        (Self::Custom, "Custom"),
    ];
}

#[derive(Default)]
struct Filters {
    provider: Option<Provider>,
    project: String,
    range: Range,
    from: String,
    through: String,
}

impl Filters {
    fn bounds(&self, now: i64) -> Result<(i64, i64), &'static str> {
        let day = |text| {
            NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .ok()
                .and_then(|date| date.and_hms_opt(0, 0, 0))
                .map(|date| date.and_utc().timestamp())
        };
        match self.range {
            Range::All => Ok((i64::MIN, i64::MAX)),
            Range::Week => Ok((now - 7 * 86_400, now + 1)),
            Range::Month => Ok((now - 30 * 86_400, now + 1)),
            Range::Custom => {
                let (Some(from), Some(through)) = (day(self.from.trim()), day(self.through.trim()))
                else {
                    return Err("Enter both dates as YYYY-MM-DD.");
                };
                if from > through {
                    return Err("The start date must be on or before the end date.");
                }
                Ok((from, through + 86_400))
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, t: &Tokens) -> bool {
        let mut changed = false;
        kit::row(ui, |ui| {
            for provider in std::iter::once(None).chain(Provider::LIST.map(Some)) {
                if kit::pill(
                    ui,
                    None,
                    provider.map_or("All providers", Provider::short_label),
                    self.provider == provider,
                    t,
                ) && self.provider != provider
                {
                    self.provider = provider;
                    changed = true;
                }
            }
        });
        kit::row(ui, |ui| {
            for (range, name) in Range::OPTIONS {
                if kit::pill(ui, None, name, self.range == range, t) && self.range != range {
                    self.range = range;
                    changed = true;
                }
            }
        });
        if self.range == Range::Custom {
            changed |= kit::field(ui, "From (UTC)", t, |ui| {
                kit::input(ui, "From (UTC)", &mut self.from, "YYYY-MM-DD", kit::Input::Code, t)
                    .changed()
            });
            changed |= kit::field(ui, "Through (UTC)", t, |ui| {
                kit::input(
                    ui,
                    "Through (UTC)",
                    &mut self.through,
                    "YYYY-MM-DD",
                    kit::Input::Code,
                    t,
                )
                .changed()
            });
        }
        changed
            | kit::input(
                ui,
                "Filter projects",
                &mut self.project,
                "Filter projects",
                kit::Input::Text,
                t,
            )
            .changed()
    }
}

/// Scans native agent transcripts off the UI thread and presents a local usage report.
pub struct Telemetry {
    data: Option<ClaudeData>,
    scan: Option<Receiver<ClaudeData>>,
    error: Option<String>,
    filters: Filters,
    view: ScreenState,
    analysis: Option<Analysis>,
    now: i64,
}

impl Telemetry {
    pub fn new(ctx: &Context) -> Self {
        let mut state = Self {
            data: None,
            scan: None,
            error: None,
            filters: Filters::default(),
            view: ScreenState::default(),
            analysis: None,
            now: Utc::now().timestamp(),
        };
        state.reload(ctx);
        state
    }

    /// Canned usage report for `ACRUX_DEMO` screenshots and headless tests (never scans local files).
    pub fn demo() -> Self {
        use self::data::{Agent, Call, Sess};
        // Fixed reference day (2026-12-13 14:00 UTC) so charts and counts are deterministic.
        let now = 1_797_170_400_i64;
        let models: Vec<String> = vec![
            "claude-sonnet-5-5".into(),
            "gemini-4-neon".into(),
            "gpt-5.4".into(),
            "claude-haiku-5-5".into(),
        ];
        let sessions = vec![
            Sess { id: "s-acrux-01".into(), project: "acrux".into(), title: "ACP reconnect & border morph".into(), provider: Provider::Claude },
            Sess { id: "s-acrux-02".into(), project: "acrux".into(), title: "Usage view layout".into(), provider: Provider::Agy },
            Sess { id: "s-orbit-01".into(), project: "orbit".into(), title: "Audit token telemetry".into(), provider: Provider::Codex },
            Sess { id: "s-docs-01".into(), project: "acrux".into(), title: "Release packaging notes".into(), provider: Provider::Gemini },
        ];
        let agents = vec![
            Agent { id: "s-acrux-01".into(), sub: false, session: 0, agent_type: "main".into(), description: String::new(), category: "main".into(), category_source: "agent type", depth: 0 },
            Agent { id: "a-explore-1".into(), sub: true, session: 0, agent_type: "Explore".into(), description: "Explore: layout borders".into(), category: "Explore".into(), category_source: "tag", depth: 1 },
            Agent { id: "s-acrux-02".into(), sub: false, session: 1, agent_type: "main".into(), description: String::new(), category: "main".into(), category_source: "agent type", depth: 0 },
            Agent { id: "a-review-1".into(), sub: true, session: 1, agent_type: "Review".into(), description: "Review: telemetry pricing".into(), category: "Review".into(), category_source: "tag", depth: 1 },
            Agent { id: "s-orbit-01".into(), sub: false, session: 2, agent_type: "main".into(), description: String::new(), category: "main".into(), category_source: "agent type", depth: 0 },
            Agent { id: "s-docs-01".into(), sub: false, session: 3, agent_type: "main".into(), description: String::new(), category: "main".into(), category_source: "agent type", depth: 0 },
        ];
        let specs: [(i64, u32, u16, u64, u64, u64, u64); 12] = [
            (now - 5 * 86_400 + 3_600, 0, 0, 12_400, 18_000, 145_000, 4_200),
            (now - 4 * 86_400 + 7_200, 1, 3, 6_800, 4_500, 52_000, 2_100),
            (now - 4 * 86_400 + 10_800, 2, 1, 14_200, 0, 118_000, 5_100),
            (now - 3 * 86_400 + 5_400, 4, 2, 16_500, 0, 132_000, 6_400),
            (now - 3 * 86_400 + 14_400, 0, 0, 11_000, 22_000, 210_000, 5_800),
            (now - 2 * 86_400 + 4_200, 2, 1, 18_400, 0, 164_000, 6_900),
            (now - 2 * 86_400 + 12_600, 3, 1, 7_400, 0, 64_000, 2_900),
            (now - 86_400 + 3_600, 4, 2, 19_200, 0, 175_000, 7_300),
            (now - 86_400 + 14_400, 5, 1, 9_600, 0, 82_000, 3_600),
            (now - 14_400, 0, 0, 15_200, 26_000, 268_000, 7_100),
            (now - 7_200, 1, 3, 8_100, 6_000, 74_000, 2_800),
            (now - 1_800, 2, 1, 13_600, 0, 152_000, 5_400),
        ];
        let mut calls = Vec::with_capacity(specs.len());
        for (t, agent, model, input, write_5m, read, output) in specs {
            let mut call = Call { t, agent, model, input, write_5m, read, output, ..Call::default() };
            call.price_it(&models[model as usize]);
            calls.push(call);
        }
        Self {
            data: Some(ClaudeData {
                calls,
                agents,
                sessions,
                models,
                unpriced: Default::default(),
                files: 12,
                bad_lines: 0,
                bad_files: 0,
            }),
            scan: None,
            error: None,
            filters: Filters::default(),
            view: ScreenState::default(),
            analysis: None,
            now,
        }
    }

    pub fn reload(&mut self, ctx: &Context) {
        if self.scan.is_some() {
            return;
        }
        self.error = None;
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new().name("token-analysis".into()).spawn(move || {
            let _ = send.send(data::load_default());
            ctx.request_repaint();
        });
        match worker {
            Ok(_) => self.scan = Some(receive),
            Err(error) => {
                self.error = Some(format!("Could not start the transcript scan. {error}"))
            }
        }
    }

    fn poll(&mut self) {
        let Some(scan) = &self.scan else { return };
        match scan.try_recv() {
            Ok(data) => {
                self.data = Some(data);
                self.now = Utc::now().timestamp();
                self.scan = None;
                self.view.clear_chat();
                self.analysis = None;
            }
            Err(TryRecvError::Disconnected) => {
                self.error = Some("The transcript scan stopped before returning a report.".into());
                self.scan = None;
            }
            Err(TryRecvError::Empty) => (),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, t: &Tokens) {
        self.poll();
        if self.scan.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        ScrollArea::vertical().id_salt("token-analyser").auto_shrink([false; 2]).show(ui, |ui| {
            kit::section_head(ui, t.accent_strong, Icon::Clock, "Token analyser", "Local transcript usage", t);
            kit::row(ui, |ui| {
                if kit::button(ui, Btn::Ghost, Some(Icon::Refresh), "Refresh transcripts", self.scan.is_none(), t) {
                    self.reload(ui.ctx());
                }
            });
            if self.scan.is_some() {
                kit::hint(ui, "Scanning transcripts…", t);
            }
            if let Some(error) = &self.error {
                kit::note(ui, error, t.danger);
            }
            let Some(data) = &self.data else { return };
            if data.bad_lines > 0 || data.bad_files > 0 {
                kit::note(ui, &format!("Skipped {} unreadable records and {} unreadable files or folders.", data.bad_lines, data.bad_files), t.warning);
            }
            if data.calls.is_empty() {
                kit::hint(ui, "No token usage found in local Claude Code, Antigravity, Gemini CLI or Codex transcripts.", t);
                return;
            }
            if self.filters.ui(ui, t) {
                self.view.clear_chat();
                self.analysis = None;
            }
            let bounds = self.filters.bounds(self.now);
            if let Err(error) = bounds {
                kit::note(ui, error, t.warning);
            }
            kit::row(ui, |ui| {
                for screen in Screen::LIST {
                    if kit::pill(ui, None, screen.label(), screen == self.view.screen, t) {
                        self.view.select(screen);
                    }
                }
            });
            let Ok(bounds) = bounds else { return };
            if let Some(session) = self.view.chat() {
                kit::pair(ui, "Chat filter", &screens::chat_title(&data.sessions[session as usize]), t);
                if kit::button(ui, Btn::Ghost, None, "Clear chat filter", true, t) {
                    self.view.clear_chat();
                    self.analysis = None;
                }
            }
            let analysis = self.analysis.get_or_insert_with(|| Analysis::new(data, &self.filters, bounds, self.view.chat()));
            if analysis.empty() {
                kit::hint(ui, "No usage matches these filters.", t);
                return;
            }
            if self.view.show(ui, data, analysis, t) {
                self.analysis = None;
                ui.ctx().request_repaint();
            }
        });
    }
}

fn utc(timestamp: i64, format: &str) -> String {
    DateTime::from_timestamp(timestamp, 0)
        .map(|time| time.format(format).to_string())
        .unwrap_or_default()
}
