# Architecture

lace-gpui ports PySide6 Lace in several layers:

1. a pure colour and theme engine with no GUI dependency;
2. a gpui-kit bridge that paints a running app and rebuilds Lace's dock look
   over gpui-kit's dock;
3. a custom LaceStyle widget layer (`lace-widgets`);
4. a pure visualization core (`lace-viz`) with GPUI adapters
   (`lace-viz-gpui`);
5. the Theme Studio application (`theme-studio`) built on the public API.

This document explains how data flows between them and where each
responsibility lives. For the API, see [QUICKREF.md](QUICKREF.md); for what
each piece is for, see [README.md](../README.md).

## Workspace layout

```text
lace-gpui/
├─ src/                    root crate: engine + gpui-kit bridge
│  ├─ color.rs             zero-dependency OKLab/OKLCH colour core
│  ├─ engine.rs            ThemeSpec -> Tokens (chassis, depth, states)
│  ├─ contrast.rs          WCAG, separation, touch and explicit caps
│  ├─ themes.rs            37 curated presets in five menu groups
│  ├─ skin.rs              bridge onto gpui-kit Theme/ThemeColor
│  ├─ base_style.rs        LaceStyle rules for stock gpui-kit widgets
│  ├─ modern.rs            optional modern look: colour, relief, shadows
│  ├─ button.rs            GlowButton hover/press halos
│  ├─ theme_json.rs        Lace and gpui-kit theme files in/out
│  ├─ overrides.rs         sparse role overrides on a resolved theme
│  ├─ geometry.rs          GeometryDockSkin and DockGeometryStyle
│  ├─ edge_tabs.rs         Lace tab strip, edge chrome, pill tabs
│  ├─ sidebar.rs           auto-hide rails, overlay and focus modes
│  ├─ edge_bands.rs        full-width top/bottom docks owned by Sidebars
│  ├─ floating.rs          drag preview, floating layer, drop overlay
│  ├─ restore.rs           removers and restart-safe group addresses
│  ├─ placeholder.rs       missing-panel stand-ins for saved layouts
│  ├─ icons.rs             named SVG icon-provider registry
│  └─ dock_icons.rs        embedded Lace dock icons
├─ lace-widgets/           custom LaceStyle gpui widgets + item views
├─ crates/lace-viz/        pure plotting, mesh, scene3d and px core
├─ crates/lace-viz-gpui/   SceneView, LinePlot, ChartView, presenters
├─ theme-studio/           lace-theme-studio desktop app
├─ tests/                  root engine/parity fixtures and golden images
├─ docs/                   this document, QUICKREF and design notes
├─ patches/                workspace-pinned patched gpui dependencies
└─ examples/               workbench and focused demos
```

Only the root crate's `color`, `engine`, `contrast` and `themes` modules (and
`lace-viz`) are usable without gpui-kit. Everything that touches GPUI sits
behind the root `gpui-kit` feature and is pulled in by `gpui-fast` or
`gpui-pre`.

## Theme pipeline

```text
themes.rs      ThemeSpec (seeds, chassis, geometry, derivation knobs)
    │
    ▼  engine::build
engine.rs ───▶ Tokens  (_DEPTH steps, state derivation, keep_tint)
    │
    ▼  contrast::enforce
contrast.rs ─▶ enforced Tokens (WCAG, separation, touch, explicit cap)
color.rs       (OKLab/OKLCH, gamut mapping, contrast, mixing, hex)
    │
    ▼  feature gpui-kit
skin.rs ──────▶ apply_recipe(spec, style, overrides)
    ├─ resolve: optional modern look, then role overrides
    ├─ publish: gpui-kit Theme/ThemeColor + radii + scrollbar mode
    ├─ optional BaseStyle::apply or modern raised fills
    ├─ install TabEdgeStyle, SidebarStyle, DropOverlayStyle
    └─ Theme::sync_base, scrollbar shape, refresh_windows
    │
    ▼  every frame
geometry.rs · edge_tabs.rs · sidebar.rs · edge_bands.rs · floating.rs
```

### Colour engine (`color`, `engine`, `contrast`, `themes`)

**`ThemeSpec`** is a `const` struct holding three kinds of input:

- the seed colours (`base`, `accent`, `text`, optional `surface`, `border`,
  status colours, focus/sidebar/tab colours, title/tooltip colours);
