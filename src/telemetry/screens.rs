//! Claude Code and Gemini (`agy`) token usage screens.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc;

use egui::{Align2, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use egui_plot::{Bar, BarChart, Legend, Plot, PlotPoint, Text, uniform_grid_spacer};

use super::data::{self as claude, AgentRow, Call, ClaudeData, Provider, TOKEN_KINDS, Tot};
use super::buckets::{Gran, bucket_edges, bucket_label};
use super::timefilter::TimeFilter;
use super::util::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Overview,
    Chats,
    Breakdown,
    Agents,
    OverTime,
}

impl Screen {
    pub const LIST: [Screen; 5] = [
        Screen::Overview,
        Screen::Chats,
        Screen::Breakdown,
        Screen::Agents,
        Screen::OverTime,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Screen::Overview => "Usage overview",
            Screen::Chats => "Per chat",
            Screen::Breakdown => "By category",
            Screen::Agents => "Per subagent",
            Screen::OverTime => "Usage over time",
        }
    }
    /// Short label for the compact tab row.
    pub fn tab_label(self) -> &'static str {
        match self {
            Screen::Overview => "Overview",
            Screen::Chats => "Chats",
            Screen::Breakdown => "Categories",
            Screen::Agents => "Subagents",
            Screen::OverTime => "Over time",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Dim {
    Category,
    Provider,
    AgentType,
    Model,
    Project,
    Session,
    Agent,
}

impl Dim {
    const LIST: [Dim; 7] = [
        Dim::Category,
        Dim::Provider,
        Dim::AgentType,
        Dim::Model,
        Dim::Project,
        Dim::Session,
        Dim::Agent,
    ];
    fn label(self) -> &'static str {
        match self {
            Dim::Category => "Category",
            Dim::Provider => "Provider",
            Dim::AgentType => "Agent type",
            Dim::Model => "Model",
            Dim::Project => "Project",
            Dim::Session => "Session",
            Dim::Agent => "Agent",
        }
    }
    fn key(self, d: &ClaudeData, c: &Call) -> String {
        let a = &d.agents[c.agent as usize];
        match self {
            Dim::Category => a.category.clone(),
            Dim::Provider => d.provider_of(a).label().to_string(),
            Dim::AgentType => a.agent_type.clone(),
            Dim::Model => d.models[c.model as usize].clone(),
            Dim::Project => d.project_of(a).to_string(),
            Dim::Session => d.session_label(a),
            Dim::Agent => {
                if a.sub {
                    format!(
                        "{} [{}]",
                        if a.description.is_empty() {
                            &a.id
                        } else {
                            &a.description
                        },
                        &a.id[..a.id.len().min(6)]
                    )
                } else {
                    format!("main thread · {}", d.session_label(a))
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Metric {
    Cost,
    Tokens,
}

impl Metric {
    fn of(self, t: &Tot) -> f64 {
        match self {
            Metric::Cost => t.total_cost(),
            Metric::Tokens => t.total_tokens() as f64,
        }
    }
    fn parts(self, t: &Tot) -> [f64; 4] {
        match self {
            Metric::Cost => t.cost,
            Metric::Tokens => t.tokens.map(|x| x as f64),
        }
    }
    fn fmt(self, x: f64) -> String {
        match self {
            Metric::Cost => fmt_usd(x),
            Metric::Tokens => fmt_tokens(x.max(0.0) as u64),
        }
    }
}

struct Group {
    name: String,
    tot: Tot,
    children: Vec<(String, Tot)>,
}

type GroupKey = (
    i64,
    i64,
    Option<Provider>,
    Option<String>,
    Option<u32>,
    Dim,
    Option<Dim>,
);

pub struct ClaudeState {
    load: Option<mpsc::Receiver<Result<ClaudeData, String>>>,
    data: Option<ClaudeData>,
    error: Option<String>,
    pub root: PathBuf,
    pub agy_root: PathBuf,
    time: TimeFilter,
    provider: Option<Provider>,
    project: Option<String>,
    dim1: Dim,
    dim2: Option<Dim>,
    metric: Metric,
    expanded: HashSet<String>,
    groups: Option<(GroupKey, Vec<Group>)>,
    agent_sort: Sort,
    search: String,
    include_main: bool,
    gran: Gran,
    time_metric: Metric,
    status: String,
    /// Selected chat (session index): limits every AI usage screen to it.
    chat: Option<u32>,
    chat_search: String,
    chat_sort: Sort,
}

impl ClaudeState {
    pub fn new(root: Option<PathBuf>, agy_root: Option<PathBuf>) -> Self {
        Self {
            load: None,
            data: None,
            error: None,
            root: root.unwrap_or_else(claude::default_root),
            agy_root: agy_root.unwrap_or_else(claude::default_agy_root),
            time: TimeFilter::new("claude", false),
            provider: None,
            project: None,
            dim1: Dim::Category,
            dim2: Some(Dim::Agent),
            metric: Metric::Cost,
            expanded: HashSet::new(),
            groups: None,
            agent_sort: Sort::new(3, true),
            search: String::new(),
            include_main: false,
            gran: Gran::Auto,
            time_metric: Metric::Cost,
            status: String::new(),
            chat: None,
            chat_search: String::new(),
            chat_sort: Sort::new(0, true),
        }
    }

    pub fn reload(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let root = self.root.clone();
        let agy_root = self.agy_root.clone();
        std::thread::spawn(move || {
            let _ = tx.send(claude::load_all(Some(&root), Some(&agy_root)));
            ctx.request_repaint();
        });
        self.load = Some(rx);
        self.groups = None;
    }

    /// Screenshot mode: open the detail view of the chat that cost the most.
    pub fn select_costliest_chat(&mut self) {
        let Some(d) = &self.data else { return };
        let mut cost: HashMap<u32, f64> = HashMap::new();
        for c in &d.calls {
            *cost.entry(d.agents[c.agent as usize].session).or_default() += c.total_cost();
        }
        self.chat = cost
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(s, _)| s);
        self.groups = None;
    }

    /// The loaded dataset, if any.
    pub fn data(&self) -> Option<&ClaudeData> {
        self.data.as_ref()
    }

    pub fn loaded(&self) -> bool {
        self.load.is_none() && (self.data.is_some() || self.error.is_some())
    }

    pub fn poll(&mut self) {
        if let Some(rx) = &self.load
            && let Ok(r) = rx.try_recv()
        {
            match r {
                Ok(d) => {
                    self.data = Some(d);
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            }
            self.load = None;
            self.groups = None;
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, screen: Screen) {
        self.poll();
        let ctx = ui.ctx().clone();
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Reload")
                .on_hover_text("Transcripts grow while you work; reload to pick up new calls.")
                .clicked()
            {
                self.reload(&ctx);
            }
            if ui
                .button("Claude folder…")
                .on_hover_text(self.root.display().to_string())
                .clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .set_directory(&self.root)
                    .pick_folder()
            {
                self.root = p;
                self.reload(&ctx);
            }
            if ui
                .button("Agy folder…")
                .on_hover_text(self.agy_root.display().to_string())
                .clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .set_directory(&self.agy_root)
                    .pick_folder()
            {
                self.agy_root = p;
                self.reload(&ctx);
            }
            if self.load.is_some() {
                ui.spinner();
                ui.label("Reading transcripts…");
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(critical(ui), format!("✖ {e}"));
        }
        let Some(d) = self.data.take() else {
            if self.load.is_none() && self.error.is_none() {
                self.reload(&ctx);
            }
            return;
        };
        self.body(ui, &d, screen);
        self.data = Some(d);
    }

    fn body(&mut self, ui: &mut Ui, d: &ClaudeData, screen: Screen) {
        self.time.ui(ui, d.bounds);
        let prev_provider = self.provider;
        let projects: BTreeSet<&str> = d
            .sessions
            .iter()
            .filter(|s| self.provider.is_none_or(|p| s.provider == p))
            .map(|s| s.project.as_str())
            .collect();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Provider").strong());
            ui.selectable_value(&mut self.provider, None, "All");
            for pr in Provider::LIST {
                ui.selectable_value(&mut self.provider, Some(pr), pr.short_label());
            }
            ui.separator();
            ui.label(RichText::new("Project").strong());
            egui::ComboBox::from_id_salt("claude-project")
                .selected_text(self.project.as_deref().unwrap_or("All projects"))
                .width(280.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.project, None, "All projects");
                    for p in &projects {
                        ui.selectable_value(&mut self.project, Some(p.to_string()), *p);
                    }
                });
            ui.label(
                RichText::new(format!(
                    "{} files · {} API calls · {} sessions · {} subagents",
                    fmt_int(d.files as i64),
                    fmt_int(d.calls.len() as i64),
                    fmt_int(d.sessions.len() as i64),
                    fmt_int(d.agents.iter().filter(|a| a.sub).count() as i64)
                ))
                .weak(),
            );
        });
        if self.provider != prev_provider {
            if let Some(si) = self.chat
                && self
                    .provider
                    .is_some_and(|p| d.sessions[si as usize].provider != p)
            {
                self.chat = None;
            }
            self.groups = None;
        }
        if let Some(si) = self.chat {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Chat").strong());
                let s = &d.sessions[si as usize];
                ui.label(RichText::new(chat_title(s)).color(ui.visuals().hyperlink_color))
                    .on_hover_text(format!("{}\n{}\n{}", s.provider.label(), s.project, s.id));
                if ui.small_button("✕ show all chats").clicked() {
                    self.chat = None;
                }
            });
        }
        ui.separator();

        let (from, to) = self.time.range(d.bounds);
        let provider = self.provider;
        let project = self.project.clone();
        let chat = self.chat;
        let in_filter = |c: &Call| {
            let a = &d.agents[c.agent as usize];
            provider.is_none_or(|pr| d.provider_of(a) == pr)
                && project.as_deref().is_none_or(|p| d.project_of(a) == p)
                && chat.is_none_or(|ch| a.session == ch)
        };
        let lo = d.calls.partition_point(|c| c.t < from);
        let hi = d.calls.partition_point(|c| c.t < to);
        let calls: Vec<&Call> = d.calls[lo..hi].iter().filter(|c| in_filter(c)).collect();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match screen {
                Screen::Overview => self.overview_ui(ui, d, &calls),
                Screen::Chats => self.chats_ui(ui, d, &calls, (from, to)),
                Screen::Breakdown => self.breakdown_ui(ui, d, &calls, (from, to)),
                Screen::Agents => self.agents_ui(ui, d, (from, to)),
                Screen::OverTime => self.over_time_ui(ui, d, &calls, (from, to)),
            });
    }

    // ------------------------------------------------------------ Overview

    fn overview_ui(&mut self, ui: &mut Ui, d: &ClaudeData, calls: &[&Call]) {
        let mut all = Tot::default();
        let mut main = Tot::default();
        let mut sub = Tot::default();
        let mut sessions = HashSet::new();
        let mut subagents = HashSet::new();
        let mut by_model: BTreeMap<u16, Tot> = BTreeMap::new();
        for c in calls {
            let a = &d.agents[c.agent as usize];
            all.add(c);
            if a.sub {
                sub.add(c);
                subagents.insert(c.agent);
            } else {
                main.add(c);
            }
            sessions.insert(a.session);
            by_model.entry(c.model).or_default().add(c);
        }
        if all.calls == 0 {
            ui.label("No API calls in this range.");
            return;
        }
        tiles(
            ui,
            &[
                (
                    "Estimated API cost",
                    fmt_usd(all.total_cost()),
                    "at API list prices".into(),
                ),
                (
                    "Tokens",
                    fmt_tokens(all.total_tokens()),
                    format!("{} output", fmt_tokens(all.tokens[3])),
                ),
                (
                    "API calls",
                    fmt_int(all.calls as i64),
                    format!("{} sessions", fmt_int(sessions.len() as i64)),
                ),
                (
                    "Subagents",
                    fmt_int(subagents.len() as i64),
                    format!(
                        "{} of cost",
                        fmt_pct(ratio(sub.total_cost(), all.total_cost()))
                    ),
                ),
                (
                    "Cache hit rate",
                    fmt_pct(all.cache_hit()),
                    "prompt tokens read from cache".into(),
                ),
            ],
        );

        ui.add_space(10.0);
        ui.heading("Main thread vs subagents");
        egui::Grid::new("c-split")
            .num_columns(8)
            .striped(true)
            .spacing([26.0, 6.0])
            .show(ui, |ui| {
                for h in [
                    "",
                    "Calls",
                    "Input",
                    "Cache write",
                    "Cache read",
                    "Output",
                    "Est. cost",
                    "Share of cost",
                ] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for (name, t) in [
                    ("Main threads", &main),
                    ("Subagents", &sub),
                    ("Total", &all),
                ] {
                    ui.label(RichText::new(name).strong());
                    ui.label(fmt_int(t.calls as i64));
                    for k in 0..4 {
                        ui.label(fmt_tokens(t.tokens[k]));
                    }
                    ui.label(fmt_usd(t.total_cost()));
                    ui.label(fmt_pct(ratio(t.total_cost(), all.total_cost())));
                    ui.end_row();
                }
            });

        ui.add_space(10.0);
        ui.heading("By token type");
        egui::Grid::new("c-kinds")
            .num_columns(4)
            .striped(true)
            .spacing([26.0, 6.0])
            .show(ui, |ui| {
                for h in ["Token type", "Tokens", "Est. cost", "Share of cost"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for k in 0..4 {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 2.0, series(ui, k));
                        ui.label(TOKEN_KINDS[k]);
                    });
                    ui.label(fmt_u(all.tokens[k]));
                    ui.label(fmt_usd(all.cost[k]));
                    ui.label(fmt_pct(ratio(all.cost[k], all.total_cost())));
                    ui.end_row();
                }
                ui.label("of which thinking (in output)");
                ui.label(fmt_u(all.thinking));
                ui.label("");
                ui.label("");
                ui.end_row();
            });

        ui.add_space(10.0);
        ui.heading("By model");
        egui::Grid::new("c-models")
            .num_columns(6)
            .striped(true)
            .spacing([26.0, 6.0])
            .show(ui, |ui| {
                for h in [
                    "Model",
                    "Calls",
                    "Tokens",
                    "Output",
                    "Est. cost",
                    "Share of cost",
                ] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                let mut models: Vec<(&u16, &Tot)> = by_model.iter().collect();
                models.sort_by(|a, b| b.1.total_cost().total_cmp(&a.1.total_cost()));
                for (m, t) in models {
                    let name = &d.models[*m as usize];
                    ui.label(if d.unpriced.contains(name) {
                        format!("{name} (no price)")
                    } else {
                        name.clone()
                    });
                    ui.label(fmt_int(t.calls as i64));
                    ui.label(fmt_tokens(t.total_tokens()));
                    ui.label(fmt_tokens(t.tokens[3]));
                    ui.label(fmt_usd(t.total_cost()));
                    ui.label(fmt_pct(ratio(t.total_cost(), all.total_cost())));
                    ui.end_row();
                }
            });

        ui.add_space(12.0);
        ui.label(
            RichText::new(
                "Cost is an estimate at first-party API list prices (Claude fast mode = 2×). On a subscription you are not \
                 billed per token, so read it as relative weight. Background calls that never reach a transcript \
                 (session titles, permission classifiers) are not included.",
            )
            .weak(),
        );
        if d.bad_lines > 0 {
            ui.label(
                RichText::new(format!(
                    "{} transcript lines could not be read.",
                    d.bad_lines
                ))
                .weak(),
            );
        }
    }

    // ------------------------------------------------------------ Per chat

    fn chats_ui(&mut self, ui: &mut Ui, d: &ClaudeData, calls: &[&Call], range: (i64, i64)) {
        if let Some(si) = self.chat {
            self.chat_detail_ui(ui, d, calls, range, si);
            return;
        }
        let tz = self.time.tz();
        struct ChatRow {
            session: u32,
            tot: Tot,
            sub_cost: f64,
            subagents: HashSet<u32>,
            first: i64,
            last: i64,
        }
        let mut map: HashMap<u32, ChatRow> = HashMap::new();
        for c in calls {
            let a = &d.agents[c.agent as usize];
            let r = map.entry(a.session).or_insert_with(|| ChatRow {
                session: a.session,
                tot: Tot::default(),
                sub_cost: 0.0,
                subagents: HashSet::new(),
                first: c.t,
                last: c.t,
            });
            r.tot.add(c);
            if a.sub {
                r.sub_cost += c.total_cost();
                r.subagents.insert(c.agent);
            }
            r.first = r.first.min(c.t);
            r.last = r.last.max(c.t);
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Search").strong());
            ui.add(
                egui::TextEdit::singleline(&mut self.chat_search)
                    .hint_text("title, project or session id")
                    .desired_width(260.0),
            );
            ui.label(
                RichText::new(
                    "Click a chat to see its subagents; the other screens then show only that chat.",
                )
                .weak(),
            );
        });
        let q = self.chat_search.to_lowercase();
        let mut rows: Vec<&ChatRow> = map
            .values()
            .filter(|r| {
                let s = &d.sessions[r.session as usize];
                q.is_empty()
                    || s.title.to_lowercase().contains(&q)
                    || s.project.to_lowercase().contains(&q)
                    || s.provider.label().to_lowercase().contains(&q)
                    || s.id.contains(&q)
            })
            .collect();
        let sort = &mut self.chat_sort;
        rows.sort_by(|x, y| {
            let (a, b) = (
                &d.sessions[x.session as usize],
                &d.sessions[y.session as usize],
            );
            let o = match sort.col {
                1 => chat_title(a).cmp(&chat_title(b)),
                2 => x.tot.total_cost().total_cmp(&y.tot.total_cost()),
                3 => {
                    (x.tot.total_cost() - x.sub_cost).total_cmp(&(y.tot.total_cost() - y.sub_cost))
                }
                4 => x.sub_cost.total_cmp(&y.sub_cost),
                5 => x.subagents.len().cmp(&y.subagents.len()),
                6 => x.tot.calls.cmp(&y.tot.calls),
                7 => x.tot.total_tokens().cmp(&y.tot.total_tokens()),
                8 => (x.last - x.first).cmp(&(y.last - y.first)),
                9 => a.project.cmp(&b.project),
                _ => x.last.cmp(&y.last),
            };
            sort.apply(o)
        });
        let total: f64 = rows.iter().map(|r| r.tot.total_cost()).sum();
        ui.label(format!(
            "{} chats · {}",
            fmt_int(rows.len() as i64),
            fmt_usd(total)
        ));
        let max_cost = rows.iter().map(|r| r.tot.total_cost()).fold(0.0, f64::max);
        let bar_color = series(ui, 0);
        let link = ui.visuals().hyperlink_color;
        let mut picked: Option<u32> = None;
        egui::ScrollArea::horizontal()
            .id_salt("chats-h")
            .show(ui, |ui| {
                TableBuilder::new(ui)
                    .id_salt("claude-chats")
                    .striped(true)
                    .resizable(true)
                    .column(Column::initial(112.0)) // last active
                    .column(Column::initial(310.0).clip(true)) // chat
                    .column(Column::initial(105.0)) // total cost
                    .columns(Column::initial(90.0), 2) // main, sub cost
                    .columns(Column::initial(72.0), 4) // subagents, calls, tokens, span
                    .column(Column::initial(150.0).clip(true)) // project
                    .header(22.0, |mut h| {
                        for (i, name) in [
                            "Last active",
                            "Chat",
                            "Est. cost",
                            "Main thread",
                            "In subagents",
                            "Subagents",
                            "Calls",
                            "Tokens",
                            "Active span",
                            "Project",
                        ]
                        .iter()
                        .enumerate()
                        {
                            h.col(|ui| sort.header(ui, name, i));
                        }
                    })
                    .body(|body| {
                        body.rows(20.0, rows.len(), |mut row| {
                            let r = rows[row.index()];
                            let s = &d.sessions[r.session as usize];
                            row.col(|ui| {
                                ui.label(fmt_ts(r.last, &tz));
                            });
                            row.col(|ui| {
                                let resp = ui
                                    .add(
                                        egui::Button::new(RichText::new(chat_title(s)).color(link))
                                            .frame(false),
                                    )
                                    .on_hover_text(format!(
                                        "{}\n{}\nsession {}",
                                        s.provider.label(),
                                        s.title,
                                        s.id
                                    ));
                                if resp.clicked() {
                                    picked = Some(r.session);
                                }
                            });
                            row.col(|ui| {
                                // Inline magnitude bar under the cost.
                                let cost = r.tot.total_cost();
                                let rect = ui.available_rect_before_wrap();
                                let w = if max_cost > 0.0 {
                                    (cost / max_cost) as f32 * rect.width()
                                } else {
                                    0.0
                                };
                                let bar = egui::Rect::from_min_size(
                                    rect.left_center() + egui::vec2(0.0, 3.0),
                                    egui::vec2(w, 6.0),
                                );
                                ui.painter()
                                    .rect_filled(bar, 2.0, bar_color.gamma_multiply(0.5));
                                ui.label(fmt_usd(cost));
                            });
                            for c in [
                                fmt_usd(r.tot.total_cost() - r.sub_cost),
                                fmt_usd(r.sub_cost),
                                fmt_int(r.subagents.len() as i64),
                                fmt_int(r.tot.calls as i64),
                                fmt_tokens(r.tot.total_tokens()),
                                fmt_dur((r.last - r.first) as f64),
                            ] {
                                row.col(|ui| {
                                    ui.label(c);
                                });
                            }
                            row.col(|ui| {
                                ui.label(short_path(&s.project)).on_hover_text(&s.project);
                            });
                        });
                    });
            });
        if picked.is_some() {
            self.chat = picked;
            self.groups = None;
        }
    }

    fn chat_detail_ui(
        &mut self,
        ui: &mut Ui,
        d: &ClaudeData,
        calls: &[&Call],
        range: (i64, i64),
        si: u32,
    ) {
        let tz = self.time.tz();
        let s = &d.sessions[si as usize];
        if ui.button("All chats").clicked() {
            self.chat = None;
            self.groups = None;
            return;
        }
        ui.heading(chat_title(s));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(s.provider.label()).strong());
            ui.label(RichText::new(&s.project).weak());
            ui.label(
                RichText::new(format!("session {}", s.id))
                    .weak()
                    .monospace(),
            );
            let resume_cmd = s.provider.resume_command(&s.id);
            if ui
                .small_button("Copy resume command")
                .on_hover_text(&resume_cmd)
                .clicked()
            {
                ui.ctx().copy_text(resume_cmd);
            }
        });

        let mut all = Tot::default();
        let mut sub = Tot::default();
        let mut subagents = HashSet::new();
        let (mut first, mut last) = (i64::MAX, i64::MIN);
        for c in calls {
            all.add(c);
            if d.agents[c.agent as usize].sub {
                sub.add(c);
                subagents.insert(c.agent);
            }
            first = first.min(c.t);
            last = last.max(c.t);
        }
        if all.calls == 0 {
            ui.label("This chat has no API calls in the selected time range.");
            return;
        }
        tiles(
            ui,
            &[
                (
                    "Estimated API cost",
                    fmt_usd(all.total_cost()),
                    format!("{} in subagents", fmt_usd(sub.total_cost())),
                ),
                (
                    "Tokens",
                    fmt_tokens(all.total_tokens()),
                    format!("{} output", fmt_tokens(all.tokens[3])),
                ),
                (
                    "API calls",
                    fmt_int(all.calls as i64),
                    format!("{} by subagents", fmt_int(sub.calls as i64)),
                ),
                (
                    "Subagents",
                    fmt_int(subagents.len() as i64),
                    format!(
                        "{} of cost",
                        fmt_pct(ratio(sub.total_cost(), all.total_cost()))
                    ),
                ),
                (
                    "Active span",
                    fmt_dur((last - first) as f64),
                    format!("{} to {}", fmt_ts(first, &tz), fmt_ts(last, &tz)),
                ),
            ],
        );
        ui.add_space(10.0);
        ui.heading("Main thread and subagents in this chat");
        self.agents_ui(ui, d, range);
    }

    // ------------------------------------------------------------ By category

    fn breakdown_ui(&mut self, ui: &mut Ui, d: &ClaudeData, calls: &[&Call], range: (i64, i64)) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Group by").strong());
            egui::ComboBox::from_id_salt("dim1")
                .selected_text(self.dim1.label())
                .show_ui(ui, |ui| {
                    for dm in Dim::LIST {
                        ui.selectable_value(&mut self.dim1, dm, dm.label());
                    }
                });
            ui.label("then");
            egui::ComboBox::from_id_salt("dim2")
                .selected_text(self.dim2.map_or("—", Dim::label))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.dim2, None, "—");
                    for dm in Dim::LIST {
                        ui.selectable_value(&mut self.dim2, Some(dm), dm.label());
                    }
                });
            ui.separator();
            ui.label(RichText::new("Measure").strong());
            ui.selectable_value(&mut self.metric, Metric::Cost, "Est. cost");
            ui.selectable_value(&mut self.metric, Metric::Tokens, "Tokens");
        });
        ui.label(
            RichText::new(
                "Subagent category = the tag before ':' in its description (e.g. \"review: server code\"), \
                 else a keyword from the first word, else its agent type.",
            )
            .weak(),
        );

        let key: GroupKey = (
            range.0,
            range.1,
            self.provider,
            self.project.clone(),
            self.chat,
            self.dim1,
            self.dim2,
        );
        if self.groups.as_ref().is_none_or(|(k, _)| *k != key) {
            self.groups = Some((key, group(d, calls, self.dim1, self.dim2)));
        }
        let metric = self.metric;
        let mut groups: Vec<&Group> = self
            .groups
            .as_ref()
            .map(|(_, g)| g.iter().collect())
            .unwrap_or_default();
        groups.sort_by(|a, b| {
            metric
                .of(&b.tot)
                .total_cmp(&metric.of(&a.tot))
                .then(a.name.cmp(&b.name))
        });
        if groups.is_empty() {
            ui.label("No API calls in this range.");
            return;
        }
        let grand: f64 = groups.iter().map(|g| metric.of(&g.tot)).sum();

        // Chart: top groups, stacked by token type.
        const TOP: usize = 15;
        let shown: Vec<&Group> = groups.iter().take(TOP).copied().collect();
        let n = shown.len();
        let labels: Vec<String> = (0..n)
            .map(|y| truncate(&shown[n - 1 - y].name, 40))
            .collect();
        let max = shown.iter().map(|g| metric.of(&g.tot)).fold(0.0, f64::max);
        let mut charts: Vec<BarChart> = Vec::new();
        for k in 0..4 {
            let bars: Vec<Bar> = shown
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    solid(
                        Bar::new((n - 1 - i) as f64, metric.parts(&g.tot)[k])
                            .name(&g.name)
                            .width(0.62),
                        ui,
                        series(ui, k),
                    )
                })
                .collect();
            let kind = TOKEN_KINDS[k];
            let mut c = BarChart::new(kind, bars)
                .color(series(ui, k))
                .horizontal()
                .element_formatter(Box::new(move |b: &Bar, _| {
                    format!("{}\n{kind}: {}", b.name, metric.fmt(b.value))
                }));
            let refs: Vec<&BarChart> = charts.iter().collect();
            if !refs.is_empty() {
                c = c.stack_on(&refs);
            }
            charts.push(c);
        }
        let totals: Vec<(f64, f64)> = shown
            .iter()
            .enumerate()
            .map(|(i, g)| ((n - 1 - i) as f64, metric.of(&g.tot)))
            .collect();
        let text_color = ui.visuals().text_color();
        ui.add_space(6.0);
        ui.heading(format!(
            "{} by {}{}",
            if metric == Metric::Cost {
                "Estimated cost"
            } else {
                "Tokens"
            },
            self.dim1.label().to_lowercase(),
            if groups.len() > TOP {
                format!(" (top {TOP} of {})", groups.len())
            } else {
                String::new()
            }
        ));
        Plot::new("claude-groups")
            .legend(
                Legend::default()
                    .follow_insertion_order(true)
                    .position(egui_plot::Corner::RightBottom),
            )
            .height((n as f32 * 32.0 + 70.0).clamp(180.0, 700.0))
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .show_x(false)
            .show_y(false)
            .show_grid([true, false])
            .include_x(0.0)
            .include_x(max * 1.2)
            .include_y(-0.6)
            .include_y(n as f64 - 0.4)
            .y_grid_spacer(uniform_grid_spacer(|_| [1.0, 1000.0, 10000.0]))
            .y_axis_formatter(move |m, _| category_label(&labels, m.value))
            .x_axis_formatter(move |m, _| {
                if m.value < 0.0 {
                    String::new()
                } else {
                    metric.fmt(m.value)
                }
            })
            .show(ui, |pui| {
                for c in charts {
                    pui.bar_chart(c);
                }
                for (y, t) in totals {
                    pui.text(
                        Text::new(
                            "",
                            PlotPoint::new(t + max * 0.012, y),
                            RichText::new(metric.fmt(t)).small(),
                        )
                        .anchor(Align2::LEFT_CENTER)
                        .color(text_color),
                    );
                }
            });

        // Expandable table.
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.small_button("Expand all").clicked() {
                self.expanded = groups.iter().map(|g| g.name.clone()).collect();
            }
            if ui.small_button("Collapse all").clicked() {
                self.expanded.clear();
            }
        });
        let expanded = &mut self.expanded;
        TableBuilder::new(ui)
            .id_salt("claude-group-table")
            .striped(true)
            .column(
                Column::initial(380.0)
                    .at_least(200.0)
                    .clip(true)
                    .resizable(true),
            )
            .columns(Column::auto().at_least(78.0), 9)
            .header(22.0, |mut h| {
                for name in [
                    "Group",
                    "Calls",
                    "Input",
                    "Cache write",
                    "Cache read",
                    "Output",
                    "Tokens",
                    "Est. cost",
                    "Share",
                    "Cache hit",
                ] {
                    h.col(|ui| {
                        ui.strong(name);
                    });
                }
            })
            .body(|mut body| {
                let cells = |t: &Tot| {
                    [
                        fmt_int(t.calls as i64),
                        fmt_tokens(t.tokens[0]),
                        fmt_tokens(t.tokens[1]),
                        fmt_tokens(t.tokens[2]),
                        fmt_tokens(t.tokens[3]),
                        fmt_tokens(t.total_tokens()),
                        fmt_usd(t.total_cost()),
                        fmt_pct(ratio(metric.of(t), grand)),
                        fmt_pct(t.cache_hit()),
                    ]
                };
                for g in &groups {
                    let open = expanded.contains(&g.name);
                    body.row(22.0, |mut row| {
                        row.col(|ui| {
                            if g.children.is_empty() {
                                ui.label(RichText::new(&g.name).strong());
                            } else {
                                let arrow = if open { "▾" } else { "▸" };
                                let r = ui.add(
                                    egui::Button::new(
                                        RichText::new(format!("{arrow} {}", g.name)).strong(),
                                    )
                                    .frame(false),
                                );
                                if r.on_hover_text(&g.name).clicked() {
                                    if open {
                                        expanded.remove(&g.name);
                                    } else {
                                        expanded.insert(g.name.clone());
                                    }
                                }
                            }
                        });
                        for c in cells(&g.tot) {
                            row.col(|ui| {
                                ui.strong(c);
                            });
                        }
                    });
                    if open {
                        let mut kids: Vec<&(String, Tot)> = g.children.iter().collect();
                        kids.sort_by(|a, b| metric.of(&b.1).total_cmp(&metric.of(&a.1)));
                        for (name, t) in kids {
                            body.row(20.0, |mut row| {
                                row.col(|ui| {
                                    ui.add_space(22.0);
                                    ui.label(name).on_hover_text(name);
                                });
                                for c in cells(t) {
                                    row.col(|ui| {
                                        ui.label(c);
                                    });
                                }
                            });
                        }
                    }
                }
            });
    }

    // ------------------------------------------------------------ Per subagent

    fn agents_ui(&mut self, ui: &mut Ui, d: &ClaudeData, range: (i64, i64)) {
        let tz = self.time.tz();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Search").strong());
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("description, category, type, session")
                    .desired_width(260.0),
            );
            if self.chat.is_none() {
                ui.checkbox(&mut self.include_main, "Include main threads");
            }
        });
        let q = self.search.to_lowercase();
        let rows_all = claude::agent_rows(d, range.0, range.1);
        let provider = self.provider;
        let project = self.project.clone();
        let chat = self.chat;
        let include_main = self.include_main || chat.is_some();
        let mut rows: Vec<&AgentRow> = rows_all
            .iter()
            .filter(|r| {
                let a = &d.agents[r.agent as usize];
                (include_main || a.sub)
                    && provider.is_none_or(|pr| d.provider_of(a) == pr)
                    && project.as_deref().is_none_or(|p| d.project_of(a) == p)
                    && chat.is_none_or(|ch| a.session == ch)
                    && (q.is_empty()
                        || a.description.to_lowercase().contains(&q)
                        || a.category.to_lowercase().contains(&q)
                        || a.agent_type.to_lowercase().contains(&q)
                        || d.provider_of(a).label().to_lowercase().contains(&q)
                        || d.session_label(a).to_lowercase().contains(&q))
            })
            .collect();
        let sort = &mut self.agent_sort;
        rows.sort_by(|x, y| {
            let (a, b) = (&d.agents[x.agent as usize], &d.agents[y.agent as usize]);
            let o = match sort.col {
                0 => x.first.cmp(&y.first),
                1 => a.category.cmp(&b.category),
                2 => a.description.cmp(&b.description),
                4 => x.tot.calls.cmp(&y.tot.calls),
                5 => x.tot.tokens[0].cmp(&y.tot.tokens[0]),
                6 => x.tot.tokens[1].cmp(&y.tot.tokens[1]),
                7 => x.tot.tokens[2].cmp(&y.tot.tokens[2]),
                8 => x.tot.tokens[3].cmp(&y.tot.tokens[3]),
                9 => (x.last - x.first).cmp(&(y.last - y.first)),
                11 => d.session_label(a).cmp(&d.session_label(b)),
                12 => d.project_of(a).cmp(d.project_of(b)),
                _ => x.tot.total_cost().total_cmp(&y.tot.total_cost()),
            };
            sort.apply(o)
        });
        let mut sum = Tot::default();
        for r in &rows {
            for (a, b) in sum.tokens.iter_mut().zip(r.tot.tokens) {
                *a += b;
            }
            for (a, b) in sum.cost.iter_mut().zip(r.tot.cost) {
                *a += b;
            }
            sum.calls += r.tot.calls;
        }
        let model_names = |r: &AgentRow| -> String {
            r.models
                .iter()
                .map(|m| {
                    d.models[*m as usize]
                        .trim_start_matches("claude-")
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} agents · {} calls · {} tokens · {}",
                fmt_int(rows.len() as i64),
                fmt_int(sum.calls as i64),
                fmt_tokens(sum.total_tokens()),
                fmt_usd(sum.total_cost())
            ));
            if ui.button("Export CSV…").clicked() {
                let out = rows.iter().map(|r| {
                    let a = &d.agents[r.agent as usize];
                    vec![
                        fmt_ts(r.first, &tz),
                        d.provider_of(a).label().to_string(),
                        d.project_of(a).to_string(),
                        d.session_label(a),
                        a.category.clone(),
                        a.agent_type.clone(),
                        a.description.clone(),
                        model_names(r),
                        r.tot.calls.to_string(),
                        r.tot.tokens[0].to_string(),
                        r.tot.tokens[1].to_string(),
                        r.tot.tokens[2].to_string(),
                        r.tot.tokens[3].to_string(),
                        format!("{:.4}", r.tot.total_cost()),
                        (r.last - r.first).to_string(),
                        a.id.clone(),
                    ]
                });
                self.status = save_csv(
                    "ai-agents.csv",
                    &[
                        "started",
                        "provider",
                        "project",
                        "session",
                        "category",
                        "agent_type",
                        "description",
                        "models",
                        "calls",
                        "input",
                        "cache_write",
                        "cache_read",
                        "output",
                        "cost_usd",
                        "duration_s",
                        "agent_id",
                    ],
                    out,
                )
                .unwrap_or_default();
            }
            ui.label(RichText::new(&self.status).weak());
        });
        let max_cost = rows.iter().map(|r| r.tot.total_cost()).fold(0.0, f64::max);
        let bar_color = series(ui, 0);
        egui::ScrollArea::horizontal()
            .id_salt("agents-h")
            .show(ui, |ui| {
                TableBuilder::new(ui)
                    .id_salt("claude-agents")
                    .striped(true)
                    .resizable(true)
                    .column(Column::initial(112.0)) // started
                    .column(Column::initial(105.0).clip(true)) // category
                    .column(Column::initial(250.0).clip(true)) // description
                    .column(Column::initial(100.0)) // cost
                    .columns(Column::initial(62.0), 6) // calls, 4 token kinds, duration
                    .column(Column::initial(75.0).clip(true)) // model
                    .column(Column::initial(170.0).clip(true)) // session
                    .column(Column::initial(130.0).clip(true)) // project
                    .header(22.0, |mut h| {
                        for (i, name) in [
                            "Started",
                            "Category",
                            "Description",
                            "Est. cost",
                            "Calls",
                            "Input",
                            "Cache write",
                            "Cache read",
                            "Output",
                            "Duration",
                            "Model",
                            "Session",
                            "Project",
                        ]
                        .iter()
                        .enumerate()
                        {
                            h.col(|ui| {
                                if i == 10 {
                                    ui.strong(*name);
                                } else {
                                    sort.header(ui, name, i);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(20.0, rows.len(), |mut row| {
                            let r = rows[row.index()];
                            let a = &d.agents[r.agent as usize];
                            let project = d.project_of(a);
                            let session = d.session_label(a);
                            let cell = |row: &mut egui_extras::TableRow<'_, '_>,
                                        text: String,
                                        tip: &str| {
                                row.col(|ui| {
                                    let resp = ui.label(text);
                                    if !tip.is_empty() {
                                        resp.on_hover_text(tip);
                                    }
                                });
                            };
                            cell(&mut row, fmt_ts(r.first, &tz), "");
                            cell(
                                &mut row,
                                a.category.clone(),
                                &format!(
                                    "agent type: {} · category from {} · spawn depth {}",
                                    a.agent_type, a.category_source, a.depth
                                ),
                            );
                            let desc = if a.sub {
                                a.description.clone()
                            } else {
                                "(main thread)".into()
                            };
                            cell(&mut row, desc, &a.description);
                            row.col(|ui| {
                                // Inline magnitude bar under the cost.
                                let cost = r.tot.total_cost();
                                let rect = ui.available_rect_before_wrap();
                                let w = if max_cost > 0.0 {
                                    (cost / max_cost) as f32 * rect.width()
                                } else {
                                    0.0
                                };
                                let bar = egui::Rect::from_min_size(
                                    rect.left_center() + egui::vec2(0.0, 3.0),
                                    egui::vec2(w, 6.0),
                                );
                                ui.painter()
                                    .rect_filled(bar, 2.0, bar_color.gamma_multiply(0.5));
                                ui.label(fmt_usd(cost));
                            });
                            cell(&mut row, fmt_int(r.tot.calls as i64), "");
                            for k in 0..4 {
                                cell(&mut row, fmt_tokens(r.tot.tokens[k]), "");
                            }
                            cell(&mut row, fmt_dur((r.last - r.first) as f64), "");
                            cell(&mut row, model_names(r), "");
                            cell(&mut row, session.clone(), &session);
                            cell(&mut row, short_path(project), project);
                        });
                    });
            });
    }

    // ------------------------------------------------------------ Over time

    fn over_time_ui(&mut self, ui: &mut Ui, d: &ClaudeData, calls: &[&Call], range: (i64, i64)) {
        let tz = self.time.tz();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Bucket").strong());
            for g in Gran::LIST {
                ui.selectable_value(&mut self.gran, g, g.label());
            }
            ui.separator();
            ui.label(RichText::new("Measure").strong());
            ui.selectable_value(&mut self.time_metric, Metric::Cost, "Est. cost");
            ui.selectable_value(&mut self.time_metric, Metric::Tokens, "Tokens");
        });
        let metric = self.time_metric;
        let g = self.gran.resolve(range.0, range.1);
        let edges = bucket_edges(range.0, range.1, g, &tz);
        let nb = edges.len().saturating_sub(1);
        if nb == 0 || calls.is_empty() {
            ui.label("No API calls in this range.");
            return;
        }

        // Categories ranked by total; the first 7 keep their own colour, the rest fold into "Other".
        let mut cat_tot: HashMap<&str, f64> = HashMap::new();
        for c in calls {
            let mut t = Tot::default();
            t.add(c);
            *cat_tot
                .entry(d.agents[c.agent as usize].category.as_str())
                .or_default() += metric.of(&t);
        }
        let mut cats: Vec<(&str, f64)> = cat_tot.into_iter().collect();
        cats.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        let named: Vec<&str> = cats.iter().take(slots(ui) - 1).map(|c| c.0).collect();
        let has_other = cats.len() > named.len();
        let series_names: Vec<String> = named
            .iter()
            .map(|s| s.to_string())
            .chain(has_other.then(|| "Other".to_string()))
            .collect();
        let slot_of = |cat: &str| named.iter().position(|n| *n == cat).unwrap_or(named.len());

        let mut grid = vec![vec![0.0f64; series_names.len()]; nb];
        let mut totals = vec![Tot::default(); nb];
        let mut sub_cost = vec![0.0f64; nb];
        for c in calls {
            let b = edges
                .partition_point(|e| *e <= c.t)
                .saturating_sub(1)
                .min(nb - 1);
            let mut t = Tot::default();
            t.add(c);
            grid[b][slot_of(&d.agents[c.agent as usize].category)] += metric.of(&t);
            totals[b].add(c);
            if d.agents[c.agent as usize].sub {
                sub_cost[b] += c.total_cost();
            }
        }
        let labels: Vec<String> = (0..nb).map(|i| bucket_label(edges[i], g, &tz)).collect();
        let step = ((nb as f32 * 90.0 / ui.available_width().max(200.0)).ceil() as f64).max(1.0);

        let mut charts: Vec<BarChart> = Vec::new();
        for (s, name) in series_names.iter().enumerate() {
            let color = if s < named.len() {
                series(ui, s)
            } else {
                neutral(ui)
            };
            let bars: Vec<Bar> = (0..nb)
                .map(|i| {
                    solid(
                        Bar::new(i as f64, grid[i][s]).name(&labels[i]).width(0.8),
                        ui,
                        color,
                    )
                })
                .collect();
            let nm = name.clone();
            let mut c = BarChart::new(name.as_str(), bars)
                .color(color)
                .element_formatter(Box::new(move |b: &Bar, _| {
                    format!("{}\n{nm}: {}", b.name, metric.fmt(b.value))
                }));
            let refs: Vec<&BarChart> = charts.iter().collect();
            if !refs.is_empty() {
                c = c.stack_on(&refs);
            }
            charts.push(c);
        }
        ui.heading(format!(
            "{} per {} by category",
            if metric == Metric::Cost {
                "Estimated cost"
            } else {
                "Tokens"
            },
            g.label().to_lowercase()
        ));
        let l1 = labels.clone();
        let resp = Plot::new("claude-time")
            .height(320.0)
            .legend(
                Legend::default()
                    .follow_insertion_order(true)
                    .position(egui_plot::Corner::LeftTop),
            )
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .show_x(false)
            .show_y(false)
            .include_y(0.0)
            .x_grid_spacer(uniform_grid_spacer(move |_| {
                [step, step * 1000.0, step * 10000.0]
            }))
            .x_axis_formatter(move |m, _| category_label(&l1, m.value))
            .y_axis_formatter(move |m, _| {
                if m.value < 0.0 {
                    String::new()
                } else {
                    metric.fmt(m.value)
                }
            })
            .show(ui, |pui| {
                for c in charts {
                    pui.bar_chart(c);
                }
                pui.pointer_coordinate()
            });
        if resp.response.clicked()
            && let Some(p) = resp.inner
        {
            let i = p.x.round();
            if i >= 0.0 && (i as usize) < nb {
                self.time
                    .set_custom(edges[i as usize], edges[i as usize + 1]);
            }
        }
        ui.label(RichText::new("Click a bar to zoom the time range into that period.").weak());

        ui.add_space(8.0);
        TableBuilder::new(ui)
            .id_salt("claude-time-table")
            .striped(true)
            .column(Column::auto().at_least(120.0))
            .columns(Column::auto().at_least(85.0), 6)
            .header(22.0, |mut h| {
                for name in [
                    "Period",
                    "Calls",
                    "Tokens",
                    "Output",
                    "Est. cost",
                    "Subagent share",
                    "Cache hit",
                ] {
                    h.col(|ui| {
                        ui.strong(name);
                    });
                }
            })
            .body(|body| {
                body.rows(20.0, nb, |mut row| {
                    let i = row.index();
                    let t = &totals[i];
                    for c in [
                        labels[i].clone(),
                        fmt_int(t.calls as i64),
                        fmt_tokens(t.total_tokens()),
                        fmt_tokens(t.tokens[3]),
                        fmt_usd(t.total_cost()),
                        fmt_pct(ratio(sub_cost[i], t.total_cost())),
                        fmt_pct(t.cache_hit()),
                    ] {
                        row.col(|ui| {
                            ui.label(c);
                        });
                    }
                });
            });
    }
}

/// Chat title, or "(untitled · <id>)".
fn chat_title(s: &claude::Sess) -> String {
    if s.title.trim().is_empty() {
        format!("(untitled · {})", &s.id[..s.id.len().min(8)])
    } else {
        s.title.clone()
    }
}

fn group(d: &ClaudeData, calls: &[&Call], dim1: Dim, dim2: Option<Dim>) -> Vec<Group> {
    let mut map: BTreeMap<String, (Tot, BTreeMap<String, Tot>)> = BTreeMap::new();
    for c in calls {
        let e = map.entry(dim1.key(d, c)).or_default();
        e.0.add(c);
        if let Some(d2) = dim2.filter(|d2| *d2 != dim1) {
            e.1.entry(d2.key(d, c)).or_default().add(c);
        }
    }
    map.into_iter()
        .map(|(name, (tot, kids))| Group {
            name,
            tot,
            children: kids.into_iter().collect(),
        })
        .collect()
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n - 1).collect::<String>() + "…"
    }
}

/// Last two path components: "Projects\BoKata".
fn short_path(p: &str) -> String {
    let parts: Vec<&str> = p.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    if parts.len() <= 2 {
        p.to_string()
    } else {
        parts[parts.len() - 2..].join("\\")
    }
}
