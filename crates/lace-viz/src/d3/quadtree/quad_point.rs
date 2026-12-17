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
// crates/gpui-d3rs/src/quadtree/quad_point.rs
/// A point stored in the quadtree with its original data
#[derive(Debug, Clone)]
pub struct QuadPoint<T> {
    /// X coordinate
    pub x: f64,
    /// Y coordinate
    pub y: f64,
    /// Original data
    pub data: T,
    /// Next point in the same leaf (for coincident points)
    pub next: Option<Box<QuadPoint<T>>>,
}

impl<T> QuadPoint<T> {
    /// Create a new quadtree point
    pub fn new(x: f64, y: f64, data: T) -> Self {
        Self {
            x,
            y,
            data,
            next: None,
        }
    }
}

impl<T> Drop for QuadPoint<T> {
    fn drop(&mut self) {
        // Iteratively unlink coincident-point chains so dropping hundreds of
        // thousands of coincident points runs in O(1) stack space.
        let mut current = self.next.take();
        while let Some(mut boxed) = current {
            current = boxed.next.take();
        }
    }
}
