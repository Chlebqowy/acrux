//! The built-in container algorithms (`split`, `stack`, `grid`, `flow`), their measuring
//! counterparts, and [`distribute`], the 1-D solver they share. All of them are plain
//! functions, so custom algorithms can reuse them.

use egui::{Rect, vec2};
use serde::{Deserialize, Serialize};

use super::engine::{FitAxes, LayoutCx, Measure};
use super::node::{Axis, Extent, Justify, Node, NodeKind, clamp};
use crate::error::Result;

/// One item along an axis: a split child or a grid track.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Item {
    pub extent: Extent,
    /// Content size for `Auto`/`Fit` (`None` = unknown: grows like `Fill(1.0)`).
    pub measured: Option<f32>,
}

/// Divide `available` points among `items` separated by `spacing` (negative overlaps).
/// Returns `(offset, size)` per item, relative to the start.
///
/// Fixed sizes (`Length`, `Percent`, `Ratio`, measured `Auto`/`Fit`, the base of `Min`/`Max`)
/// come first. Leftover space goes to `Fill` (by weight, and to unknown `Auto`/`Fit`), else to
/// `Min` items, else is placed by `justify`. When space is short, `Max` items shrink first,
/// then everything but `Min`, then `Min`.
pub fn distribute(
    items: &[Item],
    available: f32,
    spacing: f32,
    justify: Justify,
) -> Vec<(f32, f32)> {
    let n = items.len();
    if n == 0 {
        return Vec::new();
    }
    let space = (available.max(0.0) - spacing * (n - 1) as f32).max(0.0);
    let mut size = vec![0.0f32; n];
    let mut weight = vec![0.0f32; n];
    let mut room = vec![f32::INFINITY; n];
    for (i, item) in items.iter().enumerate() {
        match item.extent {
            Extent::Length(v) | Extent::Min(v) | Extent::Max(v) => size[i] = v,
            Extent::Percent(p) => size[i] = space * clamp(p, 0.0, 100.0) / 100.0,
            Extent::Ratio(_, 0) => {}
            Extent::Ratio(a, b) => size[i] = space * a as f32 / b as f32,
            Extent::Fill(w) => weight[i] = w.max(0.0),
            Extent::Auto => match item.measured {
                Some(m) => size[i] = m,
                None => weight[i] = 1.0,
            },
            Extent::Fit { min, max } => match item.measured {
                Some(m) => size[i] = clamp(m, min, max),
                None => {
                    size[i] = min.max(0.0);
                    weight[i] = 1.0;
                    room[i] = (max - min).max(0.0);
                }
            },
        }
        if !size[i].is_finite() || size[i] < 0.0 {
            size[i] = 0.0;
        }
    }

    let used: f32 = size.iter().sum();
    if used > space {
        let is_max = |i: usize| matches!(items[i].extent, Extent::Max(_));
        let is_min = |i: usize| matches!(items[i].extent, Extent::Min(_));
        let mut deficit = used - space;
        deficit = shrink(&mut size, deficit, is_max);
        deficit = shrink(&mut size, deficit, |i| !is_min(i));
        shrink(&mut size, deficit, |_| true);
    } else {
        let leftover = grow(&mut size, &weight, &room, space - used);
        let mins: Vec<usize> =
            (0..n).filter(|&i| matches!(items[i].extent, Extent::Min(_))).collect();
        if leftover > 0.0 && weight.iter().all(|&w| w == 0.0) && !mins.is_empty() {
            for &i in &mins {
                size[i] += leftover / mins.len() as f32;
            }
        }
    }

    let free = (space - size.iter().sum::<f32>()).max(0.0);
    let count = n as f32;
    let (start, extra) = match justify {
        Justify::Start => (0.0, 0.0),
        Justify::End => (free, 0.0),
        Justify::Center => (free / 2.0, 0.0),
        Justify::SpaceBetween if n > 1 => (0.0, free / (count - 1.0)),
        Justify::SpaceBetween => (0.0, 0.0),
        Justify::SpaceAround => (free / count / 2.0, free / count),
        Justify::SpaceEvenly => (free / (count + 1.0), free / (count + 1.0)),
    };
    let mut position = start;
    size.into_iter()
        .map(|size| {
            let placed = (position, size);
            position += size + spacing + extra;
            placed
        })
        .collect()
}

