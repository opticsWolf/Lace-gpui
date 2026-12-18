//! GPUI elements for the `px`-style chart builders.
//!
//! Builders live in [`lace_viz::px`] (pure validation, layout, scales, colour
//! scales, annotations, interaction state and hover hit-testing). This module
//! adds the GPUI half: a [`BuildChart`] extension trait whose `.build(cx)`
//! resolves a builder into a [`ChartView`] entity painted with `gpui_kit`
//! paths, quads and text.
//!
//! Line charts are drawn by the existing streaming [`crate::LinePlot`], so
//! they keep viewport decimation, drag-to-pan, wheel zoom, log axes, legend,
//! styled series and hover tooltips. 3D mesh and surface charts embed the
//! existing [`crate::SceneView`] (`lace_viz::scene3d` + the CPU/GPU/shared
//! presenters) with drag-to-orbit and wheel-to-dolly. All other chart kinds
//! paint from their pure layouts, share a [`ChartInteraction`] state (pan,
//! zoom, brush, hover, keyboard reset) and show hover tooltips, crosshairs
//! and annotations. Colours come from the active gpui-kit theme through
//! [`PlotStyle::from_theme`] unless a builder sets an explicit `0xRRGGBB`.

mod paint;

pub use lace_viz::px::*;

use gpui_kit::component::theme::{ActiveTheme, Theme};
use gpui_kit::gpui::InteractiveElement as _;
use gpui_kit::gpui::StatefulInteractiveElement as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle, Hsla, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point,
    Render, Rgba, ScrollEvent, SharedString, Styled as _, Window, div, px,
};

use crate::chart_menu::{
    ChartMenuAction, ChartMenuStyle, chart_context_menu, chart_menu_rows,
};
use crate::plot::{LinePlot, PlotStyle};
use crate::presenter::CpuRaster;
use crate::view::SceneView;

/// Theme colours used by the `px` painter.
#[derive(Clone, Debug, PartialEq)]
pub struct PxStyle {
    /// Frame, axis, grid, tick and palette colours (shared with `LinePlot`).
    pub plot: PlotStyle,
    /// Foreground text colour for titles and labels.
    pub foreground: Hsla,
    /// Muted text colour.
    pub muted: Hsla,
    /// Tooltip background.
    pub tooltip_bg: Hsla,
    /// Tooltip border.
    pub tooltip_border: Hsla,
    /// Tooltip text.
    pub tooltip_text: Hsla,
}

impl PxStyle {
    /// Derives the chart palette and typography from the active theme.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let colors = &theme.colors;
        Self {
            plot: PlotStyle::from_theme(theme),
            foreground: colors.foreground,
            muted: colors.muted_foreground,
            tooltip_bg: colors.popover,
            tooltip_border: colors.border,
            tooltip_text: colors.popover_foreground,
        }
    }
}

/// Converts a `0xRRGGBB` literal to an HSLA colour.
pub(crate) fn hex_hsla(hex: u32, alpha: f32) -> Hsla {
    Hsla::from(Rgba {
        r: f32::from(((hex >> 16) & 0xff) as u8) / 255.0,
        g: f32::from(((hex >> 8) & 0xff) as u8) / 255.0,
        b: f32::from((hex & 0xff) as u8) / 255.0,
        a: alpha,
    })
}

/// One cell of a facet grid.
#[derive(Clone, Debug)]
pub struct FacetCellModel {
    /// Row index.
    pub row: usize,
    /// Column index.
    pub col: usize,
    /// Chart painted in the cell.
    pub model: Box<ChartModel>,
}

/// A resolved facet grid (small multiples).
#[derive(Clone, Debug)]
pub struct FacetModel {
    /// Grid rows.
    pub rows: usize,
    /// Grid columns.
    pub cols: usize,
    /// Gap between cells.
    pub gap: f32,
    /// Optional title.
    pub title: Option<String>,
    /// Preferred size.
    pub size: Option<[f32; 2]>,
    /// Cells keyed by row/column.
    pub cells: Vec<FacetCellModel>,
}

/// A resolved chart model, one variant per ported chart kind.
#[derive(Clone, Debug)]
pub enum ChartModel {
    /// Line chart.
    Line(LineModel),
    /// Dual y-axis line/scatter chart.
    DualAxis(DualAxisModel),
    /// Scatter chart.
    Scatter(ScatterModel),
    /// Bar chart.
    Bar(BarModel),
    /// Area chart.
    Area(AreaModel),
    /// Histogram.
    Histogram(HistogramModel),
    /// Heatmap.
    Heatmap(HeatmapModel),
    /// Box plot.
    BoxPlot(BoxModel),
    /// Pie or donut chart.
    Pie(PieModel),
    /// Filled contour chart.
    Contour(ContourModel),
    /// Isoline chart.
    Isoline(IsolineModel),
    /// Treemap.
    Treemap(TreemapModel),
    /// 3D mesh plot.
    Mesh(Box<MeshModel>),
    /// 3D height-field surface.
    Surface3D(Box<Surface3DModel>),
    /// Facet grid (small multiples).
    Facet(Box<FacetModel>),
    /// Violin plot.
    Violin(ViolinModel),
    /// Ridgeline plot.
    Ridgeline(RidgelineModel),
    /// Polar or radar chart.
    Polar(PolarModel),
    /// Hexagonal binning chart.
    Hexbin(HexbinModel),
    /// 2D KDE density contour chart.
    DensityContour(DensityContourModel),
    /// Radial sunburst chart.
    Sunburst(SunburstModel),
    /// Rectangular icicle chart.
    Icicle(IcicleModel),
    /// Nested circle packing chart.
    Pack(PackModel),
    /// Tidy tree or dendrogram.
    Tree(TreeModel),
    /// Clipped Voronoi/Delaunay tessellation.
    Voronoi(VoronoiModel),
    /// Sankey flow diagram.
    Sankey(SankeyModel),
    /// Circular chord diagram.
    Chord(ChordModel),
    /// Force-directed network graph.
    Network(NetworkModel),
    /// 3D line or scatter chart backed by `scene3d`/`SceneView`.
    Plot3D(Box<Plot3DModel>),
}

