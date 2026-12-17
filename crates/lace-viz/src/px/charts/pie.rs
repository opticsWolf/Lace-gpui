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
// crates/gpui-px/src/pie.rs and crates/gpui-px/src/express/polar_geo.rs (arcs)
//! Pure pie and donut builder, slice arc geometry and layout.

use super::common::{CommonOptions, impl_common_builder, legend_entries};
use crate::px::ChartError;
use crate::px::layout::{
    FrameLayout, FrameRequest, Tooltip, layout_frame, tooltip_at,
};

/// A resolved pie or donut chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct PieModel {
    /// Slice values, in draw order.
    pub values: Vec<f64>,
    /// Slice labels.
    pub labels: Option<Vec<String>>,
    /// Optional palette overrides.
    pub colors: Option<Vec<u32>>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Inner radius fraction (`0` = pie, `0.5` = donut).
    pub inner_radius_fraction: f64,
    /// Padding angle between slices, radians.
    pub pad_angle: f64,
    /// Corner radius setting (stored for API parity).
    pub corner_radius: f64,
    /// Whether slices are sorted by descending value.
    pub sort: bool,
    /// Whether slice percentage labels are drawn.
    pub show_callouts: bool,
}

impl PieModel {
    /// Total of all slice values.
    #[must_use]
    pub fn total(&self) -> f64 {
        self.values.iter().sum()
    }

    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<PieLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        let total: f64 = self.total();
        if !total.is_finite() || total <= 0.0 {
            return Err(ChartError::invalid("values", "total value must be positive"));
        }
        let legend_items: Vec<(Option<String>, usize)> = (0..self.values.len())
            .map(|index| {
                let label = self
                    .labels
                    .as_ref()
                    .and_then(|labels| labels.get(index))
                    .cloned()
                    .unwrap_or_else(|| format!("Slice {}", index + 1));
                (Some(label), index)
            })
            .collect();
        let legend = if self.options.show_legend {
            legend_entries(&legend_items)
        } else {
            Vec::new()
        };
        let frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(self.options.title.as_deref(), None, None)
                .legend(&legend, self.options.legend_position),
        );
        let plot = frame.plot;
        let cx = plot.x + plot.width * 0.5;
        let cy = plot.y + plot.height * 0.5;
        let outer_radius = (plot.width.min(plot.height) * 0.44).max(1.0);
        let inner_radius = outer_radius * self.inner_radius_fraction.clamp(0.0, 0.95) as f32;
        let center = [cx, cy];
        let pad = self.pad_angle.clamp(0.0, std::f64::consts::PI * 0.25);
        let mut angle = -std::f64::consts::FRAC_PI_2;
        let mut slices = Vec::with_capacity(self.values.len());
        for (index, value) in self.values.iter().enumerate() {
            let fraction = value / total;
            let sweep = fraction * std::f64::consts::TAU;
            let gap = (pad * 0.5).min(sweep * 0.4);
            let start = angle + gap;
            let end = (angle + sweep - gap).max(start);
            let points = arc_polygon(
                center,
                inner_radius,
                outer_radius,
                start,
                end,
                fraction,
            );
            let mid = (start + end) * 0.5;
            let label_radius = if inner_radius > 0.0 {
                (inner_radius + outer_radius) * 0.5
            } else {
                outer_radius * 0.64
            };
            let label_position = self.show_callouts.then(|| {
                [
                    cx + label_radius * mid.cos() as f32,
                    cy - label_radius * mid.sin() as f32,
                ]
            });
            let label = self
                .labels
                .as_ref()
                .and_then(|labels| labels.get(index))
                .cloned()
                .unwrap_or_else(|| format!("Slice {}", index + 1));
            slices.push(PieSliceLayout {
                index,
                label,
                value: *value,
                fraction,
                start_angle: start,
                end_angle: end,
                points,
                color: self
                    .colors
                    .as_ref()
                    .and_then(|colors| colors.get(index % colors.len().max(1)).copied()),
                label_position,
            });
            angle += sweep;
        }
        Ok(PieLayout {
            frame,
            center,
            inner_radius,
            outer_radius,
            slices,
        })
    }
}

