//! What the Issues and Pull requests modes know, and what they ask for. The view and the app around
//! it only read this and hand replies in; requests and everything else the app must do leave through
//! [`Forge::take_acts`].

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::{Value, json};

use super::api::*;
use super::kit::DiffState;
use super::prompts;

/// The three modes of the Git tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Chart,
    Issues,
    Pulls,
}

impl View {
    pub const ALL: [Self; 3] = [Self::Chart, Self::Issues, Self::Pulls];

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % 3]
    }
    pub fn kind(self) -> Option<Kind> {
        match self {
            Self::Chart => None,
            Self::Issues => Some(Kind::Issue),
            Self::Pulls => Some(Kind::Pull),
        }
    }
    pub fn of(kind: Kind) -> Self {
        if kind == Kind::Issue { Self::Issues } else { Self::Pulls }
    }
}

/// What the app does for the Git tab.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Ask the host and hand its reply to [`Forge::reply`] with the tag.
    Send(Tag, Value),
    Toast(String),
    Url(String),
    /// Run the current agent on `prompt` in the background: in the conversation of `key`, or a new
    /// read-only one in `cwd`.
    Ask { key: String, title: String, prompt: String, cwd: String },
    /// Show the conversation of `key` (or a new one in `cwd`) with `draft` in the composer.
    OpenChat { key: String, title: String, draft: String, cwd: String },
    StopAgent(String),
    /// The person chose another repository for this folder; empty for the folder's own.
    Chosen(String),
}

/// Which request a reply belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Tag {
    Repo(u64),
    List { kind: usize, generation: u64, page: usize },
    Item(String),
    Talk(String, usize),
    Files(String),
    Post(String),
    /// Of the request with this head commit.
    Base(String, String),
    Blob { key: String, head: String, path: String, old: bool },
}

fn slot(kind: Kind) -> usize {
    kind as usize
}

#[derive(Debug, Default)]
pub struct List {
    pub items: Vec<Item>,
    pub loaded: bool,
    pub loading: bool,
    pub error: String,
    pub more: bool,
    pub filter: Filter,
    /// What the field holds; the rows match it at once, the server is asked on Enter.
    pub search: String,
    pub(super) asked: String,
    pub(super) page: usize,
    pub(super) generation: u64,
    pub selected: usize,
    pub reveal: bool,
}

impl List {
    /// The rows that match the search field, as indices of `items`.
    pub fn shown(&self) -> Vec<usize> {
        // The server's own search also looks at the text, so its results are not filtered again.
        let all = self.search.trim() == self.asked;
        (0..self.items.len()).filter(|i| all || self.items[*i].matches(&self.search)).collect()
    }
}

/// A changed file on the page, with its diff once it was opened.
#[derive(Default)]
pub struct FileView {
    pub open: bool,
    pub(super) asked: bool,
    pub old: Option<String>,
    pub new: Option<String>,
    pub error: String,
    pub diff: DiffState,
}

/// Lines of the new version of a file; `from` 0 means the whole file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lines {
    pub path: String,
    pub from: u64,
    pub to: u64,
}

impl Lines {
    pub fn label(&self) -> String {
        match (self.from, self.to) {
            (0, _) => "the whole file".into(),
            (a, b) if a == b => format!("line {a}"),
            (a, b) => format!("lines {a}–{b}"),
        }
    }
}

/// A question to the agent about lines of the diff; the answer stays under them.
#[derive(Debug, Clone, Default)]
pub struct Question {
    pub at: Lines,
    pub question: String,
    pub answer: String,
    pub error: String,
    /// The answer became a finding of the review.
    pub noted: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Review {
    pub text: String,
    pub findings: Vec<Finding>,
    /// The agent listed its findings, so none means it found nothing.
    pub listed: bool,
}

/// What the agent is answering in the request on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Review,
    Question(usize),
}

