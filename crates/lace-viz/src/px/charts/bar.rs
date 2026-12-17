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
// crates/gpui-px/src/bar/{bar_chart.rs,types.rs} and lib/types.rs
//! Pure bar chart builder and layout.

use super::common::{
    CommonOptions, LabelAccessor, NumberAccessor, impl_common_builder, legend_entries, tick_counts,
};
use crate::px::ChartError;
use crate::px::layout::{
    AxisTick, FrameLayout, FrameRequest, PixelScale, Rect, ScaleType, Tooltip, auto_domain,
    extent_padded, format_tick, layout_frame, tooltip_at, validate_range, validate_values,
};
use crate::d3::scale::BandScale;

/// How multiple bar series are arranged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BarMode {
    /// Side by side within each category band (default).
    #[default]
    Grouped,
    /// Stacked cumulatively.
    Stacked,
    /// Stacked and normalised to 100%.
    Percent,
}

/// Bar chart orientation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BarOrientation {
    /// Categories along X, values along Y (default).
    #[default]
    Vertical,
    /// Categories along Y, values along X.
    Horizontal,
}

/// One additional bar series.
#[derive(Clone, Debug)]
pub struct BarSeries {
    /// Optional legend label.
    pub label: Option<String>,
    /// Values aligned with the categories.
    pub values: Vec<f64>,
    /// Explicit colour override.
    pub color: Option<u32>,
}

/// A resolved bar chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct BarModel {
    /// Category labels.
    pub categories: Vec<String>,
    /// Series values (the primary series is first).
    pub series: Vec<BarSeries>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Grouping mode.
    pub mode: BarMode,
    /// Bar orientation.
    pub orientation: BarOrientation,
    /// Scale kind for the value axis.
    pub value_scale: ScaleType,
    /// Resolved value domain.
    pub value_domain: [f64; 2],
    /// Gap between bars in CSS pixels.
    pub bar_gap: f32,
    /// Corner radius in CSS pixels.
    pub border_radius: f32,
}

