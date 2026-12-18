//! A streaming 2D line plot for GPUI.
//!
//! [`LinePlot`] is a view (an `Entity` implementing [`Render`]) that keeps a
//! small number of growing series and paints them against numeric axes with
//! ticks taken from the vendored scales in [`lace_viz::d3::scale`].
//!
//! Three properties make it usable for real-time instrument data:
//!
//! - **Streaming.** Series grow through [`LinePlot::push`] and
//!   [`LinePlot::extend`] and can be capped with [`LinePlot::set_capacity`],
//!   which drops the oldest samples once the cap is reached. Appending is
//!   amortised `O(1)`; nothing is copied per frame.
//! - **Viewport-driven decimation.** Geometry is rebuilt only when the data,
//!   the visible X range or the pixel width changes, and only for the visible
//!   samples (with one neighbour outside each edge so the curve reaches the
//!   plot edge). [`lttb_line_points`] reduces them to one point per pixel
//!   column, so zooming, panning and resizing each re-decimate to what is
//!   actually drawn.
//! - **Interaction.** Left-drag (or middle-drag) pans, Shift+left-drag draws
//!   a box zoom (left to right zooms in, right to left zooms out),
//!   Ctrl+left-drag zooms the X or Y axis continuously around the press
//!   point, the wheel zooms about the pointer, double-click resets the view
//!   and right-click opens a context menu. Plain drag never zooms.
//!   [`LinePlot::fit_x`] returns to the data extent. The Y axis follows the
//!   visible samples until it is fixed by [`LinePlot::set_y_domain`].
//! - **Following.** [`LinePlot::set_follow_window`] keeps a sliding window
//!   pinned to the newest sample. Any user pan or zoom pauses following;
//!   double-click, Fit, or Reset view resumes it.
//!
//! Colours come from [`PlotStyle`], which a host builds from the active theme
//! (see [`PlotStyle::from_theme`]) or from Lace's own tokens.
//!
//! ```no_run
//! use gpui_kit::{Context, IntoElement, Render, Window, px};
//! use lace_viz_gpui::{LinePlot, PlotStyle};
//!
//! struct Spectrum {
//!     plot: gpui_kit::Entity<LinePlot>,
//! }
//!
//! impl Render for Spectrum {
//!     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
//!         self.plot.clone()
//!     }
//! }
//!
//! # fn build(theme: &gpui_kit::component::theme::Theme) -> LinePlot {
//! let mut plot = LinePlot::new(PlotStyle::from_theme(theme));
//! let series = plot.add_series("power");
//! for bin in 0..4_096 {
//!     let x = f64::from(bin);
//!     plot.push(series, x, 1.0 / (1.0 + (x - 900.0) * (x - 900.0)));
//! }
//! plot.fit_x();
//! plot
//! # }
//! ```

mod paint;
mod style;
mod svg;

pub use style::PlotStyle;

use std::sync::Arc;

use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::gpui::InteractiveElement as _;
use gpui_kit::{
    ClipboardItem, Context, FocusHandle, Hsla, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement as _, Pixels, Point, Render, ScrollEvent, SharedString, Size,
    Styled, Window, div,
};
use lace_viz::d3::decimate::{DECIMATION_BUDGET, LinePoint, lttb_line_points};
use lace_viz::d3::scale::LinearScale;
use lace_viz::px::layout::{PixelScale, ScaleType as PxScaleType};
use lace_viz::px::{ChartInteraction, InteractionMode};

use crate::chart_menu::{
    ChartMenuAction, ChartMenuStyle, chart_context_menu, chart_menu_rows,
};

/// Space reserved around the plot area for the axis labels, in CSS pixels.
const MARGIN_LEFT: f64 = 48.0;
/// Space below the plot area for the X tick labels.
const MARGIN_BOTTOM: f64 = 20.0;
/// Space above the plot area, so the curve never sits on the frame edge.
const MARGIN_TOP: f64 = 8.0;
/// Space right of the plot area.
const MARGIN_RIGHT: f64 = 10.0;
/// One point per pixel column below this width is not worth the LTTB pass.
const MIN_DECIMATION_WIDTH: usize = 32;

/// One named data series.
struct Series {
    name: SharedString,
    color: Option<Hsla>,
    stroke_width: f32,
    points: Arc<Vec<LinePoint>>,
    /// Oldest samples dropped once the series grows past this length.
    capacity: Option<usize>,
    /// Bumped on every data change, so cached geometry knows when to rebuild.
    revision: u64,
    cache: Option<SeriesGeometry>,
}

impl Series {
    fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            color: None,
            stroke_width: 1.5,
            points: Arc::new(Vec::new()),
            capacity: None,
            revision: 0,
            cache: None,
        }
    }

    fn push(&mut self, x: f64, y: f64) {
        let points = Arc::make_mut(&mut self.points);
        points.push(LinePoint::new(x, y));
        if let Some(capacity) = self.capacity
            && points.len() > capacity
        {
            // Drop a quarter of the window at a time, so streaming stays
            // amortised O(1) instead of memmoving on every sample.
            let drop = (capacity / 4).max(1).min(points.len());
            points.drain(..drop);
        }
        self.revision = self.revision.wrapping_add(1);
    }

    fn clear(&mut self) {
        Arc::make_mut(&mut self.points).clear();
        self.cache = None;
        self.revision = self.revision.wrapping_add(1);
    }

    fn len(&self) -> usize {
        self.points.len()
    }
}

