//! The layout tree types. See the [`layout` module docs](crate::layout) for the box model.

use egui::{Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::block::{BlockSpec, Metrics};
use crate::name::Name;
use crate::params::{Params, Value};

/// `value` limited to `min..=max` without panicking on bad input (NaN, `min > max`).
pub(crate) fn clamp(value: f32, min: f32, max: f32) -> f32 {
    value.max(min).min(max.max(min))
}

/// How much space a node wants along one axis, in points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Extent {
    /// Exactly this many points.
    Length(f32),
    /// A weighted share of the leftover space (default `Fill(1.0)`).
    Fill(f32),
    /// A percentage of the parent's size.
    Percent(f32),
    /// `numerator / denominator` of the parent's size.
    Ratio(u32, u32),
    /// At least this many points; grows into leftover space when nothing else fills it.
    Min(f32),
    /// At most this many points; shrinks first when space is short.
    Max(f32),
    /// The size of the content: the component's `measure`, or else the size its content used
    /// in the previous pass (see `components`). Containers compute it from their children.
    /// Falls back to `Fill(1.0)` while unknown.
    Auto,
    /// Like `Auto`, limited to `min..=max`.
    Fit { min: f32, max: f32 },
}

impl Default for Extent {
    fn default() -> Self {
        Extent::Fill(1.0)
    }
}

impl Extent {
    /// A concrete size for one box, given `available` points (never more than `available`).
    /// `measure` is only called for `Auto`/`Fit`.
    pub fn resolve(self, available: f32, measure: impl FnOnce() -> Option<f32>) -> f32 {
        let available = available.max(0.0);
        let size = match self {
            Extent::Length(n) | Extent::Max(n) => n,
            Extent::Fill(_) | Extent::Min(_) | Extent::Ratio(_, 0) => available,
            Extent::Percent(percent) => available * clamp(percent, 0.0, 100.0) / 100.0,
            Extent::Ratio(numerator, denominator) => {
                available * numerator as f32 / denominator as f32
            }
            Extent::Auto => measure().unwrap_or(available),
            Extent::Fit { min, max } => clamp(measure().unwrap_or(available), min, max),
        };
        clamp(size, 0.0, available)
    }

    /// Whether the size depends on the content.
    pub fn is_content_sized(self) -> bool {
        matches!(self, Extent::Auto | Extent::Fit { .. })
    }
}

/// Where a box sits inside a larger area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Anchor {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    /// `(x, y)` position factors: 0 = start, 0.5 = middle, 1 = end.
    pub const fn factors(self) -> (f32, f32) {
        match self {
            Anchor::TopLeft => (0.0, 0.0),
            Anchor::Top => (0.5, 0.0),
            Anchor::TopRight => (1.0, 0.0),
            Anchor::Left => (0.0, 0.5),
            Anchor::Center => (0.5, 0.5),
            Anchor::Right => (1.0, 0.5),
            Anchor::BottomLeft => (0.0, 1.0),
            Anchor::Bottom => (0.5, 1.0),
            Anchor::BottomRight => (1.0, 1.0),
        }
    }

    /// Place a box of `size` (clamped to `area`) inside `area`.
    pub fn place(self, area: Rect, size: Vec2) -> Rect {
        let size = vec2(clamp(size.x, 0.0, area.width()), clamp(size.y, 0.0, area.height()));
        let (fx, fy) = self.factors();
        let free = area.size() - size;
        Rect::from_min_size(area.min + vec2(free.x * fx, free.y * fy), size)
    }

    /// The matching egui alignment (for areas, popups, text).
    pub fn align2(self) -> egui::Align2 {
        match self {
            Anchor::TopLeft => egui::Align2::LEFT_TOP,
            Anchor::Top => egui::Align2::CENTER_TOP,
            Anchor::TopRight => egui::Align2::RIGHT_TOP,
            Anchor::Left => egui::Align2::LEFT_CENTER,
            Anchor::Center => egui::Align2::CENTER_CENTER,
            Anchor::Right => egui::Align2::RIGHT_CENTER,
            Anchor::BottomLeft => egui::Align2::LEFT_BOTTOM,
            Anchor::Bottom => egui::Align2::CENTER_BOTTOM,
            Anchor::BottomRight => egui::Align2::RIGHT_BOTTOM,
        }
    }
}

/// Main axis of a `Split`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Axis {
    /// Children side by side.
    Horizontal,
    /// Children top to bottom.
    #[default]
    Vertical,
}

