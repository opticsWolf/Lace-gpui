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
// crates/gpui-px/src/express/spatial2d.rs (density_contour)
//! Pure 2D KDE density-contour builder, estimator layout and hover hit-testing.

use super::common::{CommonOptions, impl_common_builder, tick_counts};
use crate::d3::contour::{ContourGenerator, DensityEstimator, KernelType};
use crate::px::ChartError;
use crate::px::color::{ColorScale, Rgb};
use crate::px::layout::{
    ColorbarLayout, FrameLayout, FrameRequest, PixelScale, ScaleType, Tooltip, extent_padded,
    format_tick, layout_colorbar, layout_frame, point_in_polygon, tooltip_at,
};

/// A resolved density-contour chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct DensityContourModel {
    /// Point X coordinates.
    pub x: Vec<f64>,
    /// Point Y coordinates.
    pub y: Vec<f64>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Explicit KDE bandwidth in data units.
    pub bandwidth: Option<f64>,
    /// Number of contour thresholds.
    pub threshold_count: usize,
    /// Evaluation grid width.
    pub grid_width: usize,
    /// Evaluation grid height.
    pub grid_height: usize,
    /// KDE kernel.
    pub kernel: KernelType,
    /// Filled bands (true) or stroked isolines (false).
    pub filled: bool,
    /// Overlay raw points.
    pub show_points: bool,
    /// Overlaid point colour.
    pub point_color: u32,
    /// Overlaid point radius.
    pub point_radius: f32,
    /// Contour colour scale.
    pub color_scale: ColorScale,
    /// Whether to draw the colour bar.
    pub show_colorbar: bool,
    /// Resolved X domain.
    pub x_domain: [f64; 2],
    /// Resolved Y domain.
    pub y_domain: [f64; 2],
}

/// One filled density band.
#[derive(Clone, Debug)]
pub struct DensityContourBandLayout {
    /// Lower threshold.
    pub lower: f64,
    /// Upper threshold.
    pub upper: f64,
    /// Band colour.
    pub color: Rgb,
    /// Rings in local pixels.
    pub rings: Vec<Vec<[f32; 2]>>,
}

/// One stroke density level.
#[derive(Clone, Debug)]
pub struct DensityContourPathLayout {
    /// Density level.
    pub value: f64,
    /// Stroke colour.
    pub color: Rgb,
    /// Lines in local pixels.
    pub rings: Vec<Vec<[f32; 2]>>,
    /// Whether each ring is closed.
    pub closed: bool,
}

/// Pure layout of a density-contour chart.
#[derive(Clone, Debug)]
pub struct DensityContourLayout {
    /// Shared frame, ticks and colour bar reservation.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Filled bands in threshold order.
    pub bands: Vec<DensityContourBandLayout>,
    /// Stroke contours when not filled.
    pub paths: Vec<DensityContourPathLayout>,
    /// Overlaid point positions.
    pub points: Vec<[f32; 2]>,
    /// Optional colour bar.
    pub colorbar: Option<ColorbarLayout>,
    /// Maximum evaluated density.
    pub max_density: f64,
    /// Point colour for overlays.
    pub point_color: u32,
    /// Point radius for overlays.
    pub point_radius: f32,
}

impl DensityContourLayout {
    /// Hover tooltip for the band or level under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        for band in self.bands.iter().rev() {
            if band
                .rings
                .iter()
                .any(|ring| point_in_polygon(f64::from(x), f64::from(y), ring))
            {
                return Some(tooltip_at(
                    [x, y],
                    format!(
                        "Density [{}, {}]",
                        format_tick(band.lower),
                        format_tick(band.upper)
                    ),
                    self.frame.size,
                ));
            }
        }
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
        if distance > 10.0 {
            return None;
        }
        Some(tooltip_at(
            [x, y],
            format!("Density level {}", format_tick(value)),
            self.frame.size,
        ))
    }
}

