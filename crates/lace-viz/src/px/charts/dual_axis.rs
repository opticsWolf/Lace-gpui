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
//! Pure dual y-axis line/scatter chart builder, layout and interaction state.
//!
//! Two vertical axes (left and right) have independent domains and scale
//! kinds. Every series is assigned to one axis. Interaction state tracks a
//! single active axis: pan and zoom change X together with the active Y axis
//! only, while the inactive Y axis keeps its domain.

use super::common::{
    CommonOptions, NumberAccessor, impl_common_builder, tick_counts,
};
use crate::px::ChartError;
use crate::px::interaction::{
    ChartKeyboardAction, MIN_BOX_ZOOM_PIXELS, box_zoom_domains, scale_domain_around,
};
use crate::px::layout::{
    AxisTick, FrameLayout, FrameRequest, PixelScale, Rect, ScaleType, Tooltip, auto_domain,
    format_tick, layout_frame, tooltip_at, validate_range, validate_values,
};

/// Space reserved to the right of the plot for the right axis tick labels.
const RIGHT_AXIS_SPACE: f32 = 46.0;

/// Which vertical axis a series belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum YAxisSide {
    /// Left vertical axis (default).
    #[default]
    Left,
    /// Right vertical axis.
    Right,
}

impl YAxisSide {
    /// Short human-readable name used in legends.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// One resolved dual-axis series.
#[derive(Clone, Debug)]
pub struct DualAxisSeries {
    /// Optional legend label.
    pub label: Option<String>,
    /// Resolved `(x, y)` samples.
    pub points: Vec<(f64, f64)>,
    /// Explicit colour override (`0xRRGGBB`).
    pub color: Option<u32>,
    /// Axis this series is plotted against.
    pub axis: YAxisSide,
}

/// A resolved dual y-axis chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct DualAxisModel {
    /// Series in drawing order.
    pub series: Vec<DualAxisSeries>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// X axis scale kind.
    pub x_scale: ScaleType,
    /// Left Y axis scale kind.
    pub left_scale: ScaleType,
    /// Right Y axis scale kind.
    pub right_scale: ScaleType,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Left Y domain.
    pub left_domain: [f64; 2],
    /// Right Y domain.
    pub right_domain: [f64; 2],
    /// Optional right Y axis label.
    pub right_y_label: Option<String>,
    /// Stroke width in CSS pixels.
    pub stroke_width: f32,
    /// Draw point markers (scatter mode).
    pub show_points: bool,
    /// Marker radius in CSS pixels.
    pub point_radius: f32,
    /// Active axis carried into the painter.
    pub active_axis: YAxisSide,
}

impl DualAxisModel {
    /// Returns a clone with overridden viewport domains and active axis.
    #[must_use]
    pub fn with_viewport(
        &self,
        x_domain: [f64; 2],
        left_domain: [f64; 2],
        right_domain: [f64; 2],
        active_axis: YAxisSide,
    ) -> Self {
        let mut model = self.clone();
        model.x_domain = x_domain;
        model.left_domain = left_domain;
        model.right_domain = right_domain;
        model.active_axis = active_axis;
        model
    }

    /// The axis a series is assigned to.
    #[must_use]
    pub fn axis_of_series(&self, index: usize) -> Option<YAxisSide> {
        self.series.get(index).map(|series| series.axis)
    }

    /// Resolves the pure layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<DualAxisLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        let legend = self
            .series
            .iter()
            .enumerate()
            .filter_map(|(index, series)| {
                series.label.as_ref().map(|label| crate::px::layout::LegendEntry {
                    label: format!("{label} ({})", series.axis.label()),
                    series: index,
                })
            })
            .collect::<Vec<_>>();
        let legend = if self.options.show_legend {
            legend
        } else {
            Vec::new()
        };
        let mut frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(
                    self.options.title.as_deref(),
                    self.options.x_label.as_deref(),
                    self.options.y_label.as_deref(),
                )
                .legend(&legend, self.options.legend_position),
        );
        frame.plot.width = (frame.plot.width - RIGHT_AXIS_SPACE).max(0.0);
        let plot = frame.plot;
        let x = PixelScale::new(self.x_scale, self.x_domain, [plot.x, plot.right()])?;
        let left = PixelScale::new(self.left_scale, self.left_domain, [plot.bottom(), plot.y])?;
        let right =
            PixelScale::new(self.right_scale, self.right_domain, [plot.bottom(), plot.y])?;
        let (xt, yt) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.x_ticks = x.ticks(xt);
        frame.y_ticks = left.ticks(yt);
        let right_ticks = right.ticks(yt);
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        crate::px::annotations::apply_annotations(&mut frame, &self.options.annotations, &x, &left);
        let series = self
            .series
            .iter()
            .map(|series| {
                let scale = if series.axis == YAxisSide::Right {
                    &right
                } else {
                    &left
                };
                let mut points = Vec::new();
                let mut datum = Vec::new();
                for (dx, dy) in &series.points {
                    if !dx.is_finite() || !dy.is_finite() {
                        continue;
                    }
                    points.push([x.map(*dx), scale.map(*dy)]);
                    datum.push([*dx, *dy]);
                }
                DualAxisSeriesLayout {
                    label: series.label.clone(),
                    color: series.color,
                    axis: series.axis,
                    visible: points.len(),
                    points,
                    datum,
                }
            })
            .collect();
        Ok(DualAxisLayout {
            frame,
            x_domain: self.x_domain,
            left_domain: self.left_domain,
            right_domain: self.right_domain,
            right_ticks,
            series,
        })
    }
}

