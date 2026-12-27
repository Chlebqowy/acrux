//! The shared toolbar parts, the repository picker, the lists and the keys.

use egui::{Key, Rect, Sense, Ui, pos2, vec2};

use super::api::*;
use super::detail;
use super::kit::{Hue, Kit, Type};
use super::state::{Act, Forge, Lines, Open, View};
use super::kit::Icon;

const ROW_H: f32 = 50.0;

/// `Chart | Issues | PRs`.
pub fn mode_switch(ui: &mut Ui, forge: &mut Forge, kit: &Kit) {
    let pulls = if forge.repo.as_ref().is_some_and(|r| r.pull_short() == "MR") { "MRs" } else { "PRs" };
    if let Some(i) = kit.segmented(ui, &["Chart", "Issues", pulls], forge.view as usize) {
        forge.view = View::ALL[i];
    }
}

/// The repository in use; opens the picker.
pub fn repo_key(ui: &mut Ui, forge: &mut Forge, kit: &Kit) {
    let label = match &forge.repo {
        Some(repo) if repo.hosted() => repo.slug.clone(),
        Some(repo) => repo.root.rsplit(['/', '\\']).next().unwrap_or("Repository").to_owned(),
        None if forge.repo_loading => "Repository…".into(),
        None => "Repository".into(),
    };
    if kit.key(ui, &label, Hue::Other, Some(Icon::Folder), forge.supported, "Choose the repository for this folder") {
        forge.picker = if forge.picker.is_some() { None } else { Some(forge.chosen.clone()) };
    }
}

/// The open picker: a field, the folder's own remotes and the repositories used before.
pub fn repo_bar(ui: &mut Ui, forge: &mut Forge, kit: &Kit) {
    let Some(mut text) = forge.picker.take() else { return };
    let mut chosen = None;
    let mut close = false;
    kit.card(ui, None, |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
        kit.text(ui, Type::Small, "A folder, owner/name or a GitHub or GitLab address", kit.muted());
        if kit.input(ui, "forge-repo", &mut text, "owner/name").submitted {
            chosen = Some(text.clone());
        }
        ui.horizontal_wrapped(|ui| {
            if kit.key(ui, "Use", Hue::Primary, Some(Icon::Check), text.trim() != forge.chosen, "Show this repository") {
                chosen = Some(text.clone());
            }
            if !forge.chosen.is_empty() && kit.key(ui, "This folder's origin", Hue::Read, Some(Icon::Branch), true, "Back to the origin of the current folder") {
                chosen = Some(String::new());
            }
            let others = forge.repo.iter().flat_map(|r| &r.remotes).chain(&forge.recent);
            let mut seen = vec![forge.chosen.as_str()];
            for repo in others {
                if !seen.contains(&repo.as_str()) {
                    seen.push(repo);
                    if kit.key(ui, repo, Hue::Read, None, true, "Show this repository") {
                        chosen = Some(repo.clone());
                    }
                }
            }
            close = kit.key(ui, "Cancel", Hue::Other, None, true, "Keep the repository");
        });
    });
    ui.add_space(8.0);
    match chosen {
        Some(repo) => forge.choose(&repo),
        None if !close => forge.picker = Some(text),
        None => {}
    }
}

/// The whole tab in Issues and Pull requests mode.
pub fn show(ui: &mut Ui, forge: &mut Forge, kit: &Kit) {
    let Some(kind) = forge.view.kind() else { return };
    forge.ensure();
    forge.read_run();
    let hosted = forge.repo.as_ref().is_some_and(Repo::hosted);
    let inside = forge.opened(kind).is_some();
    kit.toolbar(ui, "forge", |ui| {
        mode_switch(ui, forge, kit);
        repo_key(ui, forge, kit);
        if inside && kit.key(ui, "Back", Hue::Other, None, true, "Back to the list (Esc)") {
            forge.close_item();
        }
        let loading = forge.repo_loading || forge.list(kind).loading;
        if kit.key(ui, if loading { "Loading…" } else { "Refresh" }, Hue::Read, Some(Icon::Refresh), forge.supported && !loading, "Load again (R)") {
            forge.refresh();
        }
        if hosted
            && !inside
            && let Some(i) = kit.segmented(ui, &Filter::LABELS, forge.list(kind).filter.index())
        {
            forge.set_filter(kind, Filter::ALL[i]);
        }
    });
    kit.gap(ui);
    repo_bar(ui, forge, kit);
    if !forge.supported {
        return kit.empty(ui, "Connect to an up-to-date bridge or Acrux to see issues and requests.");
    }
    if !forge.repo_error.is_empty() {
        return kit.empty(ui, &forge.repo_error.clone());
    }
    let Some(repo) = forge.repo.clone() else { return kit.empty(ui, "Looking up the repository…") };
    if !repo.hosted() {
        return kit.empty(ui, "This folder has no GitHub or GitLab remote. Choose a repository above.");
    }
    if forge.opened(kind).is_some() {
        detail::show(ui, forge, kind, &repo, kit);
    } else {
        list(ui, forge, kind, &repo, kit);
    }
}

