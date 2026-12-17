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
// crates/gpui-px/src/express/flow.rs
//! Pure flow builders and layouts: Sankey diagrams, chord diagrams and
//! force-directed networks.

use super::common::{CommonOptions, impl_common_builder};
use crate::d3::chord::{ChordLayout as ChordCore, RibbonGenerator};
use crate::d3::force::{
    ForceCenter, ForceCollide, ForceLink, ForceManyBody, Simulation, SimulationNode,
};
use crate::d3::sankey::{SankeyLayout as SankeyCore, SankeyLinkInput, SankeyNodeAlign};
use crate::px::ChartError;
use crate::px::layout::{
    FrameLayout, FrameRequest, LegendEntry, Rect, Tooltip, arc_points, format_tick, layout_frame,
    point_in_polygon, tooltip_at,
};
use std::collections::HashSet;
use std::f64::consts::PI;

const FLOW_PALETTE: [u32; 6] = [
    0x569cd6, 0xf29252, 0x6abe80, 0xc678dd, 0xe5c060, 0x58bebe,
];

fn flow_color(colors: Option<&[u32]>, primary: Option<u32>, index: usize) -> u32 {
    if let Some(colors) = colors.filter(|colors| !colors.is_empty()) {
        return colors[index % colors.len()];
    }
    if let Some(hex) = primary {
        return hex;
    }
    FLOW_PALETTE[index % FLOW_PALETTE.len()]
}

/// Horizontal label alignment for flow diagram annotations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowLabelAnchor {
    /// Label starts at its anchor.
    Start,
    /// Label is centered on its anchor.
    Middle,
    /// Label ends at its anchor.
    End,
}

fn check_size(width: f32, height: f32) -> Result<(), ChartError> {
    if width <= 0.0 || height <= 0.0 {
        return Err(ChartError::InvalidSize {
            reason: "width and height must be positive",
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Sankey
// ---------------------------------------------------------------------------

/// Horizontal column alignment strategy for Sankey nodes (`d3-sankey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SankeyNodeAlignment {
    /// Sources left, sinks right, intermediate nodes by depth (default).
    #[default]
    Justify,
    /// Align nodes by longest path from any source.
    Left,
    /// Align nodes by longest path to any sink.
    Right,
    /// Place sources left, sinks right, and center interior layers.
    Center,
}

impl From<SankeyNodeAlignment> for SankeyNodeAlign {
    fn from(align: SankeyNodeAlignment) -> Self {
        match align {
            SankeyNodeAlignment::Justify => SankeyNodeAlign::Justify,
            SankeyNodeAlignment::Left => SankeyNodeAlign::Left,
            SankeyNodeAlignment::Right => SankeyNodeAlign::Right,
            SankeyNodeAlignment::Center => SankeyNodeAlign::Center,
        }
    }
}

/// Colouring rule for Sankey flow links.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SankeyLinkColor {
    /// Inherit the source node's categorical colour (default).
    #[default]
    Source,
    /// Inherit the target node's categorical colour.
    Target,
    /// Colour each link independently from the categorical palette.
    Palette,
    /// Uniform `0xRRGGBB` colour for all links.
    Fixed(u32),
}

/// A resolved Sankey diagram ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct SankeyModel {
    /// Node labels.
    pub nodes: Vec<String>,
    /// `(source_index, target_index, value)` flows.
    pub links: Vec<(usize, usize, f64)>,
    /// Column alignment strategy.
    pub alignment: SankeyNodeAlignment,
    /// Node bar width in pixels.
    pub node_width: f64,
    /// Vertical padding between nodes in a layer.
    pub node_padding: f64,
    /// Relaxation iteration count.
    pub iterations: usize,
    /// Link colouring mode.
    pub link_color_mode: SankeyLinkColor,
    /// Optional categorical node colours.
    pub colors: Option<Vec<u32>>,
    /// Shared builder options.
    pub options: CommonOptions,
}

/// One laid-out Sankey node.
#[derive(Clone, Debug)]
pub struct SankeyNodeLayout {
    /// Input node index.
    pub index: usize,
    /// Node label.
    pub name: String,
    /// Node rectangle in local pixels.
    pub rect: Rect,
    /// Total through-flow value.
    pub value: f64,
    /// Longest path from a source.
    pub depth: usize,
    /// Assigned column.
    pub layer: usize,
    /// Resolved node colour.
    pub color: u32,
    /// Label anchor in local pixels.
    pub label_position: [f32; 2],
    /// Label alignment.
    pub label_anchor: FlowLabelAnchor,
}

/// One laid-out Sankey flow ribbon.
#[derive(Clone, Debug)]
pub struct SankeyLinkLayout {
    /// Source node index.
    pub source: usize,
    /// Target node index.
    pub target: usize,
    /// Source node label.
    pub source_name: String,
    /// Target node label.
    pub target_name: String,
    /// Flow value.
    pub value: f64,
    /// Ribbon outline in local pixels.
    pub polygon: Vec<[f32; 2]>,
    /// Resolved ribbon colour.
    pub color: u32,
    /// Ribbon stroke width in pixels.
    pub width: f32,
}

/// Pure layout of a Sankey diagram.
#[derive(Clone, Debug)]
pub struct SankeyLayout {
    /// Shared frame and title.
    pub frame: FrameLayout,
    /// Laid-out nodes.
    pub nodes: Vec<SankeyNodeLayout>,
    /// Laid-out links.
    pub links: Vec<SankeyLinkLayout>,
}

impl SankeyLayout {
    /// Hover tooltip for the node or ribbon under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        if let Some(node) = self.nodes.iter().rev().find(|node| node.rect.contains(x, y)) {
            return Some(tooltip_at(
                [x, y],
                format!("{}: {}", node.name, format_tick(node.value)),
                self.frame.size,
            ));
        }
        let link = self
            .links
            .iter()
            .rev()
            .find(|link| point_in_polygon(f64::from(x), f64::from(y), &link.polygon))?;
        Some(tooltip_at(
            [x, y],
            format!(
                "{} -> {}: {}",
                link.source_name,
                link.target_name,
                format_tick(link.value)
            ),
            self.frame.size,
        ))
    }
}

