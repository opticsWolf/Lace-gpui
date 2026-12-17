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
// crates/gpui-px/src/express/three_d_facets.rs (line3d, scatter3d)
//! Pure 3D line and scatter chart builders that produce a Lace [`Scene`] and
//! [`Camera`] for the existing [`crate::scene3d`] renderers and `SceneView`.
//!
//! Upstream's CPU projector painted screen-space segments and circles directly;
//! here the same data becomes a `scene3d` mesh so the workbench reuses
//! `SceneView` (drag-orbit, wheel-dolly, CPU/wgpu/shared-texture presenters):
//! line segments are six-sided tubes sized from `stroke_width`, and markers are
//! small octahedra sized from `point_radius`/`point_sizes`, all carrying
//! optional per-point scalar fields for continuous colouring.

use super::common::{CommonOptions, impl_common_builder};
use super::mesh3d::transfer_from_scale;
use crate::mesh::{Cells, DataSet, Field};
use crate::px::ChartError;
use crate::px::color::ColorScale;
use crate::scene3d::{Actor, Camera, Scene};

const DEFAULT_SERIES_COLOR: u32 = 0x569cd6;
const TUBE_SIDES: usize = 6;

/// 3D chart kind for `line3d` and `scatter3d`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plot3DKind {
    /// Polyline series with optional markers.
    Line,
    /// Point-marker series.
    Scatter,
}

fn hex_rgba(hex: u32, alpha: f32) -> [f32; 4] {
    [
        f32::from(((hex >> 16) & 0xff) as u8) / 255.0,
        f32::from(((hex >> 8) & 0xff) as u8) / 255.0,
        f32::from((hex & 0xff) as u8) / 255.0,
        alpha.clamp(0.0, 1.0),
    ]
}

fn validate_series(
    x: &[f64],
    y: &[f64],
    z: &[f64],
    prefix: bool,
) -> Result<(), ChartError> {
    let (x_field, y_field, z_field) = if prefix {
        ("series.x", "series.y", "series.z")
    } else {
        ("x", "y", "z")
    };
    if x.is_empty() {
        return Err(ChartError::EmptyData { field: x_field });
    }
    if y.is_empty() {
        return Err(ChartError::EmptyData { field: y_field });
    }
    if z.is_empty() {
        return Err(ChartError::EmptyData { field: z_field });
    }
    if x.len() != y.len() {
        return Err(ChartError::LengthMismatch {
            x_field,
            y_field,
            x_len: x.len(),
            y_len: y.len(),
        });
    }
    if x.len() != z.len() {
        return Err(ChartError::LengthMismatch {
            x_field,
            y_field: z_field,
            x_len: x.len(),
            y_len: z.len(),
        });
    }
    if x
        .iter()
        .chain(y.iter())
        .chain(z.iter())
        .any(|value| !value.is_finite())
    {
        return Err(ChartError::invalid(
            "x",
            "3D coordinates must be finite",
        ));
    }
    Ok(())
}

/// One 3D line/scatter series.
#[derive(Clone, Debug)]
pub struct Plot3DSeries {
    /// Optional legend label.
    pub name: Option<String>,
    /// X coordinates.
    pub x: Vec<f64>,
    /// Y coordinates.
    pub y: Vec<f64>,
    /// Z coordinates.
    pub z: Vec<f64>,
    /// Flat RGBA colour (`0xRRGGBB`) when no scalar field colours the series.
    pub color: u32,
}

/// A resolved 3D line or scatter chart backed by a [`Scene`].
#[derive(Clone, Debug)]
pub struct Plot3DModel {
    /// Scene handed to `SceneView` / [`crate::scene3d::render`].
    pub scene: Scene,
    /// Fitted or user-supplied camera.
    pub camera: Camera,
    /// Chart kind.
    pub kind: Plot3DKind,
    /// Series legend labels in draw order.
    pub series_labels: Vec<String>,
    /// Total number of input data points across all series.
    pub datum_count: usize,
    /// Z value range across all series, when present.
    pub z_domain: Option<[f64; 2]>,
    /// Whether a colour bar was requested for scalar colouring.
    pub show_colorbar: bool,
    /// Z-axis label, when set.
    pub z_label: Option<String>,
    /// Shared builder options.
    pub options: CommonOptions,
    /// Every data point, in world (= data) coordinates, for hover picking.
    pub points: Vec<Plot3DPoint>,
}

