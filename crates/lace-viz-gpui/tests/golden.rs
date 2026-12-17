//! Golden-image tests for the pure `px` layouts and the CPU 3D rasterizer.
//!
//! GPUI cannot paint custom elements offscreen without a real window, so the
//! 2D charts are rendered from their pure layout primitives by the small
//! deterministic software rasterizer in this file (fixed dark palette, fixed
//! 320×200 size, no text glyphs). The 3D surface and mesh goldens use the
//! deterministic CPU path of `lace_viz::scene3d::render`.
//!
//! Regenerate the committed PNGs under `tests/golden/` with:
//!
//! ```sh
//! UPDATE_GOLDEN=1 cargo test -p lace-viz-gpui --test golden
//! ```

use std::path::{Path, PathBuf};

use image::{ImageFormat, RgbaImage};
use lace_viz::px::{
    AreaModel, BarModel, BoxModel, ChartAnnotation, ChordModel, ColorScale, ContourModel,
    DensityContourModel, FrameLayout, HeatmapModel, HexbinModel, HierarchyInputNode,
    HistogramModel, IcicleModel, IsolineModel, LineModel, NetworkModel, PackModel, PieModel,
    PolarModel, Rect, RidgelineModel, SankeyModel, ScaleType, ScatterModel, SunburstModel,
    TreeModel, TreemapModel, TreemapNode, ViolinModel, VoronoiModel, area, bar, boxplot, chord,
    contour, dendrogram, density_contour, hexbin, histogram, heatmap, icicle, isoline,
    layout_facets, line, line3d, mesh_plot, network, pack, pie, radar, ridgeline, sankey, scatter,
    scatter3d, sunburst, surface3d, treemap, violin, voronoi,
};
use lace_viz::scene3d::render as render_scene;

enum GoldenChart {
    Line(LineModel),
    Scatter(ScatterModel),
    Bar(BarModel),
    Area(AreaModel),
    Histogram(HistogramModel),
    Heatmap(HeatmapModel),
    BoxPlot(BoxModel),
    Pie(PieModel),
    Contour(ContourModel),
    Isoline(IsolineModel),
    Treemap(TreemapModel),
    Facet(Box<GoldenFacet>),
    Violin(ViolinModel),
    Ridgeline(RidgelineModel),
    Polar(PolarModel),
    Hexbin(HexbinModel),
    DensityContour(DensityContourModel),
    Sunburst(SunburstModel),
    Icicle(IcicleModel),
    Pack(PackModel),
    Tree(TreeModel),
    Voronoi(VoronoiModel),
    Sankey(SankeyModel),
    Chord(ChordModel),
    Network(NetworkModel),
}

struct GoldenFacet {
    rows: usize,
    cols: usize,
    gap: f32,
    cells: Vec<GoldenFacetCell>,
}

struct GoldenFacetCell {
    row: usize,
    col: usize,
    model: Box<GoldenChart>,
}

const WIDTH: u32 = 320;
const HEIGHT: u32 = 200;

const BG: [u8; 4] = [22, 24, 30, 255];
const PANEL: [u8; 4] = [30, 33, 40, 255];
const GRID: [u8; 4] = [54, 59, 70, 255];
const AXIS: [u8; 4] = [112, 120, 134, 255];
const PALETTE: [[u8; 4]; 6] = [
    [86, 156, 214, 255],
    [242, 146, 82, 255],
    [106, 190, 128, 255],
    [198, 120, 221, 255],
    [229, 192, 96, 255],
    [88, 190, 190, 255],
];

