//! One issue or pull request: what it says and what the agent makes of it. A request also shows its
//! whole diff on the page, with the agent's findings and answers under the lines they are about.

use egui::{Align, Ui, vec2};

use super::api::*;
use super::kit::{DiffLook, Hue, Icon, Kit, Type};
use super::state::{Act, FileView, Forge, Open, Run, Task};
use super::view::{ask_file, row, state_icon};

const MAX_W: f32 = 860.0;
/// Diffs may use more of a wide window than text.
const MAX_DIFF_W: f32 = 1200.0;

/// The questions one click asks about marked lines.
const ASKS: [(&str, &str); 3] = [
    ("Explain", "Explain what this does and why it was changed."),
    ("Find bugs", "Does this have bugs or miss cases? Name the inputs that break it."),
    ("Improve", "How would you write this better? Show the code."),
];

/// A click, applied once drawing is done.
enum Do {
    Insight,
    Debug,
    Review,
    Chat { fix: bool, one: Option<usize> },
    Stop,
    Browser,
    Post,
    Ask(String),
    AskFile(usize),
    Cancel,
    Note(usize),
    Toggle(usize),
    Line(String, u64),
    Select(String, u64),
}

pub(super) fn show(ui: &mut Ui, forge: &mut Forge, kind: Kind, repo: &Repo, kit: &Kit) {
    let area = ui.available_rect_before_wrap();
    kit.surface(ui, area);
    forge.load_diffs();
    let mut todo = None;
    let run = forge.opened(kind).and_then(|o| forge.runs.get(&o.key)).cloned();
    ui.scope_builder(egui::UiBuilder::new().max_rect(area.shrink(4.0)), |ui| {
        let Some(open) = forge.opened_mut(kind) else { return };
        egui::ScrollArea::vertical().id_salt(("forge-item", &open.key)).auto_shrink([false, false]).show(ui, |ui| {
            let by = std::mem::take(&mut open.scroll);
            if by != 0.0 {
                ui.scroll_with_delta(vec2(0.0, by));
            }
            column(ui, MAX_W, |ui| {
                head(ui, open, repo, kit);
                actions(ui, open, run.as_ref(), kit, &mut todo);
                if kind == Kind::Issue {
                    insight(ui, run.as_ref(), kit, &mut todo);
                } else {
                    review(ui, open, run.as_ref(), repo, kit, &mut todo);
                }
                body(ui, open, kit);
            });
            if kind == Kind::Pull {
                column(ui, MAX_DIFF_W, |ui| files(ui, open, run.as_ref(), kit, &mut todo));
            }
            column(ui, MAX_W, |ui| talk(ui, open, kit, &mut todo));
        });
    });
    let Some(todo) = todo else { return };
    match todo {
        Do::Insight => forge.insight(),
        Do::Debug => forge.debug(),
        Do::Review => forge.review(),
        Do::Chat { fix, one } => forge.open_chat(kind, fix, one),
        Do::Post => forge.post_review(),
        Do::Ask(question) => forge.ask_lines(&question),
        Do::Note(index) => forge.note_answer(index),
        Do::Stop | Do::Browser => {
            let Some(open) = forge.opened(kind) else { return };
            let act = if matches!(todo, Do::Stop) { Act::StopAgent(open.key.clone()) } else { Act::Url(open.item.url.clone()) };
            forge.act(act);
        }
        Do::AskFile(_) | Do::Cancel | Do::Toggle(_) | Do::Line(..) | Do::Select(..) => {
            let Some(open) = forge.opened_mut(kind) else { return };
            match todo {
                Do::AskFile(index) => ask_file(open, index),
                Do::Toggle(index) => open.toggle_file(index),
                Do::Line(path, line) => open.go_to(&path, line),
                Do::Select(path, line) => open.select_line(&path, line),
                _ => open.asking = None,
            }
        }
    }
}

/// A centred column.
fn column(ui: &mut Ui, max: f32, add: impl FnOnce(&mut Ui)) {
    let side = ((ui.available_width() - max) / 2.0).clamp(8.0, 120.0);
    egui::Frame::new().inner_margin(egui::Margin::symmetric(side as i8, 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
        add(ui);
    });
}

