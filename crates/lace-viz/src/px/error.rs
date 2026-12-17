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
// Adapted from gpui-toolkit (a2831b8cab29059415798b297578ebef9463d5df):
// crates/gpui-px/src/error.rs and crates/gpui-px/src/lib/validate.rs
//! Validation errors for the pure `px`-style chart builders.

use thiserror::Error;

/// Why a chart could not be built or laid out.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ChartError {
    /// A required data array is empty.
    #[error("chart data is empty: {field}")]
    EmptyData {
        /// Name of the empty field.
        field: &'static str,
    },
    /// Two arrays that must align have different lengths.
    #[error("data length mismatch: {x_field} has {x_len}, {y_field} has {y_len}")]
    LengthMismatch {
        /// Name of the first field.
        x_field: &'static str,
        /// Name of the second field.
        y_field: &'static str,
        /// Length of the first field.
        x_len: usize,
        /// Length of the second field.
        y_len: usize,
    },
    /// A value is invalid for the requested chart.
    #[error("invalid chart data in {field}: {reason}")]
    InvalidData {
        /// Name of the offending field.
        field: &'static str,
        /// Why the value was rejected.
        reason: &'static str,
    },
    /// The requested canvas size is not drawable.
    #[error("invalid chart size: {reason}")]
    InvalidSize {
        /// Why the size was rejected.
        reason: &'static str,
    },
    /// A builder still needs one of its data accessors.
    #[error("missing data accessor: {0}")]
    MissingAccessor(&'static str),
}

impl ChartError {
    /// Convenience constructors keep the validation call sites short.
    pub(crate) fn invalid(field: &'static str, reason: &'static str) -> Self {
        Self::InvalidData { field, reason }
    }
}
