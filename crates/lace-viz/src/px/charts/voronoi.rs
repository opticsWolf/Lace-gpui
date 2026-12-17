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
// crates/gpui-px/src/express/spatial2d.rs (voronoi)
//! Pure Voronoi/Delaunay builder, clipped tessellation layout and hover hit-testing.

use super::common::{CommonOptions, impl_common_builder, tick_counts};
use crate::d3::delaunay::Delaunay;
use crate::px::ChartError;
use crate::px::color::{ColorScale, Rgb};
use crate::px::layout::{
    ColorbarLayout, FrameLayout, FrameRequest, PixelScale, ScaleType, Tooltip, extent_padded,
    format_tick, layout_colorbar, layout_frame, point_in_polygon, tooltip_at,
};

const VORONOI_PALETTE: [u32; 6] = [
    0x569cd6, 0xf29252, 0x6abe80, 0xc678dd, 0xe5c060, 0x58bebe,
];

/// A resolved Voronoi/Delaunay chart ready for layout and GPUI painting.
#[derive(Clone, Debug)]
pub struct VoronoiModel {
    /// Seed X coordinates.
    pub x: Vec<f64>,
    /// Seed Y coordinates.
    pub y: Vec<f64>,
    /// Optional per-seed scalar values for continuous cell colouring.
    pub values: Option<Vec<f64>>,
    /// Colour scale for scalar values.
    pub color_scale: ColorScale,
    /// Whether to reserve and draw the colour bar.
    pub show_colorbar: bool,
    /// Overlay Delaunay triangulation edges.
    pub show_delaunay: bool,
    /// Draw seed point markers.
    pub show_points: bool,
    /// Seed marker colour (`0xRRGGBB`).
    pub point_color: u32,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Resolved X domain.
    pub x_domain: [f64; 2],
    /// Resolved Y domain.
    pub y_domain: [f64; 2],
}

/// One laid-out clipped Voronoi cell.
#[derive(Clone, Debug)]
pub struct VoronoiCellLayout {
    /// Seed index.
    pub seed_index: usize,
    /// Seed data coordinates.
    pub seed: [f64; 2],
    /// Seed position in local pixels.
    pub seed_position: [f32; 2],
    /// Clipped cell polygon in local pixels.
    pub polygon: Vec<[f32; 2]>,
    /// Resolved cell fill colour.
    pub color: Rgb,
    /// Scalar value, when `.values(...)` was supplied.
    pub value: Option<f64>,
}

/// One laid-out seed marker.
#[derive(Clone, Debug)]
pub struct VoronoiPointLayout {
    /// Seed index.
    pub seed_index: usize,
    /// Seed data coordinates.
    pub seed: [f64; 2],
    /// Seed position in local pixels.
    pub position: [f32; 2],
    /// Scalar value, when `.values(...)` was supplied.
    pub value: Option<f64>,
}

/// Pure layout of a Voronoi/Delaunay chart.
#[derive(Clone, Debug)]
pub struct VoronoiLayout {
    /// Shared frame, ticks and colour bar reservation.
    pub frame: FrameLayout,
    /// X domain.
    pub x_domain: [f64; 2],
    /// Y domain.
    pub y_domain: [f64; 2],
    /// Clipped Voronoi cells.
    pub cells: Vec<VoronoiCellLayout>,
    /// Dual Delaunay edges in local pixels.
    pub delaunay_edges: Vec<[[f32; 2]; 2]>,
    /// Seed marker positions.
    pub points: Vec<VoronoiPointLayout>,
    /// Optional colour bar.
    pub colorbar: Option<ColorbarLayout>,
    /// Whether seed markers should be drawn.
    pub show_points: bool,
    /// Seed marker colour.
    pub point_color: u32,
}