- the chassis: depth tables, hover direction, outline strength, selection
  mode, scrollbar style, tab title rules and dimming;
- the geometry and tab knobs: control/button/frame/corner/tab radii, border
  and focus widths, title height/rule, tab outline, indicator position and
  width, sidebar tab treatment.

The chassis bases are `ThemeSpec::DEFAULT`, `BASIC_CLASSIC`,
`EDITOR_CLASSIC` and `BASIC_NEO`. Curated themes are struct updates over one
of them, so a theme only states where it differs from its family.

**`engine::build`** derives the colour tokens and geometry passthrough into
**`Tokens`**, then **`contrast::enforce`** applies Lace 0.9.7's fixed-order
rulebook: touch targets, then surface separation, then text contrast. Explicit
seed colours may only move within `EXPLICIT_MAX_DE`. The output is plain
`[u8; 4]` RGBA, so the whole engine is testable without a display.
`tests/engine.rs`, `tests/classic_parity.rs` and `src/color.rs` pin it against
the reference values.

### Bridge (`skin`)

`skin` is the only place where the engine meets gpui-kit. Every `apply*`
entry point resolves a spec, builds tokens and publishes them:

1. **Resolve the recipe.** If the app's modern-look toggle is on,
   `modern::theme_spec` adjusts the spec and a fresh token build is used;
   `overrides::resolve` then writes sparse role overrides on top. Overrides
   therefore win over the modern look, and both are held to the contrast
   rules.
2. **Write the gpui-kit `Theme`.**
   - `apply_to_theme_color` maps about 125 `ThemeColor` fields.
   - `apply_tokens` also sets `Theme::radius`, `radius_lg`, `scrollbar_mode`
     and light/dark mode.
   - With `WidgetStyle::LaceBase`, `BaseStyle::from_spec(..).apply(..)`
     derives LaceStyle's flat outlines, state steps, focus ring, scrollbar
     and slider mixes from the same tokens and writes what gpui-kit can
     express.
   - With `WidgetStyle::Theme` and modern look on, button and primary faces
     get gradient relief from `modern::raised_fill`.
3. **Install the dock globals:** `TabEdgeStyle`, `SidebarStyle` and
   `DropOverlayStyle`. gpui-kit's `Theme` has no fields for Lace's dock
   chrome (tab outlines, accent stripe, pane body, sidebar rings and hover
   gradient, drop overlay), so these travel as typed `Global`s.
4. **Synchronise and repaint.** `Theme::sync_base` rebuilds gpui-base's
   projection, `lace_scrollbar_shape` gives stock scrollbars Lace's 14 px lane
   and slim pill thumb, and `refresh_windows` repaints.

The dock components read the globals with `::current(cx)` every frame, so a
theme switch needs no rewiring.

`skin` also owns the app-level `Appearance` global: the last applied recipe
and the `modern_look`, `pill_tabs` and `pill_radius` settings.
`set_modern_look`, `set_pill_tabs` and `set_pill_radius` repaint through the
stored recipe when one exists, so toggling appearance settings never
requires the caller to re-hand the theme. `ShadowScale` mirrors the active
`LaceStyle`'s `shadow_strength` and `shadow_blur` so dock and sidebar
elevation shadows follow the same controls as widgets.

### Theme files and role overrides

`theme_json` parses two input shapes into `ThemeSpec`s:

- **Lace's own form** — a theme name and/or seeds plus spec knobs; this is
  also what `theme_json::spec_json` writes. Every field is written, so an
  export/import round trip returns the same spec.
- **gpui-kit's form** — a `ThemeConfig` or `ThemeSet`
  (`{"themes":[…]}`), mapped back onto Lace's seeds and tokens where they
  correspond; colours with no single seed (gradients) fall back to Lace's
  derivation.

Errors are values (`ThemeJsonError`), never panics. The parser lives in this
feature-gated module so the core engine stays dependency-free.

`overrides` accepts a sparse map of gpui-kit role names on top of a theme.
`ThemeOverrides::parse` / `from_map` read JSON; `resolve` writes each override
through the rulebook's `Ref` table so shared colour lists stay in step, checks
it against the resolved palette and corrects it only within
`EXPLICIT_MAX_DE`. Roles Lace composes from other tokens are listed with their
reason in `overrides::UNSUPPORTED`; unknown names are reported as problems.
`skin::apply_overrides*` and `skin::apply_theme_json` publish the result and
return a `Published { spec, tokens, report }`.