/// Visible samples of one series, decimated to the current pixel width.
#[derive(Clone)]
struct SeriesGeometry {
    /// Identity of the inputs this geometry was built from.
    key: GeometryKey,
    points: Vec<LinePoint>,
    /// Samples inside the visible X range before decimation.
    visible: usize,
    /// Finite Y extent of the visible samples.
    y_extent: Option<[f64; 2]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct GeometryKey {
    revision: u64,
    x: [u64; 2],
    budget: usize,
}

impl GeometryKey {
    fn new(revision: u64, x: [f64; 2], budget: usize) -> Self {
        Self {
            revision,
            x: x.map(f64::to_bits),
            budget,
        }
    }
}

/// The resolved plot layout in local pixels: the same numbers paint the
/// window and the SVG export.
#[derive(Clone, Debug)]
pub struct PlotGeometry {
    /// Local CSS pixel size of the whole plot, including the axis margins.
    pub size: [f32; 2],
    /// Plot area inside the axis margins, as `[left, top, right, bottom]`.
    pub plot: [f32; 4],
    /// Visible X domain.
    pub x_domain: [f64; 2],
    /// Visible Y domain.
    pub y_domain: [f64; 2],
    /// X gridlines and labels, with their local pixel positions.
    pub x_ticks: Vec<Tick>,
    /// Y gridlines and labels, with their local pixel positions.
    pub y_ticks: Vec<Tick>,
    /// Series polylines in local pixels, ready to stroke.
    pub series: Vec<SeriesPath>,
    /// Total samples across all series.
    pub samples: usize,
    /// Points actually drawn across all series.
    pub drawn: usize,
}

impl PlotGeometry {
    /// Whether the plot area is large enough to draw anything.
    #[must_use]
    pub fn is_drawable(&self) -> bool {
        self.plot[2] - self.plot[0] >= 2.0 && self.plot[3] - self.plot[1] >= 2.0
    }
}

/// One axis gridline: its value, local pixel position and formatted label.
#[derive(Clone, Debug)]
pub struct Tick {
    /// Scale value the tick marks.
    pub value: f64,
    /// Local pixel position along its axis.
    pub position: f32,
    /// Formatted label text.
    pub label: SharedString,
}

/// One series' polyline in local pixels.
#[derive(Clone, Debug)]
pub struct SeriesPath {
    /// Visible colour.
    pub color: Hsla,
    /// Stroke width in CSS pixels.
    pub stroke_width: f32,
    /// Samples inside the visible X range, before decimation.
    pub visible: usize,
    /// Polyline vertices, in drawing order.
    pub points: Vec<[f32; 2]>,
}

/// The interaction state left behind by the last layout, in window pixels.
#[derive(Clone)]
struct Layout {
    origin: Point<Pixels>,
    plot: [f32; 4],
    x: PixelScale,
    y: PixelScale,
    x_domain: [f64; 2],
    y_domain: [f64; 2],
}

/// The active pointer drag gesture on a [`LinePlot`].
#[derive(Clone, Copy, Debug)]
enum PlotDrag {
    /// Middle-button pan, with the previous pointer position.
    Pan(Point<Pixels>),
    /// Left-button box zoom (the rectangle lives in `ChartInteraction`).
    BoxZoom,
    /// Ctrl+left axis zoom, with the press point in plot-local pixels.
    AxisZoom([f32; 2]),
}

/// A streaming 2D line plot.
///
/// The view owns its series, the visible viewport and the drawing style, so a
/// host only appends samples and calls `cx.notify()`; see the module docs.
pub struct LinePlot {
    series: Vec<Series>,
    viewport: Viewport,
    style: PlotStyle,
    grid: bool,
    x_ticks: usize,
    y_ticks: usize,
    /// How many points the last layout actually drew, for status lines.
    last_drawn: usize,
    last_samples: usize,
    layout: Option<Layout>,
    drag: Option<PlotDrag>,
    menu_position: Option<Point<Pixels>>,
    focus: Option<FocusHandle>,
    initial_x: [f64; 2],
    initial_y: Option<[f64; 2]>,
    /// Width of the sliding window that follows the newest sample.
    follow_window: Option<f64>,
    /// Whether the X viewport is currently pinned to the newest sample.
    follow: bool,
    x_scale_type: PxScaleType,
    y_scale_type: PxScaleType,
    show_points: bool,
    interactive: bool,
    show_crosshair: bool,
    show_tooltip: bool,
    hover: Option<Point<Pixels>>,
    interaction: ChartInteraction,
}

/// The visible data window: X is always explicit, Y follows the data until
/// the user fixes it.
#[derive(Clone, Copy, Debug)]
struct Viewport {
    x: [f64; 2],
    y: Option<[f64; 2]>,
}

impl Default for LinePlot {
    fn default() -> Self {
        Self::new(PlotStyle::default())
    }
}

impl LinePlot {
    /// Creates an empty plot with the given colours.
    #[must_use]
    pub fn new(style: PlotStyle) -> Self {
        Self {
            series: Vec::new(),
            viewport: Viewport {
                x: [0.0, 1.0],
                y: None,
            },
            style,
            grid: true,
            x_ticks: 6,
            y_ticks: 4,
            last_drawn: 0,
            last_samples: 0,
            layout: None,
            drag: None,
            menu_position: None,
            focus: None,
            initial_x: [0.0, 1.0],
            initial_y: None,
            follow_window: None,
            follow: false,
            x_scale_type: PxScaleType::Linear,
            y_scale_type: PxScaleType::Linear,
            show_points: false,
            interactive: true,
            show_crosshair: true,
            show_tooltip: true,
            hover: None,
            interaction: ChartInteraction::new(0.0, 1.0, 0.0, 1.0)
                .with_mode(InteractionMode::Pan),
        }
    }

    /// Shared chart-interaction state machine used for pan/zoom history,
    /// hover domains and keyboard navigation.
    #[must_use]
    pub fn interaction(&self) -> &ChartInteraction {
        &self.interaction
    }

    /// Configures a sliding X window of `window` units that follows the
    /// newest sample while following is active. `None` disables following.
    pub fn set_follow_window(&mut self, window: Option<f64>) {
        self.follow_window = window.filter(|width| width.is_finite() && *width > 0.0);
        self.follow = self.follow_window.is_some();
        if self.follow {
            self.apply_follow();
        }
        self.layout = None;
    }

    /// The configured follow window width, if any.
    #[must_use]
    pub fn follow_window(&self) -> Option<f64> {
        self.follow_window
    }