impl VoronoiLayout {
    /// Hover tooltip for the cell or seed marker under the pointer.
    #[must_use]
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<Tooltip> {
        if let Some(cell) = self.cells.iter().rev().find(|cell| {
            point_in_polygon(f64::from(x), f64::from(y), &cell.polygon)
        }) {
            let text = match cell.value {
                Some(value) => format!(
                    "Cell {}: {}",
                    cell.seed_index,
                    format_tick(value)
                ),
                None => format!(
                    "Cell {} ({:.2}, {:.2})",
                    cell.seed_index, cell.seed[0], cell.seed[1]
                ),
            };
            return Some(tooltip_at([x, y], text, self.frame.size));
        }
        let nearest = self.points.iter().min_by(|a, b| {
            let da = (a.position[0] - x).hypot(a.position[1] - y);
            let db = (b.position[0] - x).hypot(b.position[1] - y);
            da.total_cmp(&db)
        })?;
        let distance = (nearest.position[0] - x).hypot(nearest.position[1] - y);
        if distance > 10.0 {
            return None;
        }
        let text = match nearest.value {
            Some(value) => format!(
                "Seed {}: {}",
                nearest.seed_index,
                format_tick(value)
            ),
            None => format!(
                "Seed {} ({:.2}, {:.2})",
                nearest.seed_index, nearest.seed[0], nearest.seed[1]
            ),
        };
        Some(tooltip_at([x, y], text, self.frame.size))
    }
}

impl VoronoiModel {
    /// Returns a clone with an overridden viewport (used by interaction).
    #[must_use]
    pub fn with_viewport(&self, x_domain: [f64; 2], y_domain: [f64; 2]) -> Self {
        let mut model = self.clone();
        model.x_domain = x_domain;
        model.y_domain = y_domain;
        model
    }

    /// Resolves the layout for `width`×`height` CSS pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<VoronoiLayout, ChartError> {
        if width <= 0.0 || height <= 0.0 {
            return Err(ChartError::InvalidSize {
                reason: "width and height must be positive",
            });
        }
        let has_colorbar = self.show_colorbar && self.values.is_some();
        let mut frame = layout_frame(
            FrameRequest::new(width, height)
                .labels(
                    self.options.title.as_deref(),
                    self.options.x_label.as_deref(),
                    self.options.y_label.as_deref(),
                )
                .colorbar(has_colorbar),
        );
        let plot = frame.plot;
        let x = PixelScale::new(ScaleType::Linear, self.x_domain, [plot.x, plot.right()])?;
        let y = PixelScale::new(ScaleType::Linear, self.y_domain, [plot.bottom(), plot.y])?;
        let (xt, yt) = tick_counts(plot.width, plot.height, self.options.tick_count);
        frame.x_ticks = x.ticks(xt);
        frame.y_ticks = y.ticks(yt);
        crate::px::annotations::validate_annotations(&self.options.annotations)?;
        crate::px::annotations::apply_annotations(&mut frame, &self.options.annotations, &x, &y);

