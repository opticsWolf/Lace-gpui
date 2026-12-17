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
// crates/gpui-px/src/express/distributions.rs (histogram builder and binning)
//! Pure histogram builder, binning and layout.

use super::common::{
    CommonOptions, NumberAccessor, impl_common_builder, legend_entries, tick_counts,
};
use crate::px::ChartError;
use crate::px::layout::{
    FrameLayout, FrameRequest, PixelScale, Rect, ScaleType, Tooltip, format_tick, layout_frame,
    tooltip_at, validate_range, validate_values,
};

/// Automatic bin-count threshold method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThresholdMethod {
    /// Sturges' formula `ceil(log2(n) + 1)` (default).
    #[default]
    Sturges,
    /// Scott's normal reference rule `3.5 * sigma * n^(-1/3)`.
    Scott,
    /// Freedman-Diaconis IQR rule `2 * IQR * n^(-1/3)`.
    FreedmanDiaconis,
}

/// Histogram bin height normalisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistNorm {
    /// Raw observation count per bin (default).
    #[default]
    Count,
    /// Relative frequency summing to 1.
    Probability,
    /// Probability density integrating to 1.
    Density,
    /// Empirical cumulative distribution reaching 1.
    Cumulative,
}

/// Multi-series histogram layout mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistMode {
    /// Overlaid bars sharing bin edges (default).
    #[default]
    Overlay,
    /// Vertically stacked bars per bin.
    Stacked,
}

/// One additional histogram series.
#[derive(Clone, Debug)]
pub struct HistSeries {
    /// Optional legend label.
    pub label: Option<String>,
    /// Raw observations.
    pub values: Vec<f64>,
    /// Explicit colour override.
    pub color: Option<u32>,
}

/// A resolved histogram ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct HistogramModel {
    /// Series in drawing order (primary first).
    pub series: Vec<HistSeries>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Resolved bin edges.
    pub edges: Vec<f64>,
    /// Per-series bin heights aligned with `edges.windows(2)`.
    pub heights: Vec<Vec<f64>>,
    /// Normalisation mode.
    pub norm: HistNorm,
    /// Multi-series layout mode.
    pub mode: HistMode,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
}

fn linspace_edges(min: f64, max: f64, bins: usize) -> Vec<f64> {
    let bins = bins.max(1);
    (0..=bins)
        .map(|index| min + (max - min) * index as f64 / bins as f64)
        .collect()
}

fn quantile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = p.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let low = index.floor() as usize;
    let high = index.ceil() as usize;
    let fraction = index - low as f64;
    sorted[low] + (sorted[high] - sorted[low]) * fraction
}

fn threshold_bins(method: ThresholdMethod, values: &[f64], min: f64, max: f64) -> usize {
    let n = values.len().max(1) as f64;
    let range = (max - min).abs();
    let sturges = (n.log2().ceil() as usize).max(1) + 1;
    match method {
        ThresholdMethod::Sturges => sturges,
        ThresholdMethod::Scott => {
            let mean = values.iter().sum::<f64>() / n;
            let variance = values
                .iter()
                .map(|value| (value - mean).powi(2))
                .sum::<f64>()
                / n;
            let width = 3.5 * variance.sqrt() * n.powf(-1.0 / 3.0);
            if width > 0.0 && range > 0.0 {
                ((range / width).ceil() as usize).clamp(1, 512)
            } else {
                sturges
            }
        }
        ThresholdMethod::FreedmanDiaconis => {
            let mut sorted = values.to_vec();
            sorted.sort_by(f64::total_cmp);
            let q1 = quantile_sorted(&sorted, 0.25);
            let q3 = quantile_sorted(&sorted, 0.75);
            let width = 2.0 * (q3 - q1) * n.powf(-1.0 / 3.0);
            if width > 0.0 && range > 0.0 {
                ((range / width).ceil() as usize).clamp(1, 512)
            } else {
                sturges
            }
        }
    }
}

