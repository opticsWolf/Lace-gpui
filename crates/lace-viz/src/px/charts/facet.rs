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
// crates/gpui-px/src/express/three_d_facets.rs (FacetGrid layout and validation)
//! Pure small-multiples (facet grid) layout.

use crate::px::ChartError;
use crate::px::layout::{
    FrameLayout, FrameRequest, Rect, layout_frame,
};

/// One cell in a facet grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FacetCellLayout {
    /// Row index.
    pub row: usize,
    /// Column index.
    pub col: usize,
    /// Cell rectangle in local pixels.
    pub rect: Rect,
}

/// Pure layout of a facet grid.
#[derive(Clone, Debug)]
pub struct FacetLayout {
    /// Outer frame (title and margins).
    pub frame: FrameLayout,
    /// Cell rectangles in row-major order.
    pub cells: Vec<FacetCellLayout>,
}

/// Lays out a `rows`×`cols` facet grid inside `width`×`height`.
pub fn layout_facets(
    rows: usize,
    cols: usize,
    gap: f32,
    width: f32,
    height: f32,
    title: Option<&str>,
) -> Result<FacetLayout, ChartError> {
    if rows == 0 || cols == 0 {
        return Err(ChartError::invalid(
            "facet_grid",
            "rows and cols must both be at least 1",
        ));
    }
    if !gap.is_finite() || gap < 0.0 {
        return Err(ChartError::invalid(
            "facet_grid",
            "gap must be finite and non-negative",
        ));
    }
    if width <= 0.0 || height <= 0.0 || !width.is_finite() || !height.is_finite() {
        return Err(ChartError::InvalidSize {
            reason: "facet grid width and height must be positive",
        });
    }
    let mut frame = layout_frame(FrameRequest::new(width, height).labels(title, None, None));
    let plot = frame.plot;
    let rows_f = rows as f32;
    let cols_f = cols as f32;
    let cell_w = ((plot.width - gap * (cols_f - 1.0)) / cols_f).max(0.0);
    let cell_h = ((plot.height - gap * (rows_f - 1.0)) / rows_f).max(0.0);
    let mut cells = Vec::with_capacity(rows * cols);
    for row in 0..rows {
        for col in 0..cols {
            cells.push(FacetCellLayout {
                row,
                col,
                rect: Rect::new(
                    plot.x + col as f32 * (cell_w + gap),
                    plot.y + row as f32 * (cell_h + gap),
                    cell_w,
                    cell_h,
                ),
            });
        }
    }
    // Keep frame.plot as the union plot area for callers that want it.
    frame.annotations.clear();
    Ok(FacetLayout { frame, cells })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facet_grid_splits_the_plot_area() {
        let layout = layout_facets(2, 3, 8.0, 420.0, 260.0, Some("Facets")).unwrap();
        assert_eq!(layout.cells.len(), 6);
        let cell = layout.cells[0].rect;
        let next = layout.cells[1].rect;
        assert!((next.x - (cell.right() + 8.0)).abs() < 0.01);
        assert!((layout.cells[3].rect.y - (cell.bottom() + 8.0)).abs() < 0.01);
        assert!(cell.width > 0.0 && cell.height > 0.0);
        assert!(layout_facets(0, 2, 4.0, 100.0, 100.0, None).is_err());
        assert!(layout_facets(1, 1, -1.0, 100.0, 100.0, None).is_err());
    }
}