fn what(repo: &Repo, kind: Kind) -> String {
    if kind == Kind::Issue { "issues".into() } else { format!("{}s", repo.pull_long()) }
}

fn list(ui: &mut Ui, forge: &mut Forge, kind: Kind, repo: &Repo, kit: &Kit) {
    let area = ui.available_rect_before_wrap();
    kit.surface(ui, area);
    let (mut search, mut open, mut more) = (false, None, false);
    ui.scope_builder(egui::UiBuilder::new().max_rect(area.shrink(10.0)), |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        if !repo.signed_in {
            let how = if repo.cli_installed { "Run" } else { "Install it and run" };
            kit.text(ui, Type::Small, &format!("Reading without an account. {how} `{} auth login` in a terminal on the host to see private repositories and post reviews.", repo.provider.cli()), kit.warning());
        }
        let list = forge.list_mut(kind);
        search = kit.input(ui, if kind == Kind::Issue { "forge-search-issues" } else { "forge-search-pulls" }, &mut list.search, "Search, Enter to ask the server").submitted;
        if !list.error.is_empty() {
            kit.text(ui, Type::Body, &list.error, kit.danger());
            return;
        }
        let shown = list.shown();
        if shown.is_empty() {
            let state = ["open ", "closed ", ""][list.filter.index()];
            let text = match () {
                () if !list.loaded => format!("Loading {}…", what(repo, kind)),
                () if !list.search.trim().is_empty() => format!("No {} match “{}”.", what(repo, kind), list.search.trim()),
                () => format!("No {state}{}.", what(repo, kind)),
            };
            // In the middle of what is left of the card, like the tab's other empty messages.
            kit.centred(ui, &text);
            return;
        }
        let at = shown.iter().position(|i| *i == list.selected).unwrap_or(0);
        let reveal = std::mem::take(&mut list.reveal);
        let rows = shown.len() + usize::from(list.more);
        let mut scroll = egui::ScrollArea::vertical().id_salt(("forge-list", kind as usize)).auto_shrink([false, false]);
        if reveal {
            // Only as far as needed would need the old offset; a third from the top is always in view.
            scroll = scroll.vertical_scroll_offset((at as f32 * (ROW_H + 6.0) - ui.available_height() / 3.0).max(0.0));
        }
        scroll.show_rows(ui, ROW_H, rows, |ui, range| {
            for row in range {
                if let Some(index) = shown.get(row) {
                    if item_row(ui, &list.items[*index], kind, row == at, kit) {
                        open = Some(*index);
                    }
                } else {
                    more = kit.key(ui, if list.loading { "Loading…" } else { "Load more" }, Hue::Read, None, !list.loading, "Load the next page");
                }
            }
        });
    });
    if search {
        forge.load_list(kind, 1);
    }
    if more {
        forge.load_more(kind);
    }
    if let Some(index) = open {
        open_row(forge, kind, index);
    }
}

fn open_row(forge: &mut Forge, kind: Kind, index: usize) {
    forge.list_mut(kind).selected = index;
    let number = forge.list(kind).items.get(index).map(|i| i.number);
    if let Some(number) = number {
        if forge.demo {
            forge.load_demo(true);
        } else {
            forge.show(kind, number);
        }
    }
}

fn item_row(ui: &mut Ui, item: &Item, kind: Kind, selected: bool, kit: &Kit) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, format!("#{} {}", item.number, item.title)));
    if selected {
        kit.selected(ui, r);
    } else if response.hovered() {
        kit.hovered(ui, r);
    }
    let colour = kit.state(item.state);
    kit.icon(ui, state_icon(item.state, kind), pos2(r.left() + 16.0, r.top() + 17.0), 14.0, colour);
    let left = r.left() + 32.0;
    let time = kit.galley(ui, Type::Small, &ago(&item.updated, kit.now()), kit.muted(), 80.0);
    let time_left = r.right() - 10.0 - time.size().x;
    ui.painter().galley(pos2(time_left, r.top() + 9.0), time, kit.muted());
    let title = kit.galley(ui, Type::Strong, &item.title, kit.primary(), time_left - left - 10.0);
    ui.painter().galley(pos2(left, r.top() + 7.0), title, kit.primary());
    let comments = match item.comments {
        0 => String::new(),
        1 => " · 1 comment".into(),
        n => format!(" · {n} comments"),
    };
    let meta = format!("#{} · {} · {}{comments}", item.number, item.state.label(), item.author);
    let meta = kit.galley(ui, Type::Small, &meta, kit.muted(), r.right() - left - 10.0);
    let mut x = left + meta.size().x + 8.0;
    ui.painter().galley(pos2(left, r.top() + 27.0), meta, kit.muted());
    for label in &item.labels {
        let Some(used) = kit.chip(ui, pos2(x, r.top() + 25.0), r.right() - 8.0, label, kit.accent()) else { break };
        x += used + 4.0;
    }
    response.clicked()
}

