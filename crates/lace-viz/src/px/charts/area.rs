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
// crates/gpui-px/src/area.rs
//! Pure area chart builder, stacking and layout.

use super::common::{
    CommonOptions, NumberAccessor, impl_common_builder, legend_entries, tick_counts,
};
use crate::px::ChartError;
use crate::px::layout::{
    FrameLayout, FrameRequest, PixelScale, ScaleType, Tooltip, auto_domain, extent_padded,
    format_tick, layout_frame, tooltip_at, validate_range, validate_values,
};

/// How multiple area series are combined.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AreaMode {
    /// Each series fills to its own baseline (default).
    #[default]
    Overlay,
    /// Series stack cumulatively.
    Stacked,
    /// Series stack and normalise to 100%.
    Percent,
}

/// Line/area interpolation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Curve {
    /// Straight segments between samples.
    #[default]
    Linear,
    /// Horizontal then vertical steps.
    StepAfter,
}

/// One resolved area series.
#[derive(Clone, Debug)]
pub struct AreaSeries {
    /// Optional legend label.
    pub label: Option<String>,
    /// Resolved `(x, y)` samples.
    pub points: Vec<(f64, f64)>,
    /// Explicit colour override.
    pub color: Option<u32>,
}

/// A resolved area chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct AreaModel {
    /// Series in drawing order.
    pub series: Vec<AreaSeries>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Stacking mode.
    pub mode: AreaMode,
    /// Interpolation.
    pub curve: Curve,
    /// X axis scale.
    pub x_scale: ScaleType,
    /// Y axis scale.
    pub y_scale: ScaleType,
    /// Resolved X domain.
    pub x_domain: [f64; 2],
    /// Resolved Y domain.
    pub y_domain: [f64; 2],
    /// Optional lower baseline for the primary series (overlay mode).
    pub y0: Option<Vec<f64>>,
    /// Stroke width.
    pub stroke_width: f32,
}

fn stacked_bounds(mode: AreaMode, series: &[AreaSeries], len: usize) -> Vec<(usize, [f64; 2])> {
    // Returns (sample index, [y0, y1]) flattened as (series*len + sample, pair).
    let mut bounds = Vec::with_capacity(series.len() * len);
    let mut bases = vec![(0.0_f64, 0.0_f64); len];
    for (series_index, current) in series.iter().enumerate() {
        for (sample, base) in bases.iter_mut().enumerate().take(len) {
            let y = current.points.get(sample).map_or(0.0, |(_, y)| *y);
            let (y0, y1) = if mode == AreaMode::Percent {
                let total: f64 = series
                    .iter()
                    .map(|s| s.points.get(sample).map_or(0.0, |(_, y)| y.max(0.0)))
                    .sum::<f64>()
                    .max(f64::MIN_POSITIVE);
                let start = base.0;
                let end = start + y / total;
                base.0 = end;
                (start, end)
            } else if y >= 0.0 {
                let start = base.0;
                base.0 += y;
                (start, base.0)
            } else {
                let start = base.1;
                base.1 += y;
                (start, base.1)
            };
            bounds.push((series_index * len + sample, [y0, y1]));
        }
    }
    bounds
}

fn bounds_for(
    mode: AreaMode,
    series: &[AreaSeries],
    series_index: usize,
    sample: usize,
    len: usize,
) -> [f64; 2] {
    let all = stacked_bounds(mode, series, len);
    all.get(series_index * len + sample)
        .map_or([0.0, 0.0], |(_, pair)| *pair)
}

impl AreaModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<AreaLayout, ChartError> {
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
        let x_scale = PixelScale::new(self.x_scale, self.x_domain, [plot.x, plot.right()])?;
        let y_scale = PixelScale::new(self.y_scale, self.y_domain, [plot.bottom(), plot.y])?;
        let (xt, yt) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.x_ticks = x_scale.ticks(xt);
        frame.y_ticks = y_scale.ticks(yt);
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        crate::px::annotations::apply_annotations(
            &mut frame,
            &self.options.annotations,
            &x_scale,
            &y_scale,
        );
        let len = self
            .series
            .first()
            .map_or(0, |series| series.points.len());
        let mut layers = Vec::with_capacity(self.series.len());
        for (series_index, series) in self.series.iter().enumerate() {
            let mut top_data: Vec<([f32; 2], [f64; 2])> = Vec::new();
            let mut bottom_data: Vec<[f32; 2]> = Vec::new();
            if self.mode == AreaMode::Overlay {
                for (sample, (x, y)) in series.points.iter().enumerate() {
                    if !x.is_finite() || !y.is_finite() {
                        continue;
                    }
                    let base = self
                        .y0
                        .as_ref()
                        .and_then(|values| values.get(sample))
                        .copied()
                        .unwrap_or(0.0);
                    top_data.push(([x_scale.map(*x), y_scale.map(*y)], [*x, *y]));
                    bottom_data.push([x_scale.map(*x), y_scale.map(base)]);
                }
            } else {
                let xs: Vec<f64> = self
                    .series
                    .first()
                    .map(|primary| primary.points.iter().map(|(x, _)| *x).collect())
                    .unwrap_or_default();
                for (sample, x) in xs.iter().enumerate().take(len) {
                    let [y0, y1] = bounds_for(self.mode, &self.series, series_index, sample, len);
                    top_data.push(([x_scale.map(*x), y_scale.map(y1)], [*x, y1]));
                    bottom_data.push([x_scale.map(*x), y_scale.map(y0)]);
                }
            }
            let top = interpolate(&top_data.iter().map(|(point, _)| *point).collect::<Vec<_>>(), self.curve);
            let bottom = interpolate(&bottom_data, self.curve);
            let mut polygon = top.clone();
            polygon.extend(bottom.iter().rev().copied());
            layers.push(AreaLayer {
                label: series.label.clone(),
                color: series.color,
                top,
                polygon,
                datum: top_data.iter().map(|(_, datum)| *datum).collect(),
                visible: top_data.len(),
            });
        }
        Ok(AreaLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            layers,
        })
    }
}

