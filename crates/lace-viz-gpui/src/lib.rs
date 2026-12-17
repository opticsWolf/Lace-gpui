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
//! [`Scene`]: lace_viz::scene3d::Scene
//! [`Camera`]: lace_viz::scene3d::Camera

pub mod plot;
pub mod presenter;
pub mod view;

pub use plot::{LinePlot, PlotGeometry, PlotStyle, SeriesPath, Tick};
pub use presenter::{CpuRaster, ScenePresenter};
pub use view::SceneView;

#[cfg(feature = "wgpu")]
pub mod gpu;

#[cfg(feature = "wgpu")]
pub use gpu::WgpuPresenter;