impl HistogramModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<HistogramLayout, ChartError> {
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
        let x = PixelScale::new(ScaleType::Linear, self.x_domain, [plot.x, plot.right()])?;
        let y = PixelScale::new(ScaleType::Linear, self.y_domain, [plot.bottom(), plot.y])?;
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
        let bin_count = self.edges.len().saturating_sub(1);
        let mut bars = Vec::with_capacity(bin_count * self.series.len());
        let mut bases = vec![0.0_f64; bin_count];
        for (series_index, series) in self.series.iter().enumerate() {
            let heights = &self.heights[series_index];
            for bin in 0..bin_count {
                let height = heights[bin];
                if height <= 0.0 {
                    continue;
                }
                let (from, to) = if self.mode == HistMode::Stacked {
                    let base = bases[bin];
                    bases[bin] += height;
                    (base, base + height)
                } else {
                    (0.0, height)
                };
                let x0 = x.map(self.edges[bin]);
                let x1 = x.map(self.edges[bin + 1]);
                let y0 = y.map(from);
                let y1 = y.map(to);
                let Some(rect) = Rect::new(
                    x0.min(x1),
                    y0.min(y1),
                    (x1 - x0).abs().max(0.5),
                    (y1 - y0).abs().max(0.5),
                )
                .intersect(plot)
                else {
                    continue;
                };
                bars.push(HistogramBar {
                    rect,
                    series: series_index,
                    bin,
                    value: height,
                    range: [self.edges[bin], self.edges[bin + 1]],
                    series_label: series.label.clone(),
                    color: series.color,
                });
            }
        }
        Ok(HistogramLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            bars,
        })
    }
}

/// One histogram bar in local pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct HistogramBar {
    /// Pixel rectangle.
    pub rect: Rect,
    /// Series index.
    pub series: usize,
    /// Bin index.
    pub bin: usize,
    /// Bin height.
    pub value: f64,
    /// Bin domain range `[x0, x1)`.
    pub range: [f64; 2],
    /// Series label, if any.
    pub series_label: Option<String>,
    /// Explicit colour override.
    pub color: Option<u32>,
}

/// Pure layout of a histogram.
#[derive(Clone, Debug)]
pub struct HistogramLayout {
    /// Shared frame, ticks and legend.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Bars in drawing order.
    pub bars: Vec<HistogramBar>,
}

impl HistogramLayout {
    /// Hover tooltip for the bar under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let bar = self
            .bars
            .iter()
            .rev()
            .find(|bar| bar.rect.contains(x, y))?;
        let text = format!(
            "[{:.3}, {:.3}): {}",
            bar.range[0],
            bar.range[1],
            format_tick(bar.value)
        );
        Some(tooltip_at([x, y], text, self.frame.size))
    }
}

/// Fluent builder for a histogram over any slice of data.
pub struct HistogramChart<T = f64> {
    data: Vec<T>,
    x_fn: Option<NumberAccessor<T>>,
    extra: Vec<HistSeries>,
    primary_label: Option<String>,
    pub(crate) options: CommonOptions,
    bins: Option<usize>,
    bin_edges: Option<Vec<f64>>,
    threshold_method: ThresholdMethod,
    norm: HistNorm,
    mode: HistMode,
    y_range: Option<[f64; 2]>,
}

