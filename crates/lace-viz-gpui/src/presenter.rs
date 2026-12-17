//! Scene presenters: turn a [`Scene`] and [`Camera`] into a raster [`Frame`].
//!
//! The boundary type is [`Frame`] — the same RGBA8 buffer the CPU rasterizer
//! produces, the PNG exporter writes and the offscreen `wgpu` presenter
//! reads back. Keeping presenters on that type means [`crate::view`]
//! never learns which transport produced a picture.

use lace_viz::scene3d::raster::{Frame, render};
use lace_viz::scene3d::{Camera, Scene, SceneError};

/// Renders a scene at physical device-pixel dimensions.
///
/// `Send` so a presenter can move to a worker thread once readback latency
/// matters; [`ScenePresenter::frame`] itself is synchronous.
pub trait ScenePresenter: Send {
    /// Produces the frame for `scene` seen from `camera` at `width`×`height`
    /// device pixels.
    ///
    /// # Errors
    ///
    /// Returns a [`SceneError`] for invalid dimensions, camera or material
    /// state, a missing colouring field, or an exhausted render budget.
    fn frame(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        width: u32,
        height: u32,
    ) -> Result<Frame, SceneError>;

    /// A short description of the active transport for status lines.
    fn describe(&self) -> String {
        String::from("CPU raster")
    }
}

/// The software-rasterizer presenter: deterministic, headless-testable, no GPU
/// and no `unsafe`.
///
/// This is transport 1 of the plan in `docs/research/2026-12-lace-viz-inventory.md`
/// (§3.5). The offscreen `wgpu` presenter (`crate::gpu::WgpuPresenter`, behind
/// the `wgpu` feature) implements the same trait and returns the same
/// [`Frame`], and falls back to this presenter when no GPU can be opened.
#[derive(Debug, Default, Clone, Copy)]
pub struct CpuRaster;

impl CpuRaster {
    /// Creates a CPU-rasterizing presenter.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl ScenePresenter for CpuRaster {
    fn frame(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        width: u32,
        height: u32,
    ) -> Result<Frame, SceneError> {
        render(scene, camera, width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lace_viz::mesh::{DataSet, Field};
    use lace_viz::scene3d::{Actor, TransferFunction};

    fn scene() -> Scene {
        let dataset = DataSet::structured_grid("grid", [4; 3], [-1.0; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar("p", (0..64).map(f64::from).collect::<Vec<f64>>()));
        Scene::new().with_actor(
            Actor::new(dataset).coloured_by("p", TransferFunction::viridis([0.0, 63.0])),
        )
    }

    #[test]
    fn cpu_raster_returns_a_frame_at_the_requested_device_size() {
        let scene = scene();
        let mut presenter = CpuRaster::new();
        let camera = Camera::fitted(scene.bounds().unwrap());
        let frame = presenter.frame(&scene, &camera, 64, 32).unwrap();
        assert_eq!((frame.width, frame.height), (64, 32));
        assert_eq!(frame.rgba.len(), 64 * 32 * 4);
    }

    #[test]
    fn cpu_raster_rejects_zero_sized_targets() {
        let scene = scene();
        let mut presenter = CpuRaster::new();
        let camera = Camera::fitted(scene.bounds().unwrap());
        assert!(presenter.frame(&scene, &camera, 0, 32).is_err());
    }
}
