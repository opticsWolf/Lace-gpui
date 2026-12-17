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
// crates/gpui-px/src/express/spatial2d.rs (hexbin)
//! Pure hexbin builder, hexagonal binning layout and hover hit-testing.

use super::common::{CommonOptions, impl_common_builder, tick_counts};
use crate::d3::hexbin::Hexbin;
use crate::px::ChartError;
use crate::px::color::{ColorScale, Rgb};
use crate::px::layout::{
    ColorbarLayout, FrameLayout, FrameRequest, PixelScale, ScaleType, Tooltip, extent_padded,
    format_tick, layout_colorbar, layout_frame, point_in_polygon, tooltip_at,
};
use std::f64::consts::FRAC_PI_3;

/// Aggregation mode for hexagonal bins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HexbinAggregation {
    /// Count of points falling inside each hexagonal bin.
    #[default]
    Count,
    /// Sum of point weights inside each hexagonal bin.
    Sum,
    /// Arithmetic mean of point weights inside each hexagonal bin.
    Mean,
}

/// A resolved hexbin chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct HexbinModel {
    /// Point X coordinates.
    pub x: Vec<f64>,
    /// Point Y coordinates.
    pub y: Vec<f64>,
    /// Optional per-point weights.
    pub weights: Option<Vec<f64>>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Bin aggregation mode.
    pub aggregation: HexbinAggregation,
    /// Hexagon circumradius in plot pixels.
    pub radius: f64,
    /// Colour scale for bin values.
    pub color_scale: ColorScale,
    /// Whether to draw the colour bar.
    pub show_colorbar: bool,
    /// Resolved X domain.
    pub x_domain: [f64; 2],
    /// Resolved Y domain.
    pub y_domain: [f64; 2],
}

/// One laid-out hexagon.
#[derive(Clone, Debug)]
pub struct HexbinCellLayout {
    /// Hexagon centre in local pixels.
    pub center: [f32; 2],
    /// Closed hexagon polygon in local pixels.
    pub polygon: Vec<[f32; 2]>,
    /// Aggregated value.
    pub value: f64,
    /// Number of points in this bin.
    pub count: usize,
    /// Filled colour.
    pub color: Rgb,
}

/// Pure layout of a hexbin chart.
#[derive(Clone, Debug)]
pub struct HexbinLayout {
    /// Shared frame, ticks and legend.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Non-empty bins.
    pub cells: Vec<HexbinCellLayout>,
    /// Optional colour bar.
    pub colorbar: Option<ColorbarLayout>,
    /// Displayed value range when at least one bin exists.
    pub value_range: Option<[f64; 2]>,
    /// Aggregation mode (used by tooltips).
    pub aggregation: HexbinAggregation,
}

impl HexbinLayout {
    /// Hover tooltip for the hexagon under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let cell = self
            .cells
            .iter()
            .find(|cell| point_in_polygon(f64::from(x), f64::from(y), &cell.polygon))?;
        let label = match self.aggregation {
            HexbinAggregation::Count => "count",
            HexbinAggregation::Sum => "sum",
            HexbinAggregation::Mean => "mean",
        };
        Some(tooltip_at(
            [x, y],
            format!(
                "Hexbin ({} pts): {} {}",
                cell.count,
                label,
                format_tick(cell.value)
            ),
            self.frame.size,
        ))
    }
}