fn cubic(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    t: f64,
) -> (f64, f64) {
    let u = 1.0 - t;
    let x = u * u * u * p0.0
        + 3.0 * u * u * t * p1.0
        + 3.0 * u * t * t * p2.0
        + t * t * t * p3.0;
    let y = u * u * u * p0.1
        + 3.0 * u * u * t * p1.1
        + 3.0 * u * t * t * p2.1
        + t * t * t * p3.1;
    (x, y)
}

impl SankeyModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<SankeyLayout, ChartError> {
        check_size(width, height)?;
        let frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(self.options.title.as_deref(), None, None),
        );
        let plot = frame.plot;
        let pw = f64::from(plot.width);
        let ph = f64::from(plot.height);
        let pad_x = 24.0_f64.min(pw * 0.12);
        let pad_y = 18.0_f64.min(ph * 0.12);
        let link_inputs: Vec<SankeyLinkInput> = self
            .links
            .iter()
            .map(|&(source, target, value)| SankeyLinkInput {
                source: self.nodes[source].clone(),
                target: self.nodes[target].clone(),
                value,
            })
            .collect();
        let result = SankeyCore::new()
            .width(pw)
            .height(ph)
            .margins(pad_y, pad_x, pad_y, pad_x)
            .node_width(
                self.node_width
                    .min((pw - 2.0 * pad_x) * 0.35)
                    .max(2.0),
            )
            .node_padding(self.node_padding)
            .iterations(self.iterations)
            .node_align(self.alignment.into())
            .try_compute(&self.nodes, &link_inputs)
            .map_err(|_| {
                ChartError::invalid("links", "Sankey layout failed geometry validation")
            })?;
        let mid_x = f64::from(plot.x) + pw * 0.5;
        let colors = self.colors.as_deref();
        let nodes: Vec<SankeyNodeLayout> = result
            .nodes
            .iter()
            .map(|node| {
                let rect = Rect::new(
                    plot.x + node.x0 as f32,
                    plot.y + node.y0 as f32,
                    ((node.x1 - node.x0) as f32).max(2.0),
                    ((node.y1 - node.y0) as f32).max(2.0),
                );
                let source_side = node.x0 < mid_x;
                let label_position = if source_side {
                    [rect.right() + 6.0, rect.center()[1]]
                } else {
                    [rect.x - 6.0, rect.center()[1]]
                };
                SankeyNodeLayout {
                    index: node.index,
                    name: node.id.clone(),
                    rect,
                    value: node.value,
                    depth: node.depth,
                    layer: node.layer,
                    color: flow_color(colors, self.options.color, node.index),
                    label_position,
                    label_anchor: if source_side {
                        FlowLabelAnchor::Start
                    } else {
                        FlowLabelAnchor::End
                    },
                }
            })
            .collect();
        let mut links = Vec::new();
        for (link_index, link) in result.links.iter().enumerate() {
            if link.value <= 0.0 {
                continue;
            }
            let Some(source_node) = result.nodes.get(link.source) else {
                continue;
            };
            let Some(target_node) = result.nodes.get(link.target) else {
                continue;
            };
            let sx = f64::from(plot.x) + source_node.x1;
            let tx = f64::from(plot.x) + target_node.x0;
            let cx = f64::midpoint(sx, tx);
            let y0 = f64::from(plot.y) + link.y0;
            let y1 = f64::from(plot.y) + link.y1;
            let half = (link.width * 0.5).max(0.75);
            let top0 = (sx, y0 - half);
            let top3 = (tx, y1 - half);
            let bottom3 = (tx, y1 + half);
            let bottom0 = (sx, y0 + half);
            let mut polygon = Vec::with_capacity(52);
            let steps = 24usize;
            for step in 0..=steps {
                let t = step as f64 / steps as f64;
                let point = cubic(
                    top0,
                    (cx, top0.1),
                    (cx, top3.1),
                    top3,
                    t,
                );
                polygon.push([point.0 as f32, point.1 as f32]);
            }
            for step in (0..=steps).rev() {
                let t = step as f64 / steps as f64;
                let point = cubic(
                    bottom3,
                    (cx, bottom3.1),
                    (cx, bottom0.1),
                    bottom0,
                    t,
                );
                polygon.push([point.0 as f32, point.1 as f32]);
            }
            let color = match self.link_color_mode {
                SankeyLinkColor::Source => {
                    flow_color(colors, self.options.color, link.source)
                }
                SankeyLinkColor::Target => {
                    flow_color(colors, self.options.color, link.target)
                }
                SankeyLinkColor::Palette => {
                    flow_color(colors, self.options.color, link_index)
                }
                SankeyLinkColor::Fixed(hex) => hex,
            };
            links.push(SankeyLinkLayout {
                source: link.source,
                target: link.target,
                source_name: self.nodes[link.source].clone(),
                target_name: self.nodes[link.target].clone(),
                value: link.value,
                polygon,
                color,
                width: (link.width as f32).max(1.5),
            });
        }
        Ok(SankeyLayout { frame, nodes, links })
    }
}

/// Fluent builder for Sankey flow diagrams.
pub struct SankeyChart {
    nodes: Vec<String>,
    links: Vec<(usize, usize, f64)>,
    alignment: SankeyNodeAlignment,
    node_width: f64,
    node_padding: f64,
    iterations: usize,
    link_color_mode: SankeyLinkColor,
    colors: Option<Vec<u32>>,
    pub(crate) options: CommonOptions,
}