/// One series' polyline in chart-local pixels.
#[derive(Clone, Debug)]
pub struct DualAxisSeriesLayout {
    /// Optional label.
    pub label: Option<String>,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Axis the series was plotted against.
    pub axis: YAxisSide,
    /// Number of finite samples.
    pub visible: usize,
    /// Pixel vertices (not clamped to the plot rectangle).
    pub points: Vec<[f32; 2]>,
    /// Domain coordinates of the points.
    pub datum: Vec<[f64; 2]>,
}

/// Pure layout of a dual y-axis chart.
#[derive(Clone, Debug)]
pub struct DualAxisLayout {
    /// Shared frame, ticks, legend and title anchors.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Left Y domain.
    pub left_domain: [f64; 2],
    /// Right Y domain.
    pub right_domain: [f64; 2],
    /// Right Y axis ticks.
    pub right_ticks: Vec<AxisTick>,
    /// Series in drawing order.
    pub series: Vec<DualAxisSeriesLayout>,
}

impl DualAxisLayout {
    /// Nearest-sample hover tooltip within `max_distance` pixels.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32, max_distance: f32) -> Option<Tooltip> {
        let mut best: Option<(f32, usize, usize)> = None;
        for (series_index, series) in self.series.iter().enumerate() {
            for (point_index, point) in series.points.iter().enumerate() {
                let dx = point[0] - x;
                let dy = point[1] - y;
                let distance = dx * dx + dy * dy;
                if best.is_none_or(|(best_distance, _, _)| distance < best_distance) {
                    best = Some((distance, series_index, point_index));
                }
            }
        }
        let (distance, series_index, point_index) = best?;
        if distance > max_distance * max_distance {
            return None;
        }
        let series = &self.series[series_index];
        let datum = series.datum[point_index];
        let name = series.label.as_deref().unwrap_or("series");
        Some(tooltip_at(
            [x, y],
            format!(
                "{name} ({}): ({}, {})",
                series.axis.label(),
                format_tick(datum[0]),
                format_tick(datum[1])
            ),
            self.frame.size,
        ))
    }
}

/// Fluent builder for a dual y-axis line/scatter chart over any data slice.
pub struct DualAxisChart<T = (f64, f64)> {
    data: Vec<T>,
    x_fn: Option<NumberAccessor<T>>,
    y_fn: Option<NumberAccessor<T>>,
    extra: Vec<DualAxisSeries>,
    primary_label: Option<String>,
    primary_axis: YAxisSide,
    pub(crate) options: CommonOptions,
    x_scale: ScaleType,
    left_scale: ScaleType,
    right_scale: ScaleType,
    x_range: Option<[f64; 2]>,
    left_range: Option<[f64; 2]>,
    right_range: Option<[f64; 2]>,
    right_y_label: Option<String>,
    stroke_width: f32,
    show_points: bool,
    point_radius: f32,
}