impl HexbinModel {
    /// Returns a clone with an overridden viewport (used by interaction).
    #[must_use]
    pub fn with_viewport(&self, x_domain: [f64; 2], y_domain: [f64; 2]) -> Self {
        let mut model = self.clone();
        model.x_domain = x_domain;
        model.y_domain = y_domain;
        model
    }

    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<HexbinLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        let mut frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(
                    self.options.title.as_deref(),
                    self.options.x_label.as_deref(),
                    self.options.y_label.as_deref(),
                )
                .colorbar(self.show_colorbar),
        );
        let plot = frame.plot;
        let x = PixelScale::new(ScaleType::Linear, self.x_domain, [plot.x, plot.right()])?;
        let y = PixelScale::new(ScaleType::Linear, self.y_domain, [plot.bottom(), plot.y])?;
        let (xt, yt) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.x_ticks = x.ticks(xt);
        frame.y_ticks = y.ticks(yt);
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        crate::px::annotations::apply_annotations(&mut frame, &self.options.annotations, &x, &y);

        let points: Vec<(f64, f64, f64)> = (0..self.x.len())
            .map(|index| {
                let weight = self
                    .weights
                    .as_ref()
                    .map_or(1.0, |weights| weights[index]);
                (
                    f64::from(x.map(self.x[index])),
                    f64::from(y.map(self.y[index])),
                    weight,
                )
            })
            .collect();
        let hex = Hexbin::with_accessors(|p: &(f64, f64, f64)| p.0, |p: &(f64, f64, f64)| p.1)
            .radius(self.radius)
            .extent(
                f64::from(plot.x),
                f64::from(plot.y),
                f64::from(plot.right()),
                f64::from(plot.bottom()),
            );
        let bins = hex.try_bin(points).map_err(|error| {
            let _ = error;
            ChartError::invalid("radius", "hexbin configuration failed validation")
        })?;
        let values: Vec<f64> = bins
            .iter()
            .map(|bin| match self.aggregation {
                HexbinAggregation::Count => bin.len() as f64,
                HexbinAggregation::Sum => bin.points.iter().map(|point| point.2).sum::<f64>(),
                HexbinAggregation::Mean => {
                    if bin.is_empty() {
                        0.0
                    } else {
                        bin.points.iter().map(|point| point.2).sum::<f64>() / bin.len() as f64
                    }
                }
            })
            .collect();
        let (v_min, v_max) = values
            .iter()
            .copied()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), value| {
                (lo.min(value), hi.max(value))
            });
        let value_range = (v_min.is_finite() && v_max.is_finite()).then_some([v_min, v_max]);
        let (color_lo, color_hi) = match value_range {
            Some([lo, hi]) if (hi - lo).abs() > f64::EPSILON => (lo, hi),
            Some([lo, hi]) => (0.0_f64.min(lo), hi.max(1.0)),
            None => (0.0, 1.0),
        };
        let draw_radius = (self.radius - 0.5).max(1.0);
        let cells = bins
            .iter()
            .zip(values.iter())
            .map(|(bin, &value)| {
                let t = ((value - color_lo) / (color_hi - color_lo).max(1e-12)).clamp(0.0, 1.0);
                let polygon = (0..6_u32)
                    .map(|k| {
                        let angle = f64::from(k) * FRAC_PI_3;
                        [
                            (bin.x + draw_radius * angle.sin()) as f32,
                            (bin.y - draw_radius * angle.cos()) as f32,
                        ]
                    })
                    .collect();
                HexbinCellLayout {
                    center: [bin.x as f32, bin.y as f32],
                    polygon,
                    value,
                    count: bin.len(),
                    color: self.color_scale.map(t),
                }
            })
            .collect();
        let colorbar = frame
            .colorbar
            .map(|bar| layout_colorbar(bar, &self.color_scale, [color_lo, color_hi], 4, 32));
        Ok(HexbinLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            cells,
            colorbar,
            value_range,
            aggregation: self.aggregation,
        })
    }
}

/// Fluent builder for a 2D hexagonal binning chart.
pub struct HexbinChart {
    x: Vec<f64>,
    y: Vec<f64>,
    weights: Option<Vec<f64>>,
    aggregation: Option<HexbinAggregation>,
    radius: f64,
    color_scale: ColorScale,
    show_colorbar: bool,
    pub(crate) options: CommonOptions,
}

impl HexbinChart {
    /// Sets the hexagon circumradius in plot pixels (`> 0.0`).
    pub fn radius(mut self, radius: f64) -> Self {
        self.radius = radius;
        self
    }

    /// Sets the colour ramp.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggles the colour bar.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Supplies per-point scalar weights (defaults to `Sum` aggregation).
    pub fn weights(mut self, weights: &[f64]) -> Self {
        self.weights = Some(weights.to_vec());
        if self.aggregation.is_none() {
            self.aggregation = Some(HexbinAggregation::Sum);
        }
        self
    }

    /// Overrides the bin aggregation rule.
    pub fn aggregation(mut self, aggregation: HexbinAggregation) -> Self {
        self.aggregation = Some(aggregation);
        self
    }