fn interpolate(points: &[[f32; 2]], curve: Curve) -> Vec<[f32; 2]> {
    if curve == Curve::Linear || points.len() < 2 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len() * 2);
    if let Some(first) = points.first() {
        out.push(*first);
    }
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        out.push([b[0], a[1]]);
        out.push(b);
    }
    out
}

/// One area layer in local pixels.
#[derive(Clone, Debug)]
pub struct AreaLayer {
    /// Optional label.
    pub label: Option<String>,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Top edge polyline.
    pub top: Vec<[f32; 2]>,
    /// Closed fill polygon (top forward, baseline reversed).
    pub polygon: Vec<[f32; 2]>,
    /// Domain coordinates of the top samples.
    pub datum: Vec<[f64; 2]>,
    /// Number of samples drawn.
    pub visible: usize,
}

/// Pure layout of an area chart.
#[derive(Clone, Debug)]
pub struct AreaLayout {
    /// Shared frame, ticks and legend.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Layers in drawing order.
    pub layers: Vec<AreaLayer>,
}

impl AreaLayout {
    /// Nearest-top-sample hover tooltip.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32, max_distance: f32) -> Option<Tooltip> {
        let mut best: Option<(f32, [f32; 2], [f64; 2])> = None;
        for layer in &self.layers {
            for (position, datum) in layer.top.iter().zip(layer.datum.iter()) {
                let dx = position[0] - x;
                let dy = position[1] - y;
                let distance = dx * dx + dy * dy;
                if best.is_none_or(|(best_distance, _, _)| distance < best_distance) {
                    best = Some((distance, *position, *datum));
                }
            }
        }
        let (distance, _, datum) = best?;
        if distance > max_distance * max_distance {
            return None;
        }
        Some(tooltip_at(
            [x, y],
            format!("({}, {})", format_tick(datum[0]), format_tick(datum[1])),
            self.frame.size,
        ))
    }
}

/// Fluent builder for an area chart over any slice of data.
pub struct AreaChart<T = (f64, f64)> {
    data: Vec<T>,
    x_fn: Option<NumberAccessor<T>>,
    y_fn: Option<NumberAccessor<T>>,
    extra: Vec<AreaSeries>,
    primary_label: Option<String>,
    pub(crate) options: CommonOptions,
    mode: AreaMode,
    curve: Curve,
    x_scale: ScaleType,
    y_scale: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    y0: Option<Vec<f64>>,
    stroke_width: f32,
}

