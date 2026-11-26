//! [`BlockSpec`]: the optional box (fill, border, title, padding) drawn around a node, and the
//! font [`Metrics`] the layout needs to reserve room for titles.

use std::collections::BTreeMap;

use egui::{Color32, Rect, Vec2, vec2};
use serde::{Deserialize, Serialize};

use super::node::{HAlign, Insets, Node};
use crate::name::Name;
use crate::theme::{StyleSpec, Theme, keys};

/// A box around a node. The theme decides how it looks: the box uses `style`, the title
/// `<style>.title`, and `<style>.focused` is patched over the box while the node's component
/// (or anything inside the node) has focus.
///
/// The border is drawn inside the box, over the padding, so it never changes the layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockSpec {
    pub title: Option<String>,
    pub title_align: HAlign,
    /// Theme key of the box.
    pub style: Name,
    /// Applied over the theme style, for one-off colors (e.g. in config files).
    pub patch: StyleSpec,
    /// Space between the box edge and the content (the title row sits inside it).
    pub padding: Insets,
    pub fill: bool,
    pub border: bool,
}

impl Default for BlockSpec {
    fn default() -> Self {
        Self {
            title: None,
            title_align: HAlign::Left,
            style: keys::BLOCK,
            patch: StyleSpec::default(),
            padding: Insets::all(6.0),
            fill: true,
            border: true,
        }
    }
}

impl BlockSpec {
    /// Bordered and filled, no title.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn titled(title: impl Into<String>) -> Self {
        Self { title: Some(title.into()), ..Self::default() }
    }

    /// Only padding: no fill, no border.
    pub fn plain() -> Self {
        Self { fill: false, border: false, ..Self::default() }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn title_align(mut self, align: HAlign) -> Self {
        self.title_align = align;
        self
    }

    pub fn style(mut self, key: impl Into<Name>) -> Self {
        self.style = key.into();
        self
    }

    pub fn patch(mut self, patch: StyleSpec) -> Self {
        self.patch = patch;
        self
    }

    pub fn padding(mut self, padding: Insets) -> Self {
        self.padding = padding;
        self
    }

    pub fn fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }

    pub fn border(mut self, border: bool) -> Self {
        self.border = border;
        self
    }

    /// Height of the title row plus the gap below it (0 without a title).
    pub fn title_row(&self, metrics: &Metrics) -> f32 {
        if self.title.is_some() {
            metrics.title_height(self.style) + metrics.title_gap
        } else {
            0.0
        }
    }

    /// Points taken by padding and title: `(horizontal, vertical)`.
    pub fn insets(&self, metrics: &Metrics) -> Vec2 {
        self.padding.total() + vec2(0.0, self.title_row(metrics))
    }

    /// The content area inside a box at `outer`.
    pub fn content(&self, outer: Rect, metrics: &Metrics) -> Rect {
        let mut inner = self.padding.shrink(outer);
        inner.min.y = (inner.min.y + self.title_row(metrics)).min(inner.max.y);
        inner
    }

    /// The title row inside a box at `outer`, if there is a title.
    pub fn title_rect(&self, outer: Rect, metrics: &Metrics) -> Option<Rect> {
        self.title.as_ref()?;
        let inner = self.padding.shrink(outer);
        let height = metrics.title_height(self.style).min(inner.height());
        Some(Rect::from_min_size(inner.min, vec2(inner.width(), height)))
    }
}

/// Font measurements the layout needs: the title row height of each block style.
/// The app measures them every frame with [`Metrics::measure`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Metrics {
    pub title_heights: BTreeMap<Name, f32>,
    /// For styles missing from `title_heights`.
    pub default_title_height: f32,
    /// Space between a title row and the content below it.
    pub title_gap: f32,
}

impl Default for Metrics {
    fn default() -> Self {
        Self { title_heights: BTreeMap::new(), default_title_height: 18.0, title_gap: 4.0 }
    }
}

impl Metrics {
    pub fn title_height(&self, style: Name) -> f32 {
        self.title_heights.get(&style).copied().unwrap_or(self.default_title_height)
    }

    /// Measure the title font of the default block style and of every block style used in
    /// `root`.
    pub fn measure(
        root: &Node,
        theme: &Theme,
        style: &egui::Style,
        painter: &egui::Painter,
    ) -> Self {
        let row = |key: Name| {
            let font = theme.get(format!("{key}.title")).font(style);
            painter.layout_no_wrap("Ag".to_owned(), font, Color32::WHITE).size().y
        };
        let mut metrics = Metrics { default_title_height: row(keys::BLOCK), ..Metrics::default() };
        root.walk(&mut |node, _| {
            if let Some(block) = &node.block {
                metrics.title_heights.entry(block.style).or_insert_with(|| row(block.style));
            }
        });
        metrics
    }
}
