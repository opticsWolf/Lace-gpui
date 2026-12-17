// Added by Lace-gpui on top of gpui-fast-d3d11 0.1.23 (transport 3).
//! Shared GPU texture producer support for the DirectX renderer.
//!
//! A renderer crate can allocate a BGRA8 dynamic texture through gpui-fast and
//! ask this module to back it with a D3D11 texture created with
//! `D3D11_RESOURCE_MISC_SHARED | D3D11_RESOURCE_MISC_SHARED_NTHANDLE`. The
//! texture is registered in the dynamic texture table, so sprites painted with
//! [`gpui::Window::paint_dynamic_texture`] sample it directly, and an NT handle
//! is returned for another API (wgpu DX12) to open and write into it.
//!
//! Synchronization uses a shared `ID3D12Fence` (created with
//! `D3D12_FENCE_FLAG_SHARED`, opened here as an `ID3D11Fence` through
//! `ID3D11Device5::OpenSharedFence`). The producer publishes each completed
//! write with [`publish_shared_frame`]; before the renderer samples the
//! texture, [`before_sampling`] queues `ID3D11DeviceContext4::Wait(fence,
//! value)` on the immediate context. [`FrameGuard`] queues the matching
//! `Signal(fence, value + 1)` after all draw commands of the frame, so the
//! producer can wait for the read to finish before rewriting that texture.
//!
//! The caller owns the returned NT handles: it must close them (after
//! `ID3D12Device::OpenSharedHandle` / [`attach_shared_fence`] copied the
//! underlying reference) with `CloseHandle`. [`remove_shared_texture`] drops
//! the D3D11 registration and any fence state when the producer is done with
//! the texture.

use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Context as _, Result};
use gpui::{AtlasTextureId, DevicePixels, DynamicTextureId, Size};
use parking_lot::Mutex;
use windows::{
    Win32::{
        Foundation::HANDLE,
        Graphics::{
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_RESOURCE_MISC_SHARED,
                D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
                ID3D11Device, ID3D11Device5, ID3D11DeviceContext4, ID3D11Fence, ID3D11Texture2D,
            },
            Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
            Dxgi::{
                DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE, IDXGIDevice, IDXGIResource1,
            },
        },
    },
    core::{Interface as _, PCWSTR},
};

/// An exported NT handle and the adapter that can open it.
pub struct SharedTexture {
    /// A new `HANDLE` from `IDXGIResource1::CreateSharedHandle`. The receiver
    /// of this value owns it and must close it with `CloseHandle`.
    pub handle: isize,
    /// The D3D11 adapter's LUID as `[LowPart, HighPart]`.
    pub adapter_luid: [u32; 2],
}

/// Per-texture shared fence state used by the D3D11 sampling path.
struct SharedSync {
    fence: ID3D11Fence,
    context: ID3D11DeviceContext4,
    /// Latest even fence value the producer has published for sampling.
    published: AtomicU64,
    /// Latest even fence value this renderer has waited on and consumed.
    consumed: AtomicU64,
    /// Latest odd fence value queued as a read-complete signal by this
    /// renderer (`published + 1` once the frame has been drawn).
    released: AtomicU64,
}

// The fence, context and atomics are only touched under the map lock, from
// the renderer's window thread and the producer's present thread.
static SHARED_SYNC: LazyLock<Mutex<HashMap<u32, SharedSync>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

thread_local! {
    /// `(texture index, write value)` pairs waited on during the current
    /// frame; the matching read-done signals are queued when the frame's
    /// [`FrameGuard`] drops.
    static PENDING_SIGNALS: RefCell<Vec<(u32, u64)>> = const { RefCell::new(Vec::new()) };
}

/// Queues the D3D11 read-done signal for every shared texture sampled during
/// a frame, after the frame's draw commands.
///
/// The renderer keeps one of these alive while it records and submits a
/// frame. Dropping it issues `ID3D11DeviceContext4::Signal(fence, value + 1)`
/// for each texture waited on in that frame, including when drawing failed.
pub struct FrameGuard;

impl FrameGuard {
    /// Starts a frame, clearing any signals left over from a previous one.
    pub fn begin() -> Self {
        PENDING_SIGNALS.with(|pending| pending.borrow_mut().clear());
        Self
    }
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        let pending = PENDING_SIGNALS.with(|pending| std::mem::take(&mut *pending.borrow_mut()));
        if pending.is_empty() {
            return;
        }
        let sync = SHARED_SYNC.lock();
        for (index, value) in pending {
            let Some(entry) = sync.get(&index) else {
                continue;
            };
            // SAFETY: `entry.fence` and `entry.context` are live COM objects
            // obtained from the active D3D11 device; the context is the
            // renderer's immediate context recording this frame. `value + 1`
            // is the odd read-complete value matching the even write `value`
            // waited on before this frame's draw commands, so the GPU executes
            // the signal after the sampling draws queued earlier.
            match unsafe { entry.context.Signal(&entry.fence, value + 1) } {
                Ok(()) => {
                    entry.consumed.store(value, Ordering::Release);
                    entry.released.fetch_max(value + 1, Ordering::AcqRel);
                }
                Err(error) => {
                    log::warn!(
                        "shared texture fence signal failed for index {index} value {}: {error}",
                        value + 1
                    );
                }
            }
        }
    }
}

