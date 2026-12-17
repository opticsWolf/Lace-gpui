//! Transport 3: zero-copy shared D3D11/D3D12 texture presentation.
//!
//! The D3D11 renderer behind gpui-fast (through the patched
//! `gpui-fast-d3d11` crate) allocates a `D3D11_RESOURCE_MISC_SHARED_NTHANDLE`
//! texture for a [`gpui_kit::DynamicTexture`] and exports an NT handle. A
//! headless wgpu 31 DX12 device on the same adapter opens that handle, wraps
//! the `ID3D12Resource` as a wgpu texture, and the [`GpuRenderer`] draws the
//! scene straight into it. GPUI's D3D11 renderer samples the same texture
//! through its shader resource view, so no RGBA frame crosses the CPU.
//!
//! All `unsafe` interop for transport 3 lives in this module. Every transport
//! failure (no DX12 adapter for the D3D11 LUID, a failed shared-texture
//! allocation, import or wait, or a lost device) falls back to the offscreen
//! [`WgpuPresenter`] readback path, and that presenter in turn falls back to
//! [`CpuRaster`](crate::CpuRaster); presentation never panics because sharing
//! is unavailable.
//!
//! Synchronization uses a GPU-completion wait after each render
//! (`Device::poll(PollType::Wait)`) before the frame is marked ready on the
//! D3D11 side. A shared fence is a possible future optimization.

use std::sync::{Arc, Mutex};

use gpui_kit::{DevicePixels, DynamicTexture, Size};
use gpui_renderer_d3d11::fast::shared_textures;
use lace_viz::scene3d::gpu::{GpuRenderError, GpuRenderer, GpuTarget};
use lace_viz::scene3d::raster::Frame;
use lace_viz::scene3d::{Camera, Scene, SceneError};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::gpu::{UploadCache, WgpuPresenter};
use crate::presenter::{PresentTarget, Presented, ScenePresenter};

/// Format shared by the D3D11 dynamic texture and the wgpu DX12 target.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// Presents through a zero-copy shared D3D11/D3D12 texture, with two fallback
/// stages: the wgpu offscreen readback presenter, then the CPU rasterizer.
#[derive(Default)]
pub struct SharedTexturePresenter {
    shared: Option<Box<SharedState>>,
    fallback: Option<Box<WgpuPresenter>>,
    /// Set once sharing is abandoned; from then on `fallback` owns presentation.
    fallback_reason: Option<String>,
}

impl SharedTexturePresenter {
    /// Creates a presenter that attempts the shared texture on its first
    /// frame. Nothing is opened until [`ScenePresenter::present`] runs.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the next frame is expected to use the shared texture path.
    ///
    /// This is true before the first attempt as well as while sharing is
    /// active; inspect [`ScenePresenter::describe`] for the live transport.
    #[must_use]
    pub fn is_shared(&self) -> bool {
        self.fallback_reason.is_none()
    }

    fn fallback_mut(&mut self) -> &mut WgpuPresenter {
        self.fallback
            .get_or_insert_with(|| Box::new(WgpuPresenter::new()))
    }

    fn abandon(&mut self, reason: String) {
        // Dropping the state releases the D3D11 registration and wgpu target.
        self.shared = None;
        self.fallback_reason = Some(reason);
    }
}

impl ScenePresenter for SharedTexturePresenter {
    fn frame(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        width: u32,
        height: u32,
    ) -> Result<Frame, SceneError> {
        self.fallback_mut().frame(scene, camera, width, height)
    }

