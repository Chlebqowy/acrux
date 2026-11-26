//! Draw order: which placed nodes are painted, and in what sequence (later = on top).

use serde::{Deserialize, Serialize};

use crate::layout::ResolvedLayout;
use crate::name::Name;

/// Decides the painting sequence. Closures `FnMut(&ResolvedLayout, Option<Name>, &mut Vec<usize>)`
/// implement it too.
pub trait DrawOrder {
    /// Fill `out` (it arrives non-empty from the previous frame; clear it) with indices into
    /// `layout.items`, back to front. Indices may be left out (not drawn); don't repeat a leaf
    /// (its widgets would be created twice and egui reports id clashes).
    fn order(&mut self, layout: &ResolvedLayout, focus: Option<Name>, out: &mut Vec<usize>);
}

impl<F> DrawOrder for F
where
    F: FnMut(&ResolvedLayout, Option<Name>, &mut Vec<usize>),
{
    fn order(&mut self, layout: &ResolvedLayout, focus: Option<Name>, out: &mut Vec<usize>) {
        self(layout, focus, out);
    }
}

/// Built-in orders, selectable from config.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Order {
    /// Tree order: parents before children, siblings in declaration order.
    Tree,
    /// By effective `z` (stable: equal z keeps tree order).
    #[default]
    ZIndex,
    /// Like `ZIndex`, then the focused component (and anything inside it) last.
    FocusLast,
}

impl DrawOrder for Order {
    fn order(&mut self, layout: &ResolvedLayout, focus: Option<Name>, out: &mut Vec<usize>) {
        out.clear();
        out.extend(0..layout.items.len());
        if *self == Order::Tree {
            return;
        }
        out.sort_by_key(|&index| layout.items[index].z);
        if *self == Order::FocusLast {
            let focused =
                focus.and_then(|id| layout.items.iter().position(|p| p.component == Some(id)));
            if let Some(index) = focused {
                let subtree = layout.subtree(index);
                out.sort_by_key(|index| subtree.contains(index));
            }
        }
    }
}
