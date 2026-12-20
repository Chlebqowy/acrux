//! Manual mode, the file sidebar, dragged files and the project's commands, end to end.

use acrux::prelude::*;
use acrux::ui::mode::Mode;
use acrux::ui::tabs::{self, TabCmd};
use acrux::ui::{Acrux, Shell, TabKind};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

struct Window {
    app: App,
    shell: Shell,
    ctx: egui::Context,
    time: f64,
    size: egui::Vec2,
}

const ALT: Modifiers = Modifiers { alt: true, ..Modifiers::NONE };
const ALT_SHIFT: Modifiers = Modifiers { alt: true, shift: true, ..Modifiers::NONE };
const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
const CTRL_SHIFT: Modifiers = Modifiers { shift: true, ..CTRL };

impl Window {
    fn sized(width: f32, height: f32) -> Self {
        let mut config = acrux::setup::config();
        config.app.log_errors = false;
        let shell = Shell::with_demo(Some("populated".to_owned()));
        let app = acrux::setup::build_with(config, shell.clone());
        let mut window = Self { app, shell, ctx: egui::Context::default(), time: 0.0, size: vec2(width, height) };
        window.settle();
        window
    }

    fn new() -> Self {
        Self::sized(1440.0, 900.0)
    }

    fn run(&mut self, events: Vec<Event>) {
        self.time += 0.5;
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        let input = RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
        self.ctx.run_ui(input, |ui| self.app.frame_ui(ui)).textures_delta.clear();
        assert!(self.app.shown_errors().is_empty(), "{:?}", self.app.shown_errors().first().map(|r| &r.error.message));
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.run(Vec::new());
        }
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.run(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.settle();
    }

    fn acrux<R>(&self, f: impl FnOnce(&mut Acrux) -> R) -> R {
        self.shell.with(&self.ctx, f)
    }

    fn width(&self, part: &'static str) -> f32 {
        self.area(part).map_or(0.0, |area| area.width())
    }

    fn area(&self, part: &'static str) -> Option<Rect> {
        self.app.layout().component(Name::new(part)).map(|item| item.area)
    }

    /// Drags the listed file `name` from the file sidebar to `to`.
    fn drag(&mut self, name: &str, to: Pos2) {
        let from = self.row(name);
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.run(vec![Event::PointerMoved(from)]);
        self.run(vec![button(from, true)]);
        self.run(vec![Event::PointerMoved(from + vec2(20.0, 0.0))]);
        self.run(vec![Event::PointerMoved(to)]);
        self.run(Vec::new());
        self.run(vec![button(to, false)]);
        self.settle();
    }

    /// Where `name` is written in the file sidebar.
    fn row(&mut self, name: &str) -> Pos2 {
        fn find(shape: &egui::Shape, name: &str, area: Rect) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == name => {
                    Some(text.visual_bounding_rect().center()).filter(|at| area.contains(*at))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, name, area)),
                _ => None,
            }
        }
        let area = self.area("files").unwrap();
        self.time += 0.5;
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        let input = RawInput { screen_rect: Some(screen), time: Some(self.time), ..Default::default() };
        let mut output = self.ctx.run_ui(input, |ui| self.app.frame_ui(ui));
        output.textures_delta.clear();
        output.shapes.iter().find_map(|s| find(&s.shape, name, area)).unwrap_or_else(|| panic!("{name} isn't listed"))
    }
}

fn is_agent(acrux: &mut Acrux) -> bool {
    acrux.focused().is_some_and(|tab| tab.agent().is_some())
}

#[test]
fn the_file_sidebar_is_an_extra_in_ai_mode() {
    let mut w = Window::new();
    let ai = w.width("sidebar");
    assert!(ai > 200.0);
    assert_eq!(w.width("files"), 0.0);
    w.press(Key::B, ALT_SHIFT);
    assert!(w.width("files") > 200.0);
    assert_eq!(w.width("sidebar"), ai, "the AI sidebar stays");
    // The AI sidebar's own key leaves the files alone.
    w.press(Key::B, CTRL_SHIFT);
    assert!(w.width("files") > 200.0);
    assert!(w.width("sidebar") < 100.0);
    w.press(Key::B, ALT_SHIFT);
    assert_eq!(w.width("files"), 0.0);
}