fn head(ui: &mut Ui, open: &Open, repo: &Repo, kit: &Kit) {
    let item = &open.item;
    kit.text(ui, Type::Title, if item.title.is_empty() { "Loading…" } else { &item.title }, kit.primary());
    let sign = if repo.pull_short() == "MR" && open.kind == Kind::Pull { '!' } else { '#' };
    ui.horizontal_wrapped(|ui| {
        kit.badge(ui, state_icon(item.state, open.kind), item.state.label(), kit.state(item.state));
        if !item.author.is_empty() {
            kit.inline(ui, Type::Small, &format!("{sign}{} by {}, {}", item.number, item.author, since(&item.created, kit)), kit.muted());
        }
        for label in &item.labels {
            kit.badge(ui, Icon::Slash, label, kit.accent());
        }
    });
    if !item.head.is_empty() {
        kit.text(ui, Type::Mono, &format!("{} → {}", item.head, item.base), kit.secondary());
    }
    if !open.error.is_empty() {
        kit.text(ui, Type::Body, &open.error, kit.danger());
    }
}

fn since(time: &str, kit: &Kit) -> String {
    match ago(time, kit.now()).as_str() {
        "now" => "just now".into(),
        t => format!("{t} ago"),
    }
}

fn actions(ui: &mut Ui, open: &Open, run: Option<&Run>, kit: &Kit, todo: &mut Option<Do>) {
    let free = open.full && !run.is_some_and(|r| r.working);
    let mut click = |on: bool, what: Do| {
        if on {
            *todo = Some(what);
        }
    };
    ui.horizontal_wrapped(|ui| {
        if open.kind == Kind::Issue {
            click(kit.key(ui, "Insight", Hue::Primary, Some(Icon::Search), free, "The agent reads the issue and the code, without changing anything (I)"), Do::Insight);
            click(kit.key(ui, "Debug further", Hue::Search, Some(Icon::Wrench), free, "The agent traces the cause (D)"), Do::Debug);
        } else {
            let label = if open.review.is_some() { "Review again" } else { "Review" };
            click(kit.key(ui, label, Hue::Primary, Some(Icon::Eye), free && open.files.is_some(), "The agent reviews the diff; nothing is posted until you say so (I)"), Do::Review);
        }
        click(kit.key(ui, "Fix in chat", Hue::Edit, Some(Icon::Chat), open.full, "Open the chat with a request to fix this, for you to send (X)"), Do::Chat { fix: true, one: None });
        if run.is_some() {
            click(kit.key(ui, "Open chat", Hue::Other, Some(Icon::Chat), true, "Show the agent's conversation (G)"), Do::Chat { fix: false, one: None });
        }
        click(kit.key(ui, "Browser", Hue::Read, Some(Icon::External), !open.item.url.is_empty(), "Open the page for everything else (O)"), Do::Browser);
    });
}

/// Who is answering, and the keys to answer back or stop.
fn status(ui: &mut Ui, run: &Run, doing: &str, done: &str, kit: &Kit, todo: &mut Option<Do>) {
    let name = if run.agent.is_empty() { "The agent" } else { &run.agent };
    ui.horizontal_wrapped(|ui| {
        let line = match () {
            () if run.waiting => format!("{name} needs your answer in the chat"),
            () if run.working => format!("{name} {doing}…"),
            () => format!("{done} {name}"),
        };
        kit.inline(ui, Type::Strong, &line, if run.waiting { kit.warning() } else { kit.accent() });
        if run.waiting && kit.key(ui, "Answer", Hue::Primary, Some(Icon::Chat), true, "Open the chat") {
            *todo = Some(Do::Chat { fix: false, one: None });
        }
        if run.working && kit.key(ui, "Stop", Hue::Other, Some(Icon::Stop), true, "Stop the agent") {
            *todo = Some(Do::Stop);
        }
    });
}

fn insight(ui: &mut Ui, run: Option<&Run>, kit: &Kit, todo: &mut Option<Do>) {
    let Some(run) = run else { return };
    kit.card(ui, Some(kit.accent()), |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
        status(ui, run, "is looking into it", "Insight by", kit, todo);
        if !run.error.is_empty() {
            kit.text(ui, Type::Body, &run.error, kit.danger());
        }
        if !run.text.is_empty() {
            kit.markdown(ui, &run.text, !run.working);
        }
    });
}

