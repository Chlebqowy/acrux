//! [`App`]: owns everything and runs one frame at a time. It is an [`eframe::App`]; tests drive
//! it headless with [`App::frame_ui`] inside `egui::Context::run_ui`.
//!
//! # One frame
//!
//! 1. Start (first egui pass of the frame only): attach the waker, collect stray panics,
//!    initialise new components, handle queued [`Event`]s, run due ticks.
//! 2. Input: the error popup sees keys first, then the [`Keymap`]; matched keys are consumed.
//!    While a modal popup is shown, components get no keyboard input.
//! 3. Layout: the engine solves the current tree for the window.
//! 4. Draw: the renderer paints the nodes (components run their `ui`), then the error popup
//!    is drawn on top, inside the same window.
//! 5. Apply: click-to-focus, queued actions (built-ins → hooks → components), errors into the
//!    log.
//! 6. If a measured content size changed, egui is asked to redo the frame
//!    (`request_discard`), so the new layout is what gets shown.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use egui::{Context, Event as InputEvent, Order, Rect, Ui, UiBuilder, ViewportCommand};

use crate::action::Action;
use crate::components::{Component, ComponentCx, ComponentSizer, Components, Outbox, guard};
use crate::config::{AppSettings, Config};
use crate::error::popup::{ErrorPopup, ErrorView, PopupResponse};
use crate::error::{AppError, ErrorKind, ErrorLog, Report, Result, Severity, panic};
use crate::event::{Event, EventQueue, EventSender};
use crate::keymap::Keymap;
use crate::layout::{
    ContentSizes, Drawn, LayoutEngine, LayoutInput, Metrics, Node, ResolvedLayout, Solver,
};
use crate::name::Name;
use crate::render::{Renderer, Scene, StandardRenderer};
use crate::theme::{Theme, ThemeMode};
use crate::window::WindowConfig;

/// Called for every applied action, after the app's own handling and before components.
pub type ActionHook = Box<dyn FnMut(&mut App, &Action) -> Result<()>>;

/// Actions that queue more actions (or `Batch` loops) stop here.
const MAX_ACTIONS_PER_BATCH: usize = 1024;
/// Events handled per frame; the rest wait for the next frame.
const MAX_EVENTS_PER_FRAME: usize = 1024;

const STORAGE_LAYOUT: &str = "app.layout";
const STORAGE_FOCUS: &str = "app.focus";
const STORAGE_DEBUG: &str = "app.debug";

/// The reports the error view shows: pending ones at or above its minimum, newest first.
fn shown_reports<'a>(view: &dyn ErrorView, errors: &'a ErrorLog) -> Vec<&'a Report> {
    view.min_severity().map_or_else(Vec::new, |min| errors.pending(min))
}

/// True for a key press the keymap must leave alone.
pub type KeyTest = Box<dyn FnMut(egui::Key, egui::Modifiers) -> bool>;

/// See [`App::with_keymap_filter`].
type KeymapFilter = Box<dyn FnMut(&Ui, Option<Name>) -> KeyTest>;

