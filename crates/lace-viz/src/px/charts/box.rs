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
// crates/gpui-px/src/boxplot/{box_plot_chart.rs,box_stats.rs,misc.rs,types.rs}
//! Pure box-plot builder, quartile statistics and layout.

use super::common::{CommonOptions, NumberAccessor, impl_common_builder, tick_counts};
use crate::px::ChartError;
use crate::px::layout::{
    FrameLayout, FrameRequest, PixelScale, Rect, ScaleType, Tooltip, extent_padded, format_tick,
    layout_frame, tooltip_at, validate_values,
};

/// Box plot orientation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BoxPlotOrientation {
    /// Boxes along X, values along Y (default).
    #[default]
    Vertical,
    /// Boxes along Y, values along X.
    Horizontal,
}

/// Statistics for one box.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxStats {
    /// Bin centre on the value-grouping axis.
    pub x: f64,
    /// First quartile (25th percentile).
    pub q1: f64,
    /// Median (50th percentile).
    pub q2: f64,
    /// Third quartile (75th percentile).
    pub q3: f64,
    /// Lower whisker extent.
    pub whisker_low: f64,
    /// Upper whisker extent.
    pub whisker_high: f64,
    /// Outliers below the lower whisker.
    pub outliers_low: Vec<f64>,
    /// Outliers above the upper whisker.
    pub outliers_high: Vec<f64>,
}

impl BoxStats {
    /// Computes box statistics from unsorted values.
    #[must_use]
    pub fn from_unsorted(x: f64, values: &mut [f64]) -> Option<Self> {
        if values.is_empty() {
            return None;
        }
        let (q1, q2, q3) = quartiles_in_place(values);
        let iqr = q3 - q1;
        let low_limit = q1 - 1.5 * iqr;
        let high_limit = q3 + 1.5 * iqr;
        let mut whisker_low = f64::INFINITY;
        let mut whisker_high = f64::NEG_INFINITY;
        for value in values.iter().copied() {
            if value >= low_limit && value < whisker_low {
                whisker_low = value;
            }
            if value <= high_limit && value > whisker_high {
                whisker_high = value;
            }
        }
        if whisker_low.is_infinite() {
            whisker_low = values.iter().copied().fold(f64::INFINITY, f64::min);
        }
        if whisker_high.is_infinite() {
            whisker_high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        }
        let outliers_low = values
            .iter()
            .copied()
            .filter(|value| *value < whisker_low)
            .collect();
        let outliers_high = values
            .iter()
            .copied()
            .filter(|value| *value > whisker_high)
            .collect();
        Some(Self {
            x,
            q1,
            q2,
            q3,
            whisker_low,
            whisker_high,
            outliers_low,
            outliers_high,
        })
    }
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let index = p * (sorted.len() - 1) as f64;
    let lower = index.floor() as usize;
    let upper = index.ceil() as usize;
    let frac = index - lower as f64;
    if lower == upper || upper >= sorted.len() {
        sorted[lower.min(sorted.len() - 1)]
    } else {
        sorted[lower] * (1.0 - frac) + sorted[upper] * frac
    }
}

fn quartiles_in_place(values: &mut [f64]) -> (f64, f64, f64) {
    values.sort_by(f64::total_cmp);
    (
        percentile_sorted(values, 0.25),
        percentile_sorted(values, 0.5),
        percentile_sorted(values, 0.75),
    )
}

/// A resolved box plot ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct BoxModel {
    /// Computed boxes in ascending bin order.
    pub boxes: Vec<BoxStats>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Orientation.
    pub orientation: BoxPlotOrientation,
    /// Number of bins used.
    pub bins: usize,
    /// Show outlier points.
    pub show_outliers: bool,
    /// Box fill colour override.
    pub box_color: Option<u32>,
    /// Median line colour override.
    pub median_color: Option<u32>,
    /// Whisker colour override.
    pub whisker_color: Option<u32>,
    /// Outlier colour override.
    pub outlier_color: Option<u32>,
    /// Box width as a fraction of the category step.
    pub box_width: f32,
    /// Stroke width in pixels.
    pub stroke_width: f32,
    /// Outlier marker radius.
    pub outlier_radius: f32,
    /// Resolved grouping axis domain.
    pub x_domain: [f64; 2],
    /// Resolved value axis domain.
    pub y_domain: [f64; 2],
}

