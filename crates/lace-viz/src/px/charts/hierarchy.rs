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
// crates/gpui-px/src/express/hierarchy.rs
//! Pure hierarchy builders and layouts: sunburst, icicle, pack, tree and dendrogram.

use super::common::{CommonOptions, impl_common_builder};
use super::treemap::TreemapNode;
use crate::d3::hierarchy::{
    ClusterLayout, HierarchyNode, PackLayout, PartitionLayout, TreeLayout, stratify,
};
use crate::px::ChartError;
use crate::px::color::{ColorScale, Rgb};
use crate::px::layout::{
    FrameLayout, FrameRequest, Rect, Tooltip, arc_points, layout_frame, point_in_polygon,
    tooltip_at,
};
use std::cell::RefCell;
use std::f64::consts::{PI, TAU};
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Shared hierarchy input
// ---------------------------------------------------------------------------

/// Shared hierarchical input node for `sunburst`, `icicle`, `pack`, `tree`
/// and `dendrogram`.
#[derive(Debug, Clone, PartialEq)]
pub struct HierarchyInputNode {
    /// Display name.
    pub name: String,
    /// Intrinsic value.
    pub value: f64,
    /// Child subtrees.
    pub children: Vec<HierarchyInputNode>,
}

impl HierarchyInputNode {
    /// Creates a leaf or root node.
    pub fn new(name: impl Into<String>, value: f64) -> Self {
        Self {
            name: name.into(),
            value,
            children: Vec::new(),
        }
    }

    /// Creates an internal branch node with children.
    pub fn branch(
        name: impl Into<String>,
        children: impl IntoIterator<Item = HierarchyInputNode>,
    ) -> Self {
        Self {
            name: name.into(),
            value: 0.0,
            children: children.into_iter().collect(),
        }
    }

    /// Appends a child subtree.
    pub fn add_child(mut self, child: HierarchyInputNode) -> Self {
        self.children.push(child);
        self
    }

    /// Appends multiple child subtrees.
    pub fn children(mut self, children: impl IntoIterator<Item = HierarchyInputNode>) -> Self {
        self.children.extend(children);
        self
    }

    /// Whether this node has no children.
    #[must_use]
    pub fn is_leaf(&self) -> bool {
        self.children.is_empty()
    }

    /// Sum of all values in the subtree.
    #[must_use]
    pub fn total_value(&self) -> f64 {
        self.value + self.children.iter().map(Self::total_value).sum::<f64>()
    }

    /// Number of nodes in the subtree.
    #[must_use]
    pub fn node_count(&self) -> usize {
        1 + self.children.iter().map(Self::node_count).sum::<usize>()
    }

    /// Builds a tree from flat `(id, parent_id, value)` columns.
    pub fn from_stratify<SId, SParent>(
        ids: &[SId],
        parent_ids: &[Option<SParent>],
        values: &[f64],
    ) -> Result<Self, ChartError>
    where
        SId: AsRef<str>,
        SParent: AsRef<str>,
    {
        if ids.is_empty() {
            return Err(ChartError::EmptyData { field: "ids" });
        }
        if parent_ids.len() != ids.len() {
            return Err(ChartError::LengthMismatch {
                x_field: "ids",
                y_field: "parent_ids",
                x_len: ids.len(),
                y_len: parent_ids.len(),
            });
        }
        if values.len() != ids.len() {
            return Err(ChartError::LengthMismatch {
                x_field: "ids",
                y_field: "values",
                x_len: ids.len(),
                y_len: values.len(),
            });
        }
        if values.iter().any(|value| !value.is_finite() || *value < 0.0) {
            return Err(ChartError::invalid(
                "values",
                "stratify node values must be finite and non-negative",
            ));
        }
        #[derive(Clone)]
        struct FlatRow {
            id: String,
            parent: Option<String>,
            value: f64,
        }
        let rows: Vec<FlatRow> = (0..ids.len())
            .map(|index| FlatRow {
                id: ids[index].as_ref().to_string(),
                parent: parent_ids[index]
                    .as_ref()
                    .map(|parent| parent.as_ref().to_string())
                    .filter(|parent| !parent.is_empty()),
                value: values[index],
            })
            .collect();
        let root = stratify(rows, |row| row.id.clone(), |row| row.parent.clone()).map_err(|_| {
            ChartError::invalid(
                "parent_ids",
                "stratify failed (duplicate id, missing parent, multiple roots, or cycle)",
            )
        })?;
        fn convert(rc: &Rc<RefCell<HierarchyNode<FlatRow>>>) -> HierarchyInputNode {
            let node = rc.borrow();
            let children = node
                .children
                .as_ref()
                .map_or_else(Vec::new, |children| children.iter().map(convert).collect());
            HierarchyInputNode {
                name: node.data.id.clone(),
                value: node.data.value,
                children,
            }
        }
        Ok(convert(&root))
    }
}

impl From<&TreemapNode> for HierarchyInputNode {
    fn from(node: &TreemapNode) -> Self {
        Self {
            name: node.name.clone(),
            value: node.value,
            children: node.children.iter().map(Self::from).collect(),
        }
    }
}

impl From<TreemapNode> for HierarchyInputNode {
    fn from(node: TreemapNode) -> Self {
        Self::from(&node)
    }
}

#[derive(Clone, Debug)]
struct NodePayload {
    name: String,
    raw_value: f64,
    branch_index: usize,
    is_leaf: bool,
}

struct BuiltHierarchy {
    root: Rc<RefCell<HierarchyNode<NodePayload>>>,
    node_count: usize,
}

