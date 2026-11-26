//! [`ResolvedLayout`]: the output of a layout pass, a flat list of placed nodes.

use std::ops::Range;

use egui::{Id, Pos2, Rect};
use serde::{Deserialize, Serialize};

use super::node::ScrollMode;
use crate::error::AppError;
use crate::name::Name;

/// One visible node with its final geometry (screen coordinates, before scrolling).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    /// Index of the node in the tree's pre-order (see [`Node::flatten`](super::Node::flatten)).
    pub node: u32,
    /// Stable identity across frames (see [`node_key`](super::node_key)). Used for scroll
    /// state, measured sizes and as the egui id salt of the node's `Ui`.
    pub key: Id,
    /// The node's `id`, if it has one.
    pub id: Option<Name>,
    /// The component drawn here (leaves only).
    pub component: Option<Name>,
    /// The node's box, block included (margin excluded).
    pub area: Rect,
    /// The content area inside the block (equal to `area` without a block).
    pub inner: Rect,
    /// Where the children were laid out: `inner`, or the full scrollable content of a
    /// scrolling container (larger than `inner`).
    pub content: Rect,
    /// The part of `area` inside every ancestor (before scrolling).
    pub clip: Rect,
    pub scroll: ScrollMode,
    /// Effective z: the sum of `z` along the path from the root.
    pub z: i32,
    pub depth: u16,
    /// Index of the parent in [`ResolvedLayout::items`].
    pub parent: Option<u32>,
    /// Index of the nearest scrolling container above this item.
    pub scroller: Option<u32>,
    /// Number of visible descendants. They follow this entry contiguously in `items`.
    pub descendants: u32,
}

impl Placed {
    /// Whether this is a scrolling container (scrolling leaves don't move their children).
    pub fn scrolls_children(&self) -> bool {
        self.scroll.any() && self.component.is_none()
    }
}

/// A node as it was actually drawn: its item index and its visible rect on screen (after
/// scrolling and clipping). Renderers record these in draw order.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Drawn {
    pub index: usize,
    pub rect: Rect,
}

/// Every visible node in tree order (parents before children), plus non-fatal layout errors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResolvedLayout {
    /// The area the layout was solved for.
    pub area: Rect,
    pub items: Vec<Placed>,
    /// Problems found while solving (unknown algorithm, failing `measure`, ...). The app moves
    /// them into its error log.
    pub errors: Vec<AppError>,
}

// Written out because egui 0.37's `Rect` has no `Default`.
impl Default for ResolvedLayout {
    fn default() -> Self {
        Self { area: Rect::NOTHING, items: Vec::new(), errors: Vec::new() }
    }
}

impl ResolvedLayout {
    /// Empty it for a new pass over `area`, keeping the allocations.
    pub fn reset(&mut self, area: Rect) {
        self.area = area;
        self.items.clear();
        self.errors.clear();
    }

    pub fn get(&self, index: usize) -> Option<&Placed> {
        self.items.get(index)
    }

    /// The first item whose `id` or component is `name`.
    pub fn find(&self, name: Name) -> Option<&Placed> {
        self.items.iter().find(|item| item.id == Some(name) || item.component == Some(name))
    }

    /// Where `component` is drawn (the first time, if it appears several times).
    pub fn component(&self, component: Name) -> Option<&Placed> {
        self.items.iter().find(|item| item.component == Some(component))
    }

    /// Every visible component, in tree order.
    pub fn components(&self) -> impl Iterator<Item = Name> + '_ {
        self.items.iter().filter_map(|item| item.component)
    }

    /// Item indices of `index` and all its descendants.
    pub fn subtree(&self, index: usize) -> Range<usize> {
        let end = self.items.get(index).map_or(index, |item| index + 1 + item.descendants as usize);
        index..end.min(self.items.len())
    }

    /// Item indices of the direct children of `index`.
    pub fn children(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let range = self.subtree(index);
        range.skip(1).filter(move |&child| self.items[child].parent == Some(index as u32))
    }

    /// Whether `component` is drawn at `index` or anywhere inside it.
    pub fn contains_component(&self, index: usize, component: Name) -> bool {
        self.subtree(index).any(|i| self.items[i].component == Some(component))
    }

    /// The topmost drawn item at `position` that draws a component.
    pub fn hit(&self, position: Pos2, drawn: &[Drawn]) -> Option<&Placed> {
        drawn
            .iter()
            .rev()
            .filter(|entry| entry.rect.contains(position))
            .filter_map(|entry| self.items.get(entry.index))
            .find(|item| item.component.is_some())
    }
}
