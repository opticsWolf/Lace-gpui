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
// crates/gpui-px/src/lib/misc.rs, crates/gpui-px/src/lib/types.rs,
// crates/gpui-px/src/line/misc.rs and the layout blocks in the px charts.
//! Pure scales, frame/legend/colorbar layout and tooltip placement shared by
//! every `px` chart. Coordinates are local CSS pixels of the chart element.

use super::color::Rgb;
use super::error::ChartError;
use crate::d3::scale::{LinearScale, LogScale, Scale};

/// Title strip height, in CSS pixels.
pub const TITLE_HEIGHT: f32 = 22.0;
/// Height of one legend row.
pub const LEGEND_ROW: f32 = 18.0;
/// Gap between the plot area and a legend or colorbar.
pub const LEGEND_GAP: f32 = 12.0;
/// Right margin reserved for a colorbar.
pub const COLORBAR_SPACE: f32 = 66.0;
/// Estimated label advance used for deterministic legend sizing.
const LABEL_ADVANCE: f32 = 6.5;

/// A rectangle in chart-local pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl Rect {
    /// Builds a rectangle.
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Right edge.
    #[must_use]
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge.
    #[must_use]
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Center point.
    #[must_use]
    pub fn center(self) -> [f32; 2] {
        [self.x + self.width * 0.5, self.y + self.height * 0.5]
    }

    /// Whether a local point lies inside the rectangle.
    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    /// Intersects two rectangles, returning `None` when the overlap is empty.
    #[must_use]
    pub fn intersect(self, other: Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        (x1 > x0 && y1 > y0).then(|| Self::new(x0, y0, x1 - x0, y1 - y0))
    }
}

/// Axis scale kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ScaleType {
    /// Linear scale.
    #[default]
    Linear,
    /// Base-10 logarithmic scale (requires positive values).
    Log,
}

impl ScaleType {
    /// Whether the domain must be strictly positive.
    #[must_use]
    pub const fn requires_positive(self) -> bool {
        matches!(self, Self::Log)
    }
}

/// One resolved axis tick.
#[derive(Clone, Debug, PartialEq)]
pub struct AxisTick {
    /// Domain value.
    pub value: f64,
    /// Local pixel position (x for horizontal axes, y for vertical axes).
    pub position: f32,
    /// Formatted label.
    pub label: String,
}

#[derive(Clone)]
enum ScaleImpl {
    Linear(LinearScale),
    Log(LogScale),
}

/// A domain-to-pixel mapping backed by the vendored d3 scales.
#[derive(Clone)]
pub struct PixelScale {
    kind: ScaleType,
    domain: [f64; 2],
    inner: ScaleImpl,
}

impl PixelScale {
    /// Builds a scale, expanding a degenerate domain and rejecting invalid
    /// log domains. `range` is a pixel interval.
    pub fn new(kind: ScaleType, domain: [f64; 2], range: [f32; 2]) -> Result<Self, ChartError> {
        let range = [f64::from(range[0]), f64::from(range[1])];
        let [mut lo, mut hi] = domain;
        if !lo.is_finite() || !hi.is_finite() {
            return Err(ChartError::invalid("domain", "domain bounds must be finite"));
        }
        if lo > hi {
            return Err(ChartError::invalid("domain", "domain bounds must be ordered"));
        }
        if (hi - lo).abs() <= f64::EPSILON {
            let pad = if lo.abs() > 0.0 { lo.abs() * 0.05 } else { 0.5 };
            lo -= pad;
            hi += pad;
        }
        let inner = match kind {
            ScaleType::Linear => ScaleImpl::Linear(
                LinearScale::new().domain(lo, hi).range(range[0], range[1]),
            ),
            ScaleType::Log => {
                if lo <= 0.0 || hi <= 0.0 {
                    return Err(ChartError::invalid(
                        "scale",
                        "log scale requires strictly positive domain values",
                    ));
                }
                ScaleImpl::Log(LogScale::new().domain(lo, hi).range(range[0], range[1]))
            }
        };
        Ok(Self {
            kind,
            domain: [lo, hi],
            inner,
        })
    }

    /// The scale kind.
    #[must_use]
    pub const fn kind(&self) -> ScaleType {
        self.kind
    }