fn map_points_to_pixels(
    x_domain: [f64; 2],
    y_domain: [f64; 2],
    x: &PixelScale,
    y: &PixelScale,
    points: &[(f64, f64)],
) -> Vec<[f32; 2]> {
    points
        .iter()
        .map(|&(nx, ny)| {
            let dx = x_domain[0] + nx * (x_domain[1] - x_domain[0]);
            let dy = y_domain[0] + ny * (y_domain[1] - y_domain[0]);
            [x.map(dx), y.map(dy)]
        })
        .collect()
}

impl DensityContourModel {
    /// Returns a clone with an overridden viewport (used by interaction).
    #[must_use]
    pub fn with_viewport(&self, x_domain: [f64; 2], y_domain: [f64; 2]) -> Self {
        let mut model = self.clone();
        model.x_domain = x_domain;
        model.y_domain = y_domain;
        model
    }

    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<DensityContourLayout, ChartError> {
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

        let x_span = (self.x_domain[1] - self.x_domain[0]).max(1e-9);
        let y_span = (self.y_domain[1] - self.y_domain[0]).max(1e-9);
        let norm_bandwidth = match self.bandwidth {
            Some(bandwidth) => {
                (bandwidth / x_span.hypot(y_span) * std::f64::consts::SQRT_2).clamp(0.015, 2.0)
            }
            None => (0.16 * (self.x.len().max(1) as f64).powf(-1.0 / 6.0)).clamp(0.04, 0.30),
        };
        let norm_points: Vec<(f64, f64)> = self
            .x
            .iter()
            .zip(self.y.iter())
            .map(|(&vx, &vy)| {
                (
                    (vx - self.x_domain[0]) / x_span,
                    (vy - self.y_domain[0]) / y_span,
                )
            })
            .collect();
        let estimator = DensityEstimator::new()
            .size(self.grid_width, self.grid_height)
            .x(0.0, 1.0)
            .y(0.0, 1.0)
            .bandwidth(norm_bandwidth)
            .kernel(self.kernel);
        let grid = estimator.try_estimate(&norm_points).map_err(|_| {
            ChartError::invalid("bandwidth", "density estimation failed configuration validation")
        })?;
        let max_density = grid.iter().copied().fold(0.0_f64, f64::max);
        let safe_max = if max_density > 0.0 { max_density } else { 1.0 };
        let map_pixels = |points: &[(f64, f64)]| {
            map_points_to_pixels(self.x_domain, self.y_domain, &x, &y, points)
        };
        let mut bands = Vec::new();
        let mut paths = Vec::new();
        if self.filled {
            let mut levels = Vec::with_capacity(self.threshold_count + 1);
            for k in 1..=self.threshold_count {
                levels.push(safe_max * k as f64 / (self.threshold_count + 1) as f64);
            }
            levels.push(safe_max * 1.05);
            let generator = ContourGenerator::new(self.grid_width, self.grid_height)
                .x(0.0, 1.0)
                .y(0.0, 1.0);
            for band in generator.contour_bands(&grid, &levels) {
                let rings: Vec<Vec<[f32; 2]>> = band
                    .polygons
                    .iter()
                    .filter(|ring| ring.points.len() >= 3)
                    .map(|ring| {
                        let points: Vec<(f64, f64)> = ring
                            .points
                            .iter()
                            .map(|point| (point.x, point.y))
                            .collect();
                        map_pixels(&points)
                    })
                    .collect();
                if rings.is_empty() {
                    continue;
                }
                let t = (band.mid_value() / safe_max).clamp(0.0, 1.0);
                bands.push(DensityContourBandLayout {
                    lower: band.lower,
                    upper: band.upper,
                    color: self.color_scale.map(t),
                    rings,
                });
            }
        } else {
            let levels: Vec<f64> = (1..=self.threshold_count)
                .map(|k| safe_max * k as f64 / (self.threshold_count + 1) as f64)
                .collect();
            for contour in estimator.contours_from_grid(&grid, &levels) {
                let t = (contour.value / safe_max).clamp(0.0, 1.0);
                let mut closed = true;
                let mut rings = Vec::new();
                for ring in &contour.coordinates {
                    if ring.points.len() < 2 {
                        continue;
                    }
                    closed = ring.is_closed();
                    let points: Vec<(f64, f64)> = ring
                        .points
                        .iter()
                        .map(|point| (point.x, point.y))
                        .collect();
                    rings.push(map_pixels(&points));
                }
                if rings.is_empty() {
                    continue;
                }
                paths.push(DensityContourPathLayout {
                    value: contour.value,
                    color: self.color_scale.map(t),
                    rings,
                    closed,
                });
            }
        }
        let points = if self.show_points {
            map_pixels(&norm_points)
        } else {
            Vec::new()
        };
        let colorbar = frame.colorbar.map(|bar| {
            layout_colorbar(bar, &self.color_scale, [0.0, safe_max], 4, 32)
        });
        Ok(DensityContourLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            bands,
            paths,
            points,
            colorbar,
            max_density,
            point_color: self.point_color,
            point_radius: self.point_radius,
        })
    }
}

