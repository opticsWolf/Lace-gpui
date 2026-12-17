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
// crates/gpui-d3rs/src/contour/marching_squares/contour_segment.rs
use crate::d3::contour::Point;

/// A single independent contour line segment at a specific threshold value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContourSegment {
    /// The threshold value for this contour segment
    pub value: f64,
    /// Start point in output coordinates
    pub start: Point,
    /// End point in output coordinates
    pub end: Point,
}

impl ContourSegment {
    /// Create a new contour segment.
    pub fn new(value: f64, start: Point, end: Point) -> Self {
        Self { value, start, end }
    }
}