/// The issue or request on screen.
#[derive(Default)]
pub struct Open {
    pub key: String,
    pub kind: Kind,
    pub item: Item,
    /// The full item arrived, not just its row in the list.
    pub full: bool,
    pub error: String,
    pub comments: Vec<Comment>,
    pub(super) talk: HashMap<usize, Vec<Comment>>,
    pub talk_error: String,
    pub talk_left: usize,
    pub files: Option<Vec<FileDiff>>,
    pub files_error: String,
    pub views: HashMap<String, FileView>,
    pub selected_file: usize,
    /// A file and line to scroll to; line 0 is its header.
    pub reveal: Option<(String, u64)>,
    /// How far the keyboard wants the page moved, in points.
    pub scroll: f32,
    /// The lines the person is asking about, and what they have written.
    pub asking: Option<Lines>,
    pub question: String,
    pub questions: Vec<Question>,
    pub task: Option<Task>,
    pub review: Option<Review>,
    /// Findings left out of what gets posted.
    pub skipped: HashSet<usize>,
    pub posted: bool,
    pub posting_now: bool,
    pub(super) posting: VecDeque<Call>,
    pub(super) merge_base: String,
    pub(super) base_asked: bool,
}

impl Open {
    pub fn posting(&self) -> usize {
        self.posting.len()
    }

    /// The findings that get posted.
    pub fn picked(&self) -> Vec<&Finding> {
        self.review.iter().flat_map(|r| &r.findings).enumerate().filter(|(i, _)| !self.skipped.contains(i)).map(|(_, f)| f).collect()
    }

    /// Opens a file and scrolls to a line of its new version.
    pub fn go_to(&mut self, path: &str, line: u64) {
        let Some(index) = self.files.as_ref().and_then(|f| f.iter().position(|f| f.path == path)) else { return };
        self.selected_file = index;
        self.views.entry(path.to_owned()).or_default().open = true;
        self.reveal = Some((path.to_owned(), line));
    }

    pub fn toggle_file(&mut self, index: usize) {
        let Some(file) = self.files.as_ref().and_then(|f| f.get(index)) else { return };
        self.selected_file = index;
        let view = self.views.entry(file.path.clone()).or_default();
        view.open = !view.open;
    }

    /// A click on a line starts a question about it; the next one stretches it to there.
    pub fn select_line(&mut self, path: &str, line: u64) {
        self.asking = match self.asking.take() {
            Some(at) if at.path == path && (at.from, at.to) == (line, line) => None,
            Some(at) if at.path == path && at.from > 0 && at.from == at.to => Some(Lines { path: at.path, from: at.from.min(line), to: at.from.max(line) }),
            _ => Some(Lines { path: path.to_owned(), from: line, to: line }),
        };
    }

    /// The next or previous place with a finding.
    pub fn step_finding(&mut self, back: bool, at: &mut Option<usize>) {
        let places: Vec<(String, u64)> = self.review.iter().flat_map(|r| &r.findings).map(|f| (f.path.clone(), f.line)).collect();
        if places.is_empty() {
            return;
        }
        let n = places.len();
        let next = match *at {
            None => if back { n - 1 } else { 0 },
            Some(i) => if back { (i + n - 1) % n } else { (i + 1) % n },
        };
        *at = Some(next);
        let (path, line) = &places[next];
        self.go_to(path, *line);
    }
}

/// How the agent's work on an item is going; the app keeps it up to date.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    pub working: bool,
    /// It waits for an approval or an answer in its chat.
    pub waiting: bool,
    pub text: String,
    pub error: String,
    pub agent: String,
}

#[derive(Default)]
pub struct Forge {
    pub view: View,
    /// The host answers `forge:*`.
    pub supported: bool,
    pub(super) cwd: String,
    /// The repository the person chose for this folder; empty for the folder's own.
    pub chosen: String,
    pub repo: Option<Repo>,
    pub repo_loading: bool,
    pub repo_error: String,
    /// The repository field, while it is open.
    pub picker: Option<String>,
    pub recent: Vec<String>,
    pub lists: [List; 2],
    pub open: [Option<Open>; 2],
    pub runs: HashMap<String, Run>,
    pub demo: bool,
    pub(super) generation: u64,
    /// The finding the keyboard is at.
    pub finding: Option<usize>,
    /// To open once the repository is known (`/issues 12`).
    pub(super) wanted: Option<(Kind, u64)>,
    pub(super) acts: Vec<Act>,
}

/// The payload of a `forge:*` reply.
fn payload(reply: Result<Value, String>) -> Result<Value, String> {
    let v = reply?;
    match v["error"].as_str().filter(|e| !e.is_empty()) {
        Some(error) => Err(error.to_owned()),
        None => Ok(v["data"].clone()),
    }
}

impl Forge {
    pub fn take_acts(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }

    /// Whether something waits to be taken with [`Self::take_acts`].
    #[allow(dead_code)] // Naron takes them every frame anyway.
    pub fn has_acts(&self) -> bool {
        !self.acts.is_empty()
    }

    pub fn act(&mut self, act: Act) {
        self.acts.push(act);
    }

    fn send(&mut self, tag: Tag, call: &Call) {
        if !self.demo {
            self.acts.push(Act::Send(tag, call.message()));
        }
    }

    fn fresh(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    /// The folder the tab stands in and the repository chosen for it. Asks the host when either
    /// changed.
    pub fn place(&mut self, cwd: &str, chosen: &str) {
        if self.demo || !self.supported || (self.generation > 0 && self.cwd == cwd && self.chosen == chosen) {
            return;
        }
        self.cwd = cwd.to_owned();
        self.chosen = chosen.to_owned();
        self.reload_repo();
    }

    pub fn reload_repo(&mut self) {
        let generation = self.fresh();
        self.repo = None;
        self.repo_error.clear();
        self.repo_loading = true;
        self.lists = std::array::from_fn(|i| List { filter: self.lists[i].filter, ..Default::default() });
        self.open = Default::default();
        self.acts.push(Act::Send(Tag::Repo(generation), json!({ "type": "forge:repo", "cwd": self.cwd, "repo": self.chosen })));
    }

    pub fn choose(&mut self, repo: &str) {
        self.picker = None;
        let repo = repo.trim();
        if self.demo || repo == self.chosen {
            return;
        }
        self.acts.push(Act::Chosen(repo.to_owned()));
    }

    /// The folder of the commit chart: only a chosen repository differs from the tab's own.
    /// `Err` explains why there is none.
    pub fn chart_dir(&self) -> Result<Option<&str>, &'static str> {
        match &self.repo {
            _ if self.chosen.is_empty() => Ok(None),
            Some(repo) if repo.root.is_empty() => Err("This repository isn't checked out here, so it has no commit chart. Its issues and requests are in the other modes."),
            Some(repo) => Ok(Some(&repo.root)),
            None if self.repo_error.is_empty() => Err("Looking up the repository…"),
            None => Err("The chosen repository wasn't found. Choose another above."),
        }
    }

    // Lists ------------------------------------------------------------------------------------

    pub fn list(&self, kind: Kind) -> &List {
        &self.lists[slot(kind)]
    }
    pub fn list_mut(&mut self, kind: Kind) -> &mut List {
        &mut self.lists[slot(kind)]
    }
    pub fn opened(&self, kind: Kind) -> Option<&Open> {
        self.open[slot(kind)].as_ref()
    }
    pub fn opened_mut(&mut self, kind: Kind) -> Option<&mut Open> {
        self.open[slot(kind)].as_mut()
    }

    /// Loads what the mode on screen is still missing.
    pub fn ensure(&mut self) {
        let Some(kind) = self.view.kind() else { return };
        if self.repo.as_ref().is_some_and(Repo::hosted) {
            let list = self.list(kind);
            if !list.loaded && !list.loading && list.error.is_empty() {
                self.load_list(kind, 1);
            }
        }
    }

    pub fn load_list(&mut self, kind: Kind, page: usize) {
        let Some(repo) = self.repo.clone().filter(Repo::hosted) else { return };
        if self.demo {
            return;
        }
        let generation = self.fresh();
        let list = self.list_mut(kind);
        list.loading = true;
        list.error.clear();
        list.generation = generation;
        list.page = page;
        if page == 1 {
            list.asked = list.search.trim().to_owned();
        }
        let call = repo.list(kind, list.filter, &list.asked.clone(), page);
        self.send(Tag::List { kind: slot(kind), generation, page }, &call);
    }

    pub fn load_more(&mut self, kind: Kind) {
        let list = self.list(kind);
        if list.more && !list.loading {
            self.load_list(kind, list.page + 1);
        }
    }

    pub fn set_filter(&mut self, kind: Kind, filter: Filter) {
        let list = self.list_mut(kind);
        list.filter = filter;
        list.selected = 0;
        self.load_list(kind, 1);
    }

    pub fn refresh(&mut self) {
        let Some(kind) = self.view.kind() else { return };
        if self.repo.is_none() || !self.repo_error.is_empty() {
            self.reload_repo();
        } else if let Some(open) = self.opened(kind) {
            let number = open.item.number;
            self.load_open(kind, number);
        } else {
            self.load_list(kind, 1);
        }
    }