impl BoxModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<BoxLayout, ChartError> {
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
        let horizontal = self.orientation == BoxPlotOrientation::Horizontal;
        let (x_plot, y_plot) = if horizontal {
            (
                PixelScale::new(ScaleType::Linear, self.y_domain, [plot.x, plot.right()])?,
                PixelScale::new(ScaleType::Linear, self.x_domain, [plot.bottom(), plot.y])?,
            )
        } else {
            (
                PixelScale::new(ScaleType::Linear, self.x_domain, [plot.x, plot.right()])?,
                PixelScale::new(ScaleType::Linear, self.y_domain, [plot.bottom(), plot.y])?,
            )
        };
        let (xt, yt) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.x_ticks = x_plot.ticks(xt);
        frame.y_ticks = y_plot.ticks(yt);
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        crate::px::annotations::apply_annotations(
            &mut frame,
            &self.options.annotations,
            &x_plot,
            &y_plot,
        );
        let count = self.boxes.len().max(1) as f32;
        let step = if horizontal {
            plot.height / count
        } else {
            plot.width / count
        };
        let thickness = (step * self.box_width.clamp(0.05, 0.95)).max(2.0);
        let mut boxes = Vec::with_capacity(self.boxes.len());
        for (index, stats) in self.boxes.iter().enumerate() {
            let center = if horizontal {
                plot.y + (index as f32 + 0.5) * step
            } else {
                plot.x + (index as f32 + 0.5) * step
            };
            let (q1_px, q2_px, q3_px, wl_px, wh_px) = if horizontal {
                (
                    x_plot.map(stats.q1),
                    x_plot.map(stats.q2),
                    x_plot.map(stats.q3),
                    x_plot.map(stats.whisker_low),
                    x_plot.map(stats.whisker_high),
                )
            } else {
                (
                    y_plot.map(stats.q1),
                    y_plot.map(stats.q2),
                    y_plot.map(stats.q3),
                    y_plot.map(stats.whisker_low),
                    y_plot.map(stats.whisker_high),
                )
            };
            let (box_rect, median, low_whisker, high_whisker, cap_low, cap_high, outliers) =
                if horizontal {
                    let top = center - thickness * 0.5;
                    let rect = Rect::new(
                        q1_px.min(q3_px),
                        top,
                        (q3_px - q1_px).abs().max(1.0),
                        thickness,
                    );
                    let median = [[q2_px, top], [q2_px, top + thickness]];
                    let low = [[wl_px.min(q1_px), center], [wl_px.max(q1_px), center]];
                    let high = [[q3_px, center], [wh_px.max(q3_px), center]];
                    let cap_low = [[wl_px, top + thickness * 0.15], [wl_px, top + thickness * 0.85]];
                    let cap_high = [[wh_px, top + thickness * 0.15], [wh_px, top + thickness * 0.85]];
                    let outliers = self
                        .outliers_y(stats)
                        .into_iter()
                        .map(|value| [x_plot.map(value), center])
                        .collect::<Vec<_>>();
                    (rect, median, low, high, cap_low, cap_high, outliers)
                } else {
                    let left = center - thickness * 0.5;
                    let rect = Rect::new(
                        left,
                        q1_px.min(q3_px),
                        thickness,
                        (q3_px - q1_px).abs().max(1.0),
                    );
                    let median = [[left, q2_px], [left + thickness, q2_px]];
                    let low = [[center, wl_px.min(q1_px)], [center, wl_px.max(q1_px)]];
                    let high = [[center, q3_px], [center, wh_px.max(q3_px)]];
                    let cap_low = [[left + thickness * 0.15, wl_px], [left + thickness * 0.85, wl_px]];
                    let cap_high = [[left + thickness * 0.15, wh_px], [left + thickness * 0.85, wh_px]];
                    let outliers = self
                        .outliers_y(stats)
                        .into_iter()
                        .map(|value| [center, y_plot.map(value)])
                        .collect::<Vec<_>>();
                    (rect, median, low, high, cap_low, cap_high, outliers)
                };
            boxes.push(BoxLayoutData {
                stats: stats.clone(),
                rect: box_rect,
                median,
                whisker_low: low_whisker,
                whisker_high: high_whisker,
                cap_low,
                cap_high,
                outliers,
            });
        }
        Ok(BoxLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            boxes,
            show_outliers: self.show_outliers,
            box_color: self.box_color,
            median_color: self.median_color,
            whisker_color: self.whisker_color,
            outlier_color: self.outlier_color,
            stroke_width: self.stroke_width,
            outlier_radius: self.outlier_radius,
        })
    }

    fn outliers_y(&self, stats: &BoxStats) -> Vec<f64> {
        if !self.show_outliers {
            return Vec::new();
        }
        stats
            .outliers_low
            .iter()
            .chain(stats.outliers_high.iter())
            .copied()
            .collect()
    }
}

