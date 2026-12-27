//! Git commit graph tab (`TabKind::Git`, `/git`, `Alt+G`), ported 1:1 from Orbit mobile
//! (`agy-pocket/android-egui/src/git_chart.rs`).
//!
//! Computes branch/merge lanes with `lusingander/serie`'s algorithm (`graph.rs`, MIT), shows the
//! files changed in the last clicked commit in a separate card at the top, and opens any changed
//! file directly in Acrux's vertically tiled Diff viewer (`EditorMode::Diff`), laid out like mobile.

pub mod graph;
mod paint;

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use egui::{
    Color32, CornerRadius, Id, Key, Modifiers, Rect, Role, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use serde_json::{Value, json};

use graph::{FileChange, Graph, RefKind};
use crate::ui::forge::api::Kind;
use crate::ui::forge::glue::GitForge;
use crate::ui::forge::kit::Kit;
use crate::ui::forge::state::Act;
use crate::ui::forge::{Forge, View, view as forge_view};
use crate::ui::prefs::Prefs;
use crate::orbit::remote::link::Reply as RemoteReply;
use crate::ui::PeerLink;
use crate::ui::editor::highlight::leaf_name;
use crate::ui::file_manager;
use crate::ui::fonts::{Family, TextStyle, Weight};
use crate::ui::fx::{self, Fx, selected_line::paint_selected_line};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::fade;
use crate::ui::style::Tokens;
use crate::ui::tip::Tip;
use crate::ui::tui_key::{KeyLook, TuiKey};

const MAX_COMMITS: usize = 250;
const ROW_H: f32 = 30.0;
const FILE_ROW_H: f32 = 28.0;
const GAP: f32 = 8.0;

pub struct CommitDiffReady {
    pub full_path: String,
    pub old_label: String,
    pub new_label: String,
    pub old_content: String,
    pub new_content: String,
}

pub enum GitAction {
    Recover(String, String, Option<PeerLink>),
    OpenDiff(CommitDiffReady),
    Toast(String),
    /// What the Issues and Pull requests modes ask of the app.
    Forge(Act),
    /// Choose the folder of the tab.
    PickFolder,
}

/// Which part of the Git tab holds the active row selection (selected, not widget-focused).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GitPane {
    #[default]
    Graph,
    Files,
}

enum Reply {
    Log(u64, Result<Graph, String>),
    Files { hash: String, result: Result<Vec<FileChange>, String> },
    Diff(Result<CommitDiffReady, String>),
    Action(Result<String, String>),
}

pub struct GitState {
    pub cwd: PathBuf,
    pub remote: Option<PeerLink>,
    pub graph: Option<Graph>,
    pub pane: GitPane,
    pub selected_hash: Option<String>,
    pub selected_file: usize,
    reveal_commit: bool,
    reveal_file: bool,
    files_by_hash: HashMap<String, Vec<FileChange>>,
    loading: bool,
    error: String,
    files_loading: bool,
    files_error: String,
    diff_loading_path: Option<String>,
    git_busy: bool,
    syncing: bool,
    sync_error: Option<String>,
    rx: Option<Receiver<Reply>>,
    tx: Option<mpsc::Sender<Reply>>,
    remote_log: Option<RemoteReply>,
    remote_files: Option<(String, RemoteReply)>,
    remote_diff: Option<RemoteReply>,
    remote_action: Option<RemoteReply>,
    demo: bool,
    /// The Issues and Pull requests modes, and the repository chosen for this folder.
    pub forge: GitForge,
    /// The folder the chart shows: `cwd`, or the checkout of the chosen repository.
    charted: PathBuf,
    /// Counts the local chart requests, to drop the answer to an older one.
    asked: u64,
}

impl GitState {
    pub fn new(cwd: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut s = Self {
            charted: cwd.clone(),
            cwd,
            remote: None,
            graph: None,
            pane: GitPane::Graph,
            selected_hash: None,
            selected_file: 0,
            reveal_commit: false,
            reveal_file: false,
            files_by_hash: HashMap::new(),
            loading: false,
            error: String::new(),
            files_loading: false,
            files_error: String::new(),
            diff_loading_path: None,
            git_busy: false,
            syncing: false,
            sync_error: None,
            rx: Some(rx),
            tx: Some(tx),
            remote_log: None,
            remote_files: None,
            remote_diff: None,
            remote_action: None,
            demo: false,
            forge: GitForge::default(),
            asked: 0,
        };
        s.refresh();
        s
    }

    pub fn linked(link: PeerLink, cwd: &str) -> Self {
        let mut s = Self {
            charted: PathBuf::from(cwd),
            cwd: PathBuf::from(cwd),
            remote: Some(link),
            graph: None,
            pane: GitPane::Graph,
            selected_hash: None,
            selected_file: 0,
            reveal_commit: false,
            reveal_file: false,
            files_by_hash: HashMap::new(),
            loading: false,
            error: String::new(),
            files_loading: false,
            files_error: String::new(),
            diff_loading_path: None,
            git_busy: false,
            syncing: false,
            sync_error: None,
            rx: None,
            tx: None,
            remote_log: None,
            remote_files: None,
            remote_diff: None,
            remote_action: None,
            demo: false,
            forge: GitForge::default(),
            asked: 0,
        };
        s.refresh();
        s
    }

