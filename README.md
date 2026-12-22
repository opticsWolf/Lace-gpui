# lace-gpui

[![Version](https://img.shields.io/badge/version-0.5.1-blue)](CHANGELOG.md)
[![License](https://img.shields.io/github/license/opticsWolf/Lace-gpui)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.100%2B-orange?logo=rust)](rust-toolchain.toml)
[![Edition](https://img.shields.io/badge/edition-2024-orange)](Cargo.toml)
[![gpui-kit](https://img.shields.io/badge/gpui--kit-1.0-8a2be2)](https://crates.io/crates/gpui-kit)

Lace-gpui ports the **Lace** desktop look to
[gpui-kit](https://crates.io/crates/gpui-kit) 1.0 (GPUI, formerly
`gpui-component`) and adds a visualization stack and theme editor around it.

[Lace](https://github.com/opticsWolf/Lace) (Apache-2.0, © opticsWolf) is a
PySide6 docking framework. Its theme engine derives a complete dock palette
from three to five seed colours in OKLCH (OKLab in polar form), then lifts any
token that misses a WCAG contrast or surface-separation floor. Lace-gpui ports:

- the **OKLCH engine** — 37 curated themes, the contrast rulebook, a
  zero-dependency colour core, theme JSON import/export and bounded role
  overrides;
- the **dock look** — rounded panes, configurable gaps, outlines, shadows and
  glows, Lace edge-tab strips and accent stripes, auto-hide sidebars, full-width
  top/bottom bands, persistent floating panes, Lace's drop overlay and restore
  placeholders;
- the **widget styling** — a bridge onto gpui-kit's `Theme`, LaceStyle's flat
  widget layer, glow buttons, an optional modern look and pill tabs;
- a **custom LaceStyle widget library** (`lace-widgets`, including generic
  `agent` widgets for transcripts, prompt composition and decision cards), a
  **Theme Studio** app, and a **visualization stack** (`lace-viz`,
  `lace-viz-gpui`) covering 2D charts, 3D mesh/surface scenes and
  CPU/GPU/shared-texture presenters;
- an **opt-in native Markdown stack** (`lace-markdown`, `lace-markdown-gpui`)
  on Mordant 0.13: shared `SyntaxPalette` theme conversion, streaming GPUI
  viewer/chat surfaces, frontmatter/math/footnotes/GFM rendering, lazy cached
  Mermaid cards, and pure headless export/harness services, while `markdown-rs`
  remains the default backend.

The aim is screenshot parity with PySide Lace on the same theme, while keeping
gpui-kit's widgets and dock behaviour underneath.

```toml
[dependencies]
lace-gpui = { version = "0.5", features = ["gpui-fast"] }
```

See [docs/QUICKREF.md](docs/QUICKREF.md) for API snippets,
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how the pieces fit together,
and [CHANGELOG.md](CHANGELOG.md) for what changed in each release.

## Workspace at a glance

| Member | What it is |
|---|---|
| **`lace-gpui`** (root) | The OKLCH engine and gpui-kit bridge: themes, contrast, Lace dock skin, edge tabs and bands, sidebars, floating panes, layout restore, icons, modern look and widget styling. |
| **`lace-widgets`** (`lace-widgets/`) | LaceStyle re-implemented as custom gpui widgets: buttons, checks/switches, fields, ranges, menus, tabs, containers, status widgets, scroll areas, item views and generic agent widgets (`agent::TranscriptView`, `PromptComposer`, `DecisionCard`), painted from vector glyphs and the installed `LaceStyle`. |
| **`lace-viz`** (`crates/lace-viz/`) | Pure, GPUI-free visualization core: d3 scales/ticks/contours/decimation, mesh model, 3D scene/camera/transfer functions, CPU rasterizer and volume raycasting, movie export, and pure `px` chart builders/layouts/interaction. |
| **`lace-viz-gpui`** (`crates/lace-viz-gpui/`) | GPUI adapters for `lace-viz`: `SceneView` with CPU/offscreen-wgpu/shared-texture presenters, the streaming `LinePlot`, and `ChartView` for every `px` chart kind. |
| **`lace-markdown`** (`crates/lace-markdown/`) | Pure, GPUI-free Markdown theme and headless service crate: canonical `SyntaxPalette` (41 roles), Zed/GPUI `HighlightTheme` JSON bridge, Syntect conversion/import with `ConversionReport`, shared `MarkdownFeatures`/`MediaPolicy`, pure Mermaid SVG rendering, HTML export and outline/lint/chunker harness helpers. |
| **`lace-markdown-gpui`** (`crates/lace-markdown-gpui/`) | GPUI Markdown surface on the opt-in Mordant backend: `MarkdownView`, streaming `ChatMarkdown` with native segments, shared code styling and copy actions, native frontmatter cards and MathML layout, and lazy cached Mermaid diagram cards. |
| **`lace-theme-studio`** (`theme-studio/`) | A live theme editor app: `ThemeSpec` fields, overridable colour roles, LaceStyle geometry, the app profile (modern look, pill tabs and radius, dock geometry and sidebar focus), a widget Gallery and a live dock preview. |

## Quick start

```rust
// No GUI needed: the colour core, engine, contrast rulebook and themes have
// zero dependencies.
let tokens = lace_gpui::build(lace_gpui::themes::by_name("dracula").unwrap());
assert!(!tokens.is_light);

// After gpui_kit::init(cx), paint a running gpui-kit app:
lace_gpui::skin::apply("midnight", cx);       // palette + dock styles
lace_gpui::skin::apply_base("midnight", cx);  // + LaceStyle's flat controls
let next = lace_gpui::skin::apply_next("midnight", cx); // cycle all 37 themes live

// With the optional custom widget library:
lace_widgets::install_preset("midnight", cx);
```

Every `skin::apply*` call:

1. resolves the `ThemeSpec` (applying the optional modern look and any role
   overrides);
2. writes gpui-kit's `Theme` / `ThemeColor`, including radii, scrollbar mode
   and light/dark mode, and maps stock scrollbar geometry to the slim Lace
   track/thumb;
3. installs the dock globals `TabEdgeStyle`, `SidebarStyle` and
   `DropOverlayStyle`;
4. syncs gpui-base's projection and refreshes every open window.

`skin::set_modern_look`, `skin::set_pill_tabs`, `skin::set_pill_radius` and
`skin::set_shadow_scale` change the running look without restarting, and carry
across later theme changes.

## Features and GPUI backends

The workspace uses `edition = "2024"` and needs **Rust 1.100 or newer**
(`rust-toolchain.toml` pins 1.100, and all crates declare `rust-version =
"1.100"`). The colour core, engine, contrast pass and themes have no
dependencies; GPUI code is behind features.

### Root crate (`lace-gpui`)

| Feature | Effect |
|---|---|
| *(default)* | Zero-dependency colour engine, themes and token extraction only. |
| `gpui-kit` | Enables the backend-neutral bridge modules (skin, base style, geometry, sidebars, floating, JSON, overrides, placeholders, icons, restore, edge bands, etc.). Needs one backend feature; enabling it alone is a compile error. |
| `gpui-fast` | Recommended backend: [GPUI Fast](https://github.com/longbridge/gpui-fast), plus `viz` and the visualization adapters. |
| `gpui-pre` | The upstream gpui 0.3 backend, plus `viz`. |
| `viz` | `lace-viz` and `lace-viz-gpui` (enabled by either backend feature because the workbench uses them). |
| `wgpu` | Enables the offscreen `wgpu` 31 presenter (`lace-viz-gpui/wgpu`). The CPU rasterizer remains the default fallback. |
| `shared-texture` | Windows + `gpui-fast` zero-copy D3D11/D3D12 texture presentation through patched `gpui-fast-d3d11`; implies `wgpu`, falls back to wgpu readback and then CPU. |
| `mordant` | Opt-in Mordant backend for `TextView`/`MarkdownView`/chat surfaces and the derived syntax theme (`src/syntax.rs`). Default remains `markdown-rs` (`MarkdownBackend::Native`); does not make Mordant the default and requires `gpui-kit` plus a GPUI backend (`gpui-fast` or `gpui-pre`). |
| `mordant-syntect` | `mordant` plus gpui-component's Syntect fallback highlighter and pure Syntect theme conversion/import (`lace-markdown/syntect`). When `mordant-tree-sitter` is also enabled, Tree-sitter wins. |
| `mordant-tree-sitter` | `mordant` plus gpui-component's preferred Tree-sitter highlighter with the explicit core language set (`rust`, `json`, `toml`, `yaml`, `markdown`, `markdown_inline`, `bash`, `python`, `javascript`, `typescript`, `tsx`, `diff`, `html`, `css`); no all-grammars feature. When both this and `mordant-syntect` are enabled, Tree-sitter wins. |
| `mordant-diagram` | `mordant` plus lazy, cached Mermaid SVG cards for closed `mermaid` fences (Diagram/Source toggle, copy, error fallback). Mermaid remains an ordinary `CodeBlock` in the parse/live path; no diagram parser extension is registered. Optional resvg/raster fallback (`mordant-diagram-raster`) is not implemented. |
| `mordant-export` | Pure headless HTML export through `lace-markdown` (`render_html`, options, raw HTML policy, shared `MediaPolicy`, CJK line-break strategies, palette-derived highlight/diagram themes). Does not require GPUI or a backend. |
| `mordant-harness` | Pure headless outline/lint/fix/chunker helpers through `lace-markdown`. Does not require GPUI or a backend. |

### Visualization crates

- **`lace-viz`** has no GPUI or default `wgpu` dependency, so it builds on every
  backend and on wasm. Optional features: `png` (frame PNG encoding), `mp4`
  (H.264 movie export through a host `ffmpeg`), and `wgpu` (the vendored
  offscreen `scene3d::gpu` renderer ported to wgpu 31 plus GPU preparation
  helpers).
- **`lace-viz-gpui`** defaults to `gpui-fast`; `gpui-pre` selects gpui 0.3.
  `wgpu` adds `WgpuPresenter`; `shared-texture` (Windows + `gpui-fast`) adds
  `SharedTexturePresenter`. Both crates are optional at the root and arrive
  through `viz`.
- **`lace-widgets`** defaults to `gpui-fast`; build it with
  `default-features = false, features = ["gpui-pre"]` for gpui 0.3. Its
  opt-in `markdown` feature renders `agent::TranscriptView` message bodies on
  `lace-markdown-gpui`'s `ChatMarkdown` (enabling `lace-gpui/mordant`); without
  it the transcript uses plain text with CommonMark-style fenced code blocks.

On Windows, GPUI Fast overflows the default 1 MB main-thread stack in debug
builds. This workspace links its examples and tests with an 8 MB stack
(`.cargo/config.toml`); applications should do the same, for example
`-C link-arg=/STACK:8388608` under MSVC.

GPUI Fast 0.1.23 on Windows stops redrawing after its first frame
([longbridge/gpui-fast#268](https://github.com/longbridge/gpui-fast/pull/268));
the workspace patches it from `patches/gpui-fast-windows`. Another patch under
`patches/` pins the `gpui-fast` 0.1.23 paint-cost fixes for rounded
backgrounds, layers and rounded-clip compiles (dot appearance is unchanged);
further patches adapt `gpui-fast-d3d11` for shared-texture transport and
`gpui-base` for Lace's scrollbar geometry and opt-in Mordant seam. A `[patch]`
only applies in the workspace that declares it; see
[patches/README.md](patches/README.md) if an application needs the same patch.

## Markdown (Mordant integration)

New in 0.5.0: the Markdown integration is opt-in and split across two crates:

- **`lace-markdown`** (`crates/lace-markdown/`) is pure and GPUI-free: the
  canonical `SyntaxPalette`, Zed/GPUI `HighlightTheme` JSON bridge, Syntect
  conversion/import with `ConversionReport`, shared options and `MediaPolicy`,
  pure Mermaid SVG rendering, headless HTML export and the outline/lint/chunker
  harness.
- **`lace-markdown-gpui`** (`crates/lace-markdown-gpui/`) is the GPUI surface:
  `MarkdownView`, streaming `ChatMarkdown` with native chat segments, shared
  inline/fenced code styling and copy actions, native frontmatter cards and
  MathML layout, and lazy cached Mermaid diagram cards.

Enable `mordant` (plus `mordant-tree-sitter` or `mordant-syntect`, and
optionally `mordant-diagram`) on a GPUI build, or `mordant-export` /
`mordant-harness` for headless-only builds without a GPUI backend:

```toml
[dependencies]
lace-gpui = { version = "0.5", features = [
    "gpui-fast", "mordant", "mordant-tree-sitter", "mordant-diagram",
] }
```

The default Markdown backend remains GPUI's existing `markdown-rs`
(`MarkdownBackend::Native`), and existing Markdown/HTML behavior is unchanged
unless `mordant` (or an explicit `MarkdownBackend::Mordant`) is selected. The
first iteration supports core CommonMark, GFM tables/task lists/strikethrough,
footnotes, YAML frontmatter and math. Raw HTML is literal by default and is
never executed; links and images are filtered by the shared `MediaPolicy`
allowlist (the same policy drives GPUI views and HTML export, with single-pass
escape/entity decoding shared by both; GPUI callbacks are not invoked for
blocked inputs and structured returned resources are policy-validated). GFM
bare-URL linkification is opt-in; deferred extensions (definition lists,
fenced divs, alerts, sub/superscript, emoji, link attributes and extra
tree-sitter languages) are not compiled or enabled. Frontmatter delimiters
follow LF/CRLF lines only, and streaming handles leading indentation, partial
raw HTML and list-boundary merges without losing blocks. Export math and
palette-derived theme registration are bounded (`MAX_REGISTERED_EXPORT_THEMES`
= 32 distinct palettes, then a deterministic registration error; themes are
registered directly through Mordant 0.13 and already registered entries remain
in its process-global registry). Mordant 0.13's `render_mermaid_svg` provides
standalone themed SVG for pure and export Mermaid rendering.

`src/syntax.rs` derives a contrast-checked `SyntaxPalette` from all 37 curated
Lace themes, and `skin::publish` installs the resulting `HighlightTheme` before
`Theme::sync_base` so highlighting follows theme switches. Tree-sitter is the
preferred interactive highlighter and Syntect is the fallback; when both
`mordant-tree-sitter` and `mordant-syntect` are enabled, Tree-sitter wins.
Imported Zed/GPUI, VSCode JSONC and `.tmTheme` palettes convert through
`lace-markdown` with `ConversionReport` warnings; they are
session-only/in-memory for now, as persistent syntax-override storage is
deferred.

Mermaid fences stay ordinary `CodeBlock`s in the parse/live path (no diagram
parser extension is registered). With `mordant-diagram`, closed fences render
lazily on a background executor as cached SVG cards with Diagram/Source,
copy and error fallback, while open/streaming/invalid blocks stay source. The
optional resvg/raster fallback is not implemented. See
[docs/QUICKREF.md](docs/QUICKREF.md#markdown-mordant-integration) for API
snippets and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#markdown-stack-mordant-integration)
for the data and theme flow.

## The Lace look

### Palette, contrast and themes

`color` holds pure OKLab/OKLCH math, gamut mapping, WCAG contrast and mixing.
`engine` turns a `ThemeSpec` (seeds plus chassis geometry and state settings)
into about 80 colour tokens; `contrast::enforce` then applies Lace 0.9.7's
fixed-order rulebook — touch targets, surface separation, then text contrast —
and bounds explicit seed colours to `EXPLICIT_MAX_DE`. `themes` ships 37
presets in Lace's five menu groups.

`theme_json` reads and writes both Lace's seed/spec JSON and gpui-kit's
`ThemeConfig` / `ThemeSet` form, returning errors as values. `overrides`
accepts a sparse map of gpui-kit role names on top of a theme, checks each
against the resolved palette, corrects within `EXPLICIT_MAX_DE` and reports
what moved; roles Lace composes from other tokens are listed in
`overrides::UNSUPPORTED`.

`skin::apply_theme_json` and `skin::apply_overrides` apply those files/maps
through the normal theme path. All 37 presets can be exported with
`skin::theme_set_json()`.

### Dock chrome and styling

- **`geometry`** — `GeometryDockSkin` implements gpui-kit's dock renderer
  seams. `DockGeometryStyle` configures inter-dock gaps and outer inset, pane
  and group radii, themed or explicit outlines, shadows/glows and
  `SplitterStyle` (thickness, length, caps, colours, grow animation).
  Per-panel `PanelEffect` overrides are available too; the default reproduces
  the stock gpui-kit look.
- **`edge_tabs`** — `EdgeTabBar` draws Lace's outlined tab strip when the theme
  asks for it: edge outlines, active accent stripe (`TabIndicator::Top` or
  `Bottom`), title rule, unfocused dimming, `below_title` frames, overflow
  arrows, close/pin buttons, zoom and panel tools. It keeps the stock dock's
  select/close/reorder/drag/merge behaviour.
- **`sidebar`** — `Sidebars` wraps a `DockArea` with left, right and bottom
  rails. Hovering a tab peeks its panel; clicking opens it until Escape, a
  click elsewhere or another click on the tab. The title-bar pin button unpins
  back into the originating group, and dragging a rail tab docks it. Focus
  modes are `SidebarFocus::{TakeAndRestore, TakeOnly, NoTransfer}`. The same
  wrapper owns full-width **top and bottom edge bands** (`edge_bands`) with
  saved heights and panel content, plus restore/adopt support.
- **`floating`** — `FloatingPane` is the live drag preview at 88% opacity;
  `drop_overlay` draws Lace's translucent region and five-target cross with the
  hovered target lit. `FloatingLayer` keeps panes genuinely floating outside
  the dock, with saved/restored positions and missing-panel entries kept.
- **`dock_icons` / `icons`** — the embedded tabler dock icon set and an icon
  provider registry with named SVG sets and fallback lookup.
- **`restore` / `placeholder`** — helpers for restoring a dock layout across
  runs: `restore::track` remembers how to remove panels rebuilt by a panel
  registry, `DockSpot` records where a panel came from, and `MissingPanel` /
  `missing_panel_view` draw a theme-styled stand-in for a panel this build
  cannot construct while preserving its saved entry.
- **`base_style` / `button`** — `BaseStyle` adds LaceStyle's flat outlines,
  state steps, focus treatment, scrollbar/slider mixes and shallow depth to
  stock gpui-kit widgets (`skin::apply_base` / `WidgetStyle::LaceBase`).
  `GlowButton` adds theme-driven hover and press halos to any stock button with
  one call.
- **Modern look and pill tabs** — `modern` + `skin::set_modern_look(true)`
  optionally shifts a theme toward a more vibrant palette, stronger text and
  borders, raised control fills and soft elevation shadows. Pill tabs are
  independent: `skin::set_pill_tabs(true)` draws dock tabs, sidebar rail
  buttons and `lace-widgets` tabs as separated rounded pills with an optional
  `pill_radius` override. `LaceStyle` exposes global `shadow_strength`,
  `shadow_blur` and `popup_shadow` scales; Theme Studio edits the same
  settings.

### `lace-widgets`

`lace-widgets` re-implements LaceStyle's widget layer as custom gpui widgets
rather than restyling gpui-kit's stock ones:

- `style` — pure `LaceStyle` palette, tokens, rules, tones, modern/pill/shadow
  settings, font scaling (`FONT_SCALE_RANGE = 0.75..=2.0`) and installation
  (`install`, `install_preset`, `with_font_scale`, `with_accent`);
- `glyph` — vector-drawn chevrons, ticks, crosses, arrows and arcs;
- `controls` — push/tool/flat buttons, button rows, checkboxes, radio buttons,
  switches, segmented controls, ratings, line edits, editable combo boxes,
  spin boxes, text editors, sliders, dynamic sliders, dials, progress bars
  and rings, tooltips, group boxes, collapsible sections, tool boxes, tab bars
  and tab widgets, menu bars/menus/items, splitters, scrollbars/scroll areas,
  alerts, tags, badges, avatars, links, breadcrumbs, pagination and steppers;
- `views` — item models and views (`ItemView`, table/tree/list modes, lazy row
  fetching, sorting, filtering, pinned columns, inline delegates) used by the
  workbench and Theme Studio;
- `agent` — generic agent / workbench widgets with no agent or contract
  dependency, driven by host callbacks and events: `TranscriptView` (an
  append-only, tail-following transcript with byte-exact streaming deltas,
  tool-call folding with a 4 KiB preview and deferred 256 KiB chunk fetches
  that render only visible lines; `ChatMarkdown` bodies with the `markdown`
  feature, otherwise plain text with CommonMark-style fenced code blocks via
  `split_fences`), `PromptComposer` (multi-line input with submit modes,
  history, attachment chips, Stop/Escape and `allow_submit_while_running`) and
  `DecisionCard` (pending approvals with a scrollable diff/dry-run preview,
  Allow/Deny/Always callbacks and `Y`/`N`/`A` shortcuts).

## Visualization stack

### `lace-viz`

Pure data and layout code, unit-testable without a display:

- **`d3`** — vendored linear/log/time/ordinal/band scales, ticks, marching-
  squares contours, hexbin, Delaunay/Voronoi, hierarchy layouts, force layout,
  Sankey/chord helpers and LTTB/min-max decimation.
- **`mesh` / `scene3d`** — structured and unstructured datasets, fields,
  composite data, time series, chunk preparation, orbit camera, clipping,
  transfer functions, CPU z-buffer rasterizer, volume raycasting, scene
  animation/playback, legend/colorbar drawing, PNG/MP4 movie frames, retained
  and GPU preparation helpers.
- **`px`** — pure chart builders, validation, scales, frame/legend/colorbar
  layout, colour scales (`ColorScale`, `ColorRange`), annotations and shared
  interaction state. Chart families include line, scatter, bar, area,
  histogram, heatmap, box plot, pie/donut, filled contour, isoline, treemap,
  violin, ridgeline, polar/radar, hexbin, density contour, sunburst, icicle,
  circle pack, tree/dendrogram, Voronoi, Sankey, chord, force network,
  3D line/scatter, facet grids (small multiples) and **dual y-axis** charts.
- Dual-axis charts give each series an axis (`YAxisSide::Left` or `Right`)
  with independent domains and scale kinds, show the axis in the legend, track
  one active axis (left by default), and expose click/pan/zoom/fit state in
  `DualAxisInteraction`.

### `lace-viz-gpui`

- **`SceneView`** — paints a `Scene` from a `Camera` through a pluggable
  `ScenePresenter`, caching the frame by presentation key and uploading it via
  `Window::paint_image`. It exposes orbit, dolly, pan, fit and render-frame
  helpers. Presenters form a fallback chain: `SharedTexturePresenter` (optional
  zero-copy D3D11/D3D12 ring on Windows + `gpui-fast`) → `WgpuPresenter`
  (offscreen wgpu 31 device with scene caching) → `CpuRaster`. `describe()`
  reports the live transport and fallback reason.
- **`LinePlot`** — a reusable streaming 2D line plot: growing/capacity-capped
  series, optional sorted-X visible-window slicing, viewport-driven LTTB
  decimation, linear/log axes, theme-aware `PlotStyle`, optional point markers,
  crosshairs/tooltips, SVG export, and a **follow window**
  (`set_follow_window`) that stays pinned to the newest samples until the user
  pans or zooms, then resumes on double-click, Fit or Reset view.
- **`px` (`ChartView`)** — GPUI half of every `px` builder
  (`BuildChart::build(cx)`), painted with gpui-kit paths, quads and shaped
  text from the active theme (`PxStyle::from_theme`). All 2D charts share
  hover tooltips/crosshairs, annotations, the right-click chart menu
  (reset view, zoom in/out, fit, reset X/Y, tooltips, crosshair, copy values)
  and mouse/keyboard navigation; 3D charts embed `SceneView`.
- **Chart mouse model:**
  - plain left-drag or middle-drag pans;
  - **Shift + left-drag** box-zooms (left→right zooms in, right→left zooms out);
  - **Ctrl + left-drag** zooms the axes continuously around the press point;
  - wheel or pinch zooms around the pointer;
  - double-click resets the view; `InteractionMode::Brush` is an explicit
    box-zoom mode;
  - on dual-axis charts, pan/zoom change X plus the **active** Y axis only;
    clicking a series (points or line) or an axis line/ticks/label area makes
    that axis active. Fit/reset apply to both axes.
- Rendering clips lines, areas, points and SVG exports to the plot rectangle
  instead of compressing values into the canvas.

The workbench's **Charts** pane demonstrates almost every chart family; the
**2D Graphs** pane shows `LinePlot` streaming and px charts; **3D View** shows
a `SceneView` torus with wireframe/fit/orbit/zoom and the GPU transport
options; **Theme Studio** previews the dock and widget gallery live.

## Theme Studio

`theme-studio/` is the `lace-theme-studio` app (`cargo run -p
lace-theme-studio`). It is a dock application for building and testing themes
interactively:

- edit every `ThemeSpec` colour/geometry/contrast field, overridable gpui-kit
  roles, LaceStyle geometry and the app profile (`modern_look`, `pill_tabs`,
  optional `pill_radius`, dock preset/geometry overrides, sidebar focus and
  widget style);
- tooltips on settings, undo/redo and save/load of a versioned studio JSON
  document that round-trips theme specs, overrides and app settings;
- a live dock preview and a **Gallery** tab covering nearly every widget type,
  including pill-aware tabs and the modern look.

## Examples

All examples except `dump_tokens` need a backend feature, normally
`--features gpui-fast`.

| Example | What it shows |
|---|---|
| `lace_workbench` | The full Lace dock: `GeometryDockSkin`, edge tabs, top/bottom edge bands, sidebars, floating panes, drop overlay, save/load layout round trips and missing-panel placeholders. Panes include editor/search/data/layout demos, **3D View**, **2D Graphs** (4,096-bin spectrum, 25 Hz follow-mode `LinePlot`, px isolines, calibration line and channel bars) and **Charts** (nearly every px chart kind, including dual y-axis). Toolbar switches theme, dock preset, modern look, pill tabs, sidebar focus and GPU transports; layout/theme JSON and `--selfcheck` are supported. |
| `dock_geometry` | The geometry skin over stock gpui-kit panels: three presets, a Split lab and a per-panel shadow toggle. |
| `gallery` | A gpui-kit dock application with live theme cycling and a per-token Geometry lab. |
| `widgets` | A full-window gpui-kit widget catalogue under the current Lace theme. |
| `buttons` | `GlowButton` hover and press halos. |
| `button-group-repro` | Reproduction of an upstream `ButtonGroup` stack-overflow issue. |
| `dump_tokens` | Writes every theme's enforced `Tokens` as JSON; needs no display. |
| `fast_probe` | Minimal backend probe: ticking frame and click counters with no Lace code. |
| `lace-widgets`: `lacestyle` | LaceStyle widget catalogue: primitives and states, widget gallery, item views, splitters and the kit page. |
| `lace-widgets`: `lazy_table` | Lazy million-row table and tree with on-demand row fetching. |

```sh
cargo run --release --features gpui-fast --example lace_workbench -- violet_haze
cargo run --features gpui-fast --example dock_geometry
cargo run --example dump_tokens > tokens.json
cargo run -p lace-widgets --example lacestyle
cargo run -p lace-widgets --example lazy_table
cargo run -p lace-theme-studio
```

## The themes

The 37 presets live in `src/themes.rs`, grouped in Lace's menu order:

| Group | Themes |
|---|---|
| Basics (classic 4 px chassis, darker hovers, faint outlines) | `midnight`, `dark`, `mocha`, `slate`, `caramel`, `neutral`, `cream`, `light` |
| Basics Neo (rounder 10 px chassis, 1.5 px tab stripe) | the Basics names with a `_neo` suffix |
| Editor Classics (stock chassis, lighter hovers) | `dracula`, `monokai`, `nordic`, `catppuccin`, `tokyo_night`, `solarized_dark`, `solarized_light` |
| Neon | `cyberpunk_neon`, `neon_dusk` |
| Edge Treatments (outlined tabs and frames) | `cyberpunk_edge`, `violet_haze`, `midnight_haze` (each also `_neutral` and `_light`), `slate_amber_dark`, `slate_amber`, `slate_amber_light` |

The palettes are ported one for one from Lace's `lace/dock_custom_theme.py`.
`themes::GROUPS` lists them by menu group and `themes::by_name` ignores case
and treats `-` and spaces as underscores.

### Fidelity notes

This is a faithful port of Lace 0.9.7's build path:

- the same `_DEPTH` tables;
- the same contrast, separation and touch rules;
- the same `EXPLICIT_MAX_DE = 0.04` cap on explicit colours;
- the same fix order: touch, then separation, then contrast.

There are two documented simplifications:

1. **No Qt palette roles.** gpui has no Fusion bevel. `color_light`,
   `color_mid` and `color_dark` ride along in `Tokens`, but no gpui-kit field
   consumes them.
2. **Status visibility floor.** `enforce` adds one small Lace-style rule at a
   different layer: a status colour must reach 2.9:1 on a dark canvas, or
   1.2:1 on a light one.

Lace's sidebar hover gradient (`tab_bg_hover_start` → `end`) is drawn as a
gradient by `Sidebars`; gpui-kit's `sidebar_accent` field takes the start stop.
`tests/classic_parity.rs` pins the eight classic Basics token for token against
Lace 0.9.7. A few second-order differences remain outside them: catppuccin and
tokyo_night solve shared text as one grouped contrast pass, a few RGB steps from
Lace's sequential pass, and solarized_dark keeps the port's status floor.

## Tests and checks

```sh
cargo test --workspace --features gpui-fast -j 4
cargo test --workspace --features gpui-fast,wgpu -j 4
cargo clippy --workspace --features gpui-fast
cargo check --all-targets --features gpui-fast
```

The workspace tests cover:

- **lace-gpui** — colour math and gamut/contrast reference values, theme
  derivation/unique fingerprints, contrast/separation floors and overrides,
  JSON round trips, the theme-to-dock mapping (tab stripes, pill mode, sidebar
  rings), geometry defaults/side ownership/effect order, overflow, floating
  sizes, sidebar layout/focus, restore/placeholder state and the classic parity
  fixture;
- **lace-widgets** — LaceStyle tones, rules, paint states, glyphs, controls,
  views and font scaling;
- **lace-viz** — vendored mesh/scene3d CPU core, grid/allocation limits,
  camera precision, surface extraction, rasterization, transfer functions,
  volume marching, movie frames, d3 scales/contours/decimation, every px chart
  family, dual-axis axis assignment/active switching/active-only interaction,
  and doctests; `--features wgpu` adds the GPU renderer/upload checks;
- **lace-viz-gpui** — presenter and `SceneView` caching/rendering, `LinePlot`
  streaming/decimation/follow mode/SVG, `PlotStyle`, pixel golden-image tests
  for the chart families, and with `wgpu` the offscreen presenter tests;
- **lace-theme-studio** — studio document defaults, JSON app-profile
  round-trips and palette/override handling.

`cargo test --workspace --features gpui-fast,wgpu` additionally exercises the
GPU presenter against the local adapter where available. A GUI build
(`gpui-fast` or `gpui-pre`) links GPUI's windowing stack: on a headless Linux
box it needs `libxkbcommon`, `libxkbcommon-x11` and related packages;
`cargo check` needs none of them.

## License and attribution

Apache-2.0. The OKLab constants are Björn Ottosson's (MIT-licensed reference).
The theme engine, palettes, chassis and dock design are opticsWolf's Lace,
ported with licence and attribution intact. `crates/lace-viz` vendors the
ISC-licensed CPU core of [gpui-toolkit](https://github.com/pierreaubert/gpui-toolkit)
(mesh, scene3d, d3, px, profiler helpers) and ports the offscreen wgpu renderer
to wgpu 31; every copied file retains its upstream header. See [LICENSE](LICENSE),
[NOTICE](NOTICE) and [crates/lace-viz/NOTICE.md](crates/lace-viz/NOTICE.md).