    fn present(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        width: u32,
        height: u32,
    ) -> Result<Presented, SceneError> {
        if self.fallback_reason.is_none() {
            if self.shared.is_none() {
                match SharedState::open() {
                    Ok(state) => self.shared = Some(Box::new(state)),
                    Err(reason) => self.fallback_reason = Some(reason),
                }
            }
            if let Some(shared) = &mut self.shared {
                match shared.present(scene, camera, width, height) {
                    Ok(texture) => return Ok(Presented::DynamicTexture(texture)),
                    // Scene preparation and precision errors belong to the
                    // scene, not the transport; report them like the CPU path.
                    Err(PresentError::Scene(error)) => return Err(error),
                    Err(PresentError::Transport(reason)) => self.abandon(reason),
                }
            }
        }
        self.fallback_mut().present(scene, camera, width, height)
    }

    fn describe(&self) -> String {
        if let Some(shared) = &self.shared {
            return format!("GPU shared texture · zero-copy D3D11/D3D12 · {}", shared.adapter);
        }
        if let Some(reason) = &self.fallback_reason {
            return match &self.fallback {
                Some(fallback) => format!("{} · shared fallback: {reason}", fallback.describe()),
                None => format!("GPU offscreen / CPU fallback · shared unavailable: {reason}"),
            };
        }
        String::from("GPU shared texture · zero-copy D3D11/D3D12 · ready")
    }

    fn target(&self) -> PresentTarget {
        if self.fallback_reason.is_none() {
            PresentTarget::DynamicTexture
        } else {
            PresentTarget::Image
        }
    }
}

enum PresentError {
    Scene(SceneError),
    Transport(String),
}

/// The DX12 device and shared target owned by the active zero-copy transport.
struct SharedState {
    renderer: GpuRenderer,
    device: Arc<wgpu::Device>,
    uploaded: UploadCache,
    target: Option<SharedTarget>,
    /// The LUID both devices must share, as `[LowPart, HighPart]`.
    adapter_luid: [u32; 2],
    adapter: String,
    error_slot: Arc<Mutex<Option<String>>>,
    lost_slot: Arc<Mutex<Option<String>>>,
}

struct SharedTarget {
    dynamic: DynamicTexture,
    target: GpuTarget,
}

impl Drop for SharedTarget {
    fn drop(&mut self) {
        // Remove the D3D11 sprite registration first, then retire the
        // dynamic texture metadata. The D3D12 resource is owned by `target`
        // and drops with this struct.
        shared_textures::remove_shared_texture(self.dynamic.id());
        self.dynamic.remove();
    }
}

