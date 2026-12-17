# lace-viz — third-party notice

`lace-viz` vendors selected CPU code from **gpui-toolkit**.

| | |
|---|---|
| Source | https://github.com/pierreaubert/gpui-toolkit |
| Pinned commit | `a2831b8cab29059415798b297578ebef9463d5df` ("fix: all tests green") |
| Upstream version | workspace `0.11.8` |
| Upstream crates vendored | `gpui-mesh`, `gpui-scene3d`, `gpui-d3rs`, `gpui-px`, `gpui-profiler` |
| Upstream licence | ISC, `Copyright 2025-2025 Pierre F. Aubert` |
| Downloaded | 2026-12-16 |

Upstream is ISC; Lace is Apache-2.0. ISC requires the copyright notice and the
permission notice to appear in all copies, so every file copied from upstream
keeps the upstream header (`Copyright 2025-2025 Pierre F. Aubert`,
`SPDX-License-Identifier: ISC`, the full permission text, and the upstream file
it came from). The vendored files are:

```text
crates/lace-viz/src/mesh/            <- crates/gpui-mesh/src/        (lib.rs, chunk.rs,
                                                                       composite.rs, dataset.rs,
                                                                       decomposition.rs, field.rs,
                                                                       grid.rs,
                                                                       structured_boundary.rs,
                                                                       time_series.rs)
crates/lace-viz/src/scene3d/         <- crates/gpui-scene3d/src/     (every module except
                                                                       element.rs, gpu_element.rs;
                                                                       gpu.rs is a port of
                                                                       gpu_render.rs to wgpu 31)
crates/lace-viz/src/d3/array.rs      <- crates/gpui-d3rs/src/array/ticks.rs
crates/lace-viz/src/d3/scale/        <- crates/gpui-d3rs/src/scale/  (linear, log, ordinal,
                                                                       ticks and Scale trait)
crates/lace-viz/src/d3/time/         <- crates/gpui-d3rs/src/time/
crates/lace-viz/src/d3/contour/      <- crates/gpui-d3rs/src/contour/
crates/lace-viz/src/d3/hexbin.rs     <- crates/gpui-d3rs/src/hexbin/mod.rs
crates/lace-viz/src/d3/delaunay.rs   <- crates/gpui-d3rs/src/delaunay/ (local wrapper over
                                                                       delaunator; see below)
crates/lace-viz/src/d3/hierarchy/    <- crates/gpui-d3rs/src/hierarchy/ (mod.rs, tree.rs,
                                                                         layouts.rs)
crates/lace-viz/src/d3/sankey/       <- crates/gpui-d3rs/src/sankey/mod.rs
crates/lace-viz/src/d3/chord/        <- crates/gpui-d3rs/src/chord/mod.rs
crates/lace-viz/src/d3/force/        <- crates/gpui-d3rs/src/force/mod.rs
crates/lace-viz/src/d3/quadtree/     <- crates/gpui-d3rs/src/quadtree/ (mod.rs, extent.rs,
                                                                         quad_node.rs,
                                                                         quad_point.rs,
                                                                         quad_tree.rs)
crates/lace-viz/src/d3/contour/point.rs
                                    <- crates/gpui-d3rs/src/shape/path/point.rs (Point)
crates/lace-viz/src/d3/decimate/     <- crates/gpui-px/src/lib/decimation.rs and
                                        crates/gpui-d3rs/src/shape/ (LinePoint, ScatterPoint)
crates/lace-viz/src/px/              <- crates/gpui-px/src/ (color_scale.rs,
                                        color_range.rs, error.rs, lib/validate.rs,
                                        lib/misc.rs, lib/types.rs, line/*,
                                        scatter/*, bar/*, area.rs,
                                        heatmap/heatmap_chart.rs,
                                        express/distributions.rs histogram,
                                        boxplot/{box_stats.rs,misc.rs,types.rs},
                                        pie.rs, contour/contour_chart.rs,
                                        isoline/isoline_chart.rs, treemap/*,
                                        mesh_plot/*, express/three_d_facets.rs
                                        surface/facet/line3d/scatter3d layout,
                                        express/distributions.rs violin and
                                        ridgeline, express/polar_geo.rs
                                        polar/radar, express/spatial2d.rs
                                        hexbin/density_contour,
                                        express/hierarchy.rs,
                                        express/flow.rs sankey/chord/network,
                                        express/common.rs palette helpers,
                                        lib/annotations.rs, and
                                        interaction/{chart_interaction.rs,
                                        types.rs,wheel_config.rs})
crates/lace-viz/tests/               <- crates/gpui-mesh/tests/ and
                                        crates/gpui-scene3d/tests/   (CPU tests and the
                                                                      wgpu-feature renderer tests)
crates/lace-viz/tests/support/        <- crates/gpui-profiler/src/   (alloc_count.rs
                                                                       and global.rs subset)
```