impl<T: 'static> DualAxisChart<T> {
    /// Maps data items to X values.
    pub fn x<F>(mut self, accessor: F) -> Self
    where
        F: Fn(&T) -> f64 + 'static,
    {
        self.x_fn = Some(Box::new(accessor));
        self
    }

    /// Maps data items to Y values for the primary series.
    pub fn y<F>(mut self, accessor: F) -> Self
    where
        F: Fn(&T) -> f64 + 'static,
    {
        self.y_fn = Some(Box::new(accessor));
        self
    }

    /// Legend label for the primary series.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.primary_label = Some(label.into());
        self
    }

    /// Assigns the primary series to `axis`.
    pub fn axis(mut self, axis: YAxisSide) -> Self {
        self.primary_axis = axis;
        self
    }

    /// Adds a series plotted against the left axis.
    pub fn add_series(mut self, label: impl Into<String>, x: &[f64], y: &[f64]) -> Self {
        self.extra.push(DualAxisSeries {
            label: Some(label.into()),
            points: x.iter().copied().zip(y.iter().copied()).collect(),
            color: None,
            axis: YAxisSide::Left,
        });
        self
    }

    /// Adds a series assigned to `axis`.
    pub fn add_series_on(
        mut self,
        label: impl Into<String>,
        x: &[f64],
        y: &[f64],
        axis: YAxisSide,
    ) -> Self {
        self.extra.push(DualAxisSeries {
            label: Some(label.into()),
            points: x.iter().copied().zip(y.iter().copied()).collect(),
            color: None,
            axis,
        });
        self
    }

    /// Adds a series plotted against the right axis.
    pub fn add_right_series(
        self,
        label: impl Into<String>,
        x: &[f64],
        y: &[f64],
    ) -> Self {
        self.add_series_on(label, x, y, YAxisSide::Right)
    }

    /// Sets the X axis scale.
    pub fn x_scale(mut self, scale: ScaleType) -> Self {
        self.x_scale = scale;
        self
    }

    /// Sets the left Y axis scale.
    pub fn left_scale(mut self, scale: ScaleType) -> Self {
        self.left_scale = scale;
        self
    }

    /// Sets the left Y axis scale.
    pub fn y_scale(self, scale: ScaleType) -> Self {
        self.left_scale(scale)
    }

    /// Sets the right Y axis scale.
    pub fn right_scale(mut self, scale: ScaleType) -> Self {
        self.right_scale = scale;
        self
    }

    /// Sets the right Y axis scale.
    pub fn y2_scale(self, scale: ScaleType) -> Self {
        self.right_scale(scale)
    }

    /// Fixes the X domain.
    pub fn x_range(mut self, min: f64, max: f64) -> Self {
        self.x_range = Some([min, max]);
        self
    }

    /// Fixes the left Y domain.
    pub fn left_range(mut self, min: f64, max: f64) -> Self {
        self.left_range = Some([min, max]);
        self
    }

    /// Fixes the left Y domain.
    pub fn y_range(self, min: f64, max: f64) -> Self {
        self.left_range(min, max)
    }

    /// Fixes the right Y domain.
    pub fn right_range(mut self, min: f64, max: f64) -> Self {
        self.right_range = Some([min, max]);
        self
    }

    /// Fixes the right Y domain.
    pub fn y2_range(self, min: f64, max: f64) -> Self {
        self.right_range(min, max)
    }

    /// Sets the right Y axis label.
    pub fn y2_label(mut self, label: impl Into<String>) -> Self {
        self.right_y_label = Some(label.into());
        self
    }

    /// Sets the stroke width.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width.max(0.1);
        self
    }

    /// Draws point markers on the series.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Sets the marker radius.
    pub fn point_radius(mut self, radius: f32) -> Self {
        self.point_radius = radius.max(0.5);
        self
    }

    /// Resolves accessors and validates the data.
    pub fn resolve(&self) -> Result<DualAxisModel, ChartError> {
        let x_fn = self
            .x_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("dual_axis.x"))?;
        let y_fn = self
            .y_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("dual_axis.y"))?;
        if self.data.is_empty() {
            return Err(ChartError::EmptyData { field: "dual_axis.data" });
        }
        let points = self
            .data
            .iter()
            .map(|item| (x_fn(item), y_fn(item)))
            .collect();
        let mut series = Vec::with_capacity(1 + self.extra.len());
        series.push(DualAxisSeries {
            label: self.primary_label.clone(),
            points,
            color: self.options.color,
            axis: self.primary_axis,
        });
        for extra in &self.extra {
            if extra.points.is_empty() {
                return Err(ChartError::EmptyData {
                    field: "dual_axis.series",
                });
            }
            series.push(extra.clone());
        }
        let all_x: Vec<f64> = series
            .iter()
            .flat_map(|series| series.points.iter().map(|(x, _)| *x))
            .collect();
        validate_values(&all_x, self.x_scale, "x")?;
        let left_values: Vec<f64> = series
            .iter()
            .filter(|series| series.axis == YAxisSide::Left)
            .flat_map(|series| series.points.iter().map(|(_, y)| *y))
            .collect();
        let right_values: Vec<f64> = series
            .iter()
            .filter(|series| series.axis == YAxisSide::Right)
            .flat_map(|series| series.points.iter().map(|(_, y)| *y))
            .collect();
        validate_values(&left_values, self.left_scale, "left_y")?;
        validate_values(&right_values, self.right_scale, "right_y")?;
        let x_domain = match self.x_range {
            Some(range) => {
                validate_range(range, self.x_scale, "x_range")?;
                range
            }
            None => auto_domain(self.x_scale, all_x, 0.05),
        };
        let left_domain = match self.left_range {
            Some(range) => {
                validate_range(range, self.left_scale, "left_range")?;
                range
            }
            None => auto_domain(self.left_scale, left_values, 0.05),
        };
        let right_domain = match self.right_range {
            Some(range) => {
                validate_range(range, self.right_scale, "right_range")?;
                range
            }
            None => auto_domain(self.right_scale, right_values, 0.05),
        };
        if let Some([w, h]) = self.options.size
            && (w <= 0.0 || h <= 0.0)
        {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        Ok(DualAxisModel {
            series,
            options: self.options.clone(),
            x_scale: self.x_scale,
            left_scale: self.left_scale,
            right_scale: self.right_scale,
            x_domain,
            left_domain,
            right_domain,
            right_y_label: self.right_y_label.clone(),
            stroke_width: self.stroke_width,
            show_points: self.show_points,
            point_radius: self.point_radius,
            active_axis: YAxisSide::Left,
        })
    }

    /// Resolves and lays the chart out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<DualAxisLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(DualAxisChart, T);

