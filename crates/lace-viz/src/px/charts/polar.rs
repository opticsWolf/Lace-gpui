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
// crates/gpui-px/src/express/polar_geo.rs (polar and radar)
//! Pure polar and radar chart builder, projection and layout.

use super::common::{CommonOptions, impl_common_builder, legend_entries};
use crate::px::ChartError;
use crate::px::layout::{
    FrameLayout, FrameRequest, Tooltip, format_tick, layout_frame, validate_range,
};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Debug)]
struct PolarSeriesSpec {
    name: Option<String>,
    angles_deg: Option<Vec<f64>>,
    radii: Vec<f64>,
    color: Option<u32>,
}

/// A resolved polar or radar chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct PolarModel {
    /// Radar spoke labels, or `None` for a general polar chart.
    pub radar_axes: Option<Vec<String>>,
    /// Primary angular coordinates in degrees (`0` at 12 o'clock, clockwise).
    pub primary_angles_deg: Vec<f64>,
    /// Primary radii.
    pub primary_radii: Vec<f64>,
    /// Optional primary legend label.
    pub primary_label: Option<String>,
    /// Primary colour override.
    pub primary_color: Option<u32>,
    /// Extra overlaid series.
    pub extra: Vec<PolarSeries>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Draw filled polygons under series.
    pub filled: bool,
    /// Close each series polyline from its last point to its first.
    pub closed: bool,
    /// Draw vertex markers.
    pub show_points: bool,
    /// Explicit radial range, or `None` for automatic.
    pub r_range: Option<[f64; 2]>,
    /// Resolved radial domain.
    pub r_domain: [f64; 2],
}

/// One extra overlaid polar series.
#[derive(Clone, Debug)]
pub struct PolarSeries {
    /// Optional legend label.
    pub name: Option<String>,
    /// Optional explicit angles; otherwise shares the primary angles.
    pub angles_deg: Option<Vec<f64>>,
    /// Radii.
    pub radii: Vec<f64>,
    /// Explicit colour override.
    pub color: Option<u32>,
}

/// One laid-out polar point.
#[derive(Clone, Debug)]
pub struct PolarPointLayout {
    /// Local pixel position.
    pub position: [f32; 2],
    /// Angle in degrees.
    pub angle_deg: f64,
    /// Radius value.
    pub radius: f64,
}

/// One laid-out polar series.
#[derive(Clone, Debug)]
pub struct PolarSeriesLayout {
    /// Series label.
    pub label: String,
    /// Explicit colour override (`None` uses the theme palette).
    pub color: Option<u32>,
    /// Mapped points in order.
    pub points: Vec<PolarPointLayout>,
    /// Whether the series is closed.
    pub closed: bool,
}

/// One radial grid ring.
#[derive(Clone, Debug, PartialEq)]
pub struct PolarRingLayout {
    /// Radius in local pixels.
    pub radius: f32,
    /// Value at this ring.
    pub value: f64,
    /// Formatted value label.
    pub label: String,
}

/// One angular axis label.
#[derive(Clone, Debug, PartialEq)]
pub struct PolarAxisLabel {
    /// Local anchor position.
    pub position: [f32; 2],
    /// Label text.
    pub label: String,
}

/// Pure layout of a polar or radar chart.
#[derive(Clone, Debug)]
pub struct PolarLayout {
    /// Shared frame and legend (no cartesian axes).
    pub frame: FrameLayout,
    /// Chart centre in local pixels.
    pub center: [f32; 2],
    /// Maximum radius in pixels.
    pub max_radius: f32,
    /// Concentric grid rings.
    pub rings: Vec<PolarRingLayout>,
    /// Radial spokes from the centre to the outer ring.
    pub spokes: Vec<[[f32; 2]; 2]>,
    /// Angular axis labels.
    pub axis_labels: Vec<PolarAxisLabel>,
    /// Series in draw order.
    pub series: Vec<PolarSeriesLayout>,
    /// Whether the chart is a radar chart.
    pub is_radar: bool,
    /// Resolved radial domain.
    pub r_domain: [f64; 2],
}

impl PolarLayout {
    /// Hover tooltip for the nearest series point within `max_distance` pixels.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32, max_distance: f32) -> Option<Tooltip> {
        let mut best: Option<(f32, &PolarSeriesLayout, &PolarPointLayout)> = None;
        for series in &self.series {
            for point in &series.points {
                let distance = (point.position[0] - x).hypot(point.position[1] - y);
                if best.is_none_or(|(best_distance, _, _)| distance < best_distance) {
                    best = Some((distance, series, point));
                }
            }
        }
        let (distance, series, point) = best?;
        if distance > max_distance {
            return None;
        }
        Some(crate::px::layout::tooltip_at(
            [x, y],
            format!(
                "{}: {} @ {}°",
                series.label,
                format_tick(point.radius),
                format_tick(point.angle_deg)
            ),
            self.frame.size,
        ))
    }
}