`tests/support/alloc_probe.rs` is a reduced copy of `gpui-profiler`, the
ISC-licensed allocation profiler upstream uses to assert its allocation
contracts. Only `AllocSnapshot`, `AllocationBudget` and `AllocProbe` travel
here; upstream's labelled-sample export (`LabeledAllocSample`,
`samples_to_csv`, `samples_to_chrome_trace`) and `ThreadAllocProbe` were left
out, and the `global-allocator` feature is always on, because a test-support
module has no zero-overhead mode to preserve. It installs a counting global
allocator from the crates.io `stats_alloc` crate (MIT OR Apache-2.0), a
test-only dev-dependency; the published library installs no allocator.

## Verbatim ISC licence text

```text
Copyright 2025-2025 Pierre F. Aubert

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.
```

## Changes made to the copied files

The copies include the following local adjustments.

- module paths rewritten from upstream's crate root (`crate::scene`,
  `crate::mesh`, …) to the vendored modules (`crate::scene3d::scene`,
  `crate::mesh`, …), and `gpui_mesh::` to `crate::mesh::`;
- the GPUI element modules (`element.rs`, `gpu_element.rs`) were not copied,
  because they need GPUI 0.2's `CustomDraw`/`gpui_wgpu`;
- `scene3d/gpu.rs` is a port of upstream's `gpu_render.rs` from wgpu 29 to
  wgpu 31, behind this crate's `wgpu` feature. It keeps the offscreen render
  path: standalone device creation or adopting a shared device, scene upload
  (surfaces, scalar LUTs, wireframe overlay, line/point primitives, clip
  planes), frustum culling, precision checks and RGBA/BGRA readback. Dropped
  from upstream: the budgeted incremental `sync`/paging machinery, `GpuStats`
  counters and the caller-owned-attachment variant, none of which an offscreen
  presenter needs. `build_with_adapter`, `from_shared_device` and
  `adapter_info` are local additions so a presenter can report the adapter;
  the straight-alpha unpremultiply uses `checked_div` to satisfy Clippy;
- GPU-preparation helpers that no CPU caller uses are gated behind this
  crate's `wgpu` feature;
- upstream's two wgpu-renderer integration tests (`camera_precision.rs`,
  `gpu_upload_limits.rs`) are vendored under this crate's `wgpu` feature
  instead of upstream's `gpu` feature, with the same ISC header and rewritten
  imports;
- `crate::scene3d::Actor::effective_color`, `SceneRevision` and its
  `matches`/`new` methods are compiled unconditionally (upstream gated them on
  its `gpui`/`gpu` features) because the CPU preparation cache and Lace's
  `SceneView` presenter key need them;
- two broken intra-doc links in upstream doc comments were repaired
  (`scene3d/camera.rs`, `scene3d/movie.rs`), and the two
  `volume::VolumeRenderer` entry points that trip `clippy::too_many_arguments`
  carry an `allow` with a reason to preserve their upstream arity;