/// Take up to `deficit` from the members, proportionally to their size. Returns what is left.
fn shrink(size: &mut [f32], deficit: f32, member: impl Fn(usize) -> bool) -> f32 {
    let total: f32 = (0..size.len()).filter(|&i| member(i)).map(|i| size[i]).sum();
    if deficit <= 0.0 || total <= 0.0 {
        return deficit.max(0.0);
    }
    let take = deficit.min(total);
    for (i, value) in size.iter_mut().enumerate() {
        if member(i) {
            *value -= *value / total * take;
        }
    }
    deficit - take
}

/// Share `leftover` by `weight`, never giving an item more than its `room`. Returns what is
/// left.
fn grow(size: &mut [f32], weight: &[f32], room: &[f32], mut leftover: f32) -> f32 {
    let mut open: Vec<usize> = (0..size.len()).filter(|&i| weight[i] > 0.0).collect();
    while leftover > 1e-3 && !open.is_empty() {
        let total: f32 = open.iter().map(|&i| weight[i]).sum();
        let full: Vec<usize> =
            open.iter().copied().filter(|&i| leftover * weight[i] / total >= room[i]).collect();
        if full.is_empty() {
            for &i in &open {
                size[i] += leftover * weight[i] / total;
            }
            return 0.0;
        }
        for &i in &full {
            size[i] += room[i];
            leftover -= room[i];
        }
        open.retain(|i| !full.contains(i));
    }
    leftover.max(0.0)
}

fn split_fields(node: &Node) -> (Axis, Justify, f32) {
    match &node.kind {
        NodeKind::Split { axis, justify, spacing, .. } => (*axis, *justify, *spacing),
        _ => (Axis::Vertical, Justify::Start, 0.0),
    }
}

/// Main-axis request for a child of a split whose cross size is `cross`.
fn main_request(axis: Axis, cross: f32) -> Measure {
    match axis {
        Axis::Horizontal => Measure::Width { height: cross },
        Axis::Vertical => Measure::Height { width: cross },
    }
}

fn split_items(axis: Axis, children: &[&Node], cross: f32, cx: &LayoutCx<'_>) -> Vec<Item> {
    let request = main_request(axis, cross);
    children
        .iter()
        .map(|child| {
            let extent = if axis == Axis::Horizontal { child.width } else { child.height };
            let measured = extent.is_content_sized().then(|| cx.measure(child, request)).flatten();
            Item { extent, measured }
        })
        .collect()
}

/// `Split`: children side by side or top to bottom.
pub fn split(
    node: &Node,
    children: &[&Node],
    area: Rect,
    cx: &LayoutCx<'_>,
    out: &mut Vec<Rect>,
) -> Result<()> {
    let (axis, justify, spacing) = split_fields(node);
    let horizontal = axis == Axis::Horizontal;
    let (main, cross) =
        if horizontal { (area.width(), area.height()) } else { (area.height(), area.width()) };
    let items = split_items(axis, children, cross, cx);
    for ((offset, size), child) in
        distribute(&items, main, spacing, justify).into_iter().zip(children)
    {
        let cell = if horizontal {
            Rect::from_min_size(area.min + vec2(offset, 0.0), vec2(size, cross))
        } else {
            Rect::from_min_size(area.min + vec2(0.0, offset), vec2(cross, size))
        };
        out.push(cx.fit(child, cell, if horizontal { FitAxes::Height } else { FitAxes::Width }));
    }
    Ok(())
}

/// `Stack`: every child in the whole area, sized and aligned by its own extents.
pub fn stack(
    _node: &Node,
    children: &[&Node],
    area: Rect,
    cx: &LayoutCx<'_>,
    out: &mut Vec<Rect>,
) -> Result<()> {
    out.extend(children.iter().map(|child| cx.fit(child, area, FitAxes::Both)));
    Ok(())
}

/// Grid cell of one child: zero-based position and span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Cell {
    pub row: usize,
    pub col: usize,
    pub row_span: usize,
    pub col_span: usize,
}

/// Upper bound for rows/columns, so a typo in a config file can't allocate millions.
const MAX_TRACKS: usize = 1024;

impl Cell {
    /// From the child's `row`/`col`/`row_span`/`col_span` params; children without a position
    /// fill the grid row by row in order.
    pub fn of(child: &Node, index: usize, columns: usize) -> Self {
        let get = |key: &str| child.params.int(key).map(|v| v.clamp(0, MAX_TRACKS as i64) as usize);
        let columns = columns.max(1);
        Cell {
            row: get("row").unwrap_or(index / columns),
            col: get("col").unwrap_or(index % columns),
            row_span: get("row_span").unwrap_or(1).max(1),
            col_span: get("col_span").unwrap_or(1).max(1),
        }
    }
}