    // One item ---------------------------------------------------------------------------------

    /// Shows an item by number, now or once the repository is known.
    pub fn want(&mut self, kind: Kind, number: u64) {
        self.view = View::of(kind);
        if self.repo.is_some() {
            self.show(kind, number);
        } else {
            self.wanted = Some((kind, number));
        }
    }

    pub fn show(&mut self, kind: Kind, number: u64) {
        let Some(repo) = self.repo.clone().filter(Repo::hosted) else { return };
        let item = self.list(kind).items.iter().find(|i| i.number == number).cloned();
        let item = item.unwrap_or_else(|| Item { number, ..Default::default() });
        self.finding = None;
        self.open[slot(kind)] = Some(Open { key: repo.key(kind, number), kind, item, ..Default::default() });
        self.load_open(kind, number);
    }

    fn load_open(&mut self, kind: Kind, number: u64) {
        let Some(repo) = self.repo.clone() else { return };
        let key = repo.key(kind, number);
        let talk = repo.talk(kind, number);
        if let Some(open) = self.opened_mut(kind) {
            open.error.clear();
            open.talk_error.clear();
            open.talk_left = talk.len();
            open.files_error.clear();
        }
        self.send(Tag::Item(key.clone()), &repo.item(kind, number));
        for (i, call) in talk.iter().enumerate() {
            self.send(Tag::Talk(key.clone(), i), call);
        }
        if kind == Kind::Pull {
            self.send(Tag::Files(key), &repo.files(number));
        }
    }

    pub fn close_item(&mut self) {
        if let Some(kind) = self.view.kind() {
            self.open[slot(kind)] = None;
            self.list_mut(kind).reveal = true;
        }
    }

    // Diffs ------------------------------------------------------------------------------------

    /// Loads both versions of every file that is open on the page.
    pub fn load_diffs(&mut self) {
        let Some(repo) = self.repo.clone() else { return };
        let Some(open) = self.open[slot(Kind::Pull)].as_mut().filter(|o| o.full && !o.item.head_sha.is_empty()) else { return };
        let (key, head) = (open.key.clone(), open.item.head_sha.clone());
        let mut calls = Vec::new();
        let missing = |v: &FileView| v.open && !v.asked;
        if open.merge_base.is_empty() && open.views.values().any(missing) {
            if !open.item.start_sha.is_empty() {
                open.merge_base.clone_from(&open.item.base_sha);
            } else if !open.base_asked {
                open.base_asked = true;
                calls.push((Tag::Base(key.clone(), head.clone()), repo.merge_base(&open.item.base_sha, &head)));
            }
        }
        if !open.merge_base.is_empty() {
            for file in open.files.iter().flatten() {
                let Some(view) = open.views.get_mut(&file.path).filter(|v| missing(v)) else { continue };
                view.asked = true;
                let mut load = |old: bool, path: &str, rev: &str| calls.push((Tag::Blob { key: key.clone(), head: head.clone(), path: file.path.clone(), old }, repo.blob(path, rev)));
                if file.status == "A" {
                    view.old = Some(String::new());
                } else {
                    load(true, file.old_path.as_deref().unwrap_or(&file.path), &open.merge_base);
                }
                if file.status == "D" {
                    view.new = Some(String::new());
                } else {
                    load(false, &file.path, &head);
                }
            }
        }
        for (tag, call) in calls {
            self.send(tag, &call);
        }
    }

    // The agent --------------------------------------------------------------------------------

    fn agent_cwd(&self) -> String {
        self.repo.as_ref().map(|r| r.root.clone()).filter(|r| !r.is_empty()).unwrap_or_else(|| self.cwd.clone())
    }

    fn chat_title(&self, open: &Open) -> String {
        let what = match (open.kind, &self.repo) {
            (Kind::Issue, _) => format!("Issue #{}", open.item.number),
            (Kind::Pull, Some(repo)) => format!("{} {}", repo.pull_short(), open.item.number),
            (Kind::Pull, None) => format!("PR {}", open.item.number),
        };
        format!("{what}: {}", open.item.title).chars().take(70).collect()
    }