/// The review as a whole; its findings stand in the diff.
fn review(ui: &mut Ui, open: &mut Open, run: Option<&Run>, repo: &Repo, kit: &Kit, todo: &mut Option<Do>) {
    let working = run.filter(|r| r.working && open.task == Some(Task::Review));
    let failed = run.filter(|r| !r.working && !r.error.is_empty() && open.review.is_none() && open.questions.is_empty());
    if working.is_none() && failed.is_none() && open.review.is_none() {
        return;
    }
    kit.card(ui, Some(kit.accent()), |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
        if let Some(run) = working.or(failed) {
            status(ui, run, "is reviewing", "Stopped:", kit, todo);
            if !run.error.is_empty() {
                kit.text(ui, Type::Body, &run.error, kit.danger());
            }
            let (text, _) = parse_review(&run.text);
            if !text.is_empty() {
                kit.markdown(ui, &text, false);
            }
            return;
        }
        let Some(review) = &open.review else { return };
        kit.inline(ui, Type::Strong, "Review", kit.accent());
        if !review.text.is_empty() {
            kit.markdown(ui, &review.text, true);
        }
        if review.findings.is_empty() {
            if review.listed {
                kit.text(ui, Type::Body, "No problems found.", kit.success());
            }
        } else {
            kit.text(ui, Type::Small, "Each finding stands in the diff below (N and P step through them).", kit.muted());
        }
        for (i, f) in review.findings.iter().enumerate() {
            ui.push_id(("finding-link", i), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if kit.key(ui, &place(&f.path, f.line), Hue::Read, Some(Icon::File), true, "Show it in the diff") {
                        *todo = Some(Do::Line(f.path.clone(), f.line));
                    }
                    let colour = if open.skipped.contains(&i) { kit.muted() } else { kit.primary() };
                    kit.inline(ui, Type::Small, &f.title, colour);
                });
            });
        }
        if !repo.signed_in || !open.item.is_open() {
            return;
        }
        if open.posted {
            kit.text(ui, Type::Small, "Posted.", kit.success());
            return;
        }
        let count = open.picked().len();
        let label = match (open.posting_now, open.posting()) {
            (true, _) => "Posting…".to_owned(),
            (_, left) if left > 0 => format!("Try the last {left} again"),
            _ if count == 0 => "Post the summary".into(),
            _ if count == 1 => "Post 1 comment".into(),
            _ => format!("Post {count} comments"),
        };
        if kit.key(ui, &label, Hue::Primary, Some(Icon::Send), !open.posting_now, "Post the ticked findings and the summary as a review") {
            *todo = Some(Do::Post);
        }
    });
}

fn place(path: &str, line: u64) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    if line > 0 { format!("{name}:{line}") } else { name.to_owned() }
}

fn body(ui: &mut Ui, open: &Open, kit: &Kit) {
    if !open.item.body.is_empty() {
        kit.markdown(ui, &open.item.body, true);
    } else if open.full {
        kit.text(ui, Type::Body, "No description.", kit.muted());
    }
}

fn files(ui: &mut Ui, open: &mut Open, run: Option<&Run>, kit: &Kit, todo: &mut Option<Do>) {
    let count = open.files.as_ref().map_or(0, Vec::len);
    let title = if open.files.is_some() { format!("Files changed ({count}{})", if count == 100 { "+" } else { "" }) } else { "Files changed".into() };
    kit.text(ui, Type::Strong, &title, kit.primary());
    if !open.files_error.is_empty() {
        kit.text(ui, Type::Body, &open.files_error, kit.danger());
    } else if open.files.is_none() {
        kit.text(ui, Type::Body, "Loading changed files…", kit.muted());
    } else if count > 0 {
        kit.text(ui, Type::Small, "Click a line to ask the agent about it; a second click takes in the lines between.", kit.muted());
    }
    let files = open.files.take();
    for (i, f) in files.iter().flatten().enumerate() {
        ui.push_id(("file", &f.path), |ui| file(ui, open, i, f, run, kit, todo));
    }
    open.files = files;
}

/// One file: its row, and when it is open its diff in full length.
fn file(ui: &mut Ui, open: &mut Open, index: usize, f: &FileDiff, run: Option<&Run>, kit: &Kit, todo: &mut Option<Do>) {
    let mut view = open.views.remove(&f.path).unwrap_or_default();
    let reveal = open.reveal.take_if(|(path, _)| *path == f.path).map(|(_, line)| line);
    ui.spacing_mut().item_spacing.y = 4.0;
    let (r, clicked) = row(ui, 28.0, &f.path, index == open.selected_file, kit);
    kit.file(ui, r, f, view.open);
    if clicked {
        *todo = Some(Do::Toggle(index));
    }
    if view.open {
        diff(ui, open, index, f, &mut view, reveal, run, kit, todo);
    } else if reveal == Some(0) {
        ui.scroll_to_rect(r, None);
    }
    open.views.insert(f.path.clone(), view);
}