impl SankeyChart {
    /// Sets horizontal node column alignment.
    pub fn node_alignment(mut self, alignment: SankeyNodeAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Alias for [`Self::node_alignment`].
    pub fn align(self, alignment: SankeyNodeAlignment) -> Self {
        self.node_alignment(alignment)
    }

    /// Sets Sankey node bar width in pixels (`> 0.0`).
    pub fn node_width(mut self, width: f64) -> Self {
        self.node_width = width;
        self
    }

    /// Sets vertical padding between nodes in the same column (`>= 0.0`).
    pub fn node_padding(mut self, padding: f64) -> Self {
        self.node_padding = padding;
        self
    }

    /// Sets relaxation iteration count.
    pub fn iterations(mut self, iterations: usize) -> Self {
        self.iterations = iterations;
        self
    }

    /// Configures link colouring.
    pub fn link_color_mode(mut self, mode: SankeyLinkColor) -> Self {
        self.link_color_mode = mode;
        self
    }

    /// Sets custom categorical node colours.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Validates nodes and links and resolves a Sankey model.
    pub fn resolve(&self) -> Result<SankeyModel, ChartError> {
        if self.nodes.is_empty() {
            return Err(ChartError::EmptyData { field: "nodes" });
        }
        if self.links.is_empty() {
            return Err(ChartError::EmptyData { field: "links" });
        }
        let mut seen = HashSet::with_capacity(self.nodes.len());
        for name in &self.nodes {
            if name.trim().is_empty() {
                return Err(ChartError::invalid(
                    "nodes",
                    "Sankey node names must not be empty",
                ));
            }
            if !seen.insert(name.as_str()) {
                return Err(ChartError::invalid(
                    "nodes",
                    "Sankey node names must be unique",
                ));
            }
        }
        if !self.node_width.is_finite() || self.node_width <= 0.0 {
            return Err(ChartError::invalid(
                "node_width",
                "Sankey node_width must be finite and positive",
            ));
        }
        if !self.node_padding.is_finite() || self.node_padding < 0.0 {
            return Err(ChartError::invalid(
                "node_padding",
                "Sankey node_padding must be finite and non-negative",
            ));
        }
        let n = self.nodes.len();
        let mut total_flow = 0.0_f64;
        for &(source, target, value) in &self.links {
            if source >= n || target >= n {
                return Err(ChartError::invalid(
                    "links",
                    "Sankey link endpoint index is out of bounds",
                ));
            }
            if !value.is_finite() || value < 0.0 {
                return Err(ChartError::invalid(
                    "links",
                    "Sankey link values must be finite and non-negative",
                ));
            }
            total_flow += value;
        }
        if total_flow <= 0.0 {
            return Err(ChartError::invalid(
                "links",
                "Sankey links must sum to a positive total flow",
            ));
        }
        Ok(SankeyModel {
            nodes: self.nodes.clone(),
            links: self.links.clone(),
            alignment: self.alignment,
            node_width: self.node_width,
            node_padding: self.node_padding,
            iterations: self.iterations,
            link_color_mode: self.link_color_mode,
            colors: self.colors.clone(),
            options: self.options.clone(),
        })
    }

    /// Resolves and lays the Sankey diagram out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<SankeyLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(SankeyChart);

/// Creates a Sankey flow diagram builder from node labels and
/// `(source_index, target_index, value)` links.
pub fn sankey<S: AsRef<str>>(nodes: &[S], links: &[(usize, usize, f64)]) -> SankeyChart {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.45,
        ..CommonOptions::default()
    };
    SankeyChart {
        nodes: nodes.iter().map(|node| node.as_ref().to_string()).collect(),
        links: links.to_vec(),
        alignment: SankeyNodeAlignment::Justify,
        node_width: 16.0,
        node_padding: 12.0,
        iterations: 8,
        link_color_mode: SankeyLinkColor::Source,
        colors: None,
        options,
    }
}

// ---------------------------------------------------------------------------
// Chord
// ---------------------------------------------------------------------------

/// A resolved chord diagram ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct ChordModel {
    /// Group labels.
    pub labels: Vec<String>,
    /// Square flow matrix.
    pub matrix: Vec<Vec<f64>>,
    /// Directed chord mode with arrowheads.
    pub directed: bool,
    /// Transpose matrix orientation.
    pub transpose: bool,
    /// Angular padding in radians between group arcs.
    pub pad_angle: f64,
    /// Optional categorical group colours.
    pub colors: Option<Vec<u32>>,
    /// Shared builder options.
    pub options: CommonOptions,
}

/// One laid-out chord ribbon.
#[derive(Clone, Debug)]
pub struct ChordRibbonLayout {
    /// Source group index.
    pub source: usize,
    /// Target group index.
    pub target: usize,
    /// Source group label.
    pub source_label: String,
    /// Target group label.
    pub target_label: String,
    /// Flow value.
    pub value: f64,
    /// Ribbon outline in local pixels.
    pub polygon: Vec<[f32; 2]>,
    /// Resolved ribbon colour.
    pub color: u32,
}

/// One laid-out outer group arc.
#[derive(Clone, Debug)]
pub struct ChordGroupLayout {
    /// Group index.
    pub index: usize,
    /// Group label.
    pub label: String,
    /// Start angle in radians.
    pub start_angle: f64,
    /// End angle in radians.
    pub end_angle: f64,
    /// Total group flow.
    pub value: f64,
    /// Arc polygon in local pixels.
    pub polygon: Vec<[f32; 2]>,
    /// Resolved arc colour.
    pub color: u32,
    /// Label anchor in local pixels.
    pub label_position: [f32; 2],
    /// Label alignment.
    pub label_anchor: FlowLabelAnchor,
}

/// Pure layout of a chord diagram.
#[derive(Clone, Debug)]
pub struct ChordLayout {
    /// Shared frame and title.
    pub frame: FrameLayout,
    /// Chart centre in local pixels.
    pub center: [f32; 2],
    /// Outer group arc radius.
    pub outer_radius: f32,
    /// Ribbon radius.
    pub inner_radius: f32,
    /// Whether chords are directed.
    pub directed: bool,
    /// Laid-out ribbons.
    pub ribbons: Vec<ChordRibbonLayout>,
    /// Laid-out outer group arcs.
    pub groups: Vec<ChordGroupLayout>,
}