    /// Whether the agent was put to work.
    fn ask(&mut self, kind: Kind, prompt: impl FnOnce(&Repo, &Open) -> String) -> bool {
        let (Some(repo), Some(open)) = (&self.repo, self.opened(kind)) else { return false };
        if !open.full {
            self.acts.push(Act::Toast("Still loading".into()));
            return false;
        }
        if self.runs.get(&open.key).is_some_and(|r| r.working) {
            self.acts.push(Act::Toast("The agent is still answering".into()));
            return false;
        }
        let act = Act::Ask { key: open.key.clone(), title: self.chat_title(open), prompt: prompt(repo, open), cwd: self.agent_cwd() };
        if !self.demo {
            // Counts as working from here, so an older answer isn't taken for the new one.
            let run = self.runs.entry(open.key.clone()).or_default();
            *run = Run { working: true, agent: std::mem::take(&mut run.agent), ..Default::default() };
        }
        self.acts.push(act);
        !self.demo
    }

    pub fn insight(&mut self) {
        self.ask(Kind::Issue, |repo, o| prompts::insight(repo, &o.item, &o.comments));
    }

    pub fn debug(&mut self) {
        let known = self.known(Kind::Issue);
        self.ask(Kind::Issue, |repo, o| prompts::debug(repo, &o.item, &o.comments, known));
    }

    /// The agent already has a conversation about the item.
    fn known(&self, kind: Kind) -> bool {
        self.opened(kind).is_some_and(|o| self.runs.contains_key(&o.key))
    }

    pub fn review(&mut self) {
        if self.opened(Kind::Pull).is_some_and(|o| o.files.is_none()) {
            self.acts.push(Act::Toast("Still loading the diff".into()));
            return;
        }
        if self.ask(Kind::Pull, |repo, o| prompts::review(repo, &o.item, &o.comments, o.files.as_deref().unwrap_or_default()))
            && let Some(open) = self.opened_mut(Kind::Pull)
        {
            open.task = Some(Task::Review);
        }
    }

    /// Asks about the lines marked in the diff; the answer appears under them.
    pub fn ask_lines(&mut self, question: &str) {
        let known = self.known(Kind::Pull);
        let question = question.trim().to_owned();
        let Some(at) = self.opened(Kind::Pull).and_then(|o| o.asking.clone()).filter(|_| !question.is_empty()) else { return };
        let asked = self.ask(Kind::Pull, |repo, o| {
            let patch = o.files.iter().flatten().find(|f| f.path == at.path).map_or("", |f| f.patch.as_str());
            let text = o.views.get(&at.path).and_then(|v| v.new.as_deref()).unwrap_or_default();
            prompts::lines(repo, &o.item, known, &at, text, patch, &question)
        });
        if let Some(open) = self.opened_mut(Kind::Pull).filter(|_| asked) {
            open.task = Some(Task::Question(open.questions.len()));
            open.questions.push(Question { at, question, ..Default::default() });
            open.asking = None;
            open.question.clear();
        }
    }

    /// Puts an answer into the review, to be posted with the findings.
    pub fn note_answer(&mut self, index: usize) {
        let Some(open) = self.opened_mut(Kind::Pull) else { return };
        let Some(q) = open.questions.get_mut(index).filter(|q| !q.noted && !q.answer.is_empty()) else { return };
        q.noted = true;
        let finding = Finding { path: q.at.path.clone(), line: q.at.to, severity: Severity::Medium, title: q.question.clone(), body: q.answer.clone(), suggestion: String::new() };
        open.review.get_or_insert_default().findings.push(finding);
        open.posted = false;
        open.posting.clear();
    }

    /// Opens the item's chat; `fix` puts the request to fix it into the composer, with the findings
    /// that are ticked or only number `one`.
    pub fn open_chat(&mut self, kind: Kind, fix: bool, one: Option<usize>) {
        let (Some(repo), Some(open)) = (&self.repo, self.opened(kind)) else { return };
        let picked = match one {
            Some(i) => open.review.iter().flat_map(|r| r.findings.get(i)).collect(),
            None => open.picked(),
        };
        let notes: Vec<String> = picked.iter().map(|f| format!("- {}:{} {}", f.path, f.line, f.title)).collect();
        let draft = if fix { prompts::fix(repo, kind, &open.item, self.known(kind), &notes) } else { String::new() };
        let act = Act::OpenChat { key: open.key.clone(), title: self.chat_title(open), draft, cwd: self.agent_cwd() };
        self.acts.push(act);
    }

