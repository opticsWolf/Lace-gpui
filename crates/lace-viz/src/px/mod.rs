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
// crates/gpui-px/src/{lib.rs,color_scale.rs,color_range.rs,lib/layout helpers}
//! Pure, renderer-free `px`-style chart builders and layouts.
//!
//! This is the CPU half of the gpui-px port: data shaping, validation, scales
//! (reusing [`crate::d3::scale`]), frame/axis/legend/colorbar layout, colour
//! scales and hover hit-testing. The GPUI painting layer lives in
//! `lace-viz-gpui::px`; it resolves a builder with
//! [`BuildChart`](../charts/trait.BuildChart.html)-style methods and paints
//! the layouts produced here with `gpui_kit` paths, quads and text.
//!
//! ```
//! use lace_viz::px;
//!
//! let data = [(0.0, 1.0), (1.0, 2.0), (2.0, 0.5)];
//! let layout = px::line(&data)
//!     .x(|point| point.0)
//!     .y(|point| point.1)
//!     .title("signal")
//!     .layout(320.0, 200.0)
//!     .unwrap();
//! assert_eq!(layout.series[0].visible, 3);
//! ```

mod charts;
mod color;
mod error;
pub mod annotations;
pub mod interaction;
pub mod layout;

pub use charts::{
    AreaChart, AreaLayout, AreaLayer, AreaMode, AreaModel, BarChart, BarLayout, BarMode, BarModel,
    BarOrientation, BarRect, BarSeries, BoxLayout, BoxLayoutData, BoxModel, BoxPlotChart,
    BoxPlotOrientation, BoxStats, ChordChart, ChordGroupLayout, ChordLayout, ChordModel,
    ChordRibbonLayout, CommonOptions, ContourBandLayout, ContourChart, ContourLayout,
    ContourModel, Curve, DensityContourBandLayout, DensityContourChart, DensityContourLayout,
    DensityContourModel, DensityContourPathLayout, DualAxisChart, DualAxisInteraction,
    DualAxisLayout, DualAxisModel, DualAxisSeries, DualAxisSeriesLayout, FacetCellLayout,
    FacetLayout, FlowLabelAnchor,
    HeatmapCell, HeatmapChart, HeatmapLayout, HeatmapModel, HexbinAggregation, HexbinCellLayout,
    HexbinChart, HexbinLayout, HexbinModel, HierarchyInputNode, HistMode, HistNorm, HistogramBar,
    HistogramChart, HistogramLayout, HistogramModel, IcicleBuilder, IcicleCellLayout,
    IcicleLayout, IcicleModel, IcicleOrientation, IsolineChart, IsolineLayout, IsolineModel,
    IsolinePathLayout, LineChart,
    LineLayout, LineModel, LineSeriesData, LineSeriesLayout, MeshLayout, MeshModel, MeshPlotChart,
    NetworkChart, NetworkEdgeLayout, NetworkLayout, NetworkModel, NetworkNodeLayout, PackBuilder,
    PackCircleLayout, PackLayoutResult, PackModel, PieChart, PieLayout, PieModel, PieSliceLayout,
    Plot3DChart, Plot3DKind, Plot3DLayout, Plot3DModel, Plot3DPick, Plot3DPoint, Plot3DSeries, project_point, PolarAxisLabel,
    PolarChart, PolarLayout, PolarModel, PolarPointLayout, PolarRingLayout, PolarSeries,
    PolarSeriesLayout, RidgelineChart, RidgelineEntry, RidgelineLayout,
    RidgelineModel, SankeyChart, SankeyLayout, SankeyLinkColor, SankeyLinkLayout, SankeyModel,
    SankeyNodeAlignment, SankeyNodeLayout, ScatterChart, ScatterLayout, ScatterModel,
    ScatterPoint, ScatterSeries, SunburstBuilder, SunburstLayout, SunburstModel,
    SunburstSectorLayout, Surface3DChart, Surface3DLayout, Surface3DModel, ThresholdMethod,
    TilingMethod, Treemap, TreemapCell, TreemapLayout, TreemapModel, TreemapNode, TreeBuilder,
    TreeLabelAnchor, TreeLayoutResult, TreeLinkLayout, TreeModel, TreeNodeLayout,
    TreeOrientation, ViolinChart, ViolinLayout, ViolinLayoutEntry, ViolinModel, ViolinSide,
    YAxisSide,
    VoronoiCellLayout, VoronoiChart, VoronoiLayout, VoronoiModel, VoronoiPointLayout,
};
pub use charts::{
    area, bar, boxplot, chord, contour, dendrogram, density_contour, donut, dual_axis, heatmap, hexbin,
    histogram, icicle, isoline, layout_facets, line, line3d, line_xy, mesh_plot, network, pack,
    pie, polar, radar, ridgeline, sankey, scatter, scatter3d, sunburst, surface3d, tree, treemap,
    violin, voronoi,
};
pub use crate::d3::contour::KernelType;
pub use annotations::{
    AnnotationKind, AnnotationLayout, ChartAnnotation, ChartAnnotationShape, ChartAnnotationTarget,
};
pub use color::{AutoOrFixed, ColorRange, ColorScale, Rgb};
pub use interaction::{
    ChartInteraction, ChartKeyboardAction, InteractionMode, InteractiveConfig,
    MIN_BOX_ZOOM_PIXELS, apply_wheel_zoom, axis_zoom_factor, axis_zoom_factors,
    box_zoom_domains, keyboard_action_for_key, pinch_zoom_factor, scale_domain_around,
    wheel_zoom_factor,
};
pub use error::ChartError;
pub use layout::{
    AxisTick, ColorbarLayout, ColorbarTick, FrameLayout, FrameRequest, LegendEntry, LegendLayout,
    LegendPosition, LegendSlot, PixelScale, Rect, ScaleType, Tooltip,
};