impl SharedState {
    fn open() -> Result<Self, String> {
        let adapter_luid = shared_textures::adapter_luid()
            .map_err(|error| format!("D3D11 adapter LUID unavailable: {error:#}"))?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::DX12));
        let adapter = adapters
            .into_iter()
            .find(|adapter| adapter_luid_of(adapter) == Some(adapter_luid))
            .ok_or_else(|| {
                format!(
                    "no DX12 adapter matches D3D11 LUID {}:{}",
                    adapter_luid[1], adapter_luid[0]
                )
            })?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("lace-viz shared texture renderer"),
            ..Default::default()
        }))
        .map_err(|error| format!("DX12 device request failed: {error}"))?;
        let device = Arc::new(device);

        let error_slot = Arc::new(Mutex::new(None));
        let captured = Arc::clone(&error_slot);
        device.on_uncaptured_error(Arc::new(move |error| {
            if let Ok(mut slot) = captured.lock() {
                *slot = Some(format!("wgpu error: {error}"));
            }
        }));
        let lost_slot = Arc::new(Mutex::new(None));
        let lost = Arc::clone(&lost_slot);
        device.set_device_lost_callback(move |reason, message| {
            if let Ok(mut slot) = lost.lock() {
                *slot = Some(format!("wgpu device lost ({reason:?}): {message}"));
            }
        });

        let renderer = GpuRenderer::from_shared_device(
            Arc::clone(&device),
            Arc::new(queue),
            FORMAT,
        )
        .map_err(|error| format!("DX12 renderer failed: {error}"))?;
        let adapter = format!("wgpu 31 DX12 · {} · LUID {}:{}", info.name, adapter_luid[1], adapter_luid[0]);
        Ok(Self {
            renderer,
            device,
            uploaded: UploadCache::new(),
            target: None,
            adapter_luid,
            adapter,
            error_slot,
            lost_slot,
        })
    }

    fn recorded_error(&self) -> Option<String> {
        if let Some(error) = self.error_slot.lock().ok().and_then(|slot| slot.clone()) {
            return Some(error);
        }
        self.lost_slot.lock().ok().and_then(|slot| slot.clone())
    }

    fn present(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        width: u32,
        height: u32,
    ) -> Result<DynamicTexture, PresentError> {
        if let Some(error) = self.recorded_error() {
            return Err(PresentError::Transport(error));
        }
        self.ensure_target(width, height)
            .map_err(PresentError::Transport)?;
        let uploaded = match self.uploaded.prepare(&self.renderer, scene) {
            Ok(uploaded) => uploaded,
            Err(GpuRenderError::Scene(error)) => return Err(PresentError::Scene(error)),
            Err(error) => {
                return Err(PresentError::Transport(format!(
                    "scene upload failed: {error}"
                )));
            }
        };
        let target = &self
            .target
            .as_ref()
            .expect("target ensured above")
            .target;
        let dynamic = self
            .target
            .as_ref()
            .expect("target ensured above")
            .dynamic;
        self.renderer
            .render(uploaded, camera, target)
            .map_err(|error| PresentError::Transport(format!("shared render failed: {error}")))?;
        // GPUI's D3D11 renderer samples this texture on its own command
        // stream. Wait for the DX12 submission before marking the frame ready.
        match self.renderer.device().poll(wgpu::PollType::wait_indefinitely()) {
            Ok(status) if status.wait_finished() => {}
            Ok(status) => {
                return Err(PresentError::Transport(format!(
                    "GPU did not finish before present: {status:?}"
                )));
            }
            Err(error) => {
                return Err(PresentError::Transport(format!(
                    "GPU wait before present failed: {error}"
                )));
            }
        }
        if let Some(error) = self.recorded_error() {
            return Err(PresentError::Transport(error));
        }
        Ok(dynamic)
    }

    fn ensure_target(&mut self, width: u32, height: u32) -> Result<(), String> {
        if self
            .target
            .as_ref()
            .is_some_and(|target| target.target.width == width && target.target.height == height)
        {
            return Ok(());
        }
        // Release the old registration and wgpu target before replacing it.
        self.target = None;
        let (Ok(width_px), Ok(height_px)) =
            (i32::try_from(width), i32::try_from(height))
        else {
            return Err(format!("shared texture size {width}x{height} is out of range"));
        };
        if width == 0 || height == 0 {
            return Err(format!("shared texture size {width}x{height} is empty"));
        }
        let size = Size::new(DevicePixels(width_px), DevicePixels(height_px));
        let dynamic = DynamicTexture::new_gpu(size)
            .map_err(|error| format!("dynamic texture allocation failed: {error:#}"))?;
        let shared = match shared_textures::create_shared_texture(dynamic.id(), size) {
            Ok(shared) => shared,
            Err(error) => {
                dynamic.remove();
                return Err(format!("D3D11 shared texture creation failed: {error:#}"));
            }
        };
        if shared.adapter_luid != self.adapter_luid {
            // SAFETY: `shared.handle` is the live NT handle exported by
            // `create_shared_texture` and has not been transferred; close it
            // before dropping the registration and metadata.
            let _ = unsafe { CloseHandle(HANDLE(shared.handle as *mut core::ffi::c_void)) };
            shared_textures::remove_shared_texture(dynamic.id());
            dynamic.remove();
            return Err(format!(
                "D3D11 LUID {}:{} no longer matches DX12 LUID {}:{}",
                shared.adapter_luid[1],
                shared.adapter_luid[0],
                self.adapter_luid[1],
                self.adapter_luid[0]
            ));
        }
        let texture = match self.import_texture(shared.handle, width, height) {
            Ok(texture) => texture,
            Err(error) => {
                shared_textures::remove_shared_texture(dynamic.id());
                dynamic.remove();
                return Err(error);
            }
        };
        let target = match self.renderer.wrap_target(texture, width, height) {
            Ok(target) => target,
            Err(error) => {
                shared_textures::remove_shared_texture(dynamic.id());
                dynamic.remove();
                return Err(format!("wrapping shared texture as target failed: {error}"));
            }
        };
        self.target = Some(SharedTarget { dynamic, target });
        if let Some(error) = self.recorded_error() {
            self.target = None;
            return Err(error);
        }
        Ok(())
    }

    /// Opens `handle` on the DX12 device, wraps the resource as a wgpu
    /// texture, and closes the caller-owned NT handle.
    fn import_texture(
        &self,
        handle: isize,
        width: u32,
        height: u32,
    ) -> Result<wgpu::Texture, String> {
        let raw_handle = HANDLE(handle as *mut core::ffi::c_void);
        // SAFETY: `self.device` is a live wgpu device on the DX12 backend, so
        // its hal handle is a live `ID3D12Device`; the guard borrows it for
        // the import below.
        let Some(hal_device) = (unsafe { self.device.as_hal::<wgpu_hal::dx12::Api>() }) else {
            // SAFETY: `raw_handle` was exported by the D3D11 texture and is
            // owned by this call; close it even when the backend is unexpected.
            unsafe {
                let _ = CloseHandle(raw_handle);
            }
            return Err(String::from("wgpu device is not a DX12 device"));
        };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: `hal_device.raw_device()` is the live D3D12 device that
        // created this wgpu device, `raw_handle` is a valid shared NT handle
        // from the D3D11 texture on the same adapter, and `resource` is a
        // valid out pointer for the interface.
        let open_result = unsafe {
            hal_device
                .raw_device()
                .OpenSharedHandle(raw_handle, &mut resource)
        };
        // SAFETY: `raw_handle` is owned by this call and was not transferred
        // to D3D12; `OpenSharedHandle` takes its own reference. Close it now
        // whether or not opening succeeded.
        let _ = unsafe { CloseHandle(raw_handle) };
        open_result.map_err(|error| format!("opening shared NT handle failed: {error}"))?;
        let resource = resource.ok_or_else(|| {
            String::from("opening shared NT handle returned no D3D12 resource")
        })?;
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        // SAFETY: `resource` is the D3D12 resource opened from the shared
        // D3D11 texture above: BGRA8, 2D, single-mip, single-sample, with the
        // given extent. wgpu-hal takes ownership of this reference; D3D12
        // resources are reference counted and no destructor callback is
        // needed because the producer outlives this wrapped texture.
        let hal_texture = unsafe {
            wgpu_hal::dx12::Device::texture_from_raw(
                resource,
                FORMAT,
                wgpu::TextureDimension::D2,
                extent,
                1,
                1,
                None,
            )
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("lace-viz shared target"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        };
        // SAFETY: `hal_texture` was created from this device's internal D3D12
        // handle above and matches `desc` (BGRA8, 2D, extent, one mip, one
        // sample). The opened shared resource starts in D3D12 state COMMON,
        // which the tracker represents as UNINITIALIZED, and its contents are
        // undefined (`cleared = false`), so wgpu transitions it on first draw.
        let texture = unsafe {
            self.device.create_texture_from_hal::<wgpu_hal::dx12::Api>(
                hal_texture,
                &desc,
                wgpu::TextureUses::UNINITIALIZED,
                false,
            )
        };
        Ok(texture)
    }
}

