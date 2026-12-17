# Lace plotting & 3D: what exists and what to reuse (2026-12-16)

Question: what plotting / real-time spectral-curve / 3D capability is already in
Lace's dependency tree, what does the upstream `gpui-toolkit` checkout
(`upstream/gpui-toolkit`, pin `a2831b8`, workspace `0.11.8`, ISC) add, and what
should be copied into one or two new subcrates?

All line counts are `.rs` under each crate's `src/`.

## 1. Already available in Lace, no new crate

`gpui-kit 1.0.0` is already a dependency of `lace-gpui` with the `component` and
`assets` features. It exposes two plotting layers through `gpui_kit::base` and
`gpui_kit::component`.

### 1.1 `gpui_kit::base::plot` — gpui-base 1.0.0

23 files, 6,226 lines (registry: `gpui-base-1.0.0/src/plot`).

- `Plot` trait (unstyled element with `prepaint` / `paint` / hover / tooltip /
  appear / animation / id / accessibility hooks), `PlotElement`,
  `PlotTheme`/`PlotMotion`, `PathCache` (tessellated paths reused while shape
  and origin are unchanged), `PlotLabel`, `PlotAxis`, `AxisText`,
  `Grid`, `PlotHover`, tooltip overlay, `IntoPlot` derive (via
  `gpui_component::plot`).
- Scales: `ScaleLinear`, `ScaleBand`, `ScaleOrdinal`, `ScalePoint`.
- Shapes: `Line` (`Natural`, `Linear`, `StepAfter` curves; dots), `Area`, `Bar`,
  `Arc`, `Pie`, `RadialLine`, `Sankey` layout, `Stack`.
- Missing for scientific work: log / pow / symlog / time scales, scatter mark,
  heatmap, contour/isoline, colour bars, 3D.

This layer is backend-neutral (it paints through the GPUI facade) and is the
right host for Lace-styled charts.

### 1.2 `gpui_kit::component::chart` — gpui-component 1.0.0

8 files, 7,321 lines, plus `src/plot/tooltip.rs` (667 lines).

`LineChart`, `AreaChart`, `BarChart`, `CandlestickChart`, `PieChart`,
`RadarChart`, `SankeyChart`.

- Data-driven: `Chart::new(items)` with `.x(|d| ...)` / `.y(|d| ...)` closures,
  so any `Vec<T>` can be plotted.
- Hover/tooltips, appear animation, `ActiveTheme` styling, configurable axis
  ticks/labels/grid, `y_domain`, `point_count`, `reference_line`; `LineChart`
  has `natural`/`linear`/`step_after` and `dot`.
- `gpui_component::plot` re-exports `gpui_base::plot::*` for custom marks.

Limits: no scatter, heatmap, contour, isoline, colour bar, 3D, log scales; input
is an owned collection consumed on build, so a live curve is redrawn by
rebuilding the element from a new snapshot each frame. There is no zero-copy
`Arc` series swap, no viewport decimation contract, and curves are limited to
the three built-in types.

**Verdict:** usable today for a first spectral line/area widget and ordinary
dashboard charts. Not sufficient for a professional scientific plotting
surface or any 3D view.

## 2. Upstream inventory

| Crate | Size (`src`) | License | GPUI coupling | Reuse verdict |
|---|---:|---|---|---|
| `gpui-mesh` 0.11.8 | 9 files, 3,979 lines + 1,048 test lines | ISC | none; only dependency `thiserror` | Copy verbatim |
| `gpui-scene3d` 0.11.8 | 20 files, 14,917 lines (+2,843 test lines) | ISC | `default = []`; GPUI only in optional `gpui`/`gpui-gpu`; wgpu only in optional `gpu` | Copy pure core, port ~500-line element |
| `gpui-d3rs` 0.11.8 | 375 files, 104,971 lines | ISC | default features pull GPUI 0.2 fork, Vello, wgpu 29, `gpui-design` | Vendor selected pure modules only |
| `gpui-px` 0.11.8 | 78 files, 49,489 lines | ISC | GPUI 0.2 fork, `gpui-design`, `gpui-ui-kit`, `gpui-d3rs` GUI render stacks | Do not port widgets; reuse designs and pure helpers |

Upstream is pinned at `a2831b8cab29059415798b297578ebef9463d5df`; its GPUI
dependency is the git fork `sotf-gpui-toolkit-gpui` 0.2.3 + wgpu 29 + Vello. Lace
uses crates.io `gpui-kit 1.0` (gpui 0.3 `gpui-pre` or `gpui-fast`) and
`gpui-fast` with wgpu 31. None of the four upstream crates can be used as a
direct path dependency.

### 2.1 `gpui-mesh` — data model (copy first)

Modules: `DataSet` (f64 positions, VTK-style `Cells`/`CellType` for vertex,
line, triangle, quad, tet, hex, wedge, pyramid; structured-grid construction
with limits), `Field`/`FieldData` (scalar, vector, symmetric tensor, complex;
point/cell association; validity/NaN; labels/units), `CompositeDataSet`/`Block`,
`tetrahedra`, `structured_boundary`, surface chunk iterators
(`surface_chunks`, `SurfaceChunk`, extraction limits), and `TimeSeries`
(`TimeAxis`, `TimeSeriesSampler`, `PreparedTimeSeries`) for time-varying data.

Zero GPU/UI dependencies; shared `Arc` slices and chunk iterators designed to
avoid monolithic copies. This is the 3D / volumetric data foundation.

### 2.2 `gpui-scene3d` — 3D scene engine (copy CPU core)

Default features are empty: dependencies are `thiserror`, `smallvec`,
`gpui-mesh` only. Optional features: `png` (`image`), `gpui` (element +
`image`), `gpui-gpu` (+`gpui_wgpu`), `gpu` (wgpu/bytemuck/pollster/web-time),
`mp4` (system `ffmpeg` muxing).

Pure CPU modules (approx. 11.1k lines):

- `scene`: `Scene`, `Actor` (dataset + optional point/cell scalar field,
  transfer function, flat colour, opacity, wireframe, per-actor `ClipPlane`s /
  `ClipBox`), annotations, bounds.
- `camera`: perspective/orthographic `Camera`, fit, orbit, dolly, pan,
  matrices.
- `transfer`: `TransferFunction` with viridis/coolwarm/custom stops, log,
  banded quantisation, LUT bytes.
- `prepare` / `retained`: `PreparedScene`, `GpuChunk` preparation (f64→f32
  rebased positions, smooth normals, scalars, chunk-local indices, edges).
- `raster`: deterministic CPU z-buffer rasterizer `render(&Scene, &Camera, w, h)
  -> Frame { width, height, rgba }` with clipping, smooth normals, transparency,
  wireframe/edges, and `Line`/`Vertex` primitives (`primitives.rs`). Also
  `to_ppm` / optional `to_png`.
- `volume`: `VolumeRenderer`, `raycast_volume`, `VolumeOptions` (front-to-back
  volume raycasting over uniform tet grids, clip planes).
- `legend`: `ColorBar`, `ColorBarLayout`, `layout_colorbar`, `nice_ticks`,
  `Rect`, `Annotation`, `draw_axis_triad`, `draw_colorbar` into frames.
- `animate::Player`, `movie` (frame-rate validation, PNG sequence, optional MP4),
  `shaders` (WGSL source constants), `limits`.

GPUI-bound import surface: only `element.rs` (520 lines, `gpui` + `image`),
`gpu_element.rs` and `gpu_render.rs` (optional wgpu features) import GPUI/wgpu.
`presentation.rs` (234 lines) is pure helper math used only by `element`.
`element.rs` wraps `raster::render` in a `RenderImage`, caches it under
`(scene key, camera, physical size)` in window-owned element state, evicts with
`window.drop_image`, and paints with `window.paint_image`. Both in-use backends
already export the required API: `RenderImage`, `Window::paint_image`, and
`Window::paint_path` exist in `gpui-0.3.0` and `gpui-fast-0.1.23` (the
upstream code is written against the 0.2 fork, so a small port pass is still
needed, plus aligning the `image` crate version). The GPU presenter
(`gpui-gpu` raw wgpu + WGSL) is not needed for a first integration; keep
`shaders.rs` and `GpuChunk` for a later raw-wgpu path on Lace's wgpu 31.

### 2.3 `gpui-d3rs` — algorithm library (vendor selectively)

Pure, renderer-independent modules worth taking:

- `scale` (4.2k lines): `LinearScale`, `LogScale`, `PowScale`, `SymlogScale`,
  `QuantizeScale`, `QuantileScale`, `ThresholdScale`, `DivergingScale`,
  `SequentialScale`, `BandScale`, `PointScale`, `OrdinalScale`, `RadialScale`,
  `PiecewiseScale`, `IdentityScale`, plus nice/ticks helpers.
- `array` (2.9k): statistics, search, binning, ticks, transforms.
- `contour` (2.7k): marching squares, density estimation, thresholds.
- `delaunay` (703), `quadtree` (1.6k), `hexbin` (582), `polygon` (310).
- `interpolate` (3.3k; uses `regex`/`approx`).
- `color` (2.7k): `D3Color` conversions, sequential/diverging/categorical
  schemes; GPUI only in `#[cfg(feature = "gpui")]` helpers in `rgb.rs`.
- `shape` geometry generators (curves, paths, arc, pie, area, stack, symbols,
  links, radial; 48 files / 13.6k lines, only 11 files reference
  gpui/kurbo/peniko — the bar/line/scatter/contour renderer files).
- `hierarchy`, `force`, `sankey`, `chord` if ever needed; `format`, `time`,
  `ease`, `zoom`, `transition`, `selection` (7k total, smaller value now).
- `surface` pure data/projection/mesh part (`SurfaceData`, `Projection`,
  camera) — renderer lives in `render/` and is GPUI-bound.
- `mesh` CPU geometry (`marching_triangles`, `levels`, `revolve`, `decimate`,
  `bvh`); the module as a whole also contains wgpu/glam GPU code and needs
  pruning.