/// One laid-out box.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxLayoutData {
    /// Statistics.
    pub stats: BoxStats,
    /// Box rectangle.
    pub rect: Rect,
    /// Median line.
    pub median: [[f32; 2]; 2],
    /// Lower whisker line.
    pub whisker_low: [[f32; 2]; 2],
    /// Upper whisker line.
    pub whisker_high: [[f32; 2]; 2],
    /// Lower whisker cap.
    pub cap_low: [[f32; 2]; 2],
    /// Upper whisker cap.
    pub cap_high: [[f32; 2]; 2],
    /// Outlier positions.
    pub outliers: Vec<[f32; 2]>,
}

/// Pure layout of a box plot.
#[derive(Clone, Debug)]
pub struct BoxLayout {
    /// Shared frame, ticks and annotations.
    pub frame: FrameLayout,
    /// Grouping domain.
    pub x_domain: [f64; 2],
    /// Value domain.
    pub y_domain: [f64; 2],
    /// Boxes in ascending bin order.
    pub boxes: Vec<BoxLayoutData>,
    /// Show outlier markers.
    pub show_outliers: bool,
    /// Box fill colour override.
    pub box_color: Option<u32>,
    /// Median colour override.
    pub median_color: Option<u32>,
    /// Whisker colour override.
    pub whisker_color: Option<u32>,
    /// Outlier colour override.
    pub outlier_color: Option<u32>,
    /// Stroke width.
    pub stroke_width: f32,
    /// Outlier radius.
    pub outlier_radius: f32,
}

impl BoxLayout {
    /// Hover tooltip for the box under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let hit = self.boxes.iter().find(|entry| {
            let rect = entry.rect;
            x >= rect.x - 6.0
                && x <= rect.right() + 6.0
                && y >= rect.y - 12.0
                && y <= rect.bottom() + 12.0
        })?;
        let stats = &hit.stats;
        let text = format!(
            "min {} · q1 {} · median {} · q3 {} · max {}",
            format_tick(stats.whisker_low),
            format_tick(stats.q1),
            format_tick(stats.q2),
            format_tick(stats.q3),
            format_tick(stats.whisker_high)
        );
        Some(tooltip_at([x, y], text, self.frame.size))
    }
}

