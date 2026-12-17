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
// crates/gpui-px/src/express/distributions.rs (violin and 1D KDE helpers)
//! Pure violin plot builder, Gaussian KDE silhouettes and layout.

use super::common::{CommonOptions, impl_common_builder, legend_entries, tick_counts};
use crate::d3::contour::gaussian_kernel;
use crate::px::ChartError;
use crate::px::color::ColorScale;
use crate::px::layout::{
    FrameLayout, FrameRequest, PixelScale, Rect, ScaleType, Tooltip, extent_padded, format_tick,
    layout_frame, point_in_polygon, tooltip_at,
};

/// Violin silhouette geometry mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViolinSide {
    /// Mirrored symmetric left + right KDE silhouette (default).
    #[default]
    Both,
    /// Left half-violin only.
    Left,
    /// Right half-violin only.
    Right,
}

/// Computes Silverman's rule-of-thumb bandwidth for a 1D sample.
pub(crate) fn silverman_bandwidth(samples: &[f64]) -> f64 {
    let n = samples.len();
    if n < 2 {
        return 1.0;
    }
    let mean = samples.iter().sum::<f64>() / n as f64;
    let var = samples
        .iter()
        .map(|&value| (value - mean) * (value - mean))
        .sum::<f64>()
        / (n - 1) as f64;
    let std_dev = var.sqrt();
    let mut scratch = samples.to_vec();
    scratch.sort_by(f64::total_cmp);
    let q1 = quantile_sorted(&scratch, 0.25);
    let q3 = quantile_sorted(&scratch, 0.75);
    let iqr_scale = (q3 - q1) / 1.34;
    let scale = if iqr_scale > 1e-12 && std_dev > 1e-12 {
        std_dev.min(iqr_scale)
    } else if std_dev > 1e-12 {
        std_dev
    } else {
        1.0
    };
    (1.06 * scale * (n as f64).powf(-0.2)).max(1e-6)
}

/// Evaluates a 1D Gaussian KDE on `grid`.
pub(crate) fn evaluate_kde_1d(samples: &[f64], grid: &[f64], bandwidth: f64) -> Vec<f64> {
    let inv_n = 1.0 / samples.len().max(1) as f64;
    grid.iter()
        .map(|&x| {
            samples
                .iter()
                .map(|&sample| gaussian_kernel(x - sample, bandwidth))
                .sum::<f64>()
                * inv_n
        })
        .collect()
}

pub(crate) fn quantile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let index = p.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lower = index.floor() as usize;
    let upper = index.ceil() as usize;
    let frac = index - lower as f64;
    if lower == upper || upper >= sorted.len() {
        sorted[lower.min(sorted.len() - 1)]
    } else {
        sorted[lower] * (1.0 - frac) + sorted[upper] * frac
    }
}

fn median_and_quartiles(samples: &[f64]) -> (f64, f64, f64) {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    (
        quantile_sorted(&sorted, 0.5),
        quantile_sorted(&sorted, 0.25),
        quantile_sorted(&sorted, 0.75),
    )
}

/// A resolved violin plot ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct ViolinModel {
    /// Category labels, one per group.
    pub categories: Vec<String>,
    /// Sample groups.
    pub groups: Vec<Vec<f64>>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Explicit KDE bandwidth, or `None` for Silverman's rule.
    pub bandwidth: Option<f64>,
    /// Silhouette side mode.
    pub side: ViolinSide,
    /// Draw the inner median/IQR box.
    pub show_box: bool,
    /// Draw deterministic jittered sample points.
    pub show_points: bool,
    /// Optional categorical colours per violin.
    pub colors: Option<Vec<u32>>,
    /// Optional sequential colour scale.
    pub color_scale: Option<ColorScale>,
    /// Resolved X domain (category slots `[0, k]`).
    pub x_domain: [f64; 2],
    /// Resolved Y domain.
    pub y_domain: [f64; 2],
}