Renderer-bound, skip: `gpu2d`, `gpu3d`, `vello2d`, `render2d`, `text`,
`surface/render`, `axis`/`grid`/`legend` GPUI renderers, and the `mesh` GPU
submodules. They target GPUI 0.2 + Vello + wgpu 29.

### 2.4 `gpui-px` — high-level charts (reference, not a port target)

Chart families: `line`, `scatter`, `area`, `bar`, `boxplot`, `pie`/`donut`,
`heatmap`, `contour`, `isoline`, `treemap`, `mesh_plot` (unstructured triangle
mesh, planar/axisymmetric/3D views, scalar fills, contours, isolines, picking),
`surface3d` (`Surface3DChart` + `Surface3DCamera`), plus an `express` module
(histogram, violin, ridgeline, hexbin, density_contour, voronoi, sankey, chord,
network, sunburst, icicle, pack, tree, dendrogram, polar, radar, choropleth,
scatter_geo, line3d, scatter3d, surface_isometric, facet_grid), `color_scale` /
`colorbar`, `interaction` (zoom/brush/pan/wheel/hover), `static_export` (SVG),
`decimation`, accessibility summaries.

Why not copy the widgets:

- Every chart builds through `d3rs::axis`/`d3rs::grid`/`d3rs::shape` GPUI
  renderers (Vello `VelloChartElement` or legacy gpu2d), `gpui-design`'s
  `DesignSystem`, and `gpui_ui_kit`; the `gpui` feature pulls five sibling
  crates that are not in the checkout.
- `surface3d` wraps `d3rs::gpu3d::Surface3DElement`; `mesh_plot` is GPU-first
  with `d3rs::mesh`/`gpu3d`/`vello2d`.

What is worth borrowing:

- `lib/decimation.rs` (668 lines, pure): LTTB, min-max, 2D grid binning, and
  viewport-aware line/scatter decimation. Directly useful for real-time
  spectral curves.
- Streaming model from `line_chart.rs`: `Arc<[f64]>` primary arrays,
  `replace_primary_data_shared`, `prepare_primary_data`, cached mapped point
  slices keyed by `Arc::ptr_eq`; benchmarked allocation-free updates.
- `ChartInteraction` state machine (zoom/brush/wheel/pan/hover/keyboard) and
  accessibility/legend/annotation summaries — good API shape for Lace's own
  plot element.
- The `express` builders' CPU projection + deterministic SVG export show how
  to separate layout/export from the GPUI painter.

## 2.5 CodeRadar graph check (2026-12-16)

Lace's own CodeRadar store excludes `upstream/**` (`.coderadar.toml`), so the
checkout was indexed separately inside the gitignored read-only reference:

```bash
coderadar init upstream/gpui-toolkit        # creates upstream/gpui-toolkit/.coderadar/
coderadar -C upstream/gpui-toolkit status --format json
```

Index: 715 modules, 1,118 classes, 8,753 functions, 4,988 imports, 12,015 call
edges. `src/` entities per crate from `coderadar query`:

| Crate | Files | Functions | Classes | Import rows |
|---|---:|---:|---:|---:|
| `gpui-d3rs` | 375 | 5,069 | 678 | 2,452 |
| `gpui-px` | 78 | 1,918 | 230 | 823 |
| `gpui-scene3d` | 20 | 492 | 85 | 172 |
| `gpui-mesh` | 9 | 165 | 35 | 42 |

Registry check (crates.io is on disk in `~/.cargo/registry`, unlike the
git checkout): `gpui-d3rs 0.5.10` (lib name `d3rs`) and `gpui-px 0.5.10` are
published, but they are an older snapshot than the 0.11.8 checkout and target
`gpui 0.2` + `wgpu 25` (default features `gpui`, `gpu-2d`; `gpui-3d` optional).
`gpui-px 0.5.10` depends on `gpui 0.2`, `gpui-ui-kit 0.5.10` and
`d3rs/gpu-3d` — not `gpui-fast` or `gpui 0.3` — so it cannot plug into Lace's
backend. `gpui-scene3d` and `gpui-mesh` are not published at all.

Findings from the import graph (`imports` rows, grouped by file):

- **`gpui-scene3d` boundary is clean.** Only `element.rs`, `gpu_element.rs`,
  and `gpu_render.rs` import `gpui`, `gpui_wgpu`, or `wgpu`; `element.rs` is the
  only file importing `image`. The other 17 files (CPU core, `presentation.rs`,
  `shaders.rs`) have no UI/GPU imports. `raster.rs`'s PNG encoder sits behind
  the optional `png` feature.
- **`gpui-d3rs` purity map.** Zero `gpui` / `wgpu` / `vello` / `kurbo` /
  `peniko` import rows in: `scale` (17 files, 375 fns), `array` (7, 172),
  `contour` (11, 122), `delaunay` (2, 58), `interpolate` (14, 164), `geo`
  (34, 621), `hexbin` (1, 35), `quadtree` (5, 75), `polygon` (1, 15),
  `hierarchy` (3, 144), `sankey` (1, 41), `chord` (1, 27), `force` (1, 148),
  `format` (4, 67), `time` (4, 99), `ease` (4, 48), `zoom` (1, 40),
  `selection` (1, 13), and `color` except one file (13 files, 178 fns).
  Renderer-bound modules: `vello2d` (6/6 files), `gpu3d` (6/29), `gpu2d`
  (3/13), `text` (7/10), `axis` (3/5), `grid` (1/3), `legend` (1/3),
  `surface` (2/11), `shape` (10/34 import rows; raw grep raises this to 12/48),
  `mesh` (5/20; raw grep 7/25). The same split appears in the import table
  above: `shape` has 603 functions across 48 files and 379 import rows, so
  vendoring it should be per-file (curves/paths/arc/pie/area/stack/symbol
  first) rather than as a whole module.
- **`gpui-px` is tied to d3rs rendering.** 39/78 px files import `d3rs`;
  most-used submodules by file count: `text` 17, `shape` 16, `color` 13,
  `axis` 11, `scale` 10, `render2d` 10, `grid` 9, `vello2d` 8, `mesh` 6,
  `gpu3d` 4. 34/78 files import `gpui`, 14 import `gpui_design` (raw grep 16),
  2 import `gpui_ui_kit` (raw grep 3, including tests). Function counts by
  module: `mesh_plot` 379, `express` 295, `lib` helpers 247, `interaction`
  147, `line` 134, `boxplot` 86, `scatter` 76, `treemap` 74, `isoline` 71,
  `bar` 69, `contour` 66, `area` 62, `heatmap` 53, `surface3d` 51, `pie` 40.
  Porting the widgets would drag the Vello/wgpu render stack and design
  system along with them.
- **Lace side.** The Lace store has exactly one chart reference:
  `examples/widgets.rs` imports `gpui_kit::component::chart::BarChart` and
  renders a static seven-bar demo. Nothing in `src/` or `lace-widgets/src`
  imports `chart` or `plot`, so new `lace-viz*` crates have no existing
  consumer to break.

Caveat: CodeRadar's Rust call graph resolves only part of the calls through
methods, traits, and cross-crate paths (`render_line_selected_with_id` and
`VelloChartElement::with_builder` show zero callers although `gpui-px` calls
them; `SceneElement::paint_retained` resolves only
`presentation::physical_size`). The entity inventory and import graph are
reliable and were used for the coupling conclusions; call-specific claims in
this report come from source reading.

Useful queries used here:

```bash
coderadar -C upstream/gpui-toolkit \
  query 'imports select file_path, raw where file_path starts_with "crates/gpui-d3rs/src/" limit 10000' --format json
coderadar -C upstream/gpui-toolkit \
  query 'modules select file_path, function_count, class_count where file_path starts_with "crates/gpui-px/src/" limit 1000'
coderadar -C upstream/gpui-toolkit callers crates/gpui-scene3d/src/raster.rs::render
```

## 3. Recommendation: two crates

### `lace-viz` — pure computation, no GPUI

Dependency direction: `lace-viz` (no gpui-kit) ← `lace-viz-gpui` (gpui-kit) ←
applications / examples. `lace-viz` builds on every backend and on wasm.

1. `mesh` module: `gpui-mesh` verbatim (keeping its tests).
2. `scene3d` module: CPU core of `gpui-scene3d` (`scene`, `camera`, `clipping`,
   `transfer`, `prepare`, `retained`, `raster`, `primitives`, `volume`, `legend`,
   `animate`, `limits`, `movie`, `shaders`), dropping the `gpui*`/`gpu` feature
   modules for now and keeping them as optional later. Keep upstream tests
   (2.8k lines) as the regression net. Keep optional features `png`, `mp4`,
   `serde`; add a `gpu` feature later only if the native GPU path is wanted.
3. `scale`, `contour`, `decimate`, plus the pure curve/geometry generators
   needed from `gpui-d3rs` / `gpui-px` (log/pow/symlog scales, nice ticks,
   marching squares, LTTB/min-max). Vendored per-file with ISC headers.

### `lace-viz-gpui` — GPUI adapters

Depends on `gpui-kit` (with the same backend features as `lace-gpui`, so
`gpui-fast` and `gpui-pre` both work) and `lace-viz`.

1. `SceneElement`: port of upstream `element.rs` to `gpui_kit::*` —
   `RenderImage` cache, `paint_image`, `drop_image`, `SceneCamera` + orbit /
   dolly / pan handlers. CPU renderer first; optional GPU presenter deferred.
2. Real-time 2D scientific plot: either a custom `Plot` implementation using
   `gpui_base::plot` (`ScaleLinear`, `Grid`, `PlotAxis`, hover/tooltip,
   `PathCache`) extended with log scales / scatter / heatmap / contour from
   `lace-viz`, or a compact `Window::paint_path` element if the base plot API
   is too constrained. Data enters as `Arc<[f64]>` snapshots, mapped points are
   cached by pointer equality, and viewport LTTB/min-max decimation runs before
   painting. This covers spectral curves at 10k–1M points without Vello.
3. Optional later: SVG export, accessibility summaries, px-style builders for
   bar/pie/boxplot, and a wgpu 31 custom-draw path for large mesh scenes.

