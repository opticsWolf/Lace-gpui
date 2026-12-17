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
// crates/gpui-profiler/src/global.rs and crates/gpui-profiler/src/alloc_count.rs
//! Allocation counting for the vendored allocation-contract tests.
//!
//! Only the subset those tests use travels here: [`AllocSnapshot`],
//! [`AllocationBudget`] and [`AllocProbe`]. Upstream's labelled-series export
//! (`LabeledAllocSample`, `samples_to_csv`, `samples_to_chrome_trace`) and its
//! `ThreadAllocProbe` stayed behind, and the `global-allocator` feature is
//! always on: a test-support module has no zero-overhead mode to preserve.
//!
//! Counters are process-wide, so a test measures a delta only after warming
//! up caches and waiting for `libtest`'s own bookkeeping to settle.

// Rust guideline compliant 2026-02-21

use stats_alloc::{INSTRUMENTED_SYSTEM, Stats, StatsAlloc};
use std::alloc::System;

/// Counts every heap allocation in this test binary.
#[global_allocator]
static GLOBAL: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

/// A point-in-time snapshot of allocation counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AllocSnapshot {
    /// Bytes allocated since the counting allocator was installed.
    pub bytes: usize,
    /// Allocation calls since the counting allocator was installed.
    ///
    /// This folds plain allocations and reallocations together; use
    /// [`AllocSnapshot::reallocs`] and [`AllocSnapshot::allocs`] to tell them
    /// apart.
    pub count: usize,
    /// Reallocation calls since the counting allocator was installed.
    ///
    /// Always `<= count`. Split out so growth-driven reallocations (for
    /// example `Vec` regrowth) can be distinguished from fresh allocations.
    pub reallocs: usize,
}

impl AllocSnapshot {
    /// Capture the current allocation counters.
    #[must_use]
    pub fn now() -> Self {
        Self::from_stats(GLOBAL.stats())
    }

    /// Number of plain (non-reallocation) calls in this snapshot or delta.
    #[must_use]
    pub const fn allocs(self) -> usize {
        self.count.saturating_sub(self.reallocs)
    }

    fn from_stats(stats: Stats) -> Self {
        // stats_alloc already includes positive realloc growth in
        // `bytes_allocated`; `bytes_reallocated` is the net diagnostic delta.
        Self {
            bytes: stats.bytes_allocated,
            count: stats.allocations.saturating_add(stats.reallocations),
            reallocs: stats.reallocations,
        }
    }

    /// Difference between two snapshots, saturating at zero per field.
    const fn delta_between(now: Self, baseline: Self) -> Self {
        Self {
            bytes: now.bytes.saturating_sub(baseline.bytes),
            count: now.count.saturating_sub(baseline.count),
            reallocs: now.reallocs.saturating_sub(baseline.reallocs),
        }
    }

    /// Difference between two snapshots.
    pub fn delta_since(start: Self) -> Self {
        let now = Self::now();
        Self::delta_between(now, start)
    }
}

/// A named upper bound for allocations in a warmed-up operation.
///
/// Budgets make allocation expectations executable instead of leaving them as
/// benchmark comments. Callers should warm caches and reserve reusable buffers
/// before taking the starting snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocationBudget {
    /// Stable operation name used in assertion failures and QA reports.
    pub operation: &'static str,
    /// Maximum allocation/reallocation calls allowed by the operation.
    pub max_count: usize,
    /// Maximum newly allocated bytes allowed by the operation.
    pub max_bytes: usize,
}

impl AllocationBudget {
    /// Require a fully allocation-free steady-state operation.
    pub const fn zero(operation: &'static str) -> Self {
        Self {
            operation,
            max_count: 0,
            max_bytes: 0,
        }
    }

    /// Construct an explicit allocation budget.
    pub const fn new(operation: &'static str, max_count: usize, max_bytes: usize) -> Self {
        Self {
            operation,
            max_count,
            max_bytes,
        }
    }

    /// Return whether an instrumented allocation delta is within this budget.
    #[must_use]
    pub const fn contains(self, measured: AllocSnapshot) -> bool {
        measured.count <= self.max_count && measured.bytes <= self.max_bytes
    }

    /// Assert that a measured allocation delta is within this budget.
    #[track_caller]
    pub fn assert_contains(self, measured: AllocSnapshot) {
        assert!(
            self.contains(measured),
            "allocation budget '{}' exceeded: measured {} calls/{} bytes, allowed {} calls/{} bytes",
            self.operation,
            measured.count,
            measured.bytes,
            self.max_count,
            self.max_bytes
        );
    }
}

/// Helper for measuring allocations around a block of work.
///
/// `sample` returns the allocation delta since the last sample or reset.
pub struct AllocProbe {
    baseline: AllocSnapshot,
    /// Most recent label passed to [`AllocProbe::sample`].
    last_label: Option<&'static str>,
    /// High-water mark of per-sample `bytes` deltas since creation or the
    /// last [`AllocProbe::reset_peak`] call. Survives [`AllocProbe::reset`].
    peak_bytes: usize,
}

impl Default for AllocProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl AllocProbe {
    /// Create a new probe with the current counter values as the baseline.
    pub fn new() -> Self {
        Self {
            baseline: AllocSnapshot::now(),
            last_label: None,
            peak_bytes: 0,
        }
    }

    /// Reset the baseline to the current counter values.
    ///
    /// Does not clear the peak; call [`AllocProbe::reset_peak`] for that.
    pub fn reset(&mut self) {
        self.baseline = AllocSnapshot::now();
    }

    /// Return the allocation delta since the last sample or reset.
    ///
    /// The label must be `'static` (a string literal at every call site) so
    /// recording it performs no allocation and never pollutes the counters
    /// being measured.
    pub fn sample(&mut self, label: &'static str) -> AllocSnapshot {
        self.last_label = Some(label);
        let now = AllocSnapshot::now();
        let delta = AllocSnapshot::delta_between(now, self.baseline);
        self.baseline = now;
        self.peak_bytes = self.peak_bytes.max(delta.bytes);
        delta
    }

    /// Most recent label passed to [`AllocProbe::sample`], if any.
    #[must_use]
    pub const fn last_label(&self) -> Option<&'static str> {
        self.last_label
    }

    /// High-water mark of per-sample `bytes` deltas since creation or the
    /// last [`AllocProbe::reset_peak`] call.
    #[must_use]
    pub const fn peak_bytes(&self) -> usize {
        self.peak_bytes
    }

    /// Clear the high-water mark tracked by [`AllocProbe::peak_bytes`].
    pub fn reset_peak(&mut self) {
        self.peak_bytes = 0;
    }
}