/// Creates a dual y-axis chart builder over `data`.
///
/// The primary series is on the left axis by default; add more series with
/// [`DualAxisChart::add_series_on`] or [`DualAxisChart::add_right_series`].
pub fn dual_axis<T: 'static + Clone>(data: &[T]) -> DualAxisChart<T> {
    DualAxisChart {
        data: data.to_vec(),
        x_fn: None,
        y_fn: None,
        extra: Vec::new(),
        primary_label: None,
        primary_axis: YAxisSide::Left,
        options: CommonOptions::default(),
        x_scale: ScaleType::Linear,
        left_scale: ScaleType::Linear,
        right_scale: ScaleType::Linear,
        x_range: None,
        left_range: None,
        right_range: None,
        right_y_label: None,
        stroke_width: 1.5,
        show_points: false,
        point_radius: 3.0,
    }
}

/// Box-zoom/axis-zoom drag started on a dual-axis chart.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DualAxisZoomStart {
    x: [f64; 2],
    y: [f64; 2],
    axis: YAxisSide,
    focus_x: f64,
    focus_y: f64,
}

/// Interaction state for a dual y-axis chart.
#[derive(Clone, Debug, PartialEq)]
pub struct DualAxisInteraction {
    original_x: [f64; 2],
    original_left: [f64; 2],
    original_right: [f64; 2],
    x: [f64; 2],
    left: [f64; 2],
    right: [f64; 2],
    x_scale: ScaleType,
    left_scale: ScaleType,
    right_scale: ScaleType,
    plot_size: (f32, f32),
    active: YAxisSide,
    brush_start: Option<(f32, f32)>,
    brush_end: Option<(f32, f32)>,
    axis_zoom: Option<DualAxisZoomStart>,
}

impl DualAxisInteraction {
    /// Creates interaction state from the model's resolved domains.
    #[must_use]
    pub fn new(model: &DualAxisModel, plot_size: (f32, f32)) -> Self {
        Self {
            original_x: model.x_domain,
            original_left: model.left_domain,
            original_right: model.right_domain,
            x: model.x_domain,
            left: model.left_domain,
            right: model.right_domain,
            x_scale: model.x_scale,
            left_scale: model.left_scale,
            right_scale: model.right_scale,
            plot_size: (plot_size.0.max(1.0), plot_size.1.max(1.0)),
            active: model.active_axis,
            brush_start: None,
            brush_end: None,
            axis_zoom: None,
        }
    }