### Workspace wiring

Add both crates as workspace members (like `lace-widgets`), edition 2024,
`rust-version = "1.100"`, `publish = false`, Apache-2.0. `gpui-kit`'s facade
re-exports `Application`, `Element`, `canvas`, `Image`/`RenderImage`, so the
adapter does not need a direct GPUI dependency and follows the selected
backend automatically.

## 3.5 Where 3D plugs in, and the wgpu bridge

### Integration points in Lace

Nothing in `src/` or `lace-widgets/src` draws a scene today, so 3D attaches
at three places, in this order:

1. **`lace-viz-gpui/src/scene/element.rs`** — `SceneView`, the port of upstream
   `element.rs` (520 lines). It is a plain `gpui::Element`: `request_layout`
   asks for a relative 1×1 box, `paint` gets `Bounds<Pixels>`, converts to
   device pixels, calls the presenter, and paints the result. Upstream keeps
   the work in `paint` through `window.with_element_state` + `ElementState`,
   which is the right shape for us too: the cached frame and the camera live
   in element state keyed by `ElementId`, not in the caller's entity.
2. **`lace-viz-gpui/src/scene/presenter.rs`** — `trait ScenePresenter {
   fn frame(&mut self, scene: &Scene, camera: &Camera, w: u32, h: u32) ->
   Result<Frame> }` with `CpuRaster` (`raster::render`, 1,812 lines) and,
   behind a `gpu` feature, `WgpuOffscreen`. The boundary type is
   `lace_viz::scene3d::raster::Frame` (RGBA8 + width/height), which both
   presenters and the PNG exporter already speak.
3. **`lace-viz-gpui/src/scene/panel.rs`** — `ScenePanel`, a gpui-kit `Panel`
   in the same shape as `examples/lace_workbench.rs`'s `dock_panel!` macro
   (`EventEmitter<PanelEvent>`, `Focusable`, `BasePanel::panel_name`,
   `Panel::title`). It owns the `Scene`, the `SceneCamera`
   (`Rc<RefCell<Camera>>`), and a toolbar (fit, projection, wireframe, PNG).
   Register it next to the other panels in `register_panels`
   (`examples/lace_workbench.rs:2300`) so `DockArea::load` can restore it.

Keep the dependency direction `lace-viz` ← `lace-viz-gpui` ← app. Do not put
`SceneView` in `lace-widgets`: that crate is the control layer, and a `viz`
feature there would leak `wgpu` into every consumer. Styling uses
`lace_widgets::style::LaceStyle` and `cx.theme()` from the app side, so the
core stays theme-free.

### The wgpu bridge as it actually exists

The upstream GPU path is **not** portable to Lace's GPUI. It needs three
things that only the upstream fork (`sotf-gpui-toolkit-gpui` 0.2.3 +
`gpui_wgpu` 0.2.x) provides:

- `gpui::CustomDrawId`, `gpui::register_custom_draw`, `gpui::lookup_custom_draw`
  (used by `gpu_element.rs` and by `element.rs`'s `PaintSource::Custom`),
- `gpui_wgpu::WgpuContext` (host device/queue),
- `gpui_wgpu::{WgpuCustomDraw, WgpuCustomDrawAdapter}` (the draw callback).

Checked against the crates Lace actually builds:

| Crate | `CustomDraw` | wgpu | Windows renderer |
|---|---|---|---|
| `gpui` 0.3.0 (gpui-pre backend) | none | no direct dep; `gpui_platform` pulls `gpui_renderer_wgpu` on Linux only | `gpui_renderer_d3d11` |
| `gpui-fast` 0.1.23 | none | no dep in core; `gpui-fast-wgpu` exists for Linux/web | `gpui-fast-d3d11` |
| upstream `gpui_wgpu` (fork) | `WgpuCustomDrawAdapter` | wgpu 29 | n/a |

`WgpuCustomDrawAdapter` does not appear anywhere in `~/.cargo/registry`, so the
adapter cannot be compiled against the current stack at all. `gpui` 0.3.0's
`CustomDrawId` search comes back empty; `paint_surface` is macOS/iOS-only
(`CVPixelBuffer`).

What both backends *do* have is `RenderImage` + `Window::paint_image(bounds,
image_bounds, corner_radii, Arc<RenderImage>, frame_index, grayscale)`, with
identical signatures in `gpui` 0.3.0 and `gpui-fast` 0.1.23. That is the only
bridge available today, and it is a pixel bridge:

```
Scene + Camera
   └─ presenter ──> Frame { width, height, rgba: Vec<u8> }   (CPU raster)
                 └─> wgpu 31 device (own instance/adapter/device)
                       create_target → render → read_rgba → Frame
   └─ RenderImage::new(Frame) → paint_image(...) → sprite atlas → screen
```

Consequences to design around:

- **No zero-copy.** `paint_image` copies the frame through the sprite atlas
  (`sprite_atlas.get_or_insert_with(AtlasKey::from(params), …)` reads
  `data.as_bytes`), and gpui-fast's `paint_surface` is macOS-only. A wgpu
  render target cannot be handed to the renderer.
- **Version skew.** Lace's lock resolves `wgpu 31.0.1` (via
  `gpui_renderer_wgpu` 0.3.0). Upstream `gpu_render.rs` (2,881 lines) and
  `gpu_element.rs` (1,060 lines) target wgpu 29. Either port them to 31, or
  accept a second wgpu copy; two wgpu versions cannot share a device, so the
  port is the only path that ever allows sharing.
- **Backend asymmetry on Windows.** gpui-fast renders with D3D11 while wgpu
  would use D3D12/Vulkan. Even a shared NT handle would not reach gpui's
  pipeline through the public API, so the D3D11/D3D12 split does not change
  the conclusion.
- **Cost per frame.** A 1600×1000 RGBA readback is ~6.4 MB, plus the same
  amount uploaded again. Fine at 10–30 Hz on demand (camera or scene dirty),
  wasteful at 60 Hz full-screen.
- **gpui-fast has one extra option.** `fast::dynamic_textures`
  (`DynamicTexture::new_gpu`, `DynamicTexturePlatform`, `paint_dynamic_texture`)
  lets a renderer crate register a texture it owns and update it with tightly
  packed BGRA rows, bypassing the sprite atlas. It is still an upload, not a
  share, and it exists only on the fast backend — a second-stage optimisation,
  not the first bridge.

### Three transports for getting pixels onto the GPUI canvas

Vendored viz code should stop at a `wgpu::TextureView`: keep upstream's
encoder-level shape (`GpuRenderer::encode` / `encode_to_views` into a
`GpuTarget`, or a strict `render(&mut self, encoder: &mut wgpu::CommandEncoder,
target: &wgpu::TextureView)`). Everything host-specific lives in
`lace-viz-gpui/src/scene/transport/`. There are three transports, in order of
complexity:

| Transport | Cost/frame | Overlays, clipping | Unsafe / patched crates | Use for |
|---|---|---|---|---|
| 1. CPU readback → `RenderImage` | PCIe copy both ways (~6.4 MB at 1600×1000) | full native | none | first build, charts, on-demand 3D |
| 2. Child `HWND` + wgpu surface | none | broken (airspace over popups) | none, but Win32 window + input routing | dedicated full-window viewport |
| 3. Shared D3D11 ↔ D3D12 texture | none | full native | yes (`wgpu-hal` + D3D11 renderer patch) | 60+ FPS interactive 3D inside docks |

**1. CPU readback (build first).** Own headless `wgpu::Device` via
`GpuRenderer::new(format)`, `create_target` → `render` → `read_rgba() ->
image::Frame`; wrap as `RenderImage::new(vec![frame])` and `paint_image`.
`Frame` from `raster.rs` and `read_rgba` are the same `image::Frame` type, so
the CPU and GPU presenters share the upload path and the PNG exporter. Render
only when scene or camera is dirty, at widget device-pixel size, and
optionally on a worker thread with a one-frame delay so `map_async` never
blocks paint. No `unsafe`, identical on both backends.

**2. Child `HWND`.** `gpui_fast::Window` implements
`raw_window_handle::HasWindowHandle` (`gpui-fast-0.1.23/src/window.rs:8834`),
and `gpui-fast-windows` itself reads `RawWindowHandle::Win32(hwnd)` in
`popup_host`/`minimize_restore`. So the parent HWND is reachable without a
patch. Create a borderless `WS_CHILD` window, sync its rect from the element's
bounds, and give it to `wgpu::Instance::create_surface`. Costs: airspace
(GPUI popups, tooltips and menus draw behind it), input must be forwarded or
handled on the child (orbit, wheel, IME, focus), and z-order/DPI need care.

**3. Shared GPU texture.** Two halves, and the D3D11 half is smaller than it
looks because gpui-fast already has the seam:

- *D3D11 side:* `gpui-fast-d3d11` has `fast::dynamic_textures`
  (`DirectXDynamicTextures` implementing `DynamicTexturePlatform`,
  `Entry { size, gpu: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)> }`).
  `directx_atlas.rs:92` resolves `dynamic_textures::view(id)` before the atlas,
  and `Window::paint_dynamic_texture` draws it; `DynamicTexture::new_gpu(size)`
  exists for "renderer crates allocate and own their GPU memory on their own
  context". So the patch needed in `gpui-fast-d3d11` (via `patches/`, same
  pattern as `patches/gpui-fast-windows`) is: create the D3D11 texture with
  `D3D11_RESOURCE_MISC_SHARED_NTHANDLE`, export it with
  `IDXGIResource1::CreateSharedHandle`, and register its SRV under the
  dynamic-texture id; the sampling pass already exists. The same patch has to
  add the wait on the shared fence/keyed mutex before sampling.
- *wgpu side:* force `Backends::DX12` (the default may pick Vulkan) on an
  adapter that is the same physical GPU as the D3D11 device — laptop dual-GPU
  setups break handle sharing. Safe wgpu 31 has no external-texture import;
  opening the NT handle needs `wgpu-hal`/`wgpu-core` internals
  (`ID3D12Device::OpenSharedHandle`, `create_texture_from_hal`), i.e. a wgpu
  fork or unsafe glue. Cross-API sync (shared `ID3D11Fence`/`ID3D12Fence`, or
  keyed mutex acquire/release) is the real work; wgpu's public API exposes no
  fence interop.