impl ChartModel {
    fn preferred_size(&self) -> Option<[f32; 2]> {
        match self {
            Self::Line(model) => model.options.size,
            Self::DualAxis(model) => model.options.size,
            Self::Scatter(model) => model.options.size,
            Self::Bar(model) => model.options.size,
            Self::Area(model) => model.options.size,
            Self::Histogram(model) => model.options.size,
            Self::Heatmap(model) => model.options.size,
            Self::BoxPlot(model) => model.options.size,
            Self::Pie(model) => model.options.size,
            Self::Contour(model) => model.options.size,
            Self::Isoline(model) => model.options.size,
            Self::Treemap(model) => model.options.size,
            Self::Mesh(model) => model.options.size,
            Self::Surface3D(model) => model.options.size,
            Self::Facet(model) => model.size,
            Self::Violin(model) => model.options.size,
            Self::Ridgeline(model) => model.options.size,
            Self::Polar(model) => model.options.size,
            Self::Hexbin(model) => model.options.size,
            Self::DensityContour(model) => model.options.size,
            Self::Sunburst(model) => model.options.size,
            Self::Icicle(model) => model.options.size,
            Self::Pack(model) => model.options.size,
            Self::Tree(model) => model.options.size,
            Self::Voronoi(model) => model.options.size,
            Self::Sankey(model) => model.options.size,
            Self::Chord(model) => model.options.size,
            Self::Network(model) => model.options.size,
            Self::Plot3D(model) => model.options.size,
        }
    }

    fn common_options(&self) -> Option<&CommonOptions> {
        match self {
            Self::Line(model) => Some(&model.options),
            Self::DualAxis(model) => Some(&model.options),
            Self::Scatter(model) => Some(&model.options),
            Self::Bar(model) => Some(&model.options),
            Self::Area(model) => Some(&model.options),
            Self::Histogram(model) => Some(&model.options),
            Self::Heatmap(model) => Some(&model.options),
            Self::BoxPlot(model) => Some(&model.options),
            Self::Pie(model) => Some(&model.options),
            Self::Contour(model) => Some(&model.options),
            Self::Isoline(model) => Some(&model.options),
            Self::Treemap(model) => Some(&model.options),
            Self::Mesh(model) => Some(&model.options),
            Self::Surface3D(model) => Some(&model.options),
            Self::Facet(_) => None,
            Self::Violin(model) => Some(&model.options),
            Self::Ridgeline(model) => Some(&model.options),
            Self::Polar(model) => Some(&model.options),
            Self::Hexbin(model) => Some(&model.options),
            Self::DensityContour(model) => Some(&model.options),
            Self::Sunburst(model) => Some(&model.options),
            Self::Icicle(model) => Some(&model.options),
            Self::Pack(model) => Some(&model.options),
            Self::Tree(model) => Some(&model.options),
            Self::Voronoi(model) => Some(&model.options),
            Self::Sankey(model) => Some(&model.options),
            Self::Chord(model) => Some(&model.options),
            Self::Network(model) => Some(&model.options),
            Self::Plot3D(model) => Some(&model.options),
        }
    }
}

/// Cartesian viewport metadata of a model, used to seed interaction state.
struct DomainInfo {
    x: [f64; 2],
    y: [f64; 2],
    x_scale: ScaleType,
    y_scale: ScaleType,
}

fn model_domains(model: &ChartModel) -> Option<DomainInfo> {
    match model {
        ChartModel::Line(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: m.x_scale,
            y_scale: m.y_scale,
        }),
        ChartModel::DualAxis(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.left_domain,
            x_scale: m.x_scale,
            y_scale: m.left_scale,
        }),
        ChartModel::Scatter(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: m.x_scale,
            y_scale: m.y_scale,
        }),
        ChartModel::Bar(m) => {
            let n_cats = m.categories.len().max(1) as f64;
            if m.orientation == BarOrientation::Horizontal {
                Some(DomainInfo {
                    x: m.value_domain,
                    y: [0.0, n_cats],
                    x_scale: m.value_scale,
                    y_scale: ScaleType::Linear,
                })
            } else {
                Some(DomainInfo {
                    x: [0.0, n_cats],
                    y: m.value_domain,
                    x_scale: ScaleType::Linear,
                    y_scale: m.value_scale,
                })
            }
        }
        ChartModel::Area(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: m.x_scale,
            y_scale: m.y_scale,
        }),
        ChartModel::Histogram(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: ScaleType::Linear,
            y_scale: ScaleType::Linear,
        }),
        ChartModel::Heatmap(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: m.x_scale,
            y_scale: m.y_scale,
        }),
        ChartModel::BoxPlot(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: ScaleType::Linear,
            y_scale: ScaleType::Linear,
        }),
        ChartModel::Contour(m) => {
            let domain = m.layout(100.0, 100.0).ok()?;
            Some(DomainInfo {
                x: domain.x_domain,
                y: domain.y_domain,
                x_scale: ScaleType::Linear,
                y_scale: ScaleType::Linear,
            })
        }
        ChartModel::Isoline(m) => {
            let domain = m.layout(100.0, 100.0).ok()?;
            Some(DomainInfo {
                x: domain.x_domain,
                y: domain.y_domain,
                x_scale: ScaleType::Linear,
                y_scale: ScaleType::Linear,
            })
        }
        ChartModel::Pie(_)
        | ChartModel::Treemap(_)
        | ChartModel::Mesh(_)
        | ChartModel::Surface3D(_)
        | ChartModel::Facet(_)
        | ChartModel::Polar(_)
        | ChartModel::Sunburst(_)
        | ChartModel::Icicle(_)
        | ChartModel::Pack(_)
        | ChartModel::Tree(_)
        | ChartModel::Sankey(_)
        | ChartModel::Chord(_)
        | ChartModel::Network(_)
        | ChartModel::Plot3D(_) => None,
        ChartModel::Violin(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: ScaleType::Linear,
            y_scale: ScaleType::Linear,
        }),
        ChartModel::Ridgeline(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: ScaleType::Linear,
            y_scale: ScaleType::Linear,
        }),
        ChartModel::Hexbin(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: ScaleType::Linear,
            y_scale: ScaleType::Linear,
        }),
        ChartModel::DensityContour(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: ScaleType::Linear,
            y_scale: ScaleType::Linear,
        }),
        ChartModel::Voronoi(m) => Some(DomainInfo {
            x: m.x_domain,
            y: m.y_domain,
            x_scale: ScaleType::Linear,
            y_scale: ScaleType::Linear,
        }),
    }
}

