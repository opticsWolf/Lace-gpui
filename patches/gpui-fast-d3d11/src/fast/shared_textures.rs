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
//! The caller owns the returned handle: it must be closed (after
//! `ID3D12Device::OpenSharedHandle` copied the underlying resource reference)
//! with `CloseHandle`. [`remove_shared_texture`] drops the D3D11 registration
//! when the producer is done with the texture.

use anyhow::{Context as _, Result};
use gpui::{DevicePixels, DynamicTextureId, Size};
use windows::{
    core::{Interface as _, PCWSTR},
    Win32::Graphics::{
        Direct3D11::{
            D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
            D3D11_RESOURCE_MISC_SHARED, D3D11_RESOURCE_MISC_SHARED_NTHANDLE,
            D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11Texture2D,
        },
        Dxgi::{
            IDXGIDevice, IDXGIResource1, DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE,
        },
        Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
    },
};

/// An exported NT handle and the adapter that can open it.
pub struct SharedTexture {
    /// A new `HANDLE` from `IDXGIResource1::CreateSharedHandle`. The receiver
    /// of this value owns it and must close it with `CloseHandle`.
    pub handle: isize,
    /// The D3D11 adapter's LUID as `[LowPart, HighPart]`.
    pub adapter_luid: [u32; 2],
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
    super::dynamic_textures::register_gpu_texture(
        id.atlas_texture_id().index,
        size,
        texture,
        view,
    );
    Ok(SharedTexture {
        handle: handle.0 as isize,
        adapter_luid,
    })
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

/// Removes the D3D11 texture registration created by [`create_shared_texture`].
///
/// Safe to call more than once or after the device was released; the texture
/// and its shader resource view drop with the table entry.
pub fn remove_shared_texture(id: DynamicTextureId) {
    super::dynamic_textures::unregister_gpu_texture(id.atlas_texture_id().index);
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
    Ok([
        desc.AdapterLuid.LowPart,
        desc.AdapterLuid.HighPart as u32,
    ])
}
