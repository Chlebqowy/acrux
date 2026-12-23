//! Git commit graph tab (`TabKind::Git`, `/git`, `Alt+G`), ported 1:1 from Orbit mobile
//! (`agy-pocket/android-egui/src/git_chart.rs`).
//!
//! Computes branch/merge lanes with `lusingander/serie`'s algorithm (`graph.rs`, MIT), shows the
//! files changed in the last clicked commit in a separate card at the top, and opens any changed
//! file directly in Acrux's side-by-side Diff viewer (`EditorMode::Diff`).

pub mod graph;
mod paint;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use egui::{
    Align, Color32, CornerRadius, Id, Key, Layout, Modifiers, Rect, Role, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use serde_json::{Value, json};

use graph::{FileChange, Graph};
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
use crate::ui::tui_key::{KEY_H, KeyLook, TuiKey};

const MAX_COMMITS: usize = 250;
const ROW_H: f32 = 30.0;
const FILE_ROW_H: f32 = 28.0;
const GAP: f32 = 10.0;

pub struct CommitDiffReady {
    pub full_path: String,
    pub old_label: String,
    pub new_label: String,
    pub old_content: String,
    pub new_content: String,
}

pub enum GitAction {
    OpenDiff(CommitDiffReady),
    Toast(String),
}

enum Reply {
    Log(Result<Graph, String>),
    Files { hash: String, result: Result<Vec<FileChange>, String> },
    Diff(Result<CommitDiffReady, String>),
}

pub struct GitState {
    pub cwd: PathBuf,
    pub remote: Option<PeerLink>,
    pub graph: Option<Graph>,
    pub selected_hash: Option<String>,
    files_by_hash: HashMap<String, Vec<FileChange>>,
    loading: bool,
    error: String,
    files_loading: bool,
    files_error: String,
    diff_loading_path: Option<String>,
    rx: Option<Receiver<Reply>>,
    tx: Option<mpsc::Sender<Reply>>,
    remote_log: Option<RemoteReply>,
    remote_files: Option<(String, RemoteReply)>,
    remote_diff: Option<RemoteReply>,
    demo: bool,
}

impl GitState {
    pub fn new(cwd: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut s = Self {
            cwd,
            remote: None,
            graph: None,
            selected_hash: None,
            files_by_hash: HashMap::new(),
            loading: false,
            error: String::new(),
            files_loading: false,
            files_error: String::new(),
            diff_loading_path: None,
            rx: Some(rx),
            tx: Some(tx),
            remote_log: None,
            remote_files: None,
            remote_diff: None,
            demo: false,
        };
        s.refresh();
        s
    }

    pub fn linked(link: PeerLink, cwd: &str) -> Self {
        let mut s = Self {
            cwd: PathBuf::from(cwd),
            remote: Some(link),
            graph: None,
            selected_hash: None,
            files_by_hash: HashMap::new(),
            loading: false,
            error: String::new(),
            files_loading: false,
            files_error: String::new(),
            diff_loading_path: None,
            rx: None,
            tx: None,
            remote_log: None,
            remote_files: None,
            remote_diff: None,
            demo: false,
        };
        s.refresh();
        s
    }

    pub fn demo() -> Self {
        let (graph, demo_files) = Graph::demo();
        let first = graph.commits.first().map(|c| c.hash.clone());
        Self {
            cwd: PathBuf::from(&graph.root),
            remote: None,
            graph: Some(graph),
            selected_hash: first,
            files_by_hash: demo_files.into_iter().collect(),
            loading: false,
            error: String::new(),
            files_loading: false,
            files_error: String::new(),
            diff_loading_path: None,
            rx: None,
            tx: None,
            remote_log: None,
            remote_files: None,
            remote_diff: None,
            demo: true,
        }
    }

