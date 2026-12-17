// Copyright 2025-2025 Pierre F. Aubert
// SPDX-License-Identifier: ISC
//
// Permission to use, copy, modify, and/or distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
// REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
// AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
// INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
// LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
// OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
// PERFORMANCE OF THIS SOFTWARE.
//
// Adapted from gpui-toolkit (a2831b8cab29059415798b297578ebef9463d5df):
// crates/gpui-px/src/treemap/{treemap.rs,treemap_node.rs,types.rs,tile.rs,tiling_method.rs}
//! Pure treemap hierarchy, tiling layout and builder.

use std::cell::RefCell;

use super::common::{CommonOptions, impl_common_builder};
use crate::px::ChartError;
use crate::px::layout::{
    FrameLayout, FrameRequest, Rect, Tooltip, layout_frame, tooltip_at,
};

/// A node in the treemap hierarchy.
#[derive(Debug)]
pub struct TreemapNode {
    /// Display name for this node.
    pub name: String,
    /// Direct value (leaf nodes normally carry all of it).
    pub value: f64,
    /// Child nodes.
    pub children: Vec<TreemapNode>,
    cached_total: RefCell<Option<f64>>,
}

impl Clone for TreemapNode {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            value: self.value,
            children: self.children.clone(),
            cached_total: RefCell::new(None),
        }
    }
}

impl TreemapNode {
    /// Creates a leaf node.
    pub fn new(name: impl Into<String>, value: f64) -> Self {
        Self {
            name: name.into(),
            value,
            children: Vec::new(),
            cached_total: RefCell::new(None),
        }
    }

    /// Creates an internal node with children.
    pub fn with_children(name: impl Into<String>, children: Vec<TreemapNode>) -> Self {
        Self {
            name: name.into(),
            value: 0.0,
            children,
            cached_total: RefCell::new(None),
        }
    }

    /// Adds a child node.
    pub fn add_child(mut self, child: TreemapNode) -> Self {
        self.children.push(child);
        self.cached_total.take();
        self
    }

    /// Total value including all descendants.
    #[must_use]
    pub fn total_value(&self) -> f64 {
        if let Some(cached) = *self.cached_total.borrow() {
            return cached;
        }
        let total = if self.children.is_empty() {
            self.value
        } else {
            self.value + self.children.iter().map(TreemapNode::total_value).sum::<f64>()
        };
        *self.cached_total.borrow_mut() = Some(total);
        total
    }

    /// Whether this node has no children.
    #[must_use]
    pub fn is_leaf(&self) -> bool {
        self.children.is_empty()
    }
}

/// Tiling algorithm for a treemap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TilingMethod {
    /// Aspect-ratio-aware squarification (default).
    #[default]
    Squarify,
    /// Recursive balanced binary subdivision.
    Binary,
    /// Horizontal strips.
    Slice,
    /// Vertical strips.
    Dice,
    /// Alternates slice and dice by depth.
    SliceDice,
}

fn tile_slice(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    total: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let mut rects = Vec::with_capacity(children.len());
    let mut y = y0;
    for child in children {
        let h = (child.total_value() / total).max(0.0) * (y1 - y0);
        rects.push((x0, y, x1, y + h));
        y += h;
    }
    rects
}

fn tile_dice(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    total: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let mut rects = Vec::with_capacity(children.len());
    let mut x = x0;
    for child in children {
        let w = (child.total_value() / total).max(0.0) * (x1 - x0);
        rects.push((x, y0, x + w, y1));
        x += w;
    }
    rects
}

fn tile_slice_dice(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    total: f64,
    depth: usize,
) -> Vec<(f64, f64, f64, f64)> {
    if depth.is_multiple_of(2) {
        tile_slice(children, x0, y0, x1, y1, total)
    } else {
        tile_dice(children, x0, y0, x1, y1, total)
    }
}