/// Clones a model with overridden viewport domains.
pub(crate) fn apply_viewport(model: &ChartModel, x: [f64; 2], y: [f64; 2]) -> ChartModel {
    match model {
        ChartModel::Line(m) => {
            let mut clone = m.clone();
            clone.x_domain = x;
            clone.y_domain = y;
            ChartModel::Line(clone)
        }
        ChartModel::DualAxis(m) => {
            let mut clone = m.clone();
            clone.x_domain = x;
            clone.left_domain = y;
            ChartModel::DualAxis(clone)
        }
        ChartModel::Scatter(m) => {
            let mut clone = m.clone();
            clone.x_domain = x;
            clone.y_domain = y;
            ChartModel::Scatter(clone)
        }
        ChartModel::Bar(m) => {
            let mut clone = m.clone();
            if m.orientation == BarOrientation::Horizontal {
                clone.value_domain = x;
            } else {
                clone.value_domain = y;
            }
            ChartModel::Bar(clone)
        }
        ChartModel::Area(m) => {
            let mut clone = m.clone();
            clone.x_domain = x;
            clone.y_domain = y;
            ChartModel::Area(clone)
        }
        ChartModel::Histogram(m) => {
            let mut clone = m.clone();
            clone.x_domain = x;
            clone.y_domain = y;
            ChartModel::Histogram(clone)
        }
        ChartModel::Heatmap(m) => {
            let mut clone = m.clone();
            clone.x_domain = x;
            clone.y_domain = y;
            ChartModel::Heatmap(clone)
        }
        ChartModel::BoxPlot(m) => {
            let mut clone = m.clone();
            clone.x_domain = x;
            clone.y_domain = y;
            ChartModel::BoxPlot(clone)
        }
        ChartModel::Contour(m) => ChartModel::Contour(m.with_viewport(x, y)),
        ChartModel::Isoline(m) => ChartModel::Isoline(m.with_viewport(x, y)),
        ChartModel::Violin(m) => ChartModel::Violin(m.with_viewport(x, y)),
        ChartModel::Ridgeline(m) => ChartModel::Ridgeline(m.with_viewport(x, y)),
        ChartModel::Hexbin(m) => ChartModel::Hexbin(m.with_viewport(x, y)),
        ChartModel::DensityContour(m) => ChartModel::DensityContour(m.with_viewport(x, y)),
        ChartModel::Voronoi(m) => ChartModel::Voronoi(m.with_viewport(x, y)),
        other => other.clone(),
    }
}

/// Resolves a `px` builder into an entity that renders a chart.
pub trait BuildChart: 'static {
    /// Validates and resolves the builder into a model.
    fn into_chart_model(self) -> Result<ChartModel, ChartError>;

    /// Resolves and builds a GPUI entity for this chart.
    ///
    /// Returns the validation error when the builder is missing an accessor,
    /// has mismatched data lengths or uses an invalid scale/range.
    fn build(self, cx: &mut App) -> Result<Entity<ChartView>, ChartError>
    where
        Self: Sized,
    {
        let model = self.into_chart_model()?;
        Ok(cx.new(|cx| ChartView::new(model, cx)))
    }
}

impl<T: 'static> BuildChart for LineChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Line(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for DualAxisChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::DualAxis(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for ScatterChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Scatter(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for BarChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Bar(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for AreaChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Area(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for HistogramChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Histogram(self.resolve()?))
    }
}

impl BuildChart for HeatmapChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Heatmap(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for BoxPlotChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::BoxPlot(self.resolve()?))
    }
}

impl BuildChart for PieChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Pie(self.resolve()?))
    }
}

impl BuildChart for ContourChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Contour(self.resolve()?))
    }
}

impl BuildChart for IsolineChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Isoline(self.resolve()?))
    }
}

impl BuildChart for Treemap {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Treemap(self.resolve()?))
    }
}

impl BuildChart for MeshPlotChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Mesh(Box::new(self.resolve()?)))
    }
}

