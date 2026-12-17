//! Offscreen `wgpu` 31 presenter: the same [`ScenePresenter`] seam as the
//! software rasterizer, drawn on the GPU and read back as an RGBA frame.
//!
//! The transport is the one described in
//! `docs/research/2026-12-lace-viz-inventory.md` §3.5: a standalone headless
//! device renders into an owned offscreen target, the frame is copied back and
//! [`SceneView`](crate::SceneView) uploads it with `Window::paint_image`, the
//! same path the CPU frame takes. There is no custom draw, no second GPUI
//! backend, and no `unsafe`.
//!
//! The renderer itself lives in `lace_viz::scene3d::gpu` (behind the same
//! `wgpu` feature), because that is where the prepared chunks, LUT packing and
//! per-actor uniforms are already modelled. This module owns what is
//! host-specific: opening the device, caching the uploaded scene, resizing the
//! target and falling back to the CPU rasterizer.
//!
//! Fallback is deliberate: no adapter, a failed device request, a lost device
//! or an unsupported format switches this presenter to [`CpuRaster`] for good
//! and records why in [`WgpuPresenter::status`]. Rendering a scene never
//! panics because the machine has no usable GPU.

use std::sync::Arc;

use lace_viz::scene3d::gpu::{GpuRenderError, GpuRenderer, GpuScene, GpuTarget};
use lace_viz::scene3d::raster::Frame;
use lace_viz::scene3d::{
    Actor, Camera, ClipPlane, PreparedScene, Scene, SceneError, TransferFunction,
};

use crate::presenter::{CpuRaster, ScenePresenter};

/// The offscreen GPU presenter with a software fallback.
pub struct WgpuPresenter {
    backend: Backend,
    /// Why the GPU path is unavailable or was abandoned, if it was.
    status: String,
}

enum Backend {
    Gpu(Box<GpuState>),
    Cpu(CpuRaster),
}

struct GpuState {
    renderer: GpuRenderer,
    target: GpuTarget,
    uploaded: UploadCache,
    adapter: String,
}

/// GPU uploads keyed by the prepared geometry and effective materials.
///
/// Shared by the offscreen readback presenter and the shared-texture presenter
/// so both keep geometry on the GPU across frames.
pub(crate) struct UploadCache {
    uploaded: Option<Uploaded>,
}

struct Uploaded {
    key: UploadKey,
    scene: GpuScene,
}

impl UploadCache {
    pub(crate) fn new() -> Self {
        Self { uploaded: None }
    }

    /// Returns the uploaded scene for `scene`, uploading when geometry or
    /// materials changed since the cached upload.
    pub(crate) fn prepare(
        &mut self,
        renderer: &GpuRenderer,
        scene: &Scene,
    ) -> Result<&mut GpuScene, GpuRenderError> {
        let prepared: Arc<PreparedScene> = scene.prepare()?;
        let key = UploadKey {
            geometry: Arc::as_ptr(&prepared) as *const () as usize,
            materials: Materials::of(scene),
        };
        let stale = self
            .uploaded
            .as_ref()
            .is_none_or(|uploaded| uploaded.key != key);
        if stale {
            self.uploaded = Some(Uploaded {
                key,
                scene: renderer.upload(scene)?,
            });
        }
        Ok(&mut self.uploaded.as_mut().expect("uploaded above").scene)
    }
}

/// Identity of everything an upload baked into GPU buffers.
///
/// Geometry comes from the prepared scene (one `Arc` per revision); materials
/// are cheap to collect and compare here, so a transfer-range or opacity
/// change re-uploads without a scene revision bump.
#[derive(PartialEq)]
struct UploadKey {
    geometry: usize,
    materials: Materials,
}

#[derive(PartialEq)]
struct Materials {
    actors: Vec<Material>,
    background: [u32; 4],
}

#[derive(PartialEq)]
struct Material {
    transfer: Option<TransferFunction>,
    opacity: u32,
    color: [u32; 4],
    clip: Vec<[u64; 4]>,
    wireframe: bool,
}

impl Materials {
    fn of(scene: &Scene) -> Self {
        Self {
            actors: scene
                .actors
                .iter()
                .filter(|actor| actor.visible)
                .map(Material::of)
                .collect(),
            background: scene.background.map(f32::to_bits),
        }
    }
}

impl Material {
    fn of(actor: &Actor) -> Self {
        Self {
            transfer: actor.transfer.clone(),
            opacity: actor.opacity.to_bits(),
            color: actor.color.map(f32::to_bits),
            clip: actor.clip_planes.iter().map(ClipPlane::bits).collect(),
            wireframe: actor.wireframe,
        }
    }
}

trait ClipPlaneBits {
    fn bits(&self) -> [u64; 4];
}

impl ClipPlaneBits for ClipPlane {
    fn bits(&self) -> [u64; 4] {
        [
            self.normal[0].to_bits(),
            self.normal[1].to_bits(),
            self.normal[2].to_bits(),
            self.origin[0]
                .to_bits()
                .wrapping_mul(31)
                .wrapping_add(self.origin[1].to_bits())
                .wrapping_mul(31)
                .wrapping_add(self.origin[2].to_bits()),
        ]
    }
}