    /// Whether the X viewport is currently following the newest sample.
    #[must_use]
    pub fn is_following(&self) -> bool {
        self.follow
    }

    /// Pins the X viewport to the newest sample when following is active.
    fn apply_follow(&mut self) {
        let Some(width) = self.follow_window else {
            return;
        };
        let Some(latest) = self
            .series
            .iter()
            .flat_map(|series| series.points.iter())
            .filter(|point| point.x.is_finite())
            .map(|point| point.x)
            .fold(None::<f64>, |best, x| Some(best.map_or(x, |best: f64| best.max(x))))
        else {
            return;
        };
        let domain = ordered_domain([latest - width, latest], self.viewport.x);
        if domain != self.viewport.x {
            self.viewport.x = domain;
            self.layout = None;
        }
    }

    /// Pauses following, if it was active.
    fn pause_follow(&mut self) {
        self.follow = false;
    }

    /// Sets the X axis scale kind.
    pub fn set_x_scale_type(&mut self, scale: PxScaleType) {
        self.x_scale_type = scale;
        self.invalidate();
    }

    /// Sets the Y axis scale kind.
    pub fn set_y_scale_type(&mut self, scale: PxScaleType) {
        self.y_scale_type = scale;
        self.invalidate();
    }

    /// Sets a series' stroke width in CSS pixels.
    pub fn set_series_stroke_width(&mut self, index: usize, width: f32) {
        if let Some(series) = self.series.get_mut(index) {
            series.stroke_width = width.max(0.1);
        }
    }

    /// Shows or hides point markers on every series.
    pub fn set_show_points(&mut self, show: bool) {
        self.show_points = show;
    }

    /// Enables or disables built-in pan/zoom mouse handling.
    ///
    /// A host that drives the viewport itself (for example a `ChartView`
    /// sharing a `ChartInteraction`) can turn this off while keeping hover
    /// tooltips.
    pub fn set_interactive(&mut self, interactive: bool) {
        self.interactive = interactive;
        if !interactive {
            self.drag = None;
        }
    }

    /// Whether built-in pan/zoom mouse handling is enabled.
    #[must_use]
    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    /// Enables or disables the hover crosshair.
    pub fn set_show_crosshair(&mut self, show: bool) {
        self.show_crosshair = show;
    }

    /// Enables or disables the hover tooltip.
    pub fn set_show_tooltip(&mut self, show: bool) {
        self.show_tooltip = show;
    }

    /// The drawing style.
    #[must_use]
    pub fn style(&self) -> &PlotStyle {
        &self.style
    }

    /// Replaces the drawing style, e.g. after a theme change.
    pub fn set_style(&mut self, style: PlotStyle) {
        self.style = style;
        self.invalidate();
    }

    /// Whether gridlines are drawn.
    #[must_use]
    pub fn grid(&self) -> bool {
        self.grid
    }

    /// Turns gridlines on or off.
    pub fn set_grid(&mut self, grid: bool) {
        self.grid = grid;
    }

    /// Appends a series and returns its index.
    pub fn add_series(&mut self, name: impl Into<SharedString>) -> usize {
        self.series.push(Series::new(name));
        self.series.len() - 1
    }

    /// Overrides a series' colour; by default each series takes a colour from
    /// the style's palette.
    pub fn set_series_color(&mut self, index: usize, color: Hsla) {
        if let Some(series) = self.series.get_mut(index) {
            series.color = Some(color);
        }
    }

    /// Returns a series' effective colour when it has one.
    #[must_use]
    pub fn series_color(&self, index: usize) -> Option<Hsla> {
        self.series.get(index).and_then(|series| series.color)
    }

    /// A series' label.
    #[must_use]
    pub fn series_name(&self, index: usize) -> Option<&str> {
        self.series.get(index).map(|series| series.name.as_ref())
    }

    /// A series' sample count.
    #[must_use]
    pub fn series_len(&self, index: usize) -> usize {
        self.series.get(index).map_or(0, Series::len)
    }

    /// Caps a series' length, dropping the oldest samples as it grows.
    pub fn set_capacity(&mut self, index: usize, capacity: Option<usize>) {
        if let Some(series) = self.series.get_mut(index) {
            series.capacity = capacity.map(|cap| cap.max(2));
        }
    }

    /// Appends one sample to a series.
    ///
    /// Out-of-order X values are kept as given; the plot then decimates the
    /// whole series instead of the visible window, because the visible window
    /// can only be sliced by binary search when X is sorted.
    pub fn push(&mut self, index: usize, x: f64, y: f64) {
        if let Some(series) = self.series.get_mut(index) {
            series.push(x, y);
        }
        if self.follow {
            self.apply_follow();
        }
    }

    /// Appends samples to a series.
    pub fn extend(&mut self, index: usize, points: impl IntoIterator<Item = (f64, f64)>) {
        if let Some(series) = self.series.get_mut(index) {
            for (x, y) in points {
                series.push(x, y);
            }
        }
        if self.follow {
            self.apply_follow();
        }
    }

    /// Drops every sample of a series, keeping its identity and colour.
    pub fn clear(&mut self, index: usize) {
        if let Some(series) = self.series.get_mut(index) {
            series.clear();
        }
    }

    /// The visible X domain.
    #[must_use]
    pub fn x_domain(&self) -> [f64; 2] {
        self.viewport.x
    }

    /// Sets the visible X domain. It is ordered and kept finite.
    pub fn set_x_domain(&mut self, domain: [f64; 2]) {
        self.viewport.x = ordered_domain(domain, self.viewport.x);
        self.initial_x = self.viewport.x;
        self.layout = None;
    }

    /// The fixed Y domain, or `None` when the axis follows the data.
    #[must_use]
    pub fn y_domain(&self) -> Option<[f64; 2]> {
        self.viewport.y
    }

    /// Fixes the Y domain, or returns the axis to following the data.
    pub fn set_y_domain(&mut self, domain: Option<[f64; 2]>) {
        self.viewport.y = domain.map(|domain| ordered_domain(domain, [-1.0, 1.0]));
        self.initial_y = self.viewport.y;
        self.layout = None;
    }