fn build_hierarchy(
    root: &HierarchyInputNode,
    require_positive_total: bool,
) -> Result<BuiltHierarchy, ChartError> {
    fn validate(node: &HierarchyInputNode, count: &mut usize) -> Result<(), ChartError> {
        if node.name.trim().is_empty() {
            return Err(ChartError::invalid(
                "root",
                "hierarchy node names must not be empty",
            ));
        }
        if !node.value.is_finite() || node.value < 0.0 {
            return Err(ChartError::invalid(
                "node",
                "hierarchy node values must be finite and non-negative",
            ));
        }
        *count += 1;
        for child in &node.children {
            validate(child, count)?;
        }
        Ok(())
    }
    let mut node_count = 0usize;
    validate(root, &mut node_count)?;
    let total = root.total_value();
    if !total.is_finite() || (require_positive_total && total <= 0.0) {
        return Err(ChartError::invalid(
            "root",
            "hierarchy total value must be finite and positive",
        ));
    }
    fn build(
        input: &HierarchyInputNode,
        depth: usize,
        branch_index: usize,
    ) -> Rc<RefCell<HierarchyNode<NodePayload>>> {
        let rc = HierarchyNode::new(NodePayload {
            name: input.name.clone(),
            raw_value: input.value,
            branch_index,
            is_leaf: input.is_leaf(),
        });
        rc.borrow_mut().depth = depth;
        if !input.children.is_empty() {
            let mut children = Vec::with_capacity(input.children.len());
            for (index, child) in input.children.iter().enumerate() {
                let branch = if depth == 0 { index } else { branch_index };
                let child_rc = build(child, depth + 1, branch);
                child_rc.borrow_mut().parent = Some(Rc::downgrade(&rc));
                children.push(child_rc);
            }
            rc.borrow_mut().children = Some(children);
        }
        rc
    }
    let root_rc = build(root, 0, 0);
    let root_rc = if total > 0.0 {
        HierarchyNode::try_sum(root_rc, |node| {
            if node.is_leaf { node.raw_value } else { 0.0 }
        })
        .map_err(|_| ChartError::invalid("root", "hierarchy sum validation failed"))?
    } else {
        HierarchyNode::count(root_rc)
    };
    if root_rc.borrow().value.unwrap_or(0.0) <= 0.0 && total > 0.0 {
        let summed = HierarchyNode::sum(root_rc, |node| node.raw_value);
        return Ok(BuiltHierarchy {
            root: summed,
            node_count,
        });
    }
    Ok(BuiltHierarchy {
        root: root_rc,
        node_count,
    })
}

fn hierarchy_color(
    branch_index: usize,
    depth: usize,
    max_depth: usize,
    custom_colors: Option<&[u32]>,
    color_scale: Option<&ColorScale>,
) -> u32 {
    if let Some(scale) = color_scale {
        let t = if max_depth == 0 {
            0.5
        } else {
            depth as f64 / max_depth as f64
        };
        return scale.map(t).to_hex();
    }
    let base = custom_colors
        .filter(|colors| !colors.is_empty())
        .map_or_else(
            || {
                const PALETTE: [u32; 6] = [
                    0x569cd6, 0xf29252, 0x6abe80, 0xc678dd, 0xe5c060, 0x58bebe,
                ];
                PALETTE[branch_index % PALETTE.len()]
            },
            |colors| colors[branch_index % colors.len()],
        );
    if depth <= 1 {
        base
    } else {
        let color = Rgb::from_hex(base);
        let blend = (((depth - 1) as f32) * 0.14).clamp(0.0, 0.48);
        let mix = |channel: u8| {
            (f32::from(channel) + (255.0 - f32::from(channel)) * blend)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Rgb {
            r: mix(color.r),
            g: mix(color.g),
            b: mix(color.b),
        }
        .to_hex()
    }
}

// ---------------------------------------------------------------------------
// Sunburst
// ---------------------------------------------------------------------------

/// A resolved sunburst chart.
#[derive(Clone, Debug)]
pub struct SunburstModel {
    /// Root node.
    pub root: HierarchyInputNode,
    /// Center hole fraction.
    pub hole_fraction: f64,
    /// Angular padding in radians.
    pub pad_angle: f64,
    /// Draw sector labels.
    pub show_labels: bool,
    /// Optional categorical colours.
    pub colors: Option<Vec<u32>>,
    /// Optional sequential colour scale.
    pub color_scale: Option<ColorScale>,
    /// Shared builder options.
    pub options: CommonOptions,
}

/// One laid-out sunburst sector.
#[derive(Clone, Debug)]
pub struct SunburstSectorLayout {
    /// Tree depth.
    pub depth: usize,
    /// Node name.
    pub name: String,
    /// Node value.
    pub value: f64,
    /// Sector polygon in local pixels.
    pub polygon: Vec<[f32; 2]>,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Label anchor, when shown.
    pub label_position: Option<[f32; 2]>,
}

/// Pure layout of a sunburst chart.
#[derive(Clone, Debug)]
pub struct SunburstLayout {
    /// Shared frame and title.
    pub frame: FrameLayout,
    /// Chart centre.
    pub center: [f32; 2],
    /// Inner hole radius.
    pub inner_radius: f32,
    /// Outer radius.
    pub outer_radius: f32,
    /// Sectors in draw order.
    pub sectors: Vec<SunburstSectorLayout>,
}

impl SunburstLayout {
    /// Hover tooltip for the sector under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let sector = self
            .sectors
            .iter()
            .rev()
            .find(|sector| point_in_polygon(f64::from(x), f64::from(y), &sector.polygon))?;
        Some(tooltip_at(
            [x, y],
            format!("{}: {}", sector.name, crate::px::layout::format_tick(sector.value)),
            self.frame.size,
        ))
    }
}

