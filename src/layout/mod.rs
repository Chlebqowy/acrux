//! The layout system: a tree of [`Node`]s solved into a flat [`ResolvedLayout`] every frame.
//!
//! # Box model
//!
//! ```text
//! cell (from the parent's algorithm)
//!  └ shifted by `offset`
//!     └ minus `margin`  = area   (the box; the block's fill and border cover it)
//!        └ minus block padding and title row = inner  (the component draws here)
//! ```
//!
//! * Containers ([`NodeKind::Split`], `Stack`, `Grid`, `Flow`, `Custom`) divide their `inner`
//!   area among their *active* children (visible, and `when` matches the size of `inner`).
//! * Sizes are [`Extent`]s in points. `Auto`/`Fit` are content-sized: a leaf asks its
//!   component's `measure`, or else uses the size its content had when last drawn (see
//!   [`sizes`]); a container measures its children with its algorithm.
//! * `z` adds up along the path; the draw order (see `render::order`) decides what is painted
//!   on top, and what is painted later also gets the clicks.
//! * `scroll` makes a leaf's component scrollable, or lays a container's children out at
//!   their full size inside a scroll area.
//! * Every node has a stable key ([`node_key`]): scroll state, measured sizes and egui widget
//!   ids hang off it.
//!
//! # Changing the algorithm
//!
//! * Per container: register an [`Arrange`] with [`Solver::register`] and use
//!   `NodeKind::Custom { algorithm, .. }`, or register under `split`/`stack`/`grid`/`flow`
//!   to replace a built-in.
//! * Entirely: implement [`LayoutEngine`] and pass it to `App::with_engine`.

pub mod arrange;
pub mod block;
pub mod engine;
pub mod node;
pub mod resolved;
pub mod sizes;

pub use arrange::{Cell, Item, distribute};
pub use block::{BlockSpec, Metrics};
pub use engine::{
    Arrange, FitAxes, FnSizer, LayoutCx, LayoutEngine, LayoutInput, Measure, NoSizer, Sizer,
    Solver, axis_extent, node_key, node_keys,
};
pub use node::{
    Anchor, Axis, Condition, Extent, HAlign, Insets, Justify, Node, NodeKind, ScrollMode,
};
pub use resolved::{Drawn, Placed, ResolvedLayout};
pub use sizes::ContentSizes;