    /// `ACRUX_DEMO_TABS=git-issues`, `git-prs`, `git-issue`, `git-pr` and `git-none` (empty) show the other modes.
    pub fn demo(name: &str) -> Self {
        let mut forge = Forge::default();
        forge.load_demo(matches!(name, "git-issue" | "git-pr"));
        if name == "git-none" {
            forge.load_empty_demo();
        }
        forge.view = match name {
            "git-issues" | "git-issue" => View::Issues,
            "git-prs" | "git-pr" | "git-none" => View::Pulls,
            _ => View::Chart,
        };
        let (graph, demo_files) = Graph::demo();
        let first = graph.commits.first().map(|c| c.hash.clone());
        Self {
            charted: PathBuf::from(&graph.root),
            cwd: PathBuf::from(&graph.root),
            remote: None,
            graph: Some(graph),
            pane: GitPane::Graph,
            selected_hash: first,
            selected_file: 0,
            reveal_commit: false,
            reveal_file: false,
            files_by_hash: demo_files.into_iter().collect(),
            loading: false,
            error: String::new(),
            files_loading: false,
            files_error: String::new(),
            diff_loading_path: None,
            git_busy: false,
            syncing: false,
            sync_error: None,
            rx: None,
            tx: None,
            remote_log: None,
            remote_files: None,
            remote_diff: None,
            remote_action: None,
            demo: true,
            forge: GitForge::with(forge),
            asked: 0,
        }
    }

    /// Gives the tab another folder on the same computer. The mode stays.
    pub fn assign(&mut self, cwd: &str) {
        if self.demo || self.cwd == std::path::Path::new(cwd) {
            return;
        }
        self.cwd = PathBuf::from(cwd);
        self.chart(self.cwd.clone());
    }

    fn chart(&mut self, dir: PathBuf) {
        self.charted = dir;
        self.graph = None;
        self.pane = GitPane::Graph;
        self.selected_hash = None;
        self.selected_file = 0;
        self.sync_error = None;
        self.files_error.clear();
        self.refresh();
    }

    pub fn tab_label(&self) -> String {
        if let (Some(kind), Some(repo)) = (self.forge.forge.view.kind(), &self.forge.forge.repo) {
            let what = if kind == Kind::Issue { "Issues" } else { repo.pull_short() };
            return format!("{what} · {}", repo.slug.rsplit('/').next().unwrap_or_default());
        }
        if let Some(b) = self.graph.as_ref().and_then(|g| g.head_branch.as_deref()) {
            format!("Git · {b}")
        } else {
            "Git".into()
        }
    }

    pub fn refresh(&mut self) {
        if self.demo {
            return;
        }
        self.loading = true;
        self.error.clear();
        if let Some(link) = &self.remote {
            let cwd = self.charted.to_string_lossy().into_owned();
            let req = json!({ "type": "git:log", "cwd": cwd, "limit": MAX_COMMITS });
            self.remote_log = Some(link.request(req));
        } else if let Some(tx) = self.tx.clone() {
            let cwd = self.charted.clone();
            self.asked += 1;
            let asked = self.asked;
            std::thread::spawn(move || {
                let v = crate::orbit::git::repo_log(&cwd, MAX_COMMITS);
                let _ = tx.send(Reply::Log(asked, Graph::from_json(&v)));
            });
        }
    }

    pub fn request_files(&mut self, hash: &str) {
        if self.demo || self.files_by_hash.contains_key(hash) {
            return;
        }
        self.files_loading = true;
        self.files_error.clear();
        let hash_owned = hash.to_owned();
        let root_str = self
            .graph
            .as_ref()
            .map(|g| g.root.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.charted.to_string_lossy().into_owned());
        if let Some(link) = &self.remote {
            let req = json!({ "type": "git:commit_files", "cwd": root_str, "hash": hash_owned });
            self.remote_files = Some((hash_owned, link.request(req)));
        } else if let Some(tx) = self.tx.clone() {
            let dir = PathBuf::from(root_str);
            std::thread::spawn(move || {
                let v = crate::orbit::git::commit_files(&dir, &hash_owned);
                let _ = tx.send(Reply::Files { hash: hash_owned, result: parse_files_reply(&v) });
            });
        }
    }

    fn request_diff(&mut self, hash: &str, file: &FileChange, actions: &mut Vec<GitAction>) {
        if self.demo {
            let short = hash.get(..7).unwrap_or(hash);
            actions.push(GitAction::OpenDiff(CommitDiffReady {
                full_path: format!("{}/{}", self.cwd.to_string_lossy(), file.path),
                old_label: format!("{short}^ (parent)"),
                new_label: short.to_owned(),
                old_content: "// Previous revision of this module\nfn render() {\n    paint_plain();\n}\n".into(),
                new_content: "// Updated revision with curved git lanes\nfn render() {\n    paint_curved_lanes();\n    paint_ref_badges();\n}\n".into(),
            }));
            return;
        }
        self.diff_loading_path = Some(file.path.clone());
        let hash_owned = hash.to_owned();
        let path_owned = file.path.clone();
        let old_owned = file.old_path.clone();
        let root_str = self
            .graph
            .as_ref()
            .map(|g| g.root.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.charted.to_string_lossy().into_owned());
        if let Some(link) = &self.remote {
            let req = json!({
                "type": "git:file_diff",
                "cwd": root_str,
                "hash": hash_owned,
                "path": path_owned,
                "oldPath": old_owned,
            });
            self.remote_diff = Some(link.request(req));
        } else if let Some(tx) = self.tx.clone() {
            let dir = PathBuf::from(root_str);
            std::thread::spawn(move || {
                let v = crate::orbit::git::commit_file_diff(
                    &dir,
                    &hash_owned,
                    &path_owned,
                    old_owned.as_deref(),
                );
                let _ = tx.send(Reply::Diff(parse_diff_reply(&v)));
            });
        }
    }

    pub fn toggle_pane(&mut self) {
        match self.pane {
            GitPane::Graph => {
                let len = self.selected_files_len();
                if len > 0 {
                    self.pane = GitPane::Files;
                    self.selected_file = self.selected_file.min(len.saturating_sub(1));
                    self.reveal_file = true;
                }
            }
            GitPane::Files => {
                self.pane = GitPane::Graph;
                self.reveal_commit = true;
            }
        }
    }