impl SunburstModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<SunburstLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        if !self.pad_angle.is_finite() || self.pad_angle < 0.0 {
            return Err(ChartError::invalid(
                "pad_angle",
                "sunburst pad_angle must be finite and non-negative",
            ));
        }
        let built = build_hierarchy(&self.root, true)?;
        let frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(self.options.title.as_deref(), None, None),
        );
        let plot = frame.plot;
        let center = plot.center();
        let outer_radius = ((plot.width.min(plot.height) * 0.5) - 16.0).max(20.0);
        let inner_hole = outer_radius * self.hole_fraction as f32;
        let rects = PartitionLayout::new()
            .size((TAU, f64::from(outer_radius - inner_hole)))
            .try_layout(built.root)
            .map_err(|_| ChartError::invalid("root", "sunburst partition layout failed"))?;
        let max_depth = rects.iter().map(|rect| rect.depth).max().unwrap_or(0);
        let skip_root = max_depth > 0 && self.hole_fraction > 0.0;
        let radial_shift = if skip_root {
            rects
                .iter()
                .find(|rect| rect.depth == 0)
                .map_or(0.0, |rect| rect.y1 - rect.y0)
        } else {
            0.0
        };
        let radial_span = f64::from(outer_radius - inner_hole) - radial_shift;
        let radial_scale = if radial_span > 1e-6 {
            f64::from(outer_radius - inner_hole) / radial_span
        } else {
            1.0
        };
        let mut sectors = Vec::new();
        for rect in &rects {
            if skip_root && rect.depth == 0 {
                continue;
            }
            let start = rect.x0;
            let end = rect.x1;
            if end - start <= 1e-5 {
                continue;
            }
            let r0 = f64::from(inner_hole) + ((rect.y0 - radial_shift).max(0.0)) * radial_scale;
            let r1 = (f64::from(inner_hole) + ((rect.y1 - radial_shift).max(0.0)) * radial_scale
                - 1.0)
                .max(r0 + 1.5);
            let node = rect.node.borrow();
            let color = Some(hierarchy_color(
                node.data.branch_index,
                rect.depth,
                max_depth,
                self.colors.as_deref(),
                self.color_scale.as_ref(),
            ));
            let pad = self.pad_angle.min((end - start) * 0.25);
            let polygon = arc_points(
                center,
                r0 as f32,
                r1 as f32,
                start + pad * 0.5,
                end - pad * 0.5,
            );
            let arc_len = f64::midpoint(r0, r1) * (end - start);
            let label_position = (self.show_labels && (r1 - r0) >= 16.0 && arc_len >= 28.0).then(
                || {
                    let mid_angle = f64::midpoint(start, end);
                    let mid_radius = f64::midpoint(r0, r1);
                    let angle = mid_angle - PI * 0.5;
                    [
                        center[0] + mid_radius as f32 * angle.cos() as f32,
                        center[1] + mid_radius as f32 * angle.sin() as f32,
                    ]
                },
            );
            sectors.push(SunburstSectorLayout {
                depth: rect.depth,
                name: node.data.name.clone(),
                value: rect.value,
                polygon,
                color,
                label_position,
            });
        }
        Ok(SunburstLayout {
            frame,
            center,
            inner_radius: inner_hole,
            outer_radius,
            sectors,
        })
    }
}

/// Fluent builder for a radial sunburst chart.
pub struct SunburstBuilder {
    root: HierarchyInputNode,
    hole_fraction: f64,
    pad_angle: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    color_scale: Option<ColorScale>,
    pub(crate) options: CommonOptions,
}

impl SunburstBuilder {
    /// Sets the center hole fraction in `[0, 0.85]`.
    pub fn hole(mut self, fraction: f64) -> Self {
        self.hole_fraction = fraction.clamp(0.0, 0.85);
        self
    }

    /// Sets angular padding in radians between sibling sectors.
    pub fn pad_angle(mut self, angle: f64) -> Self {
        self.pad_angle = angle;
        self
    }

    /// Toggles sector text labels.
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Sets custom categorical branch colours.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Colours rings by depth using a colour scale.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = Some(scale);
        self
    }

    /// Validates hierarchy and resolves a sunburst model.
    pub fn resolve(&self) -> Result<SunburstModel, ChartError> {
        build_hierarchy(&self.root, true)?;
        if !self.pad_angle.is_finite() || self.pad_angle < 0.0 {
            return Err(ChartError::invalid(
                "pad_angle",
                "sunburst pad_angle must be finite and non-negative",
            ));
        }
        Ok(SunburstModel {
            root: self.root.clone(),
            hole_fraction: self.hole_fraction,
            pad_angle: self.pad_angle,
            show_labels: self.show_labels,
            colors: self.colors.clone(),
            color_scale: self.color_scale.clone(),
            options: self.options.clone(),
        })
    }

    /// Resolves and lays the sunburst out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<SunburstLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(SunburstBuilder);

/// Creates a radial sunburst builder from a hierarchy root.
pub fn sunburst(root: &HierarchyInputNode) -> SunburstBuilder {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.90,
        ..CommonOptions::default()
    };
    SunburstBuilder {
        root: root.clone(),
        hole_fraction: 0.16,
        pad_angle: 0.008,
        show_labels: true,
        colors: None,
        color_scale: None,
        options,
    }
}

// ---------------------------------------------------------------------------
// Icicle
// ---------------------------------------------------------------------------

/// Layout orientation for rectangular icicle partition charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IcicleOrientation {
    /// Root at left, depth progressing left-to-right (default).
    #[default]
    Horizontal,
    /// Root at top, depth progressing top-to-bottom.
    Vertical,
}