/// One laid-out violin.
#[derive(Clone, Debug)]
pub struct ViolinLayoutEntry {
    /// Category label.
    pub label: String,
    /// Silhouette polygon in local pixels.
    pub polygon: Vec<[f32; 2]>,
    /// Explicit colour override; `None` uses the theme palette.
    pub color: Option<u32>,
    /// Minimum sample.
    pub min: f64,
    /// First quartile.
    pub q1: f64,
    /// Median.
    pub median: f64,
    /// Third quartile.
    pub q3: f64,
    /// Maximum sample.
    pub max: f64,
    /// Lower whisker extent.
    pub whisker_low: f64,
    /// Upper whisker extent.
    pub whisker_high: f64,
    /// Inner whisker line.
    pub whisker: [[f32; 2]; 2],
    /// Inner interquartile box.
    pub box_rect: Rect,
    /// Inner median marker centre.
    pub median_point: [f32; 2],
    /// Inner median marker radius.
    pub median_radius: f32,
    /// Sample point positions (when shown).
    pub points: Vec<[f32; 2]>,
}

/// Pure layout of a violin plot.
#[derive(Clone, Debug)]
pub struct ViolinLayout {
    /// Shared frame, ticks and legend.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// One entry per category.
    pub entries: Vec<ViolinLayoutEntry>,
}

impl ViolinLayout {
    /// Hover tooltip for the violin under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let entry = self
            .entries
            .iter()
            .find(|entry| point_in_polygon(f64::from(x), f64::from(y), &entry.polygon))?;
        Some(tooltip_at(
            [x, y],
            format!(
                "{}: median {}, IQR [{}, {}]",
                entry.label,
                format_tick(entry.median),
                format_tick(entry.q1),
                format_tick(entry.q3)
            ),
            self.frame.size,
        ))
    }
}

