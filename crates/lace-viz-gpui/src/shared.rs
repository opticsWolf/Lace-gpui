//! Transport 3: zero-copy shared D3D11/D3D12 texture presentation.
//!
//! The D3D11 renderer behind gpui-fast (through the patched
//! `gpui-fast-d3d11` crate) allocates `D3D11_RESOURCE_MISC_SHARED_NTHANDLE`
//! textures for [`gpui_kit::DynamicTexture`]s and exports NT handles. A
//! headless wgpu 31 DX12 device on the same adapter opens those handles, wraps
//! the `ID3D12Resource`s as wgpu textures, and the [`GpuRenderer`] draws the
//! scene straight into them. GPUI's D3D11 renderer samples the same textures
//! through their shader resource views, so no RGBA frame crosses the CPU.
//!
//! Presentation uses a two-texture ring: each frame renders into the back
//! texture (never the one the last frame handed to GPUI), then hands that
//! texture to GPUI and swaps. Synchronization uses two shared GPU fences per
//! ring slot (each an `ID3D12Fence` created with `D3D12_FENCE_FLAG_SHARED`,
//! opened on the D3D11 side through `ID3D11Device5::OpenSharedFence`): a write
//! fence and a separate read fence. D3D12 signals a new write value on the
//! write fence after its frame's `ExecuteCommandLists`; D3D11 queues
//! `ID3D11DeviceContext4::Wait(write_fence, value)` only before the first
//! sampling of that write value. Every GPUI frame that samples the texture
//! queues `ID3D11DeviceContext4::Signal(read_fence, ++read_counter)` after its
//! draw commands, so repainting the same `DynamicTexture` in later frames still
//! produces a fresh read-done value; before D3D12 rewrites a slot it waits on
//! that slot's read fence for the latest queued read counter. No CPU
//! `device.poll(wait)` sits in the steady-state path. A CPU-wait single-buffer
//! fallback is kept only when the shared fences or D3D11 fence interfaces
//! cannot be created; `describe()` reports which path is live.
//!
//! Resource state relies on the documented simultaneous-access rule for
//! D3D11-created shared resources: the D3D11 driver treats all shared
//! resources as D3D12 simultaneous access (DirectX-Specs, "D3D12 Resource
//! Heaps": "The D3D11 driver must treat all shared resources as D3D12
//! simultaneous_access. These resources can be opened and used within D3D12,
//! using all the rules associated with D3D12 simultaneous_access."), and
//! simultaneous-access textures decay to `COMMON` when an
//! `ExecuteCommandLists` operation completes ("Using Resource Barriers to
//! Synchronize Resource States in Direct3D 12", "State decay to common").
//! Each wgpu frame is submitted as its own `ExecuteCommandLists` call, so once
//! the slot's fence value is signalled the D3D12 resource is back in `COMMON`
//! for D3D11 to read; on the next wgpu frame the simultaneous-access rule
//! implicitly promotes `COMMON` to `RENDER_TARGET` for the render pass even
//! though wgpu's tracker still records the texture as `COLOR_TARGET`. The
//! imported texture is wrapped with initial state `UNINITIALIZED` (mapped to
//! `COMMON`) so wgpu emits the first `COMMON` -> `RENDER_TARGET` barrier
//! itself; every later use is a render attachment, matching the tracker.
//!
//! All `unsafe` interop for transport 3 lives in this module and the patched
//! crate's `fast::shared_textures`. Every transport failure (no DX12 adapter
//! for the D3D11 LUID, a failed shared-texture allocation, import or fence
//! setup, or a lost device) falls back to the offscreen [`WgpuPresenter`]
//! readback path, and that presenter in turn falls back to
//! [`CpuRaster`](crate::CpuRaster); presentation never panics because sharing
//! is unavailable.

use std::sync::{Arc, Mutex};

use gpui_kit::{DevicePixels, DynamicTexture, Size};
use gpui_renderer_d3d11::fast::shared_textures;
use lace_viz::scene3d::gpu::{GpuRenderError, GpuRenderer, GpuTarget};
use lace_viz::scene3d::raster::Frame;
use lace_viz::scene3d::{Camera, Scene, SceneError};
use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_FENCE_FLAG_SHARED, ID3D12Device, ID3D12Fence, ID3D12Resource,
};
use windows::core::PCWSTR;

