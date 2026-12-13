//! Headless tests: the app runs inside `egui::Context::run_ui`, no window needed.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use egui::{Event, FullOutput, Key, Modifiers, Pos2, RawInput, Rect, Sense, Shape, pos2, vec2};
use acrux::layout::{FnSizer, LayoutInput, Metrics, NoSizer};
use acrux::prelude::*;

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: pos2(1000.0, 700.0) };

/// One frame (egui may run several passes).
fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) -> FullOutput {
    let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
    let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
    // No renderer here: drop the font texture updates on purpose (egui 0.37 debug-asserts
    // that every `TexturesDelta` is handled).
    output.textures_delta.clear();
    output
}

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

fn click(pos: Pos2) -> Vec<Event> {
    let button = egui::PointerButton::Primary;
    let modifiers = Modifiers::NONE;
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton { pos, button, pressed: true, modifiers },
        Event::PointerButton { pos, button, pressed: false, modifiers },
    ]
}

/// Every text painted in a frame.
fn texts(output: &FullOutput) -> Vec<String> {
    fn walk(shape: &Shape, out: &mut Vec<String>) {
        match shape {
            Shape::Text(text) => out.push(text.galley.text().to_owned()),
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

fn quiet() -> Config {
    let mut config = Config::default();
    config.app.log_errors = false;
    config
}

fn app_with(root: Node, components: Components) -> App {
    App::new(quiet()).with_components(components).with_layout("main", root)
}

fn solve(root: &Node, sizer: &dyn acrux::layout::Sizer) -> ResolvedLayout {
    let metrics = Metrics::default();
    let input = LayoutInput { sizer, metrics: &metrics };
    let mut out = ResolvedLayout::default();
    out.reset(SCREEN);
    Solver::new().solve(root, SCREEN, &input, &mut out).unwrap();
    out
}

#[test]
fn splits_divide_space_and_blocks_take_padding() {
    let root = Node::row([
        Node::leaf("a").width(Extent::Length(200.0)).titled("A"),
        Node::leaf("b"),
        Node::leaf("c").width(Extent::Fill(2.0)),
    ])
    .spacing(10.0);
    let layout = solve(&root, &NoSizer);
    let a = layout.component(Name::new("a")).unwrap();
    let b = layout.component(Name::new("b")).unwrap();
    let c = layout.component(Name::new("c")).unwrap();
    assert_eq!(a.area.width(), 200.0);
    assert_eq!(b.area.min.x, 210.0);
    assert!((c.area.width() - 2.0 * b.area.width()).abs() < 0.01);
    assert_eq!(c.area.max.x, 1000.0);
    // Padding 6 on every side plus a title row (18) and gap (4) on top.
    assert_eq!(a.inner.min, pos2(6.0, 28.0));
    assert_eq!(layout.items[0].descendants, 3);
}

#[test]
fn auto_extents_use_the_sizer_and_conditions_hide_nodes() {
    let sizer = FnSizer(|node: &Node, _key, request: Measure| {
        Ok(match node.component().map(|n| n.as_str()) {
            Some("auto") => Some(if request.is_width() { 123.0 } else { 45.0 }),
            _ => None,
        })
    });
    let root = Node::column([
        Node::leaf("auto").size(Extent::Auto, Extent::Auto),
        Node::leaf("wide-only").when(Condition::ALWAYS.min_width(2000.0)),
        Node::leaf("rest"),
    ]);
    let layout = solve(&root, &sizer);
    let auto = layout.component(Name::new("auto")).unwrap();
    assert_eq!(auto.area.size(), vec2(123.0, 45.0));
    assert!(layout.component(Name::new("wide-only")).is_none());
    assert_eq!(layout.component(Name::new("rest")).unwrap().area.min.y, 45.0);
}

#[test]
fn scrolling_containers_lay_children_out_at_full_size() {
    let children =
        (0..10).map(|i| Node::leaf(format!("row.{i}").as_str()).height(Extent::Length(100.0)));
    let root = Node::column(children).scroll(ScrollMode::Vertical);
    let layout = solve(&root, &NoSizer);
    let container = &layout.items[0];
    assert!(container.scrolls_children());
    assert_eq!(container.content.height(), 1000.0);
    let last = layout.component(Name::new("row.9")).unwrap();
    assert_eq!(last.area.min.y, 900.0);
    assert_eq!(last.scroller, Some(0));
}

#[test]
fn unknown_algorithms_are_reported_and_fall_back_to_stack() {
    let root = Node::custom("nope", ["x"]);
    let layout = solve(&root, &NoSizer);
    assert_eq!(layout.errors.len(), 1);
    assert_eq!(layout.component(Name::new("x")).unwrap().area, SCREEN);
}

#[test]
fn components_draw_and_content_sizes_settle_within_one_frame() {
    let components = Components::new().with(
        "boxed",
        from_fn(|ui, _cx| {
            ui.allocate_exact_size(vec2(120.0, 30.0), Sense::hover());
            Ok(())
        }),
    );
    let root = Node::column([Node::leaf("boxed").size(Extent::Auto, Extent::Auto), Node::empty()]);
    let mut app = app_with(root, components);
    let ctx = egui::Context::default();
    frame(&ctx, &mut app, Vec::new());
    let boxed = app.layout().component(Name::new("boxed")).unwrap();
    assert_eq!(boxed.inner.size(), vec2(120.0, 30.0));
    assert!(app.shown_errors().is_empty());
}

#[test]
fn errors_and_panics_show_the_popup_and_can_be_dismissed() {
    let components = Components::new()
        .with("fails", from_fn(|_, _| Err(AppError::msg("it failed"))))
        .with("panics", from_fn(|_, _| panic!("it panicked")));
    let root = Node::row(["fails", "panics"]);
    let mut app = app_with(root, components);
    let ctx = egui::Context::default();
    let output = frame(&ctx, &mut app, Vec::new());
    let shown = app.shown_errors();
    assert_eq!(shown.len(), 2);
    assert!(shown.iter().any(|report| report.error.kind == ErrorKind::Panic));
    let painted = texts(&output);
    assert!(painted.iter().any(|text| text.contains("it failed") || text.contains("it panicked")));

    frame(&ctx, &mut app, vec![press(Key::Escape, Modifiers::SHIFT)]);
    assert!(app.shown_errors().is_empty(), "shift+escape dismisses everything");
}

#[test]
fn key_bindings_apply_actions_and_modal_popups_block_components() {
    let seen = Rc::new(Cell::new(0));
    let counter = seen.clone();
    let components = Components::new().with(
        "keys",
        from_fn(move |ui, _| {
            if ui.input(|input| input.key_pressed(Key::A)) {
                counter.set(counter.get() + 1);
            }
            Ok(())
        }),
    );
    let mut app = app_with(Node::leaf("keys"), components);
    let ctx = egui::Context::default();
    frame(&ctx, &mut app, vec![press(Key::F12, Modifiers::NONE), press(Key::A, Modifiers::NONE)]);
    assert!(app.is_debug());
    assert_eq!(seen.get(), 1);

    app.report(AppError::msg("modal"));
    frame(&ctx, &mut app, vec![press(Key::A, Modifiers::NONE)]);
    assert_eq!(seen.get(), 1, "a modal popup keeps keys from components");
    frame(&ctx, &mut app, vec![press(Key::Escape, Modifiers::NONE)]);
    assert!(app.shown_errors().is_empty());
}

#[test]
fn focus_moves_with_keys_and_clicks() {
    let components = Components::new()
        .with("left", TextPanel::new("left").can_focus(true))
        .with("right", TextPanel::new("right").can_focus(true))
        .with("plain", TextPanel::new("not focusable"));
    let root = Node::row(["left", "right", "plain"]);
    let mut app = app_with(root, components);
    let ctx = egui::Context::default();
    frame(&ctx, &mut app, Vec::new());
    frame(&ctx, &mut app, vec![press(Key::F6, Modifiers::NONE)]);
    assert_eq!(app.focus(), Some(Name::new("left")));
    frame(&ctx, &mut app, vec![press(Key::F6, Modifiers::NONE)]);
    assert_eq!(app.focus(), Some(Name::new("right")));
    frame(&ctx, &mut app, vec![press(Key::F6, Modifiers::NONE)]);
    assert_eq!(app.focus(), Some(Name::new("left")), "wraps around, skipping `plain`");

    let right = app.layout().component(Name::new("right")).unwrap().area.center();
    frame(&ctx, &mut app, click(right));
    assert_eq!(app.focus(), Some(Name::new("right")));
}

#[test]
fn actions_from_other_threads_wake_the_app() {
    let mut app =
        app_with(Node::leaf("text"), Components::new().with("text", TextPanel::new("hi")));
    let ctx = egui::Context::default();
    frame(&ctx, &mut app, Vec::new());
    let sender = app.sender();
    std::thread::spawn(move || {
        sender.action(Action::ToggleDebug);
        sender.run(|app| {
            app.current = Name::new("main");
            Ok(())
        });
    })
    .join()
    .unwrap();
    frame(&ctx, &mut app, Vec::new());
    assert!(app.is_debug());
}

#[test]
fn toggle_and_hooks_edit_the_tree_at_runtime() {
    let hits = Rc::new(Cell::new(0));
    let counter = hits.clone();
    let components =
        Components::new().with("a", TextPanel::new("a")).with("b", TextPanel::new("b"));
    let mut app = app_with(Node::row(["a", "b"]), components).with_action_hook(move |_, action| {
        if matches!(action, Action::Toggle(_)) {
            counter.set(counter.get() + 1);
        }
        Ok(())
    });
    let ctx = egui::Context::default();
    app.dispatch(Action::Toggle(Name::new("b")));
    frame(&ctx, &mut app, Vec::new());
    assert!(app.layout().component(Name::new("b")).is_none());
    assert_eq!(app.layout().component(Name::new("a")).unwrap().area.width(), 1000.0);
    assert_eq!(hits.get(), 1);
}

#[test]
fn acrux_runs_every_layout_without_errors() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = acrux::ui::Shell::with_demo(Some("populated".to_owned()));
    let mut app = acrux::setup::build_with(config, shell);
    let ctx = egui::Context::default();
    {
        let layout = "main";
        app.dispatch(Action::SetLayout(Name::new(layout)));
        frame(&ctx, &mut app, Vec::new());
        frame(&ctx, &mut app, Vec::new());
        let errors: Vec<_> = app.shown_errors().iter().map(|r| r.error.message.clone()).collect();
        assert!(errors.is_empty(), "{layout}: {errors:?}");
        assert!(app.layout().items.len() >= 3, "{layout}");
    }
}

#[derive(Default)]
struct MemoryStorage(HashMap<String, String>);

impl eframe::Storage for MemoryStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_owned(), value);
    }

    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }

    fn flush(&mut self) {}
}

