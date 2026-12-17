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
// crates/gpui-px/src/mesh_plot/{mesh_plot_chart.rs,types.rs} and
// crates/gpui-px/src/express/three_d_facets.rs (surface_isometric data shaping)
//! Pure 3D chart builders (`mesh_plot`, `surface3d`) that produce a Lace
//! [`Scene`] and [`Camera`] for the existing [`crate::scene3d`] renderers.

use super::common::{CommonOptions, impl_common_builder};
use crate::mesh::{Association, DataSet, Field};
use crate::px::ChartError;
use crate::px::color::ColorScale;
use crate::scene3d::{Actor, Camera, Scene, TransferFunction};

pub(crate) fn transfer_from_scale(scale: &ColorScale, range: [f64; 2]) -> TransferFunction {
    let stops: Vec<(f64, [f32; 4])> = (0..=8)
        .map(|index| {
            let t = f64::from(index) / 8.0;
            let rgb = scale.map(t);
            (
                t,
                [
                    f32::from(rgb.r) / 255.0,
                    f32::from(rgb.g) / 255.0,
                    f32::from(rgb.b) / 255.0,
                    1.0,
                ],
            )
        })
        .collect();
    TransferFunction::from_stops(range, &stops)
}

fn hex_rgba(hex: u32, alpha: f32) -> [f32; 4] {
    [
        f32::from(((hex >> 16) & 0xff) as u8) / 255.0,
        f32::from(((hex >> 8) & 0xff) as u8) / 255.0,
        f32::from((hex & 0xff) as u8) / 255.0,
        alpha.clamp(0.0, 1.0),
    ]
}

