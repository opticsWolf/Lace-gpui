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
// crates/gpui-d3rs/src/scale/traits.rs
//! Core scale trait definitions

/// Core trait for all scales that map from domain to range
///
/// Scales provide bidirectional mapping between data space (domain) and
/// visual space (range), along with utility functions for tick generation.
pub trait Scale<Domain, Range> {
    /// Map a domain value to a range value
    ///
    /// # Example
    ///
    /// ```
    /// use lace_viz::d3::scale::{LinearScale, Scale};
    ///
    /// let scale = LinearScale::new().domain(0.0, 100.0).range(0.0, 500.0);
    /// assert_eq!(scale.scale(50.0), 250.0);
    /// ```
    fn scale(&self, value: Domain) -> Range;

    /// Inverse mapping from range to domain
    ///
    /// Returns `None` if the scale doesn't support inversion or if the
    /// value is outside the valid range.
    fn invert(&self, value: Range) -> Option<Domain>;

    /// Generate approximately `count` tick values for the domain
    ///
    /// The actual number of ticks may differ to ensure nice, round numbers.
    fn ticks(&self, count: usize) -> Vec<Domain>;

    /// Get the domain extent
    fn domain(&self) -> (Domain, Domain);

    /// Get the range extent
    fn range(&self) -> (Range, Range);
}