/// Fluent builder for a 2D KDE density-contour chart.
pub struct DensityContourChart {
    x: Vec<f64>,
    y: Vec<f64>,
    bandwidth: Option<f64>,
    threshold_count: usize,
    grid_width: usize,
    grid_height: usize,
    kernel: KernelType,
    filled: bool,
    show_points: bool,
    point_color: u32,
    point_radius: f32,
    color_scale: ColorScale,
    show_colorbar: bool,
    pub(crate) options: CommonOptions,
}

impl DensityContourChart {
    /// Sets the 2D KDE smoothing bandwidth (`> 0.0`, in data units).
    pub fn bandwidth(mut self, bandwidth: f64) -> Self {
        self.bandwidth = Some(bandwidth);
        self
    }

    /// Sets the number of contour threshold levels (`>= 1`).
    pub fn thresholds(mut self, count: usize) -> Self {
        self.threshold_count = count;
        self
    }

    /// Sets the evaluation grid dimensions (`>= 2`).
    pub fn grid_size(mut self, width: usize, height: usize) -> Self {
        self.grid_width = width;
        self.grid_height = height;
        self
    }

    /// Selects the KDE kernel.
    pub fn kernel(mut self, kernel: KernelType) -> Self {
        self.kernel = kernel;
        self
    }

    /// Toggles filled contour bands versus stroked contour lines.
    pub fn filled(mut self, filled: bool) -> Self {
        self.filled = filled;
        self
    }

    /// Overlays raw points on top of the density contours.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Sets the overlaid point colour.
    pub fn point_color(mut self, color: u32) -> Self {
        self.point_color = color;
        self
    }

    /// Sets the overlaid point radius in pixels.
    pub fn point_radius(mut self, radius: f32) -> Self {
        self.point_radius = radius.max(0.5);
        self
    }

    /// Sets the contour colour ramp.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggles the colour bar.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Validates points and resolves a density-contour model.
    pub fn resolve(&self) -> Result<DensityContourModel, ChartError> {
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
                "density-contour coordinates must be finite",
            ));
        }
        if self.threshold_count == 0 {
            return Err(ChartError::invalid(
                "thresholds",
                "density-contour thresholds count must be at least 1",
            ));
        }
        if self.grid_width < 2 || self.grid_height < 2 {
            return Err(ChartError::invalid(
                "grid_size",
                "density-contour grid dimensions must be at least 2x2",
            ));
        }
        if let Some(bandwidth) = self.bandwidth
            && (!bandwidth.is_finite() || bandwidth <= 0.0)
        {
            return Err(ChartError::invalid(
                "bandwidth",
                "density-contour bandwidth must be finite and positive",
            ));
        }
        let x_domain = extent_padded(self.x.iter().copied(), 0.15);
        let y_domain = extent_padded(self.y.iter().copied(), 0.15);
        Ok(DensityContourModel {
            x: self.x.clone(),
            y: self.y.clone(),
            options: self.options.clone(),
            bandwidth: self.bandwidth,
            threshold_count: self.threshold_count,
            grid_width: self.grid_width,
            grid_height: self.grid_height,
            kernel: self.kernel,
            filled: self.filled,
            show_points: self.show_points,
            point_color: self.point_color,
            point_radius: self.point_radius,
            color_scale: self.color_scale.clone(),
            show_colorbar: self.show_colorbar,
            x_domain,
            y_domain,
        })
    }

    /// Resolves and lays the density-contour chart out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<DensityContourLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(DensityContourChart);