pub(super) fn state_icon(state: State, kind: Kind) -> Icon {
    match (state, kind) {
        (State::Merged, _) => Icon::Check,
        (State::Closed, Kind::Issue) => Icon::Check,
        (State::Closed, Kind::Pull) => Icon::Close,
        (State::Draft, _) => Icon::Pencil,
        (State::Open, Kind::Pull) => Icon::Branch,
        (State::Open, Kind::Issue) => Icon::Alert,
    }
}

/// The plain keys of the Issues and Pull requests modes. Returns whether the key was used.
pub fn key(forge: &mut Forge, key: Key) -> bool {
    let Some(kind) = forge.view.kind() else { return false };
    let step = match key {
        Key::ArrowDown | Key::J => 1,
        Key::ArrowUp | Key::K => -1,
        _ => 0,
    };
    if forge.opened(kind).is_none() {
        let list = forge.list_mut(kind);
        let shown = list.shown();
        let at = shown.iter().position(|i| *i == list.selected).unwrap_or(0);
        match key {
            _ if step != 0 => {
                if let Some(index) = shown.get(at.saturating_add_signed(step).min(shown.len().saturating_sub(1))) {
                    list.selected = *index;
                    list.reveal = true;
                }
            }
            Key::Enter => {
                if let Some(index) = shown.get(at).copied() {
                    open_row(forge, kind, index);
                }
            }
            Key::F => {
                let next = Filter::ALL[(list.filter.index() + 1) % 3];
                forge.set_filter(kind, next);
            }
            Key::R => forge.refresh(),
            _ => return false,
        }
        return true;
    }
    let asking = forge.opened(kind).is_some_and(|o| o.asking.is_some());
    match key {
        Key::Escape if asking => {
            if let Some(open) = forge.opened_mut(kind) {
                open.asking = None;
            }
        }
        Key::Escape | Key::Backspace => forge.close_item(),
        Key::R => forge.refresh(),
        Key::X => forge.open_chat(kind, true, None),
        Key::G => forge.open_chat(kind, false, None),
        Key::I if kind == Kind::Issue => forge.insight(),
        Key::D if kind == Kind::Issue => forge.debug(),
        Key::I => forge.review(),
        Key::O => {
            let url = forge.opened(kind).map(|o| o.item.url.clone()).unwrap_or_default();
            forge.act(Act::Url(url));
        }
        Key::N | Key::P if kind == Kind::Pull => {
            let mut at = forge.finding;
            if let Some(open) = forge.opened_mut(kind) {
                open.step_finding(key == Key::P, &mut at);
            }
            forge.finding = at;
        }
        _ => {
            let Some(open) = forge.opened_mut(kind) else { return false };
            let files = open.files.as_ref().map_or(0, Vec::len);
            match key {
                Key::PageDown | Key::Space => open.scroll = -400.0,
                Key::PageUp => open.scroll = 400.0,
                Key::Enter if files > 0 => open.toggle_file(open.selected_file),
                Key::A if files > 0 => ask_file(open, open.selected_file),
                _ if step != 0 && files > 0 => {
                    let index = open.selected_file.saturating_add_signed(step).min(files - 1);
                    open.selected_file = index;
                    open.reveal = open.files.iter().flatten().nth(index).map(|f| (f.path.clone(), 0));
                }
                _ if step != 0 => open.scroll = -60.0 * step as f32,
                _ => return false,
            }
        }
    }
    true
}

/// Starts a question about a whole file.
pub(super) fn ask_file(open: &mut Open, index: usize) {
    let Some(path) = open.files.iter().flatten().nth(index).map(|f| f.path.clone()) else { return };
    open.views.entry(path.clone()).or_default().open = true;
    open.reveal = Some((path.clone(), 0));
    open.asking = Some(Lines { path, from: 0, to: 0 });
}

/// A one-line row that can be clicked; returns its rect and whether it was.
pub(super) fn row(ui: &mut Ui, height: f32, label: &str, selected: bool, kit: &Kit) -> (Rect, bool) {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    if selected {
        kit.selected(ui, r);
    } else if response.hovered() {
        kit.hovered(ui, r);
    }
    (r, response.clicked())
}