impl ChordLayout {
    /// Hover tooltip for the group arc or ribbon under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        if let Some(group) = self
            .groups
            .iter()
            .rev()
            .find(|group| point_in_polygon(f64::from(x), f64::from(y), &group.polygon))
        {
            return Some(tooltip_at(
                [x, y],
                format!("{}: {}", group.label, format_tick(group.value)),
                self.frame.size,
            ));
        }
        let ribbon = self.ribbons.iter().rev().find(|ribbon| {
            point_in_polygon(f64::from(x), f64::from(y), &ribbon.polygon)
        })?;
        let arrow = if self.directed { "->" } else { "<->" };
        Some(tooltip_at(
            [x, y],
            format!(
                "{} {arrow} {}: {}",
                ribbon.source_label,
                ribbon.target_label,
                format_tick(ribbon.value)
            ),
            self.frame.size,
        ))
    }
}

impl ChordModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<ChordLayout, ChartError> {
        check_size(width, height)?;
        let frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(self.options.title.as_deref(), None, None),
        );
        let plot = frame.plot;
        let center = plot.center();
        let cx = f64::from(center[0]);
        let cy = f64::from(center[1]);
        let outer_r = (f64::from(plot.width.min(plot.height)) * 0.5 - 42.0).max(20.0);
        let arc_thickness = (outer_r * 0.10).clamp(8.0, 18.0);
        let inner_r = (outer_r - arc_thickness - 2.0).max(10.0);
        let mut core = ChordCore::new().pad_angle(self.pad_angle);
        if self.directed {
            core = core.directed();
        }
        if self.transpose {
            core = core.transpose();
        }
        let result = core.try_compute(&self.matrix).map_err(|_| {
            ChartError::invalid("matrix", "chord matrix failed validation")
        })?;
        let colors = self.colors.as_deref();
        let ribbon_gen = RibbonGenerator::new(inner_r)
            .center(cx, cy)
            .arrow_head_radius(if self.directed {
                (inner_r * 0.08).clamp(4.0, 10.0)
            } else {
                0.0
            });
        let ribbons: Vec<ChordRibbonLayout> = result
            .chords
            .iter()
            .map(|chord| ChordRibbonLayout {
                source: chord.source.index,
                target: chord.target.index,
                source_label: self.labels[chord.source.index].clone(),
                target_label: self.labels[chord.target.index].clone(),
                value: chord.source.value,
                polygon: ribbon_gen
                    .ribbon_polygon(chord)
                    .into_iter()
                    .map(|(x, y)| [x as f32, y as f32])
                    .collect(),
                color: flow_color(colors, self.options.color, chord.source.index),
            })
            .collect();
        let groups: Vec<ChordGroupLayout> = result
            .groups
            .iter()
            .map(|group| {
                let mid_angle = f64::midpoint(group.start_angle, group.end_angle) - PI * 0.5;
                let label_r = outer_r + 12.0;
                let label_position = [
                    (cx + label_r * mid_angle.cos()) as f32,
                    (cy + label_r * mid_angle.sin()) as f32,
                ];
                let cos = mid_angle.cos();
                let label_anchor = if cos > 0.2 {
                    FlowLabelAnchor::Start
                } else if cos < -0.2 {
                    FlowLabelAnchor::End
                } else {
                    FlowLabelAnchor::Middle
                };
                ChordGroupLayout {
                    index: group.index,
                    label: self.labels[group.index].clone(),
                    start_angle: group.start_angle,
                    end_angle: group.end_angle,
                    value: group.value,
                    polygon: arc_points(
                        center,
                        (inner_r + 2.0) as f32,
                        outer_r as f32,
                        group.start_angle,
                        group.end_angle,
                    ),
                    color: flow_color(colors, self.options.color, group.index),
                    label_position,
                    label_anchor,
                }
            })
            .collect();
        Ok(ChordLayout {
            frame,
            center,
            outer_radius: outer_r as f32,
            inner_radius: inner_r as f32,
            directed: self.directed,
            ribbons,
            groups,
        })
    }
}

/// Fluent builder for circular chord diagrams.
pub struct ChordChart {
    labels: Vec<String>,
    matrix: Vec<Vec<f64>>,
    directed: bool,
    transpose: bool,
    pad_angle: f64,
    colors: Option<Vec<u32>>,
    pub(crate) options: CommonOptions,
}

impl ChordChart {
    /// Enables directed chords with directional arrowheads.
    pub fn directed(mut self, directed: bool) -> Self {
        self.directed = directed;
        self
    }

    /// Transposes the flow matrix orientation.
    pub fn transpose(mut self, transpose: bool) -> Self {
        self.transpose = transpose;
        self
    }

    /// Sets angular padding in radians between outer group arcs.
    pub fn pad_angle(mut self, angle: f64) -> Self {
        self.pad_angle = angle;
        self
    }