`modern.rs` holds the modern-look colour adjustments (`vibrant`, `stronger`),
raised-fill gradients, focus glow and the elevation shadow tables used by
`skin::elevation_shadows`, `skin::set_shadow_scale` and `lace-widgets`.

## The Lace dock

gpui-kit's dock owns the layout tree: splits, tab groups, docks, drag/drop
and drop decisions. It exposes renderer seams (`DockAreaRenderer`,
`TabGroupRenderer`, `ResizeHandleRenderer`). Everything Lace-specific is
built behind those seams and from public dock API.

```text
Sidebars (view; the window's root content)
 ├─ rails (left / right / bottom): sidebar tabs, drag sources
 ├─ overlay: the open or peeked pinned pane (track_focus, Escape)
 ├─ top / bottom EdgeBand DockAreas (full-width, centre-only)
 │    └─ each has the same GeometryDockSkin and a resizable seam
 └─ DockArea (gpui-kit) ── renderer = GeometryDockSkin
      ├─ area frame / centre frame   gaps between dock regions, gap_outer
      ├─ split handles                SplitterStyle bars
      └─ GeometryTabGroup per group   (TabGroupRenderer)
           ├─ frame                    rounded card, outline, effect, panel bg
           ├─ render_tab_bar ─▶ EdgeTabBar: Lace tabs, pills, overflow, close/pin
           │                              └─ tab drag ─▶ FloatingPane preview
           ├─ content_frame            padding that keeps content on the card
           └─ render_drop_indicator ─▶ floating::drop_overlay
```

### `geometry` — `GeometryDockSkin`

`GeometryDockSkin` implements `DockAreaRenderer`. It holds a
`DockGeometryStyle` in a cell plus per-panel `PanelEffect` overrides. Anything
it does not restyle is delegated to gpui-kit's stock `DockSkin`: the stock
tab strip for themes without outlines or a stripe, dock chrome, edge resize
handles and placeholders.

`DockGeometryStyle` has three parts: `GapStyle`, `PanelGeometryStyle` (radius,
outline, shadow, glow) and `SplitterStyle` (thickness, length, cap, colours,
grow duration). `DockGeometryStyle::default()` reproduces the stock look
exactly; an untouched splitter delegates to stock's animated hairline.

Gaps are drawn at two levels:

- **Dock regions** — the area frame and centre frame are flex containers, so
  their `gap` separates left/centre/right/bottom regions and `gap_outer` pads
  the outside, without touching panel geometry.
- **Split seams** — `GroupSides::for_child` / `GroupSides::nested` work out
  which sides of a group face a seam; horizontal seams are real margins and a
  vertical seam insets the card inside its slot.

`GeometryTabGroup::frame` fills the card with `TabEdgeStyle::panel_bg` (Lace's
`PANEL.bg_normal`). Shadows and glows are `BoxShadow`s on that frame. Under
the modern look, elevation shadows are scaled by the app's shadow settings.

### `edge_tabs` — `EdgeTabBar` and `TabEdgeStyle`

When `TabEdgeStyle::draws_tabs()` is true (the theme has tab outlines or an
indicator, or the app turns on pill mode), the skin renders `EdgeTabBar`
instead of gpui-kit's stock tab strip. It rebuilds the strip from public dock
API and keeps the stock interactions:

- select, close and reorder, drag out and merge/swap;
- zoom and the panel toolbar, dock collapse controls;
- overflow arrows (`TabOverflow`) when tabs do not fit;
- the close box and a pin button that reaches `Sidebars` through the
  `PinTarget` trait.

It draws Lace's measured paddings, top-corner radius and outline, the accent
stripe (`TabIndicator::{Top, Bottom}`), the title rule, unfocused dimming,
`below_title` frames and `outline_unfocused`. In pill mode (`pill` true),
tabs are drawn as separate rounded pills with the optional `pill_radius`
override, gap and active-pill fill; modern look adds soft shadows to active
and hovered pills. `Sidebars` uses the same pill settings for rail buttons.

### `sidebar` and `edge_bands`

gpui-kit's dock has no auto-hide sidebars, so `Sidebars` wraps the `DockArea`
in its own view and is rendered in its place.

- **Pin and unpin.** Pinning removes a panel from the dock but keeps its view
  alive; unpinning adds it back into the group it came from when that group
  still exists, or the nearest group when the layout changed. The host names
  each pinnable panel once with `pinnable` and a stable save `key`.
