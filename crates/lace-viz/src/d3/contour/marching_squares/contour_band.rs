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
// crates/gpui-d3rs/src/contour/marching_squares/contour_band.rs
use super::contour_ring::ContourRing;

/// A contour band representing the filled region between two threshold values.
#[derive(Debug, Clone)]
pub struct ContourBand {
    /// The lower threshold value
    pub lower: f64,
    /// The upper threshold value
    pub upper: f64,
    /// The polygons forming this band (outer rings and holes)
    pub polygons: Vec<ContourRing>,
}

impl ContourBand {
    /// Create a new contour band.
    pub fn new(lower: f64, upper: f64) -> Self {
        Self {
            lower,
            upper,
            polygons: Vec::new(),
        }
    }

    /// Get the midpoint value of this band (for color interpolation).
    pub fn mid_value(&self) -> f64 {
        f64::midpoint(self.lower, self.upper)
    }
}
