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
// crates/gpui-px/src/contour/contour_chart.rs and
// crates/gpui-px/src/isoline/isoline_chart.rs
//! Pure filled contour and isoline builders and layouts.
//!
//! Contour geometry comes from the vendored `d3::contour` marching-squares
//! implementation; this module only validates axes, maps output rings to
//! pixels and resolves colours/tooltips.

use super::common::{CommonOptions, impl_common_builder, tick_counts};
use crate::d3::contour::ContourGenerator;
use crate::px::ChartError;
use crate::px::color::{ColorRange, ColorScale, Rgb};
use crate::px::layout::{
    ColorbarLayout, FrameLayout, FrameRequest, PixelScale, ScaleType, Tooltip, auto_domain,
    format_tick, layout_colorbar, layout_frame, tooltip_at, validate_range, validate_values,
};

#[derive(Clone, Debug)]
struct ResolvedGrid {
    x_values: Vec<f64>,
    y_values: Vec<f64>,
    x_domain: [f64; 2],
    y_domain: [f64; 2],
    z_min: f64,
    z_max: f64,
}

struct GridRequest<'a> {
    z: &'a [f64],
    grid_width: usize,
    grid_height: usize,
    x_values: Option<&'a [f64]>,
    y_values: Option<&'a [f64]>,
    x_scale: ScaleType,
    y_scale: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
}