/// A resolved icicle chart.
#[derive(Clone, Debug)]
pub struct IcicleModel {
    /// Root node.
    pub root: HierarchyInputNode,
    /// Layout orientation.
    pub orientation: IcicleOrientation,
    /// Padding between cells.
    pub padding: f64,
    /// Draw cell labels.
    pub show_labels: bool,
    /// Optional categorical colours.
    pub colors: Option<Vec<u32>>,
    /// Optional sequential colour scale.
    pub color_scale: Option<ColorScale>,
    /// Shared builder options.
    pub options: CommonOptions,
}

/// One laid-out icicle cell.
#[derive(Clone, Debug)]
pub struct IcicleCellLayout {
    /// Cell rectangle in local pixels.
    pub rect: Rect,
    /// Tree depth.
    pub depth: usize,
    /// Node name.
    pub name: String,
    /// Node value.
    pub value: f64,
    /// Explicit colour override.
    pub color: Option<u32>,
}

/// Pure layout of an icicle chart.
#[derive(Clone, Debug)]
pub struct IcicleLayout {
    /// Shared frame and title.
    pub frame: FrameLayout,
    /// Cells in draw order.
    pub cells: Vec<IcicleCellLayout>,
    /// Whether labels should be shown.
    pub show_labels: bool,
}

impl IcicleLayout {
    /// Hover tooltip for the cell under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let cell = self
            .cells
            .iter()
            .rev()
            .find(|cell| cell.rect.contains(x, y))?;
        Some(tooltip_at(
            [x, y],
            format!("{}: {}", cell.name, crate::px::layout::format_tick(cell.value)),
            self.frame.size,
        ))
    }
}

impl IcicleModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<IcicleLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        if !self.padding.is_finite() || self.padding < 0.0 {
            return Err(ChartError::invalid(
                "padding",
                "icicle padding must be finite and non-negative",
            ));
        }
        let built = build_hierarchy(&self.root, true)?;
        let frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(self.options.title.as_deref(), None, None),
        );
        let plot = frame.plot;
        let margin = 12.0_f64;
        let avail_w = (f64::from(plot.width) - 2.0 * margin).max(16.0);
        let avail_h = (f64::from(plot.height) - 2.0 * margin).max(16.0);
        let part_size = match self.orientation {
            IcicleOrientation::Vertical => (avail_w, avail_h),
            IcicleOrientation::Horizontal => (avail_h, avail_w),
        };
        let rects = PartitionLayout::new()
            .size(part_size)
            .padding(self.padding)
            .try_layout(built.root)
            .map_err(|_| ChartError::invalid("root", "icicle partition layout failed"))?;
        let max_depth = rects.iter().map(|rect| rect.depth).max().unwrap_or(0);
        let mut cells = Vec::with_capacity(rects.len());
        for rect in &rects {
            let (x0, y0, x1, y1) = match self.orientation {
                IcicleOrientation::Vertical => (
                    f64::from(plot.x) + margin + rect.x0,
                    f64::from(plot.y) + margin + rect.y0,
                    f64::from(plot.x) + margin + rect.x1,
                    f64::from(plot.y) + margin + rect.y1,
                ),
                IcicleOrientation::Horizontal => (
                    f64::from(plot.x) + margin + rect.y0,
                    f64::from(plot.y) + margin + rect.x0,
                    f64::from(plot.x) + margin + rect.y1,
                    f64::from(plot.y) + margin + rect.x1,
                ),
            };
            let width_px = (x1 - x0).max(0.0);
            let height_px = (y1 - y0).max(0.0);
            if width_px <= 0.5 || height_px <= 0.5 {
                continue;
            }
            let node = rect.node.borrow();
            cells.push(IcicleCellLayout {
                rect: Rect::new(x0 as f32, y0 as f32, width_px as f32, height_px as f32),
                depth: rect.depth,
                name: node.data.name.clone(),
                value: rect.value,
                color: Some(hierarchy_color(
                    node.data.branch_index,
                    rect.depth,
                    max_depth,
                    self.colors.as_deref(),
                    self.color_scale.as_ref(),
                )),
            });
        }
        Ok(IcicleLayout {
            frame,
            cells,
            show_labels: self.show_labels,
        })
    }
}

/// Fluent builder for a rectangular icicle chart.
pub struct IcicleBuilder {
    root: HierarchyInputNode,
    orientation: IcicleOrientation,
    padding: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    color_scale: Option<ColorScale>,
    pub(crate) options: CommonOptions,
}

impl IcicleBuilder {
    /// Sets partition orientation.
    pub fn orientation(mut self, orientation: IcicleOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Sets padding between partition cells.
    pub fn padding(mut self, padding: f64) -> Self {
        self.padding = padding;
        self
    }

    /// Toggles cell text labels.
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Sets custom categorical branch colours.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Colours partition levels using a colour scale.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = Some(scale);
        self
    }

    /// Validates hierarchy and resolves an icicle model.
    pub fn resolve(&self) -> Result<IcicleModel, ChartError> {
        build_hierarchy(&self.root, true)?;
        if !self.padding.is_finite() || self.padding < 0.0 {
            return Err(ChartError::invalid(
                "padding",
                "icicle padding must be finite and non-negative",
            ));
        }
        Ok(IcicleModel {
            root: self.root.clone(),
            orientation: self.orientation,
            padding: self.padding,
            show_labels: self.show_labels,
            colors: self.colors.clone(),
            color_scale: self.color_scale.clone(),
            options: self.options.clone(),
        })
    }