    fn selected_files_len(&self) -> usize {
        self.selected_hash
            .as_deref()
            .and_then(|h| self.files_by_hash.get(h))
            .map_or(0, Vec::len)
    }

    pub fn move_selection(&mut self, delta: isize) {
        let Some(graph) = self.graph.as_ref() else { return };
        if graph.commits.is_empty() {
            return;
        }
        let cur = self
            .selected_hash
            .as_deref()
            .and_then(|h| graph.row_of(h))
            .unwrap_or(0);
        let next = (cur as isize + delta).clamp(0, graph.commits.len() as isize - 1) as usize;
        let hash = graph.commits[next].hash.clone();
        self.selected_hash = Some(hash.clone());
        self.selected_file = 0;
        self.reveal_commit = true;
        self.request_files(&hash);
    }

    pub fn move_file_selection(&mut self, delta: isize) {
        let len = self.selected_files_len();
        if len == 0 {
            return;
        }
        self.selected_file = (self.selected_file as isize + delta).clamp(0, len as isize - 1) as usize;
        self.reveal_file = true;
    }

    fn selected_file_entry(&self) -> Option<(String, FileChange)> {
        let hash = self.selected_hash.as_deref()?;
        let files = self.files_by_hash.get(hash)?;
        let file = files.get(self.selected_file.min(files.len().saturating_sub(1)))?;
        Some((hash.to_owned(), file.clone()))
    }

    fn selected_checkout_target(&self) -> Option<(String, Option<String>)> {
        let graph = self.graph.as_ref()?;
        let hash = self.selected_hash.as_deref()?;
        let row = graph.row_of(hash)?;
        let local_branches: Vec<&str> = graph.refs[row]
            .iter()
            .filter(|r| r.kind == RefKind::Branch)
            .map(|r| r.name.as_str())
            .collect();
        let branch = (local_branches.len() == 1).then(|| local_branches[0].to_owned());
        Some((hash.to_owned(), branch))
    }

    fn copy_selected_hash(&self, ctx: &egui::Context, actions: &mut Vec<GitAction>) {
        let Some(hash) = self.selected_hash.as_deref() else {
            actions.push(GitAction::Toast("No commit selected".into()));
            return;
        };
        ctx.copy_text(hash.to_owned());
        let short = hash.get(..7).unwrap_or(hash);
        actions.push(GitAction::Toast(format!("Copied {short}")));
    }

    fn request_checkout(&mut self, actions: &mut Vec<GitAction>) {
        let Some((hash, branch)) = self.selected_checkout_target() else {
            actions.push(GitAction::Toast("No commit selected".into()));
            return;
        };
        if self.demo {
            let label = branch.clone().unwrap_or_else(|| hash.get(..7).unwrap_or(&hash).to_owned());
            if let Some(graph) = self.graph.as_mut() {
                graph.head_hash = Some(hash);
                graph.head_branch = branch;
            }
            actions.push(GitAction::Toast(format!("Checked out {label}")));
            return;
        }
        self.run_git_action(Some((hash, branch)));
    }

    fn run_git_action(&mut self, checkout: Option<(String, Option<String>)>) {
        if self.git_busy { return; }
        self.syncing = checkout.is_none();
        self.sync_error = None;
        self.git_busy = true;
        let root_str = self
            .graph
            .as_ref()
            .map(|g| g.root.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.charted.to_string_lossy().into_owned());
        if let Some(link) = &self.remote {
            let req = if let Some((hash, branch)) = checkout { json!({
                "type": "git:checkout",
                "cwd": root_str,
                "hash": hash,
                "branch": branch,
            }) } else { json!({"type":"git:sync", "cwd":root_str}) };
            self.remote_action = Some(link.request(req));
        } else if let Some(tx) = self.tx.clone() {
            let dir = PathBuf::from(root_str);
            std::thread::spawn(move || {
                let v = match checkout {
                    Some((hash, branch)) => crate::orbit::git::checkout(&dir, &hash, branch.as_deref()),
                    None => crate::orbit::git::sync_origin(&dir),
                };
                let _ = tx.send(Reply::Action(parse_action_reply(&v)));
            });
        }
    }