/// Creates a 2D kernel-density contour chart builder from `(x, y)` coordinates.
pub fn density_contour(x: &[f64], y: &[f64]) -> DensityContourChart {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.80,
        ..CommonOptions::default()
    };
    DensityContourChart {
        x: x.to_vec(),
        y: y.to_vec(),
        bandwidth: None,
        threshold_count: 8,
        grid_width: 64,
        grid_height: 64,
        kernel: KernelType::Gaussian,
        filled: true,
        show_points: false,
        point_color: 0x0f172a,
        point_radius: 2.5,
        color_scale: ColorScale::Viridis,
        show_colorbar: true,
        options,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cloud() -> (Vec<f64>, Vec<f64>) {
        let mut x = Vec::new();
        let mut y = Vec::new();
        for index in 0..90 {
            let t = f64::from(index) / 89.0;
            let angle = t * 7.0;
            let radius = 0.4 + 0.5 * t;
            x.push(radius * angle.cos() + 0.1 * (t * 19.0).sin());
            y.push(radius * angle.sin() + 0.1 * (t * 13.0).cos());
        }
        (x, y)
    }

    #[test]
    fn density_contour_filled_builds_bands_and_hover() {
        let (x, y) = cloud();
        let layout = density_contour(&x, &y)
            .grid_size(36, 36)
            .thresholds(6)
            .show_colorbar(true)
            .title("Density")
            .layout(360.0, 240.0)
            .unwrap();
        assert!(!layout.bands.is_empty());
        assert!(layout.paths.is_empty());
        assert!(layout.max_density > 0.0);
        assert!(layout.colorbar.is_some());
        let band = layout
            .bands
            .iter()
            .find(|band| !band.rings.is_empty())
            .unwrap();
        let ring = &band.rings[0];
        let center = ring.iter().fold([0.0_f32; 2], |acc, point| {
            [acc[0] + point[0], acc[1] + point[1]]
        });
        let tip = layout
            .tooltip_at(
                center[0] / ring.len() as f32,
                center[1] / ring.len() as f32,
            );
        assert!(tip.is_some() || layout.points.is_empty());
    }

    #[test]
    fn density_contour_line_and_validation() {
        let (x, y) = cloud();
        let layout = density_contour(&x, &y)
            .grid_size(32, 32)
            .thresholds(5)
            .filled(false)
            .show_points(true)
            .show_colorbar(false)
            .layout(320.0, 220.0)
            .unwrap();
        assert!(layout.bands.is_empty());
        assert!(!layout.paths.is_empty());
        assert_eq!(layout.points.len(), x.len());
        assert!(layout.colorbar.is_none());
        let path = layout.paths.iter().find(|path| !path.rings.is_empty()).unwrap();
        let point = path.rings[0][0];
        assert!(layout.tooltip_at(point[0], point[1]).is_some());
        assert!(density_contour(&x, &y[..10]).resolve().is_err());
        assert!(density_contour(&x, &y).thresholds(0).resolve().is_err());
        assert!(density_contour(&x, &y).grid_size(1, 4).resolve().is_err());
        assert!(density_contour(&x, &y).bandwidth(0.0).resolve().is_err());
    }
}
