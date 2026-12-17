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
// crates/gpui-d3rs/src/contour/mod.rs
//! Contour generation module
//!
//! This module provides functions for generating contour lines and density estimation,
//! inspired by d3-contour.
//!
//! # Features
//!
//! - **Marching Squares**: Generate contour polygons from a 2D grid
//! - **Density Estimation**: Kernel density estimation for 2D point clouds
//! - **Threshold Generation**: Automatic threshold calculation
//!
//! # Example
//!
//! ```rust
//! use lace_viz::d3::contour::{contours, ContourGenerator};
//!
//! // Create a simple 3x3 grid
//! let values = vec![
//!     0.0, 0.0, 0.0,
//!     0.0, 1.0, 0.0,
//!     0.0, 0.0, 0.0,
//! ];
//!
//! let contour_gen = ContourGenerator::new(3, 3);
//! let result = contour_gen.contour(&values, 0.5);
//! ```

mod density;
mod marching_squares;
mod thresholds;
mod point;

pub use point::Point;

pub use density::{
    DensityError, DensityEstimator, KernelType, density_2d, epanechnikov_kernel, gaussian_kernel,
    try_density_2d,
};
pub use marching_squares::{
    Contour, ContourBand, ContourGenerator, ContourRing, ContourRingError, contour, contours,
};
pub use thresholds::{threshold_freedman_diaconis, threshold_scott, threshold_sturges};
