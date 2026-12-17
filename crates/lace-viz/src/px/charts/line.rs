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
// crates/gpui-px/src/line/{line_chart.rs,types.rs,misc.rs}
//! Pure line chart builder and layout.

use super::common::{
    CommonOptions, NumberAccessor, impl_common_builder, legend_entries, tick_counts,
};
use crate::px::ChartError;
use crate::px::layout::{
    FrameLayout, FrameRequest, PixelScale, ScaleType, auto_domain, layout_frame, validate_range,
    validate_values,
};

/// One resolved line series.
#[derive(Clone, Debug)]
pub struct LineSeriesData {
    /// Optional legend label.
    pub label: Option<String>,
    /// Resolved `(x, y)` samples.
    pub points: Vec<(f64, f64)>,
    /// Explicit colour override (`0xRRGGBB`).
    pub color: Option<u32>,
}

/// A resolved line chart ready for layout and GPUI configuration.
#[derive(Clone, Debug)]
pub struct LineModel {
    /// Series in drawing order.
    pub series: Vec<LineSeriesData>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// X axis scale kind.
    pub x_scale: ScaleType,
    /// Y axis scale kind.
    pub y_scale: ScaleType,
    /// Resolved X domain.
    pub x_domain: [f64; 2],
    /// Resolved Y domain.
    pub y_domain: [f64; 2],
    /// Stroke width in CSS pixels.
    pub stroke_width: f32,
    /// Draw point markers.
    pub show_points: bool,
}

impl LineModel {
    /// Resolves the pure layout for a chart of `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<LineLayout, ChartError> {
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
        let mut frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(
                    self.options.title.as_deref(),
                    self.options.x_label.as_deref(),
                    self.options.y_label.as_deref(),
                )
                .legend(&legend, self.options.legend_position),
        );
        let plot = frame.plot;
        let x = PixelScale::new(
            self.x_scale,
            self.x_domain,
            [plot.x, plot.right()],
        )?;
        let y = PixelScale::new(
            self.y_scale,
            self.y_domain,
            [plot.bottom(), plot.y],
        )?;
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
        let series = self
            .series
            .iter()
            .map(|series| {
                let points = series
                    .points
                    .iter()
                    .filter(|(px, py)| px.is_finite() && py.is_finite())
                    .map(|(px, py)| [x.map(*px), y.map(*py)])
                    .collect::<Vec<_>>();
                LineSeriesLayout {
                    label: series.label.clone(),
                    color: series.color,
                    visible: points.len(),
                    points,
                }
            })
            .collect();
        Ok(LineLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            series,
        })
    }
}

/// One series' polyline in local pixels.
#[derive(Clone, Debug)]
pub struct LineSeriesLayout {
    /// Optional label.
    pub label: Option<String>,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Samples inside the domain.
    pub visible: usize,
    /// Pixel vertices.
    pub points: Vec<[f32; 2]>,
}

/// Pure layout of a line chart.
#[derive(Clone, Debug)]
pub struct LineLayout {
    /// Shared frame, ticks, legend and title anchors.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Mapped series.
    pub series: Vec<LineSeriesLayout>,
}

/// Fluent builder for a line chart over any slice of data.
pub struct LineChart<T = (f64, f64)> {
    data: Vec<T>,
    x_fn: Option<NumberAccessor<T>>,
    y_fn: Option<NumberAccessor<T>>,
    extra: Vec<LineSeriesData>,
    primary_label: Option<String>,
    pub(crate) options: CommonOptions,
    x_scale: ScaleType,
    y_scale: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    stroke_width: f32,
    show_points: bool,
}

impl<T: 'static> LineChart<T> {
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

    /// Adds another numeric series on a shared X axis.
    pub fn add_series(mut self, label: impl Into<String>, x: &[f64], y: &[f64]) -> Self {
        self.extra.push(LineSeriesData {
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

    /// Sets the stroke width.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width.max(0.1);
        self
    }

    /// Draws point markers.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Resolves accessors and validates the data.
    pub fn resolve(&self) -> Result<LineModel, ChartError> {
        let x_fn = self
            .x_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("line.x"))?;
        let y_fn = self
            .y_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("line.y"))?;
        if self.data.is_empty() {
            return Err(ChartError::EmptyData { field: "line.data" });
        }
        let mut points = Vec::with_capacity(self.data.len());
        for item in &self.data {
            points.push((x_fn(item), y_fn(item)));
        }
        let mut series = Vec::with_capacity(1 + self.extra.len());
        series.push(LineSeriesData {
            label: self.primary_label.clone(),
            points,
            color: self.options.color,
        });
        for extra in &self.extra {
            if extra.points.is_empty() {
                return Err(ChartError::EmptyData { field: "line.series" });
            }
            series.push(extra.clone());
        }
        let mut model = LineModel {
            series,
            options: self.options.clone(),
            x_scale: self.x_scale,
            y_scale: self.y_scale,
            x_domain: [-1.0, 1.0],
            y_domain: [-1.0, 1.0],
            stroke_width: self.stroke_width,
            show_points: self.show_points,
        };
        let all_x: Vec<f64> = model
            .series
            .iter()
            .flat_map(|s| s.points.iter().map(|(x, _)| *x))
            .collect();
        let all_y: Vec<f64> = model
            .series
            .iter()
            .flat_map(|s| s.points.iter().map(|(_, y)| *y))
            .collect();
        validate_values(&all_x, model.x_scale, "x")?;
        validate_values(&all_y, model.y_scale, "y")?;
        model.x_domain = match self.x_range {
            Some(range) => {
                validate_range(range, model.x_scale, "x_range")?;
                range
            }
            None => auto_domain(model.x_scale, all_x, 0.05),
        };
        model.y_domain = match self.y_range {
            Some(range) => {
                validate_range(range, model.y_scale, "y_range")?;
                range
            }
            None => auto_domain(model.y_scale, all_y, 0.05),
        };
        if let Some([w, h]) = model.options.size
            && (w <= 0.0 || h <= 0.0)
        {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        Ok(model)
    }

    /// Resolves and lays the chart out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<LineLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(LineChart, T);

/// Creates a line chart builder over `data`.
///
/// Call `.x(..)` and `.y(..)` to map items to coordinates.
pub fn line<T: 'static + Clone>(data: &[T]) -> LineChart<T> {
    LineChart {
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
        stroke_width: 1.5,
        show_points: false,
    }
}

