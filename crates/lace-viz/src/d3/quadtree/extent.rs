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
// crates/gpui-d3rs/src/quadtree/extent.rs
/// Extent (bounding box) of the quadtree
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    /// Minimum x coordinate
    pub x0: f64,
    /// Minimum y coordinate
    pub y0: f64,
    /// Maximum x coordinate
    pub x1: f64,
    /// Maximum y coordinate
    pub y1: f64,
}

impl Extent {
    /// Create a new extent
    pub fn new(x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// Create an extent that covers both extents
    pub fn union(&self, other: &Extent) -> Extent {
        Extent {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    /// Width of the extent
    pub fn width(&self) -> f64 {
        self.x1 - self.x0
    }

    /// Height of the extent
    pub fn height(&self) -> f64 {
        self.y1 - self.y0
    }

    /// Check if a point is within the extent
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
}