/// Fluent builder for a box plot over any slice of data.
pub struct BoxPlotChart<T = (f64, f64)> {
    data: Vec<T>,
    x_fn: Option<NumberAccessor<T>>,
    y_fn: Option<NumberAccessor<T>>,
    pub(crate) options: CommonOptions,
    bins: usize,
    orientation: BoxPlotOrientation,
    show_outliers: bool,
    box_color: Option<u32>,
    median_color: Option<u32>,
    whisker_color: Option<u32>,
    outlier_color: Option<u32>,
    box_width: f32,
    stroke_width: f32,
    outlier_radius: f32,
}

impl<T: 'static> BoxPlotChart<T> {
    /// Maps data items to the grouping coordinate.
    pub fn x<F>(mut self, accessor: F) -> Self
    where
        F: Fn(&T) -> f64 + 'static,
    {
        self.x_fn = Some(Box::new(accessor));
        self
    }

    /// Maps data items to the value coordinate.
    pub fn y<F>(mut self, accessor: F) -> Self
    where
        F: Fn(&T) -> f64 + 'static,
    {
        self.y_fn = Some(Box::new(accessor));
        self
    }

    /// Number of equal-width bins along the grouping axis.
    pub fn bins(mut self, bins: usize) -> Self {
        self.bins = bins;
        self
    }

    /// Sets the orientation.
    pub fn orientation(mut self, orientation: BoxPlotOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Shows or hides outlier markers.
    pub fn show_outliers(mut self, show: bool) -> Self {
        self.show_outliers = show;
        self
    }

    /// Box fill colour override.
    pub fn box_color(mut self, color: u32) -> Self {
        self.box_color = Some(color);
        self
    }

    /// Median line colour override.
    pub fn median_color(mut self, color: u32) -> Self {
        self.median_color = Some(color);
        self
    }

    /// Whisker colour override.
    pub fn whisker_color(mut self, color: u32) -> Self {
        self.whisker_color = Some(color);
        self
    }

    /// Outlier colour override.
    pub fn outlier_color(mut self, color: u32) -> Self {
        self.outlier_color = Some(color);
        self
    }

    /// Box thickness as a fraction of the bin step.
    pub fn box_width(mut self, width: f32) -> Self {
        self.box_width = width.clamp(0.05, 0.95);
        self
    }

    /// Stroke width in pixels.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width.max(0.0);
        self
    }

    /// Outlier marker radius in pixels.
    pub fn outlier_radius(mut self, radius: f32) -> Self {
        self.outlier_radius = radius.max(0.0);
        self
    }

    /// Resolves accessors and computes box statistics.
    pub fn resolve(&self) -> Result<BoxModel, ChartError> {
        let x_fn = self
            .x_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("boxplot.x"))?;
        let y_fn = self
            .y_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("boxplot.y"))?;
        if self.data.is_empty() {
            return Err(ChartError::EmptyData { field: "boxplot.data" });
        }
        if self.bins == 0 {
            return Err(ChartError::invalid("bins", "bin count must be at least 1"));
        }
        let mut points = Vec::with_capacity(self.data.len());
        for item in &self.data {
            let x = x_fn(item);
            let y = y_fn(item);
            if !x.is_finite() || !y.is_finite() {
                return Err(ChartError::invalid("data", "values must be finite"));
            }
            points.push((x, y));
        }
        let x_min = points.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let x_max = points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let span = x_max - x_min;
        let (lo, hi) = if span.abs() <= f64::EPSILON {
            (x_min - 0.5, x_max + 0.5)
        } else {
            (x_min, x_max)
        };
        let mut groups: Vec<Vec<f64>> = vec![Vec::new(); self.bins];
        for (x, y) in &points {
            let raw = ((*x - lo) / (hi - lo) * self.bins as f64).floor() as isize;
            let index = raw.clamp(0, self.bins as isize - 1) as usize;
            groups[index].push(*y);
        }
        let mut boxes = Vec::new();
        for (index, mut values) in groups.into_iter().enumerate() {
            if values.is_empty() {
                continue;
            }
            let center = lo + (index as f64 + 0.5) * (hi - lo) / self.bins as f64;
            if let Some(stats) = BoxStats::from_unsorted(center, &mut values) {
                boxes.push(stats);
            }
        }
        if boxes.is_empty() {
            return Err(ChartError::invalid("boxplot", "no boxes were produced"));
        }
        let x_domain = [lo, hi];
        let mut values: Vec<f64> = Vec::new();
        for stats in &boxes {
            values.extend([
                stats.whisker_low,
                stats.q1,
                stats.q2,
                stats.q3,
                stats.whisker_high,
            ]);
            if self.show_outliers {
                values.extend(stats.outliers_low.iter().copied());
                values.extend(stats.outliers_high.iter().copied());
            }
        }
        validate_values(&values, ScaleType::Linear, "y")?;
        let y_domain = extent_padded(values, 0.05);
        let mut options = self.options.clone();
        options.color = self.box_color.or(options.color);
        Ok(BoxModel {
            boxes,
            options,
            orientation: self.orientation,
            bins: self.bins,
            show_outliers: self.show_outliers,
            box_color: self.box_color,
            median_color: self.median_color,
            whisker_color: self.whisker_color,
            outlier_color: self.outlier_color,
            box_width: self.box_width,
            stroke_width: self.stroke_width,
            outlier_radius: self.outlier_radius,
            x_domain,
            y_domain,
        })
    }

    /// Resolves and lays the box plot out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<BoxLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(BoxPlotChart, T);

