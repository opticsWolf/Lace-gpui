# lace-gpui

[![Version](https://img.shields.io/badge/version-0.4.1-blue)](CHANGELOG.md)
[![License](https://img.shields.io/github/license/opticsWolf/Lace-gpui)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.100%2B-orange?logo=rust)](rust-toolchain.toml)
[![Edition](https://img.shields.io/badge/edition-2024-orange)](Cargo.toml)
[![gpui-kit](https://img.shields.io/badge/gpui--kit-1.0-8a2be2)](https://crates.io/crates/gpui-kit)
[![Last commit](https://img.shields.io/github/last-commit/opticsWolf/Lace-gpui)](https://github.com/opticsWolf/Lace-gpui/commits/main)
[![Stars](https://img.shields.io/github/stars/opticsWolf/Lace-gpui?style=flat)](https://github.com/opticsWolf/Lace-gpui/stargazers)

Lace's OKLCH theming engine and dock look, ported to
[gpui-kit](https://crates.io/crates/gpui-kit) 1.0 (formerly `gpui-component`).

[Lace](https://github.com/opticsWolf/Lace) (Apache-2.0, © opticsWolf) is a
PySide6 docking framework. It derives a complete dock theme from three to five
seed colours in OKLCH — Björn Ottosson's OKLab in polar form — and then lifts
every token that still misses a WCAG contrast floor or a surface-separation
floor. This crate ports:

- the **engine**: 37 curated themes, the contrast rulebook, and a
  zero-dependency colour core;
- the **bridge** onto gpui-kit's `Theme`, plus LaceStyle's flat widget layer;
- the **Lace dock**: rounded, gapped panes, Lace's tab strip, auto-hide
  sidebars, floating drag previews and the drop overlay.

The aim is screenshot parity with PySide Lace on the same theme.

```toml
[dependencies]
lace-gpui = { version = "0.2.0", features = ["gpui-fast"] }
```

See [QUICKREF.md](QUICKREF.md) for the API at a glance and
[ARCHITECTURE.md](ARCHITECTURE.md) for how the pieces fit together.

## Layout

| Module | What it is | Needs |
|---|---|---|
| `color` | OKLab/OKLCH math, WCAG contrast, gamut mapping, hex. Port of `lace/color_science.py` | nothing |
| `engine` | `ThemeSpec` → `Tokens` derivation. Port of `build_theme` (`_DEPTH` steps, selection modes, `keep_tint`) | nothing |
| `contrast` | The rulebook and its fixer. Port of `lace/theme_contrast.py` (`enforce`) | nothing |
| `themes` | 37 curated presets in five groups (`ALL`, `GROUPS`, `by_name`) | nothing |
| `skin` | The bridge: `apply("dracula", cx)` paints a running gpui-kit app and installs the dock styles | `gpui-kit` |
| `base_style` | LaceStyle's flat widget layer over gpui-kit's stock widgets | `gpui-kit` |
| `button` | `GlowButton`: theme-driven hover/press halos on stock buttons | `gpui-kit` |
| `geometry` | `GeometryDockSkin`: gaps, rounded panes, outlines, shadow/glow, splitters | `gpui-kit` |
| `edge_tabs` | `EdgeTabBar`: Lace's dock tab strip (outlines, accent stripe, overflow, close and pin buttons) | `gpui-kit` |
| `sidebar` | `Sidebars`: auto-hide rails with peek, pin/unpin, drag-to-dock and three focus modes | `gpui-kit` |
| `floating` | `FloatingPane` drag preview and Lace's five-target `drop_overlay` | `gpui-kit` |
| `dock_icons` | The tabler icons Lace draws its close and title-bar buttons with | `gpui-kit` |

The colour core, the engine, the contrast pass and the themes have **zero
dependencies**. Only the GUI features pull in crates.

### GPUI backend

The gpui-kit modules need a GPUI backend, chosen by feature:

| Feature | Backend |
|---|---|
| `gpui-fast` (recommended) | [GPUI Fast](https://github.com/longbridge/gpui-fast) |
| `gpui-pre` | gpui 0.3 |

`wgpu` can be combined with either backend (`--features gpui-fast,wgpu`): it
enables the offscreen `wgpu` 31 scene presenter and the workbench's GPU toggle.
Without it, and whenever no GPU adapter can be opened at runtime, the CPU
rasterizer is used.

`gpui-kit` alone names no backend and fails to build with a message saying
so. `lace-widgets` defaults to `gpui-fast`; build it with
`default-features = false, features = ["gpui-pre"]` for gpui 0.3.

On Windows, GPUI Fast overflows the default 1 MB main-thread stack in debug
builds. This workspace links its examples and tests with an 8 MB stack
(`.cargo/config.toml`); an application should do the same, for example
`-C link-arg=/STACK:8388608` under MSVC.

GPUI Fast 0.1.23 on Windows stops redrawing a window after its first frame
([longbridge/gpui-fast#268](https://github.com/longbridge/gpui-fast/pull/268),
fixed after that release). This workspace patches it from
`patches/gpui-fast-windows`. A `[patch]` only applies to the workspace that
declares it, so an application on gpui-fast 0.1.23 needs the same entry:

```toml
[patch.crates-io]
gpui-fast-windows = { path = "path/to/patches/gpui-fast-windows" }
```

The workspace also holds **`lace-widgets`**, which draws LaceStyle as custom
gpui widgets (push buttons, checks, fields, ranges, containers, chrome, item
views) with vector glyphs. The workbench example fills its panes with them.

### Toolchain

The whole workspace is `edition = "2024"` and needs **Rust 1.100 or newer**:
`lace-gpui`, `lace-widgets`, `crates/lace-viz` and `crates/lace-viz-gpui` all
declare `rust-version = "1.100"`, and the workspace resolves with
`resolver = "3"`. `rust-toolchain.toml` pins `1.100`, so a rustup checkout
builds with the tested toolchain rather than whatever `stable` is:

```sh
rustup toolchain install 1.100   # once; the file selects it afterwards
cargo build --workspace --features gpui-fast
```

### Visualization crates

`crates/lace-viz` is the workspace's pure visualization core, vendored from
gpui-toolkit's ISC-licensed `gpui-mesh` and `gpui-scene3d` (see
`crates/lace-viz/NOTICE.md`): mesh data model, orbit camera, transfer
functions, chunk preparation, a CPU z-buffer rasterizer, volume raycasting and
PNG/MP4 movie export. It has no GPUI dependency, so it builds on every backend
and on wasm.

`crates/lace-viz-gpui` adds the GPUI side: `SceneView`, an element that renders
a `Scene` from a `Camera` through a pluggable presenter — [`CpuRaster`] by
default — caching the frame under a presentation key and uploading it with
`Window::paint_image`; and `LinePlot`, a reusable streaming 2D line plot with
viewport-driven LTTB decimation, pan/wheel zoom, theme-aware styling and SVG
export. With the `wgpu` feature it also provides `WgpuPresenter`, which renders
the scene on a standalone offscreen `wgpu` 31 device and falls back to the CPU
rasterizer when no GPU can be opened.

Both crates are optional and ride the backend features through the `viz`
feature, so a default `cargo build` pulls neither. The root `wgpu` feature
(`viz` plus `lace-viz-gpui/wgpu`) turns on the GPU presenter and the workbench's
3D View GPU toggle. The workbench uses them:
`cargo run --features gpui-fast --example lace_workbench` opens the **3D View**
pane (drag to orbit, scroll to zoom, Fit, Wireframe, and with `wgpu` a GPU
switch showing the active transport) beside the **2D Graphs** pane (spectrum
and a live streaming series on `LinePlot`, contours, scatter/bars and SVG
export).

[`CpuRaster`]: crates/lace-viz-gpui/src/presenter.rs

## Using it

```rust
// Anywhere — no gpui in sight:
let tokens = lace_gpui::build(lace_gpui::themes::by_name("dracula").unwrap());
assert_eq!(tokens.panel_bg, [68, 71, 90, 255]);

// In a gpui-kit app, after `gpui_kit::init(cx)`:
lace_gpui::skin::apply("midnight", cx);          // palette + dock styles
lace_gpui::skin::apply_base("midnight", cx);     // + LaceStyle's flat controls
let now = lace_gpui::skin::apply_next(&now, cx); // cycle all themes live
```

Every `apply*` call does three things:

- writes the gpui-kit `Theme`;
- installs the three dock-style globals: `TabEdgeStyle`, `SidebarStyle` and
  `DropOverlayStyle`;
- refreshes the windows.

A dock built with `GeometryDockSkin` picks up a new theme on the next frame.

## The Lace dock

```rust
use lace_gpui::geometry::{DockGeometryStyle, GeometryDockSkin, OutlineStyle, SplitterCap, SplitterLength};
use lace_gpui::sidebar::{SidebarFocus, Sidebars};

let style = DockGeometryStyle::new()
    .gap(px(7.))
    .gap_outer(px(6.))
    .panel_radius(cx.theme().radius_lg)        // the theme's corner_radius
    .outline(OutlineStyle::themed(px(1.)))
    .splitter(|s| s.thickness(px(3.)).length(SplitterLength::Percent(1.0)).cap(SplitterCap::Rounded));

let (area, skin) = GeometryDockSkin::dock_area("main", None, style, window, cx);
skin.set_close_button_visible(true, cx);
// ... area.update(cx, |a, cx| { a.set_center(..); a.set_dock(..); });

let sidebars = cx.new(|cx| {
    let mut s = Sidebars::new(area.clone(), &skin, cx);
    s.pinnable(&console, Some(icon));          // name every panel that may be pinned
    s
});
sidebars.update(cx, |s, cx| s.set_focus_behavior(SidebarFocus::TakeAndRestore, cx));
// Render `sidebars` as the window's root content instead of `area`.
```

What follows the theme:

- **Pane body**: filled with Lace's `PANEL.bg_normal` (`Tokens::panel_bg`).
  The gap between panes shows the theme background.
- **Tab strip**: Lace's measured paddings (lead 8, 4 before the close box,
  24 px close box, tail 5, 3 px between tabs), the top-corner radius and the
  outline. The active tab's accent stripe sits on the bottom edge (2 px on
  the classics, 1.5 px on the Neo themes). Some themes have no stripe:
  tokyo_night, neon_dusk and the haze family. When a group loses focus, its
  active tab dims.
- **Sidebars**: rails along the left, right and bottom edges. Tabs are 28 px
  wide with rounded outlines and a left-to-right hover gradient.
  - Hovering a tab *peeks* its panel, which hides when the pointer leaves.
  - Clicking a tab *opens* the panel; Escape or a click elsewhere closes it.
  - The title bar's pin button unpins a panel back into its old group.
  - Dragging a sidebar tab onto the dock docks it there.
- **Focus modes** (`SidebarFocus`), Lace's three:
  - **Take Focus & Restore** (default): opening focuses the panel, and
    closing gives focus back to where it was.
  - **Take Focus Only**: opening focuses the panel; nothing is restored.
  - **No Focus Transfer**: opening leaves focus where it is. Clicking into
    the panel still focuses it.
- **Drag and drop**: a dragged pane floats whole, with its tab strip and live
  content, at 88 % opacity. The hovered area shows Lace's translucent overlay
  and the cross of five drop targets.

What gpui-kit 0.8 could and could not express (audited before the 1.0 upgrade) is in
[docs/gpui-kit-0.8-feasibility.md](docs/gpui-kit-0.8-feasibility.md). The
short version:

- **Exact:** rounded panes, gap colour and width (across split seams, dock
  regions and the outer frame), splitter thickness, length and caps, and
  outlines.
- **Effects** (shadow and glow) are the group frame's own `BoxShadow`.
  gpui-kit has no separate unclipped layer, but paint order still keeps them
  in the gap.
- **Vertical split gaps are painted, not laid out.** `ResizablePanel` is
  always a row, so a group in a `v_split` paints its card inset by half the
  gap.
- **Gaps wider than 9 px** leave inert strips at split seams, because the hit
  band is a crate-private constant in gpui-base.
- **Dock-edge resize handles** keep the stock look; `DockSkin` owns them.

## Examples

All but `dump_tokens` need `--features gpui-fast`.

| Example | What it shows |
|---|---|
| `lace_workbench` | The full Lace look. The dock, edge tabs, sidebars, floating panes and drop overlay are filled with `lace-widgets` panes, plus the **3D View** (`lace-viz-gpui`, GPU toggle when built with `wgpu`) and **2D Graphs** (`LinePlot` plus `gpui-kit` charts) panes. The toolbar has theme and preset pickers and the sidebar focus mode. Takes an optional theme name. |
| `dock_geometry` | The geometry skin on stock gpui-kit panels: three presets, a Split lab, and a per-panel shadow toggle. |
| `gallery` | A dock application with a per-token Geometry lab and the Lace style / Theme only toggle. |
| `widgets` | The gpui-kit component catalogue under a Lace theme. |
| `buttons` | The `GlowButton` halos. |
| `button-group-repro` | A reproduction of an upstream `ButtonGroup` stack overflow. |
| `dump_tokens` | Every theme's enforced `Tokens` as JSON. Needs no display. |
| `lace-widgets`: `lacestyle` | The LaceStyle widget catalogue. |

```sh
cargo run --release --features gpui-fast --example lace_workbench -- violet_haze
```

```sh
cargo run --features gpui-fast --example dock_geometry
```

```sh
cargo run --example dump_tokens > tokens.json
```

```sh
cargo run -p lace-widgets --example lacestyle
```

## The themes

| Group | Themes |
|---|---|
| Basics (classic 4 px chassis, darker hovers, faint outlines) | midnight, dark, mocha, slate, caramel, neutral, cream, light |
| Basics Neo (rounder Neo chassis, 1.5 px tab stripe) | midnight_neo, dark_neo, mocha_neo, slate_neo, caramel_neo, neutral_neo, cream_neo, light_neo |
| Editor Classics (stock chassis, lighter hovers) | dracula, monokai, nordic, catppuccin, tokyo_night, solarized_dark, solarized_light |
| Neon | cyberpunk_neon, neon_dusk |
| Edge Treatments (outlined tabs and frames) | cyberpunk_edge(_neutral, _light), violet_haze(_neutral, _light), midnight_haze(_neutral, _light), slate_amber_dark, slate_amber, slate_amber_light |

The palettes are ported one for one from `lace/dock_custom_theme.py`.
`themes::GROUPS` lists them in Lace's menu groups. `themes::by_name` ignores
case and treats `-` and spaces as `_`.

## Fidelity notes

This is a faithful port of Lace 0.9.7's build path:

- the same `_DEPTH` tables;
- the same contrast, separation and touch rules;
- the same `EXPLICIT_MAX_DE = 0.04` cap on explicit colours;
- the same fix order: touch, then separation, then contrast.

There are two documented simplifications:

1. **No Qt palette roles.** gpui has no Fusion bevel. `color_light`,
   `color_mid` and `color_dark` ride along in `Tokens`, but no gpui-kit field
   consumes them.
2. **Status visibility floor.** `enforce` gains one small rule that Lace
   applies at a different layer: a status colour must reach 2.9:1 on a dark
   canvas, or 1.2:1 on a light one.

Lace's sidebar hover gradient (`tab_bg_hover_start` → `end`) is drawn as a
gradient by `Sidebars`. gpui-kit's own `sidebar_accent` field takes the start
stop.

`tests/classic_parity.rs` checks the eight classic Basics token for token
against Lace 0.9.7. A few second-order differences remain outside them:

- catppuccin and tokyo_night solve their shared text as one grouped contrast
  pass, which lands a few RGB steps from Lace's sequential pass;
- solarized_dark keeps the port's status floor.

## The bridge

`skin::apply_to_theme_color` maps about 125 of gpui-kit 1.0's `ThemeColor`
fields from the `Tokens`:

- backgrounds and text pairs;
- tabs (Lace's tab strip *is* the title strip) and the sidebar;
- lists and tables (zebra rows take Lace's `alternate_base`);
- popovers (Lace's tooltip pair);
- status colours with readable foregrounds;
- the chart ramp and the base-16 stand-ins.

Fields Lace doesn't model keep whatever the initialized theme already had.

The non-colour knobs:

- `radius` ← `control_radius`;
- `radius_lg` ← `corner_radius`;
- `scrollbar_mode` ← the spec's scrollbar choice;
- `mode` ← `is_light`.

`skin::tab_edges`, `skin::sidebar_style` and `skin::drop_overlay_style` derive
the dock globals. `skin::dock_chrome` picks gpui-kit's `PanelStyle`.

LaceStyle's widget layer and its limits are described in
[docs/lace-style-widgets.md](docs/lace-style-widgets.md).

## Tests

```sh
cargo test
```

```sh
cargo test --features gpui-fast
```

```sh
cargo test -p lace-widgets
```

```sh
cargo check --all-targets --features gpui-fast
```

| Suite | Tests | Covers |
|---|---|---|
| lib (`--features gpui-fast`) | 83 | Colour math, `BaseStyle`, the skin's theme-to-dock mapping (tab stripes, sidebar rings), geometry defaults and side ownership, overflow, floating sizes and sidebar layout |
| `tests/engine.rs` | 16 | Every theme derives with a unique fingerprint. Text, surface and status floors, `keep_tint`, geometry passthrough, explicit-colour caps |
| `tests/classic_parity.rs` | 1 | The classic Basics' shared tokens pinned to Lace 0.9.7 |
| `lace-widgets` | 53 | LaceStyle tones, rules and paint |
| `crates/lace-viz` | 343 | Vendored mesh/scene3d CPU core: geometry and grid limits, camera precision, surface extraction, the rasterizer, transfer functions, volume marching, movie frames, and the five allocation contracts (258 unit, 50 integration, 35 doctests). `--features wgpu` adds 4 GPU renderer tests (`camera_precision`, `gpu_upload_limits`) |
| `crates/lace-viz-gpui` | 18 | Presenter and `SceneView` rendering/caching, `LinePlot` streaming and SVG, `PlotStyle`, and frame conversion. `--features wgpu` adds 4 `WgpuPresenter`/presenter-switch tests |

`cargo test --workspace --features gpui-fast` runs all of them (516 passed,
12 ignored with this revision); `--features gpui-fast,wgpu` runs 524 passed,
12 ignored, including the GPU presenter tests against the local adapter.

A GUI build (`gpui-fast` or `gpui-pre`) links GPUI's windowing stack. On a headless Linux
box it needs `libxkbcommon`, `libxkbcommon-x11` and related packages;
`cargo check` needs none of them.

## License

Apache-2.0. The OKLab constants are Björn Ottosson's (MIT-licensed
reference). The theme engine, the palettes, the chassis and the dock design
are opticsWolf's Lace, ported with the license and attribution intact. See
`LICENSE` and `NOTICE`.