    fn set_viewport_x(&mut self, domain: [f64; 2]) {
        self.viewport.x = ordered_domain(domain, self.viewport.x);
        self.layout = None;
    }

    fn set_viewport_y(&mut self, domain: Option<[f64; 2]>) {
        self.viewport.y = domain.map(|domain| ordered_domain(domain, [-1.0, 1.0]));
        self.layout = None;
    }

    /// Restores both axes to the domains set when the plot was configured,
    /// resuming the follow window when one is configured.
    pub fn reset_view(&mut self) {
        self.viewport.x = self.initial_x;
        self.viewport.y = self.initial_y;
        self.interaction.reset_zoom();
        if self.follow_window.is_some() {
            self.follow = true;
            self.apply_follow();
        } else {
            self.follow = false;
        }
        self.layout = None;
    }

    /// Restores only the X axis to its initial domain (or resumes following).
    pub fn reset_x_axis(&mut self) {
        if self.follow_window.is_some() {
            self.follow = true;
            self.apply_follow();
        } else {
            self.viewport.x = self.initial_x;
        }
        self.layout = None;
    }

    /// Restores only the Y axis to its initial domain (or data-follow).
    pub fn reset_y_axis(&mut self) {
        self.viewport.y = self.initial_y;
        self.layout = None;
    }

    /// The data extent across all series, as `([x0, x1], [y0, y1])`.
    #[must_use]
    pub fn data_bounds(&self) -> Option<([f64; 2], [f64; 2])> {
        let mut extents: Option<([f64; 2], [f64; 2])> = None;
        for series in &self.series {
            for point in series.points.iter() {
                if !point.x.is_finite() || !point.y.is_finite() {
                    continue;
                }
                let entry = extents.get_or_insert((
                    [point.x, point.x],
                    [point.y, point.y],
                ));
                entry.0[0] = entry.0[0].min(point.x);
                entry.0[1] = entry.0[1].max(point.x);
                entry.1[0] = entry.1[0].min(point.y);
                entry.1[1] = entry.1[1].max(point.y);
            }
        }
        extents
    }

    /// Sets the X axis to the data extent, with a small margin.
    ///
    /// When a follow window is configured, Fit resumes following the newest
    /// sample instead.
    pub fn fit_x(&mut self) {
        if self.follow_window.is_some() {
            self.follow = true;
            self.apply_follow();
            self.layout = None;
            return;
        }
        if let Some(([x0, x1], _)) = self.data_bounds() {
            self.set_viewport_x(padded([x0, x1], 0.02));
        }
    }

    /// Sets both axes to the data extent (or resumes following, if a follow
    /// window is configured).
    pub fn fit_all(&mut self) {
        if self.follow_window.is_some() {
            self.follow = true;
            self.viewport.y = None;
            self.apply_follow();
            self.layout = None;
            return;
        }
        if let Some((x, y)) = self.data_bounds() {
            self.set_viewport_x(padded(x, 0.02));
            self.set_viewport_y(Some(padded(y, 0.06)));
        }
    }

    /// Prepares the shared interaction state from the last layout.
    fn prepare_interaction(&mut self) -> bool {
        let Some(layout) = self.layout.clone() else {
            return false;
        };
        let plot_w = (layout.plot[2] - layout.plot[0]).max(1.0);
        let plot_h = (layout.plot[3] - layout.plot[1]).max(1.0);
        self.interaction = self
            .interaction
            .clone()
            .with_x_scale(self.x_scale_type)
            .with_y_scale(self.y_scale_type)
            .with_size(plot_w, plot_h);
        self.interaction.set_viewport_without_history(
            layout.x_domain[0],
            layout.x_domain[1],
            layout.y_domain[0],
            layout.y_domain[1],
        );
        true
    }

    /// Copies the interaction viewport into the plot viewport and keeps the
    /// cached layout scales in step for the rest of the drag.
    fn apply_interaction_domains(&mut self) {
        let x = ordered_domain(self.interaction.x_domain_array(), self.viewport.x);
        let y = ordered_domain(self.interaction.y_domain_array(), [-1.0, 1.0]);
        if x != self.viewport.x {
            self.pause_follow();
            self.viewport.x = x;
        }
        // Any gesture pins Y where it is: an auto Y axis would refit to the
        // newly visible data while panning, which looks like a zoom. Fit
        // returns it to auto.
        self.viewport.y = Some(y);
        if let Some(layout) = &mut self.layout {
            layout.x_domain = x;
            layout.y_domain = y;
            if let Ok(x_scale) = PixelScale::new(
                self.x_scale_type,
                x,
                [layout.plot[0], layout.plot[2]],
            ) {
                layout.x = x_scale;
            }
            if let Ok(y_scale) = PixelScale::new(
                self.y_scale_type,
                y,
                [layout.plot[3], layout.plot[1]],
            ) {
                layout.y = y_scale;
            }
        }
    }

    fn plot_pointer(&self, position: Point<Pixels>) -> Option<[f32; 2]> {
        let layout = self.layout.as_ref()?;
        Some([
            f32::from(position.x - layout.origin.x) - layout.plot[0],
            f32::from(position.y - layout.origin.y) - layout.plot[1],
        ])
    }

    fn sync_interaction_hover(&mut self, position: Point<Pixels>) {
        if let Some(plot) = self.plot_pointer(position) {
            self.interaction.update_hover_pixel(plot[0], plot[1]);
        }
    }

    /// Pans both axes by a pixel delta, using the scales of the last paint.
    pub fn pan_pixels(&mut self, dx: f32, dy: f32) {
        if !self.prepare_interaction() {
            return;
        }
        let old_x = self.viewport.x;
        self.interaction.pan_by_pixels(dx, dy);
        let x = self.interaction.x_domain_array();
        let y = self.interaction.y_domain_array();
        if x != old_x {
            self.pause_follow();
        }
        self.set_viewport_x(x);
        self.set_viewport_y(Some(y));
    }