fn theme_color(hex: u32, alpha: f32) -> [u8; 4] {
    [
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn series_color(hex: Option<u32>, index: usize, alpha: f32) -> [u8; 4] {
    let mut color = hex.map_or(PALETTE[index % PALETTE.len()], |h| theme_color(h, 1.0));
    color[3] = (f32::from(color[3]) * alpha.clamp(0.0, 1.0)).round() as u8;
    color
}

fn rgb_color(color: lace_viz::px::Rgb, alpha: f32) -> [u8; 4] {
    [
        color.r,
        color.g,
        color.b,
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 4]>,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![BG; (width * height) as usize],
        }
    }

    fn blend(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let index = (y as u32 * self.width + x as u32) as usize;
        let dst = &mut self.pixels[index];
        let a = f32::from(color[3]) / 255.0;
        for channel in 0..3 {
            dst[channel] = (f32::from(dst[channel]) * (1.0 - a)
                + f32::from(color[channel]) * a)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        dst[3] = 255;
    }

    fn rect(&mut self, rect: Rect, color: [u8; 4]) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let x0 = rect.x.floor() as i32;
        let y0 = rect.y.floor() as i32;
        let x1 = rect.right().ceil() as i32;
        let y1 = rect.bottom().ceil() as i32;
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend(x, y, color);
            }
        }
    }

    fn line(&mut self, from: [f32; 2], to: [f32; 2], color: [u8; 4], width: f32) {
        let half = (width.max(1.0) * 0.5).max(0.5);
        let x0 = (from[0].min(to[0]) - half).floor() as i32;
        let x1 = (from[0].max(to[0]) + half).ceil() as i32;
        let y0 = (from[1].min(to[1]) - half).floor() as i32;
        let y1 = (from[1].max(to[1]) + half).ceil() as i32;
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let len2 = dx * dx + dy * dy;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let px = x as f32 + 0.5 - from[0];
                let py = y as f32 + 0.5 - from[1];
                let t = if len2 <= f32::EPSILON {
                    0.0
                } else {
                    ((px * dx + py * dy) / len2).clamp(0.0, 1.0)
                };
                let cx = from[0] + dx * t;
                let cy = from[1] + dy * t;
                if (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) <= half {
                    self.blend(x, y, color);
                }
            }
        }
    }

    fn polyline(&mut self, points: &[[f32; 2]], color: [u8; 4], width: f32, close: bool) {
        if points.len() < 2 {
            return;
        }
        for pair in points.windows(2) {
            self.line(pair[0], pair[1], color, width);
        }
        if close {
            self.line(points[points.len() - 1], points[0], color, width);
        }
    }

    fn fill_polygon(&mut self, points: &[[f32; 2]], color: [u8; 4]) {
        if points.len() < 3 {
            return;
        }
        let min_y = points
            .iter()
            .map(|p| p[1])
            .fold(f32::INFINITY, f32::min)
            .floor() as i32;
        let max_y = points
            .iter()
            .map(|p| p[1])
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil() as i32;
        let min_x = points
            .iter()
            .map(|p| p[0])
            .fold(f32::INFINITY, f32::min)
            .floor() as i32;
        let max_x = points
            .iter()
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil() as i32;
        for y in min_y..=max_y {
            let scan_y = y as f32 + 0.5;
            let mut crossings = Vec::new();
            for index in 0..points.len() {
                let a = points[index];
                let b = points[(index + 1) % points.len()];
                if (a[1] <= scan_y && b[1] > scan_y) || (b[1] <= scan_y && a[1] > scan_y) {
                    let t = (scan_y - a[1]) / (b[1] - a[1]);
                    crossings.push(a[0] + (b[0] - a[0]) * t);
                }
            }
            crossings.sort_by(f32::total_cmp);
            for pair in crossings.as_chunks::<2>().0 {
                let x0 = pair[0].floor() as i32;
                let x1 = pair[1].ceil() as i32;
                for x in x0.max(min_x)..x1.min(max_x) {
                    if (x as f32 + 0.5) >= pair[0] && (x as f32 + 0.5) <= pair[1] {
                        self.blend(x, y, color);
                    }
                }
            }
        }
    }

    fn circle(&mut self, center: [f32; 2], radius: f32, color: [u8; 4]) {
        let x0 = (center[0] - radius).floor() as i32;
        let x1 = (center[0] + radius).ceil() as i32;
        let y0 = (center[1] - radius).floor() as i32;
        let y1 = (center[1] + radius).ceil() as i32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                if (x as f32 + 0.5 - center[0]).hypot(y as f32 + 0.5 - center[1]) <= radius {
                    self.blend(x, y, color);
                }
            }
        }
    }

    fn circle_outline(&mut self, center: [f32; 2], radius: f32, color: [u8; 4], width: f32) {
        let steps = 72usize;
        let points: Vec<[f32; 2]> = (0..steps)
            .map(|step| {
                let angle = std::f64::consts::TAU * step as f64 / steps as f64;
                [
                    center[0] + radius * angle.cos() as f32,
                    center[1] + radius * angle.sin() as f32,
                ]
            })
            .collect();
        self.polyline(&points, color, width, true);
    }

    fn blit(&mut self, child: &Canvas, offset: [f32; 2]) {
        let ox = offset[0] as i32;
        let oy = offset[1] as i32;
        for y in 0..child.height as i32 {
            for x in 0..child.width as i32 {
                let color = child.pixels[(y as u32 * child.width + x as u32) as usize];
                if color != BG {
                    self.blend(ox + x, oy + y, color);
                }
            }
        }
    }

    fn rgba(self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.pixels.len() * 4);
        for pixel in self.pixels {
            bytes.extend_from_slice(&pixel);
        }
        bytes
    }
}

fn draw_frame(canvas: &mut Canvas, frame: &FrameLayout, show_grid: bool) {
    let plot = frame.plot;
    canvas.rect(plot, PANEL);
    if plot.width <= 0.0 || plot.height <= 0.0 {
        return;
    }
    if show_grid {
        for tick in &frame.x_ticks {
            canvas.line(
                [tick.position, plot.y],
                [tick.position, plot.bottom()],
                GRID,
                1.0,
            );
        }
        for tick in &frame.y_ticks {
            canvas.line(
                [plot.x, tick.position],
                [plot.right(), tick.position],
                GRID,
                1.0,
            );
        }
    }
    canvas.line([plot.x, plot.y], [plot.x, plot.bottom()], AXIS, 1.0);
    canvas.line([plot.x, plot.bottom()], [plot.right(), plot.bottom()], AXIS, 1.0);
}

fn draw_colorbar(canvas: &mut Canvas, colorbar: Option<&lace_viz::px::ColorbarLayout>) {
    let Some(colorbar) = colorbar else {
        return;
    };
    for pair in colorbar.gradient.windows(2) {
        let (y0, c0) = pair[0];
        let (y1, _) = pair[1];
        let rect = Rect::new(
            colorbar.bar.x,
            y0.min(y1),
            colorbar.bar.width,
            (y1 - y0).abs().max(1.0),
        );
        canvas.rect(rect, rgb_color(c0, 1.0));
    }
}

fn render_line(model: &lace_viz::px::LineModel) -> Vec<u8> {
    let layout = model.layout(WIDTH as f32, HEIGHT as f32).unwrap();
    let mut canvas = Canvas::new(WIDTH, HEIGHT);
    draw_frame(&mut canvas, &layout.frame, model.options.show_grid);
    for (index, series) in layout.series.iter().enumerate() {
        let color = series_color(series.color, index, model.options.opacity);
        canvas.polyline(&series.points, color, model.stroke_width, false);
        if model.show_points {
            for point in &series.points {
                canvas.circle(*point, 2.5, color);
            }
        }
    }
    canvas.rgba()
}