- *Backend scope:* `gpui` 0.3.0 has no `DynamicTexture` API, so this transport
  is gpui-fast-only unless the 0.3 renderer gets the same patch.

**Recommended staging:** ship `CpuRaster` first (deterministic,
headless-testable, no wgpu in the graph); then `WgpuOffscreen` (transport 1)
behind `lace-viz-gpui/gpu` to prove the vendored renderer on wgpu 31; take
transport 2 only for a standalone viewer; do transport 3 only if profiling
shows the readback is the bottleneck. Zero-copy via custom draw in
gpui/gpui-fast would remove the D3D11 patch, but nothing in the current stack
provides that hook.

### Scaffold in tree (2026-12-16)

- `crates/lace-viz`: `camera`, `mesh`, `scene` (private fields + generation
  bump on every mutation), `raster` (`CpuRaster` placeholder returning
  `image::Frame`), `gpu` behind the `wgpu` feature (`GpuSceneRenderer`, encoder +
  `TextureView`). Tests: 3.
- `crates/lace-viz-gpui`: `presenter` (`PresentTarget` enum,
  `ScenePresenter`, `CpuRasterPresenter`), `view` (`SceneView` implementing
  `Render` via `canvas`; render key = generation + physical size; old image
  evicted with `Window::drop_image`). Features `gpui-fast` (default) and
  `gpui-pre` forwarded to `gpui-kit`.
- Both in `[workspace] members`; `image = "0.25"` unifies with GPUI's copy
  (0.25.10) so `RenderImage::new(vec![frame])` needs no conversion.
- Verified: `cargo check -p lace-viz -p lace-viz-gpui` (gpui-fast), `cargo
  check -p lace-viz-gpui --no-default-features --features gpui-pre`, `cargo
  check -p lace-viz --features wgpu` (wgpu 31.0.1), `cargo test -p lace-viz`
  (3 passed).

Superseded by the vendoring status section below: the scaffold's own
`camera`/`mesh`/`scene`/`raster`/`gpu` modules were replaced by the vendored
`mesh/` and `scene3d/` trees, and `lace-viz-gpui` now targets that API.

### Vendoring status (2026-12-16, resumed, building and tested)

The OpenCode session ("Plan review") that built the scaffold went on to vendor
the real upstream code and stopped mid-edit when its free usage limit ran out.
A follow-up pass finished the rewiring; the uncommitted tree is now:

- `crates/lace-viz/src/mesh/` — `gpui-mesh` verbatim: `chunk`, `composite`,
  `dataset`, `decomposition`, `field`, `grid`, `structured_boundary`,
  `time_series`; `mod.rs` stands in for upstream's `lib.rs`. Paths are
  `crate::mesh::…`.
- `crates/lace-viz/src/scene3d/` — the CPU core of `gpui-scene3d`: `animate`,
  `camera`, `clipping`, `legend`, `limits`, `movie`, `prepare`, `presentation`,
  `primitives`, `raster`, `retained`, `scalar`, `scene`, `shaders`, `transfer`,
  `volume`; `mod.rs` carries upstream's `SceneError`. The scaffold's flat
  `camera.rs`/`mesh.rs`/`scene.rs`/`raster.rs` are gone. Upstream `crate::X`
  paths were rewritten to `crate::scene3d::X` and `gpui_mesh::` to
  `crate::mesh::`; no behaviour changed. 14.9k lines of `src` in total.
- `crates/lace-viz/tests/` — 21 CPU-only integration test files (about 3,800
  lines including the `support/` allocator probe) from `gpui-mesh/tests`
  (9 of 9) and `gpui-scene3d/tests` (12 of 15), with the
  `#[cfg(all(feature = "gpu", …))]` `GpuRenderer` functions removed.
- `crates/lace-viz/NOTICE.md` plus a root `NOTICE` entry name the source repo,
  the pin, the vendored crates and every adjustment; each copied file keeps the
  upstream `Copyright 2025-2025 Pierre F. Aubert` ISC header.
- `crates/lace-viz-gpui` — `presenter` (`ScenePresenter`, `CpuRaster`) and
  `view` (`SceneView`) ported onto the vendored `Scene`/`Camera`/`raster::Frame`
  (details below).
- Root `Cargo.toml` and `lace-widgets/Cargo.toml` are still `edition = "2024"`,
  `rust-version = "1.100"`, workspace `resolver = "3"`. That bump is still a
  deliberate decision (action 5) and was left untouched.
- `.gitignore` ignores `/upstream/`, `/.venv/`, `/.coderadar/`.

What was dropped or feature-gated, and why:

- `element.rs`, `gpu_element.rs`, `gpu_render.rs` were not copied at this
  point: they need GPUI 0.2's `CustomDraw`/`gpui_wgpu` and wgpu 29. Nothing
  vendored linked `gpui` or `wgpu` then, so the crate's `wgpu` feature carried
  no dependency. *(2026-12-17: `gpu_render.rs` was later ported to
  `scene3d/gpu.rs` on the workspace's wgpu 31 and the `wgpu` feature now
  carries `wgpu`/`bytemuck`/`pollster`; `element.rs` and `gpu_element.rs`
  stay out.)*
- `presentation::RenderKey` lost the three `gpui-gpu`-only helpers
  (`geometry_matches`, `camera_matches`, `resource_inputs_match`) that only
  `gpu_element.rs` called. `RenderKey::{new, matches}` and `physical_size` were
  made `pub` (they were `pub(crate)`) so `lace-viz-gpui` can key its image
  cache on them.
- `shaders` stays unconditional, not behind `wgpu`: the CPU rasterizer reads
  `shaders::WIREFRAME_DEPTH_ULPS`, so gating it would break the software path.
- The new `wgpu` feature carries the GPU-preparation surface that has no CPU
  caller: `primitives::{gpu_vertex, gpu_value, gpu_supported}`,
  `scalar::gpu_supported` and `retained::SceneRevision::{from_prepared,
  matches_buffers, scalar_only_matches}`. All of it is pure `f32`
  packing/buffer-identity code, kept for the wgpu 31 path in section 3.5 and
  marked `#[expect(dead_code, …)]` until a presenter uses it.
- Compiled unconditionally instead of upstream's `gpui`/`gpu` gating:
  `Actor::effective_color`, `retained::SceneRevision::{new, matches}` and the
  `GeometryIdentity` reuse helpers (`same_topology`, `scalar_association`,
  `source_identity`, `matches_buffers`). The CPU preparation cache and
  `presentation::RenderKey` need them, and they are pure.
- `scene::coefficient_sensitive_scene` was dropped: only the unvendored
  element/GPU tests used it, and it was `test`-only upstream in practice.
- `transfer::raw_f32_range`'s test lost its `#[cfg(feature = "gpu")]` gate: the
  function itself is ungated and `scalar` calls it, so the test belongs in the
  default build.
- Upstream test files not copied at first: `gpui-mesh/tests/{allocation_contracts,
  general_boundary_memory, structured_boundary_memory,
  grid_rejection_allocations}.rs` and `gpui-scene3d/tests/allocation_contracts.rs`
  (all need `gpui-profiler::AllocProbe`), `gpui-scene3d/tests/{camera_precision,
  gpu_upload_limits}.rs` (wgpu renderer only) and `pressure_pipeline.rs`
  (needs `gpui-dataset-transformation`). The follow-up pass below closed the
  first group, and the 2026-12-17 GPU follow-up below vendored the two
  wgpu-renderer tests; only `pressure_pipeline.rs` remains out.

`crates/lace-viz-gpui` after the port:

- `presenter`: `trait ScenePresenter { fn frame(&mut self, scene: &Scene,
  camera: &Camera, width: u32, height: u32) -> Result<raster::Frame,
  SceneError> }` with `CpuRaster` over `raster::render`. `Frame` is the
  boundary type, so an offscreen wgpu presenter can be added without touching
  the view.
- `view`: `SceneView` owns the `Scene` and a `Camera`. Its GPUI element caches
  the frame under `presentation::RenderKey` (scene revision, camera, physical
  size, background, limits, effective materials), evicts the previous image
  with `Window::drop_image`, paints with `Window::paint_image` and exposes
  `orbit`/`dolly`/`pan`/`fit`, `render_frame` for headless use and
  `last_error`. `image = "0.25"` is a direct dependency so
  `RenderImage::new(vec![image::Frame])` needs no conversion (one `image
  0.25.10` in the lock, shared with both GPUI backends).

### Follow-up: allocation contracts, the workbench panes, the toolchain

Three follow-ups after the vendoring pass. First, the allocation-contract gap
is closed: `gpui-profiler` turned out to be the only thing those five tests
need, so `crates/lace-viz/tests/support/alloc_probe.rs` carries its used
subset (`AllocSnapshot`, `AllocationBudget`, `AllocProbe`, plus upstream's
counting `#[global_allocator]`) with `stats_alloc` as a test-only
dev-dependency, and the five files are vendored as
`tests/{mesh_allocation_contracts, general_boundary_memory,
structured_boundary_memory, grid_rejection_allocations,
scene_allocation_contracts}.rs`. `cargo test -p lace-viz` now runs 189 tests
(131 unit, 50 integration, 8 doctests). The two remaining skips are deliberate:

| Skipped | What it needs | Why not vendored |
|---|---|---|
| `gpui-scene3d/tests/camera_precision.rs`, `gpu_upload_limits.rs` | `GpuRenderer`/`GpuRenderError` from `gpu_render.rs` | That module is 2,881 lines of wgpu 29 (`bytemuck`, `pollster`, `web-time`) and the GPU presenter is explicitly deferred (section 3.5). Vendoring it would add a second wgpu generation to the tree for tests only; port it with the presenter, not before. |
| `gpui-scene3d/tests/pressure_pipeline.rs` | `Plane`, `slice`, `probe`, `isosurface` from `gpui-dataset-transformation` | The transitive module closure is 6,257 lines across 16 modules (`probe` → `stencil` → `convert` → `cell_plan` → `cell_mean`/`mean`/`weighted_mean`/`calculator`; `slice`/`isosurface` → `geometry` → `threshold`), i.e. ~30% of a 21,277-line crate, for one 100-line test. Revisit when Lace actually needs dataset filters (step 4 below), or vendor it as its own `lace-viz-transform` crate rather than into the core. |