- **Rails.** Left, right and bottom rails hold vertical tabs with labels
  drawn as canvas/SVG text (gpui has no vertical text layout), tinted like
  icons and painted with the theme's rings, indicator and hover gradient.
- **Overlay.** `open(panel, peek)` slides a panel out. A peek hides when the
  pointer leaves; an open panel stays until Escape, a click outside or a
  click on the tab again. The overlay calls `track_focus` on the panel's own
  focus handle.
- **Focus modes** (`SidebarFocus`): `TakeAndRestore`, `TakeOnly` and
  `NoTransfer`. `TakeAndRestore` returns focus to the previous handle on
  close only if focus is still on or inside the closed pane.
- **Drag to dock.** Dragging a rail tab shows a `FloatingPane` preview;
  `dock_at` drops the panel into the target group or splits it off a side.
- **Persistence and adoption.** `save` / `restore` record pinned entries by
  host key and `SidebarOrigin` (placement, band, path, tab), not by
  run-scoped `PanelId`. `adopt` offers panels rebuilt by `DockArea::load` for
  pinning again through `restore::track` records. Unknown saved entries are
  kept in `missing()` and can be resolved later with `replace_missing` or
  released with `forget_missing`.

The same wrapper owns the full-width **edge bands** (`edge_bands.rs`):
centre-only docks at the top and bottom of the window. Bands are created on
demand from drop targets or `load_bands`, use the same `GeometryDockSkin`
(with outer-edge padding adjusted), have independent save/restore
(`DockBandsState` with optional heights) and resize through a splitter seam
that keeps a minimum centre height.

### `floating`, `restore` and `placeholder`

- **`FloatingPane`** is the in-flight drag preview: the whole pane rendered
  at `FLOAT_OPACITY` (0.88) with a one-tab strip. gpui cannot snapshot an
  element, so the panel renders twice; the group's last painted bounds give
  the preview the docked size.
- **`FloatingLayer`** holds panes genuinely outside the dock (not a second
  copy). `floatable(panel, key)` offers a panel; `float` removes it from its
  source dock/band and stores its `home: DockSpot`; `dock` puts it back in
  that spot or the nearest group. `save` / `restore` keep missing entries,
  and `adopt` re-offers panels rebuilt by a load.
- **`drop_overlay`** paints Lace's translucent drop region and five-target
  cross with the hovered target lit, coloured by `DropOverlayStyle`.
- **`restore::track`** records a typed remover keyed by `PanelId` so a panel
  rebuilt by a `PanelRegistry` can still be pinned or floated later without
  the caller knowing its concrete type. **`DockSpot`** describes where a
  panel sat as placement, optional band, split child indices and tab index,
  so it survives a restart; `resolve_group` clamps to the nearest group when
  the layout has changed.
- **`placeholder`** keeps a saved panel alive when the host cannot
  construct it. `GeometryDockSkin` answers gpui-kit's placeholder hook with
  `MissingPanel`, which stores the original `PanelState` and returns it
  unchanged from `dump`; `missing_panel_view` draws the equivalent body in a
  sidebar slide-out or floating card.

### Icons

`dock_icons` embeds Lace's tabler icons (`DockIcon`, SVG bytes, `tab_label`).
`icons` is a small app-wide provider: `IconSet`s are registered by name and
looked up by bare stem (first registered set wins, with the built-in
`lace-dock` set always last) or by `"set/stem"`. `IconSet::from_static` and
`from_dir` build sets; `icons::lookup` returns SVG bytes and
`icons::element` paints an SVG as a tinted mask.

## Widget layers

There are two ways to put Lace's widget look over a Lace palette, and they
can coexist.

### `BaseStyle` — restyling gpui-kit's stock widgets

`base_style.rs` maps LaceStyle's widget-level rules onto gpui-kit's existing
theme slots through `skin::apply_base` or `WidgetStyle::LaceBase`:

- flat faces, hover `+0.04` and pressed `+0.08` lightness steps toward
  contrast, status buttons included;
- opaque frame borders and field/indicator outlines derived from the spec's
  contrast and outline strength;
- accent progress and slider fills, neutral slider handle, scrollbar colours
  and geometry;
- a shallow top-lit/bottom-shaded depth pass, scaled by
  `BaseStyle::depth_scale` (0 = flat LaceStyle, 1 = spec look, above 1
  deeper). Only gradient stops move; solid token colours stay untouched.

