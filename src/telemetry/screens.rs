use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use egui::Ui;

use super::{
    Filters,
    data::{AgentRow, Call, ClaudeData, Sess, TOKEN_KINDS, Tot, agent_rows},
    utc,
};
use crate::ui::{menus::settings::kit, style::Tokens, widgets::Btn};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Screen {
    #[default]
    Overview,
    Chats,
    Categories,
    Subagents,
    OverTime,
}

impl Screen {
    pub const LIST: [Self; 5] =
        [Self::Overview, Self::Chats, Self::Categories, Self::Subagents, Self::OverTime];

    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Chats => "Chats",
            Self::Categories => "Categories",
            Self::Subagents => "Subagents",
            Self::OverTime => "Over time",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Group {
    #[default]
    Category,
    Provider,
    AgentType,
    Model,
    Project,
    Chat,
    Agent,
}

impl Group {
    const LIST: [Self; 7] = [
        Self::Category,
        Self::Provider,
        Self::AgentType,
        Self::Model,
        Self::Project,
        Self::Chat,
        Self::Agent,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Category => "Category",
            Self::Provider => "Provider",
            Self::AgentType => "Agent type",
            Self::Model => "Model",
            Self::Project => "Project",
            Self::Chat => "Chat",
            Self::Agent => "Agent",
        }
    }