    pub fn tab_label(&self) -> String {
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
            let cwd = self.cwd.to_string_lossy().into_owned();
            let req = json!({ "type": "git:log", "cwd": cwd, "limit": MAX_COMMITS });
            self.remote_log = Some(link.request(req));
        } else if let Some(tx) = self.tx.clone() {
            let cwd = self.cwd.clone();
            std::thread::spawn(move || {
                let v = crate::orbit::git::repo_log(&cwd, MAX_COMMITS);
                let _ = tx.send(Reply::Log(Graph::from_json(&v)));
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
            .unwrap_or_else(|| self.cwd.to_string_lossy().into_owned());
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
            .unwrap_or_else(|| self.cwd.to_string_lossy().into_owned());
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
        self.request_files(&hash);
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
            replies.push(Reply::Log(res.and_then(|v| Graph::from_json(&v))));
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
        let received = !replies.is_empty();
        let mut load_first: Option<String> = None;
        for reply in replies {
            match reply {
                Reply::Log(Ok(graph)) => {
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
                    self.graph = Some(graph);
                }
                Reply::Log(Err(err)) => {
                    self.loading = false;
                    self.graph = None;
                    self.selected_hash = None;
                    self.error = err;
                }
                Reply::Files { hash, result: Ok(files) } => {
                    self.files_loading = false;
                    self.files_error.clear();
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
            }
        }
        if let Some(hash) = load_first {
            self.request_files(&hash);
        }
        if received || self.loading || self.files_loading || self.diff_loading_path.is_some() {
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

pub fn show(
    ui: &mut Ui,
    git: &mut GitState,
    t: &Tokens,
    frost: Option<fx::Frost>,
    tab_id: u64,
    keyboard_active: bool,
) -> Vec<GitAction> {
    let area = crate::ui::mode::files_area(ui.ctx(), ui.available_rect_before_wrap());
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        show_inner(ui, git, t, frost, tab_id, keyboard_active)
    })
    .inner
}

fn show_inner(
    ui: &mut Ui,
    git: &mut GitState,
    t: &Tokens,
    frost: Option<fx::Frost>,
    tab_id: u64,
    keyboard_active: bool,
) -> Vec<GitAction> {
    let mut actions = Vec::new();
    git.poll(ui.ctx(), &mut actions);

    if keyboard_active {
        let consume = |key: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if consume(Key::ArrowDown) {
            git.move_selection(1);
        } else if consume(Key::ArrowUp) {
            git.move_selection(-1);
        } else if consume(Key::R) {
            git.refresh();
        }
    }

    let fx_clock = Fx::of(ui.ctx());
    let mut do_refresh = false;
    let mut clicked_commit: Option<String> = None;
    let mut clicked_file: Option<(String, FileChange)> = None;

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
    let vw = ui.available_width();
    let (tb_rect, _) = ui.allocate_exact_size(vec2(vw, KEY_H), Sense::hover());
    let mut tb_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(tb_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    tb_ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
    let _ = TuiKey::new(&branch_label, KeyLook::Agent)
        .icon(Icon::Branch, 13.0)
        .show(&mut tb_ui, t);
    if TuiKey::new(
        if git.loading { "Loading…" } else { "Refresh" },
        KeyLook::Tone(t.info),
    )
    .icon(Icon::Refresh, 13.0)
    .enabled(!git.loading)
    .show(&mut tb_ui, t)
    .clicked()
    {
        do_refresh = true;
    }
    if !count_label.is_empty() {
        tb_ui.add_space(4.0);
        tb_ui.label(
            TextStyle::new(Family::Mono, Weight::W500, 12.0)
                .rich(&count_label)
                .color(t.muted),
        );
    }

    ui.add_space(12.0);

    if git.loading && git.graph.is_none() {
        empty_surface(ui, t, frost, fx_clock, "Loading Git commit graph…");
        return actions;
    }
    if !git.error.is_empty() && git.graph.is_none() {
        let msg = git.error.clone();
        empty_surface(ui, t, frost, fx_clock, &msg);
        if do_refresh {
            git.refresh();
        }
        return actions;
    }
    let Some(graph) = git.graph.as_ref() else {
        empty_surface(ui, t, frost, fx_clock, "No commits in this repository.");
        return actions;
    };

    let avail = ui.available_size();
    let peer_url = git.remote.as_ref().map(PeerLink::url);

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
        fx::work_surface(ui.painter(), card_rect, t.code, t.border, frost, fx_clock);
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
                            for file in list {
                                let row_w = ui.available_width();
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(row_w, FILE_ROW_H), Sense::click());
                                resp.widget_info(|| {
                                    WidgetInfo::labeled(Role::Button, true, leaf_name(&file.path))
                                });
                                let loading_this =
                                    git.diff_loading_path.as_deref() == Some(file.path.as_str());
                                if resp.hovered() || loading_this {
                                    ui.painter().rect_filled(r, CornerRadius::same(7), t.hover);
                                }
                                paint_file_row(ui, r, file, loading_this, peer_url, t);
                                if resp.tip("Open commit diff in Diff viewer").clicked() {
                                    clicked_file = Some((sel_hash.to_owned(), file.clone()));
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
    fx::work_surface(ui.painter(), surf_rect, t.code, t.border, frost, fx_clock);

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
                        paint_selected_line(ui.painter(), r, t.fx.agent, fx_clock, None);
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
    if let Some(hash) = clicked_commit {
        git.selected_hash = Some(hash.clone());
        git.files_error.clear();
        git.request_files(&hash);
    }
    if let Some((hash, file)) = clicked_file {
        git.request_diff(&hash, &file, &mut actions);
    }
    actions
}

fn empty_surface(ui: &mut Ui, t: &Tokens, frost: Option<fx::Frost>, fx_clock: Fx, message: &str) {
    let avail = ui.available_size();
    let (r, _) = ui.allocate_exact_size(vec2(avail.x, avail.y.max(120.0)), Sense::hover());
    fx::work_surface(ui.painter(), r, t.code, t.border, frost, fx_clock);
    let g = TextStyle::new(Family::Sans, Weight::W500, 13.0).galley(ui, message, t.muted);
    ui.painter().galley(r.center() - g.size() * 0.5, g, t.muted);
}

fn paint_file_row(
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