/// Creates and registers a shared D3D11 texture for the dynamic texture `id`.
///
/// The texture is `DXGI_FORMAT_B8G8R8A8_UNORM`, single-mip, single-sample,
/// default usage with render-target and shader-resource bind flags and
/// `D3D11_RESOURCE_MISC_SHARED | D3D11_RESOURCE_MISC_SHARED_NTHANDLE` (the
/// shared flag is required alongside the NT-handle flag), so a D3D12 device on
/// the same adapter can render into it while the D3D11 renderer samples it.
///
/// # Errors
///
/// Returns an error when no D3D11 device is installed for the dynamic texture
/// platform, the texture cannot be created, or the NT handle cannot be
/// exported. Nothing is registered on failure.
pub fn create_shared_texture(
    id: DynamicTextureId,
    size: Size<DevicePixels>,
) -> Result<SharedTexture> {
    anyhow::ensure!(
        size.width.0 > 0 && size.height.0 > 0,
        "shared texture dimensions must be positive"
    );
    let (device, _device_context) = super::dynamic_textures::gpu_device()?;
    let adapter_luid = device_luid(&device)?;
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.width.0 as u32,
        Height: size.height.0 as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0) as u32,
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    // SAFETY: `device` is a live ID3D11Device obtained from the platform, and
    // `desc` is a fully initialized descriptor with non-zero dimensions; the
    // out pointer is valid for the duration of the call.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
        .context("creating a shared D3D11 texture")?;
    let texture = texture.context("the device returned no shared texture")?;
    let view = super::dynamic_textures::create_view(&device, &texture)?;
    // SAFETY: `texture` is a live COM object from `device`; casting to
    // IDXGIResource1 is valid because every D3D11 texture implements IDXGIResource.
    let resource: IDXGIResource1 = texture
        .cast()
        .context("querying IDXGIResource1 on the shared texture")?;
    // SAFETY: `resource` is a live IDXGIResource1, the optional attributes
    // pointer is null as the API allows, and the name is a null PCWSTR for an
    // unnamed handle. The returned handle is owned by the caller.
    let handle = unsafe {
        resource.CreateSharedHandle(
            None,
            DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0,
            PCWSTR::null(),
        )
    }
    .context("exporting the shared texture NT handle")?;
    super::dynamic_textures::register_gpu_texture(id.atlas_texture_id().index, size, texture, view);
    Ok(SharedTexture {
        handle: handle.0 as isize,
        adapter_luid,
    })
}

/// Opens a shared fence NT handle exported by the D3D12 producer and binds it
/// to the shared dynamic texture `id` for GPU-side wait/signal tracking.
///
/// The caller keeps ownership of `fence_handle` and must close it with
/// `CloseHandle`; this call only opens its own D3D11 reference.
///
/// # Errors
///
/// Returns an error when the dynamic texture platform has no device, the
/// D3D11 device or immediate context lacks the fence interfaces, or
/// `OpenSharedFence` rejects the handle.
pub fn attach_shared_fence(id: DynamicTextureId, fence_handle: isize) -> Result<()> {
    let (device, context) = super::dynamic_textures::gpu_device()?;
    // SAFETY: `device` is a live ID3D11Device; QueryInterface for
    // ID3D11Device5 either returns the extended interface or an error.
    let device5: ID3D11Device5 = device
        .cast()
        .context("D3D11 device does not support shared fences (ID3D11Device5)")?;
    let mut fence: Option<ID3D11Fence> = None;
    // SAFETY: `fence_handle` is a valid shared NT handle exported for an
    // ID3D12Fence on the same adapter, kept alive by the caller until after
    // this call; `fence` is a valid out pointer for the opened interface.
    unsafe { device5.OpenSharedFence(HANDLE(fence_handle as *mut core::ffi::c_void), &mut fence) }
        .context("opening the shared D3D12 fence on D3D11")?;
    let fence = fence.context("OpenSharedFence returned no fence")?;
    // SAFETY: `context` is a live ID3D11DeviceContext; QueryInterface for
    // ID3D11DeviceContext4 returns the extended interface with Wait/Signal or
    // an error.
    let context: ID3D11DeviceContext4 = context
        .cast()
        .context("D3D11 immediate context does not support fence Wait/Signal")?;
    SHARED_SYNC.lock().insert(
        id.atlas_texture_id().index,
        SharedSync {
            fence,
            context,
            published: AtomicU64::new(0),
            consumed: AtomicU64::new(0),
            released: AtomicU64::new(0),
        },
    );
    Ok(())
}

