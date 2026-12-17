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
// crates/gpui-d3rs/src/contour/marching_squares/contour.rs
use super::contour_generator::ContourGenerator;
use super::contour_ring::ContourRing;

/// A contour at a specific threshold value.
#[derive(Debug, Clone)]
pub struct Contour {
    /// The threshold value for this contour
    pub value: f64,
    /// The outer ring of the contour
    pub coordinates: Vec<ContourRing>,
}

impl Contour {
    /// Create a new contour.
    pub fn new(value: f64) -> Self {
        Self {
            value,
            coordinates: Vec::new(),
        }
    }

    /// Add a ring to this contour.
    pub fn add_ring(&mut self, ring: ContourRing) {
        self.coordinates.push(ring);
    }
}

/// Generate contours at multiple threshold values.
///
/// # Example
///
/// ```
/// use lace_viz::d3::contour::contours;
///
/// let values = vec![
///     0.0, 0.0, 0.0,
///     0.0, 1.0, 0.0,
///     0.0, 0.0, 0.0,
/// ];
///
/// let thresholds = vec![0.25, 0.5, 0.75];
/// let result = contours(&values, 3, 3, &thresholds);
/// assert_eq!(result.len(), 3);
/// ```
pub fn contours(values: &[f64], width: usize, height: usize, thresholds: &[f64]) -> Vec<Contour> {
    ContourGenerator::new(width, height).contours(values, thresholds)
}

/// Generate a single contour at a threshold value.
///
/// # Example
///
/// ```
/// use lace_viz::d3::contour::contour;
///
/// let values = vec![
///     0.0, 0.0, 0.0,
///     0.0, 1.0, 0.0,
///     0.0, 0.0, 0.0,
/// ];
///
/// let result = contour(&values, 3, 3, 0.5);
/// assert_eq!(result.value, 0.5);
/// ```
pub fn contour(values: &[f64], width: usize, height: usize, threshold: f64) -> Contour {
    ContourGenerator::new(width, height).contour(values, threshold)
}