#[test]
fn manual_mode_puts_files_left_and_the_ai_sidebar_on_agent_tabs_only() {
    let mut w = Window::new();
    w.press(Key::M, ALT);
    assert!(w.acrux(|a| a.prefs.manual_mode));
    let (files, sidebar, body) = (w.area("files").unwrap(), w.area("sidebar").unwrap(), w.area("body").unwrap());
    assert!(files.width() > 200.0 && files.left() < 1.0, "{files:?}");
    assert!(sidebar.left() >= files.right() && sidebar.right() <= body.left() + 1.0, "{sidebar:?} {body:?}");
    assert!(body.width() > 400.0);

    w.acrux(|a| a.open_editor(None, None));
    w.settle();
    assert_eq!(w.width("sidebar"), 0.0, "no agent in front");
    assert!(w.width("files") > 200.0);

    w.press(Key::M, ALT);
    assert!(!w.acrux(|a| a.prefs.manual_mode));
    assert_eq!(w.width("files"), 0.0);
    assert!(w.area("sidebar").unwrap().left() < 1.0);
}

#[test]
fn manual_mode_needs_no_agent() {
    let mut w = Window::new();
    w.press(Key::M, ALT);
    w.acrux(|a| a.open_editor(None, None));
    while w.acrux(|a| a.tabs.len()) > 1 {
        let agent = w.acrux(|a| a.tabs.iter().position(|tab| tab.agent().is_some()));
        w.acrux(|a| a.select(agent.unwrap()));
        w.acrux(|a| tabs::run(a, TabCmd::Close));
        w.settle();
    }
    assert!(w.acrux(|a| a.tabs.iter().all(|tab| tab.agent().is_none())));
    w.acrux(|a| tabs::run(a, TabCmd::New(None)));
    w.settle();
    assert!(!w.acrux(is_agent), "a new tab is an editor");
    w.acrux(|a| tabs::run(a, TabCmd::NewAgent));
    w.settle();
    assert!(w.acrux(is_agent));
}

#[test]
fn each_sidebar_has_its_own_mode_key() {
    let mut w = Window::new();
    w.press(Key::F, ALT_SHIFT);
    assert_eq!(w.acrux(|a| a.mode), Mode::FileSidebar);
    assert!(w.width("files") > 200.0, "its key shows it");
    let selected = |w: &Window| w.acrux(|a| a.file_sidebar.files.as_ref().unwrap().selected_idx);
    assert_eq!(selected(&w), 0);
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(selected(&w), 2);
    w.press(Key::B, CTRL);
    assert_eq!(w.acrux(|a| a.mode), Mode::Sidebar);
    w.press(Key::F, ALT_SHIFT);
    w.press(Key::Escape, Modifiers::NONE);
    assert_eq!(w.acrux(|a| a.mode), Mode::Composer);
}

#[test]
fn files_can_be_dropped_on_a_chat_the_tabs_and_the_inspector() {
    let mut w = Window::new();
    w.press(Key::M, ALT);
    let body = w.area("body").unwrap().center();
    w.drag("README.md", body);
    let draft = w.acrux(|a| a.focused().unwrap().draft.clone());
    assert!(draft.contains("README.md"), "{draft:?}");

    let inspector = w.area("inspector").unwrap().center();
    w.drag("ARCHITECTURE.md", inspector);
    assert!(w.acrux(|a| a.prefs.inspector_doc.as_deref().is_some_and(|doc| doc.ends_with("ARCHITECTURE.md"))));

    let tabs = w.acrux(|a| a.tabs.len());
    let strip = w.area("tabs").unwrap().center();
    w.drag("build.rs", strip);
    assert_eq!(w.acrux(|a| a.tabs.len()), tabs + 1);
    assert!(w.acrux(|a| matches!(a.focused().unwrap().kind, TabKind::Editor(_))));
}

#[test]
fn a_narrow_window_opens_one_drawer_at_a_time() {
    let mut w = Window::sized(440.0, 700.0);
    w.press(Key::M, ALT);
    w.press(Key::B, ALT_SHIFT);
    assert!(w.acrux(|a| a.file_sidebar.drawer));
    w.press(Key::B, CTRL_SHIFT);
    assert!(!w.acrux(|a| a.file_sidebar.drawer));
}