pub struct App {
    pub settings: AppSettings,
    pub window: WindowConfig,
    pub components: Components,
    /// Named layout trees; `current` is the one shown.
    pub layouts: BTreeMap<Name, Node>,
    pub current: Name,
    /// Layout and focus to persist while a temporary view is visible.
    pub(crate) view_to_save: Option<(Name, Option<Name>)>,
    pub theme: Theme,
    pub keymap: Keymap,
    pub errors: ErrorLog,
    engine: Box<dyn LayoutEngine>,
    renderer: Box<dyn Renderer>,
    error_view: Box<dyn ErrorView>,
    hooks: Vec<ActionHook>,
    keymap_filter: Option<KeymapFilter>,
    events: EventQueue,
    sender: EventSender,
    actions: VecDeque<Action>,
    focus: Option<Name>,
    layout: ResolvedLayout,
    sizes: ContentSizes,
    metrics: Metrics,
    drawn: Vec<Drawn>,
    initialized: BTreeSet<Name>,
    debug: bool,
    frame: u64,
    now: f64,
    last_tick: Option<f64>,
    applied_mode: Option<ThemeMode>,
    /// egui visuals to install (e.g. from the user's palette); `None` keeps egui's own.
    visuals: Option<Box<egui::Visuals>>,
    visuals_applied: bool,
    /// The window's bare background, when a frame sets one ([`crate::window::clear_to`]).
    clear: Option<egui::Color32>,
    quit: bool,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("current", &self.current)
            .field("components", &self.components)
            .field("focus", &self.focus)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

/// Building.
impl App {
    pub fn new(config: Config) -> Self {
        let mut theme = Theme::default();
        theme.merge(&config.theme);
        let events = EventQueue::new();
        let sender = events.sender();
        Self {
            current: config.app.start_layout,
            view_to_save: None,
            debug: config.app.debug,
            errors: ErrorLog::new(config.app.error_capacity),
            renderer: Box::new(StandardRenderer::new(config.app.draw_order)),
            error_view: Box::new(ErrorPopup::new(config.popup)),
            settings: config.app,
            window: config.window,
            components: Components::new(),
            layouts: config.layouts,
            theme,
            keymap: config.keymap,
            engine: Box::new(Solver::new()),
            hooks: Vec::new(),
            keymap_filter: None,
            events,
            sender,
            actions: VecDeque::new(),
            focus: None,
            layout: ResolvedLayout::default(),
            sizes: ContentSizes::new(),
            metrics: Metrics::default(),
            drawn: Vec::new(),
            initialized: BTreeSet::new(),
            frame: 0,
            now: 0.0,
            last_tick: None,
            applied_mode: None,
            visuals: None,
            visuals_applied: false,
            clear: None,
            quit: false,
        }
    }

    /// Use these egui visuals (e.g. `UserPalette::visuals()`) for the egui theme they were
    /// made for (`visuals.dark_mode`); the other theme keeps egui's defaults. Installed on the
    /// next frame.
    pub fn with_visuals(mut self, visuals: egui::Visuals) -> Self {
        self.set_visuals(Some(visuals));
        self
    }

    /// Replace (or with `None`, stop managing) the visuals at runtime.
    pub fn set_visuals(&mut self, visuals: Option<egui::Visuals>) {
        self.visuals = visuals.map(Box::new);
        self.visuals_applied = false;
    }

    pub fn with_component(mut self, name: impl Into<Name>, component: impl Component) -> Self {
        self.insert_component(name, component);
        self
    }

    pub fn with_components(mut self, components: Components) -> Self {
        self.components = components;
        self.initialized.clear();
        self
    }

    /// Skip the keymap for chosen keys: `filter` is asked at the start of every pass (it may
    /// read `ui` and the focused component) and returns a test that is true for keys to leave
    /// alone. The test runs inside egui's input lock, so it must not touch the context.
    pub fn with_keymap_filter(
        mut self,
        filter: impl FnMut(&Ui, Option<Name>) -> KeyTest + 'static,
    ) -> Self {
        self.keymap_filter = Some(Box::new(filter));
        self
    }

    pub fn with_layout(mut self, name: impl Into<Name>, root: Node) -> Self {
        self.layouts.insert(name.into(), root);
        self
    }

    /// Replace the layout engine (e.g. a [`Solver`] with extra algorithms registered).
    pub fn with_engine(mut self, engine: impl LayoutEngine + 'static) -> Self {
        self.engine = Box::new(engine);
        self
    }

    pub fn with_renderer(mut self, renderer: impl Renderer + 'static) -> Self {
        self.renderer = Box::new(renderer);
        self
    }

    pub fn with_error_view(mut self, view: impl ErrorView + 'static) -> Self {
        self.error_view = Box::new(view);
        self
    }

