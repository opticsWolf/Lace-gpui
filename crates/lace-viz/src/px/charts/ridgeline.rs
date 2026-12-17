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
// crates/gpui-px/src/express/distributions.rs (ridgeline)
//! Pure ridgeline (joyplot) builder, overlapping 1D KDE curves and layout.

use super::common::{CommonOptions, impl_common_builder, tick_counts};
use super::violin::{evaluate_kde_1d, silverman_bandwidth};
use crate::px::ChartError;
use crate::px::color::ColorScale;
use crate::px::layout::{
    FrameLayout, FrameRequest, PixelScale, ScaleType, Tooltip, extent_padded, layout_frame,
    point_in_polygon, tooltip_at,
};

/// A resolved ridgeline chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct RidgelineModel {
    /// Row labels.
    pub labels: Vec<String>,
    /// Sample series, one per label.
    pub series: Vec<Vec<f64>>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Vertical overlap factor between adjacent ridges.
    pub overlap: f64,
    /// Explicit KDE bandwidth, or `None` for Silverman's rule.
    pub bandwidth: Option<f64>,
    /// Sequential colour scale.
    pub color_scale: ColorScale,
    /// Optional categorical colour overrides.
    pub colors: Option<Vec<u32>>,
    /// Resolved X domain.
    pub x_domain: [f64; 2],
    /// Resolved Y domain (row index units, `[0, rows]`).
    pub y_domain: [f64; 2],
}

/// One laid-out ridge.
#[derive(Clone, Debug)]
pub struct RidgelineEntry {
    /// Row label.
    pub label: String,
    /// Closed filled polygon from the baseline up to the ridge crest.
    pub polygon: Vec<[f32; 2]>,
    /// Open crest polyline.
    pub crest: Vec<[f32; 2]>,
    /// Baseline span.
    pub baseline: [[f32; 2]; 2],
    /// Explicit colour override (`None` uses the theme palette).
    pub color: Option<u32>,
    /// Baseline Y coordinate in local pixels.
    pub base_y: f32,
    /// Sample count in this ridge.
    pub sample_count: usize,
}

/// Pure layout of a ridgeline chart.
#[derive(Clone, Debug)]
pub struct RidgelineLayout {
    /// Shared frame and ticks.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Ridges in top-to-bottom draw order.
    pub entries: Vec<RidgelineEntry>,
}

impl RidgelineLayout {
    /// Hover tooltip for the ridge under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let entry = self
            .entries
            .iter()
            .rev()
            .find(|entry| point_in_polygon(f64::from(x), f64::from(y), &entry.polygon))?;
        Some(tooltip_at(
            [x, y],
            format!("{}: {} samples", entry.label, entry.sample_count),
            self.frame.size,
        ))
    }
}

impl RidgelineModel {
    /// Returns a clone with an overridden viewport (used by interaction).
    #[must_use]
    pub fn with_viewport(&self, x_domain: [f64; 2], y_domain: [f64; 2]) -> Self {
        let mut model = self.clone();
        model.x_domain = x_domain;
        model.y_domain = y_domain;
        model
    }

    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<RidgelineLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        let mut frame = layout_frame(
            FrameRequest::new(width, height).labels(
                self.options.title.as_deref(),
                self.options.x_label.as_deref(),
                self.options.y_label.as_deref(),
            ),
        );
        let plot = frame.plot;
        let x = PixelScale::new(ScaleType::Linear, self.x_domain, [plot.x, plot.right()])?;
        let (xt, _) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.x_ticks = x.ticks(xt);
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        let y = PixelScale::new(ScaleType::Linear, self.y_domain, [plot.bottom(), plot.y])?;
        crate::px::annotations::apply_annotations(&mut frame, &self.options.annotations, &x, &y);

        let k = self.series.len().max(1);
        let avail_h = (plot.height - 18.0).max(24.0);
        let overlap = self.overlap.max(0.0);
        let row_step = avail_h / (k as f32 + overlap as f32);
        let peak_h = row_step * (1.0 + overlap as f32);
        let grid_steps = 64usize;
        let x_grid: Vec<f64> = (0..grid_steps)
            .map(|index| {
                self.x_domain[0]
                    + (self.x_domain[1] - self.x_domain[0])
                        * index as f64
                        / (grid_steps - 1) as f64
            })
            .collect();
        let all_kdes: Vec<Vec<f64>> = self
            .series
            .iter()
            .map(|samples| {
                let bandwidth = self
                    .bandwidth
                    .unwrap_or_else(|| silverman_bandwidth(samples));
                evaluate_kde_1d(samples, &x_grid, bandwidth)
            })
            .collect();
        let global_max = all_kdes
            .iter()
            .flat_map(|densities| densities.iter().copied())
            .fold(0.0_f64, f64::max)
            .max(1e-12);
        let mut entries = Vec::with_capacity(self.labels.len());
        for (index, (label, densities)) in
            self.labels.iter().zip(all_kdes.iter()).enumerate()
        {
            let base_y = plot.bottom() - (k - 1 - index) as f32 * row_step;
            let color = if let Some(colors) = &self.colors
                && !colors.is_empty()
            {
                Some(colors[index % colors.len()])
            } else if let Some(hex) = self.options.color {
                Some(hex)
            } else {
                let t = if k <= 1 {
                    0.5
                } else {
                    index as f64 / (k - 1) as f64
                };
                Some(self.color_scale.map(t).to_hex())
            };
            let mut polygon = Vec::with_capacity(grid_steps + 2);
            let mut crest = Vec::with_capacity(grid_steps);
            polygon.push([plot.x, base_y]);
            for (&value, &density) in x_grid.iter().zip(densities.iter()) {
                let px_x = x.map(value);
                let py = (base_y - (density / global_max) as f32 * peak_h)
                    .max(plot.y + 4.0)
                    .min(base_y);
                polygon.push([px_x, py]);
                crest.push([px_x, py]);
            }
            polygon.push([plot.right(), base_y]);
            entries.push(RidgelineEntry {
                label: label.clone(),
                polygon,
                crest,
                baseline: [[plot.x, base_y], [plot.right(), base_y]],
                color,
                base_y,
                sample_count: self.series[index].len(),
            });
        }
        Ok(RidgelineLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            entries,
        })
    }
}