impl PolarModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<PolarLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        let mut legend_items: Vec<(Option<String>, usize)> = Vec::new();
        if self.primary_label.is_some() {
            legend_items.push((self.primary_label.clone(), 0));
        }
        for (index, series) in self.extra.iter().enumerate() {
            legend_items.push((series.name.clone(), index + 1));
        }
        let legend = if self.options.show_legend {
            legend_entries(&legend_items)
        } else {
            Vec::new()
        };
        let frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(
                    self.options.title.as_deref(),
                    self.options.x_label.as_deref(),
                    self.options.y_label.as_deref(),
                )
                .legend(&legend, self.options.legend_position),
        );
        let plot = frame.plot;
        let center = plot.center();
        let max_radius = ((plot.width.min(plot.height) * 0.5) - 32.0).max(20.0);
        let [r_min, r_max] = self.r_domain;
        let mut rings = Vec::new();
        if self.options.show_grid {
            for ring in 1..=4 {
                let frac = f64::from(ring) / 4.0;
                let value = r_min + (r_max - r_min) * frac;
                rings.push(PolarRingLayout {
                    radius: max_radius * frac as f32,
                    value,
                    label: format_tick(value),
                });
            }
        }
        let mut spokes = Vec::new();
        let mut axis_labels = Vec::new();
        if let Some(axes) = &self.radar_axes {
            let count = axes.len().max(1);
            for (index, axis) in axes.iter().enumerate() {
                let angle = (index as f64 / count as f64) * TAU - PI * 0.5;
                let (sin, cos) = angle.sin_cos();
                spokes.push([
                    center,
                    [
                        center[0] + max_radius * cos as f32,
                        center[1] + max_radius * sin as f32,
                    ],
                ]);
                axis_labels.push(PolarAxisLabel {
                    position: [
                        center[0] + (max_radius + 14.0) * cos as f32,
                        center[1] + (max_radius + 14.0) * sin as f32,
                    ],
                    label: axis.clone(),
                });
            }
        } else if self.options.show_grid {
            for deg in (0..360_u16).step_by(30) {
                let angle = f64::from(deg).to_radians() - PI * 0.5;
                let (sin, cos) = angle.sin_cos();
                spokes.push([
                    center,
                    [
                        center[0] + max_radius * cos as f32,
                        center[1] + max_radius * sin as f32,
                    ],
                ]);
                axis_labels.push(PolarAxisLabel {
                    position: [
                        center[0] + (max_radius + 13.0) * cos as f32,
                        center[1] + (max_radius + 13.0) * sin as f32,
                    ],
                    label: format!("{deg}°"),
                });
            }
        }
        let mut series_layout = Vec::with_capacity(1 + self.extra.len());
        let primary_angles = &self.primary_angles_deg;
        let no_angles: Option<Vec<f64>> = None;
        let entries = std::iter::once((
            &self.primary_label,
            &self.primary_color,
            &no_angles,
            &self.primary_radii,
        ))
        .chain(self.extra.iter().map(|series| {
            (
                &series.name,
                &series.color,
                &series.angles_deg,
                &series.radii,
            )
        }));
        for (index, (name, color, angles, radii)) in entries.enumerate() {
            let angles = angles.as_deref().unwrap_or(primary_angles.as_slice());
            let points: Vec<PolarPointLayout> = angles
                .iter()
                .zip(radii.iter())
                .map(|(&angle_deg, &radius)| {
                    let t = ((radius - r_min) / (r_max - r_min).max(1e-12)).clamp(0.0, 1.0);
                    let radius_px = t as f32 * max_radius;
                    let angle = angle_deg.to_radians() - PI * 0.5;
                    let (sin, cos) = angle.sin_cos();
                    PolarPointLayout {
                        position: [
                            center[0] + radius_px * cos as f32,
                            center[1] + radius_px * sin as f32,
                        ],
                        angle_deg,
                        radius,
                    }
                })
                .collect();
            let label = name
                .clone()
                .unwrap_or_else(|| format!("Series {}", index + 1));
            series_layout.push(PolarSeriesLayout {
                label,
                color: *color,
                points,
                closed: self.closed,
            });
        }
        Ok(PolarLayout {
            frame,
            center,
            max_radius,
            rings,
            spokes,
            axis_labels,
            series: series_layout,
            is_radar: self.radar_axes.is_some(),
            r_domain: self.r_domain,
        })
    }
}