fn render_chart_model(model: &GoldenChart) -> Vec<u8> {
    let mut canvas = Canvas::new(WIDTH, HEIGHT);
    let width = WIDTH as f32;
    let height = HEIGHT as f32;
    match model {
        GoldenChart::Line(m) => return render_line(m),
        GoldenChart::Scatter(m) => {
            let layout = m.layout(width, height).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for point in &layout.points {
                let color = series_color(point.color, point.series, m.options.opacity);
                canvas.circle(point.position, point.radius, color);
            }
            draw_colorbar(&mut canvas, layout.colorbar.as_ref());
        }
        GoldenChart::Bar(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for bar in &layout.bars {
                let color = series_color(bar.color, bar.series, m.options.opacity);
                canvas.rect(bar.rect, color);
            }
        }
        GoldenChart::Area(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for (index, layer) in layout.layers.iter().enumerate() {
                let fill = series_color(layer.color, index, m.options.opacity);
                canvas.fill_polygon(&layer.polygon, fill);
                let stroke = series_color(layer.color, index, 1.0);
                canvas.polyline(&layer.top, stroke, m.stroke_width.max(1.0), false);
            }
        }
        GoldenChart::Histogram(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for bar in &layout.bars {
                let color = series_color(bar.color, bar.series, m.options.opacity);
                canvas.rect(bar.rect, color);
            }
        }
        GoldenChart::Heatmap(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for cell in &layout.cells {
                canvas.rect(cell.rect, rgb_color(cell.color, m.options.opacity));
            }
            draw_colorbar(&mut canvas, layout.colorbar.as_ref());
        }
        GoldenChart::BoxPlot(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            let fill = series_color(layout.box_color, 0, 0.45);
            let median = layout
                .median_color
                .map_or(PALETTE[1], |h| theme_color(h, 1.0));
            let whisker = layout
                .whisker_color
                .map_or(AXIS, |h| theme_color(h, 1.0));
            let outlier = layout
                .outlier_color
                .map_or(PALETTE[2], |h| theme_color(h, 1.0));
            for entry in &layout.boxes {
                canvas.rect(entry.rect, fill);
                canvas.polyline(
                    &[
                        [entry.rect.x, entry.rect.y],
                        [entry.rect.right(), entry.rect.y],
                        [entry.rect.right(), entry.rect.bottom()],
                        [entry.rect.x, entry.rect.bottom()],
                    ],
                    AXIS,
                    1.0,
                    true,
                );
                canvas.line(entry.median[0], entry.median[1], median, 2.0);
                canvas.line(entry.whisker_low[0], entry.whisker_low[1], whisker, 1.0);
                canvas.line(entry.whisker_high[0], entry.whisker_high[1], whisker, 1.0);
                canvas.line(entry.cap_low[0], entry.cap_low[1], whisker, 1.0);
                canvas.line(entry.cap_high[0], entry.cap_high[1], whisker, 1.0);
                for point in &entry.outliers {
                    canvas.circle(*point, layout.outlier_radius, outlier);
                }
            }
        }
        GoldenChart::Pie(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            for slice in &layout.slices {
                let color = series_color(
                    slice.color.or(m.options.color),
                    slice.index,
                    m.options.opacity,
                );
                canvas.fill_polygon(&slice.points, color);
            }
        }
        GoldenChart::Contour(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for band in &layout.bands {
                let color = rgb_color(band.color, m.options.opacity);
                for ring in &band.rings {
                    canvas.fill_polygon(ring, color);
                }
            }
            draw_colorbar(&mut canvas, layout.colorbar.as_ref());
        }
        GoldenChart::Isoline(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for path in &layout.paths {
                let color = path
                    .color
                    .map_or_else(|| rgb_color(path.rgb, m.options.opacity), |h| theme_color(h, m.options.opacity));
                for ring in &path.rings {
                    canvas.polyline(ring, color, layout.stroke_width, false);
                }
            }
        }
        GoldenChart::Treemap(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, false);
            for cell in &layout.cells {
                let color = series_color(cell.color, cell.category_index, 0.85);
                canvas.rect(cell.rect, color);
                canvas.polyline(
                    &[
                        [cell.rect.x, cell.rect.y],
                        [cell.rect.right(), cell.rect.y],
                        [cell.rect.right(), cell.rect.bottom()],
                        [cell.rect.x, cell.rect.bottom()],
                    ],
                    AXIS,
                    1.0,
                    true,
                );
            }
        }
        GoldenChart::Facet(m) => {
            let layout = layout_facets(m.rows, m.cols, m.gap, width, height, None).unwrap();
            for cell in &layout.cells {
                let Some(child) = m
                    .cells
                    .iter()
                    .find(|entry| entry.row == cell.row && entry.col == cell.col)
                else {
                    continue;
                };
                let child_image = render_child(&child.model, cell.rect.width, cell.rect.height);
                canvas.blit(&child_image, [cell.rect.x, cell.rect.y]);
                canvas.polyline(
                    &[
                        [cell.rect.x, cell.rect.y],
                        [cell.rect.right(), cell.rect.y],
                        [cell.rect.right(), cell.rect.bottom()],
                        [cell.rect.x, cell.rect.bottom()],
                    ],
                    AXIS,
                    1.0,
                    true,
                );
            }
        }
        GoldenChart::Violin(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for (index, entry) in layout.entries.iter().enumerate() {
                let color = series_color(entry.color, index, m.options.opacity);
                canvas.fill_polygon(&entry.polygon, color);
                canvas.polyline(&entry.polygon, series_color(entry.color, index, 1.0), 1.5, true);
                canvas.line(entry.whisker[0], entry.whisker[1], [30, 36, 48, 255], 1.4);
                canvas.rect(entry.box_rect, [30, 36, 48, 255]);
                canvas.circle(entry.median_point, entry.median_radius, [245, 245, 245, 255]);
                for point in &entry.points {
                    canvas.circle(*point, 2.0, series_color(entry.color, index, 0.78));
                }
            }
        }
        GoldenChart::Ridgeline(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for (index, entry) in layout.entries.iter().enumerate() {
                let color = series_color(entry.color, index, m.options.opacity);
                canvas.fill_polygon(&entry.polygon, color);
                canvas.polyline(&entry.crest, series_color(entry.color, index, 1.0), 1.6, false);
                canvas.line(entry.baseline[0], entry.baseline[1], [110, 118, 132, 255], 1.0);
            }
        }
        GoldenChart::Polar(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            for ring in &layout.rings {
                canvas.circle_outline(layout.center, ring.radius, GRID, 1.0);
            }
            for spoke in &layout.spokes {
                canvas.line(spoke[0], spoke[1], GRID, 1.0);
            }
            for (index, series) in layout.series.iter().enumerate() {
                let points: Vec<[f32; 2]> = series
                    .points
                    .iter()
                    .map(|point| point.position)
                    .collect();
                if m.filled && points.len() >= 3 {
                    canvas.fill_polygon(
                        &points,
                        series_color(series.color, index, m.options.opacity),
                    );
                }
                canvas.polyline(
                    &points,
                    series_color(series.color, index, 1.0),
                    2.0,
                    series.closed,
                );
                if m.show_points {
                    for point in points {
                        canvas.circle(point, 2.8, series_color(series.color, index, 1.0));
                    }
                }
            }
        }
        GoldenChart::Hexbin(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for cell in &layout.cells {
                let color = rgb_color(cell.color, m.options.opacity);
                canvas.fill_polygon(&cell.polygon, color);
                canvas.polyline(
                    &cell.polygon,
                    [245, 245, 245, 210],
                    0.9,
                    true,
                );
            }
            draw_colorbar(&mut canvas, layout.colorbar.as_ref());
        }
        GoldenChart::DensityContour(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for band in &layout.bands {
                let color = rgb_color(band.color, m.options.opacity);
                for ring in &band.rings {
                    canvas.fill_polygon(ring, color);
                    canvas.polyline(ring, [40, 44, 52, 140], 0.75, true);
                }
            }
            for path in &layout.paths {
                let color = rgb_color(path.color, m.options.opacity.max(0.85));
                for ring in &path.rings {
                    canvas.polyline(ring, color, 1.6, path.closed);
                }
            }
            if m.show_points {
                let color = theme_color(layout.point_color, 0.75);
                for point in &layout.points {
                    canvas.circle(*point, layout.point_radius, color);
                }
            }
            draw_colorbar(&mut canvas, layout.colorbar.as_ref());
        }
        GoldenChart::Sunburst(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            for sector in &layout.sectors {
                let color = series_color(sector.color, 0, m.options.opacity);
                canvas.fill_polygon(&sector.polygon, color);
                canvas.polyline(&sector.polygon, [245, 245, 245, 230], 1.0, true);
            }
        }
        GoldenChart::Icicle(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            for cell in &layout.cells {
                let color = series_color(cell.color, 0, m.options.opacity);
                canvas.rect(cell.rect, color);
                canvas.polyline(
                    &[
                        [cell.rect.x, cell.rect.y],
                        [cell.rect.right(), cell.rect.y],
                        [cell.rect.right(), cell.rect.bottom()],
                        [cell.rect.x, cell.rect.bottom()],
                    ],
                    [245, 245, 245, 90],
                    0.8,
                    true,
                );
            }
        }
        GoldenChart::Pack(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            for circle in &layout.circles {
                canvas.circle(
                    circle.center,
                    circle.radius,
                    series_color(circle.color, 0, circle.fill_alpha),
                );
                canvas.circle_outline(
                    circle.center,
                    circle.radius,
                    series_color(circle.color, 0, 0.92),
                    1.2,
                );
            }
        }
        GoldenChart::Tree(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            for link in &layout.links {
                canvas.polyline(
                    &link.points,
                    series_color(link.color, link.branch_index, 0.58),
                    1.5,
                    false,
                );
            }
            for node in &layout.nodes {
                let base = series_color(node.color, node.branch_index, 1.0);
                if node.is_leaf {
                    canvas.circle(node.position, node.radius, base);
                } else {
                    canvas.circle(node.position, node.radius, PANEL);
                }
                canvas.circle_outline(node.position, node.radius, base, 1.4);
            }
        }
        GoldenChart::Voronoi(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for cell in &layout.cells {
                canvas.fill_polygon(&cell.polygon, rgb_color(cell.color, m.options.opacity));
                canvas.polyline(&cell.polygon, [51, 65, 85, 230], 1.0, true);
            }
            for edge in &layout.delaunay_edges {
                canvas.polyline(edge, [15, 23, 42, 140], 1.0, false);
            }
            if layout.show_points {
                let fill = theme_color(layout.point_color, 0.95);
                for point in &layout.points {
                    canvas.circle(point.position, 4.2, [245, 245, 245, 242]);
                    canvas.circle(point.position, 3.2, fill);
                }
            }
            draw_colorbar(&mut canvas, layout.colorbar.as_ref());
        }
        GoldenChart::Sankey(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            for link in &layout.links {
                canvas.fill_polygon(
                    &link.polygon,
                    theme_color(link.color, m.options.opacity),
                );
                canvas.polyline(
                    &link.polygon,
                    theme_color(link.color, (m.options.opacity * 1.35).clamp(0.0, 0.95)),
                    0.8,
                    true,
                );
            }
            for node in &layout.nodes {
                canvas.rect(node.rect, theme_color(node.color, 0.94));
                canvas.polyline(
                    &[
                        [node.rect.x, node.rect.y],
                        [node.rect.right(), node.rect.y],
                        [node.rect.right(), node.rect.bottom()],
                        [node.rect.x, node.rect.bottom()],
                    ],
                    theme_color(node.color, 1.0),
                    1.0,
                    true,
                );
            }
        }
        GoldenChart::Chord(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            for ribbon in &layout.ribbons {
                canvas.fill_polygon(
                    &ribbon.polygon,
                    theme_color(ribbon.color, m.options.opacity),
                );
                canvas.polyline(
                    &ribbon.polygon,
                    theme_color(ribbon.color, 0.85),
                    0.8,
                    true,
                );
            }
            for group in &layout.groups {
                canvas.fill_polygon(&group.polygon, theme_color(group.color, 0.94));
                canvas.polyline(&group.polygon, theme_color(group.color, 1.0), 1.0, true);
            }
        }
        GoldenChart::Network(m) => {
            let layout = m.layout(WIDTH as f32, HEIGHT as f32).unwrap();
            for edge in &layout.edges {
                canvas.polyline(
                    &[edge.from, edge.to],
                    [148, 163, 184, 184],
                    edge.width,
                    false,
                );
            }
            for node in &layout.nodes {
                canvas.circle(
                    node.position,
                    node.radius,
                    theme_color(node.color, m.options.opacity),
                );
                canvas.circle_outline(
                    node.position,
                    node.radius,
                    theme_color(node.color, 1.0),
                    1.4,
                );
            }
        }
    }
    canvas.rgba()
}