fn tile_binary(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> Vec<(f64, f64, f64, f64)> {
    if children.is_empty() {
        return Vec::new();
    }
    if children.len() == 1 {
        return vec![(x0, y0, x1, y1)];
    }
    let total: f64 = children.iter().map(TreemapNode::total_value).sum();
    let mut cumsum = 0.0;
    let mut split = 0;
    for (index, child) in children.iter().enumerate() {
        cumsum += child.total_value();
        if cumsum >= total / 2.0 {
            split = index + 1;
            break;
        }
    }
    let split = split.clamp(1, children.len() - 1);
    let left: f64 = children[..split].iter().map(TreemapNode::total_value).sum();
    let right: f64 = children[split..].iter().map(TreemapNode::total_value).sum();
    let ratio = if left + right > 0.0 { left / (left + right) } else { 0.5 };
    let width = x1 - x0;
    let height = y1 - y0;
    let mut rects = Vec::with_capacity(children.len());
    if width >= height {
        let mid = x0 + width * ratio;
        rects.extend(tile_binary(&children[..split], x0, y0, mid, y1));
        rects.extend(tile_binary(&children[split..], mid, y0, x1, y1));
    } else {
        let mid = y0 + height * ratio;
        rects.extend(tile_binary(&children[..split], x0, y0, x1, mid));
        rects.extend(tile_binary(&children[split..], x0, mid, x1, y1));
    }
    rects
}

fn tile_squarify(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let width = x1 - x0;
    let height = y1 - y0;
    if width <= 0.0 || height <= 0.0 || !width.is_finite() || !height.is_finite() {
        return vec![(x0, y0, x0, y0); children.len()];
    }
    let mut indices: Vec<usize> = (0..children.len())
        .filter(|&index| {
            let value = children[index].total_value();
            value.is_finite() && value > 0.0
        })
        .collect();
    if indices.is_empty() {
        return vec![(x0, y0, x0, y0); children.len()];
    }
    indices.sort_by(|&a, &b| children[b].total_value().total_cmp(&children[a].total_value()));
    let positive_sum: f64 = indices.iter().map(|&i| children[i].total_value()).sum();
    if positive_sum <= 0.0 || !positive_sum.is_finite() {
        return vec![(x0, y0, x0, y0); children.len()];
    }
    let area_scale = width * height / positive_sum;
    let areas: Vec<f64> = indices
        .iter()
        .map(|&i| children[i].total_value() * area_scale)
        .collect();
    fn worst(row_sum: f64, r_min: f64, r_max: f64, short_side: f64) -> f64 {
        let s2 = row_sum * row_sum;
        let w2 = short_side * short_side;
        if s2 <= 0.0 || w2 <= 0.0 || r_min <= 0.0 {
            return f64::INFINITY;
        }
        ((w2 * r_max) / s2).max(s2 / (w2 * r_min))
    }
    let mut rects = vec![(x0, y0, x0, y0); children.len()];
    let mut row_start = 0;
    let (mut x, mut y, mut w, mut h) = (x0, y0, width, height);
    while row_start < areas.len() {
        let short_side = w.min(h);
        if short_side <= 0.0 {
            for &orig in &indices[row_start..] {
                rects[orig] = (x, y, x1, y1);
            }
            break;
        }
        let mut row_end = row_start;
        let mut row_sum = areas[row_start];
        let r_max = areas[row_start];
        let mut best = worst(row_sum, r_max, r_max, short_side);
        while row_end + 1 < areas.len() {
            let candidate = areas[row_end + 1];
            let next_sum = row_sum + candidate;
            let next = worst(next_sum, candidate, r_max, short_side);
            if next <= best {
                row_end += 1;
                row_sum = next_sum;
                best = next;
            } else {
                break;
            }
        }
        if w <= h {
            let row_height = if w > 0.0 { (row_sum / w).min(h) } else { 0.0 };
            let mut rx = x;
            for k in row_start..=row_end {
                let rw = if row_sum > 0.0 { areas[k] / row_sum * w } else { 0.0 };
                let next = if k == row_end { x + w } else { rx + rw };
                rects[indices[k]] = (rx, y, next, y + row_height);
                rx = next;
            }
            y += row_height;
            h = (y1 - y).max(0.0);
        } else {
            let row_width = if h > 0.0 { (row_sum / h).min(w) } else { 0.0 };
            let mut ry = y;
            for k in row_start..=row_end {
                let rh = if row_sum > 0.0 { areas[k] / row_sum * h } else { 0.0 };
                let next = if k == row_end { y + h } else { ry + rh };
                rects[indices[k]] = (x, ry, x + row_width, next);
                ry = next;
            }
            x += row_width;
            w = (x1 - x).max(0.0);
        }
        row_start = row_end + 1;
    }
    rects
}

struct TreemapWalker<'a> {
    method: TilingMethod,
    padding: f64,
    out: &'a mut Vec<TreemapCell>,
}