impl BarModel {
    fn stacked_segments(&self) -> Vec<(usize, usize, f64, f64)> {
        let mut segments = Vec::new();
        for (cat, _) in self.categories.iter().enumerate() {
            let mut pos = 0.0;
            let mut neg = 0.0;
            for (series_index, series) in self.series.iter().enumerate() {
                let value = series.values[cat];
                if self.mode == BarMode::Percent {
                    let total: f64 = self
                        .series
                        .iter()
                        .map(|s| s.values[cat].max(0.0))
                        .sum::<f64>()
                        .max(f64::MIN_POSITIVE);
                    let v = value / total;
                    segments.push((series_index, cat, pos, pos + v));
                    pos += v;
                } else if value >= 0.0 {
                    let start = pos;
                    pos += value;
                    segments.push((series_index, cat, start, pos));
                } else {
                    let start = neg;
                    neg += value;
                    segments.push((series_index, cat, start, neg));
                }
            }
        }
        segments
    }

    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<BarLayout, ChartError> {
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
        let horizontal = self.orientation == BarOrientation::Horizontal;
        let n_cats = self.categories.len().max(1) as f64;
        let cat_len = f64::from(if horizontal { plot.height } else { plot.width });
        let step_est = cat_len / n_cats;
        let pad_inner = if step_est > 0.0 {
            (f64::from(self.bar_gap.max(0.0) * 2.0) / step_est).clamp(0.05, 0.45)
        } else {
            0.15
        };
        let band = BandScale::new()
            .domain(self.categories.clone())
            .range(
                if horizontal { f64::from(plot.y) } else { f64::from(plot.x) },
                if horizontal { f64::from(plot.bottom()) } else { f64::from(plot.right()) },
            )
            .padding_inner(pad_inner)
            .padding_outer(pad_inner * 0.5);
        let band_width = band.bandwidth().max(1.0) as f32;
        let notched = tick_counts(plot.width, plot.height, self.options.tick_count);
        let value_scale = if horizontal {
            PixelScale::new(self.value_scale, self.value_domain, [plot.x, plot.right()])?
        } else {
            PixelScale::new(self.value_scale, self.value_domain, [plot.bottom(), plot.y])?
        };
        let value_ticks = value_scale.ticks(if horizontal { notched.0 } else { notched.1 });
        let category_ticks: Vec<AxisTick> = self
            .categories
            .iter()
            .enumerate()
            .filter_map(|(index, category)| {
                let pos = band.scale(category)? as f32 + band_width * 0.5;
                Some(AxisTick {
                    value: index as f64,
                    position: pos,
                    label: category.clone(),
                })
            })
            .collect();
        if horizontal {
            frame.x_ticks = value_ticks;
            frame.y_ticks = category_ticks;
        } else {
            frame.x_ticks = category_ticks;
            frame.y_ticks = value_ticks;
        }
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        let x_annotation = PixelScale::new(
            ScaleType::Linear,
            [0.0, n_cats],
            [plot.x, plot.right()],
        )?;
        let y_annotation = PixelScale::new(
            ScaleType::Linear,
            [0.0, n_cats],
            [plot.bottom(), plot.y],
        )?;
        if horizontal {
            crate::px::annotations::apply_annotations(
                &mut frame,
                &self.options.annotations,
                &value_scale,
                &y_annotation,
            );
        } else {
            crate::px::annotations::apply_annotations(
                &mut frame,
                &self.options.annotations,
                &x_annotation,
                &value_scale,
            );
        }
        let mut bars = Vec::new();
        let mut push_bar = |series_index: usize,
                            category_index: usize,
                            y0: f64,
                            y1: f64,
                            band_pos: f32,
                            width_frac: f32,
                            offset_frac: f32| {
            let p0 = value_scale.map(y0);
            let p1 = value_scale.map(y1);
            let rect = if horizontal {
                let x = p0.min(p1);
                Rect::new(
                    x,
                    band_pos + band_width * offset_frac,
                    (p1 - p0).abs().max(0.5),
                    (band_width * width_frac).max(0.5),
                )
            } else {
                let y = p0.min(p1);
                Rect::new(
                    band_pos + band_width * offset_frac,
                    y,
                    (band_width * width_frac).max(0.5),
                    (p1 - p0).abs().max(0.5),
                )
            };
            let Some(rect) = rect.intersect(plot) else {
                return;
            };
            let series_label = self.series[series_index].label.clone();
            bars.push(BarRect {
                rect,
                series: series_index,
                category: category_index,
                value: y1 - y0,
                category_label: self.categories[category_index].clone(),
                series_label,
                color: self.series[series_index].color,
            });
        };
        if self.mode == BarMode::Grouped {
            let count = self.series.len().max(1) as f32;
            let width_frac = 1.0 / count;
            for (series_index, series) in self.series.iter().enumerate() {
                for (category_index, category) in self.categories.iter().enumerate() {
                    let Some(band_pos) = band.scale(category) else {
                        continue;
                    };
                    let value = series.values[category_index];
                    push_bar(
                        series_index,
                        category_index,
                        if self.value_scale.requires_positive() {
                            self.value_domain[0]
                        } else {
                            0.0
                        },
                        value,
                        band_pos as f32,
                        width_frac,
                        series_index as f32 * width_frac,
                    );
                }
            }
        } else {
            let segments = self.stacked_segments();
            for (series_index, category_index, y0, y1) in segments {
                let category = &self.categories[category_index];
                let Some(band_pos) = band.scale(category) else {
                    continue;
                };
                let p0 = value_scale.map(y0);
                let p1 = value_scale.map(y1);
                let rect = if horizontal {
                    Rect::new(
                        p0.min(p1),
                        band_pos as f32,
                        (p1 - p0).abs().max(0.5),
                        band_width.max(0.5),
                    )
                } else {
                    Rect::new(
                        band_pos as f32,
                        p0.min(p1),
                        band_width.max(0.5),
                        (p1 - p0).abs().max(0.5),
                    )
                };
                let Some(rect) = rect.intersect(plot) else {
                    continue;
                };
                bars.push(BarRect {
                    rect,
                    series: series_index,
                    category: category_index,
                    value: y1 - y0,
                    category_label: category.clone(),
                    series_label: self.series[series_index].label.clone(),
                    color: self.series[series_index].color,
                });
            }
        }
        Ok(BarLayout {
            frame,
            value_domain: self.value_domain,
            bars,
            border_radius: self.border_radius,
        })
    }
}

