//! Drawing a solved layout: [`Renderer`] (the whole algorithm), [`StandardRenderer`] (the
//! default: background, draw order, render passes), and the building blocks [`paint`],
//! [`paint_block`] and [`draw_sequence`] for writing your own.
//!
//! Everything is drawn into the one `Ui` the app gets from eframe: overlapping nodes are
//! layered by draw order inside the main window (later = on top, and it gets the clicks).

pub mod order;

pub use order::{DrawOrder, Order};

use egui::{
    Align2, CornerRadius, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextWrapMode, Ui, UiBuilder,
    Vec2, vec2,
};
use serde::{Deserialize, Serialize};

use crate::components::{ComponentCx, Components, Outbox, guard, missing_component};
use crate::error::AppError;
use crate::event::EventSender;
use crate::layout::{
    BlockSpec, ContentSizes, Drawn, HAlign, Metrics, Node, Placed, ResolvedLayout,
};
use crate::name::Name;
use crate::theme::{Palette, StyleSpec, Theme, keys};

/// Everything a renderer needs for one frame.
pub struct Scene<'a> {
    pub root: &'a Node,
    /// `root` flattened in pre-order: `nodes[placed.node]` is the node of a [`Placed`].
    pub nodes: &'a [&'a Node],
    pub layout: &'a ResolvedLayout,
    pub components: &'a mut Components,
    pub theme: &'a Theme,
    pub metrics: &'a Metrics,
    /// Measured content sizes: record what wanted leaves used (see `layout::sizes`).
    pub sizes: &'a mut ContentSizes,
    pub focus: Option<Name>,
    /// Frames drawn so far (starts at 1).
    pub frame: u64,
    /// egui input time in seconds.
    pub time: f64,
    /// Whether the debug overlay is on.
    pub debug: bool,
    /// Actions and errors from components; the app applies them after the frame.
    pub out: &'a mut Outbox,
    pub sender: &'a EventSender,
    /// Record what you drew, back to front, with its visible rect. Click-to-focus uses it to
    /// find what is on top.
    pub drawn: &'a mut Vec<Drawn>,
}

impl Scene<'_> {
    pub fn node(&self, item: &Placed) -> Option<&Node> {
        self.nodes.get(item.node as usize).copied()
    }

    pub fn report(&mut self, error: AppError) {
        self.out.errors.push(error.origin("render"));
    }
}

/// A complete drawing algorithm.
pub trait Renderer {
    fn render(&mut self, scene: &mut Scene<'_>, ui: &mut Ui);
}

/// A step before or after the [`StandardRenderer`] draws the nodes (backgrounds, overlays,
/// effects).
pub trait RenderPass {
    fn before(&mut self, scene: &mut Scene<'_>, ui: &mut Ui) {
        let _ = (scene, ui);
    }

    fn after(&mut self, scene: &mut Scene<'_>, ui: &mut Ui) {
        let _ = (scene, ui);
    }
}

/// Fills the background, paints the nodes in the [`DrawOrder`], runs the passes (the debug
/// overlay is one).
pub struct StandardRenderer {
    order: Box<dyn DrawOrder>,
    passes: Vec<Box<dyn RenderPass>>,
    sequence: Vec<usize>,
}

impl Default for StandardRenderer {
    fn default() -> Self {
        Self::new(Order::default())
    }
}

impl StandardRenderer {
    /// With the [`LayoutDebug`] overlay pass.
    pub fn new(order: impl DrawOrder + 'static) -> Self {
        Self::bare(order).with_pass(LayoutDebug)
    }

    /// Without any pass.
    pub fn bare(order: impl DrawOrder + 'static) -> Self {
        Self { order: Box::new(order), passes: Vec::new(), sequence: Vec::new() }
    }