- the D3 modules and doctests use Lace's module paths. Contour and decimation
  reuse the upstream CPU point structs without importing shape renderers.
  The private contour-band helper takes its grid indices as a pair;
- the `px` modules port the pure half of gpui-px's chart builders
  (`line`, `scatter`, `bar`, `area`, `histogram`, `heatmap`) and layout
  helpers. Upstream's `d3rs::color::D3Color` palettes are kept as hex tables
  mapped onto the local `px::Rgb` type; `ChartError` carries only the
  validation variants those builders need; domains and ticks reuse the
  vendored `d3::scale` linear/log/band scales; histogram binning is a local
  implementation of the upstream Sturges/Scott/Freedman-Diaconis rules
  because `d3rs::array::BinGenerator` is not in the vendored `d3::array`
  subset; the pure layout modules return `FrameLayout`/per-chart layouts with
  local pixel geometry and tooltip hit-testing in place of GPUI elements,
  Vello/gpu2d renderers and `DesignSystem` themes. The GPUI painting lives in
  `crates/lace-viz-gpui/src/px/` and uses `gpui_kit` paths, quads and shaped
  text; line charts delegate to the existing streaming `LinePlot`;
- the follow-up `px` modules add box plots, pie/donut arcs, filled contours
  and isolines (reusing the vendored `d3::contour` marching-squares output
  directly), treemaps (the five upstream tiling algorithms, ported into one
  module), annotations (resolved to local pixel geometry), the interaction
  state machine (pan/zoom/history/brush/hover/keyboard and nearest-point
  lookup, reimplemented on the local `PixelScale` instead of `d3rs::zoom`/
  `d3rs::brush`), facet-grid layout, and 3D builders (`mesh_plot` over
  `DataSet` and `surface3d` over a height grid) that produce `scene3d::Scene`
  plus `scene3d::Camera` for the existing `SceneView` presenters rather than
  a separate renderer. Pie rounded corners and upstream's SVG/accessibility
  exporters are not ported; upstream `express` families that need unvendored
  geo helpers were left out. Partition layout weights are computed
  locally with a prefix sweep instead of upstream's `d3rs::array` bisector, and
  the private recursive partition helper takes its rectangle as a tuple to
  satisfy Clippy's argument count lint;
- the Voronoi helper in `d3/delaunay.rs` keeps upstream's checked
  `try_new`/`try_voronoi` shape but delegates triangulation to the crates.io
  `delaunator` crate (ISC, same kernel as upstream's `math-delaunay` wrapper)
  and clips each Voronoi cell directly with perpendicular-bisector half-planes,
  so no `math-delaunay`/`util::scratch` dependency is needed;
- the vendored flow modules rewrite `crate::quadtree` to `crate::d3::quadtree`
  and `d3rs::quadtree` doctests to `lace_viz::d3::quadtree`. `d3::chord` drops
  upstream's SVG `RibbonGenerator::generate_path`/`generate` (and its
  `shape::path`/`util::scratch` dependency) in favour of a local
  `ribbon_polygon` that samples the same arcs and center-controlled quadratic
  curves for Lace's polygon painter; its layout and chord tests are unchanged.
  `d3::sankey` and the force/quadtree modules keep their upstream algorithms
  and tests; the many-body `apply_force_kernel` passes its delta and force
  accumulator as pairs to satisfy Clippy's argument count lint. The Sankey and
  chord charts render flow ribbons through local sampled polygons and the
  network chart uses the vendored deterministic phyllotaxis initialization.
  `line3d`/`scatter3d` reuse the `scene3d` actor path instead of upstream's
  CPU screen-space projector: line segments become six-sided tube meshes (so
  `stroke_width` remains visible) and markers become octahedra sized from
  `point_radius`/`point_sizes`, with optional point scalar fields for
  `color_values`; `SceneView` supplies orbit/dolly/presenters.

The copied algorithms retain their upstream behaviour and unit tests. The
scale tests use upstream's test-only `approx` dependency.
