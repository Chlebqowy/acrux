//! Acrux: components, layouts, keymap and the background pass.
//!
//! The window is a row: the AI sidebar (`ui::sidebar`, folds to a rail with Ctrl+Shift+B), the file
//! sidebar (`ui::file_sidebar`), the body and the inspector (`ui::inspector`, the right sidebar;
//! hidden in narrow windows). Manual mode (`ui::manual`) is a second layout of the same parts.
//! The body shows the focused tab's conversation with the composer (`ui::composer`) under it,
//! below the tab strip (`ui::tabs`). Every component shares one `ui::Shell` (Acrux's state, built on the first frame).
//!
//! ```text
//! ACRUX_DEMO=populated cargo run --example screenshot -- --out screenshots/main.png --size 1440x900
//! ACRUX_SKY_WORLD=claude ACRUX_SKY_BUSY=1 ACRUX_SKY_CLOCK=12.5 ...   # sky overrides
//! ```

use std::collections::BTreeMap;

use crate::prelude::*;
use crate::sky::{self, World};
use crate::orbit::core::Cmd;
use crate::ui::{Overlay, Shell, TabKind, app_tab, chat_fold, commands, composer, conversation, editor, file_manager, file_sidebar, files, fx, images, inspector, manual, menus, mode::{self, Mode}, notices, sidebar, stream, tabs, terminal};

pub fn config() -> Config {
    let mut config = Config { layouts: layouts(), keymap: keymap(), ..Config::default() };
    config.window.title = crate::APP_TITLE.to_owned();
    config.window.app_id = Some(crate::APP_ID.to_owned());
    config.window.size = Some([1440.0, 900.0]);
    config.window.min_size = Some([720.0, 480.0]);
    config
}

pub fn build(config: Config) -> App {
    try_build(config).expect("Acrux startup failed")
}

pub fn try_build(config: Config) -> Result<App> {
    let mut config = config;
    // App tabs need X11 on a Wayland desktop (Settings > General > App tabs).
    config.window.x11 |= crate::ui::prefs::Prefs::load().run_on_x11;
    let shell = Shell::from_env();
    shell.prepare_runtime()?;
    Ok(build_with(config, shell))
}

/// `build` with a given shell (tests pass a demo one).
pub fn build_with(config: Config, shell: Shell) -> App {
    let base_keys = std::sync::Arc::new(config.keymap.clone());
    let renderer = StandardRenderer::new(Order::default()).with_pass(SkyPass::new(shell.clone()));
    let menu_shell = shell.clone();
    let filter_shell = shell.clone();
    let command_hook = commands::hook(shell.clone());
    let fullscreen = app_tab::Fullscreen::new(shell.clone());
    let errors = menus::ErrorModal::new(shell.clone(), config.popup.clone());
    let app = App::new(config);
    let sender = app.sender();
    let mut previous = crate::ui::shortcuts::Overrides::new();
    let mut remapped = Vec::new();
    let mut shown_mode = None;
    let mut app = app
        .with_components(components(shell).with(app_tab::Fullscreen::NAME, fullscreen.clone()))
        .with_renderer(renderer)
        .with_error_view(errors)
        .with_keymap_filter(move |ui, focus| {
            crate::ui::shortcuts::remember(ui.ctx(), &base_keys);
            let active_remaps = remapped.clone();
            let mut mode = Mode::default();
            let mut captured = false;
            let mut app_tab_focused = false;
            filter_shell.with_loaded(|acrux| {
                if previous != acrux.prefs.shortcuts {
                    previous.clone_from(&acrux.prefs.shortcuts);
                    let (keymap, changed) = crate::ui::shortcuts::apply(&base_keys, &previous)
                        .unwrap_or_else(|_| ((*base_keys).clone(), Vec::new()));
                    remapped = changed;
                    sender.run(move |app| {
                        app.keymap = keymap;
                        Ok(())
                    });
                }
                // The layout follows the preference (and a restored one doesn't outlive it).
                let manual = acrux.prefs.manual_mode;
                if shown_mode.replace(manual) != Some(manual) {
                    sender.run(move |app| {
                        follow_mode(app, manual);
                        Ok(())
                    });
                }
                if acrux.overlay == Overlay::None
                    && let Some(app) = acrux.focused_mut().and_then(|tab| tab.app_mut())
                {
                    app_tab_focused = true;
                    captured = app.update_input_capture(ui.ctx());
                }
                mode = mode::update(acrux, ui, focus);
            });
            let shell = filter_shell.clone();
            Box::new(move |key, mods| {
                if captured || (app_tab_focused && app_tab::Fullscreen::is_toggle_key(key, mods))
                {
                    return true;
                }
                let mut claim = false;
                shell.with_loaded(|acrux| {
                    if acrux.overlay == Overlay::None
                        && mode == Mode::FileSidebar
                    {
                        claim = acrux.file_sidebar.files.as_ref().is_some_and(|fm| fm.handles_key(key, mods));
                    } else if acrux.overlay == Overlay::None
                        && let Some(tab) = acrux.focused()
                    {
                        // The editor's own keys come first, as do the file manager's.
                        if let Some(ed) = tab.editor() {
                            claim = ed.handles_key(key, mods);
                        } else if let Some(fm) = tab.files() {
                            claim = fm.handles_key(key, mods);
                        }
                    }
                });
                let original = active_remaps.iter().find(|(new, _)| new.matches(key, mods)).map(|(_, old)| old);
                let (key, mods) = original.map_or((key, mods), |old| {
                    let m = old.mods;
                    (old.key, egui::Modifiers {
                        ctrl: m.ctrl,
                        shift: m.shift,
                        alt: m.alt,
                        command: m.cmd || (m.ctrl && !cfg!(target_os = "macos")),
                        mac_cmd: m.cmd && cfg!(target_os = "macos"),
                    })
                });
                claim || !commands::key_active(key, mods, mode)
            })
        })
        .with_action_hook(fullscreen.hook())
        .with_action_hook(command_hook)
        .with_action_hook(move |app, action| {
            if matches!(action, Action::Quit) {
                menu_shell.with_loaded(|acrux| {
                    if acrux.block_close(|_, _| true) {
                        app.resume();
                    }
                });
            }
            if let Action::Custom { name, .. } = action {
                menu_shell.with_loaded(|acrux| menus::toggle(acrux, name.as_str()));
            }
            Ok(())
        });
    for (name, root) in layouts() {
        app.layouts.entry(name).or_insert(root);
    }
    app.set_focus(Some(Name::from_static("body")));
    app
}