/// One data point of a 3D line/scatter chart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plot3DPoint {
    /// Position in data / world coordinates.
    pub position: [f64; 3],
    /// Series index (into `series_labels`).
    pub series: usize,
    /// Index of the point within its series.
    pub index: usize,
}

/// The data point nearest the pointer, as found by [`Plot3DModel::pick`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plot3DPick {
    /// The picked point.
    pub point: Plot3DPoint,
    /// Its projected position in the viewport, px from the top-left.
    pub screen: [f32; 2],
    /// Distance from the pointer, px.
    pub distance: f32,
}

/// Projects `position` through `camera` into a `width` x `height` viewport
/// (px from the top-left), or `None` when it is behind the camera.
pub fn project_point(camera: &Camera, position: [f64; 3], width: f32, height: f32) -> Option<[f32; 2]> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let origin = camera.target;
    let m = camera.view_projection_relative_to(origin, width / height);
    let p = [
        (position[0] - origin[0]) as f32,
        (position[1] - origin[1]) as f32,
        (position[2] - origin[2]) as f32,
    ];
    let clip = |row: usize| m[row] * p[0] + m[4 + row] * p[1] + m[8 + row] * p[2] + m[12 + row];
    let w = clip(3);
    if w <= 1e-6 {
        return None;
    }
    let (x, y) = (clip(0) / w, clip(1) / w);
    Some([(x * 0.5 + 0.5) * width, (0.5 - y * 0.5) * height])
}

/// Pure layout result of a 3D line/scatter chart.
#[derive(Clone, Debug)]
pub struct Plot3DLayout {
    /// Validated scene.
    pub scene: Scene,
    /// Validated camera.
    pub camera: Camera,
    /// Chart kind.
    pub kind: Plot3DKind,
    /// Title text.
    pub title: Option<String>,
    /// Series labels.
    pub series_labels: Vec<String>,
    /// Z-axis label, when set.
    pub z_label: Option<String>,
    /// Scene bounds `[min_x,min_y,min_z,max_x,max_y,max_z]`.
    pub bounds: [f64; 6],
}

impl Plot3DModel {
    /// The data point whose projection lies nearest `cursor` (px within a
    /// `width` x `height` viewport seen through `camera`), if one is within
    /// `radius` px.
    pub fn pick(&self, camera: &Camera, width: f32, height: f32, cursor: [f32; 2], radius: f32) -> Option<Plot3DPick> {
        let mut best: Option<Plot3DPick> = None;
        for point in &self.points {
            let Some(screen) = project_point(camera, point.position, width, height) else {
                continue;
            };
            let distance = ((screen[0] - cursor[0]).powi(2) + (screen[1] - cursor[1]).powi(2)).sqrt();
            if distance <= radius && best.is_none_or(|b| distance < b.distance) {
                best = Some(Plot3DPick { point: *point, screen, distance });
            }
        }
        best
    }

    /// Tooltip lines for a picked point: series label and x, y, z.
    pub fn tooltip_lines(&self, point: &Plot3DPoint) -> Vec<String> {
        let label = self.series_labels.get(point.series).cloned().unwrap_or_default();
        let [x, y, z] = point.position;
        let z_name = self.z_label.clone().unwrap_or_else(|| "z".to_string());
        vec![label, format!("x: {x:.3}"), format!("y: {y:.3}"), format!("{z_name}: {z:.3}")]
    }

    /// Validates the scene and camera for presentation.
    pub fn layout(&self) -> Result<Plot3DLayout, ChartError> {
        self.camera
            .validate()
            .map_err(|_| ChartError::invalid("camera", "camera parameters are invalid"))?;
        self.scene
            .prepare()
            .map_err(|_| ChartError::invalid("plot3d", "scene preparation failed"))?;
        let bounds = self.scene.bounds().map_or([0.0; 6], |bounds| {
            [
                bounds.min[0],
                bounds.min[1],
                bounds.min[2],
                bounds.max[0],
                bounds.max[1],
                bounds.max[2],
            ]
        });
        Ok(Plot3DLayout {
            scene: self.scene.clone(),
            camera: self.camera,
            kind: self.kind,
            title: self.options.title.clone(),
            series_labels: self.series_labels.clone(),
            z_label: self.z_label.clone(),
            bounds,
        })
    }
}