    fn key(self, d: &ClaudeData, c: &Call) -> String {
        let a = &d.agents[c.agent as usize];
        match self {
            Self::Category => a.category.clone(),
            Self::Provider => d.provider_of(a).label().into(),
            Self::AgentType => a.agent_type.clone(),
            Self::Model => d.models[c.model as usize].clone(),
            Self::Project => display_project(d.project_of(a)).into(),
            Self::Chat => d.session_label(a),
            Self::Agent => a.id.clone(),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Period {
    Hour,
    #[default]
    Day,
    Week,
}

impl Period {
    const OPTIONS: [(Self, &'static str); 3] =
        [(Self::Hour, "Hour"), (Self::Day, "Day"), (Self::Week, "Week")];

    fn start(self, seconds: i64) -> i64 {
        match self {
            Self::Hour => seconds.div_euclid(3600) * 3600,
            Self::Day => seconds.div_euclid(86_400) * 86_400,
            Self::Week => (seconds + 3 * 86_400).div_euclid(7 * 86_400) * (7 * 86_400) - 3 * 86_400,
        }
    }
}

#[derive(Default)]
pub(super) struct ScreenState {
    pub screen: Screen,
    chat: Option<u32>,
    group: Group,
    split: Option<Group>,
    period: Period,
    cost_first: bool,
    page: usize,
    groups: Option<GroupRows>,
    timeline: Option<Timeline>,
}

#[derive(Default)]
struct Chat {
    id: u32,
    total: Tot,
    main: Tot,
    sub: Tot,
    num_subagents: usize,
    first: i64,
    last: i64,
}

pub(super) struct Analysis {
    indices: Vec<usize>,
    totals: Tot,
    threads: [Tot; 2],
    agents: Vec<AgentRow>,
    chats: Vec<Chat>,
    unpriced: BTreeSet<u16>,
    models: BTreeMap<u16, Tot>,
}

impl Analysis {
    pub fn new(
        data: &ClaudeData,
        filters: &Filters,
        (from, to): (i64, i64),
        chat: Option<u32>,
    ) -> Self {
        let lo = data.calls.partition_point(|call| call.t < from);
        let hi = data.calls.partition_point(|call| call.t < to);
        let query = filters.project.trim().to_lowercase();
        let sessions: Vec<_> = data
            .sessions
            .iter()
            .enumerate()
            .map(|(i, s)| {
                chat.is_none_or(|id| id as usize == i)
                    && filters.provider.is_none_or(|provider| s.provider == provider)
                    && (query.is_empty() || s.project.to_lowercase().contains(&query))
            })
            .collect();

        let mut indices = Vec::new();
        let mut totals = Tot::default();
        let mut threads = [Tot::default(); 2];
        let mut models = BTreeMap::<u16, Tot>::new();
        let mut unpriced = BTreeSet::new();
        let mut chats = HashMap::<u32, Chat>::new();
        for i in lo..hi {
            let c = &data.calls[i];
            let agent = &data.agents[c.agent as usize];
            if !sessions[agent.session as usize] {
                continue;
            }
            indices.push(i);
            totals.add(c);
            threads[usize::from(agent.sub)].add(c);
            models.entry(c.model).or_default().add(c);
            if !c.priced {
                unpriced.insert(c.model);
            }
            let chat = chats.entry(agent.session).or_insert_with(|| Chat {
                id: agent.session,
                first: c.t,
                last: c.t,
                ..Chat::default()
            });
            chat.total.add(c);
            if agent.sub {
                chat.sub.add(c);
            } else {
                chat.main.add(c);
            }
            chat.last = c.t;
        }
        let agents = agent_rows(indices.iter().map(|&i| &data.calls[i]));
        for a in &agents {
            let a = &data.agents[a.agent as usize];
            if a.sub
                && let Some(chat) = chats.get_mut(&a.session)
            {
                chat.num_subagents += 1;
            }
        }
        let mut chats: Vec<_> = chats.into_values().collect();
        sort_by_total(&mut chats, |chat| &chat.total);
        Self { indices, totals, threads, agents, chats, unpriced, models }
    }

    pub fn empty(&self) -> bool {
        self.indices.is_empty()
    }

    fn calls<'a>(&'a self, data: &'a ClaudeData) -> impl Iterator<Item = &'a Call> {
        self.indices.iter().map(|&i| &data.calls[i])
    }
}

type GroupRows = Vec<((String, Option<String>), Tot)>;
type Timeline = Vec<(i64, (Tot, BTreeMap<String, Tot>))>;

impl ScreenState {
    pub fn select(&mut self, screen: Screen) {
        if self.screen != screen {
            self.screen = screen;
            self.page = 0;
        }
    }

    pub fn chat(&self) -> Option<u32> {
        self.chat
    }

    pub fn clear_chat(&mut self) {
        self.chat = None;
        self.reset_analysis();
    }

    fn reset_analysis(&mut self) {
        self.page = 0;
        self.groups = None;
        self.timeline = None;
    }

    pub fn show(&mut self, ui: &mut Ui, d: &ClaudeData, a: &Analysis, t: &Tokens) -> bool {
        match self.screen {
            Screen::Overview => overview(ui, d, a, t),
            Screen::Chats => return self.chats(ui, d, a, t),
            Screen::Categories => self.categories(ui, d, a, t),
            Screen::Subagents => self.subagents(ui, d, a, t),
            Screen::OverTime => self.over_time(ui, d, a, t),
        }
        false
    }

    fn chats(&mut self, ui: &mut Ui, d: &ClaudeData, a: &Analysis, t: &Tokens) -> bool {
        let previous_chat = self.chat;
        for chat in page(ui, &a.chats, &mut self.page, t) {
            let session = &d.sessions[chat.id as usize];
            kit::boxed(ui, t, |ui| {
                kit::label(ui, &chat_title(session), t);
                kit::hint(
                    ui,
                    &format!(
                        "{} · {}",
                        session.provider.label(),
                        display_project(&session.project)
                    ),
                    t,
                );
                kit::pair(ui, "Total", &summary(&chat.total), t);
                kit::pair(ui, "Main thread", &summary(&chat.main), t);
                kit::pair(
                    ui,
                    &format!("Subagents ({})", chat.num_subagents),
                    &summary(&chat.sub),
                    t,
                );
                kit::pair(
                    ui,
                    "Active span (UTC)",
                    &format!("{} – {}", utc(chat.first, "%F %R"), utc(chat.last, "%F %R")),
                    t,
                );
                if self.chat == Some(chat.id) {
                    if session.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                    {
                        let command = session.provider.resume_command(&session.id);
                        if !command.is_empty() {
                            kit::pre(ui, &command, t);
                            if kit::button(ui, Btn::Ghost, None, "Copy resume command", true, t) {
                                ui.ctx().copy_text(command);
                            }
                        }
                    }
                    for row in &a.agents {
                        let agent = &d.agents[row.agent as usize];
                        if agent.sub {
                            kit::pair(ui, &agent_label(agent), &summary(&row.tot), t);
                        }
                    }
                } else if kit::button(ui, Btn::Ghost, None, "Open chat details", true, t) {
                    self.chat = Some(chat.id);
                }
            });
            if self.chat != previous_chat {
                self.reset_analysis();
                return true;
            }
        }
        false
    }

    fn categories(&mut self, ui: &mut Ui, d: &ClaudeData, a: &Analysis, t: &Tokens) {
        kit::label(ui, "Group by", t);
        let mut changed = group_picker(ui, &mut self.group, t);
        kit::label(ui, "Then by", t);
        kit::row(ui, |ui| {
            for group in std::iter::once(None)
                .chain(Group::LIST.map(Some))
                .filter(|g| *g != Some(self.group))
            {
                let active = self.split == group;
                if kit::pill(ui, None, group.map_or("None", Group::label), active, t) && !active {
                    self.split = group;
                    changed = true;
                }
            }
        });
        if changed {
            self.page = 0;
            self.groups = None;
            self.split = self.split.filter(|g| *g != self.group);
        }
        let groups = self.groups.get_or_insert_with(|| {
            let mut rows = BTreeMap::<_, Tot>::new();
            for c in a.calls(d) {
                rows.entry((self.group.key(d, c), self.split.map(|g| g.key(d, c))))
                    .or_default()
                    .add(c);
            }
            let mut rows: Vec<_> = rows.into_iter().collect();
            sort_by_total(&mut rows, |(_, totals)| totals);
            rows
        });
        for ((group, split), totals) in page(ui, groups, &mut self.page, t) {
            kit::boxed(ui, t, |ui| {
                let label = split
                    .as_ref()
                    .map_or_else(|| group.clone(), |split| format!("{group} · {split}"));
                kit::label(ui, &label, t);
                kit::hint(ui, &summary(totals), t);
                token_kinds(ui, totals, t);
            });
        }
    }

    fn subagents(&mut self, ui: &mut Ui, d: &ClaudeData, a: &Analysis, t: &Tokens) {
        let rows: Vec<_> = a.agents.iter().filter(|row| d.agents[row.agent as usize].sub).collect();
        if rows.is_empty() {
            kit::hint(ui, "No subagent usage matches these filters.", t);
            return;
        }
        if kit::button(ui, Btn::Ghost, None, "Copy subagent CSV", true, t) {
            ui.ctx().copy_text(subagent_csv(d, &rows));
        }
        for row in page(ui, &rows, &mut self.page, t) {
            let agent = &d.agents[row.agent as usize];
            kit::boxed(ui, t, |ui| {
                kit::label(ui, &agent_label(agent), t);
                kit::pair(ui, "Usage", &summary(&row.tot), t);
                kit::pair(
                    ui,
                    "Category",
                    &format!(
                        "{} ({}) · depth {}",
                        agent.category, agent.category_source, agent.depth
                    ),
                    t,
                );
                kit::pair(ui, "Models", &model_list(d, row), t);
                kit::pair(ui, "Active span", &format!("{} s", row.last - row.first), t);
                kit::pair(ui, "Chat", &d.session_label(agent), t);
                kit::pair(ui, "Project", display_project(d.project_of(agent)), t);
            });
        }
    }

    fn over_time(&mut self, ui: &mut Ui, d: &ClaudeData, a: &Analysis, t: &Tokens) {
        kit::row(ui, |ui| {
            for (period, name) in Period::OPTIONS {
                if kit::pill(ui, None, name, self.period == period, t) && self.period != period {
                    self.period = period;
                    self.timeline = None;
                    self.page = 0;
                }
            }
            for (cost, name) in [(false, "Tokens"), (true, "Estimated cost")] {
                if kit::pill(ui, None, name, self.cost_first == cost, t) {
                    self.cost_first = cost;
                }
            }
        });
        kit::hint(ui, "Time buckets are in UTC.", t);
        let rows = self.timeline.get_or_insert_with(|| {
            let mut rows = BTreeMap::<_, (Tot, BTreeMap<String, Tot>)>::new();
            for c in a.calls(d) {
                let (total, categories) = rows.entry(self.period.start(c.t)).or_default();
                total.add(c);
                categories.entry(Group::Category.key(d, c)).or_default().add(c);
            }
            rows.into_iter().rev().collect()
        });
        let metric = |total: &Tot| {
            if self.cost_first { money(total) } else { format!("{} tokens", total.total_tokens()) }
        };
        for (start, (total, categories)) in page(ui, rows, &mut self.page, t) {
            kit::boxed(ui, t, |ui| {
                let format = if self.period == Period::Hour { "%F %H:00" } else { "%F" };
                kit::label(ui, &utc(*start, format), t);
                kit::pair(ui, "Total", &metric(total), t);
                for (category, total) in categories {
                    kit::pair(ui, category, &metric(total), t);
                }
            });
        }
    }
}

fn overview(ui: &mut Ui, d: &ClaudeData, a: &Analysis, t: &Tokens) {
    kit::boxed(ui, t, |ui| {
        kit::pair(ui, "Estimated API cost", &money(&a.totals), t);
        kit::pair(ui, "Tokens", &a.totals.total_tokens().to_string(), t);
        kit::pair(ui, "Usage records", &a.totals.calls.to_string(), t);
        kit::pair(ui, "Chats", &a.chats.len().to_string(), t);
        kit::pair(
            ui,
            "Subagents",
            &a.agents.iter().filter(|a| d.agents[a.agent as usize].sub).count().to_string(),
            t,
        );
        let hit = a.totals.cache_hit();
        kit::pair(
            ui,
            "Cache hit rate",
            &if hit.is_finite() { format!("{:.1}%", hit * 100.0) } else { "Unavailable".into() },
            t,
        );
        kit::pair(ui, "Reasoning tokens", &a.totals.thinking.to_string(), t);
        if a.totals.web_searches > 0 {
            kit::pair(ui, "Web searches", &a.totals.web_searches.to_string(), t);
        }
    });
    if !a.unpriced.is_empty() {
        let names = a
            .unpriced
            .iter()
            .map(|&id| d.models[id as usize].as_str())
            .collect::<Vec<_>>()
            .join(", ");
        kit::note(
            ui,
            &format!("Price unavailable for {} records ({names}).", a.totals.unpriced_calls),
            t.warning,
        );
    }
    kit::boxed(ui, t, |ui| {
        kit::label(ui, "Token types", t);
        token_kinds(ui, &a.totals, t);
        for (name, totals) in ["Main threads", "Subagents"].into_iter().zip(&a.threads) {
            kit::pair(ui, name, &summary(totals), t);
        }
    });
    kit::boxed(ui, t, |ui| {
        kit::label(ui, "Models", t);
        let mut models: Vec<_> = a.models.iter().collect();
        sort_by_total(&mut models, |(_, totals)| totals);
        for (&model, totals) in models {
            kit::pair(ui, &d.models[model as usize], &summary(totals), t);
        }
    });
}

fn token_kinds(ui: &mut Ui, total: &Tot, t: &Tokens) {
    for ((name, count), cost) in TOKEN_KINDS.into_iter().zip(total.tokens).zip(total.cost) {
        let value = if total.unpriced_calls == total.calls {
            format!("{count} tokens")
        } else {
            format!("{count} tokens · ${cost:.6}")
        };
        kit::pair(ui, name, &value, t);
    }
}

fn page<'a, T>(ui: &mut Ui, rows: &'a [T], selected: &mut usize, t: &Tokens) -> &'a [T] {
    const SIZE: usize = 15;
    let pages = rows.len().div_ceil(SIZE).max(1);
    *selected = (*selected).min(pages - 1);
    if pages > 1 {
        kit::row(ui, |ui| {
            if kit::button(ui, Btn::Ghost, None, "Previous page", *selected > 0, t) {
                *selected -= 1;
            }
            if kit::button(ui, Btn::Ghost, None, "Next page", *selected + 1 < pages, t) {
                *selected += 1;
            }
        });
        kit::hint(ui, &format!("Page {} of {pages}", *selected + 1), t);
    }
    let start = *selected * SIZE;
    &rows[start..(start + SIZE).min(rows.len())]
}

fn group_picker(ui: &mut Ui, value: &mut Group, t: &Tokens) -> bool {
    let before = *value;
    kit::row(ui, |ui| {
        for group in Group::LIST {
            if kit::pill(ui, None, group.label(), group == *value, t) {
                *value = group;
            }
        }
    });
    before != *value
}

fn sort_by_total<T>(rows: &mut [T], total: impl Fn(&T) -> &Tot) {
    rows.sort_by(|a, b| {
        total(b)
            .total_tokens()
            .cmp(&total(a).total_tokens())
            .then_with(|| total(b).total_cost().total_cmp(&total(a).total_cost()))
    });
}

pub(super) fn chat_title(session: &Sess) -> String {
    if session.title.is_empty() { session.id.clone() } else { session.title.clone() }
}

fn agent_label(agent: &super::data::Agent) -> String {
    if agent.description.is_empty() { agent.id.clone() } else { agent.description.clone() }
}

fn display_project(project: &str) -> &str {
    if project.is_empty() { "Unknown project" } else { project }
}

fn money(total: &Tot) -> String {
    if total.unpriced_calls > 0 && total.unpriced_calls == total.calls {
        "Unavailable".into()
    } else if total.unpriced_calls > 0 {
        format!("${:.6} (partial)", total.total_cost())
    } else {
        format!("${:.6}", total.total_cost())
    }
}

fn summary(total: &Tot) -> String {
    let records = if total.calls == 1 { "record" } else { "records" };
    format!("{} tokens · {} {records} · {}", total.total_tokens(), total.calls, money(total))
}

fn model_list(d: &ClaudeData, row: &AgentRow) -> String {
    row.models.iter().map(|&id| d.models[id as usize].as_str()).collect::<Vec<_>>().join(", ")
}

fn subagent_csv(d: &ClaudeData, rows: &[&AgentRow]) -> String {
    let mut csv = String::from(
        "provider,category,description,model,chat,project,tokens,records,duration_seconds,estimated_usd,unpriced_records\r\n",
    );
    let escape = |s: &str| {
        let prefix =
            if s.trim_start_matches(' ').starts_with(['=', '+', '-', '@', '\r', '\n', '\t']) {
                "'"
            } else {
                ""
            };
        format!("\"{prefix}{}\"", s.replace('"', "\"\""))
    };
    for row in rows {
        let a = &d.agents[row.agent as usize];
        let cost = if row.tot.unpriced_calls == row.tot.calls {
            String::new()
        } else {
            format!("{:.6}", row.tot.total_cost())
        };
        let _ = write!(
            csv,
            "{},{},{},{},{},{},{},{},{},{},{}\r\n",
            escape(d.provider_of(a).label()),
            escape(&a.category),
            escape(&a.description),
            escape(&model_list(d, row)),
            escape(&d.session_label(a)),
            escape(d.project_of(a)),
            row.tot.total_tokens(),
            row.tot.calls,
            row.last - row.first,
            cost,
            row.tot.unpriced_calls
        );
    }
    csv
}
