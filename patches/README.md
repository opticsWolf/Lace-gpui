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

## gpui-fast 0.1.23

The published `gpui-fast` 0.1.23 with the paint-cost fixes Weave's canvas needs
(its dots grid went from about 1.7 ms/frame on 0.1.10 to 29 ms on 0.1.23):

- `src/window.rs`: a background-only quad (no border) is inserted as one
  primitive directly. 0.1.23 split every rounded background into an interior
  and four masked strips, five times the quads for a dot grid; the plain
  background path now skips border snapping and opacity work when opacity is
  1. Corner radii snap once when all four match, and the snapped content mask
  is cached between quads.
- `src/scene.rs`: `push_layer` records the layer's draw order and inserts its
  primitives directly, as 0.1.10 did; 0.1.23 deferred them and cloned and
  reinserted them all when the layer closed. Quad insertion has a fast path
  shared with a direct `insert_quad_primitive`, and `insert_compiled` copies a
  compiled scene's primitive without cloning its paint operations.
- `src/fast/rounded_clip_scene.rs`: `compile` counts each clip scene's
  primitives first, reserves its batches exactly once, and reuses the painted
  scene's buffers for the largest compiled scene instead of allocating a fresh
  vector per scene every frame. It inserts compiled primitives directly.
- `src/color.rs`: `Background::opacity(1.0)` and `Hsla::opacity(1.0)` return
  the color unchanged instead of rebuilding it.

**Why:** Weave's dock gives the canvas a rounded `overflow_hidden` frame, so
0.1.23's rounded-clip compilation rebuilt a child scene containing the whole
dot grid every frame; together with the per-quad splitting and deferred layer
reinsertion this multiplied the canvas's paint time. Dot appearance is
unchanged (same device-pixel edges, sizes and colors). Remove this directory
and the `gpui-fast` `[patch.crates-io]` entry once upstream fixes these.

The change against the published crate, ready to send upstream, is in
`patches/gpui-fast-scene-perf.diff` (no upstream pull request opened).

A second change, in `src/elements/div.rs`: children take the text colour while
they are laid out, from the hover state of the frame before. A button that
moves from under a still pointer when it is pressed (the one that folds a dock)
was drawn without its hover background but with its icon still in the hover
colour, until something else redrew the window. When the hover state an element
is painted with differs from the one it was laid out with, and its hover style
has a text colour, one more frame is drawn. The change is in
`patches/gpui-fast-hover-color.diff` (no upstream pull request opened).

## gpui-base

gpui-base 1.0.0 (crates.io) with one change in `src/scrollbar.rs` paint: the
track is an 8 px pill inset evenly inside its lane, and the thumb is mapped
onto the track so its end gaps match its side gaps, matching lace-widgets'
`Scrollbar`. Hit testing is unchanged. Drop it if gpui-base gains a track inset.

`src/text/format/mordant.rs` leaves a leading `---` block as ordinary Markdown
when it holds what `yaml-peg` 1.0.9 loops forever or panics on (an unclosed
quote, for one). Drop it once that parser returns for every input.
