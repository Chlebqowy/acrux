//! Layout engines: [`LayoutEngine`] (a whole algorithm), [`Solver`] (the default engine, a
//! registry of per-container [`Arrange`] algorithms) and the [`Sizer`] that measures leaves.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt;

use egui::{Id, Rect, Vec2, vec2};
use serde::{Deserialize, Serialize};

use super::arrange;
use super::block::Metrics;
use super::node::{Extent, Node, clamp};
use super::resolved::{Placed, ResolvedLayout};
use crate::error::{AppError, ErrorKind, Result};
use crate::name::Name;

/// Which size a measurement asks for, given the size on the other axis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Measure {
    Width { height: f32 },
    Height { width: f32 },
}

impl Measure {
    /// The known size on the other axis.
    pub const fn cross(self) -> f32 {
        match self {
            Measure::Width { height } => height,
            Measure::Height { width } => width,
        }
    }

    pub const fn with_cross(self, cross: f32) -> Self {
        match self {
            Measure::Width { .. } => Measure::Width { height: cross },
            Measure::Height { .. } => Measure::Height { width: cross },
        }
    }

    pub const fn is_width(self) -> bool {
        matches!(self, Measure::Width { .. })
    }

    /// The component of `size` this request asks for.
    pub fn of(self, size: Vec2) -> f32 {
        if self.is_width() { size.x } else { size.y }
    }

    /// The same request for the area inside `insets` (`(horizontal, vertical)`).
    pub fn inside(self, insets: Vec2) -> Self {
        match self {
            Measure::Width { height } => Measure::Width { height: (height - insets.y).max(0.0) },
            Measure::Height { width } => Measure::Height { width: (width - insets.x).max(0.0) },
        }
    }
}

/// Measures leaves for content-sized extents (`Auto`, `Fit`, and containers measuring their
/// children). The app's sizer asks the component, then falls back to the size the content had
/// when it was last drawn.
pub trait Sizer {
    /// Content size of the leaf `node` (block and margin excluded) along `request`'s axis.
    /// `key` identifies this placement (see [`node_key`]). `Ok(None)` means "unknown"; the
    /// layout then treats `Auto` like `Fill(1.0)`.
    fn measure(&self, node: &Node, key: Id, request: Measure) -> Result<Option<f32>>;
}

/// A [`Sizer`] that knows nothing: every `Auto` behaves like `Fill(1.0)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct NoSizer;

impl Sizer for NoSizer {
    fn measure(&self, _node: &Node, _key: Id, _request: Measure) -> Result<Option<f32>> {
        Ok(None)
    }
}

/// A [`Sizer`] from a closure (handy in tests and for engines that measure on their own).
pub struct FnSizer<F>(pub F);

impl<F: Fn(&Node, Id, Measure) -> Result<Option<f32>>> Sizer for FnSizer<F> {
    fn measure(&self, node: &Node, key: Id, request: Measure) -> Result<Option<f32>> {
        (self.0)(node, key, request)
    }
}

/// What a [`LayoutEngine`] gets besides the tree and the area.
pub struct LayoutInput<'a> {
    pub sizer: &'a dyn Sizer,
    pub metrics: &'a Metrics,
}

/// A complete layout algorithm. The default is [`Solver`]; replace it with
/// `App::with_engine` to lay out the tree in an entirely different way.
pub trait LayoutEngine {
    /// Solve `root` for `area`. `out` has already been [`reset`](ResolvedLayout::reset) to
    /// `area`; append every visible node to `out.items` in tree order (parents first) and put
    /// non-fatal problems in `out.errors`. Return `Err` only if nothing could be laid out.
    fn solve(
        &mut self,
        root: &Node,
        area: Rect,
        input: &LayoutInput<'_>,
        out: &mut ResolvedLayout,
    ) -> Result<()>;
}

/// One container algorithm for the default [`Solver`].
pub trait Arrange {
    /// Give each of `children` (the active children of `node`, in order) a rect inside `area`
    /// (the container's content area). Push exactly one rect per child; push
    /// [`Rect::NOTHING`] (or any rect with negative size) to hide a child.
    ///
    /// The rect is the child's final cell. Call [`LayoutCx::fit`] if the child's own
    /// `width`/`height`/`align` should apply inside it.
    fn arrange(
        &self,
        node: &Node,
        children: &[&Node],
        area: Rect,
        cx: &LayoutCx<'_>,
        out: &mut Vec<Rect>,
    ) -> Result<()>;

    /// Content size of the container, used when the container itself is `Auto`/`Fit` or
    /// scrolls. `None` (the default) means "no preference".
    fn measure(
        &self,
        node: &Node,
        children: &[&Node],
        request: Measure,
        cx: &LayoutCx<'_>,
    ) -> Option<f32> {
        let _ = (node, children, request, cx);
        None
    }
}