impl<T: 'static> HistogramChart<T> {
    /// Maps data items to observation values.
    pub fn x<F>(mut self, accessor: F) -> Self
    where
        F: Fn(&T) -> f64 + 'static,
    {
        self.x_fn = Some(Box::new(accessor));
        self
    }

    /// Adds another observation series sharing the bin edges.
    pub fn add_series(mut self, label: impl Into<String>, values: &[f64]) -> Self {
        self.extra.push(HistSeries {
            label: Some(label.into()),
            values: values.to_vec(),
            color: None,
        });
        self
    }

    /// Legend label for the primary series.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.primary_label = Some(label.into());
        self
    }

    /// Sets an explicit number of equal-width bins.
    pub fn bins(mut self, count: usize) -> Self {
        self.bins = Some(count);
        self.bin_edges = None;
        self
    }

    /// Sets explicit bin edges.
    pub fn bin_edges(mut self, edges: &[f64]) -> Self {
        self.bin_edges = Some(edges.to_vec());
        self.bins = None;
        self
    }

    /// Sets the automatic bin-threshold rule.
    pub fn threshold_method(mut self, method: ThresholdMethod) -> Self {
        self.threshold_method = method;
        self.bins = None;
        self.bin_edges = None;
        self
    }

    /// Sets the height normalisation.
    pub fn histnorm(mut self, norm: HistNorm) -> Self {
        self.norm = norm;
        self
    }

    /// Alias for [`Self::histnorm`].
    pub fn norm(self, norm: HistNorm) -> Self {
        self.histnorm(norm)
    }

    /// Sets the multi-series layout mode.
    pub fn barmode(mut self, mode: HistMode) -> Self {
        self.mode = mode;
        self
    }

    /// Toggles stacked histogram bars.
    pub fn stacked(self, stacked: bool) -> Self {
        self.barmode(if stacked {
            HistMode::Stacked
        } else {
            HistMode::Overlay
        })
    }

    /// Fixes the Y domain.
    pub fn y_range(mut self, min: f64, max: f64) -> Self {
        self.y_range = Some([min, max]);
        self
    }

    /// Resolves accessors, computes bins and validates the data.
    pub fn resolve(&self) -> Result<HistogramModel, ChartError> {
        let x_fn = self
            .x_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("histogram.x"))?;
        if self.data.is_empty() {
            return Err(ChartError::EmptyData {
                field: "histogram.data",
            });
        }
        let mut primary = Vec::with_capacity(self.data.len());
        for item in &self.data {
            primary.push(x_fn(item));
        }
        validate_values(&primary, ScaleType::Linear, "values")?;
        let mut series = Vec::with_capacity(1 + self.extra.len());
        series.push(HistSeries {
            label: self.primary_label.clone(),
            values: primary,
            color: self.options.color,
        });
        for extra in &self.extra {
            if extra.values.is_empty() {
                return Err(ChartError::EmptyData {
                    field: "histogram.series",
                });
            }
            validate_values(&extra.values, ScaleType::Linear, "series.values")?;
            series.push(extra.clone());
        }
        let combined: Vec<f64> = series
            .iter()
            .flat_map(|s| s.values.iter().copied())
            .collect();
        let (mut min, mut max) = combined.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), value| {
            (lo.min(*value), hi.max(*value))
        });
        if (max - min).abs() <= f64::EPSILON {
            min -= 0.5;
            max += 0.5;
        }
        let edges = if let Some(explicit) = &self.bin_edges {
            if explicit.len() < 2 {
                return Err(ChartError::invalid(
                    "bin_edges",
                    "at least two edges are required",
                ));
            }
            if explicit
                .iter()
                .any(|value| !value.is_finite())
                || explicit.windows(2).any(|pair| pair[1] <= pair[0])
            {
                return Err(ChartError::invalid(
                    "bin_edges",
                    "edges must be finite and strictly increasing",
                ));
            }
            explicit.clone()
        } else if let Some(count) = self.bins {
            if count == 0 {
                return Err(ChartError::invalid("bins", "bin count must be at least 1"));
            }
            linspace_edges(min, max, count)
        } else {
            let bins = threshold_bins(self.threshold_method, &combined, min, max);
            linspace_edges(min, max, bins)
        };
        let bin_count = edges.len() - 1;
        let mut heights = Vec::with_capacity(series.len());
        for series in &series {
            let total = series.values.len().max(1) as f64;
            let mut running = 0.0_f64;
            let mut series_heights = vec![0.0; bin_count];
            for (bin, height) in series_heights.iter_mut().enumerate() {
                let lo = edges[bin];
                let hi = edges[bin + 1];
                let last = bin + 1 == bin_count;
                let count = series
                    .values
                    .iter()
                    .filter(|value| {
                        **value >= lo && (**value < hi || (last && **value == hi))
                    })
                    .count() as f64;
                let width = (hi - lo).abs().max(1e-12);
                *height = match self.norm {
                    HistNorm::Count => count,
                    HistNorm::Probability => count / total,
                    HistNorm::Density => count / (total * width),
                    HistNorm::Cumulative => {
                        running += count / total;
                        running
                    }
                };
            }
            heights.push(series_heights);
        }
        let max_y = if self.mode == HistMode::Stacked && series.len() > 1 {
            (0..bin_count)
                .map(|bin| heights.iter().map(|h| h[bin]).sum::<f64>())
                .fold(0.0_f64, f64::max)
        } else {
            heights
                .iter()
                .flat_map(|series| series.iter().copied())
                .fold(0.0_f64, f64::max)
        };
        let y_domain = match self.y_range {
            Some(range) => {
                validate_range(range, ScaleType::Linear, "y_range")?;
                range
            }
            None => [0.0, if max_y <= 0.0 { 1.0 } else { max_y * 1.08 }],
        };
        let x_domain = [edges[0], *edges.last().unwrap_or(&(edges[0] + 1.0))];
        Ok(HistogramModel {
            series,
            options: self.options.clone(),
            edges,
            heights,
            norm: self.norm,
            mode: self.mode,
            x_domain,
            y_domain,
        })
    }

    /// Resolves and lays the histogram out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<HistogramLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(HistogramChart, T);