/// Fluent builder for polar and radar charts.
pub struct PolarChart {
    radar_axes: Option<Vec<String>>,
    primary_angles_deg: Vec<f64>,
    primary_label: Option<String>,
    primary_color: Option<u32>,
    primary_radii: Vec<f64>,
    extra_series: Vec<PolarSeriesSpec>,
    filled: bool,
    closed: bool,
    show_points: bool,
    r_range: Option<[f64; 2]>,
    pub(crate) options: CommonOptions,
}

impl PolarChart {
    /// Sets the primary series legend label.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.primary_label = Some(label.into());
        self.options.show_legend = true;
        self
    }

    /// Adds an overlaid series sharing the primary angular coordinates or radar axes.
    pub fn add_series(mut self, name: impl Into<String>, values: &[f64], color: u32) -> Self {
        self.extra_series.push(PolarSeriesSpec {
            name: Some(name.into()),
            angles_deg: None,
            radii: values.to_vec(),
            color: Some(color),
        });
        self.options.show_legend = true;
        self
    }

    /// Adds an overlaid polar series with its own explicit angles and radii.
    pub fn add_polar_series(
        mut self,
        name: impl Into<String>,
        angles_deg: &[f64],
        radii: &[f64],
        color: u32,
    ) -> Self {
        self.extra_series.push(PolarSeriesSpec {
            name: Some(name.into()),
            angles_deg: Some(angles_deg.to_vec()),
            radii: radii.to_vec(),
            color: Some(color),
        });
        self.options.show_legend = true;
        self
    }

    /// Toggles filled polygons under the series.
    pub fn filled(mut self, filled: bool) -> Self {
        self.filled = filled;
        self
    }

    /// Toggles closing the polyline loop from the last point to the first.
    pub fn closed(mut self, closed: bool) -> Self {
        self.closed = closed;
        self
    }

    /// Toggles vertex markers along each series.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Sets an explicit radial domain `[r_min, r_max]`.
    pub fn r_range(mut self, min: f64, max: f64) -> Self {
        self.r_range = Some([min, max]);
        self
    }

    /// Validates angles and radii and resolves a polar model.
    pub fn resolve(&self) -> Result<PolarModel, ChartError> {
        if let Some(axes) = &self.radar_axes {
            if axes.is_empty() {
                return Err(ChartError::EmptyData { field: "axes" });
            }
            if axes.len() < 3 {
                return Err(ChartError::invalid(
                    "axes",
                    "radar chart requires at least 3 axes",
                ));
            }
            if axes.iter().any(|axis| axis.trim().is_empty()) {
                return Err(ChartError::invalid(
                    "axes",
                    "radar axis labels must not be empty",
                ));
            }
            if self.primary_radii.len() != axes.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "axes",
                    y_field: "values",
                    x_len: axes.len(),
                    y_len: self.primary_radii.len(),
                });
            }
            if self.primary_radii.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid("values", "radar values must be finite"));
            }
        } else {
            if self.primary_angles_deg.is_empty() {
                return Err(ChartError::EmptyData {
                    field: "angles_deg",
                });
            }
            if self.primary_angles_deg.len() != self.primary_radii.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "angles_deg",
                    y_field: "radii",
                    x_len: self.primary_angles_deg.len(),
                    y_len: self.primary_radii.len(),
                });
            }
            if self
                .primary_angles_deg
                .iter()
                .chain(self.primary_radii.iter())
                .any(|value| !value.is_finite())
            {
                return Err(ChartError::invalid(
                    "angles_deg",
                    "polar angles and radii must be finite",
                ));
            }
        }
        for extra in &self.extra_series {
            if extra.radii.is_empty() {
                return Err(ChartError::EmptyData {
                    field: "series.radii",
                });
            }
            if extra.radii.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid(
                    "series.radii",
                    "series radii must be finite",
                ));
            }
            if let Some(angles) = &extra.angles_deg {
                if angles.len() != extra.radii.len() {
                    return Err(ChartError::LengthMismatch {
                        x_field: "series.angles_deg",
                        y_field: "series.radii",
                        x_len: angles.len(),
                        y_len: extra.radii.len(),
                    });
                }
                if angles.iter().any(|value| !value.is_finite()) {
                    return Err(ChartError::invalid(
                        "series.angles_deg",
                        "series angles must be finite",
                    ));
                }
            } else if extra.radii.len() != self.primary_radii.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "primary_values",
                    y_field: "series.values",
                    x_len: self.primary_radii.len(),
                    y_len: extra.radii.len(),
                });
            }
        }
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for value in self
            .primary_radii
            .iter()
            .chain(self.extra_series.iter().flat_map(|series| series.radii.iter()))
            .copied()
        {
            lo = lo.min(value);
            hi = hi.max(value);
        }
        let r_domain = if let Some([min, max]) = self.r_range {
            validate_range([min, max], crate::px::layout::ScaleType::Linear, "r_range")?;
            [min, max]
        } else {
            let base_lo = if lo >= 0.0 { 0.0 } else { lo };
            let span = (hi - base_lo).abs();
            if span <= f64::EPSILON {
                [base_lo, base_lo + 1.0]
            } else {
                [base_lo, hi + span * 0.06]
            }
        };
        Ok(PolarModel {
            radar_axes: self.radar_axes.clone(),
            primary_angles_deg: self.primary_angles_deg.clone(),
            primary_radii: self.primary_radii.clone(),
            primary_label: self.primary_label.clone(),
            primary_color: self.options.color.or(self.primary_color),
            extra: self
                .extra_series
                .iter()
                .map(|series| PolarSeries {
                    name: series.name.clone(),
                    angles_deg: series.angles_deg.clone(),
                    radii: series.radii.clone(),
                    color: series.color,
                })
                .collect(),
            options: self.options.clone(),
            filled: self.filled,
            closed: self.closed,
            show_points: self.show_points,
            r_range: self.r_range,
            r_domain,
        })
    }

    /// Resolves and lays the polar chart out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<PolarLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }

    /// Whether this builder produces a radar chart.
    #[must_use]
    pub fn is_radar(&self) -> bool {
        self.radar_axes.is_some()
    }
}

