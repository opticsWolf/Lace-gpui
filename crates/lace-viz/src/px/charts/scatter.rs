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
// crates/gpui-px/src/scatter/{scatter_chart.rs,types.rs}
//! Pure scatter chart builder and layout.

use super::common::{
    CommonOptions, NumberAccessor, impl_common_builder, legend_entries, tick_counts,
};
use crate::px::ChartError;
use crate::px::color::{ColorRange, ColorScale};
use crate::px::layout::{
    ColorbarLayout, FrameLayout, FrameRequest, PixelScale, ScaleType, Tooltip, auto_domain,
    format_tick, layout_colorbar, layout_frame, tooltip_at, validate_range, validate_values,
};

/// One resolved scatter series.
#[derive(Clone, Debug)]
pub struct ScatterSeries {
    /// Optional legend label.
    pub label: Option<String>,
    /// Resolved `(x, y)` samples.
    pub points: Vec<(f64, f64)>,
    /// Explicit colour override (`0xRRGGBB`).
    pub color: Option<u32>,
}

/// A resolved scatter chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct ScatterModel {
    /// Series in drawing order.
    pub series: Vec<ScatterSeries>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// X axis scale.
    pub x_scale: ScaleType,
    /// Y axis scale.
    pub y_scale: ScaleType,
    /// Resolved X domain.
    pub x_domain: [f64; 2],
    /// Resolved Y domain.
    pub y_domain: [f64; 2],
    /// Marker radius in CSS pixels.
    pub point_radius: f32,
    /// Optional per-point size values for the primary series.
    pub sizes: Option<Vec<f64>>,
    /// Marker radius range used when `sizes` is set.
    pub size_range: [f32; 2],
    /// Optional per-point colour values for the primary series.
    pub point_colors: Option<Vec<f64>>,
    /// Colour scale for `point_colors`.
    pub color_scale: ColorScale,
    /// Display range for `point_colors`.
    pub color_range: ColorRange,
    /// Whether to draw the colour bar.
    pub show_colorbar: bool,
}

impl ScatterModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<ScatterLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        let legend = legend_entries(
            &self
                .series
                .iter()
                .enumerate()
                .map(|(index, series)| (series.label.clone(), index))
                .collect::<Vec<_>>(),
        );
        let legend = if self.options.show_legend { legend } else { Vec::new() };
        let show_colorbar = self.show_colorbar && self.point_colors.is_some();
        let mut frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(
                    self.options.title.as_deref(),
                    self.options.x_label.as_deref(),
                    self.options.y_label.as_deref(),
                )
                .legend(&legend, self.options.legend_position)
                .colorbar(show_colorbar),
        );
        let plot = frame.plot;
        let x = PixelScale::new(self.x_scale, self.x_domain, [plot.x, plot.right()])?;
        let y = PixelScale::new(self.y_scale, self.y_domain, [plot.bottom(), plot.y])?;
        let (xt, yt) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.x_ticks = x.ticks(xt);
        frame.y_ticks = y.ticks(yt);
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        crate::px::annotations::apply_annotations(
            &mut frame,
            &self.options.annotations,
            &x,
            &y,
        );

        let color_range = self.point_colors.as_ref().and_then(|values| {
            let min = values.iter().copied().fold(f64::INFINITY, f64::min);
            let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            self.color_range.resolve(min, max).ok()
        });
        let size_extent = self.sizes.as_ref().and_then(|values| {
            let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
        });
        let mut points = Vec::new();
        for (series_index, series) in self.series.iter().enumerate() {
            for (point_index, (dx, dy)) in series.points.iter().enumerate() {
                if !dx.is_finite() || !dy.is_finite() {
                    continue;
                }
                let radius = if series_index == 0
                    && let (Some(values), Some((lo, hi))) = (&self.sizes, size_extent)
                    && let Some(value) = values.get(point_index)
                {
                    let span = hi - lo;
                    let t = if span.abs() <= f64::EPSILON {
                        0.5
                    } else {
                        ((value - lo) / span).clamp(0.0, 1.0)
                    };
                    self.size_range[0] + (self.size_range[1] - self.size_range[0]) * t as f32
                } else {
                    self.point_radius
                };
                let color = if series_index == 0
                    && let (Some(values), Some(range)) = (&self.point_colors, color_range)
                    && let Some(value) = values.get(point_index)
                {
                    let t = ((value - range[0]) / (range[1] - range[0])).clamp(0.0, 1.0);
                    Some(self.color_scale.map(t).to_hex())
                } else {
                    series.color
                };
                points.push(ScatterPoint {
                    position: [x.map(*dx), y.map(*dy)],
                    datum: [*dx, *dy],
                    series: series_index,
                    color,
                    radius,
                });
            }
        }
        let colorbar = match (frame.colorbar, color_range) {
            (Some(bar), Some(range)) => Some(layout_colorbar(
                bar,
                &self.color_scale,
                range,
                4,
                24,
            )),
            _ => None,
        };
        Ok(ScatterLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            points,
            colorbar,
        })
    }
}