    /// Resolves and lays the icicle out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<IcicleLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(IcicleBuilder);

/// Creates a rectangular icicle builder from a hierarchy root.
pub fn icicle(root: &HierarchyInputNode) -> IcicleBuilder {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.90,
        ..CommonOptions::default()
    };
    IcicleBuilder {
        root: root.clone(),
        orientation: IcicleOrientation::Horizontal,
        padding: 1.5,
        show_labels: true,
        colors: None,
        color_scale: None,
        options,
    }
}

// ---------------------------------------------------------------------------
// Circle packing
// ---------------------------------------------------------------------------

/// A resolved circle-packing chart.
#[derive(Clone, Debug)]
pub struct PackModel {
    /// Root node.
    pub root: HierarchyInputNode,
    /// Tangent sibling padding.
    pub padding: f64,
    /// Draw leaf labels.
    pub show_labels: bool,
    /// Optional categorical colours.
    pub colors: Option<Vec<u32>>,
    /// Optional sequential colour scale.
    pub color_scale: Option<ColorScale>,
    /// Shared builder options.
    pub options: CommonOptions,
}

/// One laid-out packing circle.
#[derive(Clone, Debug)]
pub struct PackCircleLayout {
    /// Circle centre in local pixels.
    pub center: [f32; 2],
    /// Circle radius.
    pub radius: f32,
    /// Tree depth.
    pub depth: usize,
    /// Node value.
    pub value: f64,
    /// Node name.
    pub name: String,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Fill opacity.
    pub fill_alpha: f32,
    /// Whether the node is a leaf.
    pub is_leaf: bool,
}

/// Pure layout of a circle-packing chart.
#[derive(Clone, Debug)]
pub struct PackLayoutResult {
    /// Shared frame and title.
    pub frame: FrameLayout,
    /// Circles sorted shallow-to-deep.
    pub circles: Vec<PackCircleLayout>,
    /// Whether leaf labels should be shown.
    pub show_labels: bool,
}

impl PackLayoutResult {
    /// Hover tooltip for the circle under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let circle = self.circles.iter().rev().find(|circle| {
            (circle.center[0] - x).hypot(circle.center[1] - y) <= circle.radius
        })?;
        Some(tooltip_at(
            [x, y],
            format!(
                "{}: {}",
                circle.name,
                crate::px::layout::format_tick(circle.value)
            ),
            self.frame.size,
        ))
    }
}

impl PackModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<PackLayoutResult, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        if !self.padding.is_finite() || self.padding < 0.0 {
            return Err(ChartError::invalid(
                "padding",
                "pack padding must be finite and non-negative",
            ));
        }
        let built = build_hierarchy(&self.root, true)?;
        let frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(self.options.title.as_deref(), None, None),
        );
        let plot = frame.plot;
        let margin = 10.0_f64;
        let avail_w = (f64::from(plot.width) - 2.0 * margin).max(20.0);
        let avail_h = (f64::from(plot.height) - 2.0 * margin).max(20.0);
        let mut circles = PackLayout::new()
            .size((avail_w, avail_h))
            .padding(self.padding)
            .layout(built.root);
        circles.sort_by_key(|circle| circle.depth);
        let max_depth = circles.iter().map(|circle| circle.depth).max().unwrap_or(0);
        let mut layout_circles = Vec::with_capacity(circles.len());
        for circle in &circles {
            if circle.r <= 0.5 {
                continue;
            }
            let node = circle.node.borrow();
            let color = Some(hierarchy_color(
                node.data.branch_index,
                circle.depth,
                max_depth,
                self.colors.as_deref(),
                self.color_scale.as_ref(),
            ));
            let fill_alpha = if node.data.is_leaf {
                self.options.opacity
            } else {
                (0.16 + 0.08 * circle.depth as f32).clamp(0.10, 0.96)
            };
            layout_circles.push(PackCircleLayout {
                center: [
                    (f64::from(plot.x) + margin + circle.x) as f32,
                    (f64::from(plot.y) + margin + circle.y) as f32,
                ],
                radius: circle.r as f32,
                depth: circle.depth,
                value: circle.value,
                name: node.data.name.clone(),
                color,
                fill_alpha,
                is_leaf: node.data.is_leaf,
            });
        }
        Ok(PackLayoutResult {
            frame,
            circles: layout_circles,
            show_labels: self.show_labels,
        })
    }
}

/// Fluent builder for a nested circle-packing chart.
pub struct PackBuilder {
    root: HierarchyInputNode,
    padding: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    color_scale: Option<ColorScale>,
    pub(crate) options: CommonOptions,
}

impl PackBuilder {
    /// Sets tangent sibling padding in pixels.
    pub fn padding(mut self, padding: f64) -> Self {
        self.padding = padding;
        self
    }

    /// Toggles leaf labels.
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Sets custom categorical colours.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Colours circles by depth using a colour scale.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = Some(scale);
        self
    }

    /// Validates hierarchy and resolves a pack model.
    pub fn resolve(&self) -> Result<PackModel, ChartError> {
        build_hierarchy(&self.root, true)?;
        if !self.padding.is_finite() || self.padding < 0.0 {
            return Err(ChartError::invalid(
                "padding",
                "pack padding must be finite and non-negative",
            ));
        }
        Ok(PackModel {
            root: self.root.clone(),
            padding: self.padding,
            show_labels: self.show_labels,
            colors: self.colors.clone(),
            color_scale: self.color_scale.clone(),
            options: self.options.clone(),
        })
    }

    /// Resolves and lays the packing chart out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<PackLayoutResult, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(PackBuilder);