    /// Follows the repository chosen for the tab. `Err` says why there is no chart of it.
    fn follow_repo(&mut self) -> Result<(), &'static str> {
        let dir = self.forge.forge.chart_dir()?.map_or_else(|| self.cwd.clone(), PathBuf::from);
        if dir != self.charted && !self.demo {
            self.chart(dir);
        }
        Ok(())
    }

    fn poll(&mut self, ctx: &egui::Context, actions: &mut Vec<GitAction>) {
        let mut replies = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(reply) = rx.try_recv() {
                replies.push(reply);
            }
        }
        if let Some(res) = self.remote_log.as_ref().and_then(RemoteReply::take) {
            self.remote_log = None;
            replies.push(Reply::Log(self.asked, res.and_then(|v| Graph::from_json(&v))));
        }
        if let Some((hash, rep)) = self.remote_files.take() {
            if let Some(res) = rep.take() {
                replies.push(Reply::Files { hash, result: res.and_then(|v| parse_files_reply(&v)) });
            } else {
                self.remote_files = Some((hash, rep));
            }
        }
        if let Some(res) = self.remote_diff.as_ref().and_then(RemoteReply::take) {
            self.remote_diff = None;
            replies.push(Reply::Diff(res.and_then(|v| parse_diff_reply(&v))));
        }
        if let Some(res) = self.remote_action.as_ref().and_then(RemoteReply::take) {
            self.remote_action = None;
            replies.push(Reply::Action(res.and_then(|v| parse_action_reply(&v))));
        }
        let received = !replies.is_empty();
        let mut load_first: Option<String> = None;
        let mut do_refresh = false;
        for reply in replies {
            match reply {
                Reply::Log(asked, _) if asked != self.asked => {}
                Reply::Log(_, Ok(graph)) => {
                    self.loading = false;
                    self.error.clear();
                    self.files_by_hash.clear();
                    self.files_error.clear();
                    self.files_loading = false;
                    let keep = self
                        .selected_hash
                        .as_deref()
                        .filter(|h| graph.row_of(h).is_some())
                        .map(str::to_owned);
                    let sel = keep.or_else(|| graph.commits.first().map(|c| c.hash.clone()));
                    load_first.clone_from(&sel);
                    self.selected_hash = sel;
                    self.selected_file = 0;
                    self.graph = Some(graph);
                }
                Reply::Log(_, Err(err)) => {
                    self.loading = false;
                    self.graph = None;
                    self.selected_hash = None;
                    self.selected_file = 0;
                    self.pane = GitPane::Graph;
                    self.error = err;
                }
                Reply::Files { hash, result: Ok(files) } => {
                    self.files_loading = false;
                    self.files_error.clear();
                    if self.selected_hash.as_deref() == Some(hash.as_str()) {
                        self.selected_file = self.selected_file.min(files.len().saturating_sub(1));
                        if files.is_empty() {
                            self.pane = GitPane::Graph;
                        }
                    }
                    self.files_by_hash.insert(hash, files);
                }
                Reply::Files { result: Err(err), .. } => {
                    self.files_loading = false;
                    self.files_error = err;
                }
                Reply::Diff(Ok(diff)) => {
                    self.diff_loading_path = None;
                    actions.push(GitAction::OpenDiff(diff));
                }
                Reply::Diff(Err(err)) => {
                    self.diff_loading_path = None;
                    actions.push(GitAction::Toast(err));
                }
                Reply::Action(Ok(target)) => {
                    self.git_busy = false;
                    actions.push(GitAction::Toast(target));
                    do_refresh = true;
                }
                Reply::Action(Err(err)) => {
                    self.git_busy = false;
                    if self.syncing {
                        self.sync_error = Some(err);
                    } else {
                        actions.push(GitAction::Toast(err));
                    }
                }
            }
        }
        if do_refresh {
            self.refresh();
        } else if let Some(hash) = load_first {
            self.request_files(&hash);
        }
        if received
            || self.loading
            || self.files_loading
            || self.diff_loading_path.is_some()
            || self.git_busy
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }
}

fn parse_files_reply(v: &Value) -> Result<Vec<FileChange>, String> {
    if let Some(err) = v["error"].as_str().filter(|s| !s.is_empty()) {
        return Err(err.to_owned());
    }
    Ok(v["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(FileChange::from_json)
        .collect())
}

fn parse_diff_reply(v: &Value) -> Result<CommitDiffReady, String> {
    if let Some(err) = v["error"].as_str().filter(|s| !s.is_empty()) {
        return Err(err.to_owned());
    }
    Ok(CommitDiffReady {
        full_path: v["fullPath"]
            .as_str()
            .or_else(|| v["path"].as_str())
            .unwrap_or_default()
            .to_owned(),
        old_label: v["oldLabel"].as_str().unwrap_or("parent").to_owned(),
        new_label: v["newLabel"].as_str().unwrap_or("commit").to_owned(),
        old_content: v["oldContent"].as_str().unwrap_or_default().replace("\r\n", "\n"),
        new_content: v["newContent"].as_str().unwrap_or_default().replace("\r\n", "\n"),
    })
}

fn parse_action_reply(v: &Value) -> Result<String, String> {
    if v["ok"].as_bool().unwrap_or(false) {
        let target = v["target"].as_str().unwrap_or("commit");
        let shown = if target.len() > 12 && target.bytes().all(|b| b.is_ascii_hexdigit()) {
            &target[..7]
        } else {
            target
        };
        Ok(if v["type"] == "git:sync" { "Synced with origin".into() } else { format!("Checked out {shown}") })
    } else {
        Err(v["error"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("Checkout failed")
            .to_owned())
    }
}

pub fn show(
    ui: &mut Ui,
    git: &mut GitState,
    prefs: &Prefs,
    t: &Tokens,
    frost: Option<fx::Frost>,
    tab_id: u64,
    keyboard_active: bool,
) -> Vec<GitAction> {
    let mut actions = Vec::new();
    let cwd = git.cwd.to_string_lossy().into_owned();
    let acts = git.forge.tick(git.remote.as_ref(), &cwd, prefs, ui.ctx());
    actions.extend(acts.into_iter().map(GitAction::Forge));
    // Keys belong to a text field while one has them.
    let keyboard = keyboard_active && !ui.ctx().egui_wants_keyboard_input();
    if keyboard {
        git.forge.keys(ui);
    }
    let missing = git.follow_repo().err();
    git.poll(ui.ctx(), &mut actions);

    let area = crate::ui::mode::files_area(ui.ctx(), ui.available_rect_before_wrap());
    // Beside the rest of the tab while it draws; what it asks for is done in the next frame.
    let mut forge = std::mem::take(&mut git.forge.forge);
    let peer = git.remote.clone();
    let pick_folder = Cell::new(false);
    let kit = Kit { t, fx: Fx::of(ui.ctx()), frost, peer: peer.as_ref().map(PeerLink::url), tab: tab_id, now: Kit::time(forge.demo), folder: &cwd, pick_folder: &pick_folder };
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        if forge.view == View::Chart {
            show_chart(ui, git, &mut forge, missing, &kit, keyboard, &mut actions);
        } else {
            forge_view::show(ui, &mut forge, &kit);
        }
    });
    if pick_folder.get() {
        actions.push(GitAction::PickFolder);
    }
    if forge.has_acts() {
        ui.ctx().request_repaint();
    }
    git.forge.forge = forge;
    actions
}