    /// Zooms both axes by `factor` (`< 1` zooms in), anchored at `position`
    /// when it is inside the plot area and at the centre otherwise.
    pub fn zoom_at(&mut self, factor: f64, position: Option<Point<Pixels>>) {
        let Some(layout) = self.layout.clone() else {
            return;
        };
        if !self.prepare_interaction() {
            return;
        }
        let factor = if factor.is_finite() && factor > 0.0 {
            factor
        } else {
            return;
        };
        let plot_w = (layout.plot[2] - layout.plot[0]).max(1.0);
        let plot_h = (layout.plot[3] - layout.plot[1]).max(1.0);
        let anchor = position.map(|position| {
            [
                f32::from(position.x - layout.origin.x) - layout.plot[0],
                f32::from(position.y - layout.origin.y) - layout.plot[1],
            ]
        });
        let inside = anchor.is_some_and(|[x, y]| {
            x >= 0.0 && x <= plot_w && y >= 0.0 && y <= plot_h
        });
        let [px, py] = if inside {
            anchor.expect("anchor checked inside the plot area")
        } else {
            [plot_w * 0.5, plot_h * 0.5]
        };
        let old_x = self.viewport.x;
        let old_y = self.viewport.y.unwrap_or(layout.y_domain);
        self.interaction.zoom_around_pixel(px, py, factor);
        let x = self.interaction.x_domain_array();
        let y = self.interaction.y_domain_array();
        if x != old_x || y != old_y {
            self.pause_follow();
        }
        self.set_viewport_x(x);
        self.set_viewport_y(Some(y));
    }

    /// Points drawn by the last layout, across all series.
    #[must_use]
    pub fn drawn_points(&self) -> usize {
        self.last_drawn
    }

    /// Samples held by all series.
    #[must_use]
    pub fn samples(&self) -> usize {
        self.series.iter().map(Series::len).sum()
    }

    fn invalidate(&mut self) {
        for series in &mut self.series {
            series.cache = None;
        }
        self.layout = None;
    }

    /// Ensures a series' decimated geometry matches the current inputs.
    fn prepare_series(&mut self, index: usize, x_domain: [f64; 2], budget: usize) {
        let Some(series) = self.series.get_mut(index) else {
            return;
        };
        let key = GeometryKey::new(series.revision, x_domain, budget);
        if series.cache.as_ref().is_some_and(|cache| cache.key == key) {
            return;
        }
        let mut y_extent: Option<[f64; 2]> = None;
        let (visible, points) = if is_sorted(&series.points) {
            let (start, end) = visible_range(&series.points, x_domain);
            let slice = &series.points[start..end];
            for point in slice {
                if point.y.is_finite() {
                    let extent = y_extent.get_or_insert([point.y, point.y]);
                    extent[0] = extent[0].min(point.y);
                    extent[1] = extent[1].max(point.y);
                }
            }
            (slice.len(), decimate(slice, budget))
        } else {
            for point in series.points.iter() {
                if point.y.is_finite() {
                    let extent = y_extent.get_or_insert([point.y, point.y]);
                    extent[0] = extent[0].min(point.y);
                    extent[1] = extent[1].max(point.y);
                }
            }
            let all: &[LinePoint] = &series.points;
            (all.len(), decimate(all, budget))
        };
        series.cache = Some(SeriesGeometry {
            key,
            points,
            visible,
            y_extent,
        });
    }