fn field_range(dataset: &DataSet, field_name: &str) -> Result<[f64; 2], ChartError> {
    let field = dataset
        .field(Association::Point, field_name)
        .ok_or(ChartError::invalid("field", "colouring field was not found"))?;
    let values = field
        .as_scalar()
        .ok_or(ChartError::invalid("field", "colouring field must be scalar"))?;
    if values.is_empty() {
        return Err(ChartError::invalid("field", "colouring field is empty"));
    }
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for value in values {
        if value.is_finite() {
            lo = lo.min(*value);
            hi = hi.max(*value);
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return Err(ChartError::invalid("field", "colouring field has no finite values"));
    }
    if (hi - lo).abs() <= f64::EPSILON {
        Ok([lo - 0.5, hi + 0.5])
    } else {
        Ok([lo, hi])
    }
}

/// How a mesh actor is coloured.
#[derive(Clone, Debug)]
enum MeshColour {
    Flat,
    Field {
        name: String,
        transfer: TransferFunction,
    },
    Scale {
        name: String,
        scale: ColorScale,
    },
}

/// A resolved 3D mesh chart.
#[derive(Clone, Debug)]
pub struct MeshModel {
    /// Scene handed to [`crate::scene3d::render`] / `SceneView`.
    pub scene: Scene,
    /// Fitted or user-supplied camera.
    pub camera: Camera,
    /// Shared builder options.
    pub options: CommonOptions,
}

/// Pure layout result of a 3D mesh chart.
#[derive(Clone, Debug)]
pub struct MeshLayout {
    /// Validated scene.
    pub scene: Scene,
    /// Validated camera.
    pub camera: Camera,
    /// Title text.
    pub title: Option<String>,
    /// Viewport bounds of the axis-aligned scene.
    pub bounds: [f64; 6],
}

impl MeshModel {
    /// Validates the scene and camera for presentation.
    pub fn layout(&self) -> Result<MeshLayout, ChartError> {
        self.camera
            .validate()
            .map_err(|_| ChartError::invalid("camera", "camera parameters are invalid"))?;
        self.scene
            .prepare()
            .map_err(|_| ChartError::invalid("mesh", "scene preparation failed"))?;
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
        Ok(MeshLayout {
            scene: self.scene.clone(),
            camera: self.camera,
            title: self.options.title.clone(),
            bounds,
        })
    }
}

/// Fluent builder for a 3D triangle-mesh plot backed by [`DataSet`].
pub struct MeshPlotChart {
    dataset: DataSet,
    colour: MeshColour,
    pub(crate) options: CommonOptions,
    wireframe: bool,
    background: Option<[f32; 4]>,
    camera: Option<Camera>,
    orbit: Option<(f32, f32)>,
}

impl MeshPlotChart {
    /// Colours the mesh by a scalar point field with an explicit transfer function.
    pub fn color_by(mut self, field: impl Into<String>, transfer: TransferFunction) -> Self {
        self.colour = MeshColour::Field {
            name: field.into(),
            transfer,
        };
        self
    }

    /// Colours the mesh by a scalar point field through a [`ColorScale`].
    pub fn color_scale(mut self, field: impl Into<String>, scale: ColorScale) -> Self {
        self.colour = MeshColour::Scale {
            name: field.into(),
            scale,
        };
        self
    }

    /// Enables or disables wireframe overlay.
    pub fn wireframe(mut self, wireframe: bool) -> Self {
        self.wireframe = wireframe;
        self
    }

    /// Sets the scene background RGBA in `[0, 1]`.
    pub fn background(mut self, rgba: [f32; 4]) -> Self {
        self.background = Some(rgba);
        self
    }

    /// Fixes the camera.
    pub fn camera(mut self, camera: Camera) -> Self {
        self.camera = Some(camera);
        self
    }

    /// Orbits the fitted camera by azimuth/elevation radians.
    pub fn orbit(mut self, azimuth: f32, elevation: f32) -> Self {
        self.orbit = Some((azimuth, elevation));
        self
    }

    /// Validates the mesh and builds the scene and camera.
    pub fn resolve(&self) -> Result<MeshModel, ChartError> {
        if self.dataset.point_count() == 0 || self.dataset.cell_count() == 0 {
            return Err(ChartError::invalid("mesh", "mesh dataset must not be empty"));
        }
        self.dataset
            .validate()
            .map_err(|_| ChartError::invalid("mesh", "mesh dataset is invalid"))?;
        let mut actor = Actor::new(self.dataset.clone()).wireframe(self.wireframe);
        actor = actor.opacity(self.options.opacity);
        if let Some(hex) = self.options.color {
            actor = actor.color(hex_rgba(hex, 1.0));
        }
        match &self.colour {
            MeshColour::Flat => {}
            MeshColour::Field { name, transfer } => {
                actor = actor.coloured_by(name.clone(), transfer.clone());
            }
            MeshColour::Scale { name, scale } => {
                let range = field_range(&self.dataset, name)?;
                actor = actor.coloured_by(name.clone(), transfer_from_scale(scale, range));
            }
        }
        let mut scene = Scene::new().with_actor(actor);
        if let Some(background) = self.background {
            scene.background = background;
        }
        let mut camera = self
            .camera
            .or_else(|| scene.bounds().map(Camera::fitted))
            .unwrap_or_default();
        if let Some((azimuth, elevation)) = self.orbit {
            camera.orbit(azimuth, elevation);
        }
        let model = MeshModel {
            scene,
            camera,
            options: self.options.clone(),
        };
        // Validate eagerly so builder errors surface at `.build(cx)`.
        model.layout()?;
        Ok(model)
    }

    /// Validates and resolves the layout.
    pub fn layout(&self) -> Result<MeshLayout, ChartError> {
        self.resolve()?.layout()
    }
}

impl_common_builder!(MeshPlotChart);

/// Creates a 3D mesh plot builder over a [`DataSet`].
pub fn mesh_plot(dataset: DataSet) -> MeshPlotChart {
    MeshPlotChart {
        dataset,
        colour: MeshColour::Flat,
        options: CommonOptions::default(),
        wireframe: false,
        background: None,
        camera: None,
        orbit: None,
    }
}

/// A resolved 3D surface chart.
#[derive(Clone, Debug)]
pub struct Surface3DModel {
    /// Scene handed to [`crate::scene3d::render`] / `SceneView`.
    pub scene: Scene,
    /// Fitted camera.
    pub camera: Camera,
    /// Shared builder options.
    pub options: CommonOptions,
}

/// Pure layout result of a 3D surface chart.
#[derive(Clone, Debug)]
pub struct Surface3DLayout {
    /// Validated scene.
    pub scene: Scene,
    /// Validated camera.
    pub camera: Camera,
    /// Title text.
    pub title: Option<String>,
    /// Scene bounds `[min_x,min_y,min_z,max_x,max_y,max_z]`.
    pub bounds: [f64; 6],
}

impl Surface3DModel {
    /// Validates the scene and camera for presentation.
    pub fn layout(&self) -> Result<Surface3DLayout, ChartError> {
        self.camera
            .validate()
            .map_err(|_| ChartError::invalid("camera", "camera parameters are invalid"))?;
        self.scene
            .prepare()
            .map_err(|_| ChartError::invalid("surface", "scene preparation failed"))?;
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
        Ok(Surface3DLayout {
            scene: self.scene.clone(),
            camera: self.camera,
            title: self.options.title.clone(),
            bounds,
        })
    }
}

/// Fluent builder for a 3D height-field surface.
pub struct Surface3DChart {
    z: Vec<f64>,
    width: usize,
    height: usize,
    x_values: Option<Vec<f64>>,
    y_values: Option<Vec<f64>>,
    pub(crate) options: CommonOptions,
    color_scale: ColorScale,
    wireframe: bool,
    z_scale: f64,
    background: Option<[f32; 4]>,
    orbit: Option<(f32, f32)>,
    camera: Option<Camera>,
}

impl Surface3DChart {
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

    /// Sets the colour scale.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggles wireframe overlay.
    pub fn wireframe(mut self, wireframe: bool) -> Self {
        self.wireframe = wireframe;
        self
    }

    /// Scales the height field before meshing.
    pub fn z_scale(mut self, scale: f64) -> Self {
        self.z_scale = if scale.is_finite() && scale != 0.0 {
            scale
        } else {
            1.0
        };
        self
    }

    /// Sets the scene background.
    pub fn background(mut self, rgba: [f32; 4]) -> Self {
        self.background = Some(rgba);
        self
    }

    /// Orbits the fitted camera by azimuth/elevation radians.
    pub fn orbit(mut self, azimuth: f32, elevation: f32) -> Self {
        self.orbit = Some((azimuth, elevation));
        self
    }

    /// Fixes the camera.
    pub fn camera(mut self, camera: Camera) -> Self {
        self.camera = Some(camera);
        self
    }

    /// Validates grid/axes and builds the mesh scene.
    pub fn resolve(&self) -> Result<Surface3DModel, ChartError> {
        if self.width < 2 || self.height < 2 {
            return Err(ChartError::invalid(
                "grid",
                "width and height must each be at least 2",
            ));
        }
        let expected = self.width * self.height;
        if self.z.len() != expected {
            return Err(ChartError::LengthMismatch {
                x_field: "grid",
                y_field: "z",
                x_len: expected,
                y_len: self.z.len(),
            });
        }
        if self.z.iter().any(|value| !value.is_finite()) {
            return Err(ChartError::invalid("z", "values must be finite"));
        }
        let xs: Vec<f64> = match &self.x_values {
            Some(values) => {
                if values.len() != self.width {
                    return Err(ChartError::LengthMismatch {
                        x_field: "x",
                        y_field: "width",
                        x_len: values.len(),
                        y_len: self.width,
                    });
                }
                if values.iter().any(|value| !value.is_finite())
                    || values.windows(2).any(|pair| pair[1] <= pair[0])
                {
                    return Err(ChartError::invalid(
                        "x",
                        "coordinates must be finite and increasing",
                    ));
                }
                values.clone()
            }
            None => (0..self.width).map(|index| index as f64).collect(),
        };
        let ys: Vec<f64> = match &self.y_values {
            Some(values) => {
                if values.len() != self.height {
                    return Err(ChartError::LengthMismatch {
                        x_field: "y",
                        y_field: "height",
                        x_len: values.len(),
                        y_len: self.height,
                    });
                }
                if values.iter().any(|value| !value.is_finite())
                    || values.windows(2).any(|pair| pair[1] <= pair[0])
                {
                    return Err(ChartError::invalid(
                        "y",
                        "coordinates must be finite and increasing",
                    ));
                }
                values.clone()
            }
            None => (0..self.height).map(|index| index as f64).collect(),
        };
        let scaled: Vec<f64> = self.z.iter().map(|value| value * self.z_scale).collect();
        let mut positions = Vec::with_capacity(expected);
        for row in 0..self.height {
            for col in 0..self.width {
                positions.push([xs[col], ys[row], scaled[row * self.width + col]]);
            }
        }
        let mut triangles = Vec::with_capacity((self.width - 1) * (self.height - 1) * 2);
        for row in 0..self.height - 1 {
            for col in 0..self.width - 1 {
                let a = (row * self.width + col) as u32;
                let b = a + 1;
                let c = a + self.width as u32;
                let d = c + 1;
                triangles.push([a, b, d]);
                triangles.push([a, d, c]);
            }
        }
        let dataset = DataSet::surface("surface3d", positions, &triangles)
            .with_field(Field::scalar("height", scaled.clone()));
        let (lo, hi) = scaled.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), value| {
            (lo.min(*value), hi.max(*value))
        });
        let range = if (hi - lo).abs() <= f64::EPSILON {
            [lo - 0.5, hi + 0.5]
        } else {
            [lo, hi]
        };
        let transfer = transfer_from_scale(&self.color_scale, range);
        let actor = Actor::new(dataset)
            .coloured_by("height", transfer)
            .wireframe(self.wireframe)
            .opacity(self.options.opacity);
        let mut scene = Scene::new().with_actor(actor);
        if let Some(background) = self.background {
            scene.background = background;
        }
        let mut camera = self
            .camera
            .or_else(|| scene.bounds().map(Camera::fitted))
            .unwrap_or_default();
        if let Some((azimuth, elevation)) = self.orbit {
            camera.orbit(azimuth, elevation);
        }
        let model = Surface3DModel {
            scene,
            camera,
            options: self.options.clone(),
        };
        model.layout()?;
        Ok(model)
    }

    /// Validates and resolves the layout.
    pub fn layout(&self) -> Result<Surface3DLayout, ChartError> {
        self.resolve()?.layout()
    }
}