    /// Validates points and resolves a hexbin model.
    pub fn resolve(&self) -> Result<HexbinModel, ChartError> {
        if self.x.is_empty() {
            return Err(ChartError::EmptyData { field: "x" });
        }
        if self.y.is_empty() {
            return Err(ChartError::EmptyData { field: "y" });
        }
        if self.x.len() != self.y.len() {
            return Err(ChartError::LengthMismatch {
                x_field: "x",
                y_field: "y",
                x_len: self.x.len(),
                y_len: self.y.len(),
            });
        }
        if self.x.iter().chain(self.y.iter()).any(|value| !value.is_finite()) {
            return Err(ChartError::invalid(
                "x",
                "hexbin coordinates must be finite",
            ));
        }
        if let Some(weights) = &self.weights {
            if weights.len() != self.x.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "x",
                    y_field: "weights",
                    x_len: self.x.len(),
                    y_len: weights.len(),
                });
            }
            if weights.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid(
                    "weights",
                    "hexbin weights must be finite",
                ));
            }
        }
        if !self.radius.is_finite() || self.radius <= 0.0 {
            return Err(ChartError::invalid(
                "radius",
                "hexbin radius must be finite and positive",
            ));
        }
        let x_domain = extent_padded(self.x.iter().copied(), 0.05);
        let y_domain = extent_padded(self.y.iter().copied(), 0.05);
        let aggregation = self.aggregation.unwrap_or({
            if self.weights.is_some() {
                HexbinAggregation::Sum
            } else {
                HexbinAggregation::Count
            }
        });
        Ok(HexbinModel {
            x: self.x.clone(),
            y: self.y.clone(),
            weights: self.weights.clone(),
            options: self.options.clone(),
            aggregation,
            radius: self.radius,
            color_scale: self.color_scale.clone(),
            show_colorbar: self.show_colorbar,
            x_domain,
            y_domain,
        })
    }

    /// Resolves and lays the hexbin chart out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<HexbinLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(HexbinChart);

/// Creates a 2D hexagonal binning chart builder from `(x, y)` arrays.
pub fn hexbin(x: &[f64], y: &[f64]) -> HexbinChart {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.90,
        ..CommonOptions::default()
    };
    HexbinChart {
        x: x.to_vec(),
        y: y.to_vec(),
        weights: None,
        aggregation: None,
        radius: 18.0,
        color_scale: ColorScale::Viridis,
        show_colorbar: true,
        options,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cloud() -> (Vec<f64>, Vec<f64>) {
        (0..80)
            .map(|index| {
                let t = f64::from(index) / 79.0;
                (
                    t * 4.0 + 0.4 * (t * 13.0).sin(),
                    (t * 9.0).cos() + 0.3 * (t * 17.0).sin(),
                )
            })
            .unzip()
    }

    #[test]
    fn hexbin_layout_bins_points_and_hovers() {
        let (x, y) = cloud();
        let layout = hexbin(&x, &y)
            .radius(16.0)
            .color_scale(ColorScale::Inferno)
            .title("Hexbins")
            .layout(360.0, 240.0)
            .unwrap();
        assert!(!layout.cells.is_empty());
        assert!(layout.frame.x_ticks.len() >= 2);
        assert!(layout.colorbar.is_some());
        let total: usize = layout.cells.iter().map(|cell| cell.count).sum();
        assert_eq!(total, x.len());
        assert!(layout.value_range.is_some());
        let cell = &layout.cells[0];
        assert_eq!(cell.polygon.len(), 6);
        let tip = layout.tooltip_at(cell.center[0], cell.center[1]).unwrap();
        assert!(tip.text.contains("pts"));
    }

    #[test]
    fn hexbin_aggregation_and_validation() {
        let (x, y) = cloud();
        let weights: Vec<f64> = (0..x.len()).map(|index| index as f64 * 0.5).collect();
        let layout = hexbin(&x, &y)
            .weights(&weights)
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(layout.aggregation, HexbinAggregation::Sum);
        let sum: f64 = layout.cells.iter().map(|cell| cell.value).sum();
        let expected: f64 = weights.iter().sum();
        assert!((sum - expected).abs() < 1e-6);
        let mean = hexbin(&x, &y)
            .weights(&weights)
            .aggregation(HexbinAggregation::Mean)
            .layout(320.0, 220.0)
            .unwrap();
        assert!(mean.cells.iter().all(|cell| cell.value <= expected));
        assert!(hexbin(&x, &y[..10]).resolve().is_err());
        assert!(hexbin(&x, &y).radius(0.0).resolve().is_err());
        assert!(hexbin(&x, &y).weights(&weights[..10]).resolve().is_err());
    }
}