impl BuildChart for Surface3DChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Surface3D(Box::new(self.resolve()?)))
    }
}

impl BuildChart for ViolinChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Violin(self.resolve()?))
    }
}

impl BuildChart for RidgelineChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Ridgeline(self.resolve()?))
    }
}

impl BuildChart for PolarChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Polar(self.resolve()?))
    }
}

impl BuildChart for HexbinChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Hexbin(self.resolve()?))
    }
}

impl BuildChart for DensityContourChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::DensityContour(self.resolve()?))
    }
}

impl BuildChart for SunburstBuilder {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Sunburst(self.resolve()?))
    }
}

impl BuildChart for IcicleBuilder {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Icicle(self.resolve()?))
    }
}

impl BuildChart for PackBuilder {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Pack(self.resolve()?))
    }
}

impl BuildChart for TreeBuilder {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Tree(self.resolve()?))
    }
}

impl BuildChart for VoronoiChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Voronoi(self.resolve()?))
    }
}

impl BuildChart for SankeyChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Sankey(self.resolve()?))
    }
}

impl BuildChart for ChordChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Chord(self.resolve()?))
    }
}

impl BuildChart for NetworkChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Network(self.resolve()?))
    }
}

impl BuildChart for Plot3DChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Plot3D(Box::new(self.resolve()?)))
    }
}

type FacetCellEntry = (
    usize,
    usize,
    Box<dyn FnOnce() -> Result<ChartModel, ChartError>>,
);

/// Fluent builder for a small-multiples facet grid.
pub struct FacetBuilder {
    rows: usize,
    cols: usize,
    gap: f32,
    title: Option<String>,
    size: Option<[f32; 2]>,
    cells: Vec<FacetCellEntry>,
}

impl FacetBuilder {
    /// Sets the gap between cells.
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    /// Sets the facet title.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets the preferred size.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.size = Some([width, height]);
        self
    }

    /// Places a chart builder in cell `(row, col)`.
    pub fn cell<B: BuildChart>(mut self, row: usize, col: usize, builder: B) -> Self {
        self.cells
            .push((row, col, Box::new(move || builder.into_chart_model())));
        self
    }
}

impl BuildChart for FacetBuilder {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        if self.rows == 0 || self.cols == 0 {
            return Err(ChartError::InvalidData {
                field: "facet_grid",
                reason: "rows and cols must both be at least 1",
            });
        }
        let mut cells = Vec::with_capacity(self.cells.len());
        let mut seen = Vec::new();
        for (row, col, build) in self.cells {
            if row >= self.rows || col >= self.cols {
                return Err(ChartError::InvalidData {
                    field: "facet_grid",
                    reason: "cell index exceeds grid dimensions",
                });
            }
            if seen.contains(&(row, col)) {
                return Err(ChartError::InvalidData {
                    field: "facet_grid",
                    reason: "duplicate cell in facet grid",
                });
            }
            seen.push((row, col));
            cells.push(FacetCellModel {
                row,
                col,
                model: Box::new(build()?),
            });
        }
        layout_facets(self.rows, self.cols, self.gap, 100.0, 100.0, self.title.as_deref())?;
        Ok(ChartModel::Facet(Box::new(FacetModel {
            rows: self.rows,
            cols: self.cols,
            gap: self.gap,
            title: self.title,
            size: self.size,
            cells,
        })))
    }
}

/// Creates a facet grid builder with `rows`×`cols` cells.
pub fn facet_grid(rows: usize, cols: usize) -> FacetBuilder {
    FacetBuilder {
        rows,
        cols,
        gap: 8.0,
        title: None,
        size: None,
        cells: Vec::new(),
    }
}

/// The active pointer drag gesture on a 2D chart.
#[derive(Clone, Copy, Debug)]
enum ChartDrag {
    /// Middle-button pan, with the previous pointer position.
    Pan(Point<Pixels>),
    /// Left-button box zoom (the rectangle lives in `ChartInteraction`).
    BoxZoom,
    /// Ctrl+left axis zoom, with the press point in plot-local pixels.
    AxisZoom([f32; 2]),
}

/// A GPUI view that paints one ported `px` chart.
pub struct ChartView {
    pub(super) model: ChartModel,
    line_plot: Option<Entity<LinePlot>>,
    scene_view: Option<Entity<SceneView>>,
    pub(super) hover: Option<[f32; 2]>,
    pub(super) origin: [f32; 2],
    pub(super) interaction: ChartInteraction,
    /// Interaction state for dual y-axis charts (left/right domains and the
    /// active axis).
    pub(super) dual: Option<DualAxisInteraction>,
    pub(super) config: InteractiveConfig,
    pub(super) has_domains: bool,
    pub(super) last_plot: Rect,
    drag: Option<ChartDrag>,
    menu_position: Option<Point<Pixels>>,
    orbit_drag: Option<Point<Pixels>>,
    /// Laid-out bounds of the embedded 3D view, for hover picking.
    scene_bounds: std::rc::Rc<std::cell::Cell<Option<gpui_kit::Bounds<Pixels>>>>,
    /// 3D line/scatter point under the pointer.
    scene_pick: Option<lace_viz::px::Plot3DPick>,
    focus: FocusHandle,
    _theme_subscription: gpui_kit::Subscription,
}