fn arc_polygon(
    center: [f32; 2],
    inner_radius: f32,
    outer_radius: f32,
    start: f64,
    end: f64,
    fraction: f64,
) -> Vec<[f32; 2]> {
    let segments = ((fraction * 96.0).ceil() as usize).clamp(4, 128);
    let mut points = Vec::with_capacity(segments * 2 + 2);
    for step in 0..=segments {
        let t = start + (end - start) * step as f64 / segments as f64;
        points.push([
            center[0] + outer_radius * t.cos() as f32,
            center[1] - outer_radius * t.sin() as f32,
        ]);
    }
    if inner_radius > 0.0 {
        for step in (0..=segments).rev() {
            let t = start + (end - start) * step as f64 / segments as f64;
            points.push([
                center[0] + inner_radius * t.cos() as f32,
                center[1] - inner_radius * t.sin() as f32,
            ]);
        }
    } else {
        points.push(center);
    }
    points
}

/// One laid-out pie slice.
#[derive(Clone, Debug, PartialEq)]
pub struct PieSliceLayout {
    /// Slice index in draw order.
    pub index: usize,
    /// Slice label.
    pub label: String,
    /// Slice value.
    pub value: f64,
    /// Fraction of the total.
    pub fraction: f64,
    /// Start angle in radians (counter-clockwise from +X, screen Y inverted).
    pub start_angle: f64,
    /// End angle in radians.
    pub end_angle: f64,
    /// Closed polygon in local pixels.
    pub points: Vec<[f32; 2]>,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Callout label anchor, when shown.
    pub label_position: Option<[f32; 2]>,
}

/// Pure layout of a pie or donut chart.
#[derive(Clone, Debug)]
pub struct PieLayout {
    /// Shared frame, title and legend.
    pub frame: FrameLayout,
    /// Pie centre in local pixels.
    pub center: [f32; 2],
    /// Inner radius (0 for a pie).
    pub inner_radius: f32,
    /// Outer radius.
    pub outer_radius: f32,
    /// Slices in draw order.
    pub slices: Vec<PieSliceLayout>,
}

impl PieLayout {
    /// Hover tooltip for the slice under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let dx = f64::from(x - self.center[0]);
        let dy = f64::from(self.center[1] - y);
        let distance = dx.hypot(dy);
        if distance < f64::from(self.inner_radius) || distance > f64::from(self.outer_radius) {
            return None;
        }
        let mut angle = dy.atan2(dx);
        if angle < -std::f64::consts::FRAC_PI_2 {
            angle += std::f64::consts::TAU;
        }
        let slice = self
            .slices
            .iter()
            .find(|slice| angle >= slice.start_angle && angle <= slice.end_angle)?;
        Some(tooltip_at(
            [x, y],
            format!("{}: {:.3} ({:.1}%)", slice.label, slice.value, slice.fraction * 100.0),
            self.frame.size,
        ))
    }
}

/// Fluent builder for a pie or donut chart.
pub struct PieChart {
    values: Vec<f64>,
    labels: Option<Vec<String>>,
    pub(crate) options: CommonOptions,
    colors: Option<Vec<u32>>,
    inner_radius_fraction: f64,
    pad_angle: f64,
    corner_radius: f64,
    sort: bool,
    show_callouts: bool,
}

impl PieChart {
    /// Sets slice labels and enables the legend.
    pub fn labels(mut self, labels: &[impl ToString]) -> Self {
        self.labels = Some(labels.iter().map(ToString::to_string).collect());
        self.options.show_legend = true;
        self
    }

    /// Sets custom slice colours.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Sets the hole fraction (`0` = pie, `0.5` = donut).
    pub fn hole(mut self, fraction: f64) -> Self {
        self.inner_radius_fraction = fraction.clamp(0.0, 0.99);
        self
    }