fn resolve_grid(request: GridRequest<'_>) -> Result<ResolvedGrid, ChartError> {
    let GridRequest {
        z,
        grid_width,
        grid_height,
        x_values,
        y_values,
        x_scale,
        y_scale,
        x_range,
        y_range,
    } = request;
    if grid_width == 0 || grid_height == 0 {
        return Err(ChartError::invalid(
            "grid",
            "grid width and height must be at least 1",
        ));
    }
    let expected = grid_width * grid_height;
    if z.len() != expected {
        return Err(ChartError::LengthMismatch {
            x_field: "grid",
            y_field: "z",
            x_len: expected,
            y_len: z.len(),
        });
    }
    validate_values(z, ScaleType::Linear, "z")?;
    let xs = match x_values {
        Some(values) => {
            if values.len() != grid_width {
                return Err(ChartError::LengthMismatch {
                    x_field: "x",
                    y_field: "grid_width",
                    x_len: values.len(),
                    y_len: grid_width,
                });
            }
            values.to_vec()
        }
        None => (0..grid_width).map(|index| index as f64).collect(),
    };
    let ys = match y_values {
        Some(values) => {
            if values.len() != grid_height {
                return Err(ChartError::LengthMismatch {
                    x_field: "y",
                    y_field: "grid_height",
                    x_len: values.len(),
                    y_len: grid_height,
                });
            }
            values.to_vec()
        }
        None => (0..grid_height).map(|index| index as f64).collect(),
    };
    for (values, field) in [(&xs, "x"), (&ys, "y")] {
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
    validate_values(&xs, x_scale, "x")?;
    validate_values(&ys, y_scale, "y")?;
    let x_domain = match x_range {
        Some(range) => {
            validate_range(range, x_scale, "x_range")?;
            range
        }
        None => auto_domain(x_scale, xs.iter().copied(), 0.0),
    };
    let y_domain = match y_range {
        Some(range) => {
            validate_range(range, y_scale, "y_range")?;
            range
        }
        None => auto_domain(y_scale, ys.iter().copied(), 0.0),
    };
    let z_min = z.iter().copied().fold(f64::INFINITY, f64::min);
    let z_max = z.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Ok(ResolvedGrid {
        x_values: xs,
        y_values: ys,
        x_domain,
        y_domain,
        z_min,
        z_max,
    })
}

fn default_thresholds(min: f64, max: f64) -> Vec<f64> {
    if (max - min).abs() <= f64::EPSILON {
        return vec![min - 0.5, max + 0.5];
    }
    (0..=10)
        .map(|index| min + (max - min) * f64::from(index) / 10.0)
        .collect()
}

fn map_rings(
    rings: &[crate::d3::contour::ContourRing],
    x: &PixelScale,
    y: &PixelScale,
) -> Vec<Vec<[f32; 2]>> {
    rings
        .iter()
        .map(|ring| {
            ring.points
                .iter()
                .map(|point| [x.map(point.x), y.map(point.y)])
                .collect()
        })
        .collect()
}

fn point_in_ring(x: f64, y: f64, ring: &[[f32; 2]]) -> bool {
    let mut inside = false;
    if ring.len() < 3 {
        return false;
    }
    let mut previous = ring[ring.len() - 1];
    for current in ring {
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

/// A resolved filled contour chart.
#[derive(Clone, Debug)]
pub struct ContourModel {
    z: Vec<f64>,
    grid_width: usize,
    grid_height: usize,
    pub options: CommonOptions,
    x_scale: ScaleType,
    y_scale: ScaleType,
    thresholds: Option<Vec<f64>>,
    color_scale: ColorScale,
    color_range: ColorRange,
    show_colorbar: bool,
    upsample_factor: usize,
    resolved: ResolvedGrid,
}

impl ContourModel {
    /// Returns a clone with overridden viewport domains (used by interaction).
    #[must_use]
    pub fn with_viewport(&self, x_domain: [f64; 2], y_domain: [f64; 2]) -> Self {
        let mut model = self.clone();
        model.resolved.x_domain = x_domain;
        model.resolved.y_domain = y_domain;
        model
    }

    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<ContourLayout, ChartError> {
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
        let x = PixelScale::new(self.x_scale, self.resolved.x_domain, [plot.x, plot.right()])?;
        let y = PixelScale::new(self.y_scale, self.resolved.y_domain, [plot.bottom(), plot.y])?;
        let (xt, yt) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.x_ticks = x.ticks(xt);
        frame.y_ticks = y.ticks(yt);
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        crate::px::annotations::apply_annotations(&mut frame, &self.options.annotations, &x, &y);
        let thresholds = self
            .thresholds
            .clone()
            .unwrap_or_else(|| default_thresholds(self.resolved.z_min, self.resolved.z_max));
        let generator = ContourGenerator::new(self.grid_width, self.grid_height)
            .x_values(self.resolved.x_values.clone())
            .y_values(self.resolved.y_values.clone())
            .upsample_factor(self.upsample_factor)
            .x_log_interpolation(self.x_scale.requires_positive())
            .y_log_interpolation(self.y_scale.requires_positive());
        let bands = generator.contour_bands(&self.z, &thresholds);
        let color_range = self
            .color_range
            .resolve(self.resolved.z_min, self.resolved.z_max)?;
        let span = (color_range[1] - color_range[0]).max(f64::MIN_POSITIVE);
        let bands_layout = bands
            .into_iter()
            .map(|band| {
                let t = ((band.mid_value() - color_range[0]) / span).clamp(0.0, 1.0);
                ContourBandLayout {
                    lower: band.lower,
                    upper: band.upper,
                    color: self.color_scale.map(t),
                    rings: map_rings(&band.polygons, &x, &y),
                }
            })
            .collect();
        let colorbar = frame.colorbar.map(|bar| {
            layout_colorbar(bar, &self.color_scale, color_range, 4, 32)
        });
        Ok(ContourLayout {
            frame,
            x_domain: self.resolved.x_domain,
            y_domain: self.resolved.y_domain,
            bands: bands_layout,
            colorbar,
        })
    }
}

/// One filled contour band in local pixels.
#[derive(Clone, Debug)]
pub struct ContourBandLayout {
    /// Lower threshold.
    pub lower: f64,
    /// Upper threshold.
    pub upper: f64,
    /// Band colour.
    pub color: Rgb,
    /// Rings (outer boundaries and holes).
    pub rings: Vec<Vec<[f32; 2]>>,
}

/// Pure layout of a filled contour chart.
#[derive(Clone, Debug)]
pub struct ContourLayout {
    /// Shared frame, ticks and colorbar reservation.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Filled bands in threshold order.
    pub bands: Vec<ContourBandLayout>,
    /// Optional colour bar.
    pub colorbar: Option<ColorbarLayout>,
}

impl ContourLayout {
    /// Hover tooltip naming the contour band under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        if !self.frame.plot.contains(x, y) {
            return None;
        }
        let fx = f64::from(x);
        let fy = f64::from(y);
        for band in self.bands.iter().rev() {
            if band
                .rings
                .iter()
                .any(|ring| point_in_ring(fx, fy, ring))
            {
                return Some(tooltip_at(
                    [x, y],
                    format!("[{}, {})", format_tick(band.lower), format_tick(band.upper)),
                    self.frame.size,
                ));
            }
        }
        None
    }
}

/// Fluent builder for a filled contour chart.
pub struct ContourChart {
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
    thresholds: Option<Vec<f64>>,
    color_scale: ColorScale,
    color_range: ColorRange,
    show_colorbar: bool,
    upsample_factor: usize,
}

impl ContourChart {
    /// Explicit X grid coordinates.
    pub fn x(mut self, values: &[f64]) -> Self {
        self.x_values = Some(values.to_vec());
        self
    }

    /// Explicit Y grid coordinates.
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

    /// Sets explicit band thresholds (ascending).
    pub fn thresholds(mut self, thresholds: Vec<f64>) -> Self {
        self.thresholds = Some(thresholds);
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

    /// Upsamples the z grid before marching squares.
    pub fn contour_upsample_factor(mut self, factor: usize) -> Self {
        self.upsample_factor = factor.max(1);
        self
    }

    /// Validates the grid and resolves axes and thresholds.
    pub fn resolve(&self) -> Result<ContourModel, ChartError> {
        let resolved = resolve_grid(GridRequest {
            z: &self.z,
            grid_width: self.grid_width,
            grid_height: self.grid_height,
            x_values: self.x_values.as_deref(),
            y_values: self.y_values.as_deref(),
            x_scale: self.x_scale,
            y_scale: self.y_scale,
            x_range: self.x_range,
            y_range: self.y_range,
        })?;
        if let Some(thresholds) = &self.thresholds {
            if thresholds.len() < 2 {
                return Err(ChartError::invalid(
                    "thresholds",
                    "at least two thresholds are required",
                ));
            }
            if thresholds.iter().any(|value| !value.is_finite())
                || thresholds.windows(2).any(|pair| pair[1] < pair[0])
            {
                return Err(ChartError::invalid(
                    "thresholds",
                    "thresholds must be finite and ascending",
                ));
            }
        }
        Ok(ContourModel {
            z: self.z.clone(),
            grid_width: self.grid_width,
            grid_height: self.grid_height,
            options: self.options.clone(),
            x_scale: self.x_scale,
            y_scale: self.y_scale,
            thresholds: self.thresholds.clone(),
            color_scale: self.color_scale.clone(),
            color_range: self.color_range,
            show_colorbar: self.show_colorbar,
            upsample_factor: self.upsample_factor,
            resolved,
        })
    }

    /// Resolves and lays the contour chart out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<ContourLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(ContourChart);

/// Creates a filled contour chart builder from row-major grid values.
pub fn contour(z: &[f64], grid_width: usize, grid_height: usize) -> ContourChart {
    ContourChart {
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
        thresholds: None,
        color_scale: ColorScale::default(),
        color_range: ColorRange::Auto,
        show_colorbar: false,
        upsample_factor: 1,
    }
}

/// A resolved isoline chart.
#[derive(Clone, Debug)]
pub struct IsolineModel {
    z: Vec<f64>,
    grid_width: usize,
    grid_height: usize,
    pub options: CommonOptions,
    x_scale: ScaleType,
    y_scale: ScaleType,
    levels: Option<Vec<f64>>,
    color_scale: ColorScale,
    show_colorbar: bool,
    upsample_factor: usize,
    stroke_width: f32,
    resolved: ResolvedGrid,
}

impl IsolineModel {
    /// Returns a clone with overridden viewport domains (used by interaction).
    #[must_use]
    pub fn with_viewport(&self, x_domain: [f64; 2], y_domain: [f64; 2]) -> Self {
        let mut model = self.clone();
        model.resolved.x_domain = x_domain;
        model.resolved.y_domain = y_domain;
        model
    }

    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<IsolineLayout, ChartError> {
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
        let x = PixelScale::new(self.x_scale, self.resolved.x_domain, [plot.x, plot.right()])?;
        let y = PixelScale::new(self.y_scale, self.resolved.y_domain, [plot.bottom(), plot.y])?;
        let (xt, yt) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.x_ticks = x.ticks(xt);
        frame.y_ticks = y.ticks(yt);
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        crate::px::annotations::apply_annotations(&mut frame, &self.options.annotations, &x, &y);
        let levels = self
            .levels
            .clone()
            .unwrap_or_else(|| default_thresholds(self.resolved.z_min, self.resolved.z_max));
        let generator = ContourGenerator::new(self.grid_width, self.grid_height)
            .x_values(self.resolved.x_values.clone())
            .y_values(self.resolved.y_values.clone())
            .upsample_factor(self.upsample_factor)
            .x_log_interpolation(self.x_scale.requires_positive())
            .y_log_interpolation(self.y_scale.requires_positive());
        let contours = generator.contours(&self.z, &levels);
        let color_range = ColorRange::Auto.resolve(self.resolved.z_min, self.resolved.z_max)?;
        let span = (color_range[1] - color_range[0]).max(f64::MIN_POSITIVE);
        let paths = contours
            .into_iter()
            .map(|contour| {
                let t = ((contour.value - color_range[0]) / span).clamp(0.0, 1.0);
                IsolinePathLayout {
                    value: contour.value,
                    color: self.options.color,
                    rgb: self.color_scale.map(t),
                    rings: map_rings(&contour.coordinates, &x, &y),
                }
            })
            .collect();
        let colorbar = frame.colorbar.map(|bar| {
            layout_colorbar(bar, &self.color_scale, color_range, 4, 32)
        });
        Ok(IsolineLayout {
            frame,
            x_domain: self.resolved.x_domain,
            y_domain: self.resolved.y_domain,
            paths,
            colorbar,
            stroke_width: self.stroke_width,
        })
    }
}

/// One isoline level in local pixels.
#[derive(Clone, Debug)]
pub struct IsolinePathLayout {
    /// Level value.
    pub value: f64,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Mapped colour when no explicit override is set.
    pub rgb: Rgb,
    /// Polylines for this level.
    pub rings: Vec<Vec<[f32; 2]>>,
}

/// Pure layout of an isoline chart.
#[derive(Clone, Debug)]
pub struct IsolineLayout {
    /// Shared frame, ticks and colorbar reservation.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Isoline paths.
    pub paths: Vec<IsolinePathLayout>,
    /// Optional colour bar.
    pub colorbar: Option<ColorbarLayout>,
    /// Stroke width in pixels.
    pub stroke_width: f32,
}

impl IsolineLayout {
    /// Hover tooltip naming the nearest isoline level.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32, max_distance: f32) -> Option<Tooltip> {
        let mut best: Option<(f32, f64)> = None;
        for path in &self.paths {
            for ring in &path.rings {
                for point in ring {
                    let distance = (point[0] - x).hypot(point[1] - y);
                    if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                        best = Some((distance, path.value));
                    }
                }
            }
        }
        let (distance, value) = best?;
        if distance > max_distance {
            return None;
        }
        Some(tooltip_at(
            [x, y],
            format!("level {}", format_tick(value)),
            self.frame.size,
        ))
    }
}

/// Fluent builder for an isoline chart.
pub struct IsolineChart {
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
    levels: Option<Vec<f64>>,
    color_scale: ColorScale,
    show_colorbar: bool,
    upsample_factor: usize,
    stroke_width: f32,
}

impl IsolineChart {
    /// Explicit X grid coordinates.
    pub fn x(mut self, values: &[f64]) -> Self {
        self.x_values = Some(values.to_vec());
        self
    }

    /// Explicit Y grid coordinates.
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

    /// Sets explicit isoline levels.
    pub fn levels(mut self, levels: Vec<f64>) -> Self {
        self.levels = Some(levels);
        self
    }

    /// Sets the colour scale used across levels.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Shows or hides the colour bar.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Upsamples the z grid before marching squares.
    pub fn contour_upsample_factor(mut self, factor: usize) -> Self {
        self.upsample_factor = factor.max(1);
        self
    }

    /// Sets the line stroke width in pixels.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width.max(0.0);
        self
    }

    /// Validates the grid and resolves axes and levels.
    pub fn resolve(&self) -> Result<IsolineModel, ChartError> {
        let resolved = resolve_grid(GridRequest {
            z: &self.z,
            grid_width: self.grid_width,
            grid_height: self.grid_height,
            x_values: self.x_values.as_deref(),
            y_values: self.y_values.as_deref(),
            x_scale: self.x_scale,
            y_scale: self.y_scale,
            x_range: self.x_range,
            y_range: self.y_range,
        })?;
        if let Some(levels) = &self.levels {
            if levels.is_empty() {
                return Err(ChartError::invalid(
                    "levels",
                    "at least one level is required",
                ));
            }
            if levels.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid("levels", "levels must be finite"));
            }
        }
        Ok(IsolineModel {
            z: self.z.clone(),
            grid_width: self.grid_width,
            grid_height: self.grid_height,
            options: self.options.clone(),
            x_scale: self.x_scale,
            y_scale: self.y_scale,
            levels: self.levels.clone(),
            color_scale: self.color_scale.clone(),
            show_colorbar: self.show_colorbar,
            upsample_factor: self.upsample_factor,
            stroke_width: self.stroke_width,
            resolved,
        })
    }

    /// Resolves and lays the isoline chart out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<IsolineLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(IsolineChart);