use crate::gpu::{UploadCache, WgpuPresenter};
use crate::presenter::{PresentTarget, Presented, ScenePresenter};

/// Format shared by the D3D11 dynamic texture and the wgpu DX12 target.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// Presents through a zero-copy shared D3D11/D3D12 texture ring, with two
/// fallback stages: the wgpu offscreen readback presenter, then the CPU
/// rasterizer.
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
        // Dropping the state releases the D3D11 registrations, fences and wgpu
        // targets.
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
            let sync = if let Some(reason) = &shared.cpu_wait_reason {
                format!("CPU wait fallback (shared fence unavailable: {reason})")
            } else {
                String::from("shared fence sync (two-texture ring)")
            };
            return format!(
                "GPU shared texture · zero-copy D3D11/D3D12 · {sync} · {}",
                shared.adapter
            );
        }
        if let Some(reason) = &self.fallback_reason {
            return match &self.fallback {
                Some(fallback) => format!("{} · shared fallback: {reason}", fallback.describe()),
                None => format!("GPU offscreen / CPU fallback · shared unavailable: {reason}"),
            };
        }
        String::from(
            "GPU shared texture · zero-copy D3D11/D3D12 · shared fence sync (two-texture ring) · ready",
        )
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

fn render_error(error: GpuRenderError) -> PresentError {
    match error {
        GpuRenderError::Scene(error) => PresentError::Scene(error),
        error => PresentError::Transport(format!("shared render failed: {error}")),
    }
}

/// The DX12 device and shared targets owned by the active zero-copy transport.
struct SharedState {
    renderer: GpuRenderer,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    uploaded: UploadCache,
    targets: Option<Targets>,
    /// Set when the shared fence path could not be created; thereafter the
    /// single-texture CPU-wait fallback is used and `describe()` reports it.
    cpu_wait_reason: Option<String>,
    /// The LUID both devices must share, as `[LowPart, HighPart]`.
    adapter_luid: [u32; 2],
    adapter: String,
    error_slot: Arc<Mutex<Option<String>>>,
    lost_slot: Arc<Mutex<Option<String>>>,
}

enum Targets {
    Ring(Ring),
    CpuWait(SharedTarget),
}

struct Ring {
    slots: [RingSlot; 2],
    /// Slot last handed to GPUI; the next frame renders into the other slot.
    front: Option<usize>,
}

struct RingSlot {
    dynamic: DynamicTexture,
    target: GpuTarget,
    /// Shared fence D3D12 signals after rendering and D3D11 waits on before
    /// first sampling a new published write value.
    write_fence: ID3D12Fence,
    /// Shared fence D3D11 signals once per sampling frame and D3D12 waits on
    /// before rewriting the slot.
    read_fence: ID3D12Fence,
    /// Last write-fence value published for this slot; 0 before the first
    /// frame.
    write_value: u64,
}

impl Drop for RingSlot {
    fn drop(&mut self) {
        // Remove the D3D11 registration and its fence state first, then retire
        // the dynamic texture metadata. The wgpu target and D3D12 fence drop
        // with this struct.
        shared_textures::remove_shared_texture(self.dynamic.id());
        self.dynamic.remove();
    }
}

/// The single-texture fallback used only when the shared fence path cannot be
/// created; its frames are CPU-waited with `Device::poll`.
struct SharedTarget {
    dynamic: DynamicTexture,
    target: GpuTarget,
}

impl Drop for SharedTarget {
    fn drop(&mut self) {
        shared_textures::remove_shared_texture(self.dynamic.id());
        self.dynamic.remove();
    }
}

enum RingError {
    /// Creating or opening the shared fence failed; the caller may fall back
    /// to the CPU-wait path.
    Fence(String),
    /// Allocating or importing the shared texture failed; use the readback
    /// fallback.
    Transport(String),
}