`button::GlowButton` adds theme-driven hover and press halos to a stock
`Button` in one call (`glow`) or a hover-only halo with no wrapper
(`glow_hover`). `docs/lace-style-widgets.md` lists what gpui-kit's theme
surface cannot separate.

### `lace-widgets` — custom LaceStyle widgets

`lace-widgets` re-implements LaceStyle's widget layer rather than restyling
gpui-kit's widgets:

- **`style`** — pure palette/token/rules code. `LaceStyle::new(spec, tokens)`
  and `LaceStyle::preset(name)` build the active and disabled palettes, status
  colours, radii, scrollbar mode/geometry, outline strengths, font sizes,
  shadow scales and `modern_look` / `pill_tabs` / `pill_radius` fields.
  `install` updates the style global, mirrors shadow scales to `skin`,
  keeps the `ModernStyle` variant for `ActiveStyle::lace()` and syncs the
  stock gpui-kit scrollbar.
- **Font scaling** — `set_font_scale` changes one central scale clamped to
  `FONT_SCALE_RANGE` (0.75..=2.0), scaling the installed `LaceStyle` font
  sizes/control height and gpui-kit's rem together. `with_font_scale` and
  `with_accent` install scoped styles for a subtree without adding layout
  nodes.
- **`glyph`** — vector glyphs stroked through canvas paths (chevrons, ticks,
  crosses, arrows, arcs, grips) with round joins and Lace's glyph pen.
- **`controls`** — buttons, check/radio, switches, segmented controls,
  ratings, line edits, combo boxes, spin boxes, text edits, sliders,
  dynamic sliders, dials, progress bars/rings, menus, tabs, group boxes,
  tool boxes, splitters, scroll areas, alerts, tags, badges, avatars, links,
  breadcrumbs, pagination and steppers. Each is a `RenderOnce` component with
  a stable id and internally tracked hover/press/focus state (`Interaction`
  can force a state for galleries).
- **`views`** — `ItemModel` and `ItemView` for list, tree and table modes,
  with delegates (`Text`, `ReadOnly`, `number`, `choice`, `Check`, `Switch`,
  `toggle`, `Radio`, `slider`, `dynamic_slider`, `Progress`, `button`,
  `custom`), sorting, selection, pinned columns, inline editors and lazy
  paged tables (`ModelEvent::FetchRows` + `fill_rows`).
- **`dynamic_button` / `edge`** — older gpui-kit-skin helpers kept for the
  gallery and tinted fills.

The workbench and Theme Studio use `lace-widgets` for their panes; the
`gallery` and `widgets` examples demonstrate `BaseStyle` and toggle it live.

## Visualization stack

The dependency direction is `lace-viz` ← `lace-viz-gpui` ← application. The
root crate's `viz` feature exposes both crates for the workbench examples;
the core crate has no GPUI dependency.

### `lace-viz` — pure core

- **`d3`** — scales (linear/log/time/ordinal/band), ticks, marching-squares
  contours, LTTB and min-max decimation, hexbin, Delaunay/Voronoi, hierarchy
  layouts, force layout, chord/Sankey helpers, quadtree and array helpers.
- **`mesh`** — validated `DataSet` grids/cells, `Field`s, `CompositeDataSet`,
  time series, chunked surface extraction and allocation/limit contracts.
- **`scene3d`** — `Scene`/`Actor`, `Camera`, transfer functions and LUT
  preparation, clipping planes/boxes, chunk preparation (`GpuChunk`),
  CPU `raster::render`, `VolumeRenderer`/`raycast_volume` volume marching,
  `Player`/animation, `legend`/colorbar drawing, `retained` preparation
  statistics and `movie` frame validation/export. Feature `wgpu` adds
  `scene3d::gpu` (`GpuRenderer`, `GpuScene`, `GpuTarget`, GPU upload limits)
  for offscreen wgpu 31 rendering and shared GPU preparation.
- **`px`** — chart builders and resolved models/layouts, validation, scales,
  frame/legend/colorbar layout, colour scales (`ColorScale`/`ColorRange`),
  annotations, shared `ChartInteraction` and `DualAxisInteraction`. The
  builders cover line, dual y-axis, scatter, bar, area, histogram, heatmap,
  box plot, pie/donut, contour, isoline, treemap, violin, ridgeline,
  polar/radar, hexbin, density contour, sunburst, icicle, circle pack,
  tree/dendrogram, Voronoi, Sankey, chord, network, 3D line/scatter, mesh,
  surface and facet grids.