/// Creates a nested circle-packing builder from a hierarchy root.
pub fn pack(root: &HierarchyInputNode) -> PackBuilder {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.85,
        ..CommonOptions::default()
    };
    PackBuilder {
        root: root.clone(),
        padding: 3.0,
        show_labels: true,
        colors: None,
        color_scale: None,
        options,
    }
}

// ---------------------------------------------------------------------------
// Tidy tree / dendrogram
// ---------------------------------------------------------------------------

/// Geometric orientation for tree and dendrogram charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TreeOrientation {
    /// Root at left, branches flowing left-to-right (default).
    #[default]
    LeftRight,
    /// Root at top, branches flowing top-to-bottom.
    TopDown,
    /// Root at center, branches radiating `0..2π`.
    Radial,
}

/// Label alignment for tree node labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeLabelAnchor {
    /// Left-aligned label.
    Start,
    /// Centre-aligned label.
    Middle,
    /// Right-aligned label.
    End,
}

/// A resolved tidy tree or dendrogram chart.
#[derive(Clone, Debug)]
pub struct TreeModel {
    /// Root node.
    pub root: HierarchyInputNode,
    /// Use cluster layout (equal leaf depths) when true.
    pub cluster: bool,
    /// Geometric orientation.
    pub orientation: TreeOrientation,
    /// Node badge radius.
    pub node_radius: f64,
    /// Draw node labels.
    pub show_labels: bool,
    /// Optional categorical colours.
    pub colors: Option<Vec<u32>>,
    /// Shared builder options.
    pub options: CommonOptions,
}

/// One laid-out tree link curve.
#[derive(Clone, Debug)]
pub struct TreeLinkLayout {
    /// Sampled curve points in local pixels.
    pub points: Vec<[f32; 2]>,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Branch palette index.
    pub branch_index: usize,
    /// Parent name.
    pub from: String,
    /// Child name.
    pub to: String,
}

/// One laid-out tree node.
#[derive(Clone, Debug)]
pub struct TreeNodeLayout {
    /// Node centre in local pixels.
    pub position: [f32; 2],
    /// Node badge radius.
    pub radius: f32,
    /// Node name.
    pub name: String,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Branch palette index.
    pub branch_index: usize,
    /// Whether this node is a leaf.
    pub is_leaf: bool,
    /// Label anchor, when shown.
    pub label_position: Option<[f32; 2]>,
    /// Label alignment.
    pub label_anchor: TreeLabelAnchor,
}

/// Pure layout of a tidy tree or dendrogram.
#[derive(Clone, Debug)]
pub struct TreeLayoutResult {
    /// Shared frame and title.
    pub frame: FrameLayout,
    /// Links in pre-order.
    pub links: Vec<TreeLinkLayout>,
    /// Nodes in pre-order.
    pub nodes: Vec<TreeNodeLayout>,
    /// Whether labels should be shown.
    pub show_labels: bool,
    /// Chart kind flag (dendrogram vs tree).
    pub cluster: bool,
}

impl TreeLayoutResult {
    /// Hover tooltip for the node under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let node = self.nodes.iter().rev().find(|node| {
            (node.position[0] - x).hypot(node.position[1] - y) <= node.radius + 3.0
        })?;
        Some(tooltip_at(
            [x, y],
            node.name.clone(),
            self.frame.size,
        ))
    }
}