impl<F> Arrange for F
where
    F: Fn(&Node, &[&Node], Rect, &LayoutCx<'_>, &mut Vec<Rect>) -> Result<()>,
{
    fn arrange(
        &self,
        node: &Node,
        children: &[&Node],
        area: Rect,
        cx: &LayoutCx<'_>,
        out: &mut Vec<Rect>,
    ) -> Result<()> {
        self(node, children, area, cx, out)
    }
}

/// Which axes [`LayoutCx::fit`] sizes from the node's own `width`/`height`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum FitAxes {
    #[default]
    Both,
    Width,
    Height,
    Neither,
}

/// The key of the (virtual) parent of the root node.
const ROOT_KEY: &str = "layout root";

/// Stable identity of `child`, the `index`-th child of the node keyed `parent`: global for
/// nodes with an `id`, otherwise the parent's key plus the component name (leaves) or the
/// child index. Two copies of one component under the same parent need distinct `id`s.
pub fn node_key(parent: Id, index: usize, child: &Node) -> Id {
    match (child.id, child.component()) {
        (Some(id), _) => Id::NULL.with(("node", id)),
        (None, Some(component)) => parent.with(component),
        (None, None) => parent.with(index),
    }
}

/// The key of every node of `root` in pre-order (the order of [`Node::flatten`]).
pub fn node_keys(root: &Node) -> Vec<Id> {
    fn go(node: &Node, key: Id, out: &mut Vec<Id>) {
        out.push(key);
        for (index, child) in node.children().iter().enumerate() {
            go(child, node_key(key, index, child), out);
        }
    }
    let mut out = Vec::with_capacity(root.count());
    go(root, node_key(Id::NULL.with(ROOT_KEY), 0, root), &mut out);
    out
}

/// Context handed to [`Arrange`] implementations: measuring and sizing helpers.
pub struct LayoutCx<'a> {
    solver: &'a Solver,
    input: &'a LayoutInput<'a>,
    /// Node address → (pre-order index, key), for every node of the tree being solved.
    nodes: HashMap<usize, (u32, Id)>,
    memo: RefCell<HashMap<(u32, bool, u32), Option<f32>>>,
    errors: RefCell<Vec<AppError>>,
}

fn address(node: &Node) -> usize {
    std::ptr::from_ref(node) as usize
}

impl<'a> LayoutCx<'a> {
    pub fn new(solver: &'a Solver, root: &Node, input: &'a LayoutInput<'a>) -> Self {
        fn go(node: &Node, key: Id, next: &mut u32, nodes: &mut HashMap<usize, (u32, Id)>) {
            nodes.insert(address(node), (*next, key));
            *next += 1;
            for (index, child) in node.children().iter().enumerate() {
                go(child, node_key(key, index, child), next, nodes);
            }
        }
        let mut nodes = HashMap::with_capacity(root.count());
        go(root, node_key(Id::NULL.with(ROOT_KEY), 0, root), &mut 0, &mut nodes);
        Self { solver, input, nodes, memo: RefCell::default(), errors: RefCell::default() }
    }

    pub fn metrics(&self) -> &Metrics {
        self.input.metrics
    }

    /// Pre-order index of `node`, if it belongs to the tree being solved.
    pub fn index(&self, node: &Node) -> Option<u32> {
        self.nodes.get(&address(node)).map(|&(index, _)| index)
    }

    /// The key of `node` (see [`node_key`]); `Id::NULL` for nodes outside the tree.
    pub fn key(&self, node: &Node) -> Id {
        self.nodes.get(&address(node)).map_or(Id::NULL, |&(_, key)| key)
    }

    /// Content size of `node` along the requested axis, including its block and margin.
    /// Leaves ask the [`Sizer`]; containers ask their algorithm. Results are cached for the
    /// rest of the pass.
    pub fn measure(&self, node: &Node, request: Measure) -> Option<f32> {
        let memo_key =
            self.index(node).map(|index| (index, request.is_width(), request.cross().to_bits()));
        if let Some(cached) = memo_key.and_then(|key| self.memo.borrow().get(&key).copied()) {
            return cached;
        }
        let insets = node.insets(self.metrics());
        let inner = request.inside(insets);
        let content = match node.component() {
            Some(component) => match self.input.sizer.measure(node, self.key(node), inner) {
                Ok(size) => size.filter(|size| size.is_finite()),
                Err(error) => {
                    self.report(error.origin(component));
                    None
                }
            },
            None if node.children().is_empty() => Some(0.0),
            None => self.solver.measure_container(node, inner, self),
        };
        let size = content.map(|size| size.max(0.0) + request.of(insets));
        if let Some(key) = memo_key {
            self.memo.borrow_mut().insert(key, size);
        }
        size
    }