    /// The resolved domain.
    #[must_use]
    pub const fn domain(&self) -> [f64; 2] {
        self.domain
    }

    /// Maps a domain value to a pixel position.
    #[must_use]
    pub fn map(&self, value: f64) -> f32 {
        match &self.inner {
            ScaleImpl::Linear(scale) => scale.scale(value) as f32,
            ScaleImpl::Log(scale) => scale.scale(value) as f32,
        }
    }

    /// Inverts a pixel position back to a domain value.
    #[must_use]
    pub fn invert(&self, position: f32) -> Option<f64> {
        match &self.inner {
            ScaleImpl::Linear(scale) => scale.invert(f64::from(position)),
            ScaleImpl::Log(scale) => scale.invert(f64::from(position)),
        }
    }

    /// Resolves ticks inside the domain.
    #[must_use]
    pub fn ticks(&self, count: usize) -> Vec<AxisTick> {
        let raw = match &self.inner {
            ScaleImpl::Linear(scale) => scale.ticks(count.max(2)),
            ScaleImpl::Log(scale) => scale.ticks(count.max(2)),
        };
        let [lo, hi] = self.domain;
        let span = (hi - lo).abs().max(1.0);
        raw.into_iter()
            .filter(|value| value.is_finite())
            .filter(|value| *value >= lo - span * 1e-9 && *value <= hi + span * 1e-9)
            .map(|value| AxisTick {
                value,
                position: self.map(value),
                label: format_tick(value),
            })
            .collect()
    }
}

/// Computes a finite extent with additive padding (gpui-px default: `0.05`).
pub fn extent_padded(iter: impl IntoIterator<Item = f64>, padding_fraction: f64) -> [f64; 2] {
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for value in iter {
        if value.is_finite() {
            min = min.min(value);
            max = max.max(value);
        }
    }
    if !min.is_finite() || !max.is_finite() {
        return [-1.0, 1.0];
    }
    let range = max - min;
    let padding = if range.abs() < f64::EPSILON {
        if min == 0.0 { 1.0 } else { min.abs() * 0.1 }
    } else {
        range * padding_fraction
    };
    [min - padding, max + padding]
}

/// Computes an auto domain for `scale`: additive padding for linear scales and
/// multiplicative padding for log scales.
pub fn auto_domain(
    scale: ScaleType,
    iter: impl IntoIterator<Item = f64>,
    padding_fraction: f64,
) -> [f64; 2] {
    if scale.requires_positive() {
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for value in iter {
            if value.is_finite() && value > 0.0 {
                min = min.min(value);
                max = max.max(value);
            }
        }
        if !min.is_finite() || !max.is_finite() {
            return [1.0, 10.0];
        }
        if (max - min).abs() <= f64::EPSILON {
            let factor = 1.0 + padding_fraction.max(0.05);
            return [(min / factor).max(f64::MIN_POSITIVE), max * factor];
        }
        let factor = 1.0 + padding_fraction;
        [
            (min / factor).max(f64::MIN_POSITIVE),
            max * factor,
        ]
    } else {
        extent_padded(iter, padding_fraction)
    }
}

/// Validates that every value is finite and, for log scales, positive.
pub fn validate_values(
    values: &[f64],
    scale: ScaleType,
    field: &'static str,
) -> Result<(), ChartError> {
    if values.iter().any(|value| !value.is_finite()) {
        return Err(ChartError::invalid(field, "values must be finite"));
    }
    if scale.requires_positive() && values.iter().any(|value| *value <= 0.0) {
        return Err(ChartError::invalid(
            field,
            "log scale requires strictly positive values",
        ));
    }
    Ok(())
}

/// Validates an explicit range for a scale kind.
pub fn validate_range(
    range: [f64; 2],
    scale: ScaleType,
    field: &'static str,
) -> Result<(), ChartError> {
    if !range[0].is_finite() || !range[1].is_finite() || range[0] >= range[1] {
        return Err(ChartError::invalid(field, "range must be finite and ordered"));
    }
    if scale.requires_positive() && range[0] <= 0.0 {
        return Err(ChartError::invalid(
            field,
            "log scale range must be strictly positive",
        ));
    }
    Ok(())
}

