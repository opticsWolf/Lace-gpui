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
// crates/gpui-px/src/heatmap/heatmap_chart.rs
//! Pure heatmap builder and cell layout.

use super::common::{CommonOptions, impl_common_builder, tick_counts};
use crate::px::ChartError;
use crate::px::color::{ColorRange, ColorScale, Rgb};
use crate::px::layout::{
    ColorbarLayout, FrameLayout, FrameRequest, PixelScale, Rect, ScaleType, Tooltip, auto_domain,
    format_tick, layout_colorbar, layout_frame, tooltip_at, validate_range, validate_values,
};

/// A resolved heatmap ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct HeatmapModel {
    /// Row-major values, `z[row * width + col]`, row 0 at the bottom.
    pub z: Vec<f64>,
    /// Grid width (columns).
    pub grid_width: usize,
    /// Grid height (rows).
    pub grid_height: usize,
    /// X centres, one per column.
    pub x_values: Vec<f64>,
    /// Y centres, one per row.
    pub y_values: Vec<f64>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// X axis scale.
    pub x_scale: ScaleType,
    /// Y axis scale.
    pub y_scale: ScaleType,
    /// Resolved X domain.
    pub x_domain: [f64; 2],
    /// Resolved Y domain.
    pub y_domain: [f64; 2],
    /// Colour scale.
    pub color_scale: ColorScale,
    /// Resolved colour range.
    pub color_range: [f64; 2],
    /// Show the colour bar.
    pub show_colorbar: bool,
}

fn cell_edges(values: &[f64], scale: ScaleType) -> Vec<f64> {
    let count = values.len();
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        let value = values[0];
        let pad = if value == 0.0 { 1.0 } else { value.abs() * 0.05 };
        return vec![value - pad, value + pad];
    }
    if scale.requires_positive() {
        let logs: Vec<f64> = values.iter().map(|value| value.ln()).collect();
        let mut edges = Vec::with_capacity(count + 1);
        edges.push((2.0 * logs[0] - logs[1]).exp());
        for pair in logs.windows(2) {
            edges.push(f64::midpoint(pair[0], pair[1]).exp());
        }
        edges.push((2.0 * logs[count - 1] - logs[count - 2]).exp());
        edges
    } else {
        let mut edges = Vec::with_capacity(count + 1);
        edges.push(values[0] - (values[1] - values[0]) * 0.5);
        for pair in values.windows(2) {
            edges.push(f64::midpoint(pair[0], pair[1]));
        }
        edges.push(values[count - 1] + (values[count - 1] - values[count - 2]) * 0.5);
        edges
    }
}

impl HeatmapModel {
    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<HeatmapLayout, ChartError> {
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
        let x = PixelScale::new(self.x_scale, self.x_domain, [plot.x, plot.right()])?;
        let y = PixelScale::new(self.y_scale, self.y_domain, [plot.bottom(), plot.y])?;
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
        let x_edges = cell_edges(&self.x_values, self.x_scale);
        let y_edges = cell_edges(&self.y_values, self.y_scale);
        let x_pixels: Vec<f32> = x_edges.iter().map(|value| x.map(*value)).collect();
        let y_pixels: Vec<f32> = y_edges.iter().map(|value| y.map(*value)).collect();
        let [color_min, color_max] = self.color_range;
        let span = (color_max - color_min).max(f64::MIN_POSITIVE);
        let mut cells = Vec::with_capacity(self.z.len());
        for row in 0..self.grid_height {
            for col in 0..self.grid_width {
                let value = self.z[row * self.grid_width + col];
                let t = ((value - color_min) / span).clamp(0.0, 1.0);
                let x0 = x_pixels[col];
                let x1 = x_pixels[col + 1];
                let y0 = y_pixels[row];
                let y1 = y_pixels[row + 1];
                let Some(rect) = Rect::new(
                    x0.min(x1),
                    y0.min(y1),
                    (x1 - x0).abs(),
                    (y1 - y0).abs(),
                )
                .intersect(plot)
                else {
                    continue;
                };
                cells.push(HeatmapCell {
                    rect,
                    row,
                    col,
                    x_value: self.x_values[col],
                    y_value: self.y_values[row],
                    value,
                    color: self.color_scale.map(t),
                });
            }
        }
        let colorbar = frame.colorbar.map(|bar| {
            layout_colorbar(
                bar,
                &self.color_scale,
                self.color_range,
                4,
                32,
            )
        });
        Ok(HeatmapLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            cells,
            colorbar,
        })
    }
}