fn show_chart(ui: &mut Ui, git: &mut GitState, forge: &mut Forge, missing: Option<&str>, kit: &Kit, keyboard_active: bool, actions: &mut Vec<GitAction>) {
    let (t, frost, fx_clock, tab_id) = (kit.t, kit.frost, kit.fx, kit.tab);
    let can_sync = !git.demo && !git.loading && !git.git_busy && git.graph.is_some();
    let mut sync = false;
    if keyboard_active {
        let consume = |mods: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(mods, key));
        if consume(Modifiers::NONE, Key::Tab)
            || consume(Modifiers::SHIFT, Key::Tab)
            || (git.pane == GitPane::Files && consume(Modifiers::NONE, Key::Escape))
        {
            git.toggle_pane();
        } else if consume(Modifiers::NONE, Key::ArrowDown) {
            match git.pane {
                GitPane::Files => git.move_file_selection(1),
                GitPane::Graph => git.move_selection(1),
            }
        } else if consume(Modifiers::NONE, Key::ArrowUp) {
            match git.pane {
                GitPane::Files => git.move_file_selection(-1),
                GitPane::Graph => git.move_selection(-1),
            }
        } else if consume(Modifiers::NONE, Key::Enter) {
            match git.pane {
                GitPane::Files => {
                    if let Some((hash, file)) = git.selected_file_entry() {
                        git.request_diff(&hash, &file, actions);
                    }
                }
                GitPane::Graph => git.toggle_pane(),
            }
        } else if can_sync && consume(Modifiers::NONE, Key::S) {
            sync = true;
        } else if consume(Modifiers::NONE, Key::C) {
            git.request_checkout(actions);
        } else if consume(Modifiers::NONE, Key::Y) {
            git.copy_selected_hash(ui.ctx(), actions);
        } else if consume(Modifiers::NONE, Key::R) {
            git.refresh();
        }
    }

    let mut do_refresh = false;
    let mut do_checkout = false;
    let mut do_copy_hash = false;
    let mut clicked_commit: Option<String> = None;
    let mut clicked_file: Option<(usize, String, FileChange)> = None;

    let has_selected = git.selected_hash.is_some();
    let branch_label = git
        .graph
        .as_ref()
        .and_then(|g| g.head_branch.clone())
        .unwrap_or_else(|| "Git".into());
    let count_label = git
        .graph
        .as_ref()
        .map(|g| format!("{} commits", g.commits.len()))
        .unwrap_or_default();

    // 0. Shared 30 pt toolbar pill row
    kit.toolbar(ui, "git-toolbar", |ui| {
        forge_view::mode_switch(ui, forge, kit);
        forge_view::repo_key(ui, forge, kit);
        let _ = TuiKey::new(&branch_label, KeyLook::Agent)
            .icon(Icon::Branch, 13.0)
            .show(ui, t);
        if TuiKey::new(
            if git.loading { "Loading…" } else { "Refresh" },
            KeyLook::Tone(t.info),
        )
        .icon(Icon::Refresh, 13.0)
        .enabled(!git.loading)
        .show(ui, t)
        .clicked()
        {
            do_refresh = true;
        }
        let syncing = git.git_busy && git.syncing;
        sync |= TuiKey::new(if syncing { "Syncing…" } else { "Sync" }, KeyLook::Tone(t.info))
            .enabled(can_sync)
            .show(ui, t)
            .tip("Pull then push the current branch to origin (fast-forward only, S)")
            .clicked();
        if TuiKey::new(
            if git.git_busy && !syncing { "Checking out…" } else { "Checkout" },
            KeyLook::Tone(t.purple),
        )
        .icon(Icon::Check, 13.0)
        .enabled(has_selected && !git.git_busy)
        .show(ui, t)
        .tip("Checkout selected commit or branch (C)")
        .clicked()
        {
            do_checkout = true;
        }
        if TuiKey::new("Copy hash", KeyLook::Tone(t.info))
            .icon(Icon::Copy, 13.0)
            .enabled(has_selected)
            .show(ui, t)
            .tip("Copy selected commit hash (Y)")
            .clicked()
        {
            do_copy_hash = true;
        }
        if !count_label.is_empty() {
            ui.add_space(4.0);
            ui.label(
                TextStyle::new(Family::Mono, Weight::W500, 12.0)
                    .rich(&count_label)
                    .color(t.muted),
            );
        }
    });

    ui.add_space(12.0);
    forge_view::repo_bar(ui, forge, kit);
    if let Some(reason) = missing {
        return empty_surface(ui, t, frost, fx_clock, reason);
    }

    if let Some(error) = &git.sync_error {
        ui.label(error);
        if TuiKey::new("Ask agent to rebase and sync", KeyLook::Agent)
            .show(ui, t).clicked()
            && let Some(graph) = &git.graph
        {
            let root = graph.root.clone();
            let branch = graph.head_branch.as_deref().unwrap_or("(detached)");
            let prompt = format!("Git sync failed in {root:?} on branch {branch:?} ({error}). Verify the repository and current branch first. Preserve uncommitted work. Fetch origin, rebase local commits onto the matching origin branch if needed, then retry fast-forward pull and push to that branch. Never force push. Stop and ask if the branch changed, conflicts are ambiguous, or credentials are needed.");
            actions.push(GitAction::Recover(root, prompt, git.remote.clone()));
            git.sync_error = None;
        }
    }
    if git.loading && git.graph.is_none() {
        empty_surface(ui, t, frost, fx_clock, "Loading Git commit graph…");
        return;
    }
    if !git.error.is_empty() && git.graph.is_none() {
        let msg = git.error.clone();
        empty_surface(ui, t, frost, fx_clock, &msg);
        if do_refresh {
            git.refresh();
        }
        return;
    }
    let Some(graph) = git.graph.as_ref() else {
        empty_surface(ui, t, frost, fx_clock, "No commits in this repository.");
        return;
    };

    let avail = ui.available_size();
    let peer_url = git.remote.as_ref().map(PeerLink::url);
    let pane = git.pane;
    let selected_file = git.selected_file;
    let reveal_file = std::mem::take(&mut git.reveal_file);
    let reveal_commit = std::mem::take(&mut git.reveal_commit);

    // 1. Separate top card: files changed in the last clicked commit
    if let Some(sel_hash) = git.selected_hash.as_deref()
        && let Some(row) = graph.row_of(sel_hash)
    {
        let commit = &graph.commits[row];
        let files = git.files_by_hash.get(sel_hash);
        let max_panel_h = (avail.y * 0.34).clamp(96.0, 220.0);
        let files_count = files.map_or(0, Vec::len);
        let body_h = if git.files_loading || !git.files_error.is_empty() || files_count == 0 {
            34.0
        } else {
            (files_count as f32 * FILE_ROW_H + 6.0).min(max_panel_h - 38.0)
        };
        let card_h = (44.0 + body_h).min(max_panel_h);
        let (card_rect, _) = ui.allocate_exact_size(vec2(avail.x, card_h), Sense::hover());
        fx::work_surface(ui.painter(), card_rect, t, frost, fx_clock);
        ui.scope_builder(UiBuilder::new().max_rect(card_rect.shrink2(vec2(10.0, 6.0))), |ui| {
            ui.horizontal(|ui| {
                let hash_g = TextStyle::new(Family::Mono, Weight::W600, 12.0)
                    .galley(ui, commit.short_hash(), t.ramp_ink[0]);
                let badge_w = hash_g.size().x + 10.0;
                let (br, _) = ui.allocate_exact_size(vec2(badge_w, 20.0), Sense::hover());
                ui.painter().rect(
                    br,
                    CornerRadius::same(6),
                    t.soft[0],
                    Stroke::new(1.0, fade(t.ramp[0], 0.42)),
                    StrokeKind::Inside,
                );
                ui.painter().galley(
                    pos2(br.left() + 5.0, br.center().y - hash_g.size().y * 0.5),
                    hash_g,
                    t.ramp_ink[0],
                );
                ui.add_space(4.0);
                let meta = if files.is_some() {
                    format!("{files_count} {}", if files_count == 1 { "file" } else { "files" })
                } else if git.files_loading {
                    "Loading…".into()
                } else {
                    String::new()
                };
                let meta_g = TextStyle::new(Family::Mono, Weight::W500, 10.5)
                    .galley(ui, &meta, t.muted);
                let subj_w = (ui.available_width() - meta_g.size().x - 8.0).max(40.0);
                let (sr, _) = ui.allocate_exact_size(vec2(subj_w, 20.0), Sense::hover());
                let subj_g = TextStyle::new(Family::Sans, Weight::W600, 12.0)
                    .galley(ui, &commit.subject, t.text);
                ui.painter().with_clip_rect(sr).galley(
                    pos2(sr.left(), sr.center().y - subj_g.size().y * 0.5),
                    subj_g,
                    t.text,
                );
                if !meta.is_empty() {
                    let (mr, _) = ui.allocate_exact_size(vec2(meta_g.size().x + 4.0, 20.0), Sense::hover());
                    ui.painter().galley(
                        pos2(mr.right() - meta_g.size().x, mr.center().y - meta_g.size().y * 0.5),
                        meta_g,
                        t.muted,
                    );
                }
            });
            ui.add_space(4.0);
            if git.files_loading && files.is_none() {
                ui.label(
                    TextStyle::new(Family::Sans, Weight::W400, 12.0)
                        .rich("Loading changed files…")
                        .color(t.muted),
                );
            } else if !git.files_error.is_empty() {
                ui.label(
                    TextStyle::new(Family::Sans, Weight::W400, 12.0)
                        .rich(&git.files_error)
                        .color(t.danger),
                );
            } else if let Some(list) = files {
                if list.is_empty() {
                    ui.label(
                        TextStyle::new(Family::Sans, Weight::W400, 12.0)
                            .rich("No file changes recorded for this commit.")
                            .color(t.muted),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt(Id::unique(("git-commit-files", tab_id)))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (idx, file) in list.iter().enumerate() {
                                let row_w = ui.available_width();
                                let is_file_selected = pane == GitPane::Files && idx == selected_file;
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(row_w, FILE_ROW_H), Sense::click());
                                resp.widget_info(|| {
                                    WidgetInfo::selected(
                                        Role::Button,
                                        true,
                                        is_file_selected,
                                        leaf_name(&file.path),
                                    )
                                });
                                if is_file_selected && reveal_file {
                                    ui.scroll_to_rect(r, None);
                                }
                                let loading_this =
                                    git.diff_loading_path.as_deref() == Some(file.path.as_str());
                                if is_file_selected {
                                    paint_selected_line(ui.painter(), r, t.fx.agent, fx_clock, None);
                                } else if resp.hovered() || loading_this {
                                    ui.painter().rect_filled(r, CornerRadius::same(7), t.hover);
                                }
                                paint_file_row(ui, r, file, loading_this, peer_url, t);
                                if resp.tip("Open commit diff in Diff viewer").clicked() {
                                    clicked_file = Some((idx, sel_hash.to_owned(), file.clone()));
                                }
                            }
                        });
                }
            }
        });
        ui.add_space(GAP);
    }

    // 2. Bottom work surface: virtualized commit graph
    let graph_avail = ui.available_size();
    let (surf_rect, _) =
        ui.allocate_exact_size(vec2(graph_avail.x, graph_avail.y.max(80.0)), Sense::hover());
    fx::work_surface(ui.painter(), surf_rect, t, frost, fx_clock);

    let lane_cols = (graph.max_pos_x + 1).clamp(1, 10);
    let graph_col_w = (lane_cols as f32 * paint::LANE_W + 8.0).min(surf_rect.width() * 0.42);
    let wide = surf_rect.width() >= 520.0;
    let selected_hash = git.selected_hash.as_deref();
    let head_hash = graph.head_hash.as_deref();
    let head_branch = graph.head_branch.as_deref();

    ui.scope_builder(UiBuilder::new().max_rect(surf_rect.shrink2(vec2(4.0, 4.0))), |ui| {
        egui::ScrollArea::vertical()
            .id_salt(Id::unique(("git-commit-graph", tab_id)))
            .auto_shrink([false, false])
            .show_rows(ui, ROW_H, graph.commits.len(), |ui, range| {
                for row in range {
                    let commit = &graph.commits[row];
                    let is_selected = selected_hash == Some(commit.hash.as_str());
                    let is_head = head_hash == Some(commit.hash.as_str());
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    resp.widget_info(|| {
                        WidgetInfo::selected(Role::Button, true, is_selected, commit.short_hash())
                    });
                    if is_selected {
                        if pane == GitPane::Graph {
                            paint_selected_line(ui.painter(), r, t.fx.agent, fx_clock, None);
                        } else {
                            ui.painter().rect_filled(r, CornerRadius::same(6), fade(t.ramp[0], 0.10));
                            let rail = Rect::from_min_size(r.min, vec2(2.0, r.height()));
                            ui.painter().rect_filled(rail, CornerRadius::same(1), fade(t.ramp[0], 0.45));
                        }
                        if reveal_commit {
                            ui.scroll_to_rect(r, None);
                        }
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(6), t.hover);
                    }

                    let graph_rect =
                        Rect::from_min_size(pos2(r.left() + 6.0, r.top()), vec2(graph_col_w, r.height()));
                    paint::paint_graph_cell(
                        ui.painter(),
                        graph_rect,
                        graph.pos_x[row],
                        &graph.edges[row],
                        commit,
                        is_head,
                        t,
                    );

                    let mut x = graph_rect.right() + 4.0;
                    let cy = r.center().y;
                    let right_meta = if wide {
                        format!("{}  {}  {}", commit.short_hash(), commit.author, commit.date)
                    } else {
                        commit.short_hash().to_owned()
                    };
                    let meta_g = TextStyle::new(Family::Mono, Weight::W400, 10.5)
                        .galley(ui, &right_meta, t.muted);
                    let meta_w = meta_g.size().x + 14.0;
                    let content_right = (r.right() - meta_w).max(x + 24.0);

                    for git_ref in &graph.refs[row] {
                        let is_head_branch = head_branch == Some(git_ref.name.as_str());
                        let used = paint::paint_ref_badge(
                            ui,
                            x,
                            cy,
                            content_right,
                            git_ref,
                            is_head_branch,
                            t,
                        );
                        if used == 0.0 {
                            break;
                        }
                        x += used;
                    }

                    if content_right > x + 12.0 {
                        let subj_rect =
                            Rect::from_min_max(pos2(x, r.top()), pos2(content_right, r.bottom()));
                        let subj_g = TextStyle::new(
                            Family::Sans,
                            if is_selected { Weight::W600 } else { Weight::W400 },
                            13.0,
                        )
                        .galley(
                            ui,
                            &commit.subject,
                            if is_selected { t.text } else { t.text2 },
                        );
                        ui.painter().with_clip_rect(subj_rect).galley(
                            pos2(subj_rect.left(), cy - subj_g.size().y * 0.5),
                            subj_g,
                            t.text,
                        );
                    }

                    ui.painter().galley(
                        pos2(r.right() - meta_g.size().x - 6.0, cy - meta_g.size().y * 0.5),
                        meta_g,
                        t.muted,
                    );

                    if resp.clicked() {
                        clicked_commit = Some(commit.hash.clone());
                    }
                }
            });
    });

    if do_refresh {
        git.refresh();
    }
    if sync && can_sync {
        git.run_git_action(None);
    }
    if do_checkout {
        git.request_checkout(actions);
    }
    if do_copy_hash {
        git.copy_selected_hash(ui.ctx(), actions);
    }
    if let Some(hash) = clicked_commit {
        git.pane = GitPane::Graph;
        git.selected_hash = Some(hash.clone());
        git.selected_file = 0;
        git.files_error.clear();
        git.request_files(&hash);
    }
    if let Some((idx, hash, file)) = clicked_file {
        git.pane = GitPane::Files;
        git.selected_file = idx;
        git.request_diff(&hash, &file, actions);
    }
}