#[test]
fn state_persists_through_storage() {
    let components = Components::new().with("a", TextPanel::new("a").can_focus(true));
    let mut app = app_with(Node::leaf("a"), components);
    app.set_focus(Some(Name::new("a")));
    app.dispatch(Action::ToggleDebug);
    let mut storage = MemoryStorage::default();
    app.save_state(&mut storage);

    let components = Components::new().with("a", TextPanel::new("a").can_focus(true));
    let mut restored = app_with(Node::leaf("a"), components);
    restored.restore(&storage);
    assert_eq!(restored.focus(), Some(Name::new("a")));
    assert!(restored.is_debug());
}

/// Needs the real `ron` crate (the offline stubs can't parse).
#[test]
fn example_config_parses() {
    let text = std::fs::read_to_string("config/example.ron").unwrap();
    let config = Config::parse(&text).unwrap();
    assert!(config.layouts.contains_key("main"));
    let again = Config::parse(&config.to_text().unwrap()).unwrap();
    assert_eq!(again, config);
}

#[test]
fn the_window_icon_decodes() {
    let icon = eframe::icon_data::from_png_bytes(acrux::APP_ICON_PNG).expect("assets/icon/acrux-ai.png");
    assert_eq!((icon.width, icon.height), (256, 256));
}

/// Wide and vertical monitors: the body gets what the sidebars leave, and the inspector only
/// shows where it fits.
#[test]
fn acrux_fits_wide_and_vertical_monitors() {
    for (size, inspector) in [(vec2(1600.0, 720.0), true), (vec2(2560.0, 1080.0), true), (vec2(720.0, 1600.0), false), (vec2(1080.0, 1920.0), false)] {
        let mut config = acrux::setup::config();
        config.app.log_errors = false;
        let shell = acrux::ui::Shell::with_demo(Some("populated".to_owned()));
        let mut app = acrux::setup::build_with(config, shell);
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        for _ in 0..3 {
            let input = RawInput { screen_rect: Some(screen), ..Default::default() };
            ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
        }
        assert!(app.shown_errors().is_empty(), "{size}");
        let area = |name| app.layout().component(Name::new(name)).map(|item| item.area);
        let body = area("body").unwrap();
        assert!(screen.contains_rect(body) && body.width() > 300.0, "{size}: {body:?}");
        // The tab strip and its gap sit above the body.
        let strip = acrux::ui::tabs::HEIGHT + 8.0;
        assert!(body.height() > size.y - 40.0 - strip, "{size}: {body:?}");
        assert_eq!(area("tabs").unwrap().height(), acrux::ui::tabs::HEIGHT, "{size}");
        assert_eq!(area("inspector").is_some_and(|r| r.width() > 0.0), inspector, "{size}");
    }
}