impl SharedState {
    fn open() -> Result<Self, String> {
        let adapter_luid = shared_textures::adapter_luid()
            .map_err(|error| format!("D3D11 adapter LUID unavailable: {error:#}"))?;
        let mut descriptor = wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        };
        if std::env::var_os("LACE_VIZ_SHARED_DEBUG").is_some() {
            descriptor.flags |= wgpu::InstanceFlags::DEBUG | wgpu::InstanceFlags::VALIDATION;
        }
        let instance = wgpu::Instance::new(descriptor);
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
        let queue = Arc::new(queue);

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

        let renderer =
            GpuRenderer::from_shared_device(Arc::clone(&device), Arc::clone(&queue), FORMAT)
                .map_err(|error| format!("DX12 renderer failed: {error}"))?;
        let adapter = format!(
            "wgpu 31 DX12 · {} · LUID {}:{}",
            info.name, adapter_luid[1], adapter_luid[0]
        );
        Ok(Self {
            renderer,
            device,
            queue,
            uploaded: UploadCache::new(),
            targets: None,
            cpu_wait_reason: None,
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
        let dynamic = match self.targets.as_mut().expect("target ensured above") {
            Targets::Ring(ring) => {
                let back = ring.front.map_or(0, |front| 1 - front);
                let slot = &ring.slots[back];
                let slot_id = slot.dynamic.id();
                let previous_write = slot.write_value;
                // Every D3D11 frame that samples this slot queues a fresh
                // read-fence counter; wait for the latest one before
                // overwriting (0 means the slot has never been sampled).
                let wait_for = read_wait_value(shared_textures::last_released(slot_id));
                let new_write = previous_write + 1;
                let mut encoder =
                    self.device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("lace-viz shared frame"),
                        });
                self.renderer
                    .encode(&mut encoder, uploaded, camera, &slot.target)
                    .map_err(render_error)?;
                {
                    // SAFETY: `self.queue` belongs to this DX12 wgpu device, so
                    // `as_hal` returns the live hal queue for the lifetime of
                    // the guard. Staging the wait and signal on it makes the
                    // submit block on D3D11's previous read completion before
                    // executing the draw, and signal this frame's completion
                    // after `ExecuteCommandLists`.
                    let Some(hal_queue) = (unsafe { self.queue.as_hal::<wgpu_hal::dx12::Api>() })
                    else {
                        return Err(PresentError::Transport(String::from(
                            "wgpu queue is not a DX12 queue",
                        )));
                    };
                    if let Some(value) = wait_for {
                        hal_queue.add_wait_fence(slot.read_fence.clone(), value);
                    }
                    hal_queue.add_signal_fence(slot.write_fence.clone(), new_write);
                }
                self.queue.submit([encoder.finish()]);
                let slot = &mut ring.slots[back];
                slot.write_value = new_write;
                let dynamic = slot.dynamic;
                ring.front = Some(back);
                shared_textures::publish_shared_frame(slot_id, new_write);
                dynamic
            }
            Targets::CpuWait(target) => {
                let dynamic = target.dynamic;
                let mut encoder =
                    self.device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("lace-viz shared frame (cpu wait)"),
                        });
                self.renderer
                    .encode(&mut encoder, uploaded, camera, &target.target)
                    .map_err(render_error)?;
                self.queue.submit([encoder.finish()]);
                match self.device.poll(wgpu::PollType::wait_indefinitely()) {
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
                dynamic
            }
        };
        if let Some(error) = self.recorded_error() {
            return Err(PresentError::Transport(error));
        }
        Ok(dynamic)
    }

    fn target_size(&self) -> Option<(u32, u32)> {
        match self.targets.as_ref()? {
            Targets::Ring(ring) => Some((ring.slots[0].target.width, ring.slots[0].target.height)),
            Targets::CpuWait(target) => Some((target.target.width, target.target.height)),
        }
    }

    fn ensure_target(&mut self, width: u32, height: u32) -> Result<(), String> {
        if self.target_size() == Some((width, height)) {
            return Ok(());
        }
        // Release both old registrations and wgpu targets (or the fallback
        // target) before replacing them.
        self.targets = None;
        let (Ok(width_px), Ok(height_px)) = (i32::try_from(width), i32::try_from(height)) else {
            return Err(format!(
                "shared texture size {width}x{height} is out of range"
            ));
        };
        if width == 0 || height == 0 {
            return Err(format!("shared texture size {width}x{height} is empty"));
        }
        let size = Size::new(DevicePixels(width_px), DevicePixels(height_px));
        if self.cpu_wait_reason.is_none() {
            match self.create_ring(size, width, height) {
                Ok(ring) => {
                    self.targets = Some(Targets::Ring(ring));
                    if let Some(error) = self.recorded_error() {
                        self.targets = None;
                        return Err(error);
                    }
                    return Ok(());
                }
                Err(RingError::Fence(reason)) => {
                    log::warn!(
                        "shared fence synchronization unavailable; using CPU-wait fallback: {reason}"
                    );
                    self.cpu_wait_reason = Some(reason);
                }
                Err(RingError::Transport(reason)) => return Err(reason),
            }
        }
        let target = self.create_single(size, width, height)?;
        self.targets = Some(Targets::CpuWait(target));
        if let Some(error) = self.recorded_error() {
            self.targets = None;
            return Err(error);
        }
        Ok(())
    }

    fn create_ring(
        &self,
        size: Size<DevicePixels>,
        width: u32,
        height: u32,
    ) -> Result<Ring, RingError> {
        let first = self.create_ring_slot(size, width, height)?;
        let second = match self.create_ring_slot(size, width, height) {
            Ok(slot) => slot,
            Err(error) => {
                drop(first);
                return Err(error);
            }
        };
        Ok(Ring {
            slots: [first, second],
            front: None,
        })
    }

    fn raw_device(&self) -> Result<ID3D12Device, String> {
        // SAFETY: `self.device` is a live wgpu device on the DX12 backend, so
        // its hal device is a live DX12 device for the guard's lifetime; the
        // cloned COM reference stays valid after the guard drops.
        let Some(hal_device) = (unsafe { self.device.as_hal::<wgpu_hal::dx12::Api>() }) else {
            return Err(String::from("wgpu device is not a DX12 device"));
        };
        Ok(hal_device.raw_device().clone())
    }

    fn create_ring_slot(
        &self,
        size: Size<DevicePixels>,
        width: u32,
        height: u32,
    ) -> Result<RingSlot, RingError> {
        let raw_device = self.raw_device().map_err(RingError::Transport)?;
        let dynamic = DynamicTexture::new_gpu(size).map_err(|error| {
            RingError::Transport(format!("dynamic texture allocation failed: {error:#}"))
        })?;
        let shared = match shared_textures::create_shared_texture(dynamic.id(), size) {
            Ok(shared) => shared,
            Err(error) => {
                dynamic.remove();
                return Err(RingError::Transport(format!(
                    "D3D11 shared texture creation failed: {error:#}"
                )));
            }
        };
        if shared.adapter_luid != self.adapter_luid {
            close_handle(shared.handle);
            shared_textures::remove_shared_texture(dynamic.id());
            dynamic.remove();
            return Err(RingError::Transport(format!(
                "D3D11 LUID {}:{} no longer matches DX12 LUID {}:{}",
                shared.adapter_luid[1],
                shared.adapter_luid[0],
                self.adapter_luid[1],
                self.adapter_luid[0]
            )));
        }
        let (write_fence, write_fence_handle) = match create_shared_fence(&raw_device) {
            Ok(fence) => fence,
            Err(reason) => {
                close_handle(shared.handle);
                shared_textures::remove_shared_texture(dynamic.id());
                dynamic.remove();
                return Err(RingError::Fence(reason));
            }
        };
        let (read_fence, read_fence_handle) = match create_shared_fence(&raw_device) {
            Ok(fence) => fence,
            Err(reason) => {
                close_handle(write_fence_handle);
                close_handle(shared.handle);
                shared_textures::remove_shared_texture(dynamic.id());
                dynamic.remove();
                return Err(RingError::Fence(reason));
            }
        };
        let attach = shared_textures::attach_shared_fences(
            dynamic.id(),
            write_fence_handle,
            read_fence_handle,
        );
        close_handle(write_fence_handle);
        close_handle(read_fence_handle);
        if let Err(error) = attach {
            close_handle(shared.handle);
            shared_textures::remove_shared_texture(dynamic.id());
            dynamic.remove();
            return Err(RingError::Fence(format!(
                "opening shared fences on D3D11 failed: {error:#}"
            )));
        }
        let texture = match self.import_texture(shared.handle, width, height) {
            Ok(texture) => texture,
            Err(error) => {
                shared_textures::remove_shared_texture(dynamic.id());
                dynamic.remove();
                return Err(RingError::Transport(error));
            }
        };
        let target = match self.renderer.wrap_target(texture, width, height) {
            Ok(target) => target,
            Err(error) => {
                shared_textures::remove_shared_texture(dynamic.id());
                dynamic.remove();
                return Err(RingError::Transport(format!(
                    "wrapping shared texture as target failed: {error}"
                )));
            }
        };
        Ok(RingSlot {
            dynamic,
            target,
            write_fence,
            read_fence,
            write_value: 0,
        })
    }

    fn create_single(
        &self,
        size: Size<DevicePixels>,
        width: u32,
        height: u32,
    ) -> Result<SharedTarget, String> {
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
            close_handle(shared.handle);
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
        Ok(SharedTarget { dynamic, target })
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
        let resource = resource
            .ok_or_else(|| String::from("opening shared NT handle returned no D3D12 resource"))?;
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

/// Creates a shared `ID3D12Fence` and exports its NT handle for D3D11.
fn create_shared_fence(raw_device: &ID3D12Device) -> Result<(ID3D12Fence, isize), String> {
    // SAFETY: `raw_device` is the live DX12 device backing this presenter; a
    // shared fence with initial value 0 and `D3D12_FENCE_FLAG_SHARED` is valid
    // for this adapter.
    let fence: ID3D12Fence =
        unsafe { raw_device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_SHARED) }
            .map_err(|error| format!("creating shared D3D12 fence failed: {error}"))?;
    // SAFETY: `fence` is a live ID3D12Fence (an ID3D12DeviceChild) on the
    // same device; the only access value D3D12 accepts is GENERIC_ALL, the
    // attributes pointer is null and the name is null for an unnamed handle.
    // The returned handle is owned by this call and closed by the caller.
    let handle =
        unsafe { raw_device.CreateSharedHandle(&fence, None, GENERIC_ALL.0, PCWSTR::null()) }
            .map_err(|error| format!("exporting shared D3D12 fence handle failed: {error}"))?;
    Ok((fence, handle.0 as isize))
}