    /// Add an [`ActionHook`].
    pub fn with_action_hook(
        mut self,
        hook: impl FnMut(&mut App, &Action) -> Result<()> + 'static,
    ) -> Self {
        self.hooks.push(Box::new(hook));
        self
    }

    /// Add or replace a component; its `init` runs at the start of the next frame.
    pub fn insert_component(&mut self, name: impl Into<Name>, component: impl Component) {
        let name = name.into();
        self.components.insert(name, component);
        self.initialized.remove(&name);
    }

    /// Hook the app up to eframe: waker, theme, zoom, restored state (`app.persist`).
    pub fn start(mut self, cc: &eframe::CreationContext<'_>) -> Self {
        self.attach(&cc.egui_ctx);
        if let Some(render_state) = cc.wgpu_render_state.as_ref() {
            crate::sky::gpu::init(render_state, &cc.egui_ctx);
        }
        cc.egui_ctx.set_zoom_factor(self.window.zoom);
        if let (true, Some(storage)) = (self.settings.persist, cc.storage) {
            self.restore(storage);
        }
        self
    }

    fn attach(&mut self, ctx: &Context) {
        self.events.attach(ctx);
        if !self.visuals_applied {
            self.visuals_applied = true;
            if let Some(visuals) = &self.visuals {
                let theme = if visuals.dark_mode { egui::Theme::Dark } else { egui::Theme::Light };
                ctx.set_visuals_of(theme, (**visuals).clone());
            }
        }
        if self.applied_mode != Some(self.theme.mode) {
            ctx.set_theme(self.theme.mode.preference());
            self.applied_mode = Some(self.theme.mode);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        crate::window::remember_parent(ui.ctx(), frame);
        self.frame_ui(ui);
        self.clear = crate::window::clear_colour(ui.ctx());
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.clear.unwrap_or(egui::Color32::BLACK).to_normalized_gamma_f32()
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.settings.persist {
            self.save_state(storage);
        }
    }

    fn on_exit(&mut self) {
        // Claude Remote Control hosted from Settings must not outlive the window.
        crate::orbit::claude_rc::stop();
    }
}

/// Running.
impl App {
    /// Run one egui pass of a frame in `ui` (the whole window). See the module docs.
    pub fn frame_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.now = ui.input(|input| input.time);
        if ctx.current_pass_index() == 0 {
            self.begin_frame(&ctx);
        }
        let area = ui.max_rect();
        let modal = self.error_view.is_modal()
            && !shown_reports(&*self.error_view, &self.errors).is_empty();

        self.handle_input(ui, modal);
        self.solve(ui, area);
        let mut content = ui.new_child(UiBuilder::new().max_rect(area));
        if modal {
            content.disable();
        }
        self.draw(&mut content);
        self.show_errors(ui, area);
        if !modal {
            self.mouse_focus(ui);
        }
        self.process_actions();