pub(crate) fn empty_surface(ui: &mut Ui, t: &Tokens, frost: Option<fx::Frost>, fx_clock: Fx, message: &str) {
    let avail = ui.available_size();
    let (r, _) = ui.allocate_exact_size(vec2(avail.x, avail.y.max(120.0)), Sense::hover());
    fx::work_surface(ui.painter(), r, t, frost, fx_clock);
    let g = TextStyle::new(Family::Sans, Weight::W500, 13.0).galley(ui, message, t.muted);
    ui.painter().galley(r.center() - g.size() * 0.5, g, t.muted);
}

pub(crate) fn paint_file_row(
    ui: &Ui,
    r: Rect,
    file: &FileChange,
    loading: bool,
    peer: Option<&str>,
    t: &Tokens,
) {
    let cy = r.center().y;
    let p = ui.painter();
    let (badge_col, badge_txt) = match file.status.as_str() {
        "A" => (t.success, "A"),
        "D" => (t.danger, "D"),
        "R" => (t.info, "R"),
        "C" => (t.info, "C"),
        _ => (t.warning, "M"),
    };
    let badge_rect = Rect::from_min_size(pos2(r.left() + 4.0, cy - 9.0), vec2(18.0, 18.0));
    p.rect(
        badge_rect,
        CornerRadius::same(5),
        fade(badge_col, 0.16),
        Stroke::new(1.0, fade(badge_col, 0.42)),
        StrokeKind::Inside,
    );
    let bg = TextStyle::new(Family::Mono, Weight::W600, 10.5).galley(ui, badge_txt, badge_col);
    p.galley(badge_rect.center() - bg.size() * 0.5, bg, badge_col);

    let mut right = r.right() - 6.0;
    if loading {
        let g = TextStyle::new(Family::Sans, Weight::W500, 10.5).galley(ui, "Opening…", t.ramp_ink[0]);
        right -= g.size().x;
        p.galley(pos2(right, cy - g.size().y * 0.5), g, t.ramp_ink[0]);
        right -= 8.0;
    } else {
        if let Some(del) = file.deletions
            && del > 0
        {
            let txt = format!("-{del}");
            let g = TextStyle::new(Family::Mono, Weight::W500, 10.5).galley(ui, &txt, t.danger);
            right -= g.size().x;
            p.galley(pos2(right, cy - g.size().y * 0.5), g, t.danger);
            right -= 6.0;
        }
        if let Some(add) = file.additions
            && add > 0
        {
            let txt = format!("+{add}");
            let g = TextStyle::new(Family::Mono, Weight::W500, 10.5).galley(ui, &txt, t.success);
            right -= g.size().x;
            p.galley(pos2(right, cy - g.size().y * 0.5), g, t.success);
            right -= 8.0;
        }
    }

    let name = leaf_name(&file.path);
    let dir = file.path.rsplit_once('/').map_or("", |(d, _)| d);
    let name_col: Color32 = file_manager::filename(&file.path, peer, t).unwrap_or(t.text);
    let icon_x = badge_rect.right() + 10.0;
    paint_icon(p, Icon::File, pos2(icon_x, cy), 12.0, t.muted);

    let text_left = icon_x + 10.0;
    let text_rect = Rect::from_min_max(pos2(text_left, r.top()), pos2(right.max(text_left), r.bottom()));
    let name_g = TextStyle::new(Family::Mono, Weight::W600, 12.0).galley(ui, name, name_col);
    let name_w = name_g.size().x;
    p.with_clip_rect(text_rect).galley(
        pos2(text_left, cy - name_g.size().y * 0.5),
        name_g,
        name_col,
    );
    if !dir.is_empty() && text_left + name_w + 8.0 < text_rect.right() {
        let dir_g = TextStyle::new(Family::Mono, Weight::W400, 10.5).galley(ui, dir, t.muted);
        p.with_clip_rect(text_rect).galley(
            pos2(text_left + name_w + 8.0, cy - dir_g.size().y * 0.5),
            dir_g,
            t.muted,
        );
    }
}