#[derive(Default)]
struct MeshBuilder {
    positions: Vec<[f64; 3]>,
    field: Option<Vec<f64>>,
    types: Vec<crate::mesh::CellType>,
    offsets: Vec<u64>,
    connectivity: Vec<u32>,
}

impl MeshBuilder {
    fn new(with_field: bool) -> Self {
        Self {
            field: with_field.then(Vec::new),
            offsets: vec![0],
            ..Self::default()
        }
    }

    fn push_scalar(&mut self, value: f64) {
        if let Some(values) = self.field.as_mut() {
            values.push(value);
        }
    }

    fn push_triangle(&mut self, nodes: [u32; 3]) {
        self.types.push(crate::mesh::CellType::Triangle);
        self.connectivity.extend_from_slice(&nodes);
        self.offsets.push(self.connectivity.len() as u64);
    }

    fn push_tube(&mut self, p0: [f64; 3], p1: [f64; 3], radius: f64, scalars: (f64, f64)) {
        let d = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if length <= 1e-12 {
            return;
        }
        let axis = [d[0] / length, d[1] / length, d[2] / length];
        let reference = if axis[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let mut u = [
            axis[1] * reference[2] - axis[2] * reference[1],
            axis[2] * reference[0] - axis[0] * reference[2],
            axis[0] * reference[1] - axis[1] * reference[0],
        ];
        let u_len = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
        if u_len <= 1e-12 {
            return;
        }
        u = [u[0] / u_len, u[1] / u_len, u[2] / u_len];
        let v = [
            axis[1] * u[2] - axis[2] * u[1],
            axis[2] * u[0] - axis[0] * u[2],
            axis[0] * u[1] - axis[1] * u[0],
        ];
        let base = self.positions.len() as u32;
        for (end, scalar) in [(p0, scalars.0), (p1, scalars.1)] {
            for side in 0..TUBE_SIDES {
                let angle = std::f64::consts::TAU * side as f64 / TUBE_SIDES as f64;
                let (sin, cos) = angle.sin_cos();
                self.positions.push([
                    end[0] + radius * (cos * u[0] + sin * v[0]),
                    end[1] + radius * (cos * u[1] + sin * v[1]),
                    end[2] + radius * (cos * u[2] + sin * v[2]),
                ]);
                self.push_scalar(scalar);
            }
        }
        for side in 0..TUBE_SIDES {
            let next = (side + 1) % TUBE_SIDES;
            let a = base + side as u32;
            let b = base + TUBE_SIDES as u32 + side as u32;
            let c = base + next as u32;
            let d = base + TUBE_SIDES as u32 + next as u32;
            self.push_triangle([a, b, d]);
            self.push_triangle([a, d, c]);
        }
    }

    fn push_octahedron(&mut self, center: [f64; 3], radius: f64, scalar: f64) {
        let base = self.positions.len() as u32;
        let offsets_xyz = [
            [radius, 0.0, 0.0],
            [-radius, 0.0, 0.0],
            [0.0, radius, 0.0],
            [0.0, -radius, 0.0],
            [0.0, 0.0, radius],
            [0.0, 0.0, -radius],
        ];
        for offset in offsets_xyz {
            self.positions.push([
                center[0] + offset[0],
                center[1] + offset[1],
                center[2] + offset[2],
            ]);
            self.push_scalar(scalar);
        }
        const FACES: [[u32; 3]; 8] = [
            [4, 0, 2],
            [4, 2, 1],
            [4, 1, 3],
            [4, 3, 0],
            [5, 2, 0],
            [5, 1, 2],
            [5, 3, 1],
            [5, 0, 3],
        ];
        for face in FACES {
            self.push_triangle([
                base + face[0],
                base + face[1],
                base + face[2],
            ]);
        }
    }
}

/// Fluent builder for 3D line and scatter charts.
pub struct Plot3DChart {
    kind: Plot3DKind,
    primary: Plot3DSeries,
    extra_series: Vec<Plot3DSeries>,
    color_values: Option<Vec<f64>>,
    point_sizes: Option<Vec<f64>>,
    color_scale: ColorScale,
    show_colorbar: bool,
    point_radius: f32,
    stroke_width: f32,
    show_points: bool,
    z_label: Option<String>,
    view_angles: Option<(f64, f64)>,
    background: Option<[f32; 4]>,
    camera: Option<Camera>,
    pub(crate) options: CommonOptions,
}

impl Plot3DChart {
    /// Sets the primary series legend label.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.primary.name = Some(label.into());
        self.options.show_legend = true;
        self
    }