/// Creates a histogram builder over `data`.
pub fn histogram<T: 'static + Clone>(data: &[T]) -> HistogramChart<T> {
    let options = CommonOptions {
        opacity: 0.78,
        ..CommonOptions::default()
    };
    HistogramChart {
        data: data.to_vec(),
        x_fn: None,
        extra: Vec::new(),
        primary_label: None,
        options,
        bins: None,
        bin_edges: None,
        threshold_method: ThresholdMethod::default(),
        norm: HistNorm::Count,
        mode: HistMode::Overlay,
        y_range: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<f64> {
        (0..100)
            .map(|index| f64::from(index) * 0.1 + (f64::from(index) % 7.0) * 0.05)
            .collect()
    }

    #[test]
    fn histogram_bins_and_bars() {
        let samples = samples();
        let layout = histogram(&samples)
            .x(|value| *value)
            .bins(10)
            .title("Distribution")
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(layout.bars.len(), 10);
        assert!(!layout.frame.x_ticks.is_empty());
        let total: f64 = layout.bars.iter().map(|bar| bar.value).sum();
        assert!((total - 100.0).abs() < 1e-9, "{total}");
        let center = layout.bars[4].rect.center();
        assert!(layout.tooltip_at(center[0], center[1]).is_some());
    }

    #[test]
    fn histogram_norms_and_edges_validate() {
        let samples = samples();
        let density = histogram(&samples)
            .x(|value| *value)
            .bins(8)
            .histnorm(HistNorm::Density)
            .resolve()
            .unwrap();
        let area: f64 = density
            .edges
            .windows(2)
            .zip(density.heights[0].iter())
            .map(|(edge, height)| (edge[1] - edge[0]) * height)
            .sum();
        assert!((area - 1.0).abs() < 1e-6, "{area}");
        let cumulative = histogram(&samples)
            .x(|value| *value)
            .bins(5)
            .histnorm(HistNorm::Cumulative)
            .resolve()
            .unwrap();
        assert!((cumulative.heights[0].last().copied().unwrap_or(0.0) - 1.0).abs() < 1e-9);
        assert!(
            histogram(&samples)
                .x(|value| *value)
                .bin_edges(&[0.0, 0.5, 0.25])
                .resolve()
                .is_err()
        );
        assert!(
            histogram(&samples)
                .x(|value| *value)
                .bins(0)
                .resolve()
                .is_err()
        );
    }

    #[test]
    fn stacked_histogram_bars_share_bins() {
        let samples = samples();
        let layout = histogram(&samples)
            .x(|value| *value)
            .bins(4)
            .add_series("other", &samples)
            .stacked(true)
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(layout.bars.len(), 8);
        assert!(layout.bars[1].rect.y < layout.bars[0].rect.y);
    }
}
