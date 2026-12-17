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
// crates/gpui-d3rs/src/scale/mod.rs
//! Continuous and categorical scales for mapping data domains to visual ranges.

/// `f64::clamp` that never panics: `clamp` asserts `min <= max` and
/// non-NaN bounds, but scale domains can be NaN (e.g. extent of an
/// all-NaN field). Non-finite bounds mean "do not clamp" — the value
/// flows through and downstream arithmetic yields NaN, which
/// renderers already skip.
pub(crate) fn clamp_to_finite_bounds(value: f64, a: f64, b: f64) -> f64 {
    let lo = a.min(b);
    let hi = a.max(b);
    if lo.is_finite() && hi.is_finite() {
        value.clamp(lo, hi)
    } else {
        value
    }
}

mod linear;
mod log;
mod ordinal;
mod ticks;
mod traits;

pub use linear::LinearScale;
pub use log::LogScale;
pub use ordinal::{BandScale, OrdinalScale, PointScale};
pub use ticks::{generate_linear_ticks, generate_log_ticks, nice_number};
pub use traits::Scale;