/// Orbit Deck's composer keys: typing lands in it, Shift+Enter breaks the line, Enter sends.
#[test]
fn the_composer_takes_text_and_sends_it() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = acrux::ui::Shell::with_demo(Some("empty".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let draft = |ctx: &egui::Context| shell.with(ctx, |a| a.focused().unwrap().draft.clone());
    let run = |app: &mut App, events: Vec<Event>| {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
        let input = RawInput { screen_rect: Some(screen), events, ..Default::default() };
        ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
    };
    for _ in 0..3 {
        run(&mut app, Vec::new());
    }
    run(&mut app, vec![Event::Text("first".to_owned())]);
    run(&mut app, vec![press(Key::Enter, Modifiers::SHIFT)]);
    run(&mut app, vec![Event::Text("second".to_owned())]);
    assert_eq!(draft(&ctx), "first\nsecond");
    run(&mut app, vec![press(Key::Enter, Modifiers::NONE)]);
    assert_eq!(draft(&ctx), "");

    // The agent's tab records it, so ↑ brings it back and ↓ returns to the empty draft.
    let started = std::time::Instant::now();
    while shell.with(&ctx, |a| a.active_state().unwrap().prompt_history.is_empty()) {
        assert!(started.elapsed().as_secs() < 10, "the prompt never reached the tab");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    run(&mut app, vec![press(Key::ArrowUp, Modifiers::NONE)]);
    assert_eq!(draft(&ctx), "first\nsecond");
    // From the end of the recalled text, ↓ is on the last line.
    run(&mut app, vec![press(Key::ArrowDown, Modifiers::NONE)]);
    assert_eq!(draft(&ctx), "");
    assert!(app.shown_errors().is_empty());
}

#[test]
fn narrow_drawer_preserves_the_desktop_dock() {
    let shell = acrux::ui::Shell::with_demo(Some("populated".into()));
    let mut app = acrux::setup::build_with(acrux::setup::config(), shell.clone());
    let ctx = egui::Context::default();
    let mut run = |width, toggle| {
        let mut events = Vec::new();
        if toggle {
            events.push(Event::Key {
                key: Key::B, physical_key: None, pressed: true, repeat: false,
                modifiers: Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE },
            });
        }
        for _ in 0..4 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 200.0))),
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
        }
        assert!(app.shown_errors().is_empty());
        assert!(shell.with(&ctx, |a| a.prefs.show_sidebar));
        app.layout().component(Name::new("sidebar")).unwrap().area.width()
    };
    assert_eq!(run(320.0, false), 52.0);
    assert_eq!(run(320.0, true), 52.0);
    assert_eq!(run(320.0, true), 52.0);
    assert_eq!(run(960.0, false), 300.0);
}
