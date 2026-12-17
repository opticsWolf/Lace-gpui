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
// crates/gpui-d3rs/src/delaunay/{mod.rs,voronoi.rs}
//! Delaunay triangulation and clipped Voronoi cells.
//!
//! The triangulation is delegated to `delaunator`, the same kernel upstream's
//! `math-delaunay` wrapper uses. Voronoi cells are computed directly as the
//! intersection of the perpendicular-bisector half-planes of every other seed
//! with the clipping rectangle, which keeps the helper small and deterministic
//! (and also works for collinear or duplicate seeds).

use delaunator::{EMPTY, Point, triangulate};
use std::fmt;

/// Recoverable errors for checked Delaunay and Voronoi operations.
#[derive(Debug, Clone, PartialEq)]
pub enum DelaunayError {
    /// Input points must have finite coordinates before triangulation.
    NonFinitePointCoordinate {
        /// Index of the offending point.
        index: usize,
        /// Coordinate name (`x` or `y`).
        coordinate: &'static str,
        /// Offending coordinate value.
        value: f64,
    },
    /// Voronoi clipping bounds must be finite.
    NonFiniteVoronoiBound {
        /// Coordinate name (`x0`, `y0`, `x1` or `y1`).
        coordinate: &'static str,
        /// Offending bound value.
        value: f64,
    },
    /// Voronoi clipping bounds must be ordered `min <= max` on each axis.
    ReversedVoronoiBounds {
        /// Axis name (`x` or `y`).
        axis: &'static str,
        /// Lower bound.
        min: f64,
        /// Upper bound.
        max: f64,
    },
}

impl fmt::Display for DelaunayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinitePointCoordinate {
                index,
                coordinate,
                value,
            } => write!(
                f,
                "delaunay point coordinate {coordinate} at index {index} is not finite: {value}"
            ),
            Self::NonFiniteVoronoiBound { coordinate, value } => write!(
                f,
                "delaunay Voronoi bound coordinate {coordinate} is not finite: {value}"
            ),
            Self::ReversedVoronoiBounds { axis, min, max } => write!(
                f,
                "delaunay Voronoi {axis} bounds are reversed: {min} > {max}"
            ),
        }
    }
}

impl std::error::Error for DelaunayError {}

/// A validated 2D Delaunay triangulation.
#[derive(Clone, Debug)]
pub struct Delaunay {
    points: Vec<(f64, f64)>,
    triangles: Vec<usize>,
    halfedges: Vec<usize>,
    hull: Vec<usize>,
}

impl Delaunay {
    /// Triangulates `points` after validating that all coordinates are finite.
    pub fn try_new(points: &[(f64, f64)]) -> Result<Self, DelaunayError> {
        for (index, &(x, y)) in points.iter().enumerate() {
            if !x.is_finite() {
                return Err(DelaunayError::NonFinitePointCoordinate {
                    index,
                    coordinate: "x",
                    value: x,
                });
            }
            if !y.is_finite() {
                return Err(DelaunayError::NonFinitePointCoordinate {
                    index,
                    coordinate: "y",
                    value: y,
                });
            }
        }
        let input: Vec<Point> = points
            .iter()
            .map(|&(x, y)| Point { x, y })
            .collect();
        let triangulation = triangulate(&input);
        Ok(Self {
            points: points.to_vec(),
            triangles: triangulation.triangles,
            halfedges: triangulation.halfedges,
            hull: triangulation.hull,
        })
    }

    /// Number of input points.
    #[must_use]
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether there are no input points.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Input points as `(x, y)` tuples.
    #[must_use]
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Convex hull point indices.
    #[must_use]
    pub fn hull(&self) -> &[usize] {
        &self.hull
    }