/// Creates a line chart from two equal-length arrays (x and y).
///
/// The returned builder's accessors are already set, matching gpui-px's
/// `line(&x, &y)` shape.
pub fn line_xy(x: &[f64], y: &[f64]) -> Result<LineModel, ChartError> {
    if x.is_empty() || y.is_empty() {
        return Err(ChartError::EmptyData { field: "line" });
    }
    if x.len() != y.len() {
        return Err(ChartError::LengthMismatch {
            x_field: "x",
            y_field: "y",
            x_len: x.len(),
            y_len: y.len(),
        });
    }
    let points = x.iter().copied().zip(y.iter().copied()).collect();
    let data = LineSeriesData {
        label: None,
        points,
        color: None,
    };
    let all_x: Vec<f64> = data.points.iter().map(|(x, _)| *x).collect();
    let all_y: Vec<f64> = data.points.iter().map(|(_, y)| *y).collect();
    validate_values(&all_x, ScaleType::Linear, "x")?;
    validate_values(&all_y, ScaleType::Linear, "y")?;
    Ok(LineModel {
        series: vec![data],
        options: CommonOptions::default(),
        x_scale: ScaleType::Linear,
        y_scale: ScaleType::Linear,
        x_domain: auto_domain(ScaleType::Linear, all_x, 0.05),
        y_domain: auto_domain(ScaleType::Linear, all_y, 0.05),
        stroke_width: 1.5,
        show_points: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> LineModel {
        let data = [(0.0, 0.0), (1.0, 1.0), (2.0, 4.0), (3.0, 9.0)];
        line(&data)
            .x(|point| point.0)
            .y(|point| point.1)
            .title("Squares")
            .label("y")
            .resolve()
            .unwrap()
    }

    #[test]
    fn line_layout_maps_points_and_ticks() {
        let model = model();
        let layout = model.layout(320.0, 200.0).unwrap();
        assert!(layout.frame.title.is_some());
        assert!(layout.frame.plot.width > 100.0);
        assert!(!layout.frame.x_ticks.is_empty());
        assert!(!layout.frame.y_ticks.is_empty());
        assert_eq!(layout.series[0].visible, 4);
        assert!(layout.frame.legend.is_some());
        for point in &layout.series[0].points {
            assert!(point[0] >= layout.frame.plot.x - 0.1);
            assert!(point[0] <= layout.frame.plot.right() + 0.1);
            assert!(point[1] >= layout.frame.plot.y - 0.1);
            assert!(point[1] <= layout.frame.plot.bottom() + 0.1);
        }
    }

    #[test]
    fn line_layout_validates_bad_input() {
        let data = [0.0, 1.0, 2.0];
        assert!(line(&data).resolve().is_err());
        let model = line(&data)
            .x(|value| *value)
            .y(|value| *value)
            .y_scale(ScaleType::Log)
            .resolve();
        assert!(model.is_err());
    }

    #[test]
    fn line_log_axis_and_annotations_layout() {
        let data = [(1.0, 1.0), (10.0, 2.0), (100.0, 3.0)];
        let layout = line(&data)
            .x(|point| point.0)
            .y(|point| point.1)
            .x_scale(ScaleType::Log)
            .annotation(crate::px::ChartAnnotation::vline("mark", "10", 10.0))
            .layout(320.0, 200.0)
            .unwrap();
        assert!(!layout.frame.x_ticks.is_empty());
        assert_eq!(layout.frame.annotations.len(), 1);
        assert!(layout.series[0].points[1][0] > layout.series[0].points[0][0]);
    }

    #[test]
    fn line_xy_builds_a_model() {
        let model = line_xy(&[0.0, 1.0, 2.0], &[1.0, 2.0, 3.0]).unwrap();
        let layout = model.layout(200.0, 120.0).unwrap();
        assert!(layout.series[0].points.len() == 3);
    }
}
