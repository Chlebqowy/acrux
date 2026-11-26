//! [`ContentSizes`]: what content measured when it was last drawn, for content-sized extents
//! of components that don't implement `Component::measure`.
//!
//! The cycle, all inside one egui frame: the layout asks the sizer for a leaf's size → the
//! sizer answers from this cache and notes the request → the renderer draws the leaf (an
//! invisible sizing pass the first time) and records the size its content used → if that
//! changed, the app calls `request_discard`, and egui runs the frame again with the new size
//! before anything is shown.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::{Id, Vec2};

/// Differences below this many points don't count as a change (prevents endless re-layouts
/// from rounding).
pub const TOLERANCE: f32 = 0.5;

#[derive(Debug, Clone, Default)]
pub struct ContentSizes {
    sizes: HashMap<Id, Vec2>,
    /// Keys the layout asked about in the current pass: `[width, height]`.
    wanted: RefCell<HashMap<Id, [bool; 2]>>,
    changed: bool,
}

impl ContentSizes {
    pub fn new() -> Self {
        Self::default()
    }

    /// The last recorded content size of `key`.
    pub fn get(&self, key: Id) -> Option<Vec2> {
        self.sizes.get(&key).copied()
    }

    /// Note that the layout needs the width (`width == true`) or height of `key`.
    pub fn want(&self, key: Id, width: bool) {
        let mut wanted = self.wanted.borrow_mut();
        let axes = wanted.entry(key).or_default();
        axes[usize::from(!width)] = true;
    }

    /// Which axes of `key` the layout asked about this pass (`None` = not measured).
    pub fn wanted(&self, key: Id) -> Option<[bool; 2]> {
        self.wanted.borrow().get(&key).copied()
    }

    /// Record what `key`'s content used. Returns whether it changed by more than
    /// [`TOLERANCE`] on a wanted axis.
    pub fn record(&mut self, key: Id, size: Vec2) -> bool {
        let axes = self.wanted(key).unwrap_or([true, true]);
        let changed = match self.sizes.get(&key) {
            None => true,
            Some(old) => {
                (axes[0] && (old.x - size.x).abs() > TOLERANCE)
                    || (axes[1] && (old.y - size.y).abs() > TOLERANCE)
            }
        };
        if changed {
            self.sizes.insert(key, size);
            self.changed = true;
        }
        changed
    }

    /// Forget one entry (it is measured again the next time it is drawn).
    pub fn forget(&mut self, key: Id) {
        self.sizes.remove(&key);
    }

    pub fn clear(&mut self) {
        self.sizes.clear();
    }

    /// Start a layout pass: forget which keys were wanted and whether anything changed.
    pub fn begin_pass(&mut self) {
        self.wanted.get_mut().clear();
        self.changed = false;
    }

    /// Whether any recorded size changed since [`begin_pass`](Self::begin_pass).
    pub fn changed(&self) -> bool {
        self.changed
    }

    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }
}