/// Where leftover space goes in a `Split` when no child fills it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Justify {
    #[default]
    Start,
    End,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// Horizontal alignment of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum HAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Space around a box (points).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Insets {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Insets {
    pub const ZERO: Insets = Insets { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0 };

    pub const fn all(value: f32) -> Self {
        Insets { left: value, right: value, top: value, bottom: value }
    }

    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Insets { left: horizontal, right: horizontal, top: vertical, bottom: vertical }
    }

    /// `left + right` and `top + bottom`.
    pub fn total(&self) -> Vec2 {
        vec2(self.left + self.right, self.top + self.bottom)
    }

    /// `rect` with the insets removed (never inverted).
    pub fn shrink(&self, rect: Rect) -> Rect {
        let min = pos2(rect.min.x + self.left, rect.min.y + self.top);
        let max = pos2((rect.max.x - self.right).max(min.x), (rect.max.y - self.bottom).max(min.y));
        Rect::from_min_max(min, max)
    }
}

/// Which directions a node scrolls in when its content is larger than its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ScrollMode {
    #[default]
    None,
    Vertical,
    Horizontal,
    Both,
}

impl ScrollMode {
    pub const fn vertical(self) -> bool {
        matches!(self, ScrollMode::Vertical | ScrollMode::Both)
    }

    pub const fn horizontal(self) -> bool {
        matches!(self, ScrollMode::Horizontal | ScrollMode::Both)
    }

    pub const fn any(self) -> bool {
        !matches!(self, ScrollMode::None)
    }
}

/// Show a node only while the area its parent is dividing is within these bounds (points;
/// `None` = unbounded). Use it for responsive layouts.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Condition {
    pub min_width: Option<f32>,
    pub max_width: Option<f32>,
    pub min_height: Option<f32>,
    pub max_height: Option<f32>,
}

impl Condition {
    /// Matches every area.
    pub const ALWAYS: Condition =
        Condition { min_width: None, max_width: None, min_height: None, max_height: None };

    pub const fn min_width(mut self, value: f32) -> Self {
        self.min_width = Some(value);
        self
    }

    pub const fn max_width(mut self, value: f32) -> Self {
        self.max_width = Some(value);
        self
    }

    pub const fn min_height(mut self, value: f32) -> Self {
        self.min_height = Some(value);
        self
    }

    pub const fn max_height(mut self, value: f32) -> Self {
        self.max_height = Some(value);
        self
    }

    pub fn matches_width(&self, width: f32) -> bool {
        self.min_width.is_none_or(|min| width >= min)
            && self.max_width.is_none_or(|max| width <= max)
    }

    pub fn matches_height(&self, height: f32) -> bool {
        self.min_height.is_none_or(|min| height >= min)
            && self.max_height.is_none_or(|max| height <= max)
    }

    pub fn matches(&self, size: Vec2) -> bool {
        self.matches_width(size.x) && self.matches_height(size.y)
    }
}

/// What a node is.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub enum NodeKind {
    /// Draws nothing itself (a spacer, or just a `block`).
    #[default]
    Empty,
    /// Drawn by the component registered under this name.
    Leaf(Name),
    /// Children side by side (`Horizontal`) or top to bottom (`Vertical`), sized by their
    /// `width` / `height` respectively.
    Split {
        #[serde(default)]
        axis: Axis,
        #[serde(default)]
        justify: Justify,
        /// Gap between children in points; negative values make them overlap.
        #[serde(default)]
        spacing: f32,
        #[serde(default)]
        children: Vec<Node>,
    },
    /// Children layered on top of each other in the same area, each placed by its own
    /// `width`/`height`/`align`. Popups, floating panels, overlays.
    Stack(Vec<Node>),
    /// A grid. Missing column/row sizes default to `Fill(1.0)`. Children fill cells row by
    /// row, or pick one with params `row`/`col` and span with `row_span`/`col_span`
    /// (see [`Node::cell`] and [`Node::span`]).
    Grid {
        #[serde(default)]
        columns: Vec<Extent>,
        #[serde(default)]
        rows: Vec<Extent>,
        #[serde(default)]
        column_gap: f32,
        #[serde(default)]
        row_gap: f32,
        #[serde(default)]
        children: Vec<Node>,
    },
    /// Children laid out left to right, wrapping onto new rows, each sized by its own
    /// `width`/`height` (`Auto` = measured). For many blocks of unknown size.
    Flow {
        #[serde(default)]
        column_gap: f32,
        #[serde(default)]
        row_gap: f32,
        #[serde(default)]
        children: Vec<Node>,
    },
    /// Children arranged by an algorithm registered with
    /// [`Solver::register`](super::Solver::register) under this name.
    Custom {
        algorithm: Name,
        #[serde(default)]
        children: Vec<Node>,
    },
}

