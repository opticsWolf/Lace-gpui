# Patched dependencies

## gpui-fast-windows 0.1.23

The published `gpui-fast-windows` 0.1.23 with
[longbridge/gpui-fast#268](https://github.com/longbridge/gpui-fast/pull/268)
applied ("windows: Avoid lost VSync wakeup when a window is not presentable",
merged 2026-12-15, commit `6b5c9c0`). The diff is `gpui-fast-pr268.diff`.

**Bug:** a window asks for its first frame before it is shown. The VSync
thread skips the window while it can't be presented, but leaves the request
marked pending. Later requests coalesce into that pending one and never wake
the thread again. The window then repaints only when Windows forces it (on a
resize): clicks change state and animations advance, but nothing reaches the
screen.

**Remove** this directory and the `[patch.crates-io]` entry in the root
`Cargo.toml` once a gpui-fast release after 0.1.23 includes the fix.

`examples/fast_probe.rs` checks the backend: its tick counter must advance.

## gpui-fast-d3d11 0.1.23

The published `gpui-fast-d3d11` 0.1.23 with the transport-3 producer added:
`fast::shared_textures` creates a `DXGI_FORMAT_B8G8R8A8_UNORM` D3D11 texture
with `D3D11_RESOURCE_MISC_SHARED_NTHANDLE` and render-target/shader-resource
bind flags, registers its SRV under the dynamic texture id the way
`DirectXDynamicTextures` does, and exports the NT handle with
`IDXGIResource1::CreateSharedHandle` together with the device adapter LUID.
The texture is created with `D3D11_RESOURCE_MISC_SHARED |
D3D11_RESOURCE_MISC_SHARED_NTHANDLE`; Windows rejects the NT-handle flag on
its own with `E_INVALIDARG`. `remove_shared_texture` drops the registration
and its shared-fence state.

Shared-fence synchronization is part of the same module:
`attach_shared_fences` opens the producer's write and read D3D12 shared fence
NT handles on D3D11 with `ID3D11Device5::OpenSharedFence` and casts the
immediate context to `ID3D11DeviceContext4`. The producer publishes each
completed write with `publish_shared_frame`; the renderer's atlas lookup calls
`before_sampling`, which queues `ID3D11DeviceContext4::Wait(write_fence, value)`
only before the first sampling of a new published write value. Every frame
that samples a registered shared texture is recorded once (deduplicated per
frame per slot), and a `FrameGuard` created in `D3D11Renderer::render` and
`fast::partial::draw` queues `Signal(read_fence, ++read_counter)` after the
frame's draw commands, even when the published write was already waited on in
an earlier frame. `last_released` returns the latest queued read counter so
the D3D12 producer can wait on the read fence before rewriting the texture.
`clear_sync` drops fence state when the D3D11 device is released or lost.

**Why:** gpui-fast's dynamic texture backend allocates textures internally
without a share flag, so a texture written by another API (wgpu DX12 for
transport 3) cannot reach the D3D11 renderer. The diff also exposes the tiny
registration helpers (`gpu_device`, `register_gpu_texture`,
`unregister_gpu_texture`, `create_view`) in `fast::dynamic_textures` and wires
the minimal safe sync hooks into `directx_atlas.rs`, `directx_renderer.rs`
and `fast/partial.rs`; existing behavior is unchanged when no shared textures
are registered. Remove this patch once upstream offers a public
shared-texture registration API.

The change against the published crate is in
`patches/gpui-fast-d3d11-shared-textures.diff`.

The workspace enables it through the root `Cargo.toml` `[patch.crates-io]`
entry; `lace-viz-gpui`'s `shared-texture` feature depends on the patched crate
directly (under `cfg(windows)`).

## gpui-base

gpui-base 1.0.0 (crates.io) with one change in `src/scrollbar.rs` paint: the
track is an 8 px pill inset evenly inside its lane, and the thumb is mapped
onto the track so its end gaps match its side gaps, matching lace-widgets'
`Scrollbar`. Hit testing is unchanged. Drop it if gpui-base gains a track inset.