/// One heatmap cell in local pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct HeatmapCell {
    /// Pixel rectangle.
    pub rect: Rect,
    /// Row index (0 = bottom).
    pub row: usize,
    /// Column index.
    pub col: usize,
    /// X centre value.
    pub x_value: f64,
    /// Y centre value.
    pub y_value: f64,
    /// Scalar value.
    pub value: f64,
    /// Mapped colour.
    pub color: Rgb,
}

/// Pure layout of a heatmap.
#[derive(Clone, Debug)]
pub struct HeatmapLayout {
    /// Shared frame, ticks and title.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Cells in row-major order.
    pub cells: Vec<HeatmapCell>,
    /// Optional colour bar.
    pub colorbar: Option<ColorbarLayout>,
}

impl HeatmapLayout {
    /// Hover tooltip for the cell under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        let cell = self
            .cells
            .iter()
            .find(|cell| cell.rect.contains(x, y))?;
        Some(tooltip_at(
            [x, y],
            format!(
                "x={} y={}: {}",
                format_tick(cell.x_value),
                format_tick(cell.y_value),
                format_tick(cell.value)
            ),
            self.frame.size,
        ))
    }
}

/// Fluent builder for a heatmap.
pub struct HeatmapChart {
    z: Vec<f64>,
    grid_width: usize,
    grid_height: usize,
    x_values: Option<Vec<f64>>,
    y_values: Option<Vec<f64>>,
    pub(crate) options: CommonOptions,
    x_scale: ScaleType,
    y_scale: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    color_scale: ColorScale,
    color_range: ColorRange,
    show_colorbar: bool,
}

impl HeatmapChart {
    /// Sets explicit X centres (one per column).
    pub fn x(mut self, values: &[f64]) -> Self {
        self.x_values = Some(values.to_vec());
        self
    }

    /// Sets explicit Y centres (one per row, row 0 at the bottom).
    pub fn y(mut self, values: &[f64]) -> Self {
        self.y_values = Some(values.to_vec());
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

    /// Sets the colour scale.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Sets the colour display range.
    pub fn color_range(mut self, range: ColorRange) -> Self {
        self.color_range = range;
        self
    }

    /// Shows or hides the colour bar.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Validates the grid and resolves domains and cell layout inputs.
    pub fn resolve(&self) -> Result<HeatmapModel, ChartError> {
        if self.grid_width == 0 || self.grid_height == 0 {
            return Err(ChartError::invalid(
                "grid",
                "grid width and height must be at least 1",
            ));
        }
        let expected = self.grid_width * self.grid_height;
        if self.z.len() != expected {
            return Err(ChartError::LengthMismatch {
                x_field: "grid",
                y_field: "z",
                x_len: expected,
                y_len: self.z.len(),
            });
        }
        validate_values(&self.z, ScaleType::Linear, "z")?;
        let x_values = match &self.x_values {
            Some(values) => {
                if values.len() != self.grid_width {
                    return Err(ChartError::LengthMismatch {
                        x_field: "x",
                        y_field: "grid_width",
                        x_len: values.len(),
                        y_len: self.grid_width,
                    });
                }
                values.clone()
            }
            None => (0..self.grid_width).map(|index| index as f64).collect(),
        };
        let y_values = match &self.y_values {
            Some(values) => {
                if values.len() != self.grid_height {
                    return Err(ChartError::LengthMismatch {
                        x_field: "y",
                        y_field: "grid_height",
                        x_len: values.len(),
                        y_len: self.grid_height,
                    });
                }
                values.clone()
            }
            None => (0..self.grid_height).map(|index| index as f64).collect(),
        };
        for (values, field) in [(&x_values, "x"), (&y_values, "y")] {
            if values.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid(field, "values must be finite"));
            }
            if values.windows(2).any(|pair| pair[1] <= pair[0]) {
                return Err(ChartError::invalid(
                    field,
                    "values must be strictly monotonically increasing",
                ));
            }
        }
        validate_values(&x_values, self.x_scale, "x")?;
        validate_values(&y_values, self.y_scale, "y")?;
        let x_domain = match self.x_range {
            Some(range) => {
                validate_range(range, self.x_scale, "x_range")?;
                range
            }
            None => auto_domain(self.x_scale, x_values.iter().copied(), 0.0),
        };
        let y_domain = match self.y_range {
            Some(range) => {
                validate_range(range, self.y_scale, "y_range")?;
                range
            }
            None => auto_domain(self.y_scale, y_values.iter().copied(), 0.0),
        };
        let (z_min, z_max) = self
            .z
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), value| {
                (lo.min(*value), hi.max(*value))
            });
        let color_range = self.color_range.resolve(z_min, z_max)?;
        Ok(HeatmapModel {
            z: self.z.clone(),
            grid_width: self.grid_width,
            grid_height: self.grid_height,
            x_values,
            y_values,
            options: self.options.clone(),
            x_scale: self.x_scale,
            y_scale: self.y_scale,
            x_domain,
            y_domain,
            color_scale: self.color_scale.clone(),
            color_range,
            show_colorbar: self.show_colorbar,
        })
    }

    /// Resolves and lays the heatmap out for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<HeatmapLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(HeatmapChart);

