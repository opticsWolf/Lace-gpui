// Copyright 2025-2025 Pierre F. Aubert
// SPDX-License-Identifier: ISC
//
// Permission to use, copy, modify, and/or distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
// REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
// AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
// INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
// LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
// OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
// PERFORMANCE OF THIS SOFTWARE.
//
// Vendored from gpui-toolkit (a2831b8cab29059415798b297578ebef9463d5df):
// crates/gpui-scene3d/src/lib.rs
//! 3D scene rendering for datasets (the `gpui-scene3d` core).
//!
//! This module owns one job: turning datasets into pictures. It holds
//! scenes, cameras, transfer functions, chunked GPU-ready buffers, a
//! software rasterizer, and time animation. With the default (empty feature
//! set) it has no GPUI, wgpu, file-I/O, threading, or wall-clock dependency,
//! so the full pipeline runs identically on native targets and
//! `wasm32-unknown-unknown`; hosts drive playback by supplying times. GPU
//! hosts consume [`prepare::GpuChunk`] buffers directly; the software
//! rasterizer covers headless QA, movie frames, and wasm fallback. The
//! optional `wgpu` feature adds an offscreen `wgpu` 31 renderer in [`gpu`]
//! and enables the GPU-preparation helpers that feed it.

pub mod animate;
pub mod camera;
mod clipping;
#[cfg(feature = "wgpu")]
pub mod gpu;
pub mod legend;
pub mod limits;
pub mod movie;
pub mod prepare;
pub mod presentation;
mod primitives;
pub mod raster;
pub mod retained;
mod scalar;
pub mod scene;
pub mod shaders;
pub mod transfer;
pub mod volume;

pub use animate::Player;
pub use camera::{Camera, Projection};
#[doc(inline)]
#[cfg(feature = "wgpu")]
pub use gpu::{GpuRenderError, GpuRenderer, GpuScene, GpuTarget};
pub use legend::{
    Annotation, ColorBar, ColorBarLayout, Rect, draw_axis_triad, draw_colorbar, layout_colorbar,
    nice_ticks,
};
#[doc(inline)]
pub use limits::{GpuUploadLimits, RenderLimits};
pub use movie::{MovieError, TimedFrame, frame_rate, validate_frames};
pub use prepare::{GpuChunk, prepare_chunks, prepare_chunks_with_limits};
pub use raster::{Frame, render, render_with_limits};
#[doc(inline)]
pub use retained::{PreparationStats, PreparedScene};
pub use scene::{Actor, ClipBox, ClipPlane, Scene};
pub use transfer::{PreparedTransfer, TransferFunction};
pub use volume::{VolumeOptions, VolumeRenderer, raycast_volume};

/// Failures reported by scene preparation and rendering.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SceneError {
    /// The actor references a field that does not exist.
    #[error("field '{0}' not found")]
    FieldNotFound(String),
    /// The dataset failed validation.
    #[error(transparent)]
    Mesh(#[from] crate::mesh::MeshError),
    /// A render target dimension is zero.
    #[error("render size must be non-zero, got {0}x{1}")]
    InvalidSize(u32, u32),
    /// Camera parameters cannot define a finite visible frustum.
    #[error("invalid scene camera: {0}")]
    InvalidCamera(&'static str),
    /// A plane contains nonfinite or unrepresentable coefficients.
    #[error("invalid clipping plane: {0}")]
    InvalidClipPlane(&'static str),
    /// A backend cannot retain a required nonzero coefficient.
    #[error("unsupported rendering precision: {0}")]
    UnsupportedPrecision(&'static str),
    /// Material settings cannot define finite normalized colors or opacity.
    #[error("invalid scene material: {0}")]
    InvalidMaterial(&'static str),
    /// Playback controls cannot define a supported finite time update.
    #[error("invalid playback: {0}")]
    InvalidPlayback(&'static str),
    /// A requested resource exceeds the host's working-set allowance.
    #[error("{resource} requires {requested}, limit is {limit}")]
    ResourceLimit {
        /// Resource being checked.
        resource: &'static str,
        /// Requested dimension or byte count.
        requested: u64,
        /// Maximum permitted count.
        limit: u64,
    },
    /// The allocator could not reserve a checked buffer.
    #[error("could not allocate {bytes} bytes")]
    Allocation {
        /// Requested backing storage bytes.
        bytes: u64,
    },
}