        let screen_pts: Vec<(f64, f64)> = self
            .x
            .iter()
            .zip(self.y.iter())
            .map(|(&vx, &vy)| (f64::from(x.map(vx)), f64::from(y.map(vy))))
            .collect();
        let (value_lo, value_hi) = match &self.values {
            Some(values) => {
                let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = values
                    .iter()
                    .copied()
                    .fold(f64::NEG_INFINITY, f64::max);
                if (hi - lo).abs() <= f64::EPSILON {
                    (lo - 0.5, hi + 0.5)
                } else {
                    (lo, hi)
                }
            }
            None => (0.0, 1.0),
        };
        let bounds = [
            f64::from(plot.x),
            f64::from(plot.y),
            f64::from(plot.right()),
            f64::from(plot.bottom()),
        ];
        let mut cells = Vec::new();
        let mut delaunay_edges = Vec::new();
        if screen_pts.len() == 1 {
            let color = match &self.values {
                Some(values) => {
                    let t = ((values[0] - value_lo) / (value_hi - value_lo).max(1e-12))
                        .clamp(0.0, 1.0);
                    self.color_scale.map(t)
                }
                None => Rgb::from_hex(
                    self.options
                        .color
                        .unwrap_or(VORONOI_PALETTE[0]),
                ),
            };
            let polygon = vec![
                [plot.x, plot.y],
                [plot.right(), plot.y],
                [plot.right(), plot.bottom()],
                [plot.x, plot.bottom()],
            ];
            cells.push(VoronoiCellLayout {
                seed_index: 0,
                seed: [self.x[0], self.y[0]],
                seed_position: [screen_pts[0].0 as f32, screen_pts[0].1 as f32],
                polygon,
                color,
                value: self.values.as_ref().map(|values| values[0]),
            });
        } else {
            let delaunay = Delaunay::try_new(&screen_pts).map_err(|_| {
                ChartError::invalid("x", "Delaunay triangulation failed validation")
            })?;
            let voronoi = delaunay.try_voronoi(bounds).map_err(|_| {
                ChartError::invalid("bounds", "Voronoi clipping bounds failed validation")
            })?;
            for (index, polygon) in voronoi.indexed_cell_polygons() {
                if polygon.len() < 3 {
                    continue;
                }
                let value = self.values.as_ref().map(|values| values[index]);
                let color = match value {
                    Some(value) => {
                        let t = ((value - value_lo) / (value_hi - value_lo).max(1e-12))
                            .clamp(0.0, 1.0);
                        self.color_scale.map(t)
                    }
                    None => Rgb::from_hex(
                        self.options
                            .color
                            .unwrap_or(VORONOI_PALETTE[index % VORONOI_PALETTE.len()]),
                    ),
                };
                cells.push(VoronoiCellLayout {
                    seed_index: index,
                    seed: [self.x[index], self.y[index]],
                    seed_position: [
                        screen_pts[index].0 as f32,
                        screen_pts[index].1 as f32,
                    ],
                    polygon: polygon
                        .iter()
                        .map(|&(px, py)| [px as f32, py as f32])
                        .collect(),
                    color,
                    value,
                });
            }
            if self.show_delaunay {
                for (from, to) in delaunay.edges() {
                    if let (Some(&a), Some(&b)) = (screen_pts.get(from), screen_pts.get(to)) {
                        delaunay_edges.push([[a.0 as f32, a.1 as f32], [b.0 as f32, b.1 as f32]]);
                    }
                }
            }
        }
        let points: Vec<VoronoiPointLayout> = screen_pts
            .iter()
            .enumerate()
            .map(|(index, &(px, py))| VoronoiPointLayout {
                seed_index: index,
                seed: [self.x[index], self.y[index]],
                position: [px as f32, py as f32],
                value: self.values.as_ref().map(|values| values[index]),
            })
            .collect();
        let colorbar = frame
            .colorbar
            .map(|bar| layout_colorbar(bar, &self.color_scale, [value_lo, value_hi], 4, 32));
        Ok(VoronoiLayout {
            frame,
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            cells,
            delaunay_edges,
            points,
            colorbar,
            show_points: self.show_points,
            point_color: self.point_color,
        })
    }
}

/// Fluent builder for a clipped 2D Voronoi/Delaunay chart.
pub struct VoronoiChart {
    x: Vec<f64>,
    y: Vec<f64>,
    values: Option<Vec<f64>>,
    color_scale: ColorScale,
    show_colorbar: bool,
    show_delaunay: bool,
    show_points: bool,
    point_color: u32,
    pub(crate) options: CommonOptions,
}

impl VoronoiChart {
    /// Colours cells continuously from per-seed scalar values.
    pub fn values(mut self, values: &[f64]) -> Self {
        self.values = Some(values.to_vec());
        self.show_colorbar = true;
        self
    }

    /// Sets the scalar cell colour ramp.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggles the colour bar when scalar values are supplied.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Overlays the dual Delaunay triangulation edges.
    pub fn show_delaunay(mut self, show: bool) -> Self {
        self.show_delaunay = show;
        self
    }

    /// Toggles seed point markers (default `true`).
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Sets the seed marker colour (`0xRRGGBB`).
    pub fn point_color(mut self, color: u32) -> Self {
        self.point_color = color;
        self
    }