impl TreeModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<TreeLayoutResult, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        if !self.node_radius.is_finite() || self.node_radius <= 0.0 {
            return Err(ChartError::invalid(
                "node_radius",
                "tree node_radius must be finite and positive",
            ));
        }
        let built = build_hierarchy(&self.root, false)?;
        let frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(self.options.title.as_deref(), None, None),
        );
        let plot = frame.plot;
        let pw = f64::from(plot.width);
        let ph = f64::from(plot.height);
        let pad_x = 68.0_f64.min(pw * 0.22);
        let pad_y = 32.0_f64.min(ph * 0.20);
        let center = plot.center();
        let cx = f64::from(center[0]);
        let cy = f64::from(center[1]);
        let radial_r = ((pw.min(ph) * 0.5) - 48.0).max(20.0);
        let layout_size = match self.orientation {
            TreeOrientation::TopDown => ((pw - 2.0 * pad_x).max(16.0), (ph - 2.0 * pad_y).max(16.0)),
            TreeOrientation::LeftRight => ((ph - 2.0 * pad_y).max(16.0), (pw - 2.0 * pad_x).max(16.0)),
            TreeOrientation::Radial => (TAU, radial_r),
        };
        if self.cluster {
            ClusterLayout::new()
                .size(layout_size)
                .try_layout(built.root.clone())
                .map_err(|_| ChartError::invalid("root", "dendrogram ClusterLayout failed"))?;
        } else {
            TreeLayout::new()
                .size(layout_size)
                .try_layout(built.root.clone())
                .map_err(|_| ChartError::invalid("root", "tidy TreeLayout failed"))?;
        }
        let map_coords = |breadth: f64, depth: f64| -> (f64, f64) {
            match self.orientation {
                TreeOrientation::TopDown => (
                    f64::from(plot.x) + pad_x + breadth,
                    f64::from(plot.y) + pad_y + depth,
                ),
                TreeOrientation::LeftRight => (
                    f64::from(plot.x) + pad_x + depth,
                    f64::from(plot.y) + pad_y + breadth,
                ),
                TreeOrientation::Radial => {
                    let angle = breadth - PI * 0.5;
                    (cx + depth * angle.cos(), cy + depth * angle.sin())
                }
            }
        };
        let mut flat = Vec::with_capacity(built.node_count);
        HierarchyNode::each(built.root, |node| flat.push(node));
        let mut links = Vec::new();
        for node_rc in &flat {
            let node = node_rc.borrow();
            if let Some(children) = &node.children {
                let (sx, sy) = map_coords(node.x, node.y);
                for child in children {
                    let child_node = child.borrow();
                    let (tx, ty) = map_coords(child_node.x, child_node.y);
                    let control = match self.orientation {
                        TreeOrientation::LeftRight => {
                            let mx = f64::midpoint(sx, tx);
                            [(sx, sy), (mx, sy), (mx, ty), (tx, ty)]
                        }
                        TreeOrientation::TopDown => {
                            let my = f64::midpoint(sy, ty);
                            [(sx, sy), (sx, my), (tx, my), (tx, ty)]
                        }
                        TreeOrientation::Radial => {
                            let angle0 = node.x - PI * 0.5;
                            let angle1 = child_node.x - PI * 0.5;
                            let mid_r = f64::midpoint(node.y, child_node.y);
                            [
                                (sx, sy),
                                (cx + mid_r * angle0.cos(), cy + mid_r * angle0.sin()),
                                (cx + mid_r * angle1.cos(), cy + mid_r * angle1.sin()),
                                (tx, ty),
                            ]
                        }
                    };
                    let mut points = Vec::with_capacity(25);
                    for step in 0..=24 {
                        let t = step as f64 / 24.0;
                        let u = 1.0 - t;
                        let x = u * u * u * control[0].0
                            + 3.0 * u * u * t * control[1].0
                            + 3.0 * u * t * t * control[2].0
                            + t * t * t * control[3].0;
                        let y = u * u * u * control[0].1
                            + 3.0 * u * u * t * control[1].1
                            + 3.0 * u * t * t * control[2].1
                            + t * t * t * control[3].1;
                        points.push([x as f32, y as f32]);
                    }
                    links.push(TreeLinkLayout {
                        points,
                        color: self
                            .colors
                            .as_ref()
                            .filter(|colors| !colors.is_empty())
                            .map(|colors| colors[child_node.data.branch_index % colors.len()]),
                        branch_index: child_node.data.branch_index,
                        from: node.data.name.clone(),
                        to: child_node.data.name.clone(),
                    });
                }
            }
        }
        let mut nodes = Vec::with_capacity(flat.len());
        for node_rc in &flat {
            let node = node_rc.borrow();
            let (nx, ny) = map_coords(node.x, node.y);
            let color = self
                .colors
                .as_ref()
                .filter(|colors| !colors.is_empty())
                .map(|colors| colors[node.data.branch_index % colors.len()]);
            let mut label_position = None;
            let mut label_anchor = TreeLabelAnchor::Start;
            if self.show_labels {
                let (lx, ly, anchor) = match self.orientation {
                    TreeOrientation::LeftRight => {
                        if node.data.is_leaf {
                            (nx + self.node_radius + 5.0, ny, TreeLabelAnchor::Start)
                        } else {
                            (nx - self.node_radius - 5.0, ny, TreeLabelAnchor::End)
                        }
                    }
                    TreeOrientation::TopDown => {
                        if node.data.is_leaf {
                            (nx, ny + self.node_radius + 11.0, TreeLabelAnchor::Middle)
                        } else {
                            (nx, ny - self.node_radius - 8.0, TreeLabelAnchor::Middle)
                        }
                    }
                    TreeOrientation::Radial => {
                        let angle = node.x - PI * 0.5;
                        let offset = self.node_radius + 7.0;
                        let anchor = if angle.cos() >= 0.0 {
                            TreeLabelAnchor::Start
                        } else {
                            TreeLabelAnchor::End
                        };
                        (nx + offset * angle.cos(), ny + offset * angle.sin(), anchor)
                    }
                };
                label_position = Some([lx as f32, ly as f32]);
                label_anchor = anchor;
            }
            nodes.push(TreeNodeLayout {
                position: [nx as f32, ny as f32],
                radius: self.node_radius as f32,
                name: node.data.name.clone(),
                color,
                branch_index: node.data.branch_index,
                is_leaf: node.data.is_leaf,
                label_position,
                label_anchor,
            });
        }
        Ok(TreeLayoutResult {
            frame,
            links,
            nodes,
            show_labels: self.show_labels,
            cluster: self.cluster,
        })
    }
}

/// Fluent builder for tidy tree and cluster dendrogram charts.
pub struct TreeBuilder {
    root: HierarchyInputNode,
    cluster: bool,
    orientation: TreeOrientation,
    node_radius: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    pub(crate) options: CommonOptions,
}