        if self.sizes.changed() && !ctx.will_discard() {
            ctx.request_discard("layout: a content size changed");
        }
        if self.quit {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn begin_frame(&mut self, ctx: &Context) {
        self.frame += 1;
        self.attach(ctx);
        for report in panic::drain() {
            self.report(report);
        }
        let new: Vec<Name> =
            self.components.names().filter(|name| !self.initialized.contains(name)).collect();
        for name in new {
            self.initialized.insert(name);
            self.call(name, |component, cx| component.init(cx));
        }
        self.drain_events();
        self.run_ticks(ctx);
        self.process_actions();
    }

    fn drain_events(&mut self) {
        for _ in 0..MAX_EVENTS_PER_FRAME {
            let Some(event) = self.events.try_recv() else { break };
            match event {
                Event::Action(action) => self.actions.push_back(action),
                Event::Error(error) => self.report(error),
                Event::Run(task) => {
                    if let Err(error) = guard(Name::from_static("task"), || task(self)) {
                        self.report(error);
                    }
                }
            }
        }
    }

    fn run_ticks(&mut self, ctx: &Context) {
        if self.settings.tick_rate_ms == 0 {
            return;
        }
        let interval = self.settings.tick_rate_ms as f64 / 1000.0;
        let last = match self.last_tick {
            Some(last) if self.now - last < interval => last,
            _ => {
                self.last_tick = Some(self.now);
                let names: Vec<Name> = self.components.names().collect();
                for name in names {
                    self.call(name, |component, cx| component.tick(cx));
                }
                self.now
            }
        };
        let wait = (last + interval - self.now).max(0.0);
        ctx.request_repaint_after(Duration::from_secs_f64(wait));
    }

    fn handle_input(&mut self, ui: &Ui, modal: bool) {
        let reports = shown_reports(&*self.error_view, &self.errors);
        let response = if reports.is_empty() {
            PopupResponse::Ignored
        } else {
            let view = &mut self.error_view;
            ui.input_mut(|input| view.handle_input(input, &reports))
        };
        self.apply_popup(response);

        let typing = ui.ctx().egui_wants_keyboard_input();
        let mut actions = Vec::new();
        let (keymap, focus) = (&self.keymap, self.focus);
        let mut bypass = self.keymap_filter.as_mut().map(|filter| filter(ui, focus));
        ui.input_mut(|input| {
            keymap.take_actions_filtered(input, focus, typing, &mut actions, |k, m| {
                bypass.as_mut().is_some_and(|f| f(k, m))
            });
            if modal {
                input.events.retain(|event| {
                    !matches!(
                        event,
                        InputEvent::Key { .. }
                            | InputEvent::Text(_)
                            | InputEvent::Paste(_)
                            | InputEvent::Copy
                            | InputEvent::Cut
                    )
                });
            }
        });
        self.actions.extend(actions);
    }

    fn solve(&mut self, ui: &Ui, area: Rect) {
        self.layout.reset(area);
        self.sizes.begin_pass();
        let Some(root) = self.layouts.get(&self.current) else {
            let error =
                AppError::new(ErrorKind::Config, format!("no layout named {:?}", self.current));
            self.report(error.origin("layout"));
            return;
        };
        let style = ui.style().clone();
        let painter = ui.painter().clone();
        self.metrics = Metrics::measure(root, &self.theme, &style, &painter);
        let sizer = ComponentSizer {
            components: &self.components,
            sizes: &self.sizes,
            theme: &self.theme,
            style: &style,
            painter: &painter,
        };
        let input = LayoutInput { sizer: &sizer, metrics: &self.metrics };
        let solved = self.engine.solve(root, area, &input, &mut self.layout);
        let mut errors = std::mem::take(&mut self.layout.errors);
        if let Err(error) = solved {
            errors.push(error.origin("layout"));
        }
        for error in errors {
            self.report(error);
        }
    }

    fn draw(&mut self, ui: &mut Ui) {
        let Some(root) = self.layouts.get(&self.current) else { return };
        let mut nodes = Vec::with_capacity(root.count());
        root.flatten(&mut nodes);
        self.drawn.clear();
        let mut out = Outbox::default();
        let mut scene = Scene {
            root,
            nodes: &nodes,
            layout: &self.layout,
            components: &mut self.components,
            theme: &self.theme,
            metrics: &self.metrics,
            sizes: &mut self.sizes,
            focus: self.focus,
            frame: self.frame,
            time: self.now,
            debug: self.debug,
            out: &mut out,
            sender: &self.sender,
            drawn: &mut self.drawn,
        };
        let renderer = &mut self.renderer;
        let failed = guard(Name::from_static("renderer"), || {
            renderer.render(&mut scene, ui);
            Ok(())
        })
        .err();
        out.errors.extend(failed);
        self.collect(out);
    }

    fn show_errors(&mut self, ui: &mut Ui, area: Rect) {
        let reports = shown_reports(&*self.error_view, &self.errors);
        if reports.is_empty() {
            return;
        }
        let (view, theme) = (&mut self.error_view, &self.theme);
        let shown =
            guard(Name::from_static("error view"), || Ok(view.show(ui, area, &reports, theme)));
        match shown {
            Ok(response) => self.apply_popup(response),
            Err(error) => {
                // A broken view would fail on every frame: fall back to the default one.
                self.error_view = Box::new(ErrorPopup::default());
                self.report(error.context("the error view failed; using the default popup"));
            }
        }
    }

    fn apply_popup(&mut self, response: PopupResponse) {
        let Some(min) = self.error_view.min_severity() else { return };
        let dismissed = match response {
            PopupResponse::Dismiss => self.errors.dismiss_newest(min, self.now),
            PopupResponse::DismissAll => self.errors.dismiss_all(min, self.now),
            PopupResponse::Emit(action) => {
                self.actions.push_back(action);
                None
            }
            PopupResponse::Ignored | PopupResponse::Consumed => None,
        };
        if dismissed == Some(Severity::Fatal) && self.settings.quit_on_fatal {
            self.quit = true;
        }
    }

    /// Focus the focusable component under a fresh mouse press.
    fn mouse_focus(&mut self, ui: &Ui) {
        if !self.settings.mouse_focus {
            return;
        }
        // The press event itself, not the pointer state: a press and release can arrive in
        // the same frame.
        let pressed = ui.input(|input| {
            input.events.iter().rev().find_map(|event| match event {
                InputEvent::PointerButton { pos, pressed: true, .. } => Some(*pos),
                _ => None,
            })
        });
        let Some(position) = pressed else { return };
        let over_popup = ui
            .ctx()
            .layer_id_at(position)
            .is_some_and(|layer| layer.order != Order::Background && layer != ui.layer_id());
        if over_popup {
            return;
        }
        let target = self.layout.hit(position, &self.drawn).and_then(|item| item.component);
        let focusable = |name: &Name| self.components.is_focusable(*name);
        if let Some(name) = target.filter(focusable).filter(|&name| self.focus != Some(name)) {
            self.actions.push_back(Action::Focus(name));
        }
    }

    /// Apply queued actions now: built-ins, then hooks, then components.
    pub fn process_actions(&mut self) {
        let mut budget = MAX_ACTIONS_PER_BATCH;
        while let Some(action) = self.actions.pop_front() {
            if budget == 0 {
                self.actions.clear();
                self.report(AppError::new(
                    ErrorKind::Other,
                    format!(
                        "more than {MAX_ACTIONS_PER_BATCH} actions in one batch; dropped the rest"
                    ),
                ));
                break;
            }
            budget -= 1;
            self.apply(&action);
            self.run_hooks(&action);
            self.broadcast(&action);
        }
        if budget < MAX_ACTIONS_PER_BATCH {
            self.request_repaint();
        }
    }

    fn run_hooks(&mut self, action: &Action) {
        if self.hooks.is_empty() {
            return;
        }
        // Taken out while they run so each hook can borrow the whole app.
        let mut hooks = std::mem::take(&mut self.hooks);
        for hook in &mut hooks {
            if let Err(error) = guard(Name::from_static("action hook"), || hook(self, action)) {
                self.report(error);
            }
        }
        hooks.append(&mut self.hooks);
        self.hooks = hooks;
    }

    /// The app's own reaction to an action.
    fn apply(&mut self, action: &Action) {
        match action {
            Action::Quit => self.quit = true,
            Action::Redraw | Action::Custom { .. } => {}
            Action::FocusNext => self.cycle_focus(true),
            Action::FocusPrev => self.cycle_focus(false),
            Action::Focus(name) => self.set_focus(Some(*name)),
            Action::SetLayout(name) => {
                if self.layouts.contains_key(name) {
                    self.current = *name;
                } else {
                    let message = format!("no layout named {name:?}");
                    self.report(AppError::new(ErrorKind::Config, message).warning());
                }
            }
            Action::Show(name) | Action::Hide(name) | Action::Toggle(name) => {
                let node =
                    self.layouts.get_mut(&self.current).and_then(|root| root.find_mut(*name));
                match node {
                    Some(node) => {
                        node.visible = match action {
                            Action::Show(_) => true,
                            Action::Hide(_) => false,
                            _ => !node.visible,
                        };
                    }
                    None => {
                        let message =
                            format!("no node named {name:?} in layout {:?}", self.current);
                        self.report(AppError::new(ErrorKind::Layout, message).warning());
                    }
                }
            }
            Action::SetThemeMode(mode) => {
                self.theme.mode = *mode;
                if let Some(ctx) = self.sender.context().cloned() {
                    self.attach(&ctx);
                }
            }
            Action::ToggleDebug => self.debug = !self.debug,
            Action::ShowError(error) => self.report(error.clone()),
            Action::DismissError => self.apply_popup(PopupResponse::Dismiss),
            Action::DismissAllErrors => self.apply_popup(PopupResponse::DismissAll),
            Action::Batch(actions) => {
                for action in actions.iter().rev() {
                    self.actions.push_front(action.clone());
                }
            }
        }
    }

    /// Deliver an action to components (`Custom` with a `target` only to that one).
    fn broadcast(&mut self, action: &Action) {
        let targets: Vec<Name> = match action {
            Action::Batch(_) => return,
            Action::Custom { target: Some(target), .. } => vec![*target],
            _ => self.components.names().collect(),
        };
        for name in targets {
            self.call(name, |component, cx| component.on_action(action, cx));
        }
    }

    /// Queue an action (applied at the end of the current pass, or the next frame).
    pub fn queue(&mut self, action: Action) {
        self.actions.push_back(action);
        self.request_repaint();
    }

    /// Apply an action right away.
    pub fn dispatch(&mut self, action: Action) {
        self.actions.push_back(action);
        self.process_actions();
    }

    /// Log an error; it is shown if its severity is high enough.
    pub fn report(&mut self, error: impl Into<AppError>) {
        let error = error.into();
        let line = self.settings.log_errors.then(|| error.to_string());
        if self.errors.push(error, self.now) {
            if let Some(line) = line {
                eprintln!("{line}");
                if let Err(error) = crate::event_log::append("App", &line) {
                    eprintln!("Couldn't write Acrux event log: {error}");
                }
            }
            self.request_repaint();
        }
    }

    /// Call one component's hook with a context, guarded. `None` if the component is missing
    /// or the hook failed (the error is reported).
    pub fn call<R>(
        &mut self,
        name: Name,
        hook: impl FnOnce(&mut dyn Component, &mut ComponentCx<'_>) -> Result<R>,
    ) -> Option<R> {
        let mut out = Outbox::default();
        let App { components, theme, focus, frame, now, debug, sender, .. } = self;
        let component = components.get_mut(name)?;
        let mut cx = ComponentCx::new(name, theme, &mut out, sender);
        cx.focused = *focus == Some(name);
        cx.frame = *frame;
        cx.time = *now;
        cx.debug = *debug;
        let result = guard(name, || hook(component, &mut cx));
        self.collect(out);
        result.map_err(|error| self.report(error)).ok()
    }

    /// Queue the actions and log the errors of an [`Outbox`].
    fn collect(&mut self, out: Outbox) {
        self.actions.extend(out.actions);
        for error in out.errors {
            self.report(error);
        }
    }

    fn cycle_focus(&mut self, forward: bool) {
        let mut order: Vec<Name> = Vec::new();
        for name in self.layout.components() {
            if self.components.is_focusable(name) && !order.contains(&name) {
                order.push(name);
            }
        }
        if order.is_empty() {
            return;
        }
        let next = match self.focus.and_then(|focus| order.iter().position(|&n| n == focus)) {
            Some(index) if forward => (index + 1) % order.len(),
            Some(index) => (index + order.len() - 1) % order.len(),
            None if forward => 0,
            None => order.len() - 1,
        };
        self.set_focus(Some(order[next]));
    }

    /// Move focus (calls `on_focus` on the old and the new component).
    pub fn set_focus(&mut self, focus: Option<Name>) {
        if self.focus == focus {
            return;
        }
        let old = std::mem::replace(&mut self.focus, focus);
        if let Some(old) = old {
            self.call(old, |component, cx| component.on_focus(false, cx));
        }
        if let Some(new) = focus {
            self.call(new, |component, cx| component.on_focus(true, cx));
        }
    }

    /// Ask for another frame (no effect before the first frame).
    pub fn request_repaint(&self) {
        if let Some(ctx) = self.sender.context() {
            ctx.request_repaint();
        }
    }

    /// Ask to close the window after this pass.
    pub fn quit(&mut self) {
        self.quit = true;
    }

    /// Cancel a pending quit (e.g. from an action hook that asks for confirmation first).
    pub fn resume(&mut self) {
        self.quit = false;
    }

    /// Write the persisted state (layout, focus, debug flag, `Component::save`) to `storage`.
    pub fn save_state(&self, storage: &mut dyn eframe::Storage) {
        let (layout, focus) = self.view_to_save.unwrap_or((self.current, self.focus));
        storage.set_string(STORAGE_LAYOUT, layout.to_string());
        storage.set_string(STORAGE_FOCUS, focus.map(|f| f.to_string()).unwrap_or_default());
        storage.set_string(STORAGE_DEBUG, self.debug.to_string());
        for name in self.components.names() {
            if let Some(state) = self.components.get(name).and_then(|c| c.save()) {
                storage.set_string(&format!("component.{name}"), state);
            }
        }
    }

    /// Read back what [`App::save_state`] wrote.
    pub fn restore(&mut self, storage: &dyn eframe::Storage) {
        if let Some(layout) = storage.get_string(STORAGE_LAYOUT) {
            let layout = Name::new(&layout);
            if self.layouts.contains_key(&layout) {
                self.current = layout;
            }
        }
        let focus = storage.get_string(STORAGE_FOCUS).filter(|focus| !focus.is_empty());
        self.focus = focus.map(|focus| Name::new(&focus)).filter(|&f| self.components.contains(f));
        self.debug = storage.get_string(STORAGE_DEBUG).is_some_and(|debug| debug == "true");
        let names: Vec<Name> = self.components.names().collect();
        for name in names {
            if let Some(state) = storage.get_string(&format!("component.{name}")) {
                self.call(name, |component, _| component.load(&state));
            }
        }
    }
}

/// Inspecting.
impl App {
    pub fn layout(&self) -> &ResolvedLayout {
        &self.layout
    }

    pub fn root(&self) -> Option<&Node> {
        self.layouts.get(&self.current)
    }

    pub fn root_mut(&mut self) -> Option<&mut Node> {
        self.layouts.get_mut(&self.current)
    }

    pub fn sender(&self) -> EventSender {
        self.sender.clone()
    }

    pub fn focus(&self) -> Option<Name> {
        self.focus
    }

    pub fn is_debug(&self) -> bool {
        self.debug
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn frame_count(&self) -> u64 {
        self.frame
    }

    /// What content measured when last drawn (see `layout::sizes`).
    pub fn content_sizes(&self) -> &ContentSizes {
        &self.sizes
    }

    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// The items drawn in the last pass, back to front, with their visible rects.
    pub fn drawn(&self) -> &[Drawn] {
        &self.drawn
    }

    /// The reports the error view currently shows (newest first).
    pub fn shown_errors(&self) -> Vec<&Report> {
        shown_reports(&*self.error_view, &self.errors)
    }
}