impl<T: 'static> AreaChart<T> {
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
        self.extra.push(AreaSeries {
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

    /// Sets the stacking mode.
    pub fn mode(mut self, mode: AreaMode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets the interpolation curve.
    pub fn curve(mut self, curve: Curve) -> Self {
        self.curve = curve;
        self
    }

    /// Sets a lower baseline for overlay mode.
    pub fn y0(mut self, baseline: &[f64]) -> Self {
        self.y0 = Some(baseline.to_vec());
        self
    }

    /// Sets the stroke width.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width.max(0.0);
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
    pub fn resolve(&self) -> Result<AreaModel, ChartError> {
        let x_fn = self
            .x_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("area.x"))?;
        let y_fn = self
            .y_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("area.y"))?;
        if self.data.is_empty() {
            return Err(ChartError::EmptyData { field: "area.data" });
        }
        let mut points = Vec::with_capacity(self.data.len());
        for item in &self.data {
            points.push((x_fn(item), y_fn(item)));
        }
        let mut series = Vec::with_capacity(1 + self.extra.len());
        series.push(AreaSeries {
            label: self.primary_label.clone(),
            points,
            color: self.options.color,
        });
        for extra in &self.extra {
            if extra.points.is_empty() {
                return Err(ChartError::EmptyData { field: "area.series" });
            }
            if self.mode != AreaMode::Overlay && extra.points.len() != series[0].points.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "area.data",
                    y_field: "series.points",
                    x_len: series[0].points.len(),
                    y_len: extra.points.len(),
                });
            }
            series.push(extra.clone());
        }
        if let Some(y0) = &self.y0
            && y0.len() != series[0].points.len()
        {
            return Err(ChartError::LengthMismatch {
                x_field: "area.data",
                y_field: "y0",
                x_len: series[0].points.len(),
                y_len: y0.len(),
            });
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
        if let Some(y0) = &self.y0 {
            validate_values(y0, self.y_scale, "y0")?;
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
            None if self.mode == AreaMode::Percent => [0.0, 1.0],
            None => {
                let bounds = if self.mode == AreaMode::Overlay {
                    let mut values = Vec::new();
                    for (series_index, series) in series.iter().enumerate() {
                        for (sample, (_, y)) in series.points.iter().enumerate() {
                            let base = if series_index == 0 {
                                self.y0
                                    .as_ref()
                                    .and_then(|values| values.get(sample))
                                    .copied()
                                    .unwrap_or(0.0)
                            } else {
                                0.0
                            };
                            values.push(base);
                            values.push(*y);
                        }
                    }
                    values
                } else {
                    let len = series[0].points.len();
                    stacked_bounds(self.mode, &series, len)
                        .into_iter()
                        .flat_map(|(_, pair)| pair)
                        .collect()
                };
                if self.y_scale.requires_positive() {
                    auto_domain(self.y_scale, bounds, 0.05)
                } else {
                    extent_padded(bounds, 0.05)
                }
            }
        };
        Ok(AreaModel {
            series,
            options: self.options.clone(),
            mode: self.mode,
            curve: self.curve,
            x_scale: self.x_scale,
            y_scale: self.y_scale,
            x_domain,
            y_domain,
            y0: self.y0.clone(),
            stroke_width: self.stroke_width,
        })
    }

    /// Resolves and lays the chart out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<AreaLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(AreaChart, T);

/// Creates an area chart builder over `data`.
pub fn area<T: 'static + Clone>(data: &[T]) -> AreaChart<T> {
    let options = CommonOptions {
        opacity: 0.6,
        ..CommonOptions::default()
    };
    AreaChart {
        data: data.to_vec(),
        x_fn: None,
        y_fn: None,
        extra: Vec::new(),
        primary_label: None,
        options,
        mode: AreaMode::Overlay,
        curve: Curve::Linear,
        x_scale: ScaleType::Linear,
        y_scale: ScaleType::Linear,
        x_range: None,
        y_range: None,
        y0: None,
        stroke_width: 1.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> AreaModel {
        let data = [(0.0, 1.0), (1.0, 2.0), (2.0, 1.5), (3.0, 3.0)];
        area(&data)
            .x(|p| p.0)
            .y(|p| p.1)
            .title("Area")
            .label("signal")
            .resolve()
            .unwrap()
    }

    #[test]
    fn area_layout_builds_a_fill_polygon() {
        let layout = model().layout(300.0, 200.0).unwrap();
        let layer = &layout.layers[0];
        assert_eq!(layer.visible, 4);
        assert_eq!(layer.polygon.len(), 8);
        assert_eq!(layer.top.len(), 4);
        assert!(layout.tooltip_at(layer.top[1][0], layer.top[1][1], 30.0).is_some());
    }

    #[test]
    fn stacked_and_percent_areas_accumulate() {
        let data = [(0.0, 1.0), (1.0, 2.0), (2.0, 1.0)];
        let overlay = area(&data)
            .x(|p| p.0)
            .y(|p| p.1)
            .add_series("b", &[0.0, 1.0, 2.0], &[1.0, 1.0, 1.0])
            .layout(300.0, 200.0)
            .unwrap();
        let stacked = area(&data)
            .x(|p| p.0)
            .y(|p| p.1)
            .add_series("b", &[0.0, 1.0, 2.0], &[1.0, 1.0, 1.0])
            .mode(AreaMode::Stacked)
            .layout(300.0, 200.0)
            .unwrap();
        assert!(stacked.y_domain[1] >= overlay.y_domain[1]);
        let percent = area(&data)
            .x(|p| p.0)
            .y(|p| p.1)
            .add_series("b", &[0.0, 1.0, 2.0], &[1.0, 1.0, 1.0])
            .mode(AreaMode::Percent)
            .resolve()
            .unwrap();
        assert!(percent.y_domain[0] >= 0.0 && percent.y_domain[1] <= 1.1);
    }

    #[test]
    fn step_curve_adds_vertices() {
        let data = [(0.0, 1.0), (1.0, 2.0), (2.0, 1.0)];
        let layout = area(&data)
            .x(|p| p.0)
            .y(|p| p.1)
            .curve(Curve::StepAfter)
            .layout(300.0, 200.0)
            .unwrap();
        assert!(layout.layers[0].top.len() > 3);
    }
}