#[allow(clippy::too_many_arguments)]
fn diff(ui: &mut Ui, open: &mut Open, index: usize, f: &FileDiff, view: &mut FileView, reveal: Option<u64>, run: Option<&Run>, kit: &Kit, todo: &mut Option<Do>) {
    let count = view.new.as_ref().map_or(0, |text| text.lines().count() as u64);
    // What has no line in the new version stands above the diff.
    let anchor = |line: u64| if (1..=count).contains(&line) { line } else { 0 };
    let mut marks = Vec::new();
    let mut notes = Vec::new();
    for (i, finding) in open.review.iter().flat_map(|r| &r.findings).enumerate().filter(|(_, x)| x.path == f.path) {
        let colour = if open.skipped.contains(&i) { kit.muted() } else { severity(finding.severity, kit) };
        marks.push((anchor(finding.line), colour));
    }
    for q in open.questions.iter().filter(|q| q.at.path == f.path) {
        marks.push((anchor(q.at.to), kit.accent()));
    }
    for c in open.comments.iter().filter(|c| c.path == f.path && anchor(c.line) > 0) {
        marks.push((c.line, kit.secondary()));
    }
    let asking = open.asking.clone().filter(|at| at.path == f.path);
    notes.extend(marks.iter().map(|(line, _)| *line));
    notes.extend(asking.iter().map(|at| anchor(at.to)));
    notes.sort_unstable();
    notes.dedup();

    ui.horizontal_wrapped(|ui| {
        if kit.key(ui, "Ask about this file", Hue::Search, Some(Icon::Chat), open.full, "Ask the agent about the whole file (A)") {
            *todo = Some(Do::AskFile(index));
        }
    });
    if notes.first() == Some(&0) {
        cards(ui, open, &f.path, &|line| anchor(line) == 0, run, kit, todo);
    }
    if reveal.is_some_and(|line| anchor(line) == 0) {
        ui.scroll_to_cursor(Some(Align::Center));
    }
    if !view.error.is_empty() {
        kit.text(ui, Type::Body, &view.error, kit.danger());
        return;
    }
    let (Some(old), Some(new)) = (&view.old, &view.new) else {
        kit.text(ui, Type::Body, "Loading the diff…", kit.muted());
        return;
    };
    notes.retain(|line| *line > 0);
    let look = DiffLook {
        marks: &marks,
        notes: &notes,
        selected: asking.filter(|at| at.from > 0).map(|at| (at.from, at.to)),
        reveal: reveal.map(anchor).filter(|line| *line > 0),
    };
    let clicked = kit.diff(ui, &mut view.diff, &f.path, old, new, &look, &mut |ui, line| {
        cards(ui, open, &f.path, &|l| l == line, run, kit, todo);
    });
    if let Some(line) = clicked {
        *todo = Some(Do::Select(f.path.clone(), line));
    }
    ui.add_space(6.0);
}

fn severity(s: Severity, kit: &Kit) -> egui::Color32 {
    match s {
        Severity::High => kit.danger(),
        Severity::Medium => kit.warning(),
        Severity::Low => kit.muted(),
    }
}