/// One plotted scatter point.
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterPoint {
    /// Local pixel center.
    pub position: [f32; 2],
    /// Domain coordinates.
    pub datum: [f64; 2],
    /// Series index.
    pub series: usize,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Marker radius.
    pub radius: f32,
}

/// Pure layout of a scatter chart.
#[derive(Clone, Debug)]
pub struct ScatterLayout {
    /// Shared frame, ticks and legend.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Mapped points.
    pub points: Vec<ScatterPoint>,
    /// Optional colour bar.
    pub colorbar: Option<ColorbarLayout>,
}

impl ScatterLayout {
    /// Nearest-point hover tooltip within `max_distance` pixels.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32, max_distance: f32) -> Option<Tooltip> {
        let mut best: Option<(f32, &ScatterPoint)> = None;
        for point in &self.points {
            let dx = point.position[0] - x;
            let dy = point.position[1] - y;
            let distance = dx * dx + dy * dy;
            if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                best = Some((distance, point));
            }
        }
        let (distance, point) = best?;
        if distance > max_distance * max_distance {
            return None;
        }
        Some(tooltip_at(
            [x, y],
            format!(
                "({}, {})",
                format_tick(point.datum[0]),
                format_tick(point.datum[1])
            ),
            self.frame.size,
        ))
    }
}

/// Fluent builder for a scatter chart over any slice of data.
pub struct ScatterChart<T = (f64, f64)> {
    data: Vec<T>,
    x_fn: Option<NumberAccessor<T>>,
    y_fn: Option<NumberAccessor<T>>,
    extra: Vec<ScatterSeries>,
    primary_label: Option<String>,
    pub(crate) options: CommonOptions,
    x_scale: ScaleType,
    y_scale: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    point_radius: f32,
    sizes: Option<Vec<f64>>,
    size_range: [f32; 2],
    point_colors: Option<Vec<f64>>,
    color_scale: ColorScale,
    color_range: ColorRange,
    show_colorbar: bool,
}