    /// Iterates over unique Delaunay edges as `(from, to)` point indices.
    pub fn edges(&self) -> Vec<(usize, usize)> {
        let mut edges = Vec::new();
        for edge in 0..self.halfedges.len() {
            let twin = self.halfedges[edge];
            if twin == EMPTY || edge < twin {
                let from = self.triangles[edge];
                let to = if twin == EMPTY {
                    self.triangles[next_halfedge(edge)]
                } else {
                    self.triangles[twin]
                };
                if from < self.points.len() && to < self.points.len() {
                    edges.push((from, to));
                }
            }
        }
        if edges.is_empty() && self.points.len() >= 2 {
            let mut order: Vec<usize> = (0..self.points.len()).collect();
            order.sort_by(|&a, &b| {
                self.points[a]
                    .partial_cmp(&self.points[b])
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            edges.extend(order.windows(2).map(|pair| (pair[0], pair[1])));
        }
        edges
    }

    /// Builds clipped Voronoi cells for the given `[x0, y0, x1, y1]` bounds.
    pub fn try_voronoi(&self, bounds: [f64; 4]) -> Result<Voronoi, DelaunayError> {
        let names = ["x0", "y0", "x1", "y1"];
        for (value, name) in bounds.iter().zip(names) {
            if !value.is_finite() {
                return Err(DelaunayError::NonFiniteVoronoiBound {
                    coordinate: name,
                    value: *value,
                });
            }
        }
        if bounds[0] > bounds[2] {
            return Err(DelaunayError::ReversedVoronoiBounds {
                axis: "x",
                min: bounds[0],
                max: bounds[2],
            });
        }
        if bounds[1] > bounds[3] {
            return Err(DelaunayError::ReversedVoronoiBounds {
                axis: "y",
                min: bounds[1],
                max: bounds[3],
            });
        }
        let bounds_rect = [
            (bounds[0], bounds[1]),
            (bounds[2], bounds[1]),
            (bounds[2], bounds[3]),
            (bounds[0], bounds[3]),
        ];
        let mut cells = Vec::with_capacity(self.points.len());
        for (index, &seed) in self.points.iter().enumerate() {
            let mut polygon = bounds_rect.to_vec();
            for (other_index, &other) in self.points.iter().enumerate() {
                if other_index == index {
                    continue;
                }
                let dx = other.0 - seed.0;
                let dy = other.1 - seed.1;
                if dx * dx + dy * dy <= f64::EPSILON * f64::EPSILON {
                    if other_index < index {
                        polygon.clear();
                        break;
                    }
                    continue;
                }
                let midpoint = ((seed.0 + other.0) * 0.5, (seed.1 + other.1) * 0.5);
                let offset = dx * midpoint.0 + dy * midpoint.1;
                polygon = clip_half_plane(&polygon, dx, dy, offset);
                if polygon.len() < 3 {
                    break;
                }
            }
            if polygon.len() >= 3 && polygon_area(&polygon).abs() > 1e-9 {
                cells.push(Some(polygon));
            } else {
                cells.push(None);
            }
        }
        Ok(Voronoi { bounds, cells })
    }
}

fn next_halfedge(edge: usize) -> usize {
    if edge % 3 == 2 { edge - 2 } else { edge + 1 }
}

fn clip_half_plane(
    polygon: &[(f64, f64)],
    nx: f64,
    ny: f64,
    offset: f64,
) -> Vec<(f64, f64)> {
    if polygon.is_empty() {
        return Vec::new();
    }
    let value = |point: (f64, f64)| nx * point.0 + ny * point.1 - offset;
    let mut out = Vec::with_capacity(polygon.len() + 1);
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let va = value(a);
        let vb = value(b);
        let a_inside = va <= 1e-9;
        let b_inside = vb <= 1e-9;
        if a_inside {
            out.push(a);
        }
        if a_inside != b_inside {
            let denom = va - vb;
            if denom.abs() > f64::EPSILON {
                let t = (va / denom).clamp(0.0, 1.0);
                out.push((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)));
            }
        }
    }
    out
}

fn polygon_area(polygon: &[(f64, f64)]) -> f64 {
    let mut sum = 0.0;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        sum += a.0 * b.1 - b.0 * a.1;
    }
    sum * 0.5
}

/// A clipped Voronoi diagram.
#[derive(Clone, Debug)]
pub struct Voronoi {
    bounds: [f64; 4],
    cells: Vec<Option<Vec<(f64, f64)>>>,
}

impl Voronoi {
    /// Clipping bounds `[x0, y0, x1, y1]`.
    #[must_use]
    pub fn bounds(&self) -> [f64; 4] {
        self.bounds
    }