Dual-axis models assign each series to `YAxisSide::{Left, Right}` with
independent domains and scale kinds, expose the axis in legends and keep an
`active_axis`. `DualAxisInteraction` pans and zooms X plus only the active Y
axis; clicking a series or an axis line/ticks/labels switches the active
axis, while fit/reset cover both.

Optional `lace-viz` features: `png` (PNG frame encoding) and `mp4` (H.264
movie export through a host `ffmpeg`).

### `lace-viz-gpui` — GPUI adapters

- **Presenters** — `ScenePresenter` is the transport seam: it turns a
  `Scene` and `Camera` at a physical pixel size into a `Frame` or a
  `Presented::{Frame, DynamicTexture}`. `CpuRaster` is the software fallback.
  `WgpuPresenter` (`wgpu`) opens an offscreen wgpu 31 device, caches uploaded
  scenes and reads back RGBA; if no adapter/device is available or the device
  is lost, it permanently falls back to `CpuRaster` and reports why.
  `SharedTexturePresenter` (Windows + `gpui-fast` + `shared-texture`) renders
  into a D3D11/D3D12 shared texture ring with write/read fences so GPUI
  samples it without readback; failures fall back to `WgpuPresenter` and
  then `CpuRaster`.
- **`SceneView`** — owns a `Scene`, `Camera` and presenter. Frames are cached
  under `lace_viz::scene3d::presentation::RenderKey` (scene revision, camera,
  pixel size, limits/materials); unchanged repaints reuse the image, and
  eviction goes through `Window::drop_image` or
  `Window::refresh_dynamic_texture`. It exposes orbit, dolly, pan, fit,
  presenter replacement, `render_frame` and `last_error`.
- **`LinePlot`** — a streaming 2D view with growing/capped series, visible
  window slicing, viewport-driven LTTB decimation (one point per pixel
  column plus edge neighbours), linear/log axes, theme-aware `PlotStyle`,
  hover crosshairs/tooltips, SVG export (`to_svg`) from the same resolved
  geometry as paint, and a follow window (`set_follow_window`) that stays
  pinned to the newest sample until the user pans or zooms, resuming on
  double-click, Fit or Reset. Geometry is cached until data, visible X
  range or pixel width changes.
- **`px` (`BuildChart` / `ChartView`)** — the GPUI half of every pure `px`
  builder: `builder.build(cx)` validates/lays out the model and returns an
  entity painted with gpui-kit paths, quads and shaped text using
  `PxStyle::from_theme`. Line charts delegate to `LinePlot`; mesh, surface
  and 3D plots embed `SceneView`; other charts paint from their pure layouts.
  All share hover tooltips/crosshairs, annotations, the right-click chart
  menu, interaction state and clipping to the plot rectangle. Dual-axis
  charts keep a `DualAxisInteraction` alongside the shared state.

Mouse model shared by `LinePlot` and `ChartView`: plain left-drag and
middle-drag pan; **Shift + left-drag** box-zooms; **Ctrl + left-drag**
continuously zooms the axes around the press point; wheel/pinch zoom around
the pointer; double-click resets; right-click opens the chart menu
(reset/views/zoom/fit/tooltips/crosshair/copy values). Rendering and SVG
exports clip lines, areas and points to the plot rectangle.

## Theme Studio

`theme-studio/` is the `lace-theme-studio` binary. It demonstrates the public
API end to end: `skin::apply_overrides_styled`, `lace_widgets::install`,
`GeometryDockSkin` and `Sidebars` with a palette pinned to a rail, and a
`PreviewGallery` pane alongside Controls, Data and Chart previews.

Its document model lives in `src/doc.rs`: a versioned JSON object with
`theme` (the existing palette-only theme JSON), `overrides`, `style`
(`LaceStyle` knobs not carried by `ThemeSpec`) and `app` (modern look, pill
tabs/radius, widget style, dock preset/overrides and sidebar focus). The app
profile is deliberately separate from the theme: how a host presents a
palette (dock geometry, focus policy) is not part of the palette itself.
Loading accepts partial studio files and plain theme JSON; saving writes the
studio document or just the palette section. The last session is autosaved
and restored on launch. `src/help.rs` holds the in-app help and tooltip
strings.

