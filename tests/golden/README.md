# Golden images

These PNGs (320×200, fixed dark palette) are the deterministic baselines for
the `px` chart layouts and the CPU 3D rasterizer.

- 2D charts (`line`, `line_log`, `scatter`, `bar`, `area`, `histogram`,
  `heatmap`, `boxplot`, `pie`, `contour`, `isoline`, `treemap`, `facet`) are
  rendered from their pure layouts by the small software rasterizer in
  `crates/lace-viz-gpui/tests/golden.rs`. GPUI cannot paint custom elements
  without a window, so the golden covers layout geometry, domain mapping,
  colours, clipping and annotations; text glyphs are intentionally omitted.
- `mesh_cpu_raster.png` and `surface_cpu_raster.png` come from the
  deterministic CPU path `lace_viz::scene3d::render`.

The test allows a 0.1% pixel tolerance and mean absolute channel difference
≤ 0.75 to absorb harmless rounding changes.

Regenerate after an intentional visual change:

```sh
UPDATE_GOLDEN=1 cargo test -p lace-viz-gpui --test golden
# or on Windows PowerShell:
$env:UPDATE_GOLDEN = "1"; cargo test -p lace-viz-gpui --test golden
```

Then inspect the diff with `git status` / `git diff --stat` before committing.
