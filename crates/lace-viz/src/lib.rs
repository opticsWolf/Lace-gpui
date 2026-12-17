//! Lace's pure plotting and 3D visualization core.
//!
//! No GPUI types live here:
//!
//! - [`d3`] provides scales, ticks, contours and decimation for 2D plots.
//! - [`mesh`] is the vendored `gpui-mesh` data model (structured/unstructured
//!   datasets, fields, time series, checked surface extraction).
//! - [`scene3d`] is the vendored CPU core of `gpui-scene3d` (camera, scene,
//!   transfer functions, chunk preparation, software rasterizer, raycast
//!   volume renderer, animation, PNG/MP4 movie export).
//!
//! The GPUI adapters live in `lace-viz-gpui`; this crate has no GPUI
//! dependency and no default `wgpu` dependency, so it builds on every
//! backend and on wasm. The optional `wgpu` feature adds the offscreen
//! `wgpu` 31 renderer in [`scene3d::gpu`] and the GPU-preparation helpers
//! that feed it.
//!
//! ```no_run
//! use lace_viz::mesh::{DataSet, Field};
//! use lace_viz::scene3d::{Actor, Camera, Scene, TransferFunction, render};
//!
//! let dataset = DataSet::structured_grid("grid", [4; 3], [0.0; 3], [1.0; 3])
//!     .unwrap()
//!     .with_field(Field::scalar(
//!         "temp",
//!         (0..64).map(f64::from).collect::<Vec<f64>>(),
//!     ));
//! let scene = Scene::new().with_actor(
//!     Actor::new(dataset).coloured_by("temp", TransferFunction::viridis([0.0, 63.0])),
//! );
//! let camera = Camera::fitted(scene.bounds().unwrap());
//! let frame = render(&scene, &camera, 640, 480).unwrap();
//! assert_eq!((frame.width, frame.height), (640, 480));
//! ```

pub mod d3;
pub mod mesh;
pub mod px;
pub mod scene3d;