impl NodeKind {
    pub fn children(&self) -> &[Node] {
        match self {
            NodeKind::Empty | NodeKind::Leaf(_) => &[],
            NodeKind::Stack(children)
            | NodeKind::Split { children, .. }
            | NodeKind::Grid { children, .. }
            | NodeKind::Flow { children, .. }
            | NodeKind::Custom { children, .. } => children,
        }
    }

    /// `None` for leaves and empty nodes.
    pub fn children_mut(&mut self) -> Option<&mut Vec<Node>> {
        match self {
            NodeKind::Empty | NodeKind::Leaf(_) => None,
            NodeKind::Stack(children)
            | NodeKind::Split { children, .. }
            | NodeKind::Grid { children, .. }
            | NodeKind::Flow { children, .. }
            | NodeKind::Custom { children, .. } => Some(children),
        }
    }

    /// The name of the arrangement algorithm for containers. Registering an algorithm under
    /// one of the built-in names (`split`, `stack`, `grid`, `flow`) overrides it.
    pub fn algorithm(&self) -> Option<Name> {
        match self {
            NodeKind::Empty | NodeKind::Leaf(_) => None,
            NodeKind::Split { .. } => Some(Name::from_static("split")),
            NodeKind::Stack(_) => Some(Name::from_static("stack")),
            NodeKind::Grid { .. } => Some(Name::from_static("grid")),
            NodeKind::Flow { .. } => Some(Name::from_static("flow")),
            NodeKind::Custom { algorithm, .. } => Some(*algorithm),
        }
    }
}

/// One node of the layout tree. See the [`layout` module docs](crate::layout) for the box model.
///
/// Build trees in code with the constructors and chainable setters, or load them from config
/// (every field is optional there).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Node {
    /// Name used by [`Node::find`], actions, scroll state and the debug overlay.
    pub id: Option<Name>,
    pub kind: NodeKind,
    pub width: Extent,
    pub height: Extent,
    /// Where the box sits in its cell when it is smaller than the cell.
    pub align: Anchor,
    /// Shift `(x, y)` in points, applied after alignment.
    pub offset: (f32, f32),
    /// Space removed around the box (outside the block).
    pub margin: Insets,
    /// Optional border/background/title drawn around the node.
    pub block: Option<BlockSpec>,
    /// Draw-order hint, relative to the parent (see `render::Order`).
    pub z: i16,
    pub visible: bool,
    /// Leaves and nodes with a block paint an opaque background and block clicks to whatever
    /// is below them (so layers cover what they overlap). Set this to draw over it instead.
    pub transparent: bool,
    /// Scroll when the content doesn't fit: a leaf's component is put in a scroll area, a
    /// container's children are laid out at their full size and scrolled.
    pub scroll: ScrollMode,
    /// Only shown while the parent's area matches.
    pub when: Option<Condition>,
    /// Free-form data for custom algorithms, renderers and draw orders.
    pub params: Params,
}

impl Default for Node {
    fn default() -> Self {
        Self {
            id: None,
            kind: NodeKind::Empty,
            width: Extent::default(),
            height: Extent::default(),
            align: Anchor::default(),
            offset: (0.0, 0.0),
            margin: Insets::ZERO,
            block: None,
            z: 0,
            visible: true,
            transparent: false,
            scroll: ScrollMode::None,
            when: None,
            params: Params::default(),
        }
    }
}

impl From<Name> for Node {
    fn from(component: Name) -> Self {
        Node::leaf(component)
    }
}

impl From<&str> for Node {
    fn from(component: &str) -> Self {
        Node::leaf(component)
    }
}

fn collect(children: impl IntoIterator<Item = impl Into<Node>>) -> Vec<Node> {
    children.into_iter().map(Into::into).collect()
}

/// Constructors.
impl Node {
    pub fn new(kind: NodeKind) -> Self {
        Self { kind, ..Self::default() }
    }

    /// A node that draws nothing (spacer or block-only decoration).
    pub fn empty() -> Self {
        Self::default()
    }

    /// A node drawn by the component registered under `component`.
    pub fn leaf(component: impl Into<Name>) -> Self {
        Self::new(NodeKind::Leaf(component.into()))
    }

    pub fn split(axis: Axis, children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
        Self::new(NodeKind::Split {
            axis,
            justify: Justify::default(),
            spacing: 0.0,
            children: collect(children),
        })
    }

    /// Children side by side (a horizontal split).
    pub fn row(children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
        Self::split(Axis::Horizontal, children)
    }

    /// Children top to bottom (a vertical split).
    pub fn column(children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
        Self::split(Axis::Vertical, children)
    }