struct GridSpec<'a> {
    columns: &'a [Extent],
    rows: &'a [Extent],
    column_gap: f32,
    row_gap: f32,
}

fn grid_spec(node: &Node) -> GridSpec<'_> {
    match &node.kind {
        NodeKind::Grid { columns, rows, column_gap, row_gap, .. } => {
            GridSpec { columns, rows, column_gap: *column_gap, row_gap: *row_gap }
        }
        _ => GridSpec { columns: &[], rows: &[], column_gap: 0.0, row_gap: 0.0 },
    }
}

fn grid_cells(spec: &GridSpec<'_>, children: &[&Node]) -> (Vec<Cell>, usize, usize) {
    let columns = spec.columns.len().max(1);
    let cells: Vec<Cell> =
        children.iter().enumerate().map(|(i, child)| Cell::of(child, i, columns)).collect();
    let fit = |end: usize, declared: usize| end.max(declared).min(MAX_TRACKS);
    let column_count = fit(cells.iter().map(|c| c.col + c.col_span).max().unwrap_or(0), columns);
    let row_count =
        fit(cells.iter().map(|c| c.row + c.row_span).max().unwrap_or(0), spec.rows.len());
    (cells, column_count, row_count)
}

/// Track items for one axis: declared extents (missing = `Fill(1.0)`), with content-sized
/// tracks measured from their single-span children.
fn track_items(
    count: usize,
    extents: &[Extent],
    measure: impl Fn(usize) -> Option<f32>,
) -> Vec<Item> {
    (0..count)
        .map(|track| {
            let extent = extents.get(track).copied().unwrap_or_default();
            let measured = extent.is_content_sized().then(|| measure(track)).flatten();
            Item { extent, measured }
        })
        .collect()
}

/// Start and length of tracks `start..start + span` (gaps included).
fn span(tracks: &[(f32, f32)], start: usize, span: usize) -> Option<(f32, f32)> {
    let first = tracks.get(start)?;
    let last = tracks.get(start + span - 1).or(tracks.last())?;
    Some((first.0, last.0 + last.1 - first.0))
}

fn max_of(values: impl Iterator<Item = Option<f32>>) -> Option<f32> {
    values.flatten().reduce(f32::max)
}

/// `(offset, size)` of each track along one axis.
type Tracks = Vec<(f32, f32)>;

/// Column and row tracks of a grid inside a `width` × `height` area.
fn grid_tracks(
    spec: &GridSpec<'_>,
    children: &[&Node],
    cells: &[Cell],
    (column_count, row_count): (usize, usize),
    (width, height): (f32, f32),
    cx: &LayoutCx<'_>,
) -> (Tracks, Tracks) {
    let row_guess = height / row_count.max(1) as f32;
    let columns = track_items(column_count, spec.columns, |col| {
        max_of(
            cells
                .iter()
                .zip(children)
                .filter(|(c, _)| c.col == col && c.col_span == 1)
                .map(|(_, child)| cx.measure(child, Measure::Width { height: row_guess })),
        )
    });
    let columns = distribute(&columns, width, spec.column_gap, Justify::Start);
    let rows = track_items(row_count, spec.rows, |row| {
        max_of(cells.iter().zip(children).filter(|(c, _)| c.row == row && c.row_span == 1).map(
            |(cell, child)| {
                let (_, width) = span(&columns, cell.col, cell.col_span)?;
                cx.measure(child, Measure::Height { width })
            },
        ))
    });
    let rows = distribute(&rows, height, spec.row_gap, Justify::Start);
    (columns, rows)
}

/// `Grid`: tracks sized like a split on each axis; children placed by cell.
pub fn grid(
    node: &Node,
    children: &[&Node],
    area: Rect,
    cx: &LayoutCx<'_>,
    out: &mut Vec<Rect>,
) -> Result<()> {
    let spec = grid_spec(node);
    let (cells, column_count, row_count) = grid_cells(&spec, children);
    let size = (area.width(), area.height());
    let (columns, rows) = grid_tracks(&spec, children, &cells, (column_count, row_count), size, cx);
    for (cell, child) in cells.iter().zip(children) {
        let rect =
            match (span(&columns, cell.col, cell.col_span), span(&rows, cell.row, cell.row_span)) {
                (Some((x, w)), Some((y, h))) => cx.fit(
                    child,
                    Rect::from_min_size(area.min + vec2(x, y), vec2(w, h)),
                    FitAxes::Both,
                ),
                _ => Rect::NOTHING,
            };
        out.push(rect);
    }
    Ok(())
}