    /// Resolves the layout for a plot of `size` CSS pixels at `origin`.
    fn layout(&mut self, origin: Point<Pixels>, size: Size<Pixels>) -> PlotGeometry {
        let width = f32::from(size.width).max(0.0);
        let height = f32::from(size.height).max(0.0);
        let plot = [
            MARGIN_LEFT as f32,
            MARGIN_TOP as f32,
            (width - MARGIN_RIGHT as f32).max(0.0),
            (height - MARGIN_BOTTOM as f32).max(0.0),
        ];
        let plot_width = f64::from((plot[2] - plot[0]).max(0.0));
        let plot_height = f64::from((plot[3] - plot[1]).max(0.0));
        let budget = decimation_budget(plot_width);

        // Decimate first: the auto Y domain is the visible data extent.
        let x_domain = ordered_domain(self.viewport.x, [-1.0, 1.0]);
        for index in 0..self.series.len() {
            self.prepare_series(index, x_domain, budget);
        }
        let mut y_extent: Option<[f64; 2]> = None;
        for series in &self.series {
            let Some(cache) = &series.cache else {
                continue;
            };
            let Some(extent) = cache.y_extent else {
                continue;
            };
            let entry = y_extent.get_or_insert(extent);
            entry[0] = entry[0].min(extent[0]);
            entry[1] = entry[1].max(extent[1]);
        }
        let y_domain = if self.y_scale_type.requires_positive() {
            let domain = self.viewport.y.or_else(|| {
                y_extent.map(|extent| {
                    let lo = extent[0].max(f64::MIN_POSITIVE);
                    let hi = extent[1].max(lo);
                    [lo / 1.08, hi * 1.08]
                })
            });
            domain
                .map(|domain| {
                    if domain[0].is_finite()
                        && domain[1].is_finite()
                        && domain[0] > 0.0
                        && domain[1] > domain[0]
                    {
                        domain
                    } else {
                        [1.0, 10.0]
                    }
                })
                .unwrap_or([1.0, 10.0])
        } else {
            // Only the auto extent is rounded to nice ticks; a user viewport
            // is used as is, or every pan step would widen it (a zoom).
            self.viewport
                .y
                .or_else(|| {
                    y_extent.map(|extent| nice_domain(padded(extent, 0.08), self.y_ticks))
                })
                .unwrap_or([-1.0, 1.0])
        };

        let x = PixelScale::new(self.x_scale_type, x_domain, [plot[0], plot[2]])
            .or_else(|_| PixelScale::new(PxScaleType::Linear, x_domain, [plot[0], plot[2]]))
            .expect("linear scale accepts any finite domain");
        let y = PixelScale::new(self.y_scale_type, y_domain, [plot[3], plot[1]])
            .or_else(|_| PixelScale::new(PxScaleType::Linear, y_domain, [plot[3], plot[1]]))
            .expect("linear scale accepts any finite domain");

        let x_tick_count = ((plot_width / 80.0).floor() as usize).clamp(2, self.x_ticks.max(2));
        let y_tick_count = ((plot_height / 36.0).floor() as usize).clamp(2, self.y_ticks.max(2));
        let x_log = self.x_scale_type.requires_positive();
        let y_log = self.y_scale_type.requires_positive();
        let x_ticks = x
            .ticks(x_tick_count)
            .into_iter()
            .map(|tick| Tick {
                value: tick.value,
                position: tick.position,
                label: if x_log {
                    SharedString::from(tick.label)
                } else {
                    format_tick(tick.value)
                },
            })
            .collect();
        let y_ticks = y
            .ticks(y_tick_count)
            .into_iter()
            .map(|tick| Tick {
                value: tick.value,
                position: tick.position,
                label: if y_log {
                    SharedString::from(tick.label)
                } else {
                    format_tick(tick.value)
                },
            })
            .collect();

        let mut series_paths = Vec::with_capacity(self.series.len());
        let mut samples = 0;
        let mut drawn = 0;
        for (index, series) in self.series.iter().enumerate() {
            samples += series.len();
            let Some(cache) = &series.cache else {
                continue;
            };
            drawn += cache.points.len();
            let color = series
                .color
                .unwrap_or_else(|| self.style.palette(index));
            let points = cache
                .points
                .iter()
                .filter(|point| point.x.is_finite() && point.y.is_finite())
                .map(|point| [x.map(point.x), y.map(point.y)])
                .collect();
            series_paths.push(SeriesPath {
                color,
                stroke_width: series.stroke_width,
                visible: cache.visible,
                points,
            });
        }
        self.last_samples = samples;
        self.last_drawn = drawn;
        self.layout = Some(Layout {
            origin,
            plot,
            x,
            y,
            x_domain,
            y_domain,
        });
        self.interaction = self
            .interaction
            .clone()
            .with_x_scale(self.x_scale_type)
            .with_y_scale(self.y_scale_type)
            .with_size(
                (plot[2] - plot[0]).max(1.0),
                (plot[3] - plot[1]).max(1.0),
            );
        self.interaction
            .set_viewport_without_history(x_domain[0], x_domain[1], y_domain[0], y_domain[1]);
        PlotGeometry {
            size: [width, height],
            plot,
            x_domain,
            y_domain,
            x_ticks,
            y_ticks,
            series: series_paths,
            samples,
            drawn,
        }
    }

    /// Resolves the layout for a plot of the given size without a window, for
    /// headless geometry checks.
    #[must_use]
    pub fn geometry(&mut self, width: u32, height: u32) -> PlotGeometry {
        self.layout(
            Point::new(gpui_kit::px(0.0), gpui_kit::px(0.0)),
            Size {
                width: gpui_kit::px(width as f32),
                height: gpui_kit::px(height as f32),
            },
        )
    }
}

impl LinePlot {
    fn interaction_enabled(&self) -> bool {
        self.interactive && self.interaction.mode != InteractionMode::None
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
        if let Some(focus) = self.focus.clone() {
            window.focus(&focus, cx);
        }
        if self.close_menu() {
            cx.notify();
            return;
        }
        if event.click_count >= 2 {
            self.drag = None;
            self.reset_view();
            cx.notify();
            return;
        }
        if !self.interaction_enabled() || !self.prepare_interaction() {
            return;
        }
        let Some(plot) = self.plot_pointer(event.position) else {
            return;
        };
        self.interaction.update_hover_pixel(plot[0], plot[1]);
        // Left-drag: box zoom (in or out by drag direction); Ctrl+left-drag:
        // zoom one axis. Panning is the middle button's.
        if event.modifiers.control {
            self.interaction.start_axis_zoom(plot[0], plot[1]);
            self.drag = Some(PlotDrag::AxisZoom(plot));
        } else {
            self.interaction.start_brush(plot[0], plot[1]);
            self.drag = Some(PlotDrag::BoxZoom);
        }
        cx.notify();
    }

    fn on_middle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(focus) = self.focus.clone() {
            window.focus(&focus, cx);
        }
        if self.close_menu() {
            cx.notify();
            return;
        }
        if !self.interaction_enabled() || !self.prepare_interaction() {
            return;
        }
        self.drag = Some(PlotDrag::Pan(event.position));
        cx.notify();
    }