    pub fn stack(children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
        Self::new(NodeKind::Stack(collect(children)))
    }

    pub fn grid(
        columns: impl IntoIterator<Item = Extent>,
        rows: impl IntoIterator<Item = Extent>,
        children: impl IntoIterator<Item = impl Into<Node>>,
    ) -> Self {
        Self::new(NodeKind::Grid {
            columns: columns.into_iter().collect(),
            rows: rows.into_iter().collect(),
            column_gap: 0.0,
            row_gap: 0.0,
            children: collect(children),
        })
    }

    pub fn flow(children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
        Self::new(NodeKind::Flow { column_gap: 6.0, row_gap: 6.0, children: collect(children) })
    }

    pub fn custom(
        algorithm: impl Into<Name>,
        children: impl IntoIterator<Item = impl Into<Node>>,
    ) -> Self {
        Self::new(NodeKind::Custom { algorithm: algorithm.into(), children: collect(children) })
    }
}

/// Chainable setters.
impl Node {
    pub fn id(mut self, id: impl Into<Name>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn width(mut self, width: Extent) -> Self {
        self.width = width;
        self
    }

    pub fn height(mut self, height: Extent) -> Self {
        self.height = height;
        self
    }

    pub fn size(self, width: Extent, height: Extent) -> Self {
        self.width(width).height(height)
    }

    pub fn align(mut self, align: Anchor) -> Self {
        self.align = align;
        self
    }

    pub fn offset(mut self, x: f32, y: f32) -> Self {
        self.offset = (x, y);
        self
    }

    pub fn margin(mut self, margin: Insets) -> Self {
        self.margin = margin;
        self
    }

    pub fn block(mut self, block: BlockSpec) -> Self {
        self.block = Some(block);
        self
    }

    /// Shorthand for a bordered block with a title.
    pub fn titled(self, title: impl Into<String>) -> Self {
        self.block(BlockSpec::titled(title))
    }

    pub fn z(mut self, z: i16) -> Self {
        self.z = z;
        self
    }

    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn hidden(self) -> Self {
        self.visible(false)
    }

    pub fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }

    pub fn scroll(mut self, scroll: ScrollMode) -> Self {
        self.scroll = scroll;
        self
    }

    pub fn when(mut self, condition: Condition) -> Self {
        self.when = Some(condition);
        self
    }

    pub fn param(mut self, key: impl Into<Name>, value: impl Into<Value>) -> Self {
        self.params.set(key, value);
        self
    }

    /// Append a child (no effect on leaves and empty nodes).
    pub fn child(mut self, child: impl Into<Node>) -> Self {
        if let Some(children) = self.kind.children_mut() {
            children.push(child.into());
        }
        self
    }

    /// Leftover-space distribution of a `Split` (no effect on other kinds).
    pub fn justify(mut self, value: Justify) -> Self {
        if let NodeKind::Split { justify, .. } = &mut self.kind {
            *justify = value;
        }
        self
    }

    /// Gap between the children of a `Split`; negative overlaps (no effect on other kinds).
    pub fn spacing(mut self, value: f32) -> Self {
        if let NodeKind::Split { spacing, .. } = &mut self.kind {
            *spacing = value;
        }
        self
    }

    /// Gaps of a `Grid` or `Flow` (no effect on other kinds).
    pub fn gap(mut self, column: f32, row: f32) -> Self {
        if let NodeKind::Grid { column_gap, row_gap, .. }
        | NodeKind::Flow { column_gap, row_gap, .. } = &mut self.kind
        {
            *column_gap = column;
            *row_gap = row;
        }
        self
    }

    /// Place this node in a specific `Grid` cell (zero-based).
    pub fn cell(self, row: u16, col: u16) -> Self {
        self.param("row", row).param("col", col)
    }

    /// Make this node span several `Grid` cells.
    pub fn span(self, rows: u16, cols: u16) -> Self {
        self.param("row_span", rows).param("col_span", cols)
    }
}

