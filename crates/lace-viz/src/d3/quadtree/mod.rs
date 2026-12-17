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
// crates/gpui-d3rs/src/quadtree/mod.rs
//! `QuadTree` module for spatial indexing (d3-quadtree inspired)
//!
//! This module provides a quadtree data structure for efficient 2D spatial queries.
//! Quadtrees recursively subdivide 2D space into four quadrants, enabling O(log n)
//! nearest neighbor searches and range queries.
//!
//! # Features
//!
//! - **Spatial Indexing**: Fast insertion and lookup of 2D points
//! - **Nearest Neighbor Search**: Find closest point to any location
//! - **Range Queries**: Find all points within a radius
//! - **Tree Traversal**: Visit nodes in pre-order or post-order
//! - **Checked Input APIs**: `try_from_data`, `try_add`, and `try_add_all`
//!   report non-finite coordinates without mutating the tree
//!
//! # Example
//!
//! ```rust
//! use lace_viz::d3::quadtree::QuadTree;
//!
//! // Create a quadtree with some points
//! let points = vec![(0.0, 0.0), (1.0, 1.0), (2.0, 2.0), (3.0, 3.0)];
//! let tree = QuadTree::from_data(&points, |p| p.0, |p| p.1);
//!
//! // Find nearest point to (1.5, 1.5)
//! if let Some(point) = tree.find(1.5, 1.5, None) {
//!     println!("Nearest point: {:?}", point);
//! }
//! ```
//!
//! Use `QuadTree::try_from_data` when input may come from users or external
//! files and NaN/infinite coordinates should be treated as recoverable errors.

mod extent;
mod quad_node;
mod quad_point;
mod quad_tree;

pub use extent::*;
pub use quad_node::*;
pub use quad_point::*;
pub use quad_tree::*;