/// Creates a heatmap builder from row-major `z` data.
///
/// `z[row * grid_width + col]`, with row 0 at the bottom.
pub fn heatmap(z: &[f64], grid_width: usize, grid_height: usize) -> HeatmapChart {
    HeatmapChart {
        z: z.to_vec(),
        grid_width,
        grid_height,
        x_values: None,
        y_values: None,
        options: CommonOptions::default(),
        x_scale: ScaleType::Linear,
        y_scale: ScaleType::Linear,
        x_range: None,
        y_range: None,
        color_scale: ColorScale::default(),
        color_range: ColorRange::Auto,
        show_colorbar: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn z() -> Vec<f64> {
        vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0]
    }

    #[test]
    fn heatmap_layout_creates_cells_and_colors() {
        let layout = heatmap(&z(), 3, 2)
            .title("Field")
            .color_scale(ColorScale::Viridis)
            .show_colorbar(true)
            .layout(400.0, 240.0)
            .unwrap();
        assert_eq!(layout.cells.len(), 6);
        let plot = layout.frame.plot;
        for cell in &layout.cells {
            assert!(cell.rect.x >= plot.x - 0.01);
            assert!(cell.rect.right() <= plot.right() + 0.01);
            assert!(cell.rect.y >= plot.y - 0.01);
            assert!(cell.rect.bottom() <= plot.bottom() + 0.01);
        }
        assert!(layout.colorbar.is_some());
        assert!(!layout.frame.x_ticks.is_empty());
        let low = layout.cells[0].color;
        let high = layout.cells[5].color;
        assert_ne!(low, high);
        let cell = &layout.cells[2];
        let center = cell.rect.center();
        let tip = layout.tooltip_at(center[0], center[1]).unwrap();
        assert!(tip.text.contains("2"));
        // Row 0 is at the bottom.
        assert!(layout.cells[0].rect.y > layout.cells[3].rect.y);
    }

    #[test]
    fn heatmap_supports_log_axes_and_explicit_coordinates() {
        let values = [1.0, 2.0, 3.0, 4.0];
        let layout = heatmap(&values, 2, 2)
            .x(&[1.0, 10.0])
            .y(&[1.0, 100.0])
            .x_scale(ScaleType::Log)
            .y_scale(ScaleType::Log)
            .layout(320.0, 220.0)
            .unwrap();
        assert_eq!(layout.cells.len(), 4);
        assert!(layout.cells[0].rect.x < layout.cells[1].rect.x);
    }

    #[test]
    fn heatmap_validation_rejects_bad_grid_and_axes() {
        assert!(heatmap(&z(), 2, 2).resolve().is_err());
        assert!(heatmap(&z(), 3, 2).x(&[1.0, 2.0]).resolve().is_err());
        assert!(heatmap(&z(), 3, 2).x(&[1.0, 1.0, 2.0]).resolve().is_err());
        assert!(heatmap(&z(), 3, 2).x_scale(ScaleType::Log).x(&[1.0, 2.0, 3.0]).y_scale(ScaleType::Log).y(&[1.0, 2.0]).resolve().is_ok());
        assert!(heatmap(&z(), 3, 2).x_scale(ScaleType::Log).resolve().is_err());
    }
}