    /// Sets custom categorical group colours.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Validates the flow matrix and resolves a chord model.
    pub fn resolve(&self) -> Result<ChordModel, ChartError> {
        if self.labels.is_empty() {
            return Err(ChartError::EmptyData { field: "labels" });
        }
        if self.matrix.is_empty() {
            return Err(ChartError::EmptyData { field: "matrix" });
        }
        if self.labels.len() != self.matrix.len() {
            return Err(ChartError::LengthMismatch {
                x_field: "labels",
                y_field: "matrix",
                x_len: self.labels.len(),
                y_len: self.matrix.len(),
            });
        }
        let n = self.matrix.len();
        let mut total_flow = 0.0_f64;
        for row in &self.matrix {
            if row.len() != n {
                return Err(ChartError::LengthMismatch {
                    x_field: "matrix",
                    y_field: "matrix.row",
                    x_len: n,
                    y_len: row.len(),
                });
            }
            if row.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid(
                    "matrix",
                    "chord matrix values must be finite",
                ));
            }
            if row.iter().any(|&value| value < 0.0) {
                return Err(ChartError::invalid(
                    "matrix",
                    "chord matrix values must be non-negative",
                ));
            }
            total_flow += row.iter().sum::<f64>();
        }
        if total_flow <= 0.0 {
            return Err(ChartError::invalid(
                "matrix",
                "chord matrix must contain a positive total flow",
            ));
        }
        if !self.pad_angle.is_finite() || self.pad_angle < 0.0 {
            return Err(ChartError::invalid(
                "pad_angle",
                "chord pad_angle must be finite and non-negative",
            ));
        }
        Ok(ChordModel {
            labels: self.labels.clone(),
            matrix: self.matrix.clone(),
            directed: self.directed,
            transpose: self.transpose,
            pad_angle: self.pad_angle,
            colors: self.colors.clone(),
            options: self.options.clone(),
        })
    }

    /// Resolves and lays the chord diagram out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<ChordLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(ChordChart);

/// Creates a circular chord diagram builder from group labels and a square flow matrix.
pub fn chord<S: AsRef<str>>(labels: &[S], matrix: &[Vec<f64>]) -> ChordChart {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.65,
        ..CommonOptions::default()
    };
    ChordChart {
        labels: labels
            .iter()
            .map(|label| label.as_ref().to_string())
            .collect(),
        matrix: matrix.to_vec(),
        directed: false,
        transpose: false,
        pad_angle: 0.04,
        colors: None,
        options,
    }
}

// ---------------------------------------------------------------------------
// Network
// ---------------------------------------------------------------------------

/// A resolved force-directed network ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct NetworkModel {
    /// Node labels.
    pub nodes: Vec<String>,
    /// `(source_index, target_index)` edges.
    pub edges: Vec<(usize, usize)>,
    /// Optional per-node group indices.
    pub node_groups: Option<Vec<usize>>,
    /// Optional per-node radii in pixels.
    pub node_sizes: Option<Vec<f64>>,
    /// Optional per-edge weights.
    pub edge_weights: Option<Vec<f64>>,
    /// Optional explicit `(x, y)` node positions.
    pub node_positions: Option<Vec<(f64, f64)>>,
    /// Force-simulation tick count.
    pub iterations: usize,
    /// Target spring link distance.
    pub link_distance: f64,
    /// Many-body charge strength.
    pub charge_strength: f64,
    /// Draw node labels.
    pub show_labels: bool,
    /// Optional categorical node colours.
    pub colors: Option<Vec<u32>>,
    /// Shared builder options.
    pub options: CommonOptions,
}

/// One laid-out network node.
#[derive(Clone, Debug)]
pub struct NetworkNodeLayout {
    /// Node index.
    pub index: usize,
    /// Node label.
    pub label: String,
    /// Node center in local pixels.
    pub position: [f32; 2],
    /// Node radius in pixels.
    pub radius: f32,
    /// Categorical group index.
    pub group: usize,
    /// Resolved node colour.
    pub color: u32,
    /// Label anchor in local pixels, when labels are shown.
    pub label_position: Option<[f32; 2]>,
}

/// One laid-out network edge.
#[derive(Clone, Debug)]
pub struct NetworkEdgeLayout {
    /// Source node index.
    pub source: usize,
    /// Target node index.
    pub target: usize,
    /// Source node label.
    pub source_label: String,
    /// Target node label.
    pub target_label: String,
    /// Line endpoints in local pixels.
    pub from: [f32; 2],
    /// Line endpoints in local pixels.
    pub to: [f32; 2],
    /// Resolved stroke width.
    pub width: f32,
    /// Edge weight, when supplied.
    pub weight: Option<f64>,
}

/// Pure layout of a force-directed network.
#[derive(Clone, Debug)]
pub struct NetworkLayout {
    /// Shared frame, title and legend.
    pub frame: FrameLayout,
    /// Laid-out nodes.
    pub nodes: Vec<NetworkNodeLayout>,
    /// Laid-out edges.
    pub edges: Vec<NetworkEdgeLayout>,
    /// Whether node labels should be drawn.
    pub show_labels: bool,
    /// Legend swatch colours (parallel to `frame.legend` slots).
    pub legend_colors: Vec<u32>,
}

fn point_segment_distance(px: f32, py: f32, a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let length_sq = dx * dx + dy * dy;
    if length_sq <= f32::EPSILON {
        return (a[0] - px).hypot(a[1] - py);
    }
    let t = (((px - a[0]) * dx + (py - a[1]) * dy) / length_sq).clamp(0.0, 1.0);
    let cx = a[0] + t * dx;
    let cy = a[1] + t * dy;
    (cx - px).hypot(cy - py)
}

impl NetworkLayout {
    /// Hover tooltip for the node or edge under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        if let Some(node) = self.nodes.iter().rev().find(|node| {
            (node.position[0] - x).hypot(node.position[1] - y) <= node.radius + 3.0
        }) {
            let text = if self.frame.legend.is_some() {
                format!("{} (group {})", node.label, node.group)
            } else {
                node.label.clone()
            };
            return Some(tooltip_at([x, y], text, self.frame.size));
        }
        let edge = self.edges.iter().find(|edge| {
            point_segment_distance(x, y, edge.from, edge.to) <= 5.0
        })?;
        let text = match edge.weight {
            Some(weight) => format!(
                "{} — {}: {}",
                edge.source_label,
                edge.target_label,
                format_tick(weight)
            ),
            None => format!("{} — {}", edge.source_label, edge.target_label),
        };
        Some(tooltip_at([x, y], text, self.frame.size))
    }
}