    fn on_right_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(focus) = self.focus.clone() {
            window.focus(&focus, cx);
        }
        if !self.interactive || !self.prepare_interaction() {
            return;
        }
        self.sync_interaction_hover(event.position);
        self.menu_position = Some(event.position);
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        self.hover = Some(event.position);
        if self.interaction_enabled() && self.prepare_interaction() {
            self.sync_interaction_hover(event.position);
            match self.drag {
                Some(PlotDrag::Pan(last)) => {
                    let dx = f32::from(event.position.x - last.x);
                    let dy = f32::from(event.position.y - last.y);
                    self.interaction.pan_by_pixels(dx, dy);
                    self.apply_interaction_domains();
                    self.drag = Some(PlotDrag::Pan(event.position));
                }
                Some(PlotDrag::BoxZoom) => {
                    if let Some(plot) = self.plot_pointer(event.position) {
                        self.interaction.update_brush(plot[0], plot[1]);
                    }
                }
                Some(PlotDrag::AxisZoom(start)) => {
                    if let Some(plot) = self.plot_pointer(event.position) {
                        self.interaction
                            .update_axis_zoom(plot[0] - start[0], plot[1] - start[1]);
                        self.apply_interaction_domains();
                    }
                }
                None => {}
            }
        }
        cx.notify();
    }

    fn on_left_mouse_up(&mut self, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(PlotDrag::BoxZoom) => {
                self.interaction.finish_brush(true);
                self.apply_interaction_domains();
                cx.notify();
            }
            Some(PlotDrag::AxisZoom(_)) => {
                self.interaction.finish_axis_zoom();
                self.apply_interaction_domains();
                cx.notify();
            }
            Some(PlotDrag::Pan(_)) => {
                self.drag = None;
                cx.notify();
            }
            None => {
                if self.interaction.is_brushing() {
                    self.interaction.finish_brush(true);
                    self.apply_interaction_domains();
                    cx.notify();
                }
            }
        }
    }

    fn on_middle_mouse_up(&mut self, cx: &mut Context<Self>) {
        if matches!(self.drag, Some(PlotDrag::Pan(_))) {
            self.drag = None;
            cx.notify();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && self.close_menu() {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn apply_menu_action(
        &mut self,
        action: ChartMenuAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ChartMenuAction::ResetView => self.reset_view(),
            ChartMenuAction::ZoomIn => self.zoom_at(1.0 / 1.25, None),
            ChartMenuAction::ZoomOut => self.zoom_at(1.25, None),
            ChartMenuAction::ZoomToFit => self.fit_all(),
            ChartMenuAction::ResetXAxis => self.reset_x_axis(),
            ChartMenuAction::ResetYAxis => self.reset_y_axis(),
            ChartMenuAction::ToggleTooltips => {
                self.show_tooltip = !self.show_tooltip;
            }
            ChartMenuAction::ToggleCrosshair => {
                self.show_crosshair = !self.show_crosshair;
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
}

impl Render for LinePlot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        if self.focus.is_none() {
            self.focus = Some(cx.focus_handle());
        }
        let focus = self.focus.clone().expect("focus handle initialised");
        let background = self.style.background;
        let element = paint::PlotElement {
            plot: cx.entity(),
        };
        let wheel_factor = self.style.zoom_factor;
        let mut container = div()
            .relative()
            .size_full()
            .track_focus(&focus)
            .bg(background)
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
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                if !this.interactive {
                    return;
                }
                // The wheel zooms the plot and is consumed here, so the
                // enclosing scroll pane does not move while hovering.
                let delta = event.delta.pixel_delta(gpui_kit::px(40.0));
                cx.stop_propagation();
                let steps = f32::from(delta.y) / 40.0;
                let factor = wheel_factor.powf(f64::from(steps));
                this.zoom_at(factor, Some(event.position));
                cx.notify();
            }))
            .on_pinch(cx.listener(|this, event: &gpui_kit::PinchEvent, _, cx| {
                if !this.interactive {
                    return;
                }
                let Some(factor) = lace_viz::px::interaction::pinch_zoom_factor(event.delta)
                else {
                    return;
                };
                this.zoom_at(factor, Some(event.position));
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.on_key_down(event, cx);
            }));
        if let Some(position) = self.menu_position {
            let menu_style = ChartMenuStyle::from_theme(cx.theme());
            let rows = chart_menu_rows(
                self.show_tooltip,
                self.show_crosshair,
                self.interaction.hover_domain().is_some(),
            );
            let view = cx.entity();
            let menu_view = view.clone();
            let dismiss_view = view;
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
        container.child(element)
    }
}

/// Converts a sample slice to at most `budget` points.
fn decimate(points: &[LinePoint], budget: usize) -> Vec<LinePoint> {
    if points.len() <= budget {
        return points.to_vec();
    }
    lttb_line_points(points, budget)
}

/// Whether X is non-decreasing, i.e. the visible window can be sliced by
/// binary search.
fn is_sorted(points: &[LinePoint]) -> bool {
    points.windows(2).all(|window| window[0].x <= window[1].x)
}

/// The `[start, end)` range of samples to draw: everything inside `domain`,
/// plus one sample on each side so the curve reaches the plot edge.
fn visible_range(points: &[LinePoint], domain: [f64; 2]) -> (usize, usize) {
    if points.is_empty() {
        return (0, 0);
    }
    let [lo, hi] = [domain[0].min(domain[1]), domain[0].max(domain[1])];
    let start = points.partition_point(|point| point.x < lo).saturating_sub(1);
    let end = points
        .partition_point(|point| point.x <= hi)
        .saturating_add(1)
        .min(points.len());
    (start.min(end), end)
}

/// One point per pixel column, capped at the vendored budget.
fn decimation_budget(plot_width: f64) -> usize {
    let width = plot_width.max(0.0) as usize;
    width.clamp(MIN_DECIMATION_WIDTH, DECIMATION_BUDGET)
}

/// Orders a domain and falls back to `fallback` when it is degenerate.
fn ordered_domain(domain: [f64; 2], fallback: [f64; 2]) -> [f64; 2] {
    let [lo, hi] = [domain[0].min(domain[1]), domain[0].max(domain[1])];
    if !lo.is_finite() || !hi.is_finite() || lo >= hi {
        return fallback;
    }
    [lo, hi]
}

/// Grows a degenerate extent by a fraction of its span, or by one when it has
/// no span at all.
fn padded(domain: [f64; 2], fraction: f64) -> [f64; 2] {
    let [lo, hi] = [domain[0].min(domain[1]), domain[0].max(domain[1])];
    if !lo.is_finite() || !hi.is_finite() {
        return [-1.0, 1.0];
    }
    let span = hi - lo;
    let pad = if span > 0.0 {
        span * fraction
    } else {
        lo.abs().max(1.0) * 0.05
    };
    let padded = [lo - pad, hi + pad];
    if padded.iter().all(|value| value.is_finite()) {
        padded
    } else {
        [lo, hi.max(lo + 1.0)]
    }
}

/// Extends a domain to tick boundaries so the top and bottom gridlines sit on
/// the axis ends.
fn nice_domain(domain: [f64; 2], ticks: usize) -> [f64; 2] {
    let domain = ordered_domain(domain, [-1.0, 1.0]);
    let scale = LinearScale::new()
        .domain(domain[0], domain[1])
        .nice(Some(ticks.max(2)));
    ordered_domain(
        [scale.domain_min(), scale.domain_max()],
        domain,
    )
}