impl ViolinModel {
    /// Returns a clone with an overridden viewport (used by interaction).
    #[must_use]
    pub fn with_viewport(&self, x_domain: [f64; 2], y_domain: [f64; 2]) -> Self {
        let mut model = self.clone();
        model.x_domain = x_domain;
        model.y_domain = y_domain;
        model
    }

    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<ViolinLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        let legend_items: Vec<(Option<String>, usize)> = self
            .categories
            .iter()
            .enumerate()
            .map(|(index, label)| (Some(label.clone()), index))
            .collect();
        let legend = if self.options.show_legend {
            legend_entries(&legend_items)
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
        let plot = frame.plot;
        let x = PixelScale::new(ScaleType::Linear, self.x_domain, [plot.x, plot.right()])?;
        let y = PixelScale::new(ScaleType::Linear, self.y_domain, [plot.bottom(), plot.y])?;
        let (_, yt) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.y_ticks = y.ticks(yt);
        let k = self.categories.len().max(1);
        let slot = plot.width / k as f32;
        frame.x_ticks = self
            .categories
            .iter()
            .enumerate()
            .map(|(index, label)| crate::px::layout::AxisTick {
                value: index as f64,
                position: plot.x + (index as f32 + 0.5) * slot,
                label: label.clone(),
            })
            .collect();
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        crate::px::annotations::apply_annotations(&mut frame, &self.options.annotations, &x, &y);

        let max_half = (slot * 0.40).max(4.0);
        let grid_steps = 48usize;
        let y_grid: Vec<f64> = (0..grid_steps)
            .map(|index| {
                self.y_domain[0]
                    + (self.y_domain[1] - self.y_domain[0])
                        * index as f64
                        / (grid_steps - 1) as f64
            })
            .collect();
        let mut entries = Vec::with_capacity(self.categories.len());
        for (index, (category, samples)) in
            self.categories.iter().zip(self.groups.iter()).enumerate()
        {
            if samples.is_empty() {
                continue;
            }
            let color = if let Some(scale) = &self.color_scale {
                let t = if k <= 1 {
                    0.5
                } else {
                    index as f64 / (k - 1) as f64
                };
                Some(scale.map(t).to_hex())
            } else if let Some(hex) = self.options.color {
                Some(hex)
            } else {
                self.colors
                    .as_ref()
                    .filter(|colors| !colors.is_empty())
                    .map(|colors| colors[index % colors.len()])
            };
            let bandwidth = self
                .bandwidth
                .unwrap_or_else(|| silverman_bandwidth(samples));
            let densities = evaluate_kde_1d(samples, &y_grid, bandwidth);
            let max_density = densities.iter().copied().fold(0.0_f64, f64::max).max(1e-12);
            let cx = plot.x + (index as f32 + 0.5) * slot;
            let mut polygon = Vec::with_capacity(grid_steps * 2);
            for (&value, &density) in y_grid.iter().zip(densities.iter()) {
                let width = match self.side {
                    ViolinSide::Left => 0.0,
                    ViolinSide::Both | ViolinSide::Right => {
                        (density / max_density) as f32 * max_half
                    }
                };
                polygon.push([cx + width, y.map(value)]);
            }
            for (&value, &density) in y_grid.iter().zip(densities.iter()).rev() {
                let width = match self.side {
                    ViolinSide::Right => 0.0,
                    ViolinSide::Both | ViolinSide::Left => {
                        (density / max_density) as f32 * max_half
                    }
                };
                polygon.push([cx - width, y.map(value)]);
            }
            let mut sorted = samples.clone();
            sorted.sort_by(f64::total_cmp);
            let (median, q1, q3) = median_and_quartiles(samples);
            let iqr = q3 - q1;
            let low_limit = q1 - 1.5 * iqr;
            let high_limit = q3 + 1.5 * iqr;
            let whisker_low = samples
                .iter()
                .copied()
                .filter(|&value| value >= low_limit)
                .fold(q1, f64::min);
            let whisker_high = samples
                .iter()
                .copied()
                .filter(|&value| value <= high_limit)
                .fold(q3, f64::max);
            let py_lo = y.map(whisker_low);
            let py_hi = y.map(whisker_high);
            let py_q1 = y.map(q1);
            let py_q3 = y.map(q3);
            let py_med = y.map(median);
            let box_half = (max_half * 0.16).clamp(2.5, 6.0);
            let box_cx = match self.side {
                ViolinSide::Both => cx,
                ViolinSide::Left => cx - box_half * 0.6,
                ViolinSide::Right => cx + box_half * 0.6,
            };
            let mut points = Vec::new();
            if self.show_points {
                let jitter_w = (max_half * 0.32).max(2.0);
                for (sample_index, &value) in samples.iter().enumerate() {
                    let u = ((sample_index as f64 * 0.618_033_988_75
                        + index as f64 * 0.314_159)
                        .fract()
                        * 2.0)
                        - 1.0;
                    let jx = match self.side {
                        ViolinSide::Both => cx + u as f32 * jitter_w,
                        ViolinSide::Left => cx - u.abs() as f32 * jitter_w,
                        ViolinSide::Right => cx + u.abs() as f32 * jitter_w,
                    };
                    points.push([jx, y.map(value)]);
                }
            }
            entries.push(ViolinLayoutEntry {
                label: category.clone(),
                polygon,
                color,
                min: sorted[0],
                q1,
                median,
                q3,
                max: sorted[sorted.len() - 1],
                whisker_low,
                whisker_high,
                whisker: [[box_cx, py_hi], [box_cx, py_lo]],
                box_rect: Rect::new(
                    box_cx - box_half,
                    py_q3.min(py_q1),
                    box_half * 2.0,
                    (py_q1 - py_q3).abs().max(2.0),
                ),
                median_point: [box_cx, py_med],
                median_radius: (box_half * 0.65).max(2.2),
                points,
            });
        }
        Ok(ViolinLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            entries,
        })
    }
}

/// Fluent builder for a categorical violin plot.
pub struct ViolinChart {
    categories: Vec<String>,
    groups: Vec<Vec<f64>>,
    bandwidth: Option<f64>,
    side: ViolinSide,
    show_box: bool,
    show_points: bool,
    colors: Option<Vec<u32>>,
    color_scale: Option<ColorScale>,
    pub(crate) options: CommonOptions,
}

impl ViolinChart {
    /// Overrides the Gaussian KDE bandwidth (`> 0.0`).
    pub fn bandwidth(mut self, bandwidth: f64) -> Self {
        self.bandwidth = Some(bandwidth);
        self
    }

    /// Chooses full mirrored or half-violin silhouettes.
    pub fn side(mut self, side: ViolinSide) -> Self {
        self.side = side;
        self
    }

    /// Convenience toggle for right-side half-violins.
    pub fn half(mut self, half: bool) -> Self {
        self.side = if half {
            ViolinSide::Right
        } else {
            ViolinSide::Both
        };
        self
    }

    /// Toggles the inner median + IQR mini-boxplot.
    pub fn show_box(mut self, show: bool) -> Self {
        self.show_box = show;
        self
    }

