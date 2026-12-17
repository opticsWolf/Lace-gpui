//! GPUI adapters for `lace-viz`.
//!
//! - [`presenter`] — [`ScenePresenter`] and the software [`CpuRaster`]; the
//!   seam where an offscreen `wgpu` presenter attaches.
//! - [`view`] — [`SceneView`], a GPUI view that paints a [`Scene`] from a
//!   [`Camera`] through a presenter, caching the frame in GPUI element state under a
//!   [`lace_viz::scene3d::presentation::RenderKey`] and uploading it with
//!   `Window::paint_image`.
//! - [`plot`] — [`LinePlot`], a streaming 2D line plot with scales-derived
//!   axes, viewport-driven decimation, pan/zoom and SVG export.
//! - [`px`] — [`px::BuildChart`] and [`px::ChartView`], the GPUI half of the
//!   `px`-style chart builders in [`lace_viz::px`] (line, scatter, bar, area,
//!   histogram, heatmap, box, pie/donut, contour, isoline, treemap, 3D mesh
//!   and surface, and facet grids), theme-aware with hover tooltips,
//!   annotations, shared interaction state and embedded `SceneView` for 3D.
//!
//! Nothing here knows about Lace's dock: the widgets take colours from
//! [`PlotStyle`] (or the gpui-kit theme, via [`PlotStyle::from_theme`]) and a
//! `SceneView` uploads whatever frame its presenter produced. The dependency
//! direction stays `lace-viz` ← `lace-viz-gpui` ← app.
//!
//! With the `wgpu` feature the presenter seam gains an offscreen GPU
//! presenter: the scene renders on a standalone `wgpu` 31 device, is read back
//! to an RGBA frame and reaches the same [`SceneView`] upload path. The CPU
//! rasterizer stays the default and takes over whenever no GPU adapter can be
//! opened.
//!
//! On Windows with `gpui-fast` and `shared-texture`, [`SharedTexturePresenter`]
//! adds transport 3: wgpu DX12 renders straight into a D3D11 shared texture
//! that gpui-fast's dynamic texture path samples, with no CPU readback, falling
//! back to the offscreen presenter and then the CPU.
//!
//! [`Scene`]: lace_viz::scene3d::Scene
//! [`Camera`]: lace_viz::scene3d::Camera

mod chart_menu;

pub mod plot;
pub mod presenter;
pub mod px;
pub mod view;

pub use plot::{LinePlot, PlotGeometry, PlotStyle, SeriesPath, Tick};
pub use presenter::{CpuRaster, PresentTarget, Presented, ScenePresenter};
pub use view::SceneView;

#[cfg(feature = "wgpu")]
pub mod gpu;

#[cfg(feature = "wgpu")]
pub use gpu::WgpuPresenter;

#[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
pub mod shared;

#[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
pub use shared::SharedTexturePresenter;