impl_common_builder!(PolarChart);

/// Creates a polar chart builder from `(angles_deg, radii)` slices.
pub fn polar(angles_deg: &[f64], radii: &[f64]) -> PolarChart {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.35,
        ..CommonOptions::default()
    };
    PolarChart {
        radar_axes: None,
        primary_angles_deg: angles_deg.to_vec(),
        primary_label: None,
        primary_color: None,
        primary_radii: radii.to_vec(),
        extra_series: Vec::new(),
        filled: false,
        closed: false,
        show_points: false,
        r_range: None,
        options,
    }
}

/// Creates a multi-axis radar chart builder from spoke axes and values.
pub fn radar<S: AsRef<str>>(axes: &[S], values: &[f64]) -> PolarChart {
    let names: Vec<String> = axes.iter().map(|axis| axis.as_ref().to_string()).collect();
    let count = names.len().max(1);
    let angles: Vec<f64> = (0..count)
        .map(|index| (index as f64 / count as f64) * 360.0)
        .collect();
    let mut builder = polar(&angles, values);
    builder.radar_axes = Some(names);
    builder.filled = true;
    builder.closed = true;
    builder.show_points = true;
    builder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radar_projects_points_and_axes() {
        let layout = radar(&["A", "B", "C", "D"], &[1.0, 2.0, 1.5, 2.5])
            .title("Radar")
            .add_series("second", &[2.0, 1.0, 2.0, 1.0], 0xf58518)
            .layout(360.0, 260.0)
            .unwrap();
        assert!(layout.is_radar);
        assert_eq!(layout.axis_labels.len(), 4);
        assert_eq!(layout.series.len(), 2);
        assert_eq!(layout.rings.len(), 4);
        assert_eq!(layout.series[0].points.len(), 4);
        assert!(layout.frame.legend.is_some());
        let first = &layout.series[0].points[0];
        assert!((first.position[0] - layout.center[0]).abs() < 0.01);
        assert!(first.position[1] < layout.center[1]);
        let tip = layout
            .tooltip_at(first.position[0], first.position[1], 20.0)
            .unwrap();
        assert!(tip.text.contains("Series 1"));
    }

    #[test]
    fn polar_is_open_unfilled_and_validates() {
        let layout = polar(&[0.0, 90.0, 180.0, 270.0], &[1.0, 2.0, 3.0, 2.0])
            .layout(320.0, 240.0)
            .unwrap();
        assert!(!layout.is_radar);
        assert_eq!(layout.series[0].points.len(), 4);
        assert!(!layout.series[0].closed);
        assert!(layout.tooltip_at(0.0, 0.0, 10.0).is_none());
        assert!(polar(&[0.0, 90.0], &[1.0]).resolve().is_err());
        assert!(radar(&["A", "B"], &[1.0, 2.0]).resolve().is_err());
        assert!(
            radar(&["A", "B", "C"], &[1.0, 2.0, 3.0])
                .r_range(5.0, 1.0)
                .resolve()
                .is_err()
        );
    }
}