    /// Toggles deterministic jittered sample points.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Sets custom categorical colours per violin.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Colours violins sequentially from a colour scale.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = Some(scale);
        self
    }

    /// Validates groups and resolves a violin model.
    pub fn resolve(&self) -> Result<ViolinModel, ChartError> {
        if self.categories.is_empty() {
            return Err(ChartError::EmptyData {
                field: "categories",
            });
        }
        if self.groups.is_empty() {
            return Err(ChartError::EmptyData { field: "groups" });
        }
        if self.categories.len() != self.groups.len() {
            return Err(ChartError::LengthMismatch {
                x_field: "categories",
                y_field: "groups",
                x_len: self.categories.len(),
                y_len: self.groups.len(),
            });
        }
        let mut all = Vec::new();
        for group in &self.groups {
            if group.is_empty() {
                return Err(ChartError::EmptyData { field: "groups" });
            }
            if group.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid(
                    "groups",
                    "violin samples must be finite",
                ));
            }
            all.extend_from_slice(group);
        }
        if let Some(bandwidth) = self.bandwidth
            && (!bandwidth.is_finite() || bandwidth <= 0.0)
        {
            return Err(ChartError::invalid(
                "bandwidth",
                "violin bandwidth must be finite and positive",
            ));
        }
        let y_domain = extent_padded(all, 0.10);
        let k = self.categories.len() as f64;
        Ok(ViolinModel {
            categories: self.categories.clone(),
            groups: self.groups.clone(),
            options: self.options.clone(),
            bandwidth: self.bandwidth,
            side: self.side,
            show_box: self.show_box,
            show_points: self.show_points,
            colors: self.colors.clone(),
            color_scale: self.color_scale.clone(),
            x_domain: [0.0, k],
            y_domain,
        })
    }

    /// Resolves and lays the violin plot out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<ViolinLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(ViolinChart);

/// Creates a violin plot builder from category names and sample groups.
pub fn violin<S: AsRef<str>>(categories: &[S], groups: &[Vec<f64>]) -> ViolinChart {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.72,
        ..CommonOptions::default()
    };
    ViolinChart {
        categories: categories.iter().map(|name| name.as_ref().to_string()).collect(),
        groups: groups.to_vec(),
        bandwidth: None,
        side: ViolinSide::Both,
        show_box: true,
        show_points: false,
        colors: None,
        color_scale: None,
        options,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups() -> Vec<Vec<f64>> {
        vec![
            vec![0.1, 0.2, 0.3, 0.35, 0.4, 0.7],
            vec![0.4, 0.5, 0.55, 0.6, 0.65, 0.9],
            vec![0.2, 0.3, 0.5, 0.8, 0.9, 1.1],
        ]
    }

    #[test]
    fn violin_layout_builds_silhouettes_boxes_and_hover() {
        let layout = violin(&["A", "B", "C"], &groups())
            .title("Distributions")
            .show_points(true)
            .layout(360.0, 240.0)
            .unwrap();
        assert_eq!(layout.entries.len(), 3);
        assert_eq!(layout.frame.x_ticks.len(), 3);
        let entry = &layout.entries[0];
        assert!(entry.polygon.len() >= 64);
        assert!(entry.box_rect.width > 0.0);
        assert!(entry.q1 <= entry.median && entry.median <= entry.q3);
        assert!(entry.whisker_low <= entry.q1);
        assert!(entry.whisker_high >= entry.q3);
        assert_eq!(entry.points.len(), 6);
        let tip = layout.tooltip_at(entry.median_point[0], entry.median_point[1]).unwrap();
        assert!(tip.text.contains("A"));
    }

    #[test]
    fn violin_validation_and_options() {
        assert!(violin::<&str>(&[], &groups()).resolve().is_err());
        assert!(violin(&["A"], &[vec![1.0], vec![2.0]]).resolve().is_err());
        assert!(violin(&["A"], &[vec![f64::NAN]]).resolve().is_err());
        assert!(
            violin(&["A"], &[vec![1.0, 2.0]])
                .bandwidth(0.0)
                .resolve()
                .is_err()
        );
        let layout = violin(&["A"], &[vec![1.0, 2.0, 3.0]])
            .half(true)
            .colors(&[0xff0000])
            .show_legend(true)
            .layout(300.0, 200.0)
            .unwrap();
        assert!(layout.frame.legend.is_some());
        assert_eq!(layout.entries[0].color, Some(0xff0000));
    }
}