impl TreemapWalker<'_> {
    fn visit(
        &mut self,
        node: &TreemapNode,
        rect: (f64, f64, f64, f64),
        depth: usize,
        category_index: usize,
    ) {
        let (x0, y0, x1, y1) = rect;
        let total = node.total_value();
        if total <= 0.0 || !total.is_finite() {
            return;
        }
        let px0 = x0 + self.padding;
        let py0 = y0 + self.padding;
        let px1 = x1 - self.padding;
        let py1 = y1 - self.padding;
        if px1 <= px0 || py1 <= py0 {
            return;
        }
        if node.is_leaf() {
            self.out.push(TreemapCell {
                rect: Rect::new(px0 as f32, py0 as f32, (px1 - px0) as f32, (py1 - py0) as f32),
                name: node.name.clone(),
                value: node.value,
                depth,
                category_index,
                color: None,
            });
            return;
        }
        let rects = match self.method {
            TilingMethod::Squarify => tile_squarify(&node.children, px0, py0, px1, py1),
            TilingMethod::Binary => tile_binary(&node.children, px0, py0, px1, py1),
            TilingMethod::Slice => tile_slice(&node.children, px0, py0, px1, py1, total),
            TilingMethod::Dice => tile_dice(&node.children, px0, py0, px1, py1, total),
            TilingMethod::SliceDice => {
                tile_slice_dice(&node.children, px0, py0, px1, py1, total, depth)
            }
        };
        for (index, (child, (cx0, cy0, cx1, cy1))) in node.children.iter().zip(rects).enumerate()
        {
            let category = if depth == 0 { index } else { category_index };
            self.visit(child, (cx0, cy0, cx1, cy1), depth + 1, category);
        }
    }
}

fn compute_treemap(
    node: &TreemapNode,
    rect: (f64, f64, f64, f64),
    method: TilingMethod,
    padding: f64,
    out: &mut Vec<TreemapCell>,
) {
    let mut walker = TreemapWalker {
        method,
        padding,
        out,
    };
    walker.visit(node, rect, 0, 0);
}

/// A resolved treemap ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct TreemapModel {
    /// Root node.
    pub root: TreemapNode,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Tiling algorithm.
    pub tiling_method: TilingMethod,
    /// Padding between cells in pixels.
    pub padding: f64,
    /// Optional explicit leaf colours.
    pub colors: Option<Vec<u32>>,
    /// Whether leaf labels are painted.
    pub show_labels: bool,
}

impl TreemapModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<TreemapLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        let frame = layout_frame(
            FrameRequest::new(width, height).labels(self.options.title.as_deref(), None, None),
        );
        let plot = frame.plot;
        let mut cells = Vec::new();
        compute_treemap(
            &self.root,
            (
                f64::from(plot.x),
                f64::from(plot.y),
                f64::from(plot.right()),
                f64::from(plot.bottom()),
            ),
            self.tiling_method,
            self.padding,
            &mut cells,
        );
        if let Some(colors) = &self.colors
            && !colors.is_empty()
        {
            for cell in &mut cells {
                cell.color = Some(colors[cell.category_index % colors.len()]);
            }
        }
        Ok(TreemapLayout {
            frame,
            cells,
            show_labels: self.show_labels,
        })
    }
}

/// One leaf rectangle in a treemap.
#[derive(Clone, Debug, PartialEq)]
pub struct TreemapCell {
    /// Pixel rectangle.
    pub rect: Rect,
    /// Leaf name.
    pub name: String,
    /// Leaf value.
    pub value: f64,
    /// Nesting depth.
    pub depth: usize,
    /// Root-level category index used for palette colouring.
    pub category_index: usize,
    /// Explicit colour override.
    pub color: Option<u32>,
}

/// Pure layout of a treemap.
#[derive(Clone, Debug)]
pub struct TreemapLayout {
    /// Shared frame and title.
    pub frame: FrameLayout,
    /// Leaf cells.
    pub cells: Vec<TreemapCell>,
    /// Whether labels are painted.
    pub show_labels: bool,
}

impl TreemapLayout {
    /// Hover tooltip for the cell under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let cell = self.cells.iter().find(|cell| cell.rect.contains(x, y))?;
        Some(tooltip_at(
            [x, y],
            format!("{}: {:.3}", cell.name, cell.value),
            self.frame.size,
        ))
    }
}