## Features and backends

- The root default build is the zero-dependency colour engine; `gpui-kit`
  selects the bridge and dock modules but requires `gpui-fast` or `gpui-pre`.
  Either backend also enables `viz` for the examples.
- `gpui-fast` is GPUI Fast; `gpui-pre` is gpui 0.3. `wgpu` adds the offscreen
  presenter; `shared-texture` implies `wgpu` and is only active on Windows +
  `gpui-fast`.
- `lace-viz` has no default graphical dependency; `lace-viz-gpui` defaults to
  `gpui-fast` and can be built with `gpui-pre`; `lace-widgets` mirrors those
  two backend features.
- Workspace patches: `gpui-fast-windows` (upstream PR #268 so Windows
  windows keep repainting), `gpui-fast-d3d11` (shared-texture producer and
  fence hooks for transport 3) and `gpui-base` (scrollbar track inset matching
  Lace). The Windows workspace also sets an 8 MB stack linker flag for debug
  examples and tests; downstream applications need to do the same. See
  [../patches/README.md](../patches/README.md).

## Tests

| Where | What |
|---|---|
| `src/color.rs` | Matrix round trips, gamut mapping, WCAG values, hex, mix and lightness steps |
| `tests/engine.rs` | Every theme derives with a unique fingerprint; contrast/separation floors; `keep_tint`; explicit-colour caps; sidebar ring overrides |
| `tests/classic_parity.rs` | Classic Basics tokens pinned against Lace 0.9.7 |
| `src/{theme_json,overrides,skin}.rs` | JSON round trips, overrides resolution/reporting, theme-to-dock mapping, pill mode, appearance toggles, shadow scaling |
| `src/{geometry,edge_tabs,sidebar,floating,restore}.rs` | Stock geometry defaults, side ownership/effect order, tab overflow, sidebar layout/focus and missing-entry saving, floating state assembly, tracked removers and dock-spot resolution |
| `lace-widgets` | Style tones/rules/paint, font scaling, glyph geometry, controls, menus, item views and lazy model fetch logic |
| `crates/lace-viz` | Mesh/data validation, allocation/grid/render limits, camera precision/reference, transfer functions, rasterizer, volume raycasting, playback, d3 scales/contours/decimation, every `px` chart family, dual-axis interaction, annotations; `--features wgpu` adds GPU renderer/upload checks |
| `crates/lace-viz-gpui` | `LinePlot` streaming/decimation/follow/SVG, `SceneView` caching/rendering, presenters and fallback, chart interaction and golden-image tests in `tests/golden.rs` (plus `wgpu` presenter tests) |
| `theme-studio` | Studio document defaults, JSON round trips, palette/override conversions and help-link coverage |

Interactive behaviour is also checked by running `lace_workbench` (including
its `--selfcheck` path) and comparing against PySide Lace screenshots:
dragging/docking, sidebar focus modes, peek/pin, floating and missing panels.

## Design rules

- **The colour engine has no GUI dependency.** Anything that touches GPUI is
  behind `gpui-kit`.
- **Theme-driven by default.** Dock chrome reads globals installed by `skin`,
  so a manually installed `TabEdgeStyle` or `SidebarStyle` can override the
  look without forking the bridge.
- **Stock behaviour is kept.** Every replacement (tab strip, sidebars, drop
  overlay, floating layer) keeps gpui-kit's interactions and changes the
  drawing or adds persisted state. Default geometry reproduces stock.
- **Parity is measured.** Paddings, colours and stripe widths come from
  PySide Lace's source and are checked against screenshots and fixtures.
- **Divergences are written down.** Where gpui-kit cannot express something,
  the module docs and the design notes below say so.

## Related documents

| File | Contents |
|---|---|
| [QUICKREF.md](QUICKREF.md) | API cheat sheet and command reference |
| [lace-style-widgets.md](lace-style-widgets.md) | How LaceStyle maps onto gpui-kit widgets and its limits |
| [gpui-kit-0.8-feasibility.md](gpui-kit-0.8-feasibility.md) | The renderer-seam feasibility study behind the dock skin |
| [gpui-kit-0.8-evaluation.md](gpui-kit-0.8-evaluation.md) | The gpui-kit evaluation |
| [../theme-studio/README.md](../theme-studio/README.md) | Theme Studio usage, file menu and JSON format |
| [../CHANGELOG.md](../CHANGELOG.md) | Release history |