impl<T: 'static> ScatterChart<T> {
    /// Maps data items to X values.
    pub fn x<F>(mut self, accessor: F) -> Self
    where
        F: Fn(&T) -> f64 + 'static,
    {
        self.x_fn = Some(Box::new(accessor));
        self
    }

    /// Maps data items to Y values.
    pub fn y<F>(mut self, accessor: F) -> Self
    where
        F: Fn(&T) -> f64 + 'static,
    {
        self.y_fn = Some(Box::new(accessor));
        self
    }

    /// Adds another numeric series.
    pub fn add_series(mut self, label: impl Into<String>, x: &[f64], y: &[f64]) -> Self {
        self.extra.push(ScatterSeries {
            label: Some(label.into()),
            points: x.iter().copied().zip(y.iter().copied()).collect(),
            color: None,
        });
        self
    }

    /// Legend label for the primary series.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.primary_label = Some(label.into());
        self
    }

    /// Sets the marker radius.
    pub fn point_radius(mut self, radius: f32) -> Self {
        self.point_radius = radius.max(0.5);
        self
    }

    /// Sizes the primary markers from numeric values.
    pub fn sizes(mut self, values: &[f64]) -> Self {
        self.sizes = Some(values.to_vec());
        self
    }

    /// Sets the marker radius range used for `sizes`.
    pub fn size_range(mut self, min: f32, max: f32) -> Self {
        let min = min.max(0.5);
        let max = max.max(min);
        self.size_range = [min, max];
        self
    }

    /// Colours the primary points from numeric values via a colour scale.
    pub fn point_colors(mut self, values: &[f64]) -> Self {
        self.point_colors = Some(values.to_vec());
        self
    }

    /// Sets the colour scale for `point_colors`.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Sets the display range for `point_colors`.
    pub fn color_range(mut self, range: ColorRange) -> Self {
        self.color_range = range;
        self
    }

    /// Shows or hides the colour bar when `point_colors` is set.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Sets the X axis scale.
    pub fn x_scale(mut self, scale: ScaleType) -> Self {
        self.x_scale = scale;
        self
    }

    /// Sets the Y axis scale.
    pub fn y_scale(mut self, scale: ScaleType) -> Self {
        self.y_scale = scale;
        self
    }

    /// Fixes the X domain.
    pub fn x_range(mut self, min: f64, max: f64) -> Self {
        self.x_range = Some([min, max]);
        self
    }

    /// Fixes the Y domain.
    pub fn y_range(mut self, min: f64, max: f64) -> Self {
        self.y_range = Some([min, max]);
        self
    }

    /// Resolves accessors and validates the data.
    pub fn resolve(&self) -> Result<ScatterModel, ChartError> {
        let x_fn = self
            .x_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("scatter.x"))?;
        let y_fn = self
            .y_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("scatter.y"))?;
        if self.data.is_empty() {
            return Err(ChartError::EmptyData { field: "scatter.data" });
        }
        let mut points = Vec::with_capacity(self.data.len());
        for item in &self.data {
            points.push((x_fn(item), y_fn(item)));
        }
        if let Some(colors) = &self.point_colors
            && colors.len() != points.len()
        {
            return Err(ChartError::LengthMismatch {
                x_field: "data",
                y_field: "point_colors",
                x_len: points.len(),
                y_len: colors.len(),
            });
        }
        if let Some(sizes) = &self.sizes {
            if sizes.len() != points.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "data",
                    y_field: "sizes",
                    x_len: points.len(),
                    y_len: sizes.len(),
                });
            }
            if sizes.iter().any(|value| !value.is_finite() || *value < 0.0) {
                return Err(ChartError::invalid("sizes", "sizes must be finite and non-negative"));
            }
        }
        let mut series = Vec::with_capacity(1 + self.extra.len());
        series.push(ScatterSeries {
            label: self.primary_label.clone(),
            points,
            color: self.options.color,
        });
        for extra in &self.extra {
            if extra.points.is_empty() {
                return Err(ChartError::EmptyData { field: "scatter.series" });
            }
            series.push(extra.clone());
        }
        let all_x: Vec<f64> = series
            .iter()
            .flat_map(|s| s.points.iter().map(|(x, _)| *x))
            .collect();
        let all_y: Vec<f64> = series
            .iter()
            .flat_map(|s| s.points.iter().map(|(_, y)| *y))
            .collect();
        validate_values(&all_x, self.x_scale, "x")?;
        validate_values(&all_y, self.y_scale, "y")?;
        if let Some(colors) = &self.point_colors
            && colors.iter().any(|value| !value.is_finite())
        {
            return Err(ChartError::invalid("point_colors", "values must be finite"));
        }
        let x_domain = match self.x_range {
            Some(range) => {
                validate_range(range, self.x_scale, "x_range")?;
                range
            }
            None => auto_domain(self.x_scale, all_x, 0.05),
        };
        let y_domain = match self.y_range {
            Some(range) => {
                validate_range(range, self.y_scale, "y_range")?;
                range
            }
            None => auto_domain(self.y_scale, all_y, 0.05),
        };
        Ok(ScatterModel {
            series,
            options: self.options.clone(),
            x_scale: self.x_scale,
            y_scale: self.y_scale,
            x_domain,
            y_domain,
            point_radius: self.point_radius,
            sizes: self.sizes.clone(),
            size_range: self.size_range,
            point_colors: self.point_colors.clone(),
            color_scale: self.color_scale.clone(),
            color_range: self.color_range,
            show_colorbar: self.show_colorbar,
        })
    }

    /// Resolves and lays the chart out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<ScatterLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(ScatterChart, T);