    /// The node's own preference along the requested axis: `Length`/`Min` give their value,
    /// `Auto`/`Fit` measure the content, the relative extents have none.
    pub fn preferred(&self, node: &Node, request: Measure) -> Option<f32> {
        match axis_extent(node, request) {
            Extent::Length(n) | Extent::Min(n) => Some(n),
            Extent::Auto => self.measure(node, request),
            Extent::Fit { min, max } => {
                Some(clamp(self.measure(node, request).unwrap_or(min), min, max))
            }
            Extent::Fill(_) | Extent::Percent(_) | Extent::Ratio(..) | Extent::Max(_) => None,
        }
    }

    /// The size the node would like if space were unlimited: its preference, or else its
    /// content (0 when unknown). Containers sum or max these to measure themselves.
    pub fn natural(&self, node: &Node, request: Measure) -> f32 {
        match axis_extent(node, request) {
            Extent::Length(n) => n,
            Extent::Min(n) => self.measure(node, request).map_or(n, |size| size.max(n)),
            Extent::Max(n) => self.measure(node, request).map_or(n, |size| size.min(n)),
            _ => {
                self.preferred(node, request).or_else(|| self.measure(node, request)).unwrap_or(0.0)
            }
        }
    }

    /// Resolve `extent` to a concrete size given `available` points (never more than
    /// `available`). `request` is used when the extent needs measuring.
    pub fn resolve(&self, node: &Node, extent: Extent, available: f32, request: Measure) -> f32 {
        extent.resolve(available, || self.measure(node, request))
    }

    /// The node's box inside `cell`: sizes the chosen axes from the node's `width`/`height`,
    /// keeps the others as large as the cell, and positions it with the node's `align`.
    pub fn fit(&self, node: &Node, cell: Rect, axes: FitAxes) -> Rect {
        let fit_width = matches!(axes, FitAxes::Both | FitAxes::Width);
        let fit_height = matches!(axes, FitAxes::Both | FitAxes::Height);
        let width = if fit_width {
            self.resolve(node, node.width, cell.width(), Measure::Width { height: cell.height() })
        } else {
            cell.width()
        };
        let height = if fit_height {
            self.resolve(node, node.height, cell.height(), Measure::Height { width })
        } else {
            cell.height()
        };
        node.align.place(cell, vec2(width, height))
    }

    /// Record a non-fatal problem; it ends up in the app's error log.
    pub fn report(&self, error: AppError) {
        self.errors.borrow_mut().push(error.origin("layout"));
    }

    fn take_errors(&self) -> Vec<AppError> {
        self.errors.take()
    }
}

/// The extent of `node` on the axis `request` asks for.
pub fn axis_extent(node: &Node, request: Measure) -> Extent {
    if request.is_width() { node.width } else { node.height }
}

/// The default [`LayoutEngine`]: walks the tree and arranges each container with the
/// algorithm named by its kind (see [`NodeKind::algorithm`](super::NodeKind::algorithm)).
/// Register algorithms for `NodeKind::Custom` nodes, or under a built-in name to replace it.
#[derive(Default)]
pub struct Solver {
    algorithms: BTreeMap<Name, Box<dyn Arrange>>,
}

impl fmt::Debug for Solver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Solver").field("algorithms", &self.algorithms.keys()).finish()
    }
}