    /// Sets the plot dimensions in CSS pixels.
    #[must_use]
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        self.plot_size = (width.max(1.0), height.max(1.0));
        self
    }

    /// Current X domain.
    #[must_use]
    pub fn x_domain(&self) -> [f64; 2] {
        self.x
    }

    /// Current left Y domain.
    #[must_use]
    pub fn left_domain(&self) -> [f64; 2] {
        self.left
    }

    /// Current right Y domain.
    #[must_use]
    pub fn right_domain(&self) -> [f64; 2] {
        self.right
    }

    /// The active Y axis.
    #[must_use]
    pub const fn active_axis(&self) -> YAxisSide {
        self.active
    }

    /// The active Y domain.
    #[must_use]
    pub fn active_y_domain(&self) -> [f64; 2] {
        match self.active {
            YAxisSide::Left => self.left,
            YAxisSide::Right => self.right,
        }
    }

    fn domain_for(&self, axis: YAxisSide) -> [f64; 2] {
        match axis {
            YAxisSide::Left => self.left,
            YAxisSide::Right => self.right,
        }
    }

    fn scale_for(&self, axis: YAxisSide) -> ScaleType {
        match axis {
            YAxisSide::Left => self.left_scale,
            YAxisSide::Right => self.right_scale,
        }
    }

    fn set_domain_for(&mut self, axis: YAxisSide, domain: [f64; 2]) {
        match axis {
            YAxisSide::Left => self.left = domain,
            YAxisSide::Right => self.right = domain,
        }
    }

    /// Makes `axis` active; returns whether the active axis changed.
    pub fn set_active_axis(&mut self, axis: YAxisSide) -> bool {
        if self.active == axis {
            return false;
        }
        self.active = axis;
        true
    }

    /// Activates the axis a series belongs to.
    pub fn activate_series(&mut self, model: &DualAxisModel, index: usize) -> bool {
        let Some(axis) = model.axis_of_series(index) else {
            return false;
        };
        self.set_active_axis(axis)
    }

    /// Returns the axis whose line, ticks or label area contains `pixel`.
    ///
    /// `plot` is the plot rectangle in chart-local pixels and `margin` is the
    /// width of the label strip beside each axis.
    #[must_use]
    pub fn axis_at_pixel(plot: Rect, pixel: [f32; 2], margin: f32) -> Option<YAxisSide> {
        let margin = margin.max(4.0);
        if pixel[1] < plot.y - 4.0 || pixel[1] > plot.bottom() + 4.0 {
            return None;
        }
        let left_band = pixel[0] >= plot.x - margin && pixel[0] <= plot.x + 4.0;
        let right_band = pixel[0] >= plot.right() - 4.0 && pixel[0] <= plot.right() + margin;
        match (left_band, right_band) {
            (true, true) => {
                // Narrow plots: choose the closer axis line.
                let to_left = (pixel[0] - plot.x).abs();
                let to_right = (pixel[0] - plot.right()).abs();
                Some(if to_left <= to_right {
                    YAxisSide::Left
                } else {
                    YAxisSide::Right
                })
            }
            (true, false) => Some(YAxisSide::Left),
            (false, true) => Some(YAxisSide::Right),
            (false, false) => None,
        }
    }

    /// Nearest series within `max_distance` pixels of `pixel`, using points
    /// and line segments mapped through the current domains.
    #[must_use]
    pub fn hit_series(
        &self,
        model: &DualAxisModel,
        plot: Rect,
        pixel: [f32; 2],
        max_distance: f32,
    ) -> Option<usize> {
        let x_scale = PixelScale::new(self.x_scale, self.x, [plot.x, plot.right()]).ok()?;
        let mut best: Option<(f32, usize)> = None;
        for (index, series) in model.series.iter().enumerate() {
            let y_scale = PixelScale::new(
                self.scale_for(series.axis),
                self.domain_for(series.axis),
                [plot.bottom(), plot.y],
            )
            .ok()?;
            let points: Vec<[f32; 2]> = series
                .points
                .iter()
                .filter(|(x, y)| x.is_finite() && y.is_finite())
                .map(|(x, y)| [x_scale.map(*x), y_scale.map(*y)])
                .collect();
            let mut nearest = f32::INFINITY;
            for point in &points {
                let distance = (point[0] - pixel[0]).hypot(point[1] - pixel[1]);
                nearest = nearest.min(distance);
            }
            if points.len() >= 2 {
                for pair in points.windows(2) {
                    nearest = nearest.min(point_segment_distance(pixel, pair[0], pair[1]));
                }
            }
            if nearest <= max_distance && best.is_none_or(|(distance, _)| nearest < distance) {
                best = Some((nearest, index));
            }
        }
        best.map(|(_, index)| index)
    }

    /// Handles a click on the chart: an axis click switches to that axis, a
    /// series click switches to the series' axis.
    ///
    /// Returns whether the active axis changed.
    pub fn click_at(
        &mut self,
        model: &DualAxisModel,
        plot: Rect,
        pixel: [f32; 2],
        axis_margin: f32,
        hit_tolerance: f32,
    ) -> bool {
        if let Some(axis) = Self::axis_at_pixel(plot, pixel, axis_margin) {
            return self.set_active_axis(axis);
        }
        if let Some(index) = self.hit_series(model, plot, pixel, hit_tolerance) {
            return self.activate_series(model, index);
        }
        false
    }

    fn x_pixels(&self) -> Option<PixelScale> {
        PixelScale::new(self.x_scale, self.x, [0.0, self.plot_size.0]).ok()
    }

    fn y_pixels(&self, axis: YAxisSide) -> Option<PixelScale> {
        PixelScale::new(
            self.scale_for(axis),
            self.domain_for(axis),
            [self.plot_size.1, 0.0],
        )
        .ok()
    }

    fn point_to_domain(&self, x: f32, y: f32) -> (f64, f64) {
        let dx = self
            .x_pixels()
            .and_then(|scale| scale.invert(x))
            .unwrap_or(self.x[0]);
        let dy = self
            .y_pixels(self.active)
            .and_then(|scale| scale.invert(y))
            .unwrap_or_else(|| self.active_y_domain()[0]);
        (dx, dy)
    }

    fn pan_domain(
        domain: [f64; 2],
        delta_px: f32,
        extent: f32,
        scale: ScaleType,
        invert: bool,
    ) -> [f64; 2] {
        if !delta_px.is_finite() || extent <= 0.0 {
            return domain;
        }
        let t = f64::from(delta_px) / f64::from(extent);
        if scale.requires_positive() {
            if domain[0] <= 0.0 || domain[1] <= 0.0 {
                return domain;
            }
            let span = (domain[1].ln() - domain[0].ln()).max(1e-12);
            let factor = if invert { (-t * span).exp() } else { (t * span).exp() };
            [domain[0] * factor, domain[1] * factor]
        } else {
            let shift = t * (domain[1] - domain[0]);
            if invert {
                [domain[0] - shift, domain[1] - shift]
            } else {
                [domain[0] + shift, domain[1] + shift]
            }
        }
    }

    /// Pans X and the active Y axis by a plot-local pixel delta. The inactive
    /// Y axis keeps its domain.
    pub fn pan_by_pixels(&mut self, dx: f32, dy: f32) {
        let (width, height) = self.plot_size;
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let nx = Self::pan_domain(self.x, dx, width, self.x_scale, true);
        let axis = self.active;
        let ny = Self::pan_domain(
            self.domain_for(axis),
            dy,
            height,
            self.scale_for(axis),
            false,
        );
        self.x = nx;
        self.set_domain_for(axis, ny);
    }

    fn zoom_domain(&mut self, focus_x: f64, focus_y: f64, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let nx = scale_domain_around(self.x, focus_x, factor, self.x_scale).unwrap_or(self.x);
        let axis = self.active;
        let ny = scale_domain_around(self.domain_for(axis), focus_y, factor, self.scale_for(axis))
            .unwrap_or_else(|| self.domain_for(axis));
        self.x = nx;
        self.set_domain_for(axis, ny);
    }

    /// Zooms X and the active Y axis about a plot-local pixel by `factor`
    /// (`< 1` zooms in). The inactive Y axis keeps its domain.
    pub fn zoom_around_pixel(&mut self, mouse_x: f32, mouse_y: f32, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let (focus_x, focus_y) = self.point_to_domain(mouse_x, mouse_y);
        self.zoom_domain(focus_x, focus_y, factor);
    }

    /// Zooms X and the active Y axis about a domain focal point.
    pub fn zoom_around_domain(&mut self, focus_x: f64, focus_y: f64, factor: f64) {
        self.zoom_domain(focus_x, focus_y, factor);
    }

    /// Starts a continuous Ctrl+drag axis zoom anchored at a plot-local pixel.
    pub fn start_axis_zoom(&mut self, x: f32, y: f32) {
        let (focus_x, focus_y) = self.point_to_domain(x, y);
        let axis = self.active;
        self.axis_zoom = Some(DualAxisZoomStart {
            x: self.x,
            y: self.domain_for(axis),
            axis,
            focus_x,
            focus_y,
        });
    }

    /// Whether a Ctrl+drag axis zoom is in progress.
    #[must_use]
    pub fn is_axis_zooming(&self) -> bool {
        self.axis_zoom.is_some()
    }

    /// Applies Ctrl+drag movement from the start point in screen pixels.
    pub fn update_axis_zoom(&mut self, dx_px: f32, dy_px: f32) -> bool {
        let Some(start) = self.axis_zoom else {
            return false;
        };
        if !dx_px.is_finite() || !dy_px.is_finite() {
            return false;
        }
        let factor_x = (-f64::from(dx_px) / 100.0).exp();
        let factor_y = (f64::from(dy_px) / 100.0).exp();
        let nx = scale_domain_around(start.x, start.focus_x, factor_x, self.x_scale)
            .unwrap_or(self.x);
        let ny = scale_domain_around(
            start.y,
            start.focus_y,
            factor_y,
            self.scale_for(start.axis),
        )
        .unwrap_or(start.y);
        let changed = nx != self.x || ny != self.domain_for(start.axis);
        self.x = nx;
        self.set_domain_for(start.axis, ny);
        changed
    }

    /// Finishes a Ctrl+drag axis zoom.
    pub fn finish_axis_zoom(&mut self) -> bool {
        self.axis_zoom.take().is_some()
    }

    /// Cancels a Ctrl+drag axis zoom and restores the pre-drag domains.
    pub fn cancel_axis_zoom(&mut self) {
        if let Some(start) = self.axis_zoom.take() {
            self.x = start.x;
            self.set_domain_for(start.axis, start.y);
        }
    }

    /// Begins a box-zoom selection at a plot-local pixel.
    pub fn start_brush(&mut self, x: f32, y: f32) {
        self.brush_start = Some((x, y));
        self.brush_end = Some((x, y));
    }

    /// Extends the active box-zoom selection.
    pub fn update_brush(&mut self, x: f32, y: f32) {
        if self.brush_start.is_some() {
            self.brush_end = Some((x, y));
        }
    }

    /// Finishes a box zoom. X and the active Y axis change in the same
    /// direction; the inactive Y axis keeps its domain.
    pub fn finish_brush(&mut self, apply_zoom: bool) -> Option<[[f64; 2]; 2]> {
        let start = self.brush_start?;
        let end = self.brush_end?;
        let axis = self.active;
        let domains = box_zoom_domains(
            self.x,
            self.domain_for(axis),
            self.x_scale,
            self.scale_for(axis),
            self.plot_size,
            start,
            end,
        );
        self.cancel_brush();
        let domains = domains?;
        if apply_zoom {
            self.x = domains[0];
            self.set_domain_for(axis, domains[1]);
        }
        Some(domains)
    }

    /// Cancels the active box-zoom selection.
    pub fn cancel_brush(&mut self) {
        self.brush_start = None;
        self.brush_end = None;
    }

    /// Active brush rectangle in plot-local pixels, ordered.
    #[must_use]
    pub fn current_brush_selection(&self) -> Option<(f32, f32, f32, f32)> {
        let (sx, sy) = self.brush_start?;
        let (ex, ey) = self.brush_end?;
        Some((sx.min(ex), sy.min(ey), sx.max(ex), sy.max(ey)))
    }

    /// Whether a box-zoom selection is active.
    #[must_use]
    pub fn is_brushing(&self) -> bool {
        self.brush_start.is_some()
    }

    /// Resets both Y axes and X to their original domains.
    pub fn reset_view(&mut self) {
        self.x = self.original_x;
        self.left = self.original_left;
        self.right = self.original_right;
    }

    /// Fits X and both Y axes to the model's resolved domains.
    pub fn fit(&mut self, model: &DualAxisModel) {
        self.x = model.x_domain;
        self.left = model.left_domain;
        self.right = model.right_domain;
    }

    /// Resets only the X axis to its original domain.
    pub fn reset_x_axis(&mut self) {
        self.x = self.original_x;
    }

    /// Resets both Y axes to their original domains.
    pub fn reset_y_axis(&mut self) {
        self.left = self.original_left;
        self.right = self.original_right;
    }

    /// Updates the X and Y scales after a config change.
    pub fn sync_scales(&mut self, model: &DualAxisModel) {
        self.x_scale = model.x_scale;
        self.left_scale = model.left_scale;
        self.right_scale = model.right_scale;
    }

    /// Applies a keyboard navigation action to X and the active Y axis
    /// (`ResetZoom` resets both Y axes as well).
    pub fn apply_keyboard_action(
        &mut self,
        action: ChartKeyboardAction,
        pan_step_px: f32,
        zoom_factor: f64,
    ) {
        let pan_step = if pan_step_px.is_finite() && pan_step_px > 0.0 {
            pan_step_px
        } else {
            40.0
        };
        let zoom_factor = if zoom_factor.is_finite() && zoom_factor > 1.0 {
            zoom_factor
        } else {
            1.1
        };
        let (width, height) = self.plot_size;
        match action {
            ChartKeyboardAction::ZoomIn => {
                self.zoom_around_pixel(width * 0.5, height * 0.5, 1.0 / zoom_factor);
            }
            ChartKeyboardAction::ZoomOut => {
                self.zoom_around_pixel(width * 0.5, height * 0.5, zoom_factor);
            }
            ChartKeyboardAction::PanLeft => self.pan_by_pixels(pan_step, 0.0),
            ChartKeyboardAction::PanRight => self.pan_by_pixels(-pan_step, 0.0),
            ChartKeyboardAction::PanUp => self.pan_by_pixels(0.0, pan_step),
            ChartKeyboardAction::PanDown => self.pan_by_pixels(0.0, -pan_step),
            ChartKeyboardAction::ResetZoom => self.reset_view(),
        }
    }

    /// Minimum brush drag size, exposed for callers that filter clicks.
    #[must_use]
    pub const fn min_brush_pixels() -> f32 {
        MIN_BOX_ZOOM_PIXELS
    }
}