fn render_child(model: &GoldenChart, width: f32, height: f32) -> Canvas {
    let mut canvas = Canvas::new(width.max(1.0) as u32, height.max(1.0) as u32);
    match model {
        GoldenChart::Scatter(m) => {
            let layout = m.layout(width, height).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for point in &layout.points {
                let color = series_color(point.color, point.series, m.options.opacity);
                canvas.circle(point.position, point.radius.min(4.0), color);
            }
        }
        GoldenChart::Bar(m) => {
            let layout = m.layout(width, height).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for bar in &layout.bars {
                let color = series_color(bar.color, bar.series, m.options.opacity);
                canvas.rect(bar.rect, color);
            }
        }
        GoldenChart::Area(m) => {
            let layout = m.layout(width, height).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for (index, layer) in layout.layers.iter().enumerate() {
                let fill = series_color(layer.color, index, m.options.opacity);
                canvas.fill_polygon(&layer.polygon, fill);
                canvas.polyline(&layer.top, series_color(layer.color, index, 1.0), 1.5, false);
            }
        }
        GoldenChart::Histogram(m) => {
            let layout = m.layout(width, height).unwrap();
            draw_frame(&mut canvas, &layout.frame, m.options.show_grid);
            for bar in &layout.bars {
                let color = series_color(bar.color, bar.series, m.options.opacity);
                canvas.rect(bar.rect, color);
            }
        }
        _ => {}
    }
    canvas
}