#[cfg(test)]
mod folder_tests {
    use super::*;
    use crate::ui::{Acrux, Tab, TabKind, editor, file_manager};

    fn app(tabs: Vec<TabKind>) -> Acrux {
        let mut app = Acrux::new(&egui::Context::default(), Some("empty".into()));
        app.tabs = tabs.into_iter().enumerate().map(|(i, kind)| Acrux::blank_tab(1000 + i as u64, kind)).collect();
        app.active = 0;
        app
    }

    fn files(dir: &str) -> TabKind {
        let mut fm = file_manager::FileManagerState::demo();
        fm.cwd = dir.into();
        TabKind::Files(Box::new(fm))
    }

    fn git(dir: &std::path::Path) -> TabKind {
        TabKind::Git(Box::new(GitState::new(dir.into())))
    }

    #[test]
    fn a_new_git_tab_takes_the_folder_of_the_tab_before() {
        let dir = std::env::temp_dir().to_string_lossy().into_owned();
        let mut app = app(vec![files("/"), files(&dir), TabKind::Editor(Box::new(editor::EditorState::demo())), TabKind::Usage]);
        assert_eq!(app.git_folder().unwrap().1, "/");
        // A tab without a folder of its own: the last one that had one, not the first or the app's.
        app.last_folder_tab = Some(1001);
        for index in [2, 3] {
            app.active = index;
            assert_eq!(app.git_folder().unwrap().1, dir);
        }
        // That tab is closed: the workspace used last.
        app.tabs.drain(..2);
        app.active = 0;
        app.config.recent_workspaces = vec!["/no/such/folder".into(), "/".into()];
        assert_eq!(app.git_folder().unwrap().1, "/");
    }

    #[test]
    fn the_git_tab_on_the_folder_is_found_and_can_be_given_another() {
        let dir = std::env::temp_dir();
        let mut app = app(vec![files("/"), git(&dir), git("/".as_ref())]);
        let folder = app.git_folder().unwrap();
        assert_eq!(app.git_tab_in(&folder), Some(2));
        app.active = 1;
        let tab = app.focused_mut().and_then(Tab::git_mut).unwrap();
        tab.forge.forge.view = View::Issues;
        tab.selected_hash = Some("old".into());
        tab.assign("/");
        assert_eq!((tab.cwd.to_str(), tab.charted.to_str()), (Some("/"), Some("/")));
        assert!(tab.selected_hash.is_none() && tab.forge.forge.view == View::Issues);
        assert_eq!(app.focused_cwd(), "/");
    }
}