/// Formats an axis tick compactly (`1.2k`, `3.5M`, plain decimals below 1000).
#[must_use]
pub fn format_tick(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let abs = value.abs();
    if abs < 1e-12 {
        return "0".to_string();
    }
    if abs >= 1_000_000.0 {
        let scaled = value / 1_000_000.0;
        if (scaled - scaled.round()).abs() < 1e-9 {
            format!("{:.0}M", scaled.round())
        } else {
            format!("{scaled:.1}M")
        }
    } else if abs >= 1_000.0 {
        let scaled = value / 1_000.0;
        if (scaled - scaled.round()).abs() < 1e-9 {
            format!("{:.0}k", scaled.round())
        } else {
            format!("{scaled:.1}k")
        }
    } else if abs >= 1.0 {
        if (value - value.round()).abs() < 1e-9 {
            format!("{:.0}", value.round())
        } else {
            let text = format!("{value:.2}");
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    } else if abs >= 0.01 {
        let text = format!("{value:.3}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        format!("{value:.2e}")
    }
}

/// Legend placement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LegendPosition {
    /// Right of the plot (default).
    #[default]
    Right,
    /// Left of the plot.
    Left,
    /// Above the plot.
    Top,
    /// Below the plot.
    Bottom,
    /// Hidden.
    Hidden,
}

/// One legend entry requested by a chart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegendEntry {
    /// Series label.
    pub label: String,
    /// Series index, used by the painter to resolve a palette colour.
    pub series: usize,
}

/// A laid-out legend row.
#[derive(Clone, Debug, PartialEq)]
pub struct LegendSlot {
    /// Colour marker rectangle.
    pub marker: Rect,
    /// Label rectangle.
    pub label_rect: Rect,
    /// Label text.
    pub label: String,
    /// Series index.
    pub series: usize,
}

/// A laid-out legend.
#[derive(Clone, Debug, PartialEq)]
pub struct LegendLayout {
    /// Placement used.
    pub position: LegendPosition,
    /// Whole legend box.
    pub rect: Rect,
    /// Laid-out entries.
    pub items: Vec<LegendSlot>,
}

/// A colorbar tick.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorbarTick {
    /// Label.
    pub label: String,
    /// Local pixel position along the bar's vertical axis.
    pub position: f32,
}

/// A vertical colorbar laid out next to the plot.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorbarLayout {
    /// Bar rectangle.
    pub bar: Rect,
    /// Tick labels.
    pub ticks: Vec<ColorbarTick>,
    /// Gradient samples from the bottom (value min) to the top (max).
    pub gradient: Vec<(f32, Rgb)>,
}

/// Builds a colorbar layout for a scale and resolved range inside `bar`.
#[must_use]
pub fn layout_colorbar(
    bar: Rect,
    scale: &super::color::ColorScale,
    range: [f64; 2],
    tick_count: usize,
    samples: usize,
) -> ColorbarLayout {
    let pixel = PixelScale::new(ScaleType::Linear, range, [bar.bottom(), bar.y]).ok();
    let ticks = pixel
        .as_ref()
        .map(|pixel| {
            pixel
                .ticks(tick_count)
                .into_iter()
                .map(|tick| ColorbarTick {
                    label: tick.label,
                    position: tick.position,
                })
                .collect()
        })
        .unwrap_or_default();
    let samples = samples.max(2);
    let gradient = (0..samples)
        .map(|index| {
            let t = index as f64 / (samples - 1) as f64;
            (bar.bottom() - bar.height * t as f32, scale.map(t))
        })
        .collect();
    ColorbarLayout {
        bar,
        ticks,
        gradient,
    }
}

/// The shared chart frame: title, labels, plot rectangle, legend and colorbar
/// reservation, all in local pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameLayout {
    /// Chart size.
    pub size: [f32; 2],
    /// Title strip, when a title is set.
    pub title: Option<Rect>,
    /// Plot area inside the axis margins.
    pub plot: Rect,
    /// X axis label anchor, when set.
    pub x_label: Option<Rect>,
    /// Y axis label anchor, when set.
    pub y_label: Option<Rect>,
    /// Laid-out legend, when there are labelled series.
    pub legend: Option<LegendLayout>,
    /// Reserved colorbar bar rectangle, when requested.
    pub colorbar: Option<Rect>,
    /// X axis ticks, positioned in local pixels.
    pub x_ticks: Vec<AxisTick>,
    /// Y axis ticks, positioned in local pixels.
    pub y_ticks: Vec<AxisTick>,
    /// Resolved annotations in local pixels.
    pub annotations: Vec<super::annotations::AnnotationLayout>,
}