fn golden_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(format!("{name}.png"))
}

fn update_golden() -> bool {
    matches!(
        std::env::var("UPDATE_GOLDEN").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    )
}

fn assert_golden(name: &str, rgba: Vec<u8>) {
    let path = golden_path(name);
    let actual = RgbaImage::from_raw(WIDTH, HEIGHT, rgba).expect("frame has full dimensions");
    if update_golden() {
        std::fs::create_dir_all(path.parent().expect("golden dir")).unwrap();
        actual.save_with_format(&path, ImageFormat::Png).unwrap();
        println!("updated {}", path.display());
        return;
    }
    let expected = image::open(&path)
        .unwrap_or_else(|error| {
            panic!(
                "missing golden {} ({error}); regenerate with UPDATE_GOLDEN=1 cargo test -p lace-viz-gpui --test golden",
                path.display()
            )
        })
        .to_rgba8();
    assert_eq!(
        expected.dimensions(),
        (WIDTH, HEIGHT),
        "golden {} has the wrong size",
        path.display()
    );
    let mut differing = 0u64;
    let mut total = 0u64;
    let mut sum_abs = 0u64;
    let mut max_diff = 0u8;
    for (a, b) in actual.pixels().zip(expected.pixels()) {
        total += 1;
        let mut pixel_diff = 0u8;
        let mut any = false;
        for channel in 0..4 {
            let diff = a[channel].abs_diff(b[channel]);
            pixel_diff = pixel_diff.max(diff);
            sum_abs += u64::from(diff);
            if diff > 8 {
                any = true;
            }
        }
        max_diff = max_diff.max(pixel_diff);
        if any {
            differing += 1;
        }
    }
    let allowed_pixels = (total / 1000).max(1); // 0.1% pixel tolerance
    let mean_abs = sum_abs as f64 / (total * 4) as f64;
    assert!(
        differing <= allowed_pixels && mean_abs <= 0.75,
        "golden {name} differs: {differing}/{total} pixels, max {max_diff}, mean {mean_abs:.3}; \
         regenerate with UPDATE_GOLDEN=1 cargo test -p lace-viz-gpui --test golden"
    );
}

fn scatter_data() -> Vec<(f64, f64)> {
    (0..24)
        .map(|index| {
            let x = f64::from(index) / 23.0;
            let noise = f64::from((index * 37) % 11) / 11.0 * 0.2 - 0.1;
            (x, 0.2 + 0.6 * x + noise)
        })
        .collect()
}

fn gaussian_field(width: usize, height: usize) -> Vec<f64> {
    (0..width * height)
        .map(|index| {
            let x = (index % width) as f64 / (width - 1) as f64 * 2.6 - 1.3;
            let y = (index / width) as f64 / (height - 1) as f64 * 2.6 - 1.3;
            (-((x + 0.45).powi(2) + (y + 0.2).powi(2)) / 0.28).exp()
                + 0.8 * (-((x - 0.5).powi(2) + (y - 0.4).powi(2)) / 0.42).exp()
        })
        .collect()
}

#[test]
fn golden_line() {
    let data: Vec<(f64, f64)> = (0..96)
        .map(|index| {
            let t = f64::from(index) / 95.0;
            (t, (-t * 2.0).exp() * (t * 14.0).sin())
        })
        .collect();
    let model = line(&data)
        .x(|p| p.0)
        .y(|p| p.1)
        .label("response")
        .annotation(ChartAnnotation::hline("limit", "limit", 0.4))
        .resolve()
        .unwrap();
    assert_golden("line", render_chart_model(&GoldenChart::Line(model)));
}

#[test]
fn golden_line_log() {
    let data: Vec<(f64, f64)> = (0..64)
        .map(|index| {
            let frequency = 20.0_f64.powf(f64::from(index) / 63.0 * 3.0);
            (frequency, 1.0 / (1.0 + (frequency / 800.0).powf(1.5)))
        })
        .collect();
    let model = line(&data)
        .x(|p| p.0)
        .y(|p| p.1)
        .x_scale(ScaleType::Log)
        .resolve()
        .unwrap();
    assert_golden("line_log", render_chart_model(&GoldenChart::Line(model)));
}

#[test]
fn golden_scatter() {
    let data = scatter_data();
    let colors: Vec<f64> = data.iter().map(|p| p.1).collect();
    let sizes: Vec<f64> = data.iter().map(|p| p.0 * 10.0).collect();
    let model = scatter(&data)
        .x(|p| p.0)
        .y(|p| p.1)
        .sizes(&sizes)
        .size_range(2.0, 7.0)
        .point_colors(&colors)
        .color_scale(ColorScale::Viridis)
        .show_colorbar(true)
        .resolve()
        .unwrap();
    assert_golden("scatter", render_chart_model(&GoldenChart::Scatter(model)));
}