    /// Validates seeds and resolves a Voronoi model.
    pub fn resolve(&self) -> Result<VoronoiModel, ChartError> {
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
                "Voronoi seed coordinates must be finite",
            ));
        }
        if let Some(values) = &self.values {
            if values.len() != self.x.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "x",
                    y_field: "values",
                    x_len: self.x.len(),
                    y_len: values.len(),
                });
            }
            if values.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid(
                    "values",
                    "Voronoi cell values must be finite",
                ));
            }
        }
        let x_domain = extent_padded(self.x.iter().copied(), 0.10);
        let y_domain = extent_padded(self.y.iter().copied(), 0.10);
        Ok(VoronoiModel {
            x: self.x.clone(),
            y: self.y.clone(),
            values: self.values.clone(),
            color_scale: self.color_scale.clone(),
            show_colorbar: self.show_colorbar,
            show_delaunay: self.show_delaunay,
            show_points: self.show_points,
            point_color: self.point_color,
            options: self.options.clone(),
            x_domain,
            y_domain,
        })
    }

    /// Resolves and lays the Voronoi chart out for `width`×`height` pixels.
    pub fn layout(&self, width: f32, height: f32) -> Result<VoronoiLayout, ChartError> {
        self.resolve()?.layout(width, height)
    }
}

impl_common_builder!(VoronoiChart);

/// Creates a clipped 2D Voronoi/Delaunay chart builder from `(x, y)` seeds.
pub fn voronoi(x: &[f64], y: &[f64]) -> VoronoiChart {
    let options = CommonOptions {
        show_legend: false,
        opacity: 0.68,
        ..CommonOptions::default()
    };
    VoronoiChart {
        x: x.to_vec(),
        y: y.to_vec(),
        values: None,
        color_scale: ColorScale::Viridis,
        show_colorbar: false,
        show_delaunay: false,
        show_points: true,
        point_color: 0x0f172a,
        options,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeds() -> (Vec<f64>, Vec<f64>) {
        let mut x = Vec::new();
        let mut y = Vec::new();
        for row in 0..4 {
            for col in 0..4 {
                let t = f64::from(row * 4 + col);
                x.push(f64::from(col) + 0.18 * (t * 1.7).sin());
                y.push(f64::from(row) + 0.18 * (t * 2.3).cos());
            }
        }
        (x, y)
    }

    #[test]
    fn voronoi_builds_clipped_cells_edges_and_hover() {
        let (x, y) = seeds();
        let layout = voronoi(&x, &y)
            .show_delaunay(true)
            .title("Voronoi")
            .layout(360.0, 260.0)
            .unwrap();
        assert!(!layout.cells.is_empty());
        assert!(!layout.delaunay_edges.is_empty());
        assert_eq!(layout.points.len(), x.len());
        assert!(layout.colorbar.is_none());
        let cell = layout
            .cells
            .iter()
            .find(|cell| cell.seed_index == 5)
            .unwrap();
        assert!(cell.polygon.len() >= 3);
        let tip = layout.tooltip_at(cell.seed_position[0], cell.seed_position[1]).unwrap();
        assert!(tip.text.contains("Cell 5"));
        let center = cell
            .polygon
            .iter()
            .fold([0.0_f32; 2], |acc, point| {
                [acc[0] + point[0], acc[1] + point[1]]
            });
        let count = cell.polygon.len() as f32;
        assert!(layout
            .tooltip_at(center[0] / count, center[1] / count)
            .is_some());
    }

    #[test]
    fn voronoi_values_colourbar_and_validation() {
        let (x, y) = seeds();
        let values: Vec<f64> = (0..x.len()).map(|index| index as f64 * 0.5).collect();
        let layout = voronoi(&x, &y)
            .values(&values)
            .color_scale(ColorScale::Inferno)
            .show_points(false)
            .layout(340.0, 240.0)
            .unwrap();
        assert!(layout.colorbar.is_some());
        assert_eq!(layout.cells.len(), x.len());
        assert!(layout.cells.iter().all(|cell| cell.value.is_some()));
        assert!(voronoi(&x, &y[..4]).resolve().is_err());
        assert!(voronoi(&x, &y).values(&values[..4]).resolve().is_err());
        let mut nan_x = x.clone();
        nan_x[2] = f64::NAN;
        assert!(voronoi(&nan_x, &y).resolve().is_err());
        let single = voronoi(&[2.0], &[3.0]).layout(300.0, 200.0).unwrap();
        assert_eq!(single.cells.len(), 1);
        assert_eq!(single.cells[0].polygon.len(), 4);
    }
}