    /// Adds an additional 3D `(x, y, z)` series.
    pub fn add_series(
        mut self,
        name: impl Into<String>,
        x: &[f64],
        y: &[f64],
        z: &[f64],
        color: u32,
    ) -> Self {
        self.extra_series.push(Plot3DSeries {
            name: Some(name.into()),
            x: x.to_vec(),
            y: y.to_vec(),
            z: z.to_vec(),
            color,
        });
        self.options.show_legend = true;
        self
    }

    /// Colours primary points/segments continuously from scalar values.
    pub fn color_values(mut self, values: &[f64]) -> Self {
        self.color_values = Some(values.to_vec());
        self.show_colorbar = true;
        self
    }

    /// Sets the scalar colour ramp.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggles the colour bar flag when scalar values are supplied.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Supplies per-point marker radii (`> 0.0`).
    pub fn point_sizes(mut self, sizes: &[f64]) -> Self {
        self.point_sizes = Some(sizes.to_vec());
        self
    }

    /// Sets the uniform marker radius scale.
    pub fn point_radius(mut self, radius: f32) -> Self {
        self.point_radius = radius.max(0.5);
        self
    }

    /// Sets the polyline stroke width.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width.max(0.5);
        self
    }

    /// Toggles point markers along lines/series.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Sets the Z-axis label (stored in the model for hosts).
    pub fn z_label(mut self, label: impl Into<String>) -> Self {
        self.z_label = Some(label.into());
        self
    }

    /// Sets vertical camera pitch in degrees.
    pub fn elevation(mut self, degrees: f64) -> Self {
        let current = self.view_angles.unwrap_or((45.0, 30.0));
        self.view_angles = Some((current.0, degrees));
        self
    }

    /// Sets horizontal camera yaw in degrees.
    pub fn azimuth(mut self, degrees: f64) -> Self {
        let current = self.view_angles.unwrap_or((45.0, 30.0));
        self.view_angles = Some((degrees, current.1));
        self
    }

    /// Sets both camera `(azimuth, elevation)` angles in degrees.
    pub fn view_angles(mut self, azimuth: f64, elevation: f64) -> Self {
        self.view_angles = Some((azimuth, elevation));
        self
    }

    /// Sets the scene background RGBA in `[0, 1]`.
    pub fn background(mut self, rgba: [f32; 4]) -> Self {
        self.background = Some(rgba);
        self
    }

    /// Fixes the camera instead of fitting it to the scene bounds.
    pub fn camera(mut self, camera: Camera) -> Self {
        self.camera = Some(camera);
        self
    }

    /// Validates coordinates and builds the triangle-mesh scene and camera.
    pub fn resolve(&self) -> Result<Plot3DModel, ChartError> {
        validate_series(&self.primary.x, &self.primary.y, &self.primary.z, false)?;
        for series in &self.extra_series {
            validate_series(&series.x, &series.y, &series.z, true)?;
        }
        if let Some(values) = &self.color_values {
            if values.len() != self.primary.x.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "x",
                    y_field: "color_values",
                    x_len: self.primary.x.len(),
                    y_len: values.len(),
                });
            }
            if values.iter().any(|value| !value.is_finite()) {
                return Err(ChartError::invalid(
                    "color_values",
                    "3D color_values must be finite",
                ));
            }
        }
        if let Some(sizes) = &self.point_sizes {
            if sizes.len() != self.primary.x.len() {
                return Err(ChartError::LengthMismatch {
                    x_field: "x",
                    y_field: "point_sizes",
                    x_len: self.primary.x.len(),
                    y_len: sizes.len(),
                });
            }
            if sizes.iter().any(|size| !size.is_finite()) {
                return Err(ChartError::invalid(
                    "point_sizes",
                    "3D point_sizes must be finite",
                ));
            }
            if sizes.iter().any(|&size| size <= 0.0) {
                return Err(ChartError::invalid(
                    "point_sizes",
                    "3D point_sizes must be positive",
                ));
            }
        }
        if let Some((azimuth, elevation)) = self.view_angles
            && (!azimuth.is_finite() || !elevation.is_finite())
        {
            return Err(ChartError::invalid(
                "view_angles",
                "3D camera angles must be finite",
            ));
        }
        let is_line = self.kind == Plot3DKind::Line;
        let draws_lines = is_line && self.primary.x.len() >= 2;
        let draws_points = self.show_points;
        if !draws_lines && !draws_points {
            return Err(ChartError::invalid(
                "x",
                "line3d requires at least 2 points or show_points(true)",
            ));
        }

        // World-space sizes are derived from the combined data extent.
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        let mut z_min = f64::INFINITY;
        let mut z_max = f64::NEG_INFINITY;
        let mut datum_count = 0usize;
        let all_series = std::iter::once(&self.primary).chain(self.extra_series.iter());
        for series in std::iter::once(&self.primary).chain(self.extra_series.iter()) {
            datum_count += series.x.len();
            for index in 0..series.x.len() {
                let point = [series.x[index], series.y[index], series.z[index]];
                for axis in 0..3 {
                    min[axis] = min[axis].min(point[axis]);
                    max[axis] = max[axis].max(point[axis]);
                }
                z_min = z_min.min(point[2]);
                z_max = z_max.max(point[2]);
            }
        }
        let diagonal = ((max[0] - min[0]).powi(2)
            + (max[1] - min[1]).powi(2)
            + (max[2] - min[2]).powi(2))
        .sqrt();
        let scale = if diagonal.is_finite() && diagonal > 1e-12 {
            diagonal
        } else {
            1.0
        };
        let tube_radius = scale * 0.004 * (f64::from(self.stroke_width) * 0.5).max(0.35);
        let marker_base = scale * 0.018;
        let color_range = self.color_values.as_ref().map(|values| {
            let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = values
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            if (hi - lo).abs() <= f64::EPSILON {
                [lo - 0.5, hi + 0.5]
            } else {
                [lo, hi]
            }
        });
        let transfer = color_range.map(|range| transfer_from_scale(&self.color_scale, range));

        let mut scene = Scene::new();
        for (series_index, series) in all_series.enumerate() {
            let is_primary = series_index == 0;
            let mut mesh =
                MeshBuilder::new(is_primary && self.color_values.is_some());
            if is_line && series.x.len() >= 2 {
                for index in 0..series.x.len() - 1 {
                    let p0 = [series.x[index], series.y[index], series.z[index]];
                    let p1 = [
                        series.x[index + 1],
                        series.y[index + 1],
                        series.z[index + 1],
                    ];
                    let s0 = self
                        .color_values
                        .as_ref()
                        .map_or(0.0, |values| values[index]);
                    let s1 = self
                        .color_values
                        .as_ref()
                        .map_or(0.0, |values| values[index + 1]);
                    mesh.push_tube(p0, p1, tube_radius, (s0, s1));
                }
            }
            if self.show_points {
                for index in 0..series.x.len() {
                    let point = [series.x[index], series.y[index], series.z[index]];
                    let size = if is_primary {
                        self.point_sizes
                            .as_ref()
                            .map_or(f64::from(self.point_radius), |sizes| sizes[index])
                    } else {
                        f64::from(self.point_radius)
                    };
                    let radius = marker_base * (size / 4.2).clamp(0.5, 4.0);
                    let scalar = self
                        .color_values
                        .as_ref()
                        .map_or(0.0, |values| values[index]);
                    mesh.push_octahedron(point, radius, scalar);
                }
            }
            if mesh.positions.is_empty() {
                continue;
            }
            let cells = Cells {
                types: mesh.types.into(),
                offsets: mesh.offsets.into(),
                connectivity: mesh.connectivity.into(),
            };
            let mut dataset = DataSet::new(
                if is_line { "line3d" } else { "scatter3d" },
                mesh.positions,
                cells,
            );
            if let Some(values) = mesh.field {
                dataset = dataset.with_field(Field::scalar("value", values));
            }
            let mut actor = Actor::new(dataset).opacity(self.options.opacity);
            if is_primary && let Some(transfer) = &transfer {
                actor = actor.coloured_by("value", transfer.clone());
            } else {
                let color = if is_primary {
                    self.options.color.unwrap_or(series.color)
                } else {
                    series.color
                };
                actor = actor.color(hex_rgba(color, 1.0));
            }
            scene = scene.with_actor(actor);
        }
        if let Some(background) = self.background {
            scene.background = background;
        }
        let mut camera = self
            .camera
            .or_else(|| scene.bounds().map(Camera::fitted))
            .unwrap_or_default();
        if let Some((azimuth, elevation)) = self.view_angles {
            let target_az = azimuth.to_radians() as f32;
            let target_el = elevation.to_radians() as f32;
            camera.orbit(target_az - camera.azimuth, target_el - camera.elevation);
        }
        let mut series_labels = Vec::new();
        for (index, series) in std::iter::once(&self.primary)
            .chain(self.extra_series.iter())
            .enumerate()
        {
            series_labels.push(
                series
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("Series {}", index + 1)),
            );
        }
        let mut points = Vec::with_capacity(datum_count);
        for (series_index, series) in std::iter::once(&self.primary)
            .chain(self.extra_series.iter())
            .enumerate()
        {
            for index in 0..series.x.len() {
                points.push(Plot3DPoint {
                    position: [series.x[index], series.y[index], series.z[index]],
                    series: series_index,
                    index,
                });
            }
        }
        let model = Plot3DModel {
            points,
            scene,
            camera,
            kind: self.kind,
            series_labels,
            datum_count,
            z_domain: (z_min.is_finite() && z_max.is_finite()).then_some([z_min, z_max]),
            show_colorbar: self.show_colorbar,
            z_label: self.z_label.clone(),
            options: self.options.clone(),
        };
        model.layout()?;
        Ok(model)
    }

    /// Validates and resolves the layout.
    pub fn layout(&self) -> Result<Plot3DLayout, ChartError> {
        self.resolve()?.layout()
    }
}