Nothing in `lace-viz` itself imports GPUI; its default dependencies are
`thiserror`, `smallvec` and optional `image` only, and the optional `wgpu`
feature adds `wgpu`, `bytemuck` and `pollster` for `scene3d::gpu` (2026-12-17).

Second, the workbench tries the new code. `examples/lace_workbench.rs` gains a
**3D View** pane (a 36×18 torus triangle mesh coloured by height through
`TransferFunction::viridis`, `SceneView` fitted to the bounds, drag to orbit,
wheel to dolly, Fit and Wireframe buttons, the presenter's `last_error` on the
status line) and a **2D Graphs** pane (a 128-bin Lorentzian spectrum, a
14-point scatter and an 8-bar channel chart over `gpui_kit::component::chart`,
with a grid toggle). Both ride a new root `viz` feature, which `gpui-fast` and
`gpui-pre` enable, backed by optional `lace-viz`/`lace-viz-gpui` dependencies;
a default `cargo build` still pulls neither. The panes register through the
workbench's usual `dock_panel!` + `register_panels` + `rebuild` + `KEY_TO_PANEL`
path (`panels()` now appends the viz keys when the feature is on), so save,
load, pinning and floating all treat them like the other panes. The initial
charts used gpui-kit's chart layer. The follow-up below adds numeric canvas
plots for the spectrum and contours.

Third, the workspace finally declares what it already builds with: Rust 1.100,
`edition = "2024"` and `resolver = "3"` on `lace-gpui`, `lace-widgets`,
`crates/lace-viz` and `crates/lace-viz-gpui`, plus a `rust-toolchain.toml`
pinning `1.100`. There was nothing left to migrate in the sources: the tree has
no `unsafe` block, no `extern` block, no `static mut` and no `gen` identifier
anywhere in `src/`, `lace-widgets/src`, `examples/`, `tests/` or `crates/`, and
the edition-2024 changes that matter for this code (tail-expression drop
order, RPIT captures, `if let` rescoping, never-type fallback) are already
compiled under edition 2024 — the workspace simply had no manifest pin and no
toolchain file. `src/button.rs` lost four stale imports and two dead constants
along the way.

Verified (2026-12-16, Windows, `rustc 1.100.1` via `rust-toolchain.toml`):

| Command | Result |
|---|---|
| `cargo check -p lace-viz` | passes, no warnings |
| `cargo check -p lace-viz --features wgpu` | passes, no warnings |
| `cargo test -p lace-viz` | 189 passed (131 unit, 50 integration, 8 doctests) |
| `cargo check -p lace-viz-gpui` (default `gpui-fast`) | passes, no warnings |
| `cargo check -p lace-viz-gpui --no-default-features --features gpui-pre` | passes, no warnings |
| `cargo test -p lace-viz-gpui` | 6 passed |
| `cargo clippy -p lace-viz -p lace-viz-gpui --all-targets` | clean (also with `--features wgpu` and `gpui-pre`) |
| `cargo build --workspace --features gpui-fast --examples` | passes (the only warnings are two pre-existing dead-code ones in `lace-widgets/examples/lacestyle.rs`) |
| `cargo test --workspace` and `cargo test --workspace --features gpui-fast` | 350 passed, 0 failed |
| `cargo clippy --workspace --all-targets --features gpui-fast` | no errors; 39 pre-existing style lints outside `crates/lace-viz*` |
| `cargo run --features gpui-fast --example lace_workbench -- --selfcheck` | `selfcheck: ok`, exit 0 (real window, both new panes rendered) |
| `target/debug/examples/lace_workbench.exe` (plain launch, 14 s) | no output, no panic; window closed afterwards |

### Follow-up on 2026-12-17

- `SceneView` now renders a keyed GPUI element that keeps its `RenderKey` and
  image in window-owned state. It evicts replaced or invalidated images
  immediately. When GPUI drops the element state, a foreground task attempts
  eviction after the frame update if the originating window is still open.
- `lace-viz::d3` includes gpui-d3rs's linear, log, band, point, ordinal and
  time scales, numeric and time ticks, contour generation, and the upstream
  unit tests. The LTTB, min-max, and grid-binning algorithms and their viewport
  adapters come from gpui-px's CPU-only decimation module. The selection covers
  the requested CPU algorithms. GPU and Vello renderers remain outside the
  port because they target a different GPUI and wgpu stack.
- **2D Graphs** samples a 4,096-bin spectrum and draws the 256 LTTB-selected
  points on numeric axes. It also draws five logarithmically spaced
  marching-squares levels of a two-peak Gaussian field. The Grid toggle
  applies to both canvas plots and the existing scatter and bar charts.
- Workspace Clippy went from 49 diagnostics (32 unique warnings) to zero.
  The cleanup added no lint suppressions.

Verified on Windows with Rust 1.100.

| Command | Result |
|---|---|
| `cargo build --workspace --features gpui-fast --examples` | Passed |
| `cargo test --workspace --features gpui-fast` | 504 passed, 12 ignored, 0 failed |
| `cargo check -p lace-viz-gpui --no-default-features --features gpui-pre` | Passed |
| `cargo clippy --workspace --all-targets --features gpui-fast` | Passed with 0 warnings |
| `cargo run --features gpui-fast --example lace_workbench` | Opened the workbench window, then closed it normally. Exit 0. |
| `cargo run --features gpui-fast --example lace_workbench -- --selfcheck` | Passed on retry. The first run failed the band-to-dock and window-edge drag assertions. |

Still open:

1. The workbench smoke test exercises the live rendering path. Pixel-level
   golden-frame assertions are still pending.
2. `pressure_pipeline.rs` and the two wgpu-renderer tests stay unvendored for
   the reasons in the table above; the wgpu presenter (step 5) is where the
   latter belong. *(2026-12-17: the wgpu presenter landed; both renderer
   tests are now vendored under `--features wgpu` and `pressure_pipeline.rs`
   remains out.)*

### Follow-up on 2026-12-17: streaming plot, wgpu 31 presenter, workbench switches

The remaining step 4/5 items are done:

- **`LinePlot`** (`crates/lace-viz-gpui/src/plot/{mod,paint,style,svg}.rs`):
  a reusable GPUI view for streaming 2D line charts. Series grow via
  `push`/`extend` and can be capacity-capped so old samples are dropped in
  amortised `O(1)`. Geometry is rebuilt only when the data, visible X range
  or pixel width changes, and only for visible samples (one neighbour past
  each edge), passed through the vendored LTTB decimation. Left-drag pans,
  wheel zooms about the pointer (pixel, line and page deltas normalized via
  `ScrollDelta::pixel_delta`), `fit_x` returns to the data extent, the Y
  axis follows visible samples unless fixed, and `PlotStyle::from_theme`
  picks up the gpui-kit palette. `to_svg(width, height)` exports the same
  axes/series as standalone SVG. Unit tests cover streaming bounds,
  viewport-limited decimation on zoom, pan math, fitting, tick labels and
  SVG escaping/colour conversion.
- **Workbench Graphs pane** now draws its 4,096-bin spectrum and a 25 Hz
  live sensor series (2,000-sample capacity, 8 s sliding window) through
  `LinePlot`, keeps the contour/scatter/bar charts, restyles both plots when
  the gpui-kit theme changes (`observe_global::<Theme>`), and its SVG button
  writes `target/lace-spectrum.svg`. Grid/Fit cover both plots.
- **wgpu 31 renderer** (`crates/lace-viz/src/scene3d/gpu.rs`, feature
  `wgpu`): upstream's `gpu_render.rs` ported from wgpu 29 to the workspace's
  wgpu 31 (31.0.1), trimmed to the offscreen path (`GpuRenderer::{new,
  from_shared_device, build_with_adapter, upload, create_target, render,
  encode, read_rgba, device, adapter_info}`, plus `gpu_available()`); the
  incremental paging/sync machinery, `GpuStats` and caller-owned attachment
  were dropped. Surface/LUT/wireframe/primitive/clip/frustum/precision/
  readback behavior is kept.
- **`WgpuPresenter`** (`crates/lace-viz-gpui/src/gpu.rs`, feature `wgpu`):
  opens a standalone headless device, caches the uploaded scene across
  frames (geometry by `PreparedScene` identity, materials by value:
  transfer, opacity, colour, clip planes, wireframe, background), resizes
  the target on dimension changes and returns the same `Frame` as
  `CpuRaster`. No adapter, failed device request, unsupported format or
  device loss switches permanently to `CpuRaster` with a status string;
  `ScenePresenter::describe` (default `"CPU raster"`) is overridden to name
  the adapter or fallback reason.
- **`SceneView`** gained `set_presenter` (bumps a presenter revision so the
  window-owned cached image is evicted) and `presenter_description`.
- **Feature wiring:** root `wgpu = ["viz", "lace-viz-gpui/wgpu"]`. With it
  the workbench 3D View toolbar shows a `GPU` toggle (off by default, so the
  pane starts on `CpuRaster`; switching swaps `CpuRaster`/`WgpuPresenter`) and
  the status line shows the active transport; without it the button is absent
  and the CPU rasterizer is always used. The CPU presenter remains the default.
- **Upstream GPU tests vendored:** `crates/lace-viz/tests/camera_precision.rs`
  (3 tests) and `gpu_upload_limits.rs` (1 test), with the ISC header,
  rewritten imports and `#[cfg(feature = "wgpu")]` instead of upstream's
  `gpu` feature. With `GPUI_REQUIRE_GPU=1` both run against the machine's
  wgpu adapter (4 passed) rather than skipping.