impl ChartView {
    /// Creates a view for a resolved model.
    pub fn new(model: ChartModel, cx: &mut Context<Self>) -> Self {
        let domains = model_domains(&model);
        let config = model
            .common_options()
            .map_or_else(InteractiveConfig::default, |options| options.interactive);
        let mode = model
            .common_options()
            .map_or(InteractionMode::Pan, |options| options.interaction_mode);
        let mut interaction = match &domains {
            Some(info) => ChartInteraction::new(info.x[0], info.x[1], info.y[0], info.y[1])
                .with_x_scale(info.x_scale)
                .with_y_scale(info.y_scale),
            None => ChartInteraction::default(),
        };
        interaction.mode = if config.enabled { mode } else { InteractionMode::None };
        let line_plot = match &model {
            ChartModel::Line(line) => {
                let style = PlotStyle::from_theme(cx.theme());
                let mut plot = LinePlot::new(style);
                plot.set_interactive(true);
                plot.set_x_scale_type(line.x_scale);
                plot.set_y_scale_type(line.y_scale);
                plot.set_show_points(line.show_points);
                plot.set_show_crosshair(config.show_crosshair);
                plot.set_show_tooltip(config.show_tooltip);
                for (index, series) in line.series.iter().enumerate() {
                    let name = series
                        .label
                        .clone()
                        .unwrap_or_else(|| format!("series {}", index + 1));
                    let handle = plot.add_series(name);
                    plot.extend(handle, series.points.iter().copied());
                    if let Some(hex) = series.color {
                        plot.set_series_color(handle, hex_hsla(hex, 1.0));
                    }
                    plot.set_series_stroke_width(handle, line.stroke_width);
                }
                plot.set_x_domain(line.x_domain);
                plot.set_y_domain(Some(line.y_domain));
                Some(cx.new(|_| plot))
            }
            _ => None,
        };
        let scene_view = match &model {
            ChartModel::Mesh(mesh) => Some(cx.new(|_| {
                SceneView::new(mesh.scene.clone(), mesh.camera, CpuRaster::new())
            })),
            ChartModel::Surface3D(surface) => Some(cx.new(|_| {
                SceneView::new(surface.scene.clone(), surface.camera, CpuRaster::new())
            })),
            ChartModel::Plot3D(plot) => Some(cx.new(|_| {
                SceneView::new(plot.scene.clone(), plot.camera, CpuRaster::new())
            })),
            _ => None,
        };
        let dual = match &model {
            ChartModel::DualAxis(model) => {
                Some(DualAxisInteraction::new(model, (600.0, 400.0)))
            }
            _ => None,
        };
        let has_domains = domains.is_some();
        let theme_subscription = cx.observe_global::<Theme>(|_, cx| cx.notify());
        Self {
            model,
            line_plot,
            scene_view,
            hover: None,
            origin: [0.0, 0.0],
            interaction,
            dual,
            config,
            has_domains,
            last_plot: Rect {
                x: 48.0,
                y: 8.0,
                width: 200.0,
                height: 120.0,
            },
            drag: None,
            menu_position: None,
            orbit_drag: None,
            scene_bounds: std::rc::Rc::default(),
            scene_pick: None,
            focus: cx.focus_handle(),
            _theme_subscription: theme_subscription,
        }
    }

    /// The resolved model behind this view.
    #[must_use]
    pub fn model(&self) -> &ChartModel {
        &self.model
    }

    /// Shared interaction state (viewport domains, hover, mode).
    #[must_use]
    pub fn interaction(&self) -> &ChartInteraction {
        &self.interaction
    }

    /// Shared interaction state, mutable.
    pub fn interaction_mut(&mut self) -> &mut ChartInteraction {
        &mut self.interaction
    }

    /// The embedded 3D scene view for mesh/surface charts.
    #[must_use]
    pub fn scene_view(&self) -> Option<&Entity<SceneView>> {
        self.scene_view.as_ref()
    }

    fn local_pointer(&self, position: Point<Pixels>) -> [f32; 2] {
        [
            f32::from(position.x) - self.origin[0],
            f32::from(position.y) - self.origin[1],
        ]
    }

    fn plot_pointer(&self, local: [f32; 2]) -> [f32; 2] {
        [
            local[0] - self.last_plot.x,
            local[1] - self.last_plot.y,
        ]
    }

    fn interaction_enabled(&self) -> bool {
        self.config.enabled
            && self.has_domains
            && self.interaction.mode != InteractionMode::None
    }

    fn sync_interaction_size(&mut self) {
        let width = self.last_plot.width.max(1.0);
        let height = self.last_plot.height.max(1.0);
        self.interaction = self.interaction.clone().with_size(width, height);
        if let Some(dual) = &self.dual {
            self.dual = Some(dual.clone().with_size(width, height));
        }
    }

    fn plot_rect(&self) -> Rect {
        Rect::new(
            self.last_plot.x,
            self.last_plot.y,
            self.last_plot.width,
            self.last_plot.height,
        )
    }

    fn close_menu(&mut self) -> bool {
        self.menu_position.take().is_some()
    }