/// Creates a scatter chart builder over `data`.
pub fn scatter<T: 'static + Clone>(data: &[T]) -> ScatterChart<T> {
    ScatterChart {
        data: data.to_vec(),
        x_fn: None,
        y_fn: None,
        extra: Vec::new(),
        primary_label: None,
        options: CommonOptions::default(),
        x_scale: ScaleType::Linear,
        y_scale: ScaleType::Linear,
        x_range: None,
        y_range: None,
        point_radius: 3.5,
        sizes: None,
        size_range: [2.0, 10.0],
        point_colors: None,
        color_scale: ColorScale::default(),
        color_range: ColorRange::Auto,
        show_colorbar: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scatter_layout_places_points_and_hover() {
        let data = [(0.0, 0.0), (1.0, 2.0), (2.0, 1.0)];
        let layout = scatter(&data)
            .x(|p| p.0)
            .y(|p| p.1)
            .title("Scatter")
            .layout(300.0, 200.0)
            .unwrap();
        assert_eq!(layout.points.len(), 3);
        assert!(!layout.frame.x_ticks.is_empty());
        let point = layout.points[1].position;
        let tip = layout.tooltip_at(point[0], point[1], 20.0).unwrap();
        assert!(tip.text.contains('1') && tip.text.contains('2'));
        assert!(layout.tooltip_at(0.0, 0.0, 1.0).is_none());
    }

    #[test]
    fn scatter_point_colors_add_a_colorbar() {
        let data = [1.576, 2.576, 3.576];
        let layout = scatter(&data)
            .x(|v| *v)
            .y(|v| *v)
            .point_colors(&[0.0, 0.5, 1.0])
            .color_scale(ColorScale::Inferno)
            .show_colorbar(true)
            .layout(320.0, 200.0)
            .unwrap();
        assert!(layout.colorbar.is_some());
        assert!(layout.frame.colorbar.is_some());
        assert!(layout.points[0].color.is_some());
    }

    #[test]
    fn scatter_sizes_map_to_marker_radius() {
        let data = [1.0, 2.0, 3.0];
        let layout = scatter(&data)
            .x(|v| *v)
            .y(|v| *v)
            .sizes(&[0.0, 0.5, 1.0])
            .size_range(2.0, 10.0)
            .layout(300.0, 200.0)
            .unwrap();
        assert!((layout.points[0].radius - 2.0).abs() < 1e-4);
        assert!((layout.points[2].radius - 10.0).abs() < 1e-4);
        assert!(layout.points[1].radius > layout.points[0].radius);
        assert!(
            scatter(&data)
                .x(|v| *v)
                .y(|v| *v)
                .sizes(&[1.0])
                .resolve()
                .is_err()
        );
    }

    #[test]
    fn scatter_validates_colors_and_log_domain() {
        let data = [0.0, 1.0];
        assert!(
            scatter(&data)
                .x(|v| *v)
                .y(|v| *v)
                .point_colors(&[1.0])
                .resolve()
                .is_err()
        );
        assert!(
            scatter(&data)
                .x(|v| *v)
                .y(|v| *v)
                .x_scale(ScaleType::Log)
                .resolve()
                .is_err()
        );
    }
}