    /// Sets the padding angle between slices in radians.
    pub fn pad_angle(mut self, angle: f64) -> Self {
        self.pad_angle = if angle.is_finite() {
            angle.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Sets the corner radius setting (kept for API parity).
    pub fn corner_radius(mut self, radius: f64) -> Self {
        self.corner_radius = if radius.is_finite() {
            radius.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Sorts slices by descending value.
    pub fn sort(mut self, sort: bool) -> Self {
        self.sort = sort;
        self
    }

    /// Shows or hides slice callout labels.
    pub fn show_callouts(mut self, show: bool) -> Self {
        self.show_callouts = show;
        self
    }

    /// Validates values and resolves a resolved slice order.
    pub fn resolve(&self) -> Result<PieModel, ChartError> {
        if self.values.is_empty() {
            return Err(ChartError::EmptyData { field: "values" });
        }
        if self.values.iter().any(|value| !value.is_finite() || *value < 0.0) {
            return Err(ChartError::invalid(
                "values",
                "pie values must be finite and non-negative",
            ));
        }
        let total: f64 = self.values.iter().sum();
        if total <= 0.0 {
            return Err(ChartError::invalid("values", "pie total must be positive"));
        }
        if let Some(labels) = &self.labels
            && labels.len() != self.values.len()
        {
            return Err(ChartError::LengthMismatch {
                x_field: "values",
                y_field: "labels",
                x_len: self.values.len(),
                y_len: labels.len(),
            });
        }
        let mut order: Vec<usize> = (0..self.values.len()).collect();
        if self.sort {
            order.sort_by(|a, b| self.values[*b].total_cmp(&self.values[*a]));
        }
        let values = order.iter().map(|index| self.values[*index]).collect();
        let labels = self
            .labels
            .as_ref()
            .map(|labels| order.iter().map(|index| labels[*index].clone()).collect());
        let colors = self.colors.as_ref().map(|colors| {
            order
                .iter()
                .map(|index| colors[*index % colors.len().max(1)])
                .collect()
        });
        let mut options = self.options.clone();
        if options.legend_position == crate::px::layout::LegendPosition::Hidden {
            options.show_legend = false;
        }
        Ok(PieModel {
            values,
            labels,
            colors,
            options,
            inner_radius_fraction: self.inner_radius_fraction,
            pad_angle: self.pad_angle,
            corner_radius: self.corner_radius,
            sort: self.sort,
            show_callouts: self.show_callouts,
        })
    }

    /// Resolves and lays the pie out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<PieLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(PieChart);

/// Creates a pie chart builder from values.
pub fn pie(values: &[f64]) -> PieChart {
    PieChart {
        values: values.to_vec(),
        labels: None,
        options: CommonOptions::default(),
        colors: None,
        inner_radius_fraction: 0.0,
        pad_angle: 0.0,
        corner_radius: 0.0,
        sort: true,
        show_callouts: true,
    }
}

/// Creates a donut chart builder (a pie with a 50% hole).
pub fn donut(values: &[f64]) -> PieChart {
    pie(values).hole(0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pie_layout_builds_slices_and_hover() {
        let layout = pie(&[10.0, 20.0, 30.0])
            .labels(&["A", "B", "C"])
            .title("Pie")
            .layout(360.0, 240.0)
            .unwrap();
        assert_eq!(layout.slices.len(), 3);
        assert!(layout.frame.legend.is_some());
        assert!(layout.slices[0].fraction > layout.slices[1].fraction);
        assert!(layout.slices[0].points.len() > 4);
        let pos = layout.slices[0].label_position.unwrap();
        let tip = layout.tooltip_at(pos[0], pos[1]).unwrap();
        assert!(tip.text.contains('%'));
    }

    #[test]
    fn donut_has_a_hole_and_validates() {
        let layout = donut(&[1.0, 1.0])
            .hole(0.5)
            .pad_angle(0.05)
            .layout(300.0, 220.0)
            .unwrap();
        assert!(layout.inner_radius > 0.0);
        assert!(layout.inner_radius < layout.outer_radius);
        assert!(layout.tooltip_at(layout.center[0], layout.center[1]).is_none());
        assert!(pie(&[1.0, -1.0]).resolve().is_err());
        assert!(pie(&[0.0, 0.0]).resolve().is_err());
    }
}