/// Creates an isoline chart builder from row-major grid values.
pub fn isoline(z: &[f64], grid_width: usize, grid_height: usize) -> IsolineChart {
    IsolineChart {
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
        levels: None,
        color_scale: ColorScale::default(),
        show_colorbar: false,
        upsample_factor: 1,
        stroke_width: 1.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(w: usize, h: usize) -> Vec<f64> {
        (0..w * h)
            .map(|index| {
                let x = (index % w) as f64;
                let y = (index / w) as f64;
                (-((x - 6.0).powi(2) + (y - 5.0).powi(2)) / 8.0).exp()
            })
            .collect()
    }

    #[test]
    fn contour_reuses_marching_squares_bands() {
        let z = field(12, 10);
        let layout = contour(&z, 12, 10)
            .title("Contours")
            .color_scale(ColorScale::Viridis)
            .show_colorbar(true)
            .thresholds(vec![0.05, 0.2, 0.45, 0.7, 0.9])
            .layout(360.0, 240.0)
            .unwrap();
        assert_eq!(layout.bands.len(), 4);
        assert!(layout.bands.iter().any(|band| !band.rings.is_empty()));
        assert!(layout.colorbar.is_some());
        assert!(!layout.frame.x_ticks.is_empty());
        let band = layout
            .bands
            .iter()
            .find(|band| !band.rings.is_empty())
            .unwrap();
        let center = band.rings[0][0];
        assert!(layout.tooltip_at(center[0], center[1]).is_some());
    }

    #[test]
    fn isoline_produces_level_paths_and_validation() {
        let z = field(12, 10);
        let layout = isoline(&z, 12, 10)
            .levels(vec![0.2, 0.5, 0.8])
            .title("Isolines")
            .layout(360.0, 240.0)
            .unwrap();
        assert_eq!(layout.paths.len(), 3);
        assert!(layout.paths.iter().any(|path| !path.rings.is_empty()));
        let path = layout.paths.iter().find(|p| !p.rings.is_empty()).unwrap();
        let point = path.rings[0][0];
        assert!(layout.tooltip_at(point[0], point[1], 20.0).is_some());
        assert!(contour(&z, 3, 3).resolve().is_err());
        assert!(isoline(&z, 12, 10).levels(vec![]).resolve().is_err());
    }
}