/// Inputs to [`layout_frame`].
#[derive(Clone, Copy, Debug)]
pub struct FrameRequest<'a> {
    /// Canvas width in CSS pixels.
    pub width: f32,
    /// Canvas height in CSS pixels.
    pub height: f32,
    /// Optional title.
    pub title: Option<&'a str>,
    /// Optional X axis label.
    pub x_label: Option<&'a str>,
    /// Optional Y axis label.
    pub y_label: Option<&'a str>,
    /// Legend entries.
    pub legend: &'a [LegendEntry],
    /// Legend placement.
    pub legend_position: LegendPosition,
    /// Reserve the colorbar strip.
    pub show_colorbar: bool,
}

impl<'a> FrameRequest<'a> {
    /// Starts a frame request with no title, labels, legend or colorbar.
    #[must_use]
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            title: None,
            x_label: None,
            y_label: None,
            legend: &[],
            legend_position: LegendPosition::default(),
            show_colorbar: false,
        }
    }

    /// Sets the title and axis labels.
    #[must_use]
    pub fn labels(
        mut self,
        title: Option<&'a str>,
        x_label: Option<&'a str>,
        y_label: Option<&'a str>,
    ) -> Self {
        self.title = title;
        self.x_label = x_label;
        self.y_label = y_label;
        self
    }

    /// Sets the legend entries and placement.
    #[must_use]
    pub fn legend(mut self, legend: &'a [LegendEntry], position: LegendPosition) -> Self {
        self.legend = legend;
        self.legend_position = position;
        self
    }

    /// Reserves a colorbar strip when `show` is set.
    #[must_use]
    pub fn colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }
}

