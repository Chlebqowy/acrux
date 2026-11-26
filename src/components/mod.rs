//! [`Component`]: anything that draws into a layout leaf, and the [`Components`] registry.
//!
//! Components are immediate-mode like the rest of egui: [`Component::ui`] runs every frame
//! (sometimes twice, when egui runs an extra pass to settle sizes) and handles its own input
//! with egui widgets. The optional hooks cover the rest: actions, focus, ticks, measuring and
//! persistence. Every hook runs inside [`guard`], so an `Err` or a panic shows the error
//! popup instead of killing the app.

pub mod text;

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;

use egui::{Color32, FontId, Id, Painter, Ui, Vec2};
use serde::{Deserialize, Serialize};

use crate::action::Action;
use crate::error::{AppError, ErrorKind, Result, panic};
use crate::event::EventSender;
use crate::layout::{ContentSizes, Measure, Node, Placed, Sizer};
use crate::name::Name;
use crate::theme::{StyleSpec, Theme};

pub use text::TextPanel;

/// Actions and errors produced by hooks; the app collects them after each call.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Outbox {
    pub actions: Vec<Action>,
    pub errors: Vec<AppError>,
}

/// What a component's hooks can see and do.
pub struct ComponentCx<'a> {
    /// The component's registry name.
    pub name: Name,
    /// Where it is being drawn (`None` outside [`Component::ui`]).
    pub placed: Option<&'a Placed>,
    /// The layout node drawing it, for its `params` (`None` outside [`Component::ui`]).
    pub node: Option<&'a Node>,
    pub focused: bool,
    pub theme: &'a Theme,
    /// Frames drawn so far (starts at 1 in the first frame).
    pub frame: u64,
    /// egui's input time in seconds.
    pub time: f64,
    /// Whether the layout debug overlay is on.
    pub debug: bool,
    pub(crate) out: &'a mut Outbox,
    pub(crate) sender: &'a EventSender,
}

impl<'a> ComponentCx<'a> {
    /// A context for calling hooks outside the app (tests, custom drivers).
    pub fn new(name: Name, theme: &'a Theme, out: &'a mut Outbox, sender: &'a EventSender) -> Self {
        Self {
            name,
            placed: None,
            node: None,
            focused: false,
            theme,
            frame: 0,
            time: 0.0,
            debug: false,
            out,
            sender,
        }
    }

    /// Queue an action (applied after this frame's drawing).
    pub fn emit(&mut self, action: Action) {
        self.out.actions.push(action);
    }

    /// Show an error without failing the hook.
    pub fn report(&mut self, error: impl Into<AppError>) {
        let error = error.into();
        let error = if error.origin.is_none() { error.origin(self.name) } else { error };
        self.out.errors.push(error);
    }

    /// For background threads that need to reach the app later.
    pub fn sender(&self) -> EventSender {
        self.sender.clone()
    }

    pub fn style(&self, key: impl AsRef<str>) -> StyleSpec {
        self.theme.get(key)
    }

    /// The placement's `params` value for `key`.
    pub fn param(&self, key: &str) -> Option<&crate::params::Value> {
        self.node?.params.get(key)
    }
}

/// What [`Component::measure`] can use.
pub struct MeasureCx<'a> {
    /// The layout node being measured (for its `params`).
    pub node: &'a Node,
    pub theme: &'a Theme,
    pub style: &'a egui::Style,
    pub painter: &'a Painter,
}

impl MeasureCx<'_> {
    /// Size of `text` in `font`, wrapped at `wrap_width` (`f32::INFINITY` = no wrapping).
    pub fn text_size(&self, text: &str, font: FontId, wrap_width: f32) -> Vec2 {
        self.painter.layout(text.to_owned(), font, Color32::WHITE, wrap_width).size()
    }
}