#[test]
fn golden_bar() {
    let data: Vec<(String, f64)> = ["A", "B", "C", "D", "E", "F"]
        .into_iter()
        .zip([4.0, 7.0, 5.0, 9.0, 6.0, 3.0])
        .map(|(name, value)| (name.to_string(), value))
        .collect();
    let model = bar(&data)
        .x(|d| d.0.clone())
        .y(|d| d.1)
        .add_series("ref", &[3.0, 6.0, 4.0, 7.0, 5.0, 2.5])
        .label("measured")
        .y_range(-1.0, 8.0)
        .resolve()
        .unwrap();
    assert_golden("bar", render_chart_model(&GoldenChart::Bar(model)));
}

#[test]
fn golden_area() {
    let data: Vec<(f64, f64)> = (0..48)
        .map(|index| {
            let t = f64::from(index) / 47.0;
            (t, 0.35 + 0.25 * (t * 9.0).sin())
        })
        .collect();
    let xs: Vec<f64> = data.iter().map(|p| p.0).collect();
    let y2: Vec<f64> = xs.iter().map(|x| 0.22 + 0.18 * (x * 14.0 + 0.8).cos()).collect();
    let model = area(&data)
        .x(|p| p.0)
        .y(|p| p.1)
        .add_series("carrier", &xs, &y2)
        .label("band")
        .resolve()
        .unwrap();
    assert_golden("area", render_chart_model(&GoldenChart::Area(model)));
}

#[test]
fn golden_histogram() {
    let values: Vec<f64> = (0..300)
        .map(|index| {
            let t = f64::from(index);
            (t * 0.37).sin() + 0.55 * (t * 0.91 + 0.4).sin()
        })
        .collect();
    let model = histogram(&values)
        .x(|v| *v)
        .bins(16)
        .resolve()
        .unwrap();
    assert_golden("histogram", render_chart_model(&GoldenChart::Histogram(model)));
}

#[test]
fn golden_heatmap() {
    let values = gaussian_field(24, 18);
    let model = heatmap(&values, 24, 18)
        .color_scale(ColorScale::Viridis)
        .show_colorbar(true)
        .resolve()
        .unwrap();
    assert_golden("heatmap", render_chart_model(&GoldenChart::Heatmap(model)));
}

#[test]
fn golden_boxplot() {
    let data: Vec<(f64, f64)> = (0..200)
        .map(|index| {
            let bin = f64::from(index % 30) / 29.0;
            let wave = f64::from((index * 7) % 19) / 19.0;
            (bin, 0.35 + 0.4 * wave + 0.25 * (bin * 6.0).sin())
        })
        .collect();
    let model = boxplot(&data)
        .x(|p| p.0)
        .y(|p| p.1)
        .bins(6)
        .resolve()
        .unwrap();
    assert_golden("boxplot", render_chart_model(&GoldenChart::BoxPlot(model)));
}

#[test]
fn golden_pie() {
    let model = pie(&[32.0, 24.0, 18.0, 14.0, 12.0])
        .colors(&[0x4c78a8, 0xf58518, 0x54a24b, 0xb279a2, 0xeeca52])
        .hole(0.35)
        .pad_angle(0.03)
        .resolve()
        .unwrap();
    assert_golden("pie", render_chart_model(&GoldenChart::Pie(model)));
}

#[test]
fn golden_contour() {
    let values = gaussian_field(24, 18);
    let model = contour(&values, 24, 18)
        .thresholds(vec![0.05, 0.2, 0.4, 0.6, 0.8, 0.98])
        .color_scale(ColorScale::Viridis)
        .show_colorbar(true)
        .resolve()
        .unwrap();
    assert_golden("contour", render_chart_model(&GoldenChart::Contour(model)));
}

#[test]
fn golden_isoline() {
    let values = gaussian_field(24, 18);
    let model = isoline(&values, 24, 18)
        .levels(vec![0.1, 0.25, 0.45, 0.65, 0.85])
        .color_scale(ColorScale::Viridis)
        .stroke_width(1.5)
        .resolve()
        .unwrap();
    assert_golden("isoline", render_chart_model(&GoldenChart::Isoline(model)));
}

#[test]
fn golden_treemap() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("Alpha", 38.0))
        .add_child(TreemapNode::new("Beta", 27.0))
        .add_child(TreemapNode::new("Gamma", 19.0))
        .add_child(TreemapNode::new("Delta", 16.0));
    let model = treemap(&root).padding(2.0).resolve().unwrap();
    assert_golden("treemap", render_chart_model(&GoldenChart::Treemap(model)));
}

#[test]
fn golden_facet() {
    let data = scatter_data();
    let channels: Vec<(String, f64)> = ["A", "B", "C", "D", "E"]
        .into_iter()
        .zip([4.0, 7.0, 5.0, 9.0, 6.0])
        .map(|(name, value)| (name.to_string(), value))
        .collect();
    let values: Vec<f64> = (0..80)
        .map(|index| f64::from(index).sin() * 0.5 + f64::from(index % 7) * 0.1)
        .collect();
    let cell = |row, col, model| GoldenFacetCell {
        row,
        col,
        model: Box::new(model),
    };
    let scatter_model = scatter(&data)
        .x(|p| p.0)
        .y(|p| p.1)
        .resolve()
        .unwrap();
    let bar_model = bar(&channels)
        .x(|d| d.0.clone())
        .y(|d| d.1)
        .resolve()
        .unwrap();
    let area_model = area(&data)
        .x(|p| p.0)
        .y(|p| p.1)
        .resolve()
        .unwrap();
    let hist_model = histogram(&values)
        .x(|v| *v)
        .bins(10)
        .resolve()
        .unwrap();
    let model = GoldenFacet {
        rows: 2,
        cols: 2,
        gap: 8.0,
        cells: vec![
            cell(0, 0, GoldenChart::Scatter(scatter_model)),
            cell(0, 1, GoldenChart::Bar(bar_model)),
            cell(1, 0, GoldenChart::Area(area_model)),
            cell(1, 1, GoldenChart::Histogram(hist_model)),
        ],
    };
    assert_golden("facet", render_chart_model(&GoldenChart::Facet(Box::new(model))));
}