/// Lays out the shared frame of a chart.
#[must_use]
pub fn layout_frame(request: FrameRequest<'_>) -> FrameLayout {
    let FrameRequest {
        width,
        height,
        title,
        x_label,
        y_label,
        legend,
        legend_position,
        show_colorbar,
    } = request;
    let width = width.max(0.0);
    let height = height.max(0.0);
    let title_rect = title.map(|_| Rect::new(0.0, 0.0, width, TITLE_HEIGHT));
    let top = if title.is_some() { TITLE_HEIGHT } else { 0.0 } + 8.0;
    let left = if y_label.is_some() { 64.0 } else { 48.0 };
    let right = 10.0 + if show_colorbar { COLORBAR_SPACE } else { 0.0 };
    let bottom = 24.0 + if x_label.is_some() { 18.0 } else { 0.0 };

    let content = Rect::new(
        left,
        top,
        (width - left - right).max(0.0),
        (height - top - bottom).max(0.0),
    );

    let has_legend = !legend.is_empty() && legend_position != LegendPosition::Hidden;
    let max_label = legend
        .iter()
        .map(|entry| entry.label.chars().count())
        .max()
        .unwrap_or(0) as f32;
    let item_width = 16.0 + 6.0 + max_label * LABEL_ADVANCE + 8.0;
    let vertical = matches!(legend_position, LegendPosition::Left | LegendPosition::Right);
    let legend_w = if has_legend && vertical {
        item_width.min((content.width * 0.4).max(40.0))
    } else {
        0.0
    };
    let legend_h = if has_legend && !vertical {
        LEGEND_ROW + 8.0
    } else if has_legend {
        legend.len() as f32 * LEGEND_ROW + 8.0
    } else {
        0.0
    };

    let (plot, legend_rect) = match (has_legend, legend_position) {
        (true, LegendPosition::Right) => {
            let rect = Rect::new(content.right() - legend_w, content.y, legend_w, legend_h);
            let plot = Rect::new(
                content.x,
                content.y,
                (content.width - legend_w - LEGEND_GAP).max(0.0),
                content.height,
            );
            (plot, Some(rect))
        }
        (true, LegendPosition::Left) => {
            let rect = Rect::new(content.x, content.y, legend_w, legend_h);
            let plot = Rect::new(
                content.x + legend_w + LEGEND_GAP,
                content.y,
                (content.width - legend_w - LEGEND_GAP).max(0.0),
                content.height,
            );
            (plot, Some(rect))
        }
        (true, LegendPosition::Top) => {
            let rect = Rect::new(content.x, content.y, content.width, legend_h);
            let plot = Rect::new(
                content.x,
                content.y + legend_h + LEGEND_GAP,
                content.width,
                (content.height - legend_h - LEGEND_GAP).max(0.0),
            );
            (plot, Some(rect))
        }
        (true, LegendPosition::Bottom) => {
            let rect = Rect::new(
                content.x,
                content.bottom() - legend_h,
                content.width,
                legend_h,
            );
            let plot = Rect::new(
                content.x,
                content.y,
                content.width,
                (content.height - legend_h - LEGEND_GAP).max(0.0),
            );
            (plot, Some(rect))
        }
        _ => (content, None),
    };

    let legend = legend_rect.map(|rect| {
        let mut items = Vec::with_capacity(legend.len());
        for (index, entry) in legend.iter().enumerate() {
            let (marker, label_rect) = if vertical {
                let y = rect.y + 4.0 + index as f32 * LEGEND_ROW;
                (
                    Rect::new(rect.x + 4.0, y + 4.0, 10.0, 10.0),
                    Rect::new(rect.x + 20.0, y, (rect.width - 24.0).max(0.0), LEGEND_ROW),
                )
            } else {
                let item_w = rect.width / legend.len() as f32;
                let x = rect.x + index as f32 * item_w;
                (
                    Rect::new(x + 4.0, rect.y + 4.0, 10.0, 10.0),
                    Rect::new(x + 20.0, rect.y, (item_w - 20.0).max(0.0), LEGEND_ROW),
                )
            };
            items.push(LegendSlot {
                marker,
                label_rect,
                label: entry.label.clone(),
                series: entry.series,
            });
        }
        LegendLayout {
            position: legend_position,
            rect,
            items,
        }
    });

    let x_label_rect = x_label.map(|_| Rect::new(left, (height - 17.0).max(0.0), content.width, 14.0));
    let y_label_rect = y_label.map(|_| Rect::new(2.0, top, (left - 8.0).max(0.0), 14.0));

    let colorbar = show_colorbar.then(|| {
        let bar_w = 12.0;
        let bar_h = (plot.height * 0.86).max(16.0).min(plot.height.max(0.0));
        Rect::new(
            width - right + 18.0,
            plot.y + (plot.height - bar_h) * 0.5,
            bar_w,
            bar_h,
        )
    });

    FrameLayout {
        size: [width, height],
        title: title_rect,
        plot,
        x_label: x_label_rect,
        y_label: y_label_rect,
        legend,
        colorbar,
        x_ticks: Vec::new(),
        y_ticks: Vec::new(),
        annotations: Vec::new(),
    }
}

/// Whether `(x, y)` lies inside a simple polygon (even-odd rule).
#[must_use]
pub fn point_in_polygon(x: f64, y: f64, polygon: &[[f32; 2]]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = polygon[polygon.len() - 1];
    for current in polygon {
        let (xi, yi) = (f64::from(current[0]), f64::from(current[1]));
        let (xj, yj) = (f64::from(previous[0]), f64::from(previous[1]));
        let intersects = ((yi > y) != (yj > y))
            && (x < (xj - xi) * (y - yi) / (yj - yi) + xi);
        if intersects {
            inside = !inside;
        }
        previous = *current;
    }
    inside
}