fn point_segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let length_sq = dx * dx + dy * dy;
    if length_sq <= f32::EPSILON {
        return (p[0] - a[0]).hypot(p[1] - a[1]);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length_sq).clamp(0.0, 1.0);
    let closest = [a[0] + dx * t, a[1] + dy * t];
    (p[0] - closest[0]).hypot(p[1] - closest[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> DualAxisModel {
        let data = [(0.0, 10.0), (1.0, 20.0), (2.0, 15.0), (3.0, 30.0)];
        let x = [0.0, 1.0, 2.0, 3.0];
        let y2 = [1.0, 10.0, 100.0, 1000.0];
        dual_axis(&data)
            .x(|point| point.0)
            .y(|point| point.1)
            .label("temperature")
            .add_right_series("pressure", &x, &y2)
            .y2_scale(ScaleType::Log)
            .y2_label("pressure (log)")
            .resolve()
            .unwrap()
    }

    #[test]
    fn dual_axis_assigns_series_to_independent_axes() {
        let model = model();
        assert_eq!(model.series.len(), 2);
        assert_eq!(model.axis_of_series(0), Some(YAxisSide::Left));
        assert_eq!(model.axis_of_series(1), Some(YAxisSide::Right));
        assert_eq!(model.axis_of_series(2), None);
        assert!(model.left_domain[0] < 10.0 && model.left_domain[1] > 30.0);
        assert!(model.right_domain[0] > 0.0 && model.right_domain[1] > 1000.0);
        let layout = model.layout(420.0, 240.0).unwrap();
        assert!(layout.frame.plot.width > 100.0);
        assert!(!layout.right_ticks.is_empty());
        let legend = layout.frame.legend.as_ref().unwrap();
        assert!(legend.items[0].label.contains("left"));
        assert!(legend.items[1].label.contains("right"));
        assert_eq!(layout.series[0].axis, YAxisSide::Left);
        assert_eq!(layout.series[1].axis, YAxisSide::Right);
        // Series are mapped against different scales: same pixel y need not
        // match. Check both fall within the plot vertically.
        for series in &layout.series {
            for point in &series.points {
                assert!(point[1] >= layout.frame.plot.y - 0.5);
                assert!(point[1] <= layout.frame.plot.bottom() + 0.5);
            }
        }
        // Assigning a non-positive value to the right log axis is rejected.
        let data = [(0.0, -1.0)];
        assert!(
            dual_axis(&data)
                .x(|point| point.0)
                .y(|point| point.1)
                .add_right_series("log", &[0.0], &[0.0])
                .y2_scale(ScaleType::Log)
                .resolve()
                .is_err()
        );
    }

    #[test]
    fn dual_axis_active_axis_switches_from_series_and_axis_clicks() {
        let model = model();
        let layout = model.layout(420.0, 240.0).unwrap();
        let plot = layout.frame.plot;
        let mut state = DualAxisInteraction::new(&model, (plot.width, plot.height));
        assert_eq!(state.active_axis(), YAxisSide::Left);

        // Clicking the right series switches to the right axis.
        let right_point = layout.series[1].points[1];
        assert!(state.click_at(&model, plot, right_point, 48.0, 12.0));
        assert_eq!(state.active_axis(), YAxisSide::Right);

        // Clicking the left series switches back to the left axis.
        let left_point = layout.series[0].points[2];
        assert!(state.click_at(&model, plot, left_point, 48.0, 12.0));
        assert_eq!(state.active_axis(), YAxisSide::Left);

        // Clicking the right axis label area activates the right axis.
        let center_y = plot.y + plot.height * 0.5;
        assert!(state.click_at(
            &model,
            plot,
            [plot.right() + 18.0, center_y],
            48.0,
            12.0
        ));
        assert_eq!(state.active_axis(), YAxisSide::Right);

        // Clicking the left axis tick/label area activates the left axis.
        assert!(state.click_at(
            &model,
            plot,
            [plot.x - 20.0, center_y],
            48.0,
            12.0
        ));
        assert_eq!(state.active_axis(), YAxisSide::Left);
    }

    #[test]
    fn dual_axis_pan_and_zoom_only_change_the_active_axis() {
        let model = model();
        let mut state = DualAxisInteraction::new(&model, (300.0, 200.0));
        let x0 = state.x_domain();
        let left0 = state.left_domain();
        let right0 = state.right_domain();

        // Left active: pan and zoom change X and left, keep right fixed.
        state.pan_by_pixels(30.0, 12.0);
        assert_ne!(state.x_domain(), x0);
        assert_ne!(state.left_domain(), left0);
        assert_eq!(state.right_domain(), right0);

        let left_after_pan = state.left_domain();
        let x_after_pan = state.x_domain();
        state.zoom_around_pixel(150.0, 100.0, 0.5);
        assert_ne!(state.x_domain(), x_after_pan);
        assert_ne!(state.left_domain(), left_after_pan);
        assert_eq!(state.right_domain(), right0);

        // Switch to right: pan and zoom leave left fixed.
        state.set_active_axis(YAxisSide::Right);
        let left_before = state.left_domain();
        let x_before = state.x_domain();
        let right_before = state.right_domain();
        state.pan_by_pixels(-20.0, 15.0);
        assert_ne!(state.x_domain(), x_before);
        assert_ne!(state.right_domain(), right_before);
        assert!(state.right_domain()[0] > 0.0);
        assert_eq!(state.left_domain(), left_before);

        let left_before = state.left_domain();
        let right_before = state.right_domain();
        state.zoom_around_pixel(80.0, 40.0, 0.7);
        assert_ne!(state.right_domain(), right_before);
        assert_eq!(state.left_domain(), left_before);

        // Box zoom also affects only the active axis.
        let left_before = state.left_domain();
        state.start_brush(50.0, 40.0);
        state.update_brush(180.0, 140.0);
        assert!(state.finish_brush(true).is_some());
        assert_eq!(state.left_domain(), left_before);

        // Fit and reset apply to both axes.
        state.fit(&model);
        assert_eq!(state.x_domain(), model.x_domain);
        assert_eq!(state.left_domain(), model.left_domain);
        assert_eq!(state.right_domain(), model.right_domain);
        state.pan_by_pixels(10.0, 10.0);
        state.reset_view();
        assert_eq!(state.left_domain(), model.left_domain);
        assert_eq!(state.right_domain(), model.right_domain);
        assert_eq!(state.x_domain(), model.x_domain);
    }
}