/// Reads the LUID of a wgpu adapter through the DX12 hal.
fn adapter_luid_of(adapter: &wgpu::Adapter) -> Option<[u32; 2]> {
    // SAFETY: `adapter` is a live wgpu adapter; `as_hal` is a borrowed guard
    // valid for the duration of this expression, and its `raw_adapter()` is
    // a live DXGI adapter interface.
    let hal_adapter = unsafe { adapter.as_hal::<wgpu_hal::dx12::Api>() }?;
    // SAFETY: `raw_adapter` is a live `IDXGIAdapter3`; `GetDesc1` writes a
    // fully initialized DXGI_ADAPTER_DESC1 to the returned struct on success.
    let desc = unsafe { hal_adapter.raw_adapter().GetDesc1() }.ok()?;
    Some([desc.AdapterLuid.LowPart, desc.AdapterLuid.HighPart as u32])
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
    fn present_always_returns_a_paintable_frame_or_texture() {
        let scene = scene();
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut presenter = SharedTexturePresenter::new();
        match presenter.present(&scene, &camera, 48, 32).unwrap() {
            Presented::Frame(frame) => {
                assert_eq!((frame.width, frame.height), (48, 32));
                assert_eq!(frame.rgba.len(), 48 * 32 * 4);
            }
            Presented::DynamicTexture(texture) => {
                assert_eq!(texture.id().atlas_texture_id().kind, gpui_kit::AtlasTextureKind::Polychrome);
            }
        }
        assert!(!presenter.describe().is_empty());
    }

    #[test]
    fn before_the_first_frame_the_transport_is_ready_and_shared() {
        let presenter = SharedTexturePresenter::new();
        assert!(presenter.is_shared());
        assert_eq!(presenter.target(), PresentTarget::DynamicTexture);
        assert_eq!(
            presenter.describe(),
            "GPU shared texture · zero-copy D3D11/D3D12 · ready"
        );
    }

    #[test]
    fn a_transport_failure_falls_back_to_the_offscreen_presenter() {
        let scene = scene();
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut presenter = SharedTexturePresenter {
            shared: None,
            fallback: None,
            fallback_reason: Some(String::from("test: sharing unavailable")),
        };
        assert!(!presenter.is_shared());
        assert_eq!(presenter.target(), PresentTarget::Image);
        assert!(
            presenter
                .describe()
                .contains("shared unavailable: test: sharing unavailable"),
            "{}",
            presenter.describe()
        );
        match presenter.present(&scene, &camera, 48, 32).unwrap() {
            Presented::Frame(frame) => {
                assert_eq!((frame.width, frame.height), (48, 32));
                assert_eq!(frame.rgba.len(), 48 * 32 * 4);
            }
            Presented::DynamicTexture(_) => {
                panic!("a presenter with a recorded failure returned a shared texture")
            }
        }
        let description = presenter.describe();
        assert!(
            description.contains("shared fallback: test: sharing unavailable"),
            "{description}"
        );
        assert_eq!(presenter.target(), PresentTarget::Image);
    }

    #[test]
    fn frame_uses_the_fallback_presenter() {
        let scene = scene();
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut presenter = SharedTexturePresenter::new();
        let frame = presenter.frame(&scene, &camera, 32, 24).unwrap();
        assert_eq!((frame.width, frame.height), (32, 24));
        assert_eq!(frame.rgba.len(), 32 * 24 * 4);
    }

    #[test]
    fn a_resize_returns_a_different_frame_or_keeps_presenting() {
        let scene = scene();
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut presenter = SharedTexturePresenter::new();
        let first = presenter.present(&scene, &camera, 32, 24).unwrap();
        let second = presenter.present(&scene, &camera, 64, 16).unwrap();
        match (first, second) {
            (Presented::Frame(first), Presented::Frame(second)) => {
                assert_eq!((first.width, first.height), (32, 24));
                assert_eq!((second.width, second.height), (64, 16));
            }
            (Presented::DynamicTexture(first), Presented::DynamicTexture(second)) => {
                assert_ne!(first.id(), second.id());
            }
            _ => panic!("presentation changed transport without a reported failure"),
        }
    }
}