impl_common_builder!(Plot3DChart);

/// Creates a 3D polyline chart builder from `(x, y, z)` coordinates.
pub fn line3d(x: &[f64], y: &[f64], z: &[f64]) -> Plot3DChart {
    Plot3DChart {
        kind: Plot3DKind::Line,
        primary: Plot3DSeries {
            name: None,
            x: x.to_vec(),
            y: y.to_vec(),
            z: z.to_vec(),
            color: DEFAULT_SERIES_COLOR,
        },
        extra_series: Vec::new(),
        color_values: None,
        point_sizes: None,
        color_scale: ColorScale::Viridis,
        show_colorbar: false,
        point_radius: 3.5,
        stroke_width: 2.0,
        show_points: false,
        z_label: None,
        view_angles: None,
        background: None,
        camera: None,
        options: CommonOptions {
            show_legend: false,
            opacity: 0.95,
            ..CommonOptions::default()
        },
    }
}

/// Creates a 3D scatter chart builder from `(x, y, z)` coordinates.
pub fn scatter3d(x: &[f64], y: &[f64], z: &[f64]) -> Plot3DChart {
    let mut builder = line3d(x, y, z);
    builder.kind = Plot3DKind::Scatter;
    builder.show_points = true;
    builder.point_radius = 4.2;
    builder.options.opacity = 0.88;
    builder
}