impl Solver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        name: impl Into<Name>,
        algorithm: impl Arrange + 'static,
    ) -> &mut Self {
        self.algorithms.insert(name.into(), Box::new(algorithm));
        self
    }

    pub fn with(mut self, name: impl Into<Name>, algorithm: impl Arrange + 'static) -> Self {
        self.register(name, algorithm);
        self
    }

    pub fn unregister(&mut self, name: &str) -> Option<Box<dyn Arrange>> {
        self.algorithms.remove(name)
    }

    pub fn is_registered(&self, name: &str) -> bool {
        self.algorithms.contains_key(name)
    }

    #[allow(clippy::too_many_arguments)]
    fn place(
        &self,
        node: &Node,
        cell: Rect,
        parent: Option<u32>,
        scroller: Option<u32>,
        clip: Rect,
        z: i32,
        depth: u16,
        cx: &LayoutCx<'_>,
        out: &mut ResolvedLayout,
    ) {
        let (index, key) = cx.nodes.get(&address(node)).copied().unwrap_or((u32::MAX, Id::NULL));
        let (dx, dy) = node.offset;
        let area = node.margin.shrink(cell.translate(vec2(dx, dy)));
        let inner = node.block.as_ref().map_or(area, |block| block.content(area, cx.metrics()));
        let z = z.saturating_add(i32::from(node.z));
        let clip = area.intersect(clip);
        let me = out.items.len();
        out.items.push(Placed {
            node: index,
            key,
            id: node.id,
            component: node.component(),
            area,
            inner,
            content: inner,
            clip,
            scroll: node.scroll,
            z,
            depth,
            parent,
            scroller,
            descendants: 0,
        });

        let children: Vec<&Node> =
            node.children().iter().filter(|child| child.is_active(inner.size())).collect();
        if !children.is_empty() {
            let scrolls = node.scroll.any();
            let content = if scrolls { self.scroll_content(node, inner, cx) } else { inner };
            out.items[me].content = content;
            let (child_clip, child_scroller) =
                if scrolls { (content, Some(me as u32)) } else { (clip, scroller) };
            let mut rects = Vec::with_capacity(children.len());
            self.arrange(node, &children, content, cx, &mut rects);
            for (child, rect) in children.iter().zip(rects) {
                if rect.width() >= 0.0 && rect.height() >= 0.0 {
                    let parent = Some(me as u32);
                    self.place(
                        child,
                        rect,
                        parent,
                        child_scroller,
                        child_clip,
                        z,
                        depth + 1,
                        cx,
                        out,
                    );
                }
            }
        }
        out.items[me].descendants = (out.items.len() - me - 1) as u32;
    }

    /// The full content area of a scrolling container: `inner`, grown along the scroll axes to
    /// the measured size of its children.
    fn scroll_content(&self, node: &Node, inner: Rect, cx: &LayoutCx<'_>) -> Rect {
        let mut size = inner.size();
        if node.scroll.horizontal() {
            let width = self.measure_container(node, Measure::Width { height: size.y }, cx);
            size.x = size.x.max(width.unwrap_or(0.0));
        }
        if node.scroll.vertical() {
            let height = self.measure_container(node, Measure::Height { width: size.x }, cx);
            size.y = size.y.max(height.unwrap_or(0.0));
        }
        Rect::from_min_size(inner.min, size)
    }

    fn arrange(
        &self,
        node: &Node,
        children: &[&Node],
        area: Rect,
        cx: &LayoutCx<'_>,
        out: &mut Vec<Rect>,
    ) {
        let Some(name) = node.kind.algorithm() else { return };
        let result = match self.algorithms.get(&name) {
            Some(algorithm) => algorithm.arrange(node, children, area, cx, out),
            None => match name.as_str() {
                "split" => arrange::split(node, children, area, cx, out),
                "stack" => arrange::stack(node, children, area, cx, out),
                "grid" => arrange::grid(node, children, area, cx, out),
                "flow" => arrange::flow(node, children, area, cx, out),
                _ => Err(AppError::new(
                    ErrorKind::Config,
                    format!("unknown layout algorithm {name:?}; drawing the children stacked"),
                )),
            },
        };
        if let Err(error) = result {
            cx.report(error.origin(name));
            out.clear();
            let _ = arrange::stack(node, children, area, cx, out);
        }
        if out.len() != children.len() {
            cx.report(AppError::new(
                ErrorKind::Other,
                format!(
                    "algorithm {name:?} returned {} rects for {} children",
                    out.len(),
                    children.len()
                ),
            ));
            out.resize(children.len(), Rect::NOTHING);
        }
    }

    /// Content size of a container (block and margin excluded) via its algorithm.
    pub fn measure_container(
        &self,
        node: &Node,
        request: Measure,
        cx: &LayoutCx<'_>,
    ) -> Option<f32> {
        let name = node.kind.algorithm()?;
        // Only the cross axis of the area is known while measuring; check conditions on it.
        let active = |child: &&Node| {
            child.visible
                && child.when.is_none_or(|when| match request {
                    Measure::Width { height } => when.matches_height(height),
                    Measure::Height { width } => when.matches_width(width),
                })
        };
        let children: Vec<&Node> = node.children().iter().filter(active).collect();
        match self.algorithms.get(&name) {
            Some(algorithm) => algorithm.measure(node, &children, request, cx),
            None => match name.as_str() {
                "split" => arrange::measure_split(node, &children, request, cx),
                "stack" => arrange::measure_stack(node, &children, request, cx),
                "grid" => arrange::measure_grid(node, &children, request, cx),
                "flow" => arrange::measure_flow(node, &children, request, cx),
                _ => None,
            },
        }
    }
}

impl LayoutEngine for Solver {
    fn solve(
        &mut self,
        root: &Node,
        area: Rect,
        input: &LayoutInput<'_>,
        out: &mut ResolvedLayout,
    ) -> Result<()> {
        let cx = LayoutCx::new(self, root, input);
        if root.is_active(area.size()) {
            self.place(root, area, None, None, area, 0, 0, &cx, out);
        }
        out.errors.append(&mut cx.take_errors());
        Ok(())
    }
}