/// Queries and tree editing.
impl Node {
    pub fn children(&self) -> &[Node] {
        self.kind.children()
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<Node>> {
        self.kind.children_mut()
    }

    /// The component drawn by this node, if it is a leaf.
    pub fn component(&self) -> Option<Name> {
        match self.kind {
            NodeKind::Leaf(name) => Some(name),
            _ => None,
        }
    }

    /// Whether `name` names this node (its `id`, or the component of a leaf).
    pub fn is(&self, name: Name) -> bool {
        self.id == Some(name) || self.component() == Some(name)
    }

    /// Visible, and its condition (if any) matches the size of the area the parent divides.
    pub fn is_active(&self, parent_size: Vec2) -> bool {
        self.visible && self.when.is_none_or(|condition| condition.matches(parent_size))
    }

    /// First node in this subtree (pre-order, including `self`) named `name`.
    pub fn find(&self, name: Name) -> Option<&Node> {
        if self.is(name) {
            return Some(self);
        }
        self.children().iter().find_map(|child| child.find(name))
    }

    pub fn find_mut(&mut self, name: Name) -> Option<&mut Node> {
        if self.is(name) {
            return Some(self);
        }
        self.children_mut()?.iter_mut().find_map(|child| child.find_mut(name))
    }

    /// Remove the first descendant named `name` and return it.
    pub fn remove(&mut self, name: Name) -> Option<Node> {
        let children = self.children_mut()?;
        if let Some(index) = children.iter().position(|child| child.is(name)) {
            return Some(children.remove(index));
        }
        children.iter_mut().find_map(|child| child.remove(name))
    }

    /// Call `f(node, depth)` for every node in pre-order.
    pub fn walk(&self, f: &mut impl FnMut(&Node, usize)) {
        fn go(node: &Node, depth: usize, f: &mut impl FnMut(&Node, usize)) {
            f(node, depth);
            for child in node.children() {
                go(child, depth + 1, f);
            }
        }
        go(self, 0, f);
    }

    /// Number of nodes in this subtree, including `self`.
    pub fn count(&self) -> usize {
        1 + self.children().iter().map(Node::count).sum::<usize>()
    }

    /// Every component referenced in this subtree, in pre-order.
    pub fn components(&self) -> Vec<Name> {
        let mut out = Vec::new();
        self.walk(&mut |node, _| out.extend(node.component()));
        out
    }

    /// Append every node of this subtree in pre-order (hidden ones included). The index of a
    /// node in this list is the `node` field of its [`Placed`](super::Placed) entry.
    pub fn flatten<'a>(&'a self, out: &mut Vec<&'a Node>) {
        out.push(self);
        for child in self.children() {
            child.flatten(out);
        }
    }

    /// Points taken by margin and block: `(horizontal, vertical)`.
    pub fn insets(&self, metrics: &Metrics) -> Vec2 {
        let block = self.block.as_ref().map_or(Vec2::ZERO, |block| block.insets(metrics));
        block + self.margin.total()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builders_and_queries() {
        let mut tree = Node::row([
            Node::leaf("a").width(Extent::Length(10.0)),
            Node::column(["b", "c"]).id("right"),
        ]);
        assert_eq!(tree.count(), 5);
        assert_eq!(tree.components(), [Name::new("a"), Name::new("b"), Name::new("c")]);
        assert!(tree.find(Name::new("right")).is_some());
        assert!(tree.remove(Name::new("c")).is_some());
        assert_eq!(tree.components().len(), 2);
        tree.find_mut(Name::new("a")).unwrap().visible = false;
        assert!(!tree.find(Name::new("a")).unwrap().is_active(vec2(10.0, 10.0)));
    }

    #[test]
    fn anchors() {
        let area = Rect::from_min_size(pos2(10.0, 10.0), vec2(20.0, 10.0));
        let size = vec2(4.0, 2.0);
        assert_eq!(Anchor::TopLeft.place(area, size).min, pos2(10.0, 10.0));
        assert_eq!(Anchor::Center.place(area, size).min, pos2(18.0, 14.0));
        assert_eq!(Anchor::BottomRight.place(area, size).max, pos2(30.0, 20.0));
        assert_eq!(Anchor::Center.place(area, vec2(99.0, 99.0)), area);
    }

    #[test]
    fn extents_resolve_within_the_available_space() {
        assert_eq!(Extent::Length(50.0).resolve(30.0, || None), 30.0);
        assert_eq!(Extent::Percent(50.0).resolve(200.0, || None), 100.0);
        assert_eq!(Extent::Ratio(1, 4).resolve(200.0, || None), 50.0);
        assert_eq!(Extent::Auto.resolve(200.0, || Some(42.0)), 42.0);
        assert_eq!(Extent::Fit { min: 10.0, max: 20.0 }.resolve(200.0, || Some(42.0)), 20.0);
        assert_eq!(Extent::Fit { min: 10.0, max: 20.0 }.resolve(200.0, || Some(f32::NAN)), 10.0);
    }

    #[test]
    fn conditions() {
        let narrow = Condition::ALWAYS.max_width(400.0);
        assert!(narrow.matches(vec2(400.0, 5.0)));
        assert!(!narrow.matches(vec2(401.0, 5.0)));
    }
}