impl NetworkModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<NetworkLayout, ChartError> {
        check_size(width, height)?;
        let n = self.nodes.len();
        let radii: Vec<f64> = self
            .node_sizes
            .clone()
            .unwrap_or_else(|| vec![7.0; n]);
        let colors = self.colors.as_deref();
        let mut unique_groups = Vec::new();
        let mut legend_entries = Vec::new();
        let mut legend_colors = Vec::new();
        if let Some(groups) = &self.node_groups {
            for &group in groups {
                if !unique_groups.contains(&group) {
                    unique_groups.push(group);
                }
            }
            unique_groups.sort_unstable();
            if self.options.show_legend {
                for (slot, &group) in unique_groups.iter().enumerate() {
                    legend_entries.push(LegendEntry {
                        label: format!("Group {group}"),
                        series: slot,
                    });
                    legend_colors.push(flow_color(colors, self.options.color, group));
                }
            }
        }
        let frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(self.options.title.as_deref(), None, None)
                .legend(&legend_entries, self.options.legend_position),
        );
        let raw_coords: Vec<(f64, f64)> = if let Some(positions) = &self.node_positions {
            positions.clone()
        } else {
            let sim_nodes: Vec<_> = (0..n).map(SimulationNode::unpositioned).collect();
            let collide_radii: Vec<f64> = radii.iter().map(|radius| radius + 4.0).collect();
            let many_body = ForceManyBody::barnes_hut()
                .try_strength(self.charge_strength)
                .map_err(|_| {
                    ChartError::invalid("charge_strength", "invalid many-body charge strength")
                })?;
            let link_force = ForceLink::try_new_for_nodes(self.edges.clone(), n)
                .map_err(|_| ChartError::invalid("edges", "invalid network edge indices"))?
                .distance(self.link_distance);
            let collide = ForceCollide::new().radii(collide_radii);
            let mut sim = Simulation::new(sim_nodes)
                .force(Box::new(many_body))
                .force(Box::new(link_force))
                .force(Box::new(ForceCenter::new(0.0, 0.0)))
                .force(Box::new(collide));
            for _ in 0..self.iterations {
                sim.tick();
            }
            sim.nodes
                .iter()
                .map(|node| {
                    let node = node.borrow();
                    (node.x, node.y)
                })
                .collect()
        };
        let plot = frame.plot;
        let pw = f64::from(plot.width);
        let ph = f64::from(plot.height);
        let pad = 34.0_f64.min(pw.min(ph) * 0.18);
        let avail_w = (pw - 2.0 * pad).max(16.0);
        let avail_h = (ph - 2.0 * pad).max(16.0);
        let (min_x, max_x, min_y, max_y) = raw_coords.iter().fold(
            (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ),
            |(x0, x1, y0, y1), &(x, y)| (x0.min(x), x1.max(x), y0.min(y), y1.max(y)),
        );
        let span_x = max_x - min_x;
        let span_y = max_y - min_y;
        let screen_pts: Vec<(f64, f64)> = raw_coords
            .iter()
            .map(|&(x, y)| {
                let sx = if n == 1 || span_x <= 1e-9 {
                    f64::from(plot.center()[0])
                } else {
                    f64::from(plot.x) + pad + ((x - min_x) / span_x) * avail_w
                };
                let sy = if n == 1 || span_y <= 1e-9 {
                    f64::from(plot.center()[1])
                } else {
                    f64::from(plot.y) + pad + ((y - min_y) / span_y) * avail_h
                };
                (sx, sy)
            })
            .collect();
        let (weight_lo, weight_hi) = if let Some(weights) = self.edge_weights.as_ref().filter(|w| !w.is_empty()) {
            let lo = weights.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = weights
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            (lo, hi)
        } else {
            (1.0, 1.0)
        };
        let mut edges = Vec::with_capacity(self.edges.len());
        for (edge_index, &(u, v)) in self.edges.iter().enumerate() {
            let weight = self
                .edge_weights
                .as_ref()
                .and_then(|weights| weights.get(edge_index).copied());
            let stroke = match weight {
                Some(weight) => {
                    let t = if (weight_hi - weight_lo).abs() <= f64::EPSILON {
                        0.5
                    } else {
                        ((weight - weight_lo) / (weight_hi - weight_lo)).clamp(0.0, 1.0)
                    };
                    1.0 + t as f32 * 3.5
                }
                None => 1.4,
            };
            edges.push(NetworkEdgeLayout {
                source: u,
                target: v,
                source_label: self.nodes[u].clone(),
                target_label: self.nodes[v].clone(),
                from: [screen_pts[u].0 as f32, screen_pts[u].1 as f32],
                to: [screen_pts[v].0 as f32, screen_pts[v].1 as f32],
                width: stroke,
                weight,
            });
        }
        let nodes: Vec<NetworkNodeLayout> = screen_pts
            .iter()
            .enumerate()
            .map(|(index, &(px, py))| {
                let group = self
                    .node_groups
                    .as_ref()
                    .map_or(0, |groups| groups[index]);
                let radius = radii[index].clamp(2.5, 28.0) as f32;
                let x = px as f32;
                let y = py as f32;
                NetworkNodeLayout {
                    index,
                    label: self.nodes[index].clone(),
                    position: [x, y],
                    radius,
                    group,
                    color: flow_color(colors, self.options.color, group),
                    label_position: self
                        .show_labels
                        .then_some([x, (y - radius - 7.0).max(8.0)]),
                }
            })
            .collect();
        Ok(NetworkLayout {
            frame,
            nodes,
            edges,
            show_labels: self.show_labels,
            legend_colors,
        })
    }
}

/// Fluent builder for force-directed network graphs.
pub struct NetworkChart {
    nodes: Vec<String>,
    edges: Vec<(usize, usize)>,
    node_groups: Option<Vec<usize>>,
    node_sizes: Option<Vec<f64>>,
    edge_weights: Option<Vec<f64>>,
    node_positions: Option<Vec<(f64, f64)>>,
    iterations: usize,
    link_distance: f64,
    charge_strength: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    pub(crate) options: CommonOptions,
}