Verified on Windows with Rust 1.100 (`rustc 1.100.1`):

| Command | Result |
|---|---|
| `cargo build --workspace --features gpui-fast --examples` | Passed |
| `cargo test --workspace --features gpui-fast` | 516 passed, 12 ignored, 0 failed |
| `cargo test --workspace --features gpui-fast,wgpu` | 524 passed, 12 ignored, 0 failed (incl. the 4 GPU integration tests and 4 `WgpuPresenter`/switch tests) |
| `cargo check -p lace-viz-gpui --no-default-features --features gpui-pre` | Passed |
| `cargo check -p lace-viz-gpui --no-default-features --features gpui-pre,wgpu` | Passed |
| `cargo clippy --workspace --all-targets --features gpui-fast` | Passed, 0 warnings |
| `cargo clippy --workspace --all-targets --features gpui-fast,wgpu` | Passed, 0 warnings |
| `cargo run --features gpui-fast --example lace_workbench` | Window opened, no panic, closed normally |
| `cargo run --features gpui-fast,wgpu --example lace_workbench` | Window opened with the GPU toggle, no panic, closed normally |

Still open: pixel-level golden-frame assertions for the workbench.

### Transport 3: zero-copy shared texture (2026-12-17)

- `patches/gpui-fast-d3d11` (diff in `patches/gpui-fast-d3d11-shared-textures.diff`)
  adds `fast::shared_textures`: a BGRA8 D3D11 texture created with
  `SHARED | SHARED_NTHANDLE`, registered as a dynamic texture, its NT handle
  and adapter LUID exported.
- `lace-viz-gpui::SharedTexturePresenter` (feature `shared-texture`, Windows +
  gpui-fast): DX12-only wgpu instance, adapter picked by LUID, handle opened
  with `OpenSharedHandle`, wrapped via `texture_from_raw` /
  `create_texture_from_hal`. All unsafe code is in
  `crates/lace-viz-gpui/src/shared.rs` and the patch's `shared_textures.rs`.
  Any transport failure falls back to `WgpuPresenter` (readback), then the CPU
  rasterizer.
- **Two-texture front/back ring.** Each frame renders into the ring slot that
  was not last handed to GPUI (rendering into the back slot, then handing its
  `DynamicTexture` to GPUI and swapping `front`), so GPUI never samples a
  texture D3D12 is writing. Both textures, their D3D11 registrations, fence
  state and wgpu targets are released and reallocated on resize; drop and
  fallback release both slots. On the first target of a resize the ring is
  built (`RingSlot` × 2); if fence setup fails the presenter degrades to the
  single-texture CPU-wait path and reports it in `describe()`.
- **Synchronization: shared fence, not keyed mutex.** Chosen over a keyed
  mutex because wgpu-hal 31's DX12 queue already has GPU-side
  `add_wait_fence`/`add_signal_fence` hooks that map directly onto
  `ID3D12CommandQueue::Wait/Signal`, while `ID3D11DeviceContext4::Wait/Signal`
  queues the same kind of non-blocking GPU wait on D3D11; a keyed mutex would
  need CPU-blocking `AcquireSync/ReleaseSync` calls around both command
  streams and is not exposed by wgpu-hal. Each ring slot owns two
  `ID3D12Fence`s created with `D3D12_FENCE_FLAG_SHARED` (initial value 0): a
  write fence and a separate read fence, whose NT handles are opened on D3D11
  through `ID3D11Device5::OpenSharedFence` (`attach_shared_fences`). Per
  frame, D3D12 stages `Signal(write_fence, write_value)` (1, 2, 3, …) on the
  wgpu queue after `ExecuteCommandLists`; the D3D11 renderer's atlas lookup
  (`before_sampling`) queues `Wait(write_fence, write_value)` on the immediate
  context only before the first sampling of a new published write value;
  later reads of the same value skip that wait. Every GPUI frame that samples
  a registered shared texture is deduplicated per frame per slot and the
  patch's `FrameGuard` (installed in `D3D11Renderer::render` and
  `fast::partial::draw`) queues `Signal(read_fence, ++read_counter)` after the
  frame's draw commands, so repainting the same `DynamicTexture` without a new
  present still produces a fresh read-done signal. Before D3D12 rewrites a
  slot it reads `last_released`: if non-zero, D3D12 stages
  `Wait(read_fence, last_released)` before its next `ExecuteCommandLists`;
  if the slot was never sampled, no D3D11 read exists and no wait is needed.
  Write and read values never share a fence or value space. No CPU
  `device.poll(wait)` is in the steady-state path. A CPU-wait fallback is kept
  only when the fences cannot be created or opened, and `describe()` names
  `shared fence sync (two-texture ring)` or
  `CPU wait fallback (shared fence unavailable: …)`.
- **Resource state.** Before D3D11 samples a slot, its D3D12 resource is back
  in `COMMON`. This relies on documented implicit decay for simultaneous-access
  resources, not an extra explicit barrier: DirectX-Specs, "D3D12 Resource
  Heaps", states "The D3D11 driver must treat all shared resources as D3D12
  simultaneous_access. These resources can be opened and used within D3D12,
  using all the rules associated with D3D12 simultaneous_access"; and
  "Using Resource Barriers to Synchronize Resource States in Direct3D 12"
  ("State decay to common") states that textures with
  `D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS` decay to `COMMON` when an
  `ExecuteCommandLists` operation completes on the GPU. wgpu-hal submits each
  frame as its own `ExecuteCommandLists` and signals the frame fence after it,
  so once the D3D12 signal completes the resource is in `COMMON` for D3D11.
  The opened resource reports flags `0x21`
  (`ALLOW_RENDER_TARGET | ALLOW_SIMULTANEOUS_ACCESS`) on the tested RTX 3090.
  wgpu's tracker is kept consistent with this rule: the imported texture is
  wrapped as `TextureUses::UNINITIALIZED` (mapped to `COMMON`) so wgpu emits
  the first `COMMON -> RENDER_TARGET` barrier; after decay, the next frame's
  render-attachment use implicitly promotes `COMMON -> RENDER_TARGET` under
  the same simultaneous-access rule while the tracker's recorded state stays
  `COLOR_TARGET`, which is the state that render pass requests.
- **Patch hooks.** `shared_textures.rs` holds the fence registry and unsafe
  calls (`OpenSharedFence`, `Wait`, `Signal`, texture/fence creation);
  `dynamic_textures.rs` clears fence state on device release/loss;
  `directx_atlas.rs` calls `before_sampling` when resolving a dynamic texture
  view; `directx_renderer.rs` and `fast/partial.rs` create the `FrameGuard`
  that signals read completion after the frame's draws. The diff is relative
  (`a/src/...`, `b/src/...`) and has no user paths.
- Workbench: `--view3d-shared` (or the toolbar toggle) selects it.
  `LACE_VIZ_SHARED_DEBUG=1` enables wgpu `DEBUG | VALIDATION` (D3D12 debug
  layer) for the shared DX12 instance.

Verified on Windows with Rust 1.100 (`rustc 1.100.1`) on an RTX 3090:

| Command / run | Result |
|---|---|
| `cargo build --workspace --features gpui-fast --examples` | Passed |
| `cargo test --workspace --features "gpui-fast,shared-texture"` | Passed: 529 passed, 12 ignored, 0 failed (incl. doctests) |
| `cargo check -p lace-viz-gpui --no-default-features --features gpui-pre` | Passed |
| `cargo clippy --workspace --all-targets --features "gpui-fast,shared-texture"` | Passed, 0 warnings |
| `lace_workbench.exe --view3d-shared` (built with `gpui-fast,shared-texture`) for 20 s | Log: `3D view transport: GPU shared texture · zero-copy D3D11/D3D12 · shared fence sync (two-texture ring) · wgpu 31 DX12 · NVIDIA GeForce RTX 3090 · LUID 0:55856`; no panic |
| `LACE_VIZ_SHARED_DEBUG=1` orbit stress (temporary stress hook, removed after the run), ~285 rendered frames (~140 per ring slot) | No D3D12/wgpu validation messages, no deadlock; opened resource flags `0x21` confirmed |
| Presenter wall time, debug build, 346×635 pane, orbit stress | Shared zero-copy: ~3.7 ms avg over 120 frames (warm-up 6.3 ms first 60); offscreen readback: ~2.7 ms avg over 180 frames (that run selected Vulkan for `WgpuPresenter`). Not a like-for-like backend comparison; at this small size zero-copy showed no wall-clock win, though it skips the CPU readback/upload path. |

Still open / carried:

1. The `gpui-fast-d3d11` patch has to be carried until upstream exposes a
   shared-texture registration API.
2. Frame timing should be re-measured in release on a larger viewport and with
   both presenters on the same backend; the debug-build small-pane measurement
   above is inconclusive.
3. The D3D12 debug-layer check used a temporary orbit stress hook; no
   validation messages were observed, but a permanent 3D animation/selfcheck
   stress would make that repeatable without touching the example.

## 4. Order of work and effort