/// One plotted bar in local pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct BarRect {
    /// Pixel rectangle.
    pub rect: Rect,
    /// Series index.
    pub series: usize,
    /// Category index.
    pub category: usize,
    /// Value represented by this bar.
    pub value: f64,
    /// Category label.
    pub category_label: String,
    /// Series label, if any.
    pub series_label: Option<String>,
    /// Explicit colour override.
    pub color: Option<u32>,
}

/// Pure layout of a bar chart.
#[derive(Clone, Debug)]
pub struct BarLayout {
    /// Shared frame, ticks and legend.
    pub frame: FrameLayout,
    /// Value axis domain.
    pub value_domain: [f64; 2],
    /// Bars in drawing order.
    pub bars: Vec<BarRect>,
    /// Corner radius.
    pub border_radius: f32,
}

impl BarLayout {
    /// Hover tooltip for the bar under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let bar = self
            .bars
            .iter()
            .rev()
            .find(|bar| bar.rect.contains(x, y))?;
        let text = match &bar.series_label {
            Some(series) => format!(
                "{series} · {} · {}",
                bar.category_label,
                format_tick(bar.value)
            ),
            None => format!("{} · {}", bar.category_label, format_tick(bar.value)),
        };
        Some(tooltip_at([x, y], text, self.frame.size))
    }
}

/// Fluent builder for a bar chart over any slice of data.
pub struct BarChart<T = (String, f64)> {
    data: Vec<T>,
    x_fn: Option<LabelAccessor<T>>,
    y_fn: Option<NumberAccessor<T>>,
    extra: Vec<BarSeries>,
    primary_label: Option<String>,
    pub(crate) options: CommonOptions,
    mode: BarMode,
    orientation: BarOrientation,
    value_scale: ScaleType,
    value_range: Option<[f64; 2]>,
    bar_gap: f32,
    border_radius: f32,
}