/// Publishes the even fence value the D3D12 producer just signalled after
/// rendering into the shared texture `id`.
///
/// The renderer waits for this value on its next draw of the texture and then
/// signals `value + 1` when that frame's draw commands are done.
pub fn publish_shared_frame(id: DynamicTextureId, value: u64) {
    let sync = SHARED_SYNC.lock();
    if let Some(entry) = sync.get(&id.atlas_texture_id().index) {
        entry.published.store(value, Ordering::Release);
    }
}

/// Returns the latest odd read-complete fence value queued by D3D11 for `id`,
/// or `0` when the texture has never been sampled.
pub fn last_released(id: DynamicTextureId) -> u64 {
    SHARED_SYNC
        .lock()
        .get(&id.atlas_texture_id().index)
        .map_or(0, |entry| entry.released.load(Ordering::Acquire))
}

/// Drops every opened shared-fence entry, e.g. after a lost D3D11 device.
pub(crate) fn clear_sync() {
    SHARED_SYNC.lock().clear();
}

/// Queues the GPU fence wait before a draw samples the shared texture `id`.
///
/// Called from the atlas lookup on the renderer's draw path. Non-shared
/// dynamic textures and textures whose latest write was already consumed are a
/// no-op.
pub(crate) fn before_sampling(id: AtlasTextureId) {
    let index = id.index;
    let value = {
        let sync = SHARED_SYNC.lock();
        let Some(entry) = sync.get(&index) else {
            return;
        };
        let published = entry.published.load(Ordering::Acquire);
        if published == 0 || entry.consumed.load(Ordering::Acquire) >= published {
            return;
        }
        let already_pending = PENDING_SIGNALS.with(|pending| {
            pending
                .borrow()
                .iter()
                .any(|&(i, v)| i == index && v == published)
        });
        if already_pending {
            return;
        }
        // SAFETY: `entry.fence` is a live ID3D11Fence opened from the shared
        // D3D12 fence, and `entry.context` is the live immediate context on
        // which the sampling draw commands will be recorded next. Wait queues
        // the GPU wait before those commands execute.
        match unsafe { entry.context.Wait(&entry.fence, published) } {
            Ok(()) => {}
            Err(error) => {
                log::warn!(
                    "shared texture fence wait failed for index {index} value {published}: {error}"
                );
                return;
            }
        }
        published
    };
    PENDING_SIGNALS.with(|pending| pending.borrow_mut().push((index, value)));
}

/// Returns the LUID of the adapter backing the installed dynamic texture
/// device as `[LowPart, HighPart]`.
///
/// A wgpu DX12 receiver uses this to open the adapter matching the D3D11
/// device before importing a shared texture handle.
///
/// # Errors
///
/// Returns an error when no D3D11 device is installed or its DXGI adapter
/// description cannot be read.
pub fn adapter_luid() -> Result<[u32; 2]> {
    let (device, _device_context) = super::dynamic_textures::gpu_device()?;
    device_luid(&device)
}

/// Removes the D3D11 texture registration and fence state created for `id`.
///
/// Safe to call more than once or after the device was released; the texture,
/// its shader resource view and any opened fences drop with their entries.
pub fn remove_shared_texture(id: DynamicTextureId) {
    let index = id.atlas_texture_id().index;
    SHARED_SYNC.lock().remove(&index);
    super::dynamic_textures::unregister_gpu_texture(index);
}

/// Reads the LUID of the adapter behind `device`.
fn device_luid(device: &ID3D11Device) -> Result<[u32; 2]> {
    // SAFETY: `device` is a live ID3D11Device; every D3D11 device implements
    // IDXGIDevice, and a failed cast returns an error instead of an invalid
    // interface.
    let dxgi_device: IDXGIDevice = device
        .cast()
        .context("querying IDXGIDevice on the D3D11 device")?;
    // SAFETY: `dxgi_device` is a live interface; GetAdapter writes a new
    // reference into the returned IDXGIAdapter on success.
    let adapter = unsafe { dxgi_device.GetAdapter() }.context("querying the D3D11 adapter")?;
    // SAFETY: `adapter` is a live IDXGIAdapter and GetDesc writes a fully
    // initialized DXGI_ADAPTER_DESC on success.
    let desc = unsafe { adapter.GetDesc() }.context("reading the D3D11 adapter description")?;
    Ok([desc.AdapterLuid.LowPart, desc.AdapterLuid.HighPart as u32])
}