fn flow_gaps(node: &Node) -> (f32, f32) {
    match &node.kind {
        NodeKind::Flow { column_gap, row_gap, .. } => (*column_gap, *row_gap),
        _ => (0.0, 0.0),
    }
}

/// Sizes of flow children for a row `width` wide: their own width (content for `Auto`, the
/// whole row for `Fill`), and their height at that width.
fn flow_sizes(children: &[&Node], width: f32, cx: &LayoutCx<'_>) -> Vec<(f32, f32)> {
    children
        .iter()
        .map(|child| {
            let w = match child.width {
                Extent::Fill(_) => width,
                extent => {
                    cx.resolve(child, extent, width, Measure::Width { height: f32::INFINITY })
                }
            };
            let h = match child.height {
                Extent::Fill(_) | Extent::Percent(_) | Extent::Ratio(..) => {
                    cx.measure(child, Measure::Height { width: w }).unwrap_or(0.0)
                }
                extent => cx.resolve(child, extent, f32::INFINITY, Measure::Height { width: w }),
            };
            (w, if h.is_finite() { h } else { 0.0 })
        })
        .collect()
}

/// One flow row: `(child index, x)` of each child, and the row's height.
type FlowRow = (Vec<(usize, f32)>, f32);

fn flow_rows(sizes: &[(f32, f32)], width: f32, column_gap: f32) -> Vec<FlowRow> {
    let mut rows: Vec<FlowRow> = Vec::new();
    let mut x = 0.0;
    for (i, &(w, h)) in sizes.iter().enumerate() {
        let start_new = match rows.last() {
            None => true,
            Some((row, _)) => !row.is_empty() && x + w > width + 0.01,
        };
        if start_new {
            rows.push((Vec::new(), 0.0));
            x = 0.0;
        }
        let (row, height) = rows.last_mut().expect("a row was just pushed");
        row.push((i, x));
        *height = height.max(h);
        x += w + column_gap;
    }
    rows
}

/// `Flow`: left to right, wrapping onto new rows.
pub fn flow(
    node: &Node,
    children: &[&Node],
    area: Rect,
    cx: &LayoutCx<'_>,
    out: &mut Vec<Rect>,
) -> Result<()> {
    let (column_gap, row_gap) = flow_gaps(node);
    let sizes = flow_sizes(children, area.width(), cx);
    out.resize(children.len(), Rect::NOTHING);
    let mut y = 0.0;
    for (row, height) in flow_rows(&sizes, area.width(), column_gap) {
        for (i, x) in row {
            let cell = Rect::from_min_size(area.min + vec2(x, y), vec2(sizes[i].0, height));
            out[i] = children[i].align.place(cell, vec2(sizes[i].0, sizes[i].1));
        }
        y += height + row_gap;
    }
    Ok(())
}

/// Content size of a `Split`: children's natural sizes summed along the axis (plus spacing),
/// or the largest one across it (each measured at the size the split would give it).
pub fn measure_split(
    node: &Node,
    children: &[&Node],
    request: Measure,
    cx: &LayoutCx<'_>,
) -> Option<f32> {
    let (axis, justify, spacing) = split_fields(node);
    if children.is_empty() {
        return Some(0.0);
    }
    let along = request.is_width() == (axis == Axis::Horizontal);
    if along {
        let gaps = spacing * (children.len() - 1) as f32;
        return Some(children.iter().map(|child| cx.natural(child, request)).sum::<f32>() + gaps);
    }
    // Across: lay the children out along the axis first, then measure each at its size.
    let cross = request.cross();
    let main_total = if cross.is_finite() {
        cross
    } else {
        measure_split(node, children, main_request(axis, f32::INFINITY), cx).unwrap_or(0.0)
    };
    let items = split_items(axis, children, f32::INFINITY, cx);
    let sizes = distribute(&items, main_total, spacing, justify);
    let largest = children
        .iter()
        .zip(sizes)
        .map(|(child, (_, main))| cx.natural(child, request.with_cross(main)));
    Some(largest.fold(0.0, f32::max))
}

/// Content size of a `Stack`: the largest child.
pub fn measure_stack(
    _node: &Node,
    children: &[&Node],
    request: Measure,
    cx: &LayoutCx<'_>,
) -> Option<f32> {
    Some(children.iter().map(|child| cx.natural(child, request)).fold(0.0, f32::max))
}