#[test]
fn golden_violin() {
    let categories = ["A", "B", "C", "D"];
    let groups: Vec<Vec<f64>> = (0..4)
        .map(|group| {
            (0..26)
                .map(|index| {
                    let t = f64::from(index) / 25.0;
                    group as f64 * 0.8
                        + 0.7 * (t * 7.0 + group as f64 * 0.6).sin()
                        + f64::from((index * 5 + group * 3) % 9) / 9.0 * 0.5
                })
                .collect()
        })
        .collect();
    let model = violin(&categories, &groups)
        .show_points(true)
        .color_scale(ColorScale::Viridis)
        .resolve()
        .unwrap();
    assert_golden("violin", render_chart_model(&GoldenChart::Violin(model)));
}

#[test]
fn golden_ridgeline() {
    let labels = ["row A", "row B", "row C", "row D"];
    let series: Vec<Vec<f64>> = (0..4)
        .map(|row| {
            (0..30)
                .map(|index| {
                    let t = f64::from(index) / 29.0;
                    row as f64 * 0.35
                        + 0.22
                        + 0.18 * (t * 8.0 + row as f64 * 0.5).sin()
                        + f64::from((index * 5 + row * 2) % 7) / 7.0 * 0.10
                })
                .collect()
        })
        .collect();
    let model = ridgeline(&labels, &series)
        .overlap(0.7)
        .color_scale(ColorScale::Plasma)
        .resolve()
        .unwrap();
    assert_golden("ridgeline", render_chart_model(&GoldenChart::Ridgeline(model)));
}

#[test]
fn golden_polar_radar() {
    let model = radar(
        &["Bass", "Low mid", "Mid", "High mid", "Treble"],
        &[0.9, 0.75, 0.6, 0.72, 0.85],
    )
    .label("measured")
    .add_series("target", &[0.8, 0.8, 0.7, 0.65, 0.9], 0xf58518)
    .resolve()
    .unwrap();
    assert_golden("polar_radar", render_chart_model(&GoldenChart::Polar(model)));
}

#[test]
fn golden_hexbin() {
    let data: Vec<(f64, f64)> = (0..160)
        .map(|index| {
            let t = f64::from(index) / 159.0;
            (
                t * 4.0 + 0.4 * (t * 13.0).sin(),
                (t * 9.0).cos() + 0.35 * (t * 17.0).sin(),
            )
        })
        .collect();
    let x: Vec<f64> = data.iter().map(|point| point.0).collect();
    let y: Vec<f64> = data.iter().map(|point| point.1).collect();
    let model = hexbin(&x, &y)
        .radius(17.0)
        .color_scale(ColorScale::Viridis)
        .resolve()
        .unwrap();
    assert_golden("hexbin", render_chart_model(&GoldenChart::Hexbin(model)));
}

#[test]
fn golden_density_contour() {
    let mut x = Vec::new();
    let mut y = Vec::new();
    for index in 0..130 {
        let t = f64::from(index) / 129.0;
        let angle = t * 7.0;
        let radius = 0.4 + 0.5 * t;
        x.push(radius * angle.cos() + 0.1 * (t * 19.0).sin());
        y.push(radius * angle.sin() + 0.1 * (t * 13.0).cos());
    }
    let model = density_contour(&x, &y)
        .grid_size(40, 40)
        .thresholds(7)
        .show_points(true)
        .color_scale(ColorScale::Inferno)
        .resolve()
        .unwrap();
    assert_golden(
        "density_contour",
        render_chart_model(&GoldenChart::DensityContour(model)),
    );
}

fn hierarchy_fixture() -> HierarchyInputNode {
    HierarchyInputNode::branch(
        "Root",
        [
            HierarchyInputNode::branch(
                "A",
                [
                    HierarchyInputNode::new("A1", 12.0),
                    HierarchyInputNode::new("A2", 8.0),
                ],
            ),
            HierarchyInputNode::branch(
                "B",
                [
                    HierarchyInputNode::new("B1", 6.0),
                    HierarchyInputNode::new("B2", 4.0),
                    HierarchyInputNode::new("B3", 5.0),
                ],
            ),
            HierarchyInputNode::new("C", 10.0),
        ],
    )
}

#[test]
fn golden_sunburst() {
    let model = sunburst(&hierarchy_fixture())
        .hole(0.2)
        .color_scale(ColorScale::Viridis)
        .resolve()
        .unwrap();
    assert_golden("sunburst", render_chart_model(&GoldenChart::Sunburst(model)));
}

#[test]
fn golden_icicle() {
    let model = icicle(&hierarchy_fixture())
        .padding(2.0)
        .color_scale(ColorScale::Plasma)
        .resolve()
        .unwrap();
    assert_golden("icicle", render_chart_model(&GoldenChart::Icicle(model)));
}

#[test]
fn golden_pack() {
    let model = pack(&hierarchy_fixture())
        .padding(4.0)
        .color_scale(ColorScale::Viridis)
        .resolve()
        .unwrap();
    assert_golden("pack", render_chart_model(&GoldenChart::Pack(model)));
}

#[test]
fn golden_tree_dendrogram() {
    let model = dendrogram(&hierarchy_fixture())
        .orientation(lace_viz::px::TreeOrientation::LeftRight)
        .colors(&[0x4c78a8, 0xf58518, 0x54a24b])
        .resolve()
        .unwrap();
    assert_golden("tree_dendrogram", render_chart_model(&GoldenChart::Tree(model)));
}

#[test]
fn golden_voronoi() {
    let x: Vec<f64> = (0..18)
        .map(|index| {
            let t = f64::from(index);
            (t * 0.9).sin() + 0.35 * (t * 2.1).cos()
        })
        .collect();
    let y: Vec<f64> = (0..18)
        .map(|index| {
            let t = f64::from(index);
            (t * 1.3).cos() + 0.3 * (t * 0.7).sin()
        })
        .collect();
    let values: Vec<f64> = (0..18)
        .map(|index| {
            let t = f64::from(index) / 17.0;
            0.5 + 0.5 * (t * 9.0).sin()
        })
        .collect();
    let model = voronoi(&x, &y)
        .values(&values)
        .show_delaunay(true)
        .color_scale(ColorScale::Viridis)
        .resolve()
        .unwrap();
    assert_golden("voronoi", render_chart_model(&GoldenChart::Voronoi(model)));
}