impl Default for WgpuPresenter {
    fn default() -> Self {
        Self::new()
    }
}

impl WgpuPresenter {
    /// Opens a GPU device, or falls back to the CPU rasterizer.
    ///
    /// Never fails: a missing adapter is a normal condition on servers,
    /// containers and remote sessions, so the presenter degrades to
    /// [`CpuRaster`] and explains itself in [`Self::status`].
    #[must_use]
    pub fn new() -> Self {
        match GpuState::open() {
            Ok(state) => {
                let adapter = state.adapter.clone();
                Self {
                    backend: Backend::Gpu(Box::new(state)),
                    status: adapter,
                }
            }
            Err(reason) => Self {
                backend: Backend::Cpu(CpuRaster::new()),
                status: reason,
            },
        }
    }

    /// Whether frames are rendered on the GPU.
    #[must_use]
    pub fn is_gpu(&self) -> bool {
        matches!(self.backend, Backend::Gpu(_))
    }

    /// The backend description, or the reason the CPU took over.
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }
}

impl GpuState {
    fn open() -> Result<Self, String> {
        let renderer = GpuRenderer::new(wgpu::TextureFormat::Rgba8Unorm).map_err(|error| {
            match &error {
                GpuRenderError::NoAdapter => "CPU fallback: no wgpu adapter available".to_string(),
                other => format!("CPU fallback: {other}"),
            }
        })?;
        let adapter = renderer.adapter_info().map_or_else(
            || format!("wgpu 31 · {:?}", wgpu::Backends::PRIMARY),
            |info| {
                format!(
                    "wgpu 31 · {} · {:?}",
                    info.name,
                    info.backend
                )
            },
        );
        // A one-pixel target: the real one is created on the first frame.
        let target = renderer
            .create_target(1, 1)
            .map_err(|error| format!("CPU fallback: {error}"))?;
        Ok(Self {
            renderer,
            target,
            uploaded: UploadCache::new(),
            adapter,
        })
    }

    fn render(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        width: u32,
        height: u32,
    ) -> Result<Frame, GpuRenderError> {
        if self.target.width != width || self.target.height != height {
            self.target = self.renderer.create_target(width, height)?;
        }
        let uploaded = self.uploaded.prepare(&self.renderer, scene)?;
        self.renderer.render(uploaded, camera, &self.target)?;
        self.renderer.read_rgba(&self.target)
    }
}

impl ScenePresenter for WgpuPresenter {
    fn frame(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        width: u32,
        height: u32,
    ) -> Result<Frame, SceneError> {
        if let Backend::Gpu(state) = &mut self.backend {
            match state.render(scene, camera, width, height) {
                Ok(frame) => return Ok(frame),
                // Scene preparation and precision errors are the scene's, not
                // the transport's; report them to the view like the CPU path.
                Err(GpuRenderError::Scene(error)) => return Err(error),
                Err(error) => {
                    // Device loss or a validation failure: stop trying and let
                    // the software rasterizer take over from here on.
                    self.status = format!("CPU fallback after GPU error: {error}");
                    self.backend = Backend::Cpu(CpuRaster::new());
                }
            }
        }
        match &mut self.backend {
            Backend::Cpu(cpu) => cpu.frame(scene, camera, width, height),
            Backend::Gpu(_) => unreachable!("the GPU path returns or falls back above"),
        }
    }

    fn describe(&self) -> String {
        if self.is_gpu() {
            format!("GPU offscreen · {}", self.status)
        } else {
            format!("CPU raster · {}", self.status)
        }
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
            .with_field(Field::scalar(
                "p",
                (0..64).map(f64::from).collect::<Vec<f64>>(),
            ));
        Scene::new().with_actor(
            Actor::new(dataset).coloured_by("p", TransferFunction::viridis([0.0, 63.0])),
        )
    }

    #[test]
    fn the_presenter_always_returns_a_frame() {
        let scene = scene();
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut presenter = WgpuPresenter::new();
        let frame = presenter.frame(&scene, &camera, 48, 32).unwrap();
        assert_eq!((frame.width, frame.height), (48, 32));
        assert_eq!(frame.rgba.len(), 48 * 32 * 4);
        // Either a real GPU adapter, or a reason string; never empty.
        assert!(!presenter.status().is_empty());
    }

    #[test]
    fn resizing_the_target_keeps_the_frame_size_in_step() {
        let scene = scene();
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut presenter = WgpuPresenter::new();
        let first = presenter.frame(&scene, &camera, 32, 24).unwrap();
        assert_eq!((first.width, first.height), (32, 24));
        let second = presenter.frame(&scene, &camera, 64, 16).unwrap();
        assert_eq!((second.width, second.height), (64, 16));
    }

    #[test]
    fn a_changed_material_is_re_uploaded() {
        let mut scene = scene();
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut presenter = WgpuPresenter::new();
        let before = presenter.frame(&scene, &camera, 24, 24).unwrap();
        scene.actors[0].opacity = 0.4;
        let after = presenter.frame(&scene, &camera, 24, 24).unwrap();
        assert_eq!(before.width, after.width);
        if presenter.is_gpu() {
            assert_ne!(before.rgba, after.rgba);
        }
    }
}