    /// Files a finished answer where it belongs: the review, or the question about some lines.
    pub fn read_run(&mut self) {
        let Some(open) = self.open[slot(Kind::Pull)].as_mut() else { return };
        let Some(run) = self.runs.get(&open.key).filter(|r| !r.working) else { return };
        match open.task.take() {
            Some(Task::Question(i)) => {
                if let Some(q) = open.questions.get_mut(i) {
                    q.answer.clone_from(&run.text);
                    q.error.clone_from(&run.error);
                }
            }
            Some(Task::Review) if !run.text.is_empty() => {
                let (text, findings) = parse_review(&run.text);
                open.review = Some(Review { text, listed: findings.is_some(), findings: findings.unwrap_or_default() });
                open.skipped.clear();
                open.posting.clear();
                open.posted = false;
                self.finding = None;
            }
            _ => {}
        }
    }

    pub fn post_review(&mut self) {
        let Some(repo) = self.repo.clone() else { return };
        let Some(open) = self.opened_mut(Kind::Pull).filter(|o| !o.posting_now) else { return };
        if open.posting.is_empty() {
            let summary = open.review.as_ref().map(|r| r.text.clone()).unwrap_or_default();
            let calls = repo.review(&open.item, open.files.as_deref().unwrap_or_default(), &summary, &open.picked());
            open.posting = calls.into();
        }
        self.post_next();
    }

    /// One request at a time, so a failure leaves exactly the rest to be tried again.
    fn post_next(&mut self) {
        let Some(open) = self.opened_mut(Kind::Pull) else { return };
        if let Some(call) = open.posting.front().cloned() {
            open.posting_now = true;
            let key = open.key.clone();
            self.send(Tag::Post(key), &call);
        }
    }

    // Replies ----------------------------------------------------------------------------------

    fn by_key(&mut self, key: &str) -> Option<&mut Open> {
        self.open.iter_mut().flatten().find(|o| o.key == key)
    }