impl NetworkChart {
    /// Assigns categorical group indices per node for colour encoding.
    pub fn node_groups(mut self, groups: &[usize]) -> Self {
        self.node_groups = Some(groups.to_vec());
        self.options.show_legend = true;
        self
    }

    /// Assigns explicit node radii in pixels (`> 0.0`).
    pub fn node_sizes(mut self, sizes: &[f64]) -> Self {
        self.node_sizes = Some(sizes.to_vec());
        self
    }

    /// Assigns scalar edge weights controlling edge stroke width.
    pub fn edge_weights(mut self, weights: &[f64]) -> Self {
        self.edge_weights = Some(weights.to_vec());
        self
    }

    /// Supplies explicit `(x, y)` positions instead of running force ticks.
    pub fn node_positions(mut self, positions: &[(f64, f64)]) -> Self {
        self.node_positions = Some(positions.to_vec());
        self
    }

    /// Sets force-simulation tick count (default `140`).
    pub fn iterations(mut self, iterations: usize) -> Self {
        self.iterations = iterations;
        self
    }

    /// Sets target spring link distance (default `42.0`).
    pub fn link_distance(mut self, distance: f64) -> Self {
        self.link_distance = distance;
        self
    }

    /// Sets many-body charge strength (negative = repulsion, default `-45.0`).
    pub fn charge_strength(mut self, strength: f64) -> Self {
        self.charge_strength = strength;
        self
    }

    /// Toggles node text labels (default `true`).
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Sets custom categorical node colours.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Validates graph inputs and resolves a network model.
    pub fn resolve(&self) -> Result<NetworkModel, ChartError> {
        if self.nodes.is_empty() {
            return Err(ChartError::EmptyData { field: "nodes" });
        }
        let n = self.nodes.len();
        for &(source, target) in &self.edges {
            if source >= n || target >= n {
                return Err(ChartError::invalid(
                    "edges",
                    "network edge endpoint index is out of bounds",
                ));
            }
        }
        if let Some(groups) = &self.node_groups
            && groups.len() != n
        {
            return Err(ChartError::LengthMismatch {
                x_field: "nodes",
                y_field: "node_groups",
                x_len: n,
                y_len: groups.len(),
            });
        }
        if let Some(sizes) = &self.node_sizes {
            if sizes.len() != n {
                return Err(ChartError::LengthMismatch {
                    x_field: "nodes",
                    y_field: "node_sizes",
                    x_len: n,
                    y_len: sizes.len(),
                });
            }
            if sizes.iter().any(|size| !size.is_finite()) {
                return Err(ChartError::invalid(
                    "node_sizes",
                    "network node_sizes must be finite",
                ));
            }
            if sizes.iter().any(|&size| size <= 0.0) {
                return Err(ChartError::invalid(
                    "node_sizes",
                    "network node_sizes must be positive",
                ));
            }
        }
        if let Some(weights) = &self.edge_weights {
            if weights.len() != self.edges.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "edges",
                    y_field: "edge_weights",
                    x_len: self.edges.len(),
                    y_len: weights.len(),
                });
            }
            if weights.iter().any(|weight| !weight.is_finite()) {
                return Err(ChartError::invalid(
                    "edge_weights",
                    "network edge_weights must be finite",
                ));
            }
            if weights.iter().any(|&weight| weight < 0.0) {
                return Err(ChartError::invalid(
                    "edge_weights",
                    "network edge_weights must be non-negative",
                ));
            }
        }
        if let Some(positions) = &self.node_positions {
            if positions.len() != n {
                return Err(ChartError::LengthMismatch {
                    x_field: "nodes",
                    y_field: "node_positions",
                    x_len: n,
                    y_len: positions.len(),
                });
            }
            if positions
                .iter()
                .any(|&(x, y)| !x.is_finite() || !y.is_finite())
            {
                return Err(ChartError::invalid(
                    "node_positions",
                    "network node_positions must be finite",
                ));
            }
        }
        if !self.link_distance.is_finite() || self.link_distance <= 0.0 {
            return Err(ChartError::invalid(
                "link_distance",
                "network link_distance must be finite and positive",
            ));
        }
        if !self.charge_strength.is_finite() {
            return Err(ChartError::invalid(
                "charge_strength",
                "network charge_strength must be finite",
            ));
        }
        Ok(NetworkModel {
            nodes: self.nodes.clone(),
            edges: self.edges.clone(),
            node_groups: self.node_groups.clone(),
            node_sizes: self.node_sizes.clone(),
            edge_weights: self.edge_weights.clone(),
            node_positions: self.node_positions.clone(),
            iterations: self.iterations,
            link_distance: self.link_distance,
            charge_strength: self.charge_strength,
            show_labels: self.show_labels,
            colors: self.colors.clone(),
            options: self.options.clone(),
        })
    }

    /// Resolves and lays the network out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<NetworkLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(NetworkChart);