impl_common_builder!(Surface3DChart);

/// Creates a 3D height-field surface builder from row-major `z` values.
pub fn surface3d(z: &[f64], width: usize, height: usize) -> Surface3DChart {
    let options = CommonOptions {
        opacity: 1.0,
        ..CommonOptions::default()
    };
    Surface3DChart {
        z: z.to_vec(),
        width,
        height,
        x_values: None,
        y_values: None,
        options,
        color_scale: ColorScale::default(),
        wireframe: false,
        z_scale: 1.0,
        background: None,
        orbit: None,
        camera: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(w: usize, h: usize) -> Vec<f64> {
        (0..w * h)
            .map(|index| {
                let x = (index % w) as f64 * 0.5;
                let y = (index / w) as f64 * 0.5;
                (x * 0.7).sin() * (y * 0.6).cos()
            })
            .collect()
    }

    #[test]
    fn surface3d_builds_a_renderable_scene() {
        let layout = surface3d(&grid(8, 6), 8, 6)
            .title("Surface")
            .orbit(0.4, 0.2)
            .layout()
            .unwrap();
        assert!(layout.camera.validate().is_ok());
        assert!(layout.scene.bounds().is_some());
        assert!(layout.bounds[3] >= layout.bounds[0]);
        assert_eq!(layout.title.as_deref(), Some("Surface"));
        assert!(surface3d(&grid(8, 6), 8, 6).x(&[1.0, 2.0]).resolve().is_err());
        assert!(surface3d(&[1.0], 1, 1).resolve().is_err());
    }

    #[test]
    fn mesh_plot_builds_scene_with_field_colour() {
        let dataset = DataSet::surface(
            "quad",
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2], [0, 2, 3]],
        )
        .with_field(Field::scalar("v", vec![0.0, 1.0, 2.0, 3.0]));
        let layout = mesh_plot(dataset.clone())
            .title("Mesh")
            .color_scale("v", ColorScale::Viridis)
            .wireframe(true)
            .layout()
            .unwrap();
        assert!(layout.camera.validate().is_ok());
        assert!(layout.scene.bounds().is_some());
        assert!(mesh_plot(dataset)
            .color_by("missing", TransferFunction::viridis([0.0, 1.0]))
            .resolve()
            .is_err());
    }
}