#[cfg(test)]
mod tests {
    use super::*;

    fn helix(count: usize) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
        let mut x = Vec::with_capacity(count);
        let mut y = Vec::with_capacity(count);
        let mut z = Vec::with_capacity(count);
        for index in 0..count {
            let t = index as f64 / (count - 1).max(1) as f64;
            let angle = t * std::f64::consts::TAU * 2.0;
            x.push(angle.cos() * (0.8 + 0.3 * t));
            y.push(angle.sin() * (0.8 + 0.3 * t));
            z.push(t * 2.0 - 1.0);
        }
        (x, y, z)
    }

    #[test]
    fn pick_finds_the_point_under_the_cursor() {
        let (x, y, z) = helix(32);
        let model = scatter3d(&x, &y, &z).resolve().unwrap();
        let (w, h) = (400.0, 300.0);
        let target = model.points[7];
        let screen = project_point(&model.camera, target.position, w, h).unwrap();
        let pick = model.pick(&model.camera, w, h, screen, 6.0).unwrap();
        assert_eq!(pick.point.index, 7);
        assert!(pick.distance < 0.5);
        assert!(model.pick(&model.camera, w, h, [-500.0, -500.0], 6.0).is_none());
        assert_eq!(model.tooltip_lines(&target).len(), 4);
    }

    #[test]
    fn line3d_builds_scene_and_colour_field() {
        let (x, y, z) = helix(18);
        let values: Vec<f64> = (0..x.len()).map(|index| index as f64).collect();
        let model = line3d(&x, &y, &z)
            .color_values(&values)
            .color_scale(ColorScale::Plasma)
            .stroke_width(2.4)
            .z_label("height")
            .title("Helix")
            .resolve()
            .unwrap();
        assert_eq!(model.kind, Plot3DKind::Line);
        assert_eq!(model.datum_count, x.len());
        assert_eq!(model.series_labels, vec!["Series 1".to_string()]);
        assert_eq!(model.scene.actors.len(), 1);
        assert!(model.scene.actors[0].field.is_some());
        assert!(model.show_colorbar);
        let layout = model.layout().unwrap();
        assert!(layout.bounds[3] > layout.bounds[0]);
        assert_eq!(layout.title.as_deref(), Some("Helix"));
        assert!(line3d(&[0.0], &[0.0], &[0.0]).resolve().is_err());
        assert!(line3d(&[0.0, 1.0], &[0.0], &[0.0, 1.0]).resolve().is_err());
        assert!(line3d(&[0.0, f64::NAN], &[0.0, 0.0], &[0.0, 0.0])
            .resolve()
            .is_err());
    }

    #[test]
    fn scatter3d_markers_sizes_and_axes() {
        let (x, y, z) = helix(14);
        let sizes: Vec<f64> = (0..x.len()).map(|index| 4.0 + index as f64 * 0.4).collect();
        let model = scatter3d(&x, &y, &z)
            .point_sizes(&sizes)
            .view_angles(35.0, 25.0)
            .background([0.1, 0.12, 0.16, 1.0])
            .resolve()
            .unwrap();
        assert_eq!(model.kind, Plot3DKind::Scatter);
        assert_eq!(model.scene.actors.len(), 1);
        assert!(model.scene.actors[0].dataset.cell_count() > x.len() * 4);
        assert_eq!(model.scene.background, [0.1, 0.12, 0.16, 1.0]);
        assert!(scatter3d(&x, &y, &z)
            .point_sizes(&sizes[..4])
            .resolve()
            .is_err());
        assert!(scatter3d(&x, &y, &z).show_points(false).resolve().is_err());
        let extra_x = [1.0, -1.0, 0.0];
        let extra_y = [0.0, 1.0, -1.0];
        let extra_z = [0.5, 0.5, -0.5];
        let multi = line3d(&x, &y, &z)
            .label("helix")
            .add_series("ring", &extra_x, &extra_y, &extra_z, 0xf58518)
            .resolve()
            .unwrap();
        assert_eq!(multi.scene.actors.len(), 2);
        assert_eq!(multi.series_labels, vec!["helix", "ring"]);
        assert_eq!(multi.scene.actors[1].color[..3], [0xf5 as f32 / 255.0, 0x85 as f32 / 255.0, 0x18 as f32 / 255.0]);
    }
}