/// Shows the mode's layout, unless another one (an app tab's fullscreen) is up.
fn follow_mode(app: &mut App, manual: bool) {
    let name = |manual| Name::from_static(manual::layout(manual));
    if app.current == name(!manual) {
        app.current = name(manual);
    }
}

pub fn keymap() -> Keymap {
    commands::bind(Keymap::default())
        .bind("ctrl+,", Action::custom(menus::SETTINGS).to("body"))
        .bind("ctrl+m", Action::custom(menus::MODEL).to("body"))
        .bind("ctrl+o", Action::custom(menus::MODE).to("body"))
        .bind("ctrl+e", Action::custom(menus::EFFORT).to("body"))
        .bind("ctrl+g", Action::custom(menus::BACKEND).to("body"))
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Runs Acrux's per-frame bookkeeping, then paints the sky behind every node in the focused
/// tab's colours. `ACRUX_SKY_*` env vars override the world, busy level and clock (screenshots).
pub struct SkyPass {
    shell: Shell,
    world: Option<World>,
    busy: Option<f32>,
    clock: Option<f64>,
}

impl SkyPass {
    pub fn new(shell: Shell) -> Self {
        let world = env("ACRUX_SKY_WORLD").map(|w| match w.as_str() {
            "claude" => World::Claude,
            "codex" => World::Codex,
            "local" => World::Local,
            _ => World::Agy,
        });
        Self {
            shell,
            world,
            busy: env("ACRUX_SKY_BUSY").and_then(|v| v.parse().ok()),
            clock: env("ACRUX_SKY_CLOCK").and_then(|v| v.parse().ok()),
        }
    }
}

impl RenderPass for SkyPass {
    fn before(&mut self, scene: &mut Scene<'_>, ui: &mut egui::Ui) {
        let rect = scene.layout.area;
        let stage = scene
            .layout
            .items
            .iter()
            .find(|item| item.component == Some(Name::from_static("body")))
            .map(|item| item.inner)
            .unwrap_or(rect);
        let ctx = ui.ctx().clone();
        let (pal, background, acrux_clock, acrux_busy, effects, snow) = self.shell.with(&ctx, |acrux| {
            acrux.begin_frame(&ctx);
            let effects = acrux.prefs.effects();
            let busy = if effects == fx::Effects::Full { acrux.busy } else { 0.0 };
            (acrux.tokens.sky, acrux.tokens.bg, acrux.sky_clock, busy, effects, acrux.prefs.snow)
        });
        let paint_snow = |painter: &egui::Painter| {
            if snow {
                let t = self.clock.map_or_else(|| ctx.input(|i| i.time) as f32, |c| c as f32);
                crate::ui::snow::paint(painter, rect, t, self.clock.is_none());
                if self.clock.is_none() {
                    ctx.request_repaint();
                }
            }
        };
        if effects == fx::Effects::None {
            if !crate::window::clear_to(&ctx, background) {
                ui.painter().rect_filled(rect, 0.0, background);
            }
            paint_snow(ui.painter());
            self.shell.with(&ctx, |acrux| acrux.frost = None);
            return;
        }
        let pal = self.world.map_or(pal, |world| sky::demo_palette(world, true));
        let busy = self.busy.unwrap_or(acrux_busy);
        // A fixed clock (screenshots) wins; an env busy level animates in real time.
        let clock = match (self.clock, self.busy) {
            (Some(c), _) => c,
            (None, Some(b)) if b > 0.0 => {
                ui.ctx().request_repaint();
                scene.time
            }
            _ => acrux_clock,
        };
        let want_frost = effects == fx::Effects::Full;
        let frost_tex = if let Some(tex) =
            sky::gpu::paint(ui.painter(), rect, stage, &pal, clock, busy, want_frost)
        {
            want_frost.then_some(tex)
        } else {
            sky::paint(ui.painter(), rect, stage, &pal, clock, busy);
            want_frost.then(|| sky::frost(&ctx, rect, stage, &pal, clock, busy))
        };
        paint_snow(ui.painter());
        let frost = frost_tex.map(|texture| fx::Frost { texture, screen: rect, tint: None });
        self.shell.with(&ctx, |acrux| acrux.frost = frost);
    }

    fn after(&mut self, _scene: &mut Scene<'_>, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.shell.with_loaded(|acrux| app_tab::preserve_cursor(&ctx, &acrux.tabs));
        crate::ui::file_drag::ghost(&ctx);
        self.shell.with_loaded(|acrux| crate::ui::snow_modal::overlay(&ctx, acrux));
        self.shell.with_loaded(|acrux| crate::ui::pet::profile(&ctx, acrux));
        self.shell.with_loaded(|acrux| crate::ui::voice::settings::overlay(&ctx, acrux));
    }
}

pub fn components(shell: Shell) -> Components {
    let body = Body { shell: shell.clone() };
    let inspector = inspector::Inspector { shell: shell.clone() };
    let strip = tabs::TabStrip { shell: shell.clone() };
    let files = file_sidebar::FileSidebar { shell: shell.clone() };
    Components::new().with("sidebar", sidebar::Sidebar { shell }).with("files", files).with("inspector", inspector).with("tabs", strip).with("body", body)
}

struct Body {
    shell: Shell,
}

impl Component for Body {
    fn focusable(&self) -> bool {
        true
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut ComponentCx<'_>) -> Result<()> {
        let ctx = ui.ctx().clone();
        self.shell.with(&ctx, |acrux| {
                let t = acrux.tokens.clone();
                let index = acrux.focused_index();
                // Other apps' windows in background tabs step out of sight.
                let front = acrux.tabs.get(index).map(|tab| tab.id);
                app_tab::hide_background(&ctx, &mut acrux.tabs, front);
                let Some(tab) = acrux.tabs.get(index) else { return };
                // A newly shown editor, terminal or file manager takes the keyboard.
                let tool = (tab.editor().is_some() || tab.terminal().is_some() || tab.files().is_some()).then_some(tab.id);
                if tool != acrux.tool_focused {
                    acrux.tool_focused = tool;
                    if tool.is_some() {
                        cx.emit(Action::Focus(Name::from_static("body")));
                        if let Some(ed) = acrux.tabs[index].editor_mut() {
                            ed.active_mut().focus_editor = true;
                        }
                        if let Some(term) = acrux.tabs[index].terminal_mut() {
                            term.focus_requested = true;
                        }
                    }
                }
                let Some(tab) = acrux.tabs.get(index) else { return };
                // Where the notification cards sit: the conversation above the composer, else the body.
                let mut stage = ui.max_rect();
                match &tab.kind {
                    TabKind::Agent(handle) => {
                        let state = handle.state();
                        let id = stream::id(tab.id);
                        let look = composer::Look {
                            theme: acrux.theme.mode,
                            frost: acrux.frost,
                            clock: acrux.sky_clock,
                        };
                        // An open menu reads its keys before the composer does.
                        let prompt = composer::field_id(tab);
                        menus::keys(ui, acrux);
                        if acrux.mode == Mode::Composer
                            && acrux.overlay == Overlay::None
                            && !state.turn_active
                            && ui.memory(|memory| memory.has_focus(prompt) || memory.had_focus_last_frame(prompt))
                            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                        {
                            ui.memory_mut(|memory| memory.surrender_focus(prompt));
                            acrux.focus_composer = false;
                            acrux.read_conversation = true;
                        }
                        for action in conversation::keys(ui, acrux) {
                            cx.emit(action);
                        }
                        acrux.poll_attachments(&ctx, &state);
                        images::set_source(&ctx, acrux.image_source(&state));
                        let focus = std::mem::take(&mut acrux.focus_composer);
                        // The conversation above, the usage notice + composer at the bottom.
                        let area = ui.max_rect();
                        let mut composer_area = area;
                        if acrux.prefs.snow {
                            composer_area.max.y -= crate::ui::snow::GROUND_H;
                        }
                        let composer_layout = composer::layout(ui, composer_area, &acrux.tabs[index].draft, &acrux.tabs[index].images, &state);
                        let composer_w = composer_layout.rect.width();
                        let notice_h = acrux.usage_notice.space(ui, &state, composer_w);
                        let room = composer_layout.conversation_bottom() - area.top();
                        // Move the banner into the scrollback before it crowds out messages.
                        let scroll_notice = notice_h > 0.0 && room - notice_h < 64.0;
                        let notice_space = if scroll_notice { 0.0 } else { notice_h };
                        let full_prompt = state.pending_permission.is_some() && room - notice_space < 140.0;
                        let mut above = area;
                        above.max.y = composer_layout.conversation_bottom() - notice_space;
                        let mut stream_ui = ui.new_child(egui::UiBuilder::new().max_rect(above));
                        stream_ui.set_clip_rect(above.intersect(ui.clip_rect()));
                        let reading_mode = acrux.mode == Mode::Conversation;
                        let fold = chat_fold::FoldDefaults {
                            tools_expanded: acrux.prefs.expand_tools_by_default,
                            subagents: acrux.prefs.subagent_visibility,
                            files_mode: acrux.prefs.files_fold_default,
                        };
                        let inspector_visible =
                            acrux.prefs.show_inspector && ui.ctx().content_rect().width() >= inspector::MIN_WINDOW;
                        let stream_out = stream::conversation(
                            &mut stream_ui,
                            &state,
                            &t,
                            id,
                            &mut acrux.reading,
                            reading_mode,
                            fold,
                            !inspector_visible,
                            |ui| {
                                if scroll_notice {
                                    let w = ui.available_width();
                                    let h = acrux.usage_notice.space(ui, &state, w);
                                    let (slot, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
                                    acrux.usage_notice.draw(ui, slot, slot.bottom(), w, &state, &t, &look);
                                }
                            },
                        );
                        if stream_out.queue_edit_expired {
                            acrux.set_toast("Message is no longer editable");
                        }
                        let mut cmds = stream_out.cmds;
                        let open_file = stream_out.open_file.or_else(|| {
                            images::take_open(&ctx).map(|path| stream::FileOpenRequest { path, mode: stream::FileOpenMode::Default })
                        });
                        let composer_top = composer_layout.rect.top();
                        if !scroll_notice && !full_prompt {
                            acrux.usage_notice.draw(ui, area, composer_top, composer_w, &state, &t, &look);
                        }
                        let voice = acrux.voice_view(acrux.tabs[index].id);
                        if let Some(tab) = acrux.tabs.get_mut(index) {
                            if full_prompt {
                                composer::stop_keys(ui, tab, &state, &mut cmds);
                                acrux.focus_composer = focus;
                            } else {
                                cmds.extend(composer::composer(ui, &composer_layout, tab, &state, &t, &look, &voice, focus));
                            }
                        }
                        let top = if full_prompt { area.bottom() } else { composer_top - notice_space };
                        cmds.extend(menus::show(ui, acrux, area, top));
                        conversation::panel::show(ui, acrux, &state, above);
                        stage = above;
                        if let Some(req) = open_file {
                            let path = files::resolve(&state.cwd, &req.path);
                            if req.mode == stream::FileOpenMode::Terminal {
                                let (raw, line) = files::split_location(&req.path);
                                let target = if state.remote_peer { std::path::PathBuf::from(raw) } else { path };
                                acrux.open_terminal_editor(&target, line);
                            } else if acrux.demo.is_some() {
                                let verb = if req.mode == stream::FileOpenMode::Visual { "Edit" } else { "Open" };
                                acrux.set_toast(format!("{verb} {}", path.display()));
                            } else if state.remote_peer {
                                // Its paths are the other computer's: never looked up here.
                                let path = std::path::PathBuf::from(files::split_location(&req.path).0);
                                if req.mode == stream::FileOpenMode::Visual {
                                    acrux.open_editor(Some(path), None);
                                } else if editor::is_previewable(&path.to_string_lossy()) {
                                    acrux.open_preview(path);
                                } else {
                                    acrux.open_on_peer(&path.to_string_lossy());
                                }
                            } else if !path.exists() {
                                acrux.set_toast(format!("{} doesn't exist any more", path.display()));
                            } else if req.mode == stream::FileOpenMode::Visual {
                                acrux.open_editor(Some(path), None);
                            } else if editor::is_previewable(&path.to_string_lossy()) {
                                acrux.open_preview(path);
                            } else {
                                acrux.record_recent_file(&path.to_string_lossy());
                                if let Err(err) = files::open(&state.cwd, &req.path) {
                                    acrux.set_toast(err);
                                }
                            }
                        }
                        for cmd in cmds {
                            if let Cmd::Submit(line) = &cmd
                                && let Some(arg) = line.trim().strip_prefix("/mode").map(str::trim)
                                && arg.eq_ignore_ascii_case("auto")
                            {
                                let choice = crate::orbit::state::PickerOption {
                                    id: "auto".to_owned(),
                                    label: "Auto".to_owned(),
                                    description: String::new(),
                                    active: false,
                                    restricted: false,
                                };
                                if !menus::tos_modal::request_auto_mode(acrux, choice) {
                                    continue;
                                }
                            }
                            let app = match &cmd {
                                Cmd::Submit(line) => commands::intercept(line),
                                _ => None,
                            };
                            match app {
                                Some(action) => cx.emit(action),
                                None => acrux.send(cmd),
                            }
                        }
                    }
                    TabKind::Usage => {
                        if let Some(telemetry) = acrux.telemetry.as_mut() {
                            telemetry.ui(ui, &t);
                        }
                        menus::show_without_agent(ui, acrux);
                    }
                    TabKind::Editor(editor) => {
                        let other_paths = editor.other_paths(acrux.tabs.iter().filter(|other| other.id != tab.id).filter_map(|other| other.editor()));
                        let frost = acrux.frost;
                        let demo = acrux.demo.is_some();
                        let tab_id = tab.id;
                        let mut close_tab = false;
                        let mut toast = None;
                        let mut open_req = None;
                        if let Some(ed) = acrux.tabs.get_mut(index).and_then(|t| t.editor_mut()) {
                            ed.set_other_paths(other_paths);
                            ed.keyboard = cx.focused && acrux.overlay == Overlay::None;
                            ed.term_editor.clone_from(&acrux.prefs.editor);
                            ed.copy_on_select = acrux.prefs.copy_on_select;
                            toast = editor::show(ui, ed, &t, frost, tab_id, demo);
                            close_tab = ed.want_close_tab;
                            open_req = ed.pending_open.take();
                        }
                        if let Some(path) = images::take_open(&ctx) {
                            let linked = acrux.tabs[index].editor().is_some_and(|ed| ed.linked().is_some());
                            if linked {
                                acrux.open_on_peer(&path);
                            } else if let Err(err) = files::open("", &path) {
                                toast = Some(err);
                            }
                        }
                        if let Some((path, hex)) = open_req {
                            acrux.open_editor_as(Some(path), None, hex);
                        }
                        if let Some(msg) = toast {
                            acrux.set_toast(msg);
                        }
                        if close_tab {
                            acrux.close_tab(index);
                        }
                        menus::show_without_agent(ui, acrux);
                    }
                    TabKind::App(_) => {
                        let frost = acrux.frost;
                        // A menu or dialog over the body: the app's window steps aside.
                        let covered = acrux.overlay != Overlay::None || !ui.is_enabled();
                        let tab_id = tab.id;
                        let actions = acrux
                            .tabs
                            .get_mut(index)
                            .and_then(|tab| tab.app_mut())
                            .map(|app| app_tab::show(ui, app, &t, frost, tab_id, covered))
                            .unwrap_or_default();
                        for action in actions {
                            match action {
                                app_tab::AppAction::Fullscreen => cx.emit(app_tab::Fullscreen::toggle()),
                                app_tab::AppAction::CloseTab => acrux.close_tab(index),
                                app_tab::AppAction::Toast(text) => acrux.set_toast(text),
                            }
                        }
                        menus::show_without_agent(ui, acrux);
                    }
                    TabKind::Terminal(_) => {
                        let frost = acrux.frost;
                        let copy_on_select = acrux.prefs.copy_on_select;
                        let tab_id = tab.id;
                        let keyboard_active = cx.focused && acrux.overlay == Overlay::None;
                        let mut toast = None;
                        let mut acrux_edit = None;
                        let agent = acrux.terminal_agent();
                        if let Some(term) = acrux.tabs.get_mut(index).and_then(|t| t.terminal_mut()) {
                            toast = terminal::show(ui, term, &t, frost, tab_id, copy_on_select, keyboard_active, agent);
                            if let Some(raw) = term.take_open_file() {
                                acrux_edit = Some((term.cwd().to_owned(), term.shell, raw));
                            }
                        }
                        if let Some(msg) = toast {
                            acrux.set_toast(msg);
                        }
                        if let Some((cwd, shell, raw)) = acrux_edit {
                            acrux.open_from_acrux_edit(&cwd, shell, &raw);
                            ctx.request_repaint();
                        }
                        menus::show_without_agent(ui, acrux);
                    }
                    TabKind::Files(_) => {
                        let frost = acrux.frost;
                        let tab_id = tab.id;
                        let recent = acrux.prefs.recent_files.clone();
                        let keyboard_active =
                            cx.focused && acrux.overlay == Overlay::None;
                        let actions = if let Some(fm) = acrux.tabs.get_mut(index).and_then(|t| t.files_mut()) {
                            file_manager::show(ui, fm, &recent, &t, frost, tab_id, keyboard_active)
                        } else {
                            Vec::new()
                        };
                        for act in actions {
                            acrux.file_action(act, false);
                        }
                        menus::show_without_agent(ui, acrux);
                    }
                    TabKind::Git(_) => {
                        let frost = acrux.frost;
                        let tab_id = tab.id;
                        let keyboard_active =
                            cx.focused && acrux.overlay == Overlay::None;
                        let prefs = &acrux.prefs;
                        let actions = if let Some(g) = acrux.tabs.get_mut(index).and_then(|t| t.git_mut()) {
                            crate::ui::git::show(ui, g, prefs, &t, frost, tab_id, keyboard_active)
                        } else {
                            Vec::new()
                        };
                        for act in actions {
                            match act {
                                crate::ui::git::GitAction::OpenDiff(diff) => acrux.open_commit_diff(diff),
                                crate::ui::git::GitAction::Recover(root, prompt, link) => acrux.recover_sync(root, prompt, link),
                                crate::ui::git::GitAction::Toast(msg) => acrux.set_toast(msg),
                                crate::ui::git::GitAction::PickFolder => menus::open_workspace(acrux),
                                crate::ui::git::GitAction::Forge(act) => acrux.forge_act(tab_id, act),
                            }
                        }
                        if cx.focused {
                            menus::show_git_folder(ui, acrux);
                        }
                        menus::show_without_agent(ui, acrux);
                    }
                }
                notices::show(ui, acrux, stage);
                acrux.drop_on_body(ui, ui.max_rect());
            });
            Ok(())
    }
}

/// AI mode's row and Manual mode's (`ui::manual`): the same parts, with the AI sidebar beside the
/// body it belongs to. Panels of no width (`panel_width`) are hidden.
pub fn layouts() -> BTreeMap<Name, Node> {
    let dock = |name: &'static str| Node::leaf(name).width(Extent::Auto);
    let strip = || Node::leaf("tabs").height(Extent::Length(tabs::HEIGHT));
    let work = |body: Node| Node::column([strip(), body]).spacing(8.0).margin(Insets::all(12.0));
    let inspector = || dock("inspector").when(Condition::ALWAYS.min_width(inspector::MIN_WINDOW));
    let main = Node::row([dock("sidebar"), dock("files"), work(Node::leaf("body")), inspector()]);
    let beside = Node::row([dock("sidebar"), Node::leaf("body")]);
    let manual = Node::row([dock("files"), work(beside), inspector()]);
    BTreeMap::from([
        (Name::from_static(manual::AI_LAYOUT), main),
        (Name::from_static(manual::MANUAL_LAYOUT), manual),
    ])
}