/// The read-fence value to wait for before rewriting a slot, if any.
fn read_wait_value(released: u64) -> Option<u64> {
    (released != 0).then_some(released)
}

/// Closes an NT handle owned by this module.
fn close_handle(handle: isize) {
    // SAFETY: every caller passes a live NT handle exported by
    // `CreateSharedHandle` (texture or fence) that has not been transferred.
    let _ = unsafe { CloseHandle(HANDLE(handle as *mut core::ffi::c_void)) };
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
                assert_eq!(
                    texture.id().atlas_texture_id().kind,
                    gpui_kit::AtlasTextureKind::Polychrome
                );
            }
        }
        assert!(!presenter.describe().is_empty());
    }

    #[test]
    fn read_wait_uses_the_latest_released_counter() {
        assert_eq!(read_wait_value(0), None);
        assert_eq!(read_wait_value(1), Some(1));
        assert_eq!(read_wait_value(2), Some(2));
        assert_eq!(read_wait_value(7), Some(7));
    }

    #[test]
    fn before_the_first_frame_the_transport_is_ready_and_shared() {
        let presenter = SharedTexturePresenter::new();
        assert!(presenter.is_shared());
        assert_eq!(presenter.target(), PresentTarget::DynamicTexture);
        assert_eq!(
            presenter.describe(),
            "GPU shared texture · zero-copy D3D11/D3D12 · shared fence sync (two-texture ring) · ready"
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