/// Builds a closed annular-sector polygon (arc from `start` to `end`, 0 = 12 o'clock, clockwise).
pub fn arc_points(
    center: [f32; 2],
    inner_radius: f32,
    outer_radius: f32,
    start: f64,
    end: f64,
) -> Vec<[f32; 2]> {
    let sweep = (end - start).abs();
    let segments = ((sweep * 24.0).ceil() as usize).clamp(2, 160);
    let mut points = Vec::with_capacity(segments * 2 + 2);
    for outer in [true, false] {
        if outer {
            for step in 0..=segments {
                let t = start + (end - start) * step as f64 / segments as f64;
                let radius = outer_radius;
                let angle = t - std::f64::consts::FRAC_PI_2;
                points.push([
                    center[0] + radius * angle.cos() as f32,
                    center[1] + radius * angle.sin() as f32,
                ]);
            }
        } else if inner_radius > 0.0 {
            for step in (0..=segments).rev() {
                let t = start + (end - start) * step as f64 / segments as f64;
                let radius = inner_radius;
                let angle = t - std::f64::consts::FRAC_PI_2;
                points.push([
                    center[0] + radius * angle.cos() as f32,
                    center[1] + radius * angle.sin() as f32,
                ]);
            }
        } else {
            points.push(center);
        }
    }
    points
}

/// Tooltip geometry and text anchored in local chart pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Tooltip {
    /// Pointer anchor.
    pub anchor: [f32; 2],
    /// Tooltip box, clamped inside the chart.
    pub rect: Rect,
    /// Tooltip text.
    pub text: String,
}

/// Builds a tooltip clamped inside a chart of `size` near `anchor`.
#[must_use]
pub fn tooltip_at(anchor: [f32; 2], text: String, size: [f32; 2]) -> Tooltip {
    let width = text.chars().count() as f32 * 6.2 + 12.0;
    let height = 20.0;
    let x = (anchor[0] + 10.0)
        .min(size[0] - width - 2.0)
        .max(2.0);
    let y = (anchor[1] - height - 8.0).max(2.0);
    Tooltip {
        anchor,
        rect: Rect::new(x, y, width, height),
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_scale_maps_and_inverts() {
        let scale = PixelScale::new(ScaleType::Linear, [0.0, 10.0], [50.0, 250.0]).unwrap();
        assert!((scale.map(5.0) - 150.0).abs() < 1e-3);
        let inverse = scale.invert(150.0).unwrap();
        assert!((inverse - 5.0).abs() < 1e-6);
        let ticks = scale.ticks(4);
        assert!(!ticks.is_empty());
        assert!(ticks.iter().all(|tick| tick.value >= 0.0 && tick.value <= 10.0));
    }

    #[test]
    fn log_scale_rejects_non_positive() {
        assert!(PixelScale::new(ScaleType::Log, [0.0, 10.0], [0.0, 100.0]).is_err());
        let scale = PixelScale::new(ScaleType::Log, [1.0, 1000.0], [0.0, 300.0]).unwrap();
        assert!((scale.map(10.0) - 100.0).abs() < 1e-2);
    }

    #[test]
    fn frame_reserves_title_legend_and_labels() {
        let entries = [LegendEntry {
            label: "alpha".into(),
            series: 0,
        }];
        let frame = layout_frame(
            FrameRequest::new(400.0, 240.0)
                .labels(Some("Title"), Some("x"), Some("y"))
                .legend(&entries, LegendPosition::Right),
        );
        assert!(frame.title.unwrap().height == TITLE_HEIGHT);
        assert!(frame.x_label.is_some());
        assert!(frame.y_label.is_some());
        assert!(frame.legend.is_some());
        assert!(frame.plot.right() <= frame.legend.as_ref().unwrap().rect.x);
        assert!(frame.plot.width > 100.0 && frame.plot.height > 100.0);
    }

    #[test]
    fn colorbar_keeps_plot_clear() {
        let frame = layout_frame(FrameRequest::new(300.0, 200.0).colorbar(true));
        assert!(frame.colorbar.is_some());
        assert!(frame.plot.right() < 300.0 - 50.0);
        assert!(frame.plot.width > 50.0);
    }

    #[test]
    fn tooltip_clamps_inside_chart() {
        let tip = tooltip_at([395.0, 5.0], "value 123".into(), [400.0, 200.0]);
        assert!(tip.rect.right() <= 400.0);
        assert!(tip.rect.y >= 2.0);
    }

    #[test]
    fn tick_formatting_is_compact() {
        assert_eq!(format_tick(0.0), "0");
        assert_eq!(format_tick(1_500.0), "1.5k");
        assert_eq!(format_tick(2.0), "2");
    }
}
