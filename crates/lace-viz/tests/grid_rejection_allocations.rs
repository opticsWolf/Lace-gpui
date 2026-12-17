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
// crates/gpui-mesh/tests/grid_rejection_allocations.rs
//! Invalid layouts must be rejected before grid-array reservations.

#![cfg(not(target_family = "wasm"))]

// Rust guideline compliant 2026-02-21

use lace_viz::mesh::{DataSet, GridBuildLimits, MeshError};
mod support;

use support::AllocProbe;

#[test]
fn oversized_and_zero_budget_requests_do_not_allocate_grid_arrays() {
    for dims in [[usize::MAX, 2, 2], [256; 3]] {
        let mut probe = AllocProbe::new();
        let result = DataSet::structured_grid("reject", dims, [0.0; 3], [1.0; 3]);
        let allocation = probe.sample("grid-rejection");
        assert!(matches!(result, Err(MeshError::ResourceLimit { .. })));
        assert!(
            allocation.bytes <= 1024,
            "size rejection allocated {} bytes",
            allocation.bytes
        );
    }
    let tiny = GridBuildLimits {
        max_working_bytes: 0,
    };
    let mut probe = AllocProbe::new();
    let result = DataSet::rectilinear_grid_with_limits(
        "reject",
        &[0.0, 1.0],
        &[0.0, 1.0],
        &[0.0, 1.0],
        tiny,
    );
    let allocation = probe.sample("rectilinear-rejection");
    assert!(matches!(result, Err(MeshError::ResourceLimit { .. })));
    assert!(allocation.bytes <= 1024);
    let positions = vec![[0.0; 3]; 8];
    let mut probe = AllocProbe::new();
    let result = DataSet::curvilinear_grid_with_limits("reject", [2; 3], positions, tiny);
    let allocation = probe.sample("curvilinear-rejection");
    assert!(matches!(result, Err(MeshError::ResourceLimit { .. })));
    assert!(allocation.bytes <= 1024);
}