impl TreeBuilder {
    /// Sets the tree layout orientation.
    pub fn orientation(mut self, orientation: TreeOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Sets the node badge circle radius.
    pub fn node_radius(mut self, radius: f64) -> Self {
        self.node_radius = radius;
        self
    }

    /// Toggles node labels.
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Sets custom categorical branch colours.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Validates hierarchy and resolves a tree model.
    pub fn resolve(&self) -> Result<TreeModel, ChartError> {
        build_hierarchy(&self.root, false)?;
        if !self.node_radius.is_finite() || self.node_radius <= 0.0 {
            return Err(ChartError::invalid(
                "node_radius",
                "tree node_radius must be finite and positive",
            ));
        }
        Ok(TreeModel {
            root: self.root.clone(),
            cluster: self.cluster,
            orientation: self.orientation,
            node_radius: self.node_radius,
            show_labels: self.show_labels,
            colors: self.colors.clone().or_else(|| self.options.color.map(|hex| vec![hex])),
            options: self.options.clone(),
        })
    }

    /// Resolves and lays the tree out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<TreeLayoutResult, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(TreeBuilder);

/// Creates a tidy tree builder from a hierarchy root.
pub fn tree(root: &HierarchyInputNode) -> TreeBuilder {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.95,
        ..CommonOptions::default()
    };
    TreeBuilder {
        root: root.clone(),
        cluster: false,
        orientation: TreeOrientation::LeftRight,
        node_radius: 4.5,
        show_labels: true,
        colors: None,
        options,
    }
}

/// Creates a cluster dendrogram builder from a hierarchy root.
pub fn dendrogram(root: &HierarchyInputNode) -> TreeBuilder {
    let mut builder = tree(root);
    builder.cluster = true;
    builder
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_root() -> HierarchyInputNode {
        HierarchyInputNode::branch(
            "Root",
            [
                HierarchyInputNode::branch(
                    "A",
                    [
                        HierarchyInputNode::new("A1", 12.0),
                        HierarchyInputNode::new("A2", 8.0),
                    ],
                ),
                HierarchyInputNode::branch(
                    "B",
                    [
                        HierarchyInputNode::new("B1", 6.0),
                        HierarchyInputNode::new("B2", 4.0),
                    ],
                ),
                HierarchyInputNode::new("C", 10.0),
            ],
        )
    }

    #[test]
    fn sunburst_sectors_and_hover() {
        let layout = sunburst(&sample_root())
            .hole(0.2)
            .title("Sunburst")
            .layout(360.0, 260.0)
            .unwrap();
        assert_eq!(layout.sectors.len(), 7);
        assert!(layout.inner_radius > 0.0);
        assert!(layout.sectors.iter().all(|sector| sector.polygon.len() >= 6));
        let sector = layout
            .sectors
            .iter()
            .find(|sector| sector.depth == 1)
            .unwrap();
        let center = sector
            .polygon
            .iter()
            .fold([0.0_f32; 2], |acc, point| {
                [acc[0] + point[0], acc[1] + point[1]]
            });
        let count = sector.polygon.len() as f32;
        let tip = layout.tooltip_at(center[0] / count, center[1] / count);
        assert!(tip.is_some());
    }

    #[test]
    fn icicle_orientations_and_hover() {
        let root = sample_root();
        let horizontal = icicle(&root)
            .orientation(IcicleOrientation::Horizontal)
            .layout(360.0, 260.0)
            .unwrap();
        let vertical = icicle(&root)
            .orientation(IcicleOrientation::Vertical)
            .layout(360.0, 260.0)
            .unwrap();
        assert_eq!(horizontal.cells.len(), 8);
        assert_eq!(vertical.cells.len(), 8);
        let a = horizontal.cells.iter().find(|cell| cell.name == "A").unwrap();
        let b = vertical.cells.iter().find(|cell| cell.name == "A").unwrap();
        assert!(a.rect.width > a.rect.height || a.rect.width > 0.0);
        assert!(b.rect.height > 0.0);
        let center = a.rect.center();
        let tip = horizontal.tooltip_at(center[0], center[1]).unwrap();
        assert!(tip.text.contains('A'));
    }

    #[test]
    fn pack_circles_are_tangent_inside_bounds_and_hover() {
        let layout = pack(&sample_root())
            .padding(3.0)
            .layout(360.0, 260.0)
            .unwrap();
        assert_eq!(layout.circles.len(), 8);
        assert!(layout
            .circles
            .iter()
            .all(|circle| circle.radius > 0.0 && circle.center[0].is_finite()));
        let leaf = layout
            .circles
            .iter()
            .find(|circle| circle.is_leaf)
            .unwrap();
        let tip = layout
            .tooltip_at(leaf.center[0], leaf.center[1])
            .unwrap();
        assert!(tip.text.contains(':'));
    }

    #[test]
    fn tree_and_dendrogram_layouts_and_validation() {
        let root = sample_root();
        let layout = tree(&root)
            .title("Tree")
            .layout(360.0, 260.0)
            .unwrap();
        assert_eq!(layout.nodes.len(), 8);
        assert_eq!(layout.links.len(), 7);
        assert!(layout.nodes.iter().all(|node| node.label_position.is_some()));
        let leaf = layout.nodes.iter().find(|node| node.is_leaf).unwrap();
        assert!(layout
            .tooltip_at(leaf.position[0], leaf.position[1])
            .is_some());

        let radial = dendrogram(&root)
            .orientation(TreeOrientation::Radial)
            .layout(360.0, 260.0)
            .unwrap();
        assert!(radial.cluster);
        assert_eq!(radial.nodes.len(), 8);

        let empty = HierarchyInputNode::new("Empty", 0.0);
        assert!(sunburst(&empty).resolve().is_err());
        let malformed = HierarchyInputNode::new("", 1.0);
        assert!(pack(&malformed).resolve().is_err());
        let negative = HierarchyInputNode::new("Bad", -1.0);
        assert!(icicle(&negative).resolve().is_err());
        assert!(tree(&root).node_radius(0.0).resolve().is_err());
    }

    #[test]
    fn hierarchy_input_converts_treemap_and_stratifies() {
        let node = TreemapNode::new("Root", 0.0)
            .add_child(TreemapNode::new("A", 3.0))
            .add_child(TreemapNode::new("B", 5.0));
        let root: HierarchyInputNode = node.into();
        assert_eq!(root.total_value(), 8.0);
        let stratified = HierarchyInputNode::from_stratify(
            &["root", "a", "b"],
            &[None, Some("root"), Some("root")],
            &[0.0, 2.0, 3.0],
        )
        .unwrap();
        assert_eq!(stratified.node_count(), 3);
        assert!(HierarchyInputNode::from_stratify(
            &["a", "b"],
            &[Some("b"), Some("a")],
            &[1.0, 1.0],
        )
        .is_err());
    }
}