/// Fluent builder for a treemap.
pub struct Treemap {
    root: TreemapNode,
    pub(crate) options: CommonOptions,
    tiling_method: TilingMethod,
    padding: f64,
    colors: Option<Vec<u32>>,
    show_labels: bool,
}

impl Treemap {
    /// Sets the tiling method.
    pub fn tiling_method(mut self, method: TilingMethod) -> Self {
        self.tiling_method = method;
        self
    }

    /// Sets padding between tiles in pixels.
    pub fn padding(mut self, padding: f64) -> Self {
        self.padding = if padding.is_finite() {
            padding.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Sets custom leaf colours.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Shows or hides leaf labels.
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Validates the hierarchy and resolves the model.
    pub fn resolve(&self) -> Result<TreemapModel, ChartError> {
        fn validate(node: &TreemapNode) -> Result<(), ChartError> {
            if !node.value.is_finite() || node.value < 0.0 {
                return Err(ChartError::invalid(
                    "node",
                    "all node values must be finite and non-negative",
                ));
            }
            for child in &node.children {
                validate(child)?;
            }
            Ok(())
        }
        validate(&self.root)?;
        let total = self.root.total_value();
        if !total.is_finite() || total <= 0.0 {
            return Err(ChartError::invalid(
                "root",
                "total value must be positive and finite",
            ));
        }
        if !self.padding.is_finite() || self.padding < 0.0 {
            return Err(ChartError::invalid(
                "padding",
                "padding must be finite and non-negative",
            ));
        }
        Ok(TreemapModel {
            root: self.root.clone(),
            options: self.options.clone(),
            tiling_method: self.tiling_method,
            padding: self.padding,
            colors: self.colors.clone(),
            show_labels: self.show_labels,
        })
    }

    /// Resolves and lays the treemap out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<TreemapLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(Treemap);

/// Creates a treemap builder from a hierarchy root.
pub fn treemap(root: &TreemapNode) -> Treemap {
    Treemap {
        root: root.clone(),
        options: CommonOptions::default(),
        tiling_method: TilingMethod::default(),
        padding: 1.0,
        colors: None,
        show_labels: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> TreemapNode {
        TreemapNode::new("Sales", 0.0)
            .add_child(TreemapNode::new("East", 45.0))
            .add_child(TreemapNode::new("West", 30.0))
            .add_child(TreemapNode::new("North", 25.0))
    }

    #[test]
    fn treemap_squarify_fills_without_overlap() {
        let layout = treemap(&tree()).title("Sales").layout(300.0, 200.0).unwrap();
        assert_eq!(layout.cells.len(), 3);
        let total_area: f32 = layout
            .cells
            .iter()
            .map(|cell| cell.rect.width * cell.rect.height)
            .sum();
        let plot = layout.frame.plot;
        let plot_area = plot.width * plot.height;
        assert!(total_area <= plot_area);
        assert!(total_area > plot_area * 0.85, "{total_area} vs {plot_area}");
        for (i, a) in layout.cells.iter().enumerate() {
            for b in layout.cells.iter().skip(i + 1) {
                let overlap = (a.rect.right().min(b.rect.right()) - a.rect.x.max(b.rect.x))
                    * (a.rect.bottom().min(b.rect.bottom()) - a.rect.y.max(b.rect.y));
                assert!(overlap <= 1.0, "overlap {overlap}");
            }
        }
        let center = layout.cells[0].rect.center();
        assert!(layout.tooltip_at(center[0], center[1]).unwrap().text.contains("East"));
    }

    #[test]
    fn treemap_tiling_methods_and_validation() {
        for method in [
            TilingMethod::Squarify,
            TilingMethod::Binary,
            TilingMethod::Slice,
            TilingMethod::Dice,
            TilingMethod::SliceDice,
        ] {
            let layout = treemap(&tree())
                .tiling_method(method)
                .padding(2.0)
                .layout(200.0, 160.0)
                .unwrap();
            assert_eq!(layout.cells.len(), 3, "{method:?}");
        }
        assert!(treemap(&TreemapNode::new("empty", 0.0)).resolve().is_err());
        assert!(treemap(&TreemapNode::new("neg", -1.0)).resolve().is_err());
    }
}