/// Creates a force-directed network builder from node labels and `(source, target)` edges.
pub fn network<S: AsRef<str>>(nodes: &[S], edges: &[(usize, usize)]) -> NetworkChart {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.92,
        ..CommonOptions::default()
    };
    NetworkChart {
        nodes: nodes
            .iter()
            .map(|node| node.as_ref().to_string())
            .collect(),
        edges: edges.to_vec(),
        node_groups: None,
        node_sizes: None,
        edge_weights: None,
        node_positions: None,
        iterations: 140,
        link_distance: 42.0,
        charge_strength: -45.0,
        show_labels: true,
        colors: None,
        options,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink_nodes() -> Vec<&'static str> {
        vec!["Inputs", "Build", "Test", "Ship", "Loss"]
    }

    fn sink_links() -> Vec<(usize, usize, f64)> {
        vec![
            (0, 1, 40.0),
            (0, 2, 12.0),
            (1, 2, 18.0),
            (1, 3, 22.0),
            (2, 3, 20.0),
            (2, 4, 8.0),
        ]
    }

    #[test]
    fn sankey_layout_nodes_links_and_hover() {
        let layout = sankey(&sink_nodes(), &sink_links())
            .title("Sankey")
            .colors(&[0x4c78a8, 0xf58518, 0x54a24b, 0xe45756, 0x72b7b2])
            .layout(420.0, 280.0)
            .unwrap();
        assert_eq!(layout.nodes.len(), 5);
        assert_eq!(layout.links.len(), 6);
        assert!(layout.nodes.iter().all(|node| node.rect.width > 0.0));
        assert!(layout.links.iter().all(|link| link.polygon.len() >= 4));
        let node = layout.nodes.iter().find(|node| node.name == "Build").unwrap();
        let center = node.rect.center();
        let tip = layout.tooltip_at(center[0], center[1]).unwrap();
        assert!(tip.text.contains("Build"));
        let link = &layout.links[0];
        let sample = link.polygon[link.polygon.len() / 2];
        assert!(layout.tooltip_at(sample[0], sample[1]).is_some());
        assert!(sankey(&["a", "a"], &[(0, 1, 1.0)]).resolve().is_err());
        assert!(sankey(&["a", "b"], &[(0, 1, -1.0)]).resolve().is_err());
        assert!(sankey(&["a", "b"], &[(0, 1, 0.0)]).resolve().is_err());
        assert!(sankey(&sink_nodes(), &sink_links())
            .node_width(0.0)
            .resolve()
            .is_err());
    }

    #[test]
    fn chord_layout_ribbons_groups_and_hover() {
        let labels = ["A", "B", "C", "D"];
        let matrix = vec![
            vec![0.0, 6.0, 2.0, 0.0],
            vec![4.0, 0.0, 3.0, 1.0],
            vec![1.0, 2.0, 0.0, 4.0],
            vec![0.0, 1.0, 3.0, 0.0],
        ];
        let layout = chord(&labels, &matrix)
            .title("Chord")
            .layout(400.0, 300.0)
            .unwrap();
        assert_eq!(layout.groups.len(), 4);
        assert!(!layout.ribbons.is_empty());
        let group = &layout.groups[0];
        let mid = group.polygon[group.polygon.len() / 2];
        assert!(layout.tooltip_at(mid[0], mid[1]).is_some());
        let ribbon = layout
            .ribbons
            .iter()
            .find(|ribbon| ribbon.source == 0 && ribbon.target == 1)
            .unwrap();
        let center = ribbon.polygon.iter().fold([0.0_f32; 2], |acc, point| {
            [acc[0] + point[0], acc[1] + point[1]]
        });
        let count = ribbon.polygon.len() as f32;
        let tip = layout
            .tooltip_at(center[0] / count, center[1] / count)
            .unwrap();
        assert!(tip.text.contains("A"));
        let directed = chord(&labels, &matrix)
            .directed(true)
            .pad_angle(0.08)
            .layout(400.0, 300.0)
            .unwrap();
        assert!(directed.directed);
        let tip = directed
            .tooltip_at(center[0] / count, center[1] / count)
            .unwrap_or_else(|| directed.tooltip_at(mid[0], mid[1]).unwrap());
        assert!(tip.text.contains("->") || tip.text.contains('<'));
        assert!(chord(&labels, &[vec![1.0, 2.0], vec![3.0, 4.0]])
            .resolve()
            .is_err());
        assert!(
            chord(&["A", "B"], &[vec![0.0, -1.0], vec![0.0, 0.0]])
                .resolve()
                .is_err()
        );
    }

    #[test]
    fn network_force_is_deterministic_and_hovers() {
        let nodes = [
            "hub", "alpha", "beta", "gamma", "delta", "epsilon", "zeta",
        ];
        let edges = [
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 4),
            (2, 5),
            (3, 6),
            (4, 5),
        ];
        let groups = [0, 1, 1, 2, 1, 2, 2];
        let sizes: Vec<f64> = (0..nodes.len()).map(|i| 6.0 + i as f64).collect();
        let weights = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        let layout = network(&nodes, &edges)
            .node_groups(&groups)
            .node_sizes(&sizes)
            .edge_weights(&weights)
            .title("Network")
            .layout(420.0, 300.0)
            .unwrap();
        assert_eq!(layout.nodes.len(), nodes.len());
        assert_eq!(layout.edges.len(), edges.len());
        assert!(layout.legend_colors.len() == 3);
        assert!(layout.frame.legend.is_some());
        let hub = &layout.nodes[0];
        let tip = layout.tooltip_at(hub.position[0], hub.position[1]).unwrap();
        assert!(tip.text.contains("hub"));
        let edge = &layout.edges[0];
        let mid = [
            (edge.from[0] + edge.to[0]) * 0.5,
            (edge.from[1] + edge.to[1]) * 0.5,
        ];
        assert!(layout.tooltip_at(mid[0], mid[1]).is_some());
        let repeat = network(&nodes, &edges)
            .node_groups(&groups)
            .node_sizes(&sizes)
            .edge_weights(&weights)
            .title("Network")
            .layout(420.0, 300.0)
            .unwrap();
        for (a, b) in layout.nodes.iter().zip(repeat.nodes.iter()) {
            assert!((a.position[0] - b.position[0]).abs() < 1e-3);
            assert!((a.position[1] - b.position[1]).abs() < 1e-3);
        }
        let manual = network(&nodes[..2], &[(0, 1)])
            .node_positions(&[(0.0, 0.0), (1.0, 1.0)])
            .layout(300.0, 200.0)
            .unwrap();
        assert_eq!(manual.nodes.len(), 2);
        assert!(network(&nodes, &[(0, 9)]).resolve().is_err());
        assert!(network(&nodes, &edges).node_sizes(&[1.0]).resolve().is_err());
        assert!(network(&nodes, &edges).link_distance(0.0).resolve().is_err());
    }
}