/// Formats an axis value without trailing noise; large and small magnitudes
/// switch to exponent form.
fn format_tick(value: f64) -> SharedString {
    let magnitude = value.abs();
    if value == 0.0 {
        return SharedString::from("0");
    }
    if !(1e-3..1e5).contains(&magnitude) {
        return SharedString::from(format!("{value:.1e}"));
    }
    let decimals = if magnitude >= 100.0 {
        0
    } else if magnitude >= 10.0 {
        1
    } else if magnitude >= 1.0 {
        2
    } else {
        3
    };
    SharedString::from(format!("{value:.decimals$}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plot() -> LinePlot {
        let mut plot = LinePlot::new(PlotStyle::default());
        let series = plot.add_series("s");
        for index in 0..10_000 {
            let x = f64::from(index);
            plot.push(series, x, (x * 0.01).sin());
        }
        plot.set_x_domain([0.0, 9_999.0]);
        plot
    }

    #[test]
    fn geometry_decimates_to_the_pixel_width() {
        let mut plot = plot();
        let geometry = plot.geometry(320, 180);
        assert!(geometry.is_drawable());
        assert_eq!(geometry.samples, 10_000);
        let drawn = geometry.series[0].points.len();
        assert!(drawn <= 10_000, "{drawn}");
        assert!(drawn > 100, "{drawn} points for 320 px");
        assert!(plot.drawn_points() > 0);
    }

    #[test]
    fn zooming_the_viewport_redraws_fewer_samples() {
        let mut plot = plot();
        let all = plot.geometry(400, 200).series[0].points.len();
        plot.set_x_domain([4_000.0, 4_100.0]);
        let zoomed = plot.geometry(400, 200).series[0].points.len();
        assert!(zoomed < all, "{zoomed} vs {all}");
        assert!(zoomed >= 2);
    }

    #[test]
    fn appending_keeps_streaming_series_bounded() {
        let mut plot = LinePlot::new(PlotStyle::default());
        let series = plot.add_series("live");
        plot.set_capacity(series, Some(1_000));
        for index in 0..5_000 {
            plot.push(series, f64::from(index), 1.0);
        }
        let len = plot.series_len(series);
        assert!(len <= 1_000, "{len}");
        assert!(len >= 500, "{len}");
    }

    #[test]
    fn fitting_uses_the_data_extent() {
        let mut plot = plot();
        plot.fit_x();
        let domain = plot.x_domain();
        assert!(domain[0] <= 0.0 && domain[1] >= 9_999.0, "{domain:?}");
    }

    #[test]
    fn visible_range_keeps_one_sample_past_each_edge() {
        let points: Vec<_> = (0..10).map(|x| LinePoint::new(f64::from(x), 0.0)).collect();
        let (start, end) = visible_range(&points, [4.5, 6.5]);
        assert_eq!((start, end), (4, 8));
    }

    #[test]
    fn log_axes_map_and_pan_multiplicatively() {
        let mut plot = LinePlot::new(PlotStyle::default());
        let series = plot.add_series("log");
        for value in [1.0, 10.0, 100.0, 1_000.0] {
            plot.push(series, value, value);
        }
        plot.set_x_scale_type(PxScaleType::Log);
        plot.set_y_scale_type(PxScaleType::Log);
        plot.set_x_domain([1.0, 1_000.0]);
        plot.fit_all();
        let geometry = plot.geometry(400, 220);
        assert!(geometry.is_drawable());
        assert!(!geometry.x_ticks.is_empty());
        let before = plot.x_domain();
        plot.pan_pixels(10.0, 0.0);
        let after = plot.x_domain();
        assert!(after[0] > 0.0 && after[1] > after[0]);
        assert_ne!(after[0], before[0]);
        plot.zoom_at(0.5, None);
        let zoomed = plot.x_domain();
        assert!(zoomed[0] > 0.0 && zoomed[0] < zoomed[1]);
    }

    #[test]
    fn tick_labels_stay_short() {
        assert_eq!(format_tick(0.0), "0");
        assert_eq!(format_tick(12.5), "12.5");
        assert_eq!(format_tick(0.25), "0.250");
        assert!(format_tick(1.5e9).contains('e'));
    }

    #[test]
    fn panning_moves_the_domain_by_the_pixel_delta() {
        let mut plot = plot();
        let _ = plot.geometry(400, 200);
        let before = plot.x_domain();
        plot.pan_pixels(-10.0, 0.0);
        let after = plot.x_domain();
        assert!(after[0] > before[0]);
        assert!(after[1] > before[1]);
    }

    #[test]
    fn follow_window_tracks_latest_and_pauses_on_user_view() {
        let mut plot = LinePlot::new(PlotStyle::default());
        let series = plot.add_series("live");
        plot.set_x_domain([0.0, 10.0]);
        plot.set_follow_window(Some(10.0));
        for index in 0..=20 {
            plot.push(series, f64::from(index), f64::from(index).sin());
        }
        assert_eq!(plot.x_domain(), [10.0, 20.0]);
        assert!(plot.is_following());

        let _ = plot.geometry(400, 200);
        plot.pan_pixels(-20.0, 0.0);
        assert!(!plot.is_following());
        let paused = plot.x_domain();
        plot.push(series, 21.0, 0.0);
        assert_eq!(plot.x_domain(), paused);

        plot.reset_view();
        assert!(plot.is_following());
        assert_eq!(plot.x_domain(), [11.0, 21.0]);

        let _ = plot.geometry(400, 200);
        plot.zoom_at(0.5, None);
        assert!(!plot.is_following());
        let zoomed = plot.x_domain();
        plot.push(series, 22.0, 0.0);
        assert_eq!(plot.x_domain(), zoomed);

        plot.fit_x();
        assert!(plot.is_following());
        assert_eq!(plot.x_domain(), [12.0, 22.0]);
    }
}