    /// Number of seeds (including seeds whose cell was empty).
    #[must_use]
    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }

    /// Clipped polygon for cell `index`.
    #[must_use]
    pub fn cell_polygon(&self, index: usize) -> Option<&[(f64, f64)]> {
        self.cells.get(index).and_then(|cell| cell.as_deref())
    }

    /// Iterates over clipped cells together with their seed indices.
    pub fn indexed_cell_polygons(&self) -> impl Iterator<Item = (usize, &[(f64, f64)])> {
        self.cells
            .iter()
            .enumerate()
            .filter_map(|(index, cell)| cell.as_deref().map(|polygon| (index, polygon)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_finite_points_and_bad_bounds() {
        assert!(Delaunay::try_new(&[(0.0, f64::NAN)]).is_err());
        let delaunay = Delaunay::try_new(&[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)]).unwrap();
        assert!(delaunay.try_voronoi([0.0, 0.0, f64::INFINITY, 1.0]).is_err());
        assert!(delaunay.try_voronoi([2.0, 0.0, 1.0, 1.0]).is_err());
        assert!(delaunay.try_voronoi([0.0, 3.0, 1.0, 1.0]).is_err());
    }

    #[test]
    fn triangle_edges_and_voronoi_cells_cover_bounds() {
        let points = [(2.0, 2.0), (8.0, 2.0), (5.0, 8.0)];
        let delaunay = Delaunay::try_new(&points).unwrap();
        let edges = delaunay.edges();
        assert_eq!(edges.len(), 3);
        let voronoi = delaunay.try_voronoi([0.0, 0.0, 10.0, 10.0]).unwrap();
        assert_eq!(voronoi.cell_count(), 3);
        let cells: Vec<_> = voronoi.indexed_cell_polygons().collect();
        assert_eq!(cells.len(), 3);
        for &(index, polygon) in &cells {
            assert!(polygon.len() >= 3);
            let seed = points[index];
            assert!(point_in_polygon(seed, polygon));
            for corner in polygon {
                assert!(corner.0 >= -1e-6 && corner.0 <= 10.0 + 1e-6);
                assert!(corner.1 >= -1e-6 && corner.1 <= 10.0 + 1e-6);
            }
        }
        let total_area: f64 = cells
            .iter()
            .map(|(_, polygon)| polygon_area(polygon))
            .sum();
        assert!((total_area - 100.0).abs() < 1e-6);
    }

    #[test]
    fn single_collinear_and_duplicate_seeds_are_supported() {
        let single = Delaunay::try_new(&[(4.0, 5.0)]).unwrap();
        let voronoi = single.try_voronoi([0.0, 0.0, 10.0, 10.0]).unwrap();
        assert_eq!(voronoi.cell_polygon(0).unwrap().len(), 4);
        let collinear = Delaunay::try_new(&[(1.0, 1.0), (9.0, 1.0), (5.0, 1.0)]).unwrap();
        assert_eq!(collinear.edges().len(), 2);
        let voronoi = collinear.try_voronoi([0.0, 0.0, 10.0, 10.0]).unwrap();
        assert!(voronoi.cell_polygon(0).is_some());
        assert!(voronoi.cell_polygon(2).is_some());
        let duplicate = Delaunay::try_new(&[(1.0, 1.0), (1.0, 1.0)]).unwrap();
        let voronoi = duplicate.try_voronoi([0.0, 0.0, 2.0, 2.0]).unwrap();
        assert!(voronoi.cell_polygon(0).is_some());
        assert!(voronoi.cell_polygon(1).is_none());
    }

    fn point_in_polygon(point: (f64, f64), polygon: &[(f64, f64)]) -> bool {
        let mut sign = 0.0;
        for index in 0..polygon.len() {
            let a = polygon[index];
            let b = polygon[(index + 1) % polygon.len()];
            let cross = (b.0 - a.0) * (point.1 - a.1) - (b.1 - a.1) * (point.0 - a.0);
            if cross.abs() > 1e-9 {
                if sign == 0.0 {
                    sign = cross.signum();
                } else if sign != cross.signum() {
                    return false;
                }
            }
        }
        true
    }
}