| Step | Work | Effort | Status |
|---|---|---|---|
| 0 | Scaffold `lace-viz` + `lace-viz-gpui` | Low | Done (uncommitted; the scaffold's own modules were replaced by the vendored code) |
| 1 | Copy `gpui-mesh` + tests into `lace-viz::mesh` | Low, mechanical | Done: 9 modules and 9 of 9 test files; `cargo test -p lace-viz` green |
| 2 | Copy `gpui-scene3d` CPU core + tests; drop gpui/gpu modules | Low–medium, mostly path/cfg pruning | Done: 16 modules vendored, gpui/gpu modules dropped, 12 of 15 test files (the two wgpu-renderer ones stay out by design); GPU-prep helpers behind the `wgpu` feature |
| 3 | Port `SceneElement` (~250 lines) to `gpui_kit::*`; smoke-test a rendered actor | Medium | Done. The workbench's "3D View" uses orbit/zoom and a window-owned element cache. |
| 4 | Vendor pure scales/contour/decimate; build real-time 2D plot on `gpui-base::plot` or direct paint | Medium | Done. CPU vendoring, direct-paint contour charts and the reusable streaming `LinePlot` (capacity-capped series, viewport LTTB decimation, pan/zoom, theme style, SVG export) are in; the Graphs pane uses it for the spectrum and a 25 Hz live series. |
| 5 | Optional: offscreen wgpu 31 presenter (readback → `RenderImage`), px-style chart builders, SVG export | Later | Done for the presenter and SVG export. `lace-viz::scene3d::gpu` (wgpu 31 port of `gpu_render.rs`) and `lace-viz-gpui::gpu::WgpuPresenter` (CPU fallback) live behind the `wgpu` feature, vendored GPU tests pass on a real adapter, and the workbench 3D pane switches CPU/GPU. |
| 6 | Port the px-style builder layer: pure builders/layouts in `lace-viz::px`, GPUI elements in `lace-viz-gpui::px` | Medium | Done (2026-12-17): line, scatter, bar, area, histogram and heatmap builders and pure layouts are in; the workbench **Charts** pane shows all six through the new API. See 4.1. |
| 7 | Port the remaining px chart kinds (box, pie, contour, isoline, treemap, mesh/surface), express helpers (annotations, facets, colour/size mapping) and shared interaction state; finish line log/legend/LinePlot styling/tooltips | Medium–high | Done (2026-12-17): all listed kinds and helpers are in `lace-viz::px` / `lace-viz-gpui::px`, the workbench Charts pane collects the ported chart cards (30 including mesh, surface, line3d and scatter3d via `SceneView`), and interaction state/crosshair/tooltips are wired through `ChartView` and `LinePlot`. See 4.1 for skipped express families. |

### 4.1 `gpui-px` builder survey and port status (2026-12-17)

**Survey.** `gpui-px` 0.11.8 (78 files, ~49k lines) is a Plotly-Express-style
layer over `gpui-d3rs`. Its builders are grouped as:

| Family | Constructors and builder methods | Pure core | Tied to upstream GPUI/Vello/GPU |
|---|---|---|---|
| Line | `line(&x, &y)`; `.add_series` / `.add_series_with_x`, `.add_series_y2` / `y2_label` / `y2_range`, `.label`, `.color(0xRRGGBB)`, `.stroke_width`, `.opacity`, `.curve(CurveType)`, `.show_points`, `.fill`, `.dash_array` / `.dash_style`, `.error_y`, `.x_scale` / `.y_scale` (`ScaleType`), `.x_range` / `.y_range`, `.x_tick_format` / `.y_tick_format` / `.tick_count`, `.annotations`, `.legend_position`, `.hidden_series`, `.on_legend_click`, `.theme` / `.design`, `.renderer_2d` / `.vello_backend`, `.size` / `.fill` / `.min_size` / `.aspect_ratio`, `.to_svg`, `.legend_summary` / `.annotation_summary` / `.accessibility_summary`, `.build()` | validation, `PxScale` linear/log/time/pow/symlog transforms and ticks, domain padding, series/stacking data, legend/annotation/accessibility metadata, SVG export | `build()` assembles GPUI `div`s and `d3rs::axis` / `grid` / `text` / `shape` renderers (Vello `VelloChartElement` or legacy gpu2d), `gpui_design::DesignSystem`, `gpui_ui_kit` |
| Scatter | `scatter(&x, &y)`; series, `.point_radius`, `.symbol` / `.series_symbol`, `.sizes`, `.point_colors`, `.color_scale`, `.show_colorbar`, `.error_x` / `.error_y`, `.opacity`, `.raster_backend` / `.renderer_2d`, common title/label/scale/range/legend/size/SVG/accessibility methods | same scale/domain/decimation math, colour mapping | GPUI paths or Vello scene builder for markers; gpu2d |
| Bar | `bar(&categories, &values)`; `.label`, `.add_series`, `.mode(BarMode::{Grouped,Stacked,Percent})`, `.orientation(Vertical/Horizontal)`, `.bar_gap`, `.border_radius`, `.error_y`, `.opacity`, `.y_scale` (Y only), `.y_range`, common methods | `BandScale` layout, `Stack` offsets, domain and category-tick math, SVG scene | GPUI quads / Vello scene, axis/grid/text renderers |
| Area | `area(&x, &y)`; `.add_series` / `.add_series_xy`, `.mode(AreaMode::{Overlay,Stacked,Percent})`, `.curve(Curve)`, `.y0`, `.stroke_width`, `.opacity`, common methods | `Area` curve generation, stack bounds, domain math, SVG scene | GPUI paths / Vello scene, axis/grid/text renderers |
| Histogram (express) | `histogram(&values)`; `.label`, `.color`, `.threshold_method(Sturges/Scott/FreedmanDiaconis)`, `.bins`, `.bin_edges`, `.histnorm(Count/Probability/Density/Cumulative)`, `.barmode(Overlay/Stacked)`, `.stacked`, `.add_series`, common express style (`opacity`, `show_grid`, `show_legend`, `size`, SVG) | `d3rs::array::BinGenerator` binning, normalisation, domain layout, `DrawPrimitive` list, SVG | GPUI/Vello element assembly and theme |
| Heatmap | `heatmap(&z, width, height)`; `.x`, `.y`, `.x_scale` / `.y_scale`, `.color_scale(ColorScale)`, `.show_colorbar`, `.x_range` / `.y_range`, `.opacity`, `.chart_size` / `.size` / `.fill` / `.min_size`, `.with_shared_z`, common methods | extent/domain, colour range, colour scale mapping, contour/grid preparation | `d3rs` filled contour renderer (gpu2d/Vello), axis/grid/text, `DesignSystem` |
| Contour / isoline | `contour(&z, w, h)`; `.thresholds`, `.color_scale`, `.show_colorbar`, `.contour_upsample_factor`; `isoline(&z, w, h)`; `.levels`, `.color`, `.stroke_width` | marching-squares contour bands (vendored in `lace-viz::d3::contour`), thresholds | gpu2d/Vello contour renderers |
| Pie / donut | `pie(values)` / `donut(values)`; `.labels`, `.colors`, `.hole`, `.pad_angle`, `.corner_radius`, `.sort`, `.show_legend`, `.show_callouts`, `.legend_position` | arc/slice geometry and callouts | GPUI/Vello arc renderers |
| Box plot | `boxplot(&x, &y)`; `.box_color` / `.median_color` / `.whisker_color` / `.outlier_color`, `.box_opacity`, `.box_width`, `.stroke_width`, `.outlier_radius`, `.bins`, `.orientation`, `.show_outliers`, `.computed_domains_and_boxes` | `box_stats` quartiles/IQR/whiskers/outliers and domain math | GPUI/Vello box/whisker paths, axes |
| Treemap | `treemap(&root)`, `TreemapNode`; `.tiling_method(Squarify/…)` | squarify/binary tiling layout | GPUI/Vello rects and labels |
| `mesh_plot` / `surface3d` | `mesh_plot(mesh)` (fields, views, scalar fill, wireframe, picking); `surface3d(...)` (`gpu-3d` feature) | CPU reference reductions/sampling (small) | GPU-first: `d3rs::mesh`, `gpu3d`, `vello2d`, `wgpu` compute; `Surface3DElement` |
| Extra `express` | `violin`, `ridgeline`, `density_contour`, `hexbin`, `voronoi`, `sankey`, `chord`, `network`, `sunburst`, `icicle`, `pack`, `tree` / `dendrogram`, `polar` / `radar`, `choropleth`, `scatter_geo`, `line3d`, `scatter3d`, `surface_isometric`, `facet_grid` | shared KDE/bin/projection/layout helpers | GPUI/Vello/GPU renderers |

Support modules: `color_scale` (16 named `ColorScale` variants plus
`custom`), `color_range` (`Auto` / `Fixed` / `Symmetric`), `colorbar`
(tick/layout/gradient math + GPUI/Vello rendering), `annotations`,
`accessibility`, `chart_capabilities`, `visual_regression`, `static_export`
(CPU SVG), `decimation`, and `interaction` (`ChartInteraction` persists
zoom/brush/pan/hover domain state, wheel config, keyboard helpers, and has a
GPUI renderer for brush/crosshair/tooltip overlays). Standard chart builders
have no built-in hover tooltips; tooltips come from the optional
`interaction::ChartInteraction` builder (`.with_tooltip(true)`,
`.with_hover_points(&[(x, y)])`, nearest-point snapping), which the host app
must wire to mouse and keyboard events. Chart `.build()` methods
return `Result<impl IntoElement, ChartError>`; data can be replaced through
`Arc` `replace_primary_data_shared` / `prepare_primary_data` caches.

**What was ported**

- `lace-viz::px` (pure, no GPUI): `ColorScale`/`ColorRange`/`Rgb` (same palette
  names and endpoints, mapped to a local 8-bit colour), `ChartError`,
  `ScaleType::{Linear, Log}` on the vendored `d3::scale` linear/log/band
  scales, shared `PixelScale` + `FrameLayout` (`layout_frame`) for title, axis
  labels, ticks, legend, colorbar and tooltip placement, and builders/models/
  layouts with unit tests for `line`, `scatter`, `bar`, `area`, `histogram`,
  `heatmap`, `boxplot`, `pie`/`donut`, `contour`, `isoline`, `treemap`,
  `mesh_plot`, `surface3d` and `facet` layout. Histogram binning uses local
  Sturges/Scott/Freedman-Diaconis and Count/Probability/Density/Cumulative
  rules; heatmap cells reuse the vendored contour grid conventions and map
  through `ColorScale`; bar uses `d3::scale::BandScale`; box plots compute
  quartiles/IQR/whiskers/outliers; contour and isoline call the vendored
  `d3::contour::ContourGenerator` directly; treemap ports the five upstream
  tiling algorithms; mesh/surface builders produce `scene3d::Scene` plus
  `scene3d::Camera` (and validate via `Scene::prepare`/`Camera::validate`);
  each 2D layout exposes pure `tooltip_at` hit-testing. Follow-up modules add
  `annotations` (text, vline/hline, bands, arrows resolved to pixels),
  `interaction` (`ChartInteraction` with pan/zoom/history/brush/hover/keyboard
  and nearest-point lookup), scatter `.sizes`/`.size_range` mapping, and
  box/pie/contour/isoline/treemap/facet/mesh/surface GPUI models.
- `lace-viz-gpui::px`: `BuildChart::build(cx)` resolves a builder into a
  `ChartView` entity; `ChartView` paints with `gpui_kit` paths (area fills,
  contour/treemap polygons, axes, grids), quads (bars, histogram bars,
  scatter markers, box plots, heatmap cells, colorbar, legend, rounded
  tooltips, brush overlay) and shaped text (title, labels, ticks, legend,
  colorbar, callouts, tooltip). Colours come from `PxStyle::from_theme` (the
  active gpui-kit theme's chart/grid/border/popover tokens); an explicit
  `.color(0xRRGGBB)` overrides the series palette. Grid charts share
  `ChartView`'s `ChartInteraction` (drag pan, wheel zoom, brush mode,
  double-click reset, keyboard + - arrows/0 reset, crosshair, hover
  tooltips); annotations render on every gridded 2D layout. Scatter supports
  point colours, point sizes and a colorbar; heatmap and contour/isoline
  support colorbars, log axes, annotations and tooltips; pie supports labels,
  callouts and legend; treemap supports labels and tooltips; facet grids
  layout and paint child models with per-cell hover. Mesh and surface charts
  embed the existing `SceneView` (CPU/wgpu/shared-texture presenters) with
  drag orbit, wheel dolly and a title strip.
- **Line follow-up:** `LinePlot` gained log x/y axes (via `PixelScale`),
  custom series stroke widths, point markers, crosshair + nearest-point
  tooltip, configurable interactivity/tooltip/crosshair flags, and uses the
  shared `ChartInteraction` state internally for pan/zoom; `ChartView` paints
  the line title strip and legend from the model's series labels/colours.
- **Express distributions & polar (2026-12-17):** `violin` and `ridgeline`
  (shared 1D Gaussian KDE helpers using the vendored `d3::contour` kernel,
  Silverman bandwidth, quartile boxes, deterministic jittered points, overlap
  layout) and `polar`/`radar` (angular/radial projection, rings, spokes, axis
  labels, multi-series, filled/closed/point options) with unit tests, GPUI
  painting, hover tooltips and workbench cards. Violin and ridgeline join the
  shared pan/zoom interaction via their domains; polar/radar are static with
  point tooltips.
- **Express spatial 2D (2026-12-17):** vendored `d3::hexbin` (upstream D3
  hexbin algorithm and checked API, 11 unit tests); `hexbin` builder/layout
  supports radius, count/sum/mean aggregation, weights, Viridis-style colour
  scale, colorbar, hover hit-testing and shared pan/zoom. `density_contour`
  reuses the vendored `d3::contour::DensityEstimator` and
  `ContourGenerator`, with filled bands or stroked levels, optional points,
  colorbar, tooltips and pan/zoom. Both have GPUI painting, workbench cards
  and golden images.
- **Express hierarchy (2026-12-17):** vendored `d3::hierarchy` (upstream
  `HierarchyNode`, `stratify`, `TreeLayout`, `ClusterLayout`,
  `PartitionLayout`, `PackLayout`, `TreemapLayout` with 23 unit tests);
  `HierarchyInputNode` shared with `TreemapNode` conversion and
  `from_stratify`; `sunburst` (radial partition arcs, hole, pad angle,
  labels, hover), `icicle` (horizontal/vertical partition cells, padding,
  labels, hover), `pack` (front-chain circle packing, labels, hover) and
  `tree`/`dendrogram` (tidy/cluster layouts, left-right/top-down/radial
  orientations, sampled link curves, node badges and labels, hover). All
  paint through `ChartView` with static interaction and golden images.
- **Express Voronoi/Delaunay (2026-12-17):** local `d3::delaunay` wrapper
  over the crates.io `delaunator` triangulator (edge extraction, validated
  finite-input/bounds errors, clipped half-plane Voronoi cells for every seed,
  3 unit tests); `voronoi` builder/layout supports clipped cell polygons
  inside the current viewport, optional per-seed `.values()` with continuous
  colour scale and colorbar, categorical cell palette, optional dual Delaunay
  edges, seed markers, cell/seed hover tooltips and shared pan/zoom. Includes
  GPUI painting, workbench card and golden image.
- **Express flow & relational (2026-12-17):** vendored `d3::sankey`
  (checked node/link layout, 10 unit tests), `d3::force` +
  `d3::quadtree` (Barnes-Hut many-body, link, collide, centering forces and
  spatial index with 50+ tests; deterministic phyllotaxis initialization, no
  RNG) and `d3::chord` (symmetric/directed/transposed chord layout with 5
  unit tests). The chord ribbon generator was reduced to a pure sampled-polygon
  `ribbon_polygon` helper so it no longer depends on upstream's SVG shape path
  or scratch buffers. Builders/layouts: `sankey` (alignments, node width and
  padding, relaxation iterations, sampled cubic ribbons, source/target/palette/
  fixed link colours, node/link hover, static interaction), `chord` (group arcs
  with radial labels, sampled translucent ribbons, directed arrowheads,
  transpose, hover) and `network` (force layout or explicit positions, node
  groups with legend, sizes, edge weights, optional labels, node/edge hover,
  static interaction). All have GPUI painting, workbench cards and golden
  images.
- **Express 3D line/scatter (2026-12-17):** `line3d` and `scatter3d` builders
  validate `(x, y, z)` series, optional extra series, scalar `.color_values()`
  with colour scale, `.point_sizes()`, `.point_radius()`, `.stroke_width()`,
  `.show_points()`, `.show_colorbar()`, view angles, background and camera
  overrides. Because Lace already has `scene3d`/`SceneView`, the pure builder
  converts the data into `Scene` actors: six-sided tube meshes for line
  segments (so stroke width is visible and orbits in CPU/wgpu renderers) and
  octahedron marker meshes sized from point radius/sizes, with per-point
  scalar fields for continuous colouring. `Plot3DModel`/`Plot3DLayout`
  validate camera and scene preparation; GPUI reuses `SceneView` for
  drag-orbit and Ctrl+wheel/pinch dolly. Workbench cards and CPU-raster golden
  images were added. Like the existing mesh/surface `SceneView` cards, the 3D
  charts use orbit/dolly rather than 2D hover tooltips.
- Workbench: the **Charts** pane now shows 30 cards — line, log line with
  legend/points, scatter with size+colour mapping and annotation, bar, area,
  histogram, heatmap, box, donut, contour, isoline, treemap, mesh torus,
  3D surface, 2x2 facet grid, violin, ridgeline, radar, hexbin, density
  contour, sunburst, icicle, pack, dendrogram, voronoi, sankey, chord,
  network, line3d and scatter3d — all built with the new API and with
  interaction hints in their titles.

**Not ported / skipped.** `choropleth`/`scatter_geo` were skipped because they
need geo/TopoJSON projection helpers that were not vendored (not trivial), and
`surface_isometric` is intentionally covered by the existing `surface3d`
SceneView path. Upstream `mesh_plot` GPU picking/field reduction/contour
export, pie rounded-corner geometry, SVG/static export,
accessibility/capability/visual-regression manifests, bar error bars,
secondary Y axes, tick formatters and non-linear (Natural) curves are left
out. `Curve::{Linear, StepAfter}` is the only curve set ported. Line charts
keep their native `LinePlot` viewport decimation; facet cells paint 2D child
models statically (their hover tooltips work, but they do not receive
per-cell pan/zoom).

Verified on Windows with Rust 1.100 (`rustc 1.100.1`):

| Command | Result |
|---|---|
| `cargo build --workspace --features gpui-fast --examples` | Passed |
| `cargo test --workspace --features "gpui-fast,shared-texture"` | Passed: 747 passed, 12 ignored, 0 failed |
| `cargo check -p lace-viz-gpui --no-default-features --features gpui-pre` | Passed |
| `cargo clippy --workspace --all-targets --features "gpui-fast,shared-texture"` | Passed, 0 warnings |
| `cargo run --features gpui-fast --example lace_workbench` (~20 s) | Opened, no panic, closed normally |

Still open: workbench-level screenshots; SVG export and accessibility
summaries for the new kinds; optional per-cell interaction in facet grids; and
the skipped geo/`surface_isometric` `express` families.

## 5. Licensing

Upstream is ISC, `Copyright 2025-2025 Pierre F. Aubert`. Lace is Apache-2.0.
ISC requires the copyright notice and permission notice to appear in all
copies. Add a `NOTICE` entry (or `NOTICE.md`) naming the source repository,
pin `a2831b8cab29059415798b297578ebef9463d5df`, crates `gpui-mesh`,
`gpui-scene3d`, `gpui-d3rs`, `gpui-px`, and keep the ISC header in copied files.
No AUTHORS file was present in the checkout; the LICENSE carries the notice.

Done: `crates/lace-viz/NOTICE.md` holds the full ISC notice, the pin, the
vendored-crate list and every adjustment made to the copied files; the root
`NOTICE` carries a short entry pointing at it. Every copied file under
`crates/lace-viz/src/` and `crates/lace-viz/tests/` keeps the upstream `Copyright 2025-2025 Pierre F.
Aubert` / `SPDX-License-Identifier: ISC` header with the upstream path.

## 6. Do not do

- Do not path-depend on `upstream/gpui-toolkit/crates/*`: different GPUI fork
  (0.2.3 git), missing sibling crates, wgpu 29 / Vello stack, `publish = false`.
- Do not depend on crates.io `gpui-d3rs 0.5.10` / `gpui-px 0.5.10`: older than
  the checkout (0.11.8), and they target `gpui 0.2` / `wgpu 25`.
- Do not copy `gpui-px` widgets or `gpui-d3rs` `gpu*`/`vello*`/`render2d`
  layers into Lace as-is.
- Do not assume `gpui-scene3d`'s `gpu`/`gpui-gpu` code compiles untouched
  against gpui-fast/wgpu 31.