/// Content size of a `Grid`: the sum of its tracks at their natural sizes.
pub fn measure_grid(
    node: &Node,
    children: &[&Node],
    request: Measure,
    cx: &LayoutCx<'_>,
) -> Option<f32> {
    let spec = grid_spec(node);
    let (cells, column_count, row_count) = grid_cells(&spec, children);
    let counts = (column_count, row_count);
    let size = match request {
        Measure::Width { height } => (f32::INFINITY, height),
        Measure::Height { width } => (width, f32::INFINITY),
    };
    let natural = |extents: &[Extent], count: usize, of_child: &dyn Fn(usize) -> f32, gap: f32| {
        let tracks: f32 = (0..count)
            .map(|track| match extents.get(track).copied().unwrap_or_default() {
                Extent::Length(n) => n,
                _ => of_child(track),
            })
            .sum();
        tracks + gap * count.saturating_sub(1) as f32
    };
    if request.is_width() {
        let of_column = |col: usize| {
            max_of(
                cells
                    .iter()
                    .zip(children)
                    .filter(|(c, _)| c.col == col && c.col_span == 1)
                    .map(|(_, child)| Some(cx.natural(child, request))),
            )
            .unwrap_or(0.0)
        };
        Some(natural(spec.columns, column_count, &of_column, spec.column_gap))
    } else {
        let (columns, _) = grid_tracks(&spec, children, &cells, counts, (size.0, 0.0), cx);
        let of_row = |row: usize| {
            max_of(cells.iter().zip(children).filter(|(c, _)| c.row == row && c.row_span == 1).map(
                |(cell, child)| {
                    let (_, width) = span(&columns, cell.col, cell.col_span)?;
                    Some(cx.natural(child, Measure::Height { width }))
                },
            ))
            .unwrap_or(0.0)
        };
        Some(natural(spec.rows, row_count, &of_row, spec.row_gap))
    }
}

/// Content size of a `Flow`: one long row for widths, the wrapped height for heights.
pub fn measure_flow(
    node: &Node,
    children: &[&Node],
    request: Measure,
    cx: &LayoutCx<'_>,
) -> Option<f32> {
    let (column_gap, row_gap) = flow_gaps(node);
    match request {
        Measure::Width { .. } => {
            let gaps = column_gap * children.len().saturating_sub(1) as f32;
            Some(children.iter().map(|child| cx.natural(child, request)).sum::<f32>() + gaps)
        }
        Measure::Height { width } => {
            let sizes = flow_sizes(children, width, cx);
            let rows = flow_rows(&sizes, width, column_gap);
            let gaps = row_gap * rows.len().saturating_sub(1) as f32;
            Some(rows.iter().map(|(_, height)| height).sum::<f32>() + gaps)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes(items: &[Item], available: f32) -> Vec<f32> {
        distribute(items, available, 0.0, Justify::Start).into_iter().map(|(_, s)| s).collect()
    }

    fn item(extent: Extent) -> Item {
        Item { extent, measured: None }
    }

    #[test]
    fn fill_shares_leftover_by_weight() {
        let items = [item(Extent::Length(20.0)), item(Extent::Fill(1.0)), item(Extent::Fill(3.0))];
        assert_eq!(sizes(&items, 100.0), [20.0, 20.0, 60.0]);
    }

    #[test]
    fn max_shrinks_first_and_min_grows_last() {
        let items = [item(Extent::Max(50.0)), item(Extent::Length(50.0))];
        assert_eq!(sizes(&items, 80.0), [30.0, 50.0]);
        let items = [item(Extent::Min(10.0)), item(Extent::Length(10.0))];
        assert_eq!(sizes(&items, 50.0), [40.0, 10.0]);
    }

    #[test]
    fn unknown_fit_grows_within_bounds() {
        let items = [item(Extent::Fit { min: 10.0, max: 30.0 }), item(Extent::Fill(1.0))];
        assert_eq!(sizes(&items, 100.0), [30.0, 70.0]);
    }

    #[test]
    fn justify_and_spacing() {
        let items = [item(Extent::Length(10.0)), item(Extent::Length(10.0))];
        let placed = distribute(&items, 100.0, 5.0, Justify::SpaceBetween);
        assert_eq!(placed, [(0.0, 10.0), (90.0, 10.0)]);
        let placed = distribute(&items, 100.0, 0.0, Justify::Center);
        assert_eq!(placed, [(40.0, 10.0), (50.0, 10.0)]);
        let placed = distribute(&items, 100.0, -5.0, Justify::Start);
        assert_eq!(placed, [(0.0, 10.0), (5.0, 10.0)]);
    }
}