/// Everything that belongs under a line: findings, comments from the server, questions and the
/// field for a new one.
fn cards(ui: &mut Ui, open: &mut Open, path: &str, here: &dyn Fn(u64) -> bool, run: Option<&Run>, kit: &Kit, todo: &mut Option<Do>) {
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
    let Open { review, skipped, comments, questions, asking, question, task, full, .. } = open;
    for (i, f) in review.iter().flat_map(|r| &r.findings).enumerate().filter(|(_, f)| f.path == path && here(f.line)) {
        ui.push_id(("finding", i), |ui| {
            kit.card(ui, Some(severity(f.severity, kit)), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let on = !skipped.contains(&i);
                ui.horizontal_wrapped(|ui| {
                    if kit.tick(ui, on, &format!("Post: {}", f.title)) {
                        if on {
                            skipped.insert(i);
                        } else {
                            skipped.remove(&i);
                        }
                    }
                    kit.badge(ui, Icon::Alert, f.severity.label(), severity(f.severity, kit));
                    if kit.key(ui, "Fix in chat", Hue::Edit, Some(Icon::Chat), true, "Open the chat with a request to fix this one, for you to send") {
                        *todo = Some(Do::Chat { fix: true, one: Some(i) });
                    }
                });
                kit.text(ui, Type::Strong, &f.title, if on { kit.primary() } else { kit.muted() });
                if !f.body.is_empty() {
                    kit.markdown(ui, &f.body, true);
                }
                if !f.suggestion.is_empty() {
                    let language = path.rsplit_once('.').map_or("", |(_, ending)| ending);
                    kit.markdown(ui, &format!("````{language}\n{}\n````", f.suggestion.trim_end()), true);
                }
            });
        });
    }
    for (i, c) in comments.iter().enumerate().filter(|(_, c)| c.path == path && c.line > 0 && here(c.line)) {
        ui.push_id(("line-comment", i), |ui| {
            kit.card(ui, None, |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                kit.inline(ui, Type::Small, &format!("{}, {}", c.author, since(&c.created, kit)), kit.secondary());
                kit.markdown(ui, &c.body, true);
            });
        });
    }
    for (i, q) in questions.iter().enumerate().filter(|(_, q)| q.at.path == path && here(q.at.to)) {
        let working = run.filter(|r| r.working && *task == Some(Task::Question(i)));
        ui.push_id(("question", i), |ui| {
            kit.card(ui, Some(kit.accent()), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                kit.text(ui, Type::Strong, &q.question, kit.primary());
                if let Some(run) = working {
                    status(ui, run, "is answering", "", kit, todo);
                }
                let answer = working.map_or(q.answer.as_str(), |r| &r.text);
                if !answer.is_empty() {
                    kit.markdown(ui, answer, working.is_none());
                }
                if !q.error.is_empty() {
                    kit.text(ui, Type::Body, &q.error, kit.danger());
                }
                if working.is_none() && !q.answer.is_empty() {
                    let label = if q.noted { "In the review" } else { "Add to review" };
                    if kit.key(ui, label, Hue::Read, Some(Icon::Check), !q.noted, "Post this answer on the line with the rest of the review") {
                        *todo = Some(Do::Note(i));
                    }
                }
            });
        });
    }
    let Some(at) = asking.as_ref().filter(|at| at.path == path && here(at.to)) else { return };
    let free = *full && !run.is_some_and(|r| r.working);
    kit.card(ui, Some(kit.accent()), |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        kit.inline(ui, Type::Strong, &format!("Ask about {}", at.label()), kit.accent());
        ui.horizontal_wrapped(|ui| {
            for (label, text) in ASKS {
                if kit.key(ui, label, Hue::Search, None, free, text) {
                    *todo = Some(Do::Ask(text.into()));
                }
            }
        });
        let sent = kit.input(ui, "forge-question", question, "Ask anything").submitted;
        ui.horizontal_wrapped(|ui| {
            let ready = free && !question.trim().is_empty();
            if (kit.key(ui, "Ask", Hue::Primary, Some(Icon::Send), ready, "The agent answers here, without changing anything") || sent) && ready {
                *todo = Some(Do::Ask(question.clone()));
            }
            if kit.key(ui, "Cancel", Hue::Other, None, true, "Close this (Esc)") {
                *todo = Some(Do::Cancel);
            }
        });
    });
}

fn talk(ui: &mut Ui, open: &Open, kit: &Kit, todo: &mut Option<Do>) {
    if !open.talk_error.is_empty() {
        kit.text(ui, Type::Body, &format!("Some comments didn't load: {}", open.talk_error), kit.danger());
    }
    if open.comments.is_empty() {
        if open.talk_left > 0 {
            kit.text(ui, Type::Body, "Loading comments…", kit.muted());
        }
        return;
    }
    kit.text(ui, Type::Strong, &format!("Comments ({})", open.comments.len()), kit.primary());
    for (i, c) in open.comments.iter().enumerate() {
        ui.push_id(("comment", i), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
            ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, kit.border()));
            ui.horizontal_wrapped(|ui| {
                kit.inline(ui, Type::Strong, &c.author, kit.primary());
                if !c.note.is_empty() {
                    let colour = match c.note {
                        "approved" => kit.success(),
                        "requested changes" => kit.danger(),
                        _ => kit.muted(),
                    };
                    kit.inline(ui, Type::Small, c.note, colour);
                }
                kit.inline(ui, Type::Small, &since(&c.created, kit), kit.muted());
                if !c.path.is_empty() && kit.key(ui, &place(&c.path, c.line), Hue::Read, Some(Icon::File), true, "Show it in the diff") {
                    *todo = Some(Do::Line(c.path.clone(), c.line));
                }
            });
            if !c.body.is_empty() {
                kit.markdown(ui, &c.body, true);
            }
        });
    }
}