    pub fn with_pass(mut self, pass: impl RenderPass + 'static) -> Self {
        self.passes.push(Box::new(pass));
        self
    }
}

impl Renderer for StandardRenderer {
    fn render(&mut self, scene: &mut Scene<'_>, ui: &mut Ui) {
        let background = scene.theme.get(keys::BACKGROUND).bg_or(ui.visuals(), Palette::Panel);
        ui.painter().rect_filled(scene.layout.area, CornerRadius::ZERO, background);
        for pass in &mut self.passes {
            pass.before(scene, ui);
        }
        self.order.order(scene.layout, scene.focus, &mut self.sequence);
        draw_sequence(scene, ui, &self.sequence);
        for pass in self.passes.iter_mut().rev() {
            pass.after(scene, ui);
        }
    }
}

/// Paint the items of `sequence` (back to front). Items inside a scrolling container are
/// painted inside its scroll area, in the same relative order.
pub fn draw_sequence(scene: &mut Scene<'_>, ui: &mut Ui, sequence: &[usize]) {
    draw_scope(scene, ui, sequence, None, Vec2::ZERO);
}

fn draw_scope(
    scene: &mut Scene<'_>,
    ui: &mut Ui,
    sequence: &[usize],
    scroller: Option<u32>,
    offset: Vec2,
) {
    for &index in sequence {
        let Some(item) = scene.layout.items.get(index).copied() else { continue };
        if item.scroller != scroller {
            continue;
        }
        paint(scene, index, ui, offset);
        if item.scrolls_children() {
            let viewport = item.inner.translate(offset);
            let mut child = ui.new_child(UiBuilder::new().max_rect(viewport).id_salt(item.key));
            child.set_clip_rect(viewport.intersect(ui.clip_rect()));
            ScrollArea::new([item.scroll.horizontal(), item.scroll.vertical()])
                .id_salt("scroll")
                .auto_shrink([false, false])
                .show_viewport(&mut child, |ui, _visible| {
                    ui.set_min_size(item.content.size());
                    let offset = ui.max_rect().min - item.content.min;
                    draw_scope(scene, ui, sequence, Some(index as u32), offset);
                });
        }
    }
}

/// Paint one item shifted by `offset` (scrolling): its block, then its component.
pub fn paint(scene: &mut Scene<'_>, index: usize, ui: &mut Ui, offset: Vec2) {
    let Some(item) = scene.layout.items.get(index).copied() else { return };
    let nodes = scene.nodes;
    let Some(node) = nodes.get(item.node as usize).copied() else { return };
    let clip = item.clip.translate(offset).intersect(ui.clip_rect());
    let visible = clip.is_positive();
    let wanted = item.component.and(scene.sizes.wanted(item.key));
    if !visible && wanted.is_none() {
        return;
    }
    if visible {
        scene.drawn.push(Drawn { index, rect: clip });
        // Opaque layers keep clicks from reaching whatever is drawn below them. `CLICK`, not
        // `click()`: these must not become keyboard (Tab) focus stops.
        if !node.transparent && (node.block.is_some() || item.component.is_some()) {
            ui.interact(clip, item.key.with("layer"), Sense::CLICK);
        }
    }
    if let Some(block) = &node.block {
        let focused =
            scene.focus.is_some_and(|focus| scene.layout.contains_component(index, focus));
        let painter = ui.painter().with_clip_rect(clip);
        let area = item.area.translate(offset);
        paint_block(&painter, block, area, focused, scene.theme, scene.metrics, ui.style());
    }
    if let Some(name) = item.component {
        draw_component(scene, ui, &item, node, name, offset, clip, wanted);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_component(
    scene: &mut Scene<'_>,
    ui: &mut Ui,
    item: &Placed,
    node: &Node,
    name: Name,
    offset: Vec2,
    clip: Rect,
    wanted: Option<[bool; 2]>,
) {
    let inner = item.inner.translate(offset);
    let Some(component) = scene.components.get_mut(name) else {
        scene.out.errors.push(missing_component(name));
        paint_failure(ui, inner, clip, scene.theme, &format!("no component {name:?}"));
        return;
    };
    // Never measured: draw invisibly (egui's sizing pass) to find out, then redo the frame.
    let measuring = wanted.is_some() && scene.sizes.get(item.key).is_none();
    let mut builder = UiBuilder::new().max_rect(inner).id_salt(item.key);
    if measuring {
        builder = builder.sizing_pass();
    }
    let mut child = ui.new_child(builder);
    child.set_clip_rect(clip);
    if wanted.is_some_and(|[width, _]| width) {
        // Content-sized width: let text take its natural width instead of wrapping.
        child.style_mut().wrap_mode = Some(TextWrapMode::Extend);
    }
    let mut cx = ComponentCx {
        name,
        placed: Some(item),
        node: Some(node),
        focused: scene.focus == Some(name),
        theme: scene.theme,
        frame: scene.frame,
        time: scene.time,
        debug: scene.debug,
        out: scene.out,
        sender: scene.sender,
    };
    let scroll = node.scroll;
    let used = guard(name, || {
        if scroll.any() && !measuring {
            let output = ScrollArea::new([scroll.horizontal(), scroll.vertical()])
                .id_salt("scroll")
                .auto_shrink([false, false])
                .show(&mut child, |ui| component.ui(ui, &mut cx));
            output.inner.map(|()| output.content_size)
        } else {
            component.ui(&mut child, &mut cx).map(|()| child.min_rect().size())
        }
    });
    match used {
        Ok(size) if wanted.is_some() => {
            scene.sizes.record(item.key, size);
        }
        Ok(_) => {}
        Err(error) => {
            let message = error.message.clone();
            scene.out.errors.push(error);
            paint_failure(ui, inner, clip, scene.theme, &message);
        }
    }
}

/// What a failed component leaves behind: an outlined box with the message.
pub fn paint_failure(ui: &Ui, rect: Rect, clip: Rect, theme: &Theme, message: &str) {
    let style = theme.get(keys::RENDER_FAILED);
    let visuals = ui.visuals();
    let painter = ui.painter().with_clip_rect(clip);
    let stroke =
        Stroke::new(style.border_width.unwrap_or(1.0), style.border_or(visuals, Palette::Error));
    painter.rect_stroke(rect.shrink(1.0), CornerRadius::ZERO, stroke, StrokeKind::Inside);
    let font = style.font(ui.style());
    let position = rect.left_top() + vec2(6.0, 4.0);
    painter.text(position, Align2::LEFT_TOP, message, font, style.fg_or(visuals, Palette::Error));
}

fn radius(style: &StyleSpec) -> CornerRadius {
    CornerRadius::same(style.radius.unwrap_or(0.0).round().clamp(0.0, 255.0) as u8)
}

/// Paint a block at `area`: fill, border, title. `focused` applies `<style>.focused` (or
/// `block.focused` if the style has none).
pub fn paint_block(
    painter: &egui::Painter,
    block: &BlockSpec,
    area: Rect,
    focused: bool,
    theme: &Theme,
    metrics: &Metrics,
    style: &egui::Style,
) {
    let key = block.style;
    let mut spec = theme.get(key);
    if focused {
        let patch =
            theme.exact(format!("{key}.focused")).or_else(|| theme.exact(keys::BLOCK_FOCUSED));
        spec = spec.patch(patch.unwrap_or_default());
    }
    let spec = spec.patch(block.patch);
    let visuals = &style.visuals;
    if block.fill {
        painter.rect_filled(area, radius(&spec), spec.bg_or(visuals, Palette::Panel));
    }
    let width = spec.border_width.unwrap_or(1.0);
    if block.border && width > 0.0 {
        let stroke = Stroke::new(width, spec.border_or(visuals, Palette::Border));
        painter.rect_stroke(area, radius(&spec), stroke, StrokeKind::Inside);
    }
    if let (Some(title), Some(rect)) = (&block.title, block.title_rect(area, metrics)) {
        let title_style = theme.get(format!("{key}.title"));
        let (anchor, position) = match block.title_align {
            HAlign::Left => (Align2::LEFT_CENTER, rect.left_center()),
            HAlign::Center => (Align2::CENTER_CENTER, rect.center()),
            HAlign::Right => (Align2::RIGHT_CENTER, rect.right_center()),
        };
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let color = title_style.fg_or(visuals, Palette::Strong);
        painter.text(position, anchor, title, title_style.font(style), color);
    }
}

/// Debug overlay (toggled with [`Action::ToggleDebug`](crate::action::Action::ToggleDebug)):
/// outlines every drawn node and labels it with its name and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct LayoutDebug;

impl RenderPass for LayoutDebug {
    fn after(&mut self, scene: &mut Scene<'_>, ui: &mut Ui) {
        if !scene.debug {
            return;
        }
        let style = scene.theme.get(keys::DEBUG);
        let visuals = ui.visuals();
        let color = style.fg_or(visuals, Palette::Warn);
        let label_bg = style.bg_or(visuals, Palette::Extreme);
        let font = style.font(ui.style());
        let painter = ui.painter().with_clip_rect(scene.layout.area);
        for drawn in scene.drawn.iter() {
            let Some(item) = scene.layout.items.get(drawn.index) else { continue };
            painter.rect_stroke(
                drawn.rect,
                CornerRadius::ZERO,
                Stroke::new(1.0_f32, color),
                StrokeKind::Inside,
            );
            let Some(name) = item.id.or(item.component) else { continue };
            let size = item.area.size();
            let text = format!("{name} {:.0}×{:.0}", size.x, size.y);
            let galley = painter.layout_no_wrap(text, font.clone(), color);
            let rect = Rect::from_min_size(drawn.rect.min + vec2(2.0, 2.0), galley.size());
            painter.rect_filled(rect.expand(1.0), CornerRadius::ZERO, label_bg);
            painter.galley(rect.min, galley, color);
        }
    }
}