/// Fluent builder for a ridgeline (joyplot) chart.
pub struct RidgelineChart {
    labels: Vec<String>,
    series: Vec<Vec<f64>>,
    overlap: f64,
    bandwidth: Option<f64>,
    color_scale: ColorScale,
    colors: Option<Vec<u32>>,
    pub(crate) options: CommonOptions,
}

impl RidgelineChart {
    /// Sets the vertical overlap factor between adjacent ridges (`>= 0.0`).
    pub fn overlap(mut self, overlap: f64) -> Self {
        self.overlap = overlap;
        self
    }

    /// Sets an explicit 1D Gaussian KDE bandwidth (`> 0.0`).
    pub fn bandwidth(mut self, bandwidth: f64) -> Self {
        self.bandwidth = Some(bandwidth);
        self
    }

    /// Colours ridges sequentially along a colour scale.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self.colors = None;
        self
    }

    /// Sets custom colours for ridges.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Validates series and resolves a ridgeline model.
    pub fn resolve(&self) -> Result<RidgelineModel, ChartError> {
        if self.labels.is_empty() {
            return Err(ChartError::EmptyData { field: "labels" });
        }
        if self.series.is_empty() {
            return Err(ChartError::EmptyData { field: "series" });
        }
        if self.labels.len() != self.series.len() {
            return Err(ChartError::LengthMismatch {
                x_field: "labels",
                y_field: "series",
                x_len: self.labels.len(),
                y_len: self.series.len(),
            });
        }
        let mut all = Vec::new();
        for samples in &self.series {
            if samples.is_empty() {
                return Err(ChartError::EmptyData { field: "series" });
            }
            if samples.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid(
                    "series",
                    "ridgeline samples must be finite",
                ));
            }
            all.extend_from_slice(samples);
        }
        if !self.overlap.is_finite() || self.overlap < 0.0 {
            return Err(ChartError::invalid(
                "overlap",
                "ridgeline overlap must be finite and non-negative",
            ));
        }
        if let Some(bandwidth) = self.bandwidth
            && (!bandwidth.is_finite() || bandwidth <= 0.0)
        {
            return Err(ChartError::invalid(
                "bandwidth",
                "ridgeline bandwidth must be finite and positive",
            ));
        }
        let x_domain = extent_padded(all, 0.125);
        let rows = self.labels.len() as f64;
        Ok(RidgelineModel {
            labels: self.labels.clone(),
            series: self.series.clone(),
            options: self.options.clone(),
            overlap: self.overlap,
            bandwidth: self.bandwidth,
            color_scale: self.color_scale.clone(),
            colors: self.colors.clone(),
            x_domain,
            y_domain: [0.0, rows],
        })
    }

    /// Resolves and lays the ridgeline chart out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<RidgelineLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(RidgelineChart);

/// Creates a ridgeline (joyplot) builder from row labels and sample series.
pub fn ridgeline<S: AsRef<str>>(labels: &[S], series: &[Vec<f64>]) -> RidgelineChart {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.80,
        ..CommonOptions::default()
    };
    RidgelineChart {
        labels: labels.iter().map(|label| label.as_ref().to_string()).collect(),
        series: series.to_vec(),
        overlap: 0.65,
        bandwidth: None,
        color_scale: ColorScale::Viridis,
        colors: None,
        options,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series() -> Vec<Vec<f64>> {
        vec![
            vec![0.0, 0.1, 0.2, 0.3, 0.4, 0.5],
            vec![0.4, 0.5, 0.6, 0.7, 0.8, 0.9],
            vec![0.7, 0.8, 0.9, 1.0, 1.1, 1.2],
        ]
    }

    #[test]
    fn ridgeline_layout_builds_ridges_and_hover() {
        let layout = ridgeline(&["low", "mid", "high"], &series())
            .title("Ridges")
            .layout(360.0, 240.0)
            .unwrap();
        assert_eq!(layout.entries.len(), 3);
        assert!(!layout.frame.x_ticks.is_empty());
        let first = &layout.entries[0];
        assert!(first.polygon.len() > 60);
        assert!(first.crest.iter().all(|point| point[1] <= first.base_y + 0.01));
        let tip = layout
            .tooltip_at(layout.frame.plot.center()[0], first.base_y - 2.0)
            .unwrap();
        assert!(tip.text.contains("samples"));
    }

    #[test]
    fn ridgeline_validates_and_orders_colors() {
        assert!(ridgeline::<&str>(&[], &series()).resolve().is_err());
        assert!(ridgeline(&["a"], &[vec![1.0], vec![2.0]]).resolve().is_err());
        assert!(ridgeline(&["a"], &[vec![f64::NAN]]).resolve().is_err());
        assert!(
            ridgeline(&["a"], &[vec![1.0, 2.0]])
                .overlap(-0.1)
                .resolve()
                .is_err()
        );
        let layout = ridgeline(&["a", "b"], &series()[..2])
            .colors(&[0xff0000, 0x00ff00])
            .layout(300.0, 200.0)
            .unwrap();
        assert_eq!(layout.entries[0].color, Some(0xff0000));
        assert_eq!(layout.entries[1].color, Some(0x00ff00));
    }
}