    pub fn reply(&mut self, tag: Tag, reply: Result<Value, String>) {
        match tag {
            Tag::Repo(generation) => {
                if generation != self.generation {
                    return;
                }
                self.repo_loading = false;
                match reply.and_then(|v| Repo::from_json(&v)) {
                    Ok(repo) => {
                        self.repo = Some(repo);
                        if let Some((kind, number)) = self.wanted.take() {
                            self.show(kind, number);
                        }
                    }
                    Err(error) => self.repo_error = error,
                }
            }
            Tag::List { kind, generation, page } => {
                let list = &mut self.lists[kind];
                if list.generation != generation {
                    return;
                }
                list.loading = false;
                match payload(reply) {
                    Ok(v) => {
                        let (items, more) = parse_list(&v, list.filter);
                        if page == 1 {
                            list.items.clear();
                        }
                        // Activity between two pages can move a row onto both.
                        let known: HashSet<u64> = list.items.iter().map(|i| i.number).collect();
                        list.items.extend(items.into_iter().filter(|i| !known.contains(&i.number)));
                        list.more = more;
                        list.loaded = true;
                        list.selected = list.selected.min(list.items.len().saturating_sub(1));
                    }
                    Err(error) => list.error = error,
                }
            }
            Tag::Item(key) => {
                let Some(open) = self.by_key(&key) else { return };
                match payload(reply).and_then(|v| Item::parse(&v).ok_or_else(|| "The server's answer has no such item".to_owned())) {
                    Ok(item) => {
                        if open.full && item.head_sha != open.item.head_sha {
                            // Somebody pushed: the diffs on the page are of older commits.
                            open.merge_base.clear();
                            open.base_asked = false;
                            for view in open.views.values_mut() {
                                *view = FileView { open: view.open, ..Default::default() };
                            }
                        }
                        open.item = item.clone();
                        open.full = true;
                        for row in self.lists.iter_mut().flat_map(|l| &mut l.items).filter(|r| r.url == item.url) {
                            *row = item.clone();
                        }
                    }
                    Err(error) => open.error = error,
                }
            }
            Tag::Talk(key, part) => {
                let Some(open) = self.by_key(&key) else { return };
                open.talk_left = open.talk_left.saturating_sub(1);
                match payload(reply) {
                    Ok(v) => {
                        open.talk.insert(part, parse_comments(&v));
                        open.comments = open.talk.values().flatten().cloned().collect();
                        open.comments.sort_by(|a, b| a.created.cmp(&b.created));
                    }
                    Err(error) => open.talk_error = error,
                }
            }
            Tag::Files(key) => {
                let Some(open) = self.by_key(&key) else { return };
                match payload(reply) {
                    Ok(v) => {
                        let files = parse_files(&v);
                        if open.files.is_none()
                            && let Some(first) = files.first()
                        {
                            open.views.entry(first.path.clone()).or_default().open = true;
                        }
                        open.files = Some(files);
                    }
                    Err(error) => open.files_error = error,
                }
            }
            Tag::Post(key) => {
                let Some(open) = self.by_key(&key) else { return };
                open.posting_now = false;
                match payload(reply) {
                    Ok(_) => {
                        open.posting.pop_front();
                        if open.posting.is_empty() {
                            open.posted = true;
                            let number = open.item.number;
                            self.acts.push(Act::Toast("Review posted".into()));
                            self.load_open(Kind::Pull, number);
                        } else {
                            self.post_next();
                        }
                    }
                    Err(error) => {
                        // Nothing was sent of a single request, so it can be changed before the next try.
                        if open.posting.len() == 1 {
                            open.posting.clear();
                        }
                        self.acts.push(Act::Toast(error));
                    }
                }
            }
            Tag::Base(key, head) => {
                let Some(open) = self.by_key(&key).filter(|o| o.item.head_sha == head) else { return };
                let found = payload(reply)
                    .and_then(|v| v["merge_base_commit"]["sha"].as_str().map(str::to_owned).ok_or_else(|| "The two branches have no common commit".to_owned()));
                match found {
                    Ok(base) => open.merge_base = base,
                    Err(error) => {
                        open.base_asked = false;
                        for view in open.views.values_mut().filter(|v| v.open && !v.asked) {
                            view.asked = true;
                            view.error.clone_from(&error);
                        }
                    }
                }
            }
            Tag::Blob { key, head, path, old } => {
                let Some(open) = self.by_key(&key).filter(|o| o.item.head_sha == head) else { return };
                let Some(view) = open.views.get_mut(&path) else { return };
                match payload(reply) {
                    Ok(v) => *(if old { &mut view.old } else { &mut view.new }) = Some(v.as_str().unwrap_or_default().replace("\r\n", "\n")),
                    Err(error) => view.error = error,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(forge: &mut Forge) -> Vec<(Tag, Value)> {
        forge.take_acts().into_iter().filter_map(|a| if let Act::Send(tag, v) = a { Some((tag, v)) } else { None }).collect()
    }

    fn ready() -> Forge {
        let mut f = Forge { supported: true, ..Default::default() };
        f.place("/w", "");
        let (tag, msg) = sent(&mut f).remove(0);
        assert_eq!((msg["type"].as_str(), msg["cwd"].as_str()), (Some("forge:repo"), Some("/w")));
        f.reply(tag, Ok(json!({ "provider": "github", "host": "github.com", "slug": "o/n", "root": "/w", "signedIn": true })));
        f
    }

    fn data(v: Value) -> Result<Value, String> {
        Ok(json!({ "data": v }))
    }

    #[test]
    fn a_mode_loads_its_list_once_and_drops_answers_to_older_questions() {
        let mut f = ready();
        f.view = View::Issues;
        f.ensure();
        f.ensure();
        let first = sent(&mut f);
        assert_eq!(first.len(), 1);
        f.set_filter(Kind::Issue, Filter::Closed);
        let second = sent(&mut f).remove(0).0;
        f.reply(first[0].0.clone(), data(json!({ "items": [{ "number": 1, "state": "open" }] })));
        assert!(!f.list(Kind::Issue).loaded);
        f.reply(second, data(json!({ "items": [{ "number": 2, "state": "closed" }] })));
        assert_eq!(f.list(Kind::Issue).items[0].number, 2);
        f.place("/w", "");
        assert!(sent(&mut f).is_empty(), "the same place isn't asked for again");
    }

    fn open_pull(f: &mut Forge) {
        f.want(Kind::Pull, 7);
        for (tag, _) in sent(f) {
            match tag {
                Tag::Item(_) => f.reply(tag, data(json!({ "number": 7, "state": "open", "title": "T", "head": { "sha": "bbb", "label": "o:x" }, "base": { "sha": "aaa", "ref": "main" } }))),
                Tag::Files(_) => f.reply(tag, data(json!([{ "filename": "a.rs", "status": "modified", "patch": "@@ -1 +1,2 @@\n a\n+b" }]))),
                _ => f.reply(tag, data(json!([]))),
            }
        }
        sent(f);
    }

    #[test]
    fn a_file_shows_what_changed_since_the_merge_base() {
        let mut f = ready();
        open_pull(&mut f);
        f.load_diffs();
        let (tag, msg) = sent(&mut f).remove(0);
        assert!(msg["path"].as_str().unwrap().contains("compare/aaa...bbb"), "the first file is open from the start");
        f.load_diffs();
        assert!(sent(&mut f).is_empty(), "asked once");
        f.reply(tag, data(json!({ "merge_base_commit": { "sha": "000" } })));
        f.load_diffs();
        for (tag, msg) in sent(&mut f) {
            let text = if msg["path"].as_str().unwrap().ends_with("ref=000") { "a" } else { "a\r\nb" };
            f.reply(tag, data(json!(text)));
        }
        let view = &f.opened(Kind::Pull).unwrap().views["a.rs"];
        assert_eq!((view.old.as_deref(), view.new.as_deref()), (Some("a"), Some("a\nb")));
    }

    fn finish(f: &mut Forge, key: &str, text: &str) {
        f.runs.insert(key.to_owned(), Run { text: text.into(), ..Default::default() });
        f.read_run();
    }

    #[test]
    fn a_review_is_read_when_it_is_done_and_posts_only_what_is_ticked() {
        let mut f = ready();
        open_pull(&mut f);
        f.review();
        let Act::Ask { key, .. } = f.take_acts().remove(0) else { panic!() };
        f.read_run();
        assert!(f.opened(Kind::Pull).unwrap().review.is_none(), "still working");
        finish(&mut f, &key, "Ok.\n```json\n{\"findings\":[{\"path\":\"a.rs\",\"line\":2,\"title\":\"One\"},{\"path\":\"a.rs\",\"line\":1,\"title\":\"Two\"}]}\n```");
        f.opened_mut(Kind::Pull).unwrap().skipped.insert(0);
        f.post_review();
        let (tag, msg) = sent(&mut f).remove(0);
        let comments = msg["body"]["comments"].as_array().unwrap();
        assert_eq!((comments.len(), comments[0]["line"].as_u64()), (1, Some(1)));
        f.reply(tag, Ok(json!({ "error": "no" })));
        let open = f.opened(Kind::Pull).unwrap();
        assert!(!open.posted && !open.posting_now);
        // Talking on in the same chat keeps the findings.
        finish(&mut f, &key, "Sure.");
        assert_eq!(f.opened(Kind::Pull).unwrap().review.as_ref().unwrap().findings.len(), 2);
    }

    #[test]
    fn an_answer_about_lines_stays_with_them_and_can_join_the_review() {
        let mut f = ready();
        open_pull(&mut f);
        let open = f.opened_mut(Kind::Pull).unwrap();
        open.select_line("a.rs", 2);
        open.select_line("a.rs", 1);
        f.ask_lines("Why?");
        let Act::Ask { key, prompt, .. } = f.take_acts().remove(0) else { panic!() };
        assert!(prompt.contains("Why?") && prompt.contains("a.rs"));
        f.ask_lines("Again?");
        finish(&mut f, &key, "Because.");
        f.note_answer(0);
        let open = f.opened(Kind::Pull).unwrap();
        assert_eq!((open.questions.len(), open.questions[0].at.from, open.questions[0].at.to, open.questions[0].answer.as_str()), (1, 1, 2, "Because."));
        assert_eq!(open.picked()[0].line, 2);
    }

    #[test]
    fn a_chosen_repository_without_a_checkout_has_no_chart() {
        let mut f = Forge { supported: true, ..Default::default() };
        f.place("/w", "o/n");
        let tag = sent(&mut f).remove(0).0;
        f.reply(tag, Ok(json!({ "host": "github.com", "slug": "o/n" })));
        assert!(f.chart_dir().is_err());
        f.repo.as_mut().unwrap().root = "/w".into();
        assert_eq!(f.chart_dir(), Ok(Some("/w")));
    }
}