#[test]
fn golden_sankey() {
    let nodes = ["Inputs", "Build", "Test", "Ship", "Loss"];
    let links = [
        (0, 1, 40.0),
        (0, 2, 12.0),
        (1, 2, 18.0),
        (1, 3, 22.0),
        (2, 3, 20.0),
        (2, 4, 8.0),
    ];
    let model = sankey(&nodes, &links)
        .node_padding(14.0)
        .colors(&[0x4c78a8, 0xf58518, 0x54a24b, 0xe45756, 0x72b7b2])
        .resolve()
        .unwrap();
    assert_golden("sankey", render_chart_model(&GoldenChart::Sankey(model)));
}

#[test]
fn golden_chord() {
    let labels = ["A", "B", "C", "D", "E"];
    let matrix = vec![
        vec![0.0, 6.0, 2.0, 0.0, 3.0],
        vec![4.0, 0.0, 3.0, 1.0, 2.0],
        vec![1.0, 2.0, 0.0, 4.0, 0.0],
        vec![0.0, 1.0, 3.0, 0.0, 5.0],
        vec![2.0, 0.0, 1.0, 3.0, 0.0],
    ];
    let model = chord(&labels, &matrix)
        .pad_angle(0.06)
        .colors(&[0x4c78a8, 0xf58518, 0x54a24b, 0xe45756, 0x72b7b2])
        .resolve()
        .unwrap();
    assert_golden("chord", render_chart_model(&GoldenChart::Chord(model)));
}

#[test]
fn golden_network() {
    let nodes = [
        "hub", "alpha", "beta", "gamma", "delta", "epsilon", "zeta",
    ];
    let edges = [
        (0, 1),
        (0, 2),
        (0, 3),
        (1, 4),
        (2, 5),
        (3, 6),
        (4, 5),
        (5, 6),
    ];
    let groups = [0, 1, 1, 2, 1, 2, 2];
    let sizes = [10.0, 7.0, 8.0, 7.0, 6.0, 6.0, 6.0];
    let weights = [3.0, 2.0, 2.5, 1.5, 2.0, 2.2, 1.0, 1.8];
    let model = network(&nodes, &edges)
        .node_groups(&groups)
        .node_sizes(&sizes)
        .edge_weights(&weights)
        .colors(&[0x4c78a8, 0xf58518, 0x54a24b])
        .iterations(120)
        .resolve()
        .unwrap();
    assert_golden("network", render_chart_model(&GoldenChart::Network(model)));
}

#[test]
fn golden_line3d() {
    let data: Vec<(f64, f64, f64)> = (0..54)
        .map(|index| {
            let t = f64::from(index) / 53.0;
            let angle = t * std::f64::consts::TAU * 2.5;
            let radius = 0.7 + 0.35 * t;
            (
                radius * angle.cos(),
                radius * angle.sin(),
                t * 2.4 - 1.2,
            )
        })
        .collect();
    let x: Vec<f64> = data.iter().map(|point| point.0).collect();
    let y: Vec<f64> = data.iter().map(|point| point.1).collect();
    let z: Vec<f64> = data.iter().map(|point| point.2).collect();
    let model = line3d(&x, &y, &z)
        .color_values(&z)
        .color_scale(ColorScale::Plasma)
        .stroke_width(2.6)
        .show_points(true)
        .resolve()
        .unwrap();
    let layout = model.layout().unwrap();
    let frame = render_scene(&layout.scene, &layout.camera, WIDTH, HEIGHT).unwrap();
    assert_golden("line3d_cpu_raster", frame.rgba);
}

#[test]
fn golden_scatter3d() {
    let data: Vec<(f64, f64, f64)> = (0..42)
        .map(|index| {
            let i = f64::from(index);
            let y = 1.0 - (i / 41.0) * 2.0;
            let r = (1.0 - y * y).max(0.0).sqrt();
            let theta = i * 2.399_963_229_7;
            (r * theta.cos(), y, r * theta.sin())
        })
        .collect();
    let x: Vec<f64> = data.iter().map(|point| point.0).collect();
    let y: Vec<f64> = data.iter().map(|point| point.1).collect();
    let z: Vec<f64> = data.iter().map(|point| point.2).collect();
    let sizes: Vec<f64> = z.iter().map(|value| 4.0 + value.abs() * 3.2).collect();
    let model = scatter3d(&x, &y, &z)
        .color_values(&z)
        .color_scale(ColorScale::Viridis)
        .point_sizes(&sizes)
        .resolve()
        .unwrap();
    let layout = model.layout().unwrap();
    let frame = render_scene(&layout.scene, &layout.camera, WIDTH, HEIGHT).unwrap();
    assert_golden("scatter3d_cpu_raster", frame.rgba);
}

#[test]
fn golden_mesh_cpu_raster() {
    let dataset = lace_viz::mesh::DataSet::surface(
        "quad",
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.2],
            [1.0, 1.0, 0.5],
            [0.0, 1.0, 0.1],
        ],
        &[[0, 1, 2], [0, 2, 3]],
    )
    .with_field(lace_viz::mesh::Field::scalar("v", vec![0.0, 1.0, 2.0, 3.0]));
    let model = mesh_plot(dataset)
        .color_scale("v", ColorScale::Viridis)
        .wireframe(true)
        .resolve()
        .unwrap();
    let layout = model.layout().unwrap();
    let frame = render_scene(&layout.scene, &layout.camera, WIDTH, HEIGHT).unwrap();
    assert_golden("mesh_cpu_raster", frame.rgba);
}

#[test]
fn golden_surface_cpu_raster() {
    let z: Vec<f64> = (0..12 * 9)
        .map(|index| {
            let x = (index % 12) as f64 / 11.0 * 4.0 - 2.0;
            let y = (index / 12) as f64 / 8.0 * 3.0 - 1.5;
            (x * 1.6).sin() * (y * 1.9).cos() * 0.55
                + (-((x * x + y * y) / 2.5)).exp() * 0.7
        })
        .collect();
    let model = surface3d(&z, 12, 9)
        .color_scale(ColorScale::Viridis)
        .wireframe(true)
        .resolve()
        .unwrap();
    let layout = model.layout().unwrap();
    let frame = render_scene(&layout.scene, &layout.camera, WIDTH, HEIGHT).unwrap();
    assert_golden("surface_cpu_raster", frame.rgba);
}