    fn on_left_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if self.close_menu() {
            cx.notify();
            return;
        }
        if self.config.enable_double_click_reset && event.click_count >= 2 {
            if let Some(dual) = &mut self.dual {
                dual.reset_view();
            } else {
                self.interaction.reset_zoom();
            }
            self.drag = None;
            cx.notify();
            return;
        }
        if !self.interaction_enabled() {
            return;
        }
        self.sync_interaction_size();
        let local = self.local_pointer(event.position);
        let plot = self.plot_pointer(local);
        let plot_rect = self.plot_rect();
        if let (ChartModel::DualAxis(model), Some(dual)) = (&self.model, self.dual.as_mut()) {
            dual.click_at(model, plot_rect, local, 48.0, 12.0);
        }
        if event.modifiers.control {
            if let Some(dual) = &mut self.dual {
                dual.start_axis_zoom(plot[0], plot[1]);
            } else {
                self.interaction.start_axis_zoom(plot[0], plot[1]);
            }
            self.drag = Some(ChartDrag::AxisZoom(plot));
        } else if event.modifiers.shift || self.interaction.mode == InteractionMode::Brush {
            if let Some(dual) = &mut self.dual {
                dual.start_brush(plot[0], plot[1]);
            } else {
                self.interaction.start_brush(plot[0], plot[1]);
            }
            self.drag = Some(ChartDrag::BoxZoom);
        } else {
            self.drag = Some(ChartDrag::Pan(event.position));
        }
        cx.notify();
    }

    fn update_hover_domain(&mut self, plot: [f32; 2]) {
        if let Some(dual) = &self.dual {
            let x = dual.x_domain();
            let left = dual.left_domain();
            self.interaction
                .set_viewport_without_history(x[0], x[1], left[0], left[1]);
        }
        self.interaction.update_hover_pixel(plot[0], plot[1]);
    }

    fn on_middle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if self.close_menu() {
            cx.notify();
            return;
        }
        if !self.interaction_enabled() {
            return;
        }
        self.drag = Some(ChartDrag::Pan(event.position));
        cx.notify();
    }

    fn on_right_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if !self.interaction_enabled() {
            return;
        }
        self.sync_interaction_size();
        let local = self.local_pointer(event.position);
        let plot = self.plot_pointer(local);
        self.update_hover_domain(plot);
        self.menu_position = Some(event.position);
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let local = self.local_pointer(event.position);
        if self.has_domains {
            self.sync_interaction_size();
            let plot = self.plot_pointer(local);
            self.update_hover_domain(plot);
            match self.drag {
                Some(ChartDrag::Pan(last)) => {
                    let dx = f32::from(event.position.x - last.x);
                    let dy = f32::from(event.position.y - last.y);
                    if let Some(dual) = &mut self.dual {
                        dual.pan_by_pixels(dx, dy);
                    } else {
                        self.interaction.pan_by_pixels(dx, dy);
                    }
                    self.drag = Some(ChartDrag::Pan(event.position));
                    cx.notify();
                }
                Some(ChartDrag::BoxZoom) => {
                    if let Some(dual) = &mut self.dual {
                        dual.update_brush(plot[0], plot[1]);
                    } else {
                        self.interaction.update_brush(plot[0], plot[1]);
                    }
                    cx.notify();
                }
                Some(ChartDrag::AxisZoom(start)) => {
                    if let Some(dual) = &mut self.dual {
                        dual.update_axis_zoom(plot[0] - start[0], plot[1] - start[1]);
                    } else {
                        self.interaction
                            .update_axis_zoom(plot[0] - start[0], plot[1] - start[1]);
                    }
                    cx.notify();
                }
                None => {}
            }
        }
        let window_position = [f32::from(event.position.x), f32::from(event.position.y)];
        if self.hover != Some(window_position) {
            self.hover = Some(window_position);
            cx.notify();
        }
    }

    fn on_left_mouse_up(&mut self, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(ChartDrag::BoxZoom) => {
                if let Some(dual) = &mut self.dual {
                    dual.finish_brush(self.config.enable_brush_zoom);
                } else {
                    self.interaction.finish_brush(self.config.enable_brush_zoom);
                }
                cx.notify();
            }
            Some(ChartDrag::AxisZoom(_)) => {
                if let Some(dual) = &mut self.dual {
                    dual.finish_axis_zoom();
                } else {
                    self.interaction.finish_axis_zoom();
                }
                cx.notify();
            }
            Some(ChartDrag::Pan(_)) => {
                self.drag = None;
                cx.notify();
            }
            None => {
                if let Some(dual) = &mut self.dual {
                    if dual.is_brushing() {
                        dual.finish_brush(self.config.enable_brush_zoom);
                        cx.notify();
                    }
                } else if self.interaction.is_brushing() {
                    self.interaction.finish_brush(self.config.enable_brush_zoom);
                    cx.notify();
                }
            }
        }
    }

    fn on_middle_mouse_up(&mut self, cx: &mut Context<Self>) {
        if matches!(self.drag, Some(ChartDrag::Pan(_))) {
            self.drag = None;
            cx.notify();
        }
    }

    fn apply_menu_action(
        &mut self,
        action: ChartMenuAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_interaction_size();
        let (width, height) = self.interaction.plot_size;
        match action {
            ChartMenuAction::ResetView => {
                if let Some(dual) = &mut self.dual {
                    dual.reset_view();
                } else {
                    self.interaction.reset_zoom();
                }
                self.drag = None;
            }
            ChartMenuAction::ZoomIn => {
                if let Some(dual) = &mut self.dual {
                    dual.zoom_around_pixel(width * 0.5, height * 0.5, 1.0 / 1.25);
                } else {
                    self.interaction
                        .zoom_around_pixel(width * 0.5, height * 0.5, 1.0 / 1.25);
                }
            }
            ChartMenuAction::ZoomOut => {
                if let Some(dual) = &mut self.dual {
                    dual.zoom_around_pixel(width * 0.5, height * 0.5, 1.25);
                } else {
                    self.interaction
                        .zoom_around_pixel(width * 0.5, height * 0.5, 1.25);
                }
            }
            ChartMenuAction::ZoomToFit => {
                if let ChartModel::DualAxis(model) = &self.model {
                    if let Some(dual) = &mut self.dual {
                        dual.fit(model);
                    }
                } else if let Some(info) = model_domains(&self.model) {
                    self.interaction
                        .zoom_to(info.x[0], info.x[1], info.y[0], info.y[1]);
                }
            }
            ChartMenuAction::ResetXAxis => {
                if let Some(dual) = &mut self.dual {
                    dual.reset_x_axis();
                } else {
                    self.interaction.reset_x_axis();
                }
            }
            ChartMenuAction::ResetYAxis => {
                if let Some(dual) = &mut self.dual {
                    dual.reset_y_axis();
                } else {
                    self.interaction.reset_y_axis();
                }
            }
            ChartMenuAction::ToggleTooltips => {
                self.config.show_tooltip = !self.config.show_tooltip;
            }
            ChartMenuAction::ToggleCrosshair => {
                self.config.show_crosshair = !self.config.show_crosshair;
            }
            ChartMenuAction::CopyValuesAtCursor => {
                if let Some((x, y)) = self.interaction.hover_domain() {
                    cx.write_to_clipboard(ClipboardItem::new_string(format!(
                        "{x:.6}, {y:.6}"
                    )));
                }
            }
        }
        self.menu_position = None;
        cx.notify();
    }

    /// Picks the 3D line/scatter point nearest the pointer.
    fn pick_3d(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let ChartModel::Plot3D(model) = &self.model else {
            return;
        };
        let (Some(bounds), Some(view)) = (self.scene_bounds.get(), &self.scene_view) else {
            return;
        };
        let camera = view.read(cx).camera();
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let cursor = [
            f32::from(position.x - bounds.origin.x),
            f32::from(position.y - bounds.origin.y),
        ];
        let inside = cursor[0] >= 0.0 && cursor[1] >= 0.0 && cursor[0] <= w && cursor[1] <= h;
        let pick = if inside { model.pick(&camera, w, h, cursor, 12.0) } else { None };
        if pick != self.scene_pick {
            self.scene_pick = pick;
            cx.notify();
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if !self.config.enabled || !self.has_domains {
            return;
        }
        let delta = event.delta.pixel_delta(px(40.0));
        let Some(factor) =
            wheel_zoom_factor(&self.config, f32::from(delta.y))
        else {
            return;
        };
        // Consume the wheel so the enclosing scroll pane stays put while
        // the pointer is over the chart.
        cx.stop_propagation();
        let local = self.local_pointer(event.position);
        let plot = self.plot_pointer(local);
        if let Some(dual) = &mut self.dual {
            dual.zoom_around_pixel(plot[0], plot[1], factor);
        } else {
            self.interaction = self
                .interaction
                .clone()
                .with_size(self.last_plot.width.max(1.0), self.last_plot.height.max(1.0));
            self.interaction.zoom_around_pixel(plot[0], plot[1], factor);
        }
        cx.notify();
    }

    fn on_pinch(&mut self, event: &gpui_kit::PinchEvent, cx: &mut Context<Self>) {
        if !self.config.enabled || !self.has_domains {
            return;
        }
        let Some(factor) = pinch_zoom_factor(event.delta) else {
            return;
        };
        let local = self.local_pointer(event.position);
        let plot = self.plot_pointer(local);
        if let Some(dual) = &mut self.dual {
            dual.zoom_around_pixel(plot[0], plot[1], factor);
        } else {
            self.interaction = self
                .interaction
                .clone()
                .with_size(self.last_plot.width.max(1.0), self.last_plot.height.max(1.0));
            self.interaction.zoom_around_pixel(plot[0], plot[1], factor);
        }
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && self.close_menu() {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !self.config.enabled || !self.has_domains {
            return;
        }
        if let Some(action) = keyboard_action_for_key(&event.keystroke.key) {
            self.sync_interaction_size();
            if let Some(dual) = &mut self.dual {
                dual.apply_keyboard_action(action, 40.0, 1.1);
            } else {
                self.interaction.apply_keyboard_action(action, 40.0, 1.1);
            }
            cx.notify();
        }
    }

}

impl Render for ChartView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_style = PxStyle::from_theme(cx.theme());
        if let Some(plot) = self.line_plot.clone() {
            plot.update(cx, |plot, _| {
                if plot.style() != &theme_style.plot {
                    plot.set_style(theme_style.plot.clone());
                }
            });
            self.interaction = plot.read(cx).interaction().clone();
            let model = match &self.model {
                ChartModel::Line(model) => model,
                _ => return div().into_any_element(),
            };
            let mut container = div()
                .flex()
                .flex_col()
                .bg(theme_style.plot.background);
            container = match model.options.size {
                Some([width, height]) => container.w(px(width)).h(px(height)),
                None => container.size_full(),
            };
            if let Some(title) = &model.options.title {
                container = container.child(
                    div()
                        .h(px(22.0))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .text_color(theme_style.foreground)
                        .child(SharedString::from(title.clone())),
                );
            }
            if model.options.show_legend
                && model
                    .series
                    .iter()
                    .any(|series| series.label.is_some())
            {
                let mut legend = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(8.0))
                    .pb(px(2.0))
                    .flex_none();
                for (index, series) in model.series.iter().enumerate() {
                    let label = series
                        .label
                        .clone()
                        .unwrap_or_else(|| format!("series {}", index + 1));
                    if series.label.is_none() {
                        continue;
                    }
                    let color = series.color.map_or_else(
                        || theme_style.plot.palette(index),
                        |hex| hex_hsla(hex, 1.0),
                    );
                    legend = legend.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(div().size(px(8.0)).rounded_full().bg(color))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(theme_style.plot.label)
                                    .child(SharedString::from(label)),
                            ),
                    );
                }
                container = container.child(legend);
            }
            return container
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(plot),
                )
                .into_any_element();
        }
        if let Some(view) = self.scene_view.clone() {
            let (title, background) = match &self.model {
                ChartModel::Mesh(model) => (model.options.title.clone(), model.scene.background),
                ChartModel::Surface3D(model) => {
                    (model.options.title.clone(), model.scene.background)
                }
                ChartModel::Plot3D(model) => (model.options.title.clone(), model.scene.background),
                _ => (None, [0.08, 0.09, 0.11, 1.0]),
            };
            let bg = Hsla::from(Rgba {
                r: background[0],
                g: background[1],
                b: background[2],
                a: background[3],
            });
            let mut container = div()
                .relative()
                .flex()
                .flex_col()
                .bg(bg)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, _| {
                        this.orbit_drag = Some(event.position);
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    let Some(last) = this.orbit_drag else {
                        this.pick_3d(event.position, cx);
                        return;
                    };
                    this.scene_pick = None;
                    this.orbit_drag = Some(event.position);
                    let dx = f32::from(event.position.x - last.x);
                    let dy = f32::from(event.position.y - last.y);
                    if let Some(view) = &this.scene_view {
                        view.update(cx, |view, _| view.orbit(dx * 0.01, -dy * 0.01));
                    }
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.orbit_drag = None),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.orbit_drag = None),
                )
                .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                    cx.stop_propagation();
                    let delta = event.delta.pixel_delta(px(40.0));
                    let steps = f32::from(delta.y) / 40.0;
                    let factor = 0.92_f32.powf(steps);
                    if let Some(view) = &this.scene_view {
                        view.update(cx, |view, _| view.dolly(factor));
                    }
                    this.scene_pick = None;
                    cx.notify();
                }))
                .on_pinch(cx.listener(|this, event: &gpui_kit::PinchEvent, _, cx| {
                    let Some(factor) = pinch_zoom_factor(event.delta) else {
                        return;
                    };
                    let factor = factor as f32;
                    if let Some(view) = &this.scene_view {
                        view.update(cx, |view, _| view.dolly(factor));
                    }
                    cx.notify();
                }));
            container = match self.model.preferred_size() {
                Some([width, height]) => container.w(px(width)).h(px(height)),
                None => container.size_full(),
            };
            if let Some(title) = title {
                container = container.child(
                    div()
                        .h(px(22.0))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .text_color(Hsla::from(Rgba {
                            r: 0.9,
                            g: 0.9,
                            b: 0.92,
                            a: 1.0,
                        }))
                        .child(SharedString::from(title)),
                );
            }
            let bounds_cell = self.scene_bounds.clone();
            let mut stage = div()
                .id(("px-scene", cx.entity_id()))
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !*hovered && this.scene_pick.take().is_some() {
                        cx.notify();
                    }
                }))
                .child(view)
                .child(
                    gpui_kit::gpui::canvas(
                        move |bounds, _, _| bounds_cell.set(Some(bounds)),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                );
            if let (Some(pick), ChartModel::Plot3D(model)) = (self.scene_pick, &self.model) {
                let [sx, sy] = pick.screen;
                let mut tip = div()
                    .absolute()
                    .left(px(sx + 12.0))
                    .top(px(sy + 12.0))
                    .px(px(6.0))
                    .py(px(4.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(theme_style.tooltip_border)
                    .bg(theme_style.tooltip_bg)
                    .text_color(theme_style.tooltip_text)
                    .text_size(px(11.0))
                    .flex()
                    .flex_col();
                for line in model.tooltip_lines(&pick.point) {
                    tip = tip.child(SharedString::from(line));
                }
                stage = stage
                    .child(
                        div()
                            .absolute()
                            .left(px(sx - 5.0))
                            .top(px(sy - 5.0))
                            .size(px(10.0))
                            .rounded_full()
                            .border_2()
                            .border_color(theme_style.tooltip_text),
                    )
                    .child(tip);
            }
            return container.child(stage).into_any_element();
        }
        let view = cx.entity();
        let mut container = div()
            .relative()
            .track_focus(&self.focus)
            .bg(theme_style.plot.background)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.on_left_mouse_down(event, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.on_middle_mouse_down(event, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.on_right_mouse_down(event, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.on_mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.on_left_mouse_up(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.on_left_mouse_up(cx)),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| this.on_middle_mouse_up(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| this.on_middle_mouse_up(cx)),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.on_scroll(event, cx);
            }))
            .on_pinch(cx.listener(|this, event: &gpui_kit::PinchEvent, _, cx| {
                this.on_pinch(event, cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.on_key_down(event, cx);
            }));
        container = match self.model.preferred_size() {
            Some([width, height]) => container.w(px(width)).h(px(height)),
            None => container.size_full(),
        };
        if let Some(position) = self.menu_position {
            let menu_style = ChartMenuStyle::from_theme(cx.theme());
            let rows = chart_menu_rows(
                self.config.show_tooltip,
                self.config.show_crosshair,
                self.interaction.hover_domain().is_some(),
            );
            let menu_view = view.clone();
            let dismiss_view = view.clone();
            container = container.child(chart_context_menu(
                &menu_style,
                position,
                rows,
                move |action, window, cx| {
                    menu_view.update(cx, |this, cx| {
                        this.apply_menu_action(action, window, cx);
                    });
                },
                move |_window, cx| {
                    dismiss_view.update(cx, |this, cx| {
                        if this.close_menu() {
                            cx.notify();
                        }
                    });
                },
            ));
        }
        container
            .child(paint::ChartElement { view })
            .into_any_element()
    }
}