/// A piece of UI drawn into a layout leaf.
pub trait Component: Any {
    /// Draw into `ui`, whose `max_rect` is the leaf's content area (clipped to it). Use any
    /// egui widgets; their input is handled here too.
    fn ui(&mut self, ui: &mut Ui, cx: &mut ComponentCx<'_>) -> Result<()>;

    /// Content size along one axis for `Auto`/`Fit` extents. `None` (the default) uses the
    /// size the content took when last drawn, which costs one extra egui pass whenever it
    /// changes. Implement it when the size is cheap to compute (e.g. with
    /// [`MeasureCx::text_size`]).
    fn measure(&self, request: Measure, cx: &MeasureCx<'_>) -> Option<f32> {
        let _ = (request, cx);
        None
    }

    /// Once, at the start of the first frame it is part of (after [`Component::load`] when
    /// state was restored).
    fn init(&mut self, cx: &mut ComponentCx<'_>) -> Result<()> {
        let _ = cx;
        Ok(())
    }

    /// Every applied action (after the app's own handling). `Custom` actions with a `target`
    /// reach only that component.
    fn on_action(&mut self, action: &Action, cx: &mut ComponentCx<'_>) -> Result<()> {
        let _ = (action, cx);
        Ok(())
    }

    fn on_focus(&mut self, focused: bool, cx: &mut ComponentCx<'_>) -> Result<()> {
        let _ = (focused, cx);
        Ok(())
    }

    /// Once per frame before layout, for every registered component (shown or not).
    fn tick(&mut self, cx: &mut ComponentCx<'_>) -> Result<()> {
        let _ = cx;
        Ok(())
    }

    /// Whether focus can move here (focus keys and clicks).
    fn focusable(&self) -> bool {
        false
    }

    /// State to keep across restarts (when `app.persist` is on), in any text format.
    fn save(&self) -> Option<String> {
        None
    }

    /// Restore what [`Component::save`] returned. Runs when the window opens, before `init`.
    fn load(&mut self, saved: &str) -> Result<()> {
        let _ = saved;
        Ok(())
    }
}

/// A component from a closure: `from_fn(|ui, cx| { ui.label("hi"); Ok(()) })`.
pub struct FnComponent<F> {
    pub draw: F,
    pub focusable: bool,
}

pub fn from_fn<F>(draw: F) -> FnComponent<F>
where
    F: FnMut(&mut Ui, &mut ComponentCx<'_>) -> Result<()> + 'static,
{
    FnComponent { draw, focusable: false }
}

impl<F> FnComponent<F> {
    pub fn focusable(mut self, focusable: bool) -> Self {
        self.focusable = focusable;
        self
    }
}

impl<F> Component for FnComponent<F>
where
    F: FnMut(&mut Ui, &mut ComponentCx<'_>) -> Result<()> + 'static,
{
    fn ui(&mut self, ui: &mut Ui, cx: &mut ComponentCx<'_>) -> Result<()> {
        (self.draw)(ui, cx)
    }

    fn focusable(&self) -> bool {
        self.focusable
    }
}

/// Run a hook, turning a panic into an error, and tag errors with `origin`.
pub fn guard<R>(origin: Name, hook: impl FnOnce() -> Result<R>) -> Result<R> {
    panic::catch(hook)
        .and_then(|result| result)
        .map_err(|error| if error.origin.is_none() { error.origin(origin) } else { error })
}

/// Every component, by name.
#[derive(Default)]
pub struct Components {
    map: BTreeMap<Name, Box<dyn Component>>,
}

impl fmt::Debug for Components {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.map.keys()).finish()
    }
}

impl Components {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, name: impl Into<Name>, component: impl Component) -> Self {
        self.insert(name, component);
        self
    }

    pub fn insert(&mut self, name: impl Into<Name>, component: impl Component) -> &mut Self {
        self.insert_boxed(name.into(), Box::new(component))
    }

    pub fn insert_boxed(&mut self, name: Name, component: Box<dyn Component>) -> &mut Self {
        self.map.insert(name, component);
        self
    }

    pub fn remove(&mut self, name: Name) -> Option<Box<dyn Component>> {
        self.map.remove(&name)
    }

    pub fn get(&self, name: Name) -> Option<&(dyn Component + 'static)> {
        self.map.get(&name).map(|component| &**component)
    }

    pub fn get_mut(&mut self, name: Name) -> Option<&mut (dyn Component + 'static)> {
        self.map.get_mut(&name).map(|component| &mut **component)
    }

    /// The component as its concrete type.
    pub fn downcast<T: Component>(&self, name: Name) -> Option<&T> {
        (self.get(name)? as &dyn Any).downcast_ref()
    }

    pub fn downcast_mut<T: Component>(&mut self, name: Name) -> Option<&mut T> {
        (self.get_mut(name)? as &mut dyn Any).downcast_mut()
    }

    pub fn contains(&self, name: Name) -> bool {
        self.map.contains_key(&name)
    }

    pub fn names(&self) -> impl Iterator<Item = Name> + '_ {
        self.map.keys().copied()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn is_focusable(&self, name: Name) -> bool {
        self.get(name).is_some_and(|component| component.focusable())
    }
}

/// The error for a layout leaf whose component isn't registered.
pub fn missing_component(name: Name) -> AppError {
    AppError::new(ErrorKind::Component, format!("no component named {name:?} is registered"))
        .origin(name)
}

/// The app's [`Sizer`]: [`Component::measure`] first, then the recorded content size.
pub struct ComponentSizer<'a> {
    pub components: &'a Components,
    pub sizes: &'a ContentSizes,
    pub theme: &'a Theme,
    pub style: &'a egui::Style,
    pub painter: &'a Painter,
}

impl Sizer for ComponentSizer<'_> {
    fn measure(&self, node: &Node, key: Id, request: Measure) -> Result<Option<f32>> {
        let Some(name) = node.component() else { return Ok(None) };
        let component = self.components.get(name).ok_or_else(|| missing_component(name))?;
        let cx = MeasureCx { node, theme: self.theme, style: self.style, painter: self.painter };
        if let Some(size) = guard(name, || Ok(component.measure(request, &cx)))? {
            return Ok(Some(size));
        }
        self.sizes.want(key, request.is_width());
        Ok(self.sizes.get(key).map(|size| request.of(size)))
    }
}
