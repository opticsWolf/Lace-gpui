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
// crates/gpui-scene3d/tests/grid_dimensions.rs
//! Singleton-dimension grids must render their explicit cell topology.

// Rust guideline compliant 2026-02-21

use lace_viz::mesh::{CellType, Cells, DataSet, Field};
use lace_viz::scene3d::{Actor, Camera, Frame, Projection, Scene, TransferFunction};

const SIZE: u32 = 64;

fn exercise(mut draw: impl FnMut(&Scene, &Camera) -> Frame) {
    for dims in [
        [3, 3, 1],
        [3, 1, 3],
        [1, 3, 3],
        [3, 1, 1],
        [1, 3, 1],
        [1, 1, 3],
        [1, 1, 1],
    ] {
        let data = DataSet::structured_grid("generated", dims, [0.0; 3], [1.0; 3]).unwrap();
        let dimension = dims.iter().filter(|&&n| n > 1).count();
        let cells = match dimension {
            0 => Cells::from_cells(&[(CellType::Vertex, &[0])]),
            1 => Cells::lines(&[[0, 1], [1, 2]]),
            2 => Cells::from_cells(&[
                (CellType::Quad, &[0, 1, 4, 3]),
                (CellType::Quad, &[1, 2, 5, 4]),
                (CellType::Quad, &[3, 4, 7, 6]),
                (CellType::Quad, &[4, 5, 8, 7]),
            ]),
            _ => unreachable!(),
        };
        let reference = DataSet::new("explicit", data.positions.clone(), cells);
        let make = |data: DataSet| {
            let field = Field::scalar("p", vec![0.5; data.point_count()]);
            let mut scene = Scene::new().with_actor(
                Actor::new(data.with_field(field))
                    .coloured_by("p", TransferFunction::viridis([0.0, 1.0])),
            );
            scene.background = [0.0; 4];
            scene
        };
        let camera = Camera {
            target: data.bounds().unwrap().center(),
            azimuth: 0.7,
            elevation: 0.4,
            distance: 5.0,
            projection: Projection::Orthographic { half_height: 2.5 },
            near: 0.1,
            far: 20.0,
        };
        let actual = draw(&make(data), &camera);
        let expected = draw(&make(reference), &camera);
        assert_eq!(actual.rgba.len(), expected.rgba.len());
        let differences = actual
            .rgba
            .iter()
            .zip(&expected.rgba)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(
            differences, 0,
            "grid topology rendered differently from explicit cells: {dims:?}"
        );
        assert!(
            actual.rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
            "grid disappeared: {dims:?}"
        );
    }
}

#[test]
fn software_renders_grid_planes_lines_and_vertices() {
    exercise(|scene, camera| lace_viz::scene3d::render(scene, camera, SIZE, SIZE).unwrap());
}