/// Creates a box plot builder over `data`.
pub fn boxplot<T: 'static + Clone>(data: &[T]) -> BoxPlotChart<T> {
    BoxPlotChart {
        data: data.to_vec(),
        x_fn: None,
        y_fn: None,
        options: CommonOptions::default(),
        bins: 10,
        orientation: BoxPlotOrientation::Vertical,
        show_outliers: true,
        box_color: None,
        median_color: None,
        whisker_color: None,
        outlier_color: None,
        box_width: 0.6,
        stroke_width: 1.5,
        outlier_radius: 2.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_stats_match_percentiles() {
        let mut values = vec![1.0, 2.0, 3.0, 4.0, 5.0, 100.0];
        let stats = BoxStats::from_unsorted(0.0, &mut values).unwrap();
        assert!(stats.q1 < stats.q2 && stats.q2 < stats.q3);
        assert!(stats.outliers_high.contains(&100.0));
        assert!(!stats.outliers_high.contains(&5.0));
        assert!(BoxStats::from_unsorted(0.0, &mut []).is_none());
    }

    #[test]
    fn boxplot_layout_builds_boxes_and_tooltip() {
        let data: Vec<(f64, f64)> = (0..200)
            .map(|index| {
                let x = f64::from(index % 20) / 19.0;
                let y = ((index % 13) as f64 / 13.0).sin() + f64::from(index % 5) * 0.2;
                (x, y)
            })
            .collect();
        let layout = boxplot(&data)
            .x(|point| point.0)
            .y(|point| point.1)
            .bins(4)
            .title("Boxes")
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(layout.boxes.len(), 4);
        assert!(!layout.frame.x_ticks.is_empty());
        let entry = &layout.boxes[0];
        assert!(entry.rect.height > 0.0);
        let center = entry.rect.center();
        let tip = layout.tooltip_at(center[0], center[1]).unwrap();
        assert!(tip.text.contains("median"));
    }

    #[test]
    fn horizontal_boxplot_swaps_whiskers() {
        let data: Vec<(f64, f64)> = (0..40)
            .map(|index| (f64::from(index % 4), f64::from(index % 7)))
            .collect();
        let layout = boxplot(&data)
            .x(|point| point.0)
            .y(|point| point.1)
            .bins(2)
            .orientation(BoxPlotOrientation::Horizontal)
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(layout.boxes.len(), 2);
        assert!(layout.boxes[0].rect.width > 0.0);
        assert!(boxplot(&data)
            .x(|point| point.0)
            .y(|point| point.1)
            .bins(0)
            .resolve()
            .is_err());
    }
}