impl<T: 'static> BarChart<T> {
    /// Maps data items to category labels.
    pub fn x<F, S>(mut self, accessor: F) -> Self
    where
        F: Fn(&T) -> S + 'static,
        S: ToString,
    {
        self.x_fn = Some(Box::new(move |item| accessor(item).to_string()));
        self
    }

    /// Maps data items to numeric values.
    pub fn y<F>(mut self, accessor: F) -> Self
    where
        F: Fn(&T) -> f64 + 'static,
    {
        self.y_fn = Some(Box::new(accessor));
        self
    }

    /// Adds another series aligned with the primary categories.
    pub fn add_series(mut self, label: impl Into<String>, values: &[f64]) -> Self {
        self.extra.push(BarSeries {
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

    /// Sets the series layout mode.
    pub fn mode(mut self, mode: BarMode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets the bar orientation.
    pub fn orientation(mut self, orientation: BarOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Sets the value axis scale.
    pub fn y_scale(mut self, scale: ScaleType) -> Self {
        self.value_scale = scale;
        self
    }

    /// Fixes the value domain.
    pub fn y_range(mut self, min: f64, max: f64) -> Self {
        self.value_range = Some([min, max]);
        self
    }

    /// Sets the gap between bars in CSS pixels.
    pub fn bar_gap(mut self, gap: f32) -> Self {
        self.bar_gap = gap.max(0.0);
        self
    }

    /// Sets the corner radius in CSS pixels.
    pub fn border_radius(mut self, radius: f32) -> Self {
        self.border_radius = radius.max(0.0);
        self
    }

    /// Resolves accessors and validates the data.
    pub fn resolve(&self) -> Result<BarModel, ChartError> {
        let x_fn = self
            .x_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("bar.x"))?;
        let y_fn = self
            .y_fn
            .as_ref()
            .ok_or(ChartError::MissingAccessor("bar.y"))?;
        if self.data.is_empty() {
            return Err(ChartError::EmptyData { field: "bar.data" });
        }
        let mut categories = Vec::with_capacity(self.data.len());
        let mut values = Vec::with_capacity(self.data.len());
        for item in &self.data {
            categories.push(x_fn(item));
            values.push(y_fn(item));
        }
        validate_values(&values, self.value_scale, "values")?;
        let mut series = Vec::with_capacity(1 + self.extra.len());
        series.push(BarSeries {
            label: self.primary_label.clone(),
            values,
            color: self.options.color,
        });
        for extra in &self.extra {
            if extra.values.len() != categories.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "categories",
                    y_field: "series.values",
                    x_len: categories.len(),
                    y_len: extra.values.len(),
                });
            }
            validate_values(&extra.values, self.value_scale, "series.values")?;
            series.push(extra.clone());
        }
        if self.mode == BarMode::Percent {
            if self.value_scale.requires_positive() {
                return Err(ChartError::invalid(
                    "y_scale",
                    "percent bar mode cannot use a log scale",
                ));
            }
            if series
                .iter()
                .flat_map(|s| s.values.iter())
                .any(|value| *value < 0.0)
            {
                return Err(ChartError::invalid(
                    "values",
                    "percent bar mode requires non-negative values",
                ));
            }
        }
        let value_domain = match self.value_range {
            Some(range) => {
                validate_range(range, self.value_scale, "y_range")?;
                range
            }
            None if self.mode == BarMode::Percent => [0.0, 1.0],
            None => {
                let model = BarModel {
                    categories: categories.clone(),
                    series: series.clone(),
                    options: self.options.clone(),
                    mode: self.mode,
                    orientation: self.orientation,
                    value_scale: self.value_scale,
                    value_domain: [0.0, 1.0],
                    bar_gap: self.bar_gap,
                    border_radius: self.border_radius,
                };
                let values: Vec<f64> = if self.mode == BarMode::Grouped {
                    series
                        .iter()
                        .flat_map(|s| s.values.iter().copied())
                        .collect()
                } else {
                    model
                        .stacked_segments()
                        .into_iter()
                        .flat_map(|(_, _, y0, y1)| [y0, y1])
                        .collect()
                };
                if self.value_scale.requires_positive() {
                    auto_domain(self.value_scale, values, 0.05)
                } else {
                    let [mut lo, mut hi] = extent_padded(values.iter().copied(), 0.0);
                    lo = lo.min(0.0);
                    hi = hi.max(0.0);
                    if (hi - lo).abs() <= f64::EPSILON {
                        [-1.0, 1.0]
                    } else {
                        let pad = (hi - lo) * 0.05;
                        [lo - pad, hi + pad]
                    }
                }
            }
        };
        Ok(BarModel {
            categories,
            series,
            options: self.options.clone(),
            mode: self.mode,
            orientation: self.orientation,
            value_scale: self.value_scale,
            value_domain,
            bar_gap: self.bar_gap,
            border_radius: self.border_radius,
        })
    }

    /// Resolves and lays the chart out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<BarLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(BarChart, T);

/// Creates a bar chart builder over `data`.
pub fn bar<T: 'static + Clone>(data: &[T]) -> BarChart<T> {
    let options = CommonOptions {
        opacity: 0.8,
        ..CommonOptions::default()
    };
    BarChart {
        data: data.to_vec(),
        x_fn: None,
        y_fn: None,
        extra: Vec::new(),
        primary_label: None,
        options,
        mode: BarMode::Grouped,
        orientation: BarOrientation::Vertical,
        value_scale: ScaleType::Linear,
        value_range: None,
        bar_gap: 2.0,
        border_radius: 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Vec<(String, f64)> {
        vec![
            ("A".to_string(), 10.0),
            ("B".to_string(), 20.0),
            ("C".to_string(), 5.0),
        ]
    }

    #[test]
    fn bar_layout_places_bars_and_category_ticks() {
        let data = data();
        let layout = bar(&data)
            .x(|item| item.0.clone())
            .y(|item| item.1)
            .title("Bars")
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(layout.bars.len(), 3);
        assert_eq!(layout.frame.x_ticks.len(), 3);
        assert!(layout.frame.x_ticks[0].label == "A");
        assert!(layout.bars[1].rect.height > layout.bars[2].rect.height);
        let center = layout.bars[1].rect.center();
        let tip = layout.tooltip_at(center[0], center[1]).unwrap();
        assert!(tip.text.contains('B') && tip.text.contains("20"));
    }

    #[test]
    fn grouped_and_stacked_bars_change_layout() {
        let data = data();
        let grouped = bar(&data)
            .x(|item| item.0.clone())
            .y(|item| item.1)
            .add_series("extra", &[5.0, 10.0, 15.0])
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(grouped.bars.len(), 6);
        assert!(grouped.frame.legend.is_some());
        let stacked = bar(&data)
            .x(|item| item.0.clone())
            .y(|item| item.1)
            .add_series("extra", &[5.0, 10.0, 15.0])
            .mode(BarMode::Stacked)
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(stacked.bars.len(), 6);
        assert!(stacked.bars[0].rect.x == stacked.bars[1].rect.x);
    }

    #[test]
    fn bars_are_clamped_to_the_plot_rect_when_the_domain_is_narrower() {
        let data = vec![("A".to_string(), 2.0), ("B".to_string(), 20.0), ("C".to_string(), -5.0)];
        let layout = bar(&data)
            .x(|item| item.0.clone())
            .y(|item| item.1)
            .y_range(-2.0, 4.0)
            .layout(320.0, 220.0)
            .unwrap();
        let plot = layout.frame.plot;
        assert!(!layout.bars.is_empty());
        for bar in &layout.bars {
            assert!(bar.rect.x >= plot.x - 0.01, "{:?} outside {:?}", bar.rect, plot);
            assert!(bar.rect.right() <= plot.right() + 0.01);
            assert!(bar.rect.y >= plot.y - 0.01, "{:?} outside {:?}", bar.rect, plot);
            assert!(bar.rect.bottom() <= plot.bottom() + 0.01);
            assert!(bar.rect.height > 0.0 && bar.rect.width > 0.0);
        }
        // The 20 and -5 values span far beyond the [2,4] and [-2,0] bands;
        // their clamped bars stop at the plot edges.
        assert!(layout.bars.iter().any(|bar| (bar.rect.bottom() - plot.bottom()).abs() < 0.1));
        assert!(layout.bars.iter().any(|bar| (bar.rect.y - plot.y).abs() < 0.1));
    }

    #[test]
    fn horizontal_bars_swap_axes_and_percent_validates() {
        let data = data();
        let layout = bar(&data)
            .x(|item| item.0.clone())
            .y(|item| item.1)
            .orientation(BarOrientation::Horizontal)
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(layout.frame.y_ticks.len(), 3);
        assert!(layout.frame.x_ticks.iter().any(|tick| tick.label == "0"));
        assert!(
            bar(&data)
                .x(|item| item.0.clone())
                .y(|item| item.1)
                .y_scale(ScaleType::Log)
                .mode(BarMode::Percent)
                .resolve()
                .is_err()
        );
    }
}
