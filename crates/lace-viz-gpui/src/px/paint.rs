//! Painting the `px` charts with `gpui_kit` paths, quads and shaped text.

use gpui_kit::ContentMask;
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::gpui::{BorderStyle, quad, size, transparent_black};
use gpui_kit::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, Hsla, InspectorElementId, LayoutId,
    PathBuilder, Pixels, Rgba, ShapedLine, SharedString, Size, Style, TextAlign, TextRun, Window,
    point, px, relative,
};

use super::{
    AnnotationKind, AreaModel, BarModel, BoxModel, ChartModel, ChartView, ChordModel,
    ColorbarLayout, ContourModel, DensityContourModel, DualAxisModel, FacetModel, FlowLabelAnchor,
    FrameLayout,
    HeatmapModel, HexbinModel, HistogramModel, IcicleModel, IsolineModel, LineLayout, LineModel,
    YAxisSide,
    NetworkModel, PackModel, PieModel, PolarModel, PxStyle, Rect, RidgelineModel, SankeyModel,
    ScatterModel, SunburstModel, Tooltip, TreeLabelAnchor, TreeModel, TreemapModel, ViolinModel,
    VoronoiModel, apply_viewport, hex_hsla,
};
use lace_viz::px::{Rgb, layout_facets};

/// The GPUI element that paints a non-line `ChartView` inside its bounds.
pub(super) struct ChartElement {
    pub(super) view: Entity<ChartView>,
}

impl Element for ChartElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::View(self.view.entity_id()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (
            window.request_layout(
                Style {
                    size: Size {
                        width: relative(1.0).into(),
                        height: relative(1.0).into(),
                    },
                    ..Style::default()
                },
                [],
                cx,
            ),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // Clip every primitive to the element's own bounds, intersecting the
        // scroll container's mask, so scrolled cards never paint outside.
        window.with_content_mask(
            Some(ContentMask { bounds }),
            |window| {
                self.view
                    .update(cx, |view, cx| view.paint(bounds, window, cx));
            },
        );
    }
}

fn resolve_color(hex: Option<u32>, series: usize, style: &PxStyle, alpha: f32) -> Hsla {
    match hex {
        Some(hex) => hex_hsla(hex, alpha),
        None => {
            let mut color = style.plot.palette(series);
            color.a *= alpha;
            color
        }
    }
}

fn rgb_hsla(rgb: Rgb, alpha: f32) -> Hsla {
    Hsla::from(Rgba {
        r: f32::from(rgb.r) / 255.0,
        g: f32::from(rgb.g) / 255.0,
        b: f32::from(rgb.b) / 255.0,
        a: alpha,
    })
}

/// Clips a line segment to an axis-aligned rectangle (Liang-Barsky).
fn clip_segment(
    mut from: [f32; 2],
    mut to: [f32; 2],
    clip: Rect,
) -> Option<([f32; 2], [f32; 2])> {
    let x_min = clip.x;
    let x_max = clip.right();
    let y_min = clip.y;
    let y_max = clip.bottom();
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    for (p, q) in [
        (-dx, from[0] - x_min),
        (dx, x_max - from[0]),
        (-dy, from[1] - y_min),
        (dy, y_max - from[1]),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            if r > t1 {
                return None;
            }
            if r > t0 {
                t0 = r;
            }
        } else {
            if r < t0 {
                return None;
            }
            if r < t1 {
                t1 = r;
            }
        }
    }
    let start = [from[0] + t0 * dx, from[1] + t0 * dy];
    let end = [from[0] + t1 * dx, from[1] + t1 * dy];
    from = start;
    to = end;
    Some((from, to))
}

/// Clips a polygon to an axis-aligned rectangle (Sutherland-Hodgman).
fn clip_polygon(points: &[[f32; 2]], clip: Rect) -> Vec<[f32; 2]> {
    if points.is_empty() {
        return Vec::new();
    }
    let edges = [
        (0, clip.x, true),
        (0, clip.right(), false),
        (1, clip.y, true),
        (1, clip.bottom(), false),
    ];
    let mut output = points.to_vec();
    for (axis, bound, keep_greater) in edges {
        let input = std::mem::take(&mut output);
        if input.is_empty() {
            break;
        }
        let inside = |point: [f32; 2]| {
            if keep_greater {
                point[axis] >= bound
            } else {
                point[axis] <= bound
            }
        };
        let intersect = |a: [f32; 2], b: [f32; 2]| -> [f32; 2] {
            let denominator = b[axis] - a[axis];
            if denominator.abs() <= f32::EPSILON {
                return [b[0], b[1]];
            }
            let t = (bound - a[axis]) / denominator;
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
            ]
        };
        let mut previous = input[input.len() - 1];
        let mut previous_inside = inside(previous);
        for current in input {
            let current_inside = inside(current);
            if current_inside {
                if !previous_inside {
                    output.push(intersect(previous, current));
                }
                output.push(current);
            } else if previous_inside {
                output.push(intersect(previous, current));
            }
            previous = current;
            previous_inside = current_inside;
        }
    }
    output
}

struct Painter<'a> {
    style: &'a PxStyle,
    origin: [f32; 2],
    clip: Rect,
    window: &'a mut Window,
    cx: &'a mut App,
}

impl Painter<'_> {
    fn rect(&mut self, rect: Rect, radius: f32, color: Hsla) {
        let Some(rect) = rect.intersect(self.clip) else {
            return;
        };
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let radius = radius.min(rect.width * 0.5).min(rect.height * 0.5).max(0.0);
        let bounds = Bounds::new(
            point(
                px(self.origin[0] + rect.x),
                px(self.origin[1] + rect.y),
            ),
            size(px(rect.width), px(rect.height)),
        );
        self.window.paint_quad(quad(
            bounds,
            px(radius),
            color,
            px(0.0),
            transparent_black(),
            BorderStyle::Solid,
        ));
    }

    fn shape(&mut self, text: &str, size: Pixels, color: Hsla) -> ShapedLine {
        let text = SharedString::from(text.to_owned());
        let mut style = self.window.text_style();
        if let Some(family) = &self.style.plot.font_family {
            style.font_family = family.clone();
        }
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        self.window
            .text_system()
            .shape_line(text, size, std::slice::from_ref(&run), None)
    }

    fn text(&mut self, text: &str, x: f32, y: f32, size: Pixels, color: Hsla) {
        let label = self.shape(text, size, color);
        let _ = label.paint(
            point(px(self.origin[0] + x), px(self.origin[1] + y)),
            size,
            TextAlign::Left,
            None,
            self.window,
            self.cx,
        );
    }

    /// Draws title, axis labels, legend and annotations without axes or ticks.
    fn chrome_plain(
        &mut self,
        frame: &FrameLayout,
        series_colors: &[Hsla],
        title: Option<&str>,
        x_label: Option<&str>,
        y_label: Option<&str>,
    ) {
        let font_size = self.style.plot.font_size;
        let label_color = self.style.plot.label;
        if let (Some(rect), Some(text)) = (frame.title, title) {
            let title_size = px(12.0);
            let label = self.shape(text, title_size, self.style.foreground);
            let x = rect.x + (rect.width - f32::from(label.width())) * 0.5;
            let y = rect.y + 3.0;
            let _ = label.paint(
                point(px(self.origin[0] + x), px(self.origin[1] + y)),
                title_size,
                TextAlign::Left,
                None,
                self.window,
                self.cx,
            );
        }
        if let (Some(rect), Some(text)) = (frame.x_label, x_label) {
            let label = self.shape(text, font_size, label_color);
            let x = rect.x + (rect.width - f32::from(label.width())) * 0.5;
            let y = rect.y + 1.0;
            let _ = label.paint(
                point(px(self.origin[0] + x), px(self.origin[1] + y)),
                font_size,
                TextAlign::Left,
                None,
                self.window,
                self.cx,
            );
        }
        if let (Some(rect), Some(text)) = (frame.y_label, y_label) {
            self.text(text, rect.x, rect.y, font_size, label_color);
        }
        if let Some(legend) = &frame.legend {
            for slot in &legend.items {
                let color = series_colors
                    .get(slot.series)
                    .copied()
                    .unwrap_or_else(|| self.style.plot.palette(slot.series));
                self.rect(slot.marker, 2.0, color);
                let label = self.shape(&slot.label, font_size, label_color);
                let x = slot.label_rect.x;
                let y = slot.label_rect.y + 3.0;
                let _ = label.paint(
                    point(px(self.origin[0] + x), px(self.origin[1] + y)),
                    font_size,
                    TextAlign::Left,
                    None,
                    self.window,
                    self.cx,
                );
            }
        }
        self.annotations(frame);
    }

    fn grid(&mut self, frame: &FrameLayout, show_grid: bool) {
        if !show_grid || frame.plot.width <= 0.0 || frame.plot.height <= 0.0 {
            return;
        }
        let plot = frame.plot;
        let mut path = PathBuilder::stroke(px(1.0));
        for tick in &frame.x_ticks {
            path.move_to(point(
                px(self.origin[0] + tick.position),
                px(self.origin[1] + plot.y),
            ));
            path.line_to(point(
                px(self.origin[0] + tick.position),
                px(self.origin[1] + plot.bottom()),
            ));
        }
        for tick in &frame.y_ticks {
            path.move_to(point(
                px(self.origin[0] + plot.x),
                px(self.origin[1] + tick.position),
            ));
            path.line_to(point(
                px(self.origin[0] + plot.right()),
                px(self.origin[1] + tick.position),
            ));
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, self.style.plot.grid);
        }
    }

    fn chrome(
        &mut self,
        frame: &FrameLayout,
        colorbar: Option<&ColorbarLayout>,
        series_colors: &[Hsla],
        title: Option<&str>,
        x_label: Option<&str>,
        y_label: Option<&str>,
    ) {
        let plot = frame.plot;
        if plot.width > 0.0 && plot.height > 0.0 {
            let mut path = PathBuilder::stroke(px(1.0));
            path.move_to(point(
                px(self.origin[0] + plot.x),
                px(self.origin[1] + plot.y),
            ));
            path.line_to(point(
                px(self.origin[0] + plot.x),
                px(self.origin[1] + plot.bottom()),
            ));
            path.line_to(point(
                px(self.origin[0] + plot.right()),
                px(self.origin[1] + plot.bottom()),
            ));
            if let Ok(path) = path.build() {
                self.window.paint_path(path, self.style.plot.axis);
            }
        }
        let font_size = self.style.plot.font_size;
        let label_color = self.style.plot.label;
        for tick in &frame.x_ticks {
            let label = self.shape(&tick.label, font_size, label_color);
            let x = tick.position - f32::from(label.width()) * 0.5;
            let y = plot.bottom() + 3.0;
            let _ =
                label.paint(point(px(self.origin[0] + x), px(self.origin[1] + y)), font_size, TextAlign::Left, None, self.window, self.cx);
        }
        for tick in &frame.y_ticks {
            let label = self.shape(&tick.label, font_size, label_color);
            let x = plot.x - 6.0 - f32::from(label.width());
            let y = tick.position - f32::from(font_size) * 0.5;
            let _ =
                label.paint(point(px(self.origin[0] + x), px(self.origin[1] + y)), font_size, TextAlign::Left, None, self.window, self.cx);
        }
        if let (Some(rect), Some(text)) = (frame.title, title) {
            let title_size = px(12.0);
            let label = self.shape(text, title_size, self.style.foreground);
            let x = rect.x + (rect.width - f32::from(label.width())) * 0.5;
            let y = rect.y + 3.0;
            let _ = label.paint(
                point(px(self.origin[0] + x), px(self.origin[1] + y)),
                title_size,
                TextAlign::Left,
                None,
                self.window,
                self.cx,
            );
        }
        if let (Some(rect), Some(text)) = (frame.x_label, x_label) {
            let label = self.shape(text, font_size, label_color);
            let x = rect.x + (rect.width - f32::from(label.width())) * 0.5;
            let y = rect.y + 1.0;
            let _ = label.paint(
                point(px(self.origin[0] + x), px(self.origin[1] + y)),
                font_size,
                TextAlign::Left,
                None,
                self.window,
                self.cx,
            );
        }
        if let (Some(rect), Some(text)) = (frame.y_label, y_label) {
            self.text(text, rect.x, rect.y, font_size, label_color);
        }
        if let Some(legend) = &frame.legend {
            for slot in &legend.items {
                let color = series_colors
                    .get(slot.series)
                    .copied()
                    .unwrap_or_else(|| self.style.plot.palette(slot.series));
                self.rect(slot.marker, 2.0, color);
                let label = self.shape(&slot.label, font_size, label_color);
                let x = slot.label_rect.x;
                let y = slot.label_rect.y + 3.0;
                let _ = label.paint(
                    point(px(self.origin[0] + x), px(self.origin[1] + y)),
                    font_size,
                    TextAlign::Left,
                    None,
                    self.window,
                    self.cx,
                );
            }
        }
        if let Some(colorbar) = colorbar {
            self.colorbar(colorbar);
        }
        self.annotations(frame);
    }

    fn annotations(&mut self, frame: &FrameLayout) {
        for annotation in &frame.annotations {
            let base = annotation.color.map_or_else(
                || {
                    annotation
                        .series_index
                        .map_or(self.style.plot.axis, |index| self.style.plot.palette(index))
                },
                |hex| hex_hsla(hex, 1.0),
            );
            let mut color = base;
            color.a *= annotation.opacity;
            match &annotation.kind {
                AnnotationKind::Rect { rect } => {
                    let mut fill = color;
                    fill.a = annotation.opacity * 0.18;
                    self.rect(*rect, 0.0, fill);
                    self.outline_rect(*rect, color, annotation.stroke_width);
                }
                AnnotationKind::Line { from, to } => {
                    self.line_segment(*from, *to, color, annotation.stroke_width);
                }
                AnnotationKind::Arrow { from, to, label } => {
                    self.line_segment(*from, *to, color, annotation.stroke_width);
                    let dx = to[0] - from[0];
                    let dy = to[1] - from[1];
                    let length = dx.hypot(dy).max(0.001);
                    let ux = dx / length;
                    let uy = dy / length;
                    let head = 6.0;
                    let left = [
                        to[0] - ux * head - uy * head * 0.5,
                        to[1] - uy * head + ux * head * 0.5,
                    ];
                    let right = [
                        to[0] - ux * head + uy * head * 0.5,
                        to[1] - uy * head - ux * head * 0.5,
                    ];
                    self.line_segment(*to, left, color, annotation.stroke_width);
                    self.line_segment(*to, right, color, annotation.stroke_width);
                    if !label.is_empty() {
                        self.text(label, from[0] + 4.0, from[1] - 6.0, px(10.0), color);
                    }
                }
                AnnotationKind::Text { position, label } => {
                    self.text(label, position[0] + 4.0, position[1] - 12.0, px(10.0), color);
                }
            }
        }
    }

    fn line_segment(&mut self, from: [f32; 2], to: [f32; 2], color: Hsla, width: f32) {
        let Some((from, to)) = clip_segment(from, to, self.clip) else {
            return;
        };
        let mut path = PathBuilder::stroke(px(width.max(0.5)));
        path.move_to(point(
            px(self.origin[0] + from[0]),
            px(self.origin[1] + from[1]),
        ));
        path.line_to(point(
            px(self.origin[0] + to[0]),
            px(self.origin[1] + to[1]),
        ));
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn outline_rect(&mut self, rect: Rect, color: Hsla, width: f32) {
        let corners = [
            [rect.x, rect.y],
            [rect.right(), rect.y],
            [rect.right(), rect.bottom()],
            [rect.x, rect.bottom()],
        ];
        for index in 0..4 {
            self.line_segment(corners[index], corners[(index + 1) % 4], color, width);
        }
    }

    fn circle(&mut self, center: [f32; 2], radius: f32, color: Hsla) {
        self.rect(
            Rect::new(
                center[0] - radius,
                center[1] - radius,
                radius * 2.0,
                radius * 2.0,
            ),
            radius,
            color,
        );
    }

    fn stroke_circle(&mut self, center: [f32; 2], radius: f32, color: Hsla, width: f32) {
        let steps = 40usize;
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

    fn polyline(&mut self, points: &[[f32; 2]], color: Hsla, width: f32, close: bool) {
        if points.len() < 2 {
            return;
        }
        let mut count = points.len();
        let mut segments = Vec::with_capacity(points.len());
        for index in 0..points.len().saturating_sub(1) {
            segments.push((points[index], points[index + 1]));
        }
        if close {
            segments.push((points[points.len() - 1], points[0]));
            count = points.len();
        }
        let _ = count;
        for (from, to) in segments {
            self.line_segment(from, to, color, width);
        }
    }

    fn fill_polygon(&mut self, points: &[[f32; 2]], color: Hsla) {
        let points = clip_polygon(points, self.clip);
        if points.len() < 3 {
            return;
        }
        let mut path = PathBuilder::fill();
        let first = point(
            px(self.origin[0] + points[0][0]),
            px(self.origin[1] + points[0][1]),
        );
        path.move_to(first);
        for vertex in points.iter().skip(1) {
            path.line_to(point(
                px(self.origin[0] + vertex[0]),
                px(self.origin[1] + vertex[1]),
            ));
        }
        path.close();
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn colorbar(&mut self, colorbar: &ColorbarLayout) {
        let bar = colorbar.bar;
        for pair in colorbar.gradient.windows(2) {
            let (y0, c0) = pair[0];
            let (y1, _) = pair[1];
            let top = y0.min(y1);
            let height = (y1 - y0).abs().max(1.0);
            self.rect(
                Rect::new(bar.x, top, bar.width, height),
                0.0,
                rgb_hsla(c0, 1.0),
            );
        }
        let font_size = px(9.0);
        let label_color = self.style.plot.label;
        for tick in &colorbar.ticks {
            let label = self.shape(&tick.label, font_size, label_color);
            let x = bar.right() + 4.0;
            let y = tick.position - 5.0;
            let _ = label.paint(
                point(px(self.origin[0] + x), px(self.origin[1] + y)),
                font_size,
                TextAlign::Left,
                None,
                self.window,
                self.cx,
            );
        }
    }

    fn tooltip(&mut self, tooltip: &Tooltip) {
        let rect = tooltip.rect;
        let bounds = Bounds::new(
            point(
                px(self.origin[0] + rect.x),
                px(self.origin[1] + rect.y),
            ),
            size(px(rect.width), px(rect.height)),
        );
        self.window.paint_quad(quad(
            bounds,
            px(4.0),
            self.style.tooltip_bg,
            px(1.0),
            self.style.tooltip_border,
            BorderStyle::Solid,
        ));
        let size = px(10.0);
        let label = self.shape(&tooltip.text, size, self.style.tooltip_text);
        let _ = label.paint(
            point(
                px(self.origin[0] + rect.x + 6.0),
                px(self.origin[1] + rect.y + 3.0),
            ),
            size,
            TextAlign::Left,
            None,
            self.window,
            self.cx,
        );
    }
}

impl ChartView {
    pub(super) fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let origin = [f32::from(bounds.origin.x), f32::from(bounds.origin.y)];
        self.origin = origin;
        let style = PxStyle::from_theme(cx.theme());
        let hover = self
            .hover
            .map(|[x, y]| [x - origin[0], y - origin[1]]);
        let model = if let Some(dual) = &self.dual {
            match &self.model {
                ChartModel::DualAxis(model) => ChartModel::DualAxis(model.with_viewport(
                    dual.x_domain(),
                    dual.left_domain(),
                    dual.right_domain(),
                    dual.active_axis(),
                )),
                other => other.clone(),
            }
        } else if self.has_domains {
            apply_viewport(
                &self.model,
                self.interaction.x_domain_array(),
                self.interaction.y_domain_array(),
            )
        } else {
            self.model.clone()
        };
        let mut painter = Painter {
            style: &style,
            origin,
            clip: Rect::new(0.0, 0.0, width, height),
            window,
            cx,
        };
        let canvas = [width, height];
        let outcome = paint_model(&model, &mut painter, canvas, hover);
        let Some((mut tooltip, plot)) = outcome else {
            return;
        };
        self.last_plot = plot;
        if !self.config.show_tooltip {
            tooltip = None;
        }
        if self.config.enabled
            && self.config.show_crosshair
            && self.has_domains
            && let Some([hx, hy]) = hover
            && plot.contains(hx, hy)
        {
            let mut color = style.plot.grid;
            color.a = color.a.max(0.75);
            painter.line_segment([hx, plot.y], [hx, plot.bottom()], color, 1.0);
            painter.line_segment([plot.x, hy], [plot.right(), hy], color, 1.0);
        }
        let selection = self
            .dual
            .as_ref()
            .and_then(super::DualAxisInteraction::current_brush_selection)
            .or_else(|| self.interaction.current_brush_selection());
        if let Some((x0, y0, x1, y1)) = selection {
            let raw = Rect::new(
                plot.x + x0.min(x1),
                plot.y + y0.min(y1),
                (x1 - x0).abs(),
                (y1 - y0).abs(),
            );
            if let Some(rect) = raw.intersect(plot) {
                let mut fill = style.plot.axis;
                fill.a = 0.15;
                painter.rect(rect, 0.0, fill);
                painter.outline_rect(rect, style.plot.axis, 1.0);
            }
        }
        if let Some(tooltip) = tooltip {
            painter.tooltip(&tooltip);
        }
    }
}

fn paint_model(
    model: &ChartModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    match model {
        ChartModel::Line(model) => paint_line_static(model, painter, canvas, hover),
        ChartModel::DualAxis(model) => paint_dual_axis(model, painter, canvas, hover),
        ChartModel::Scatter(model) => paint_scatter(model, painter, canvas, hover),
        ChartModel::Bar(model) => paint_bar(model, painter, canvas, hover),
        ChartModel::Area(model) => paint_area(model, painter, canvas, hover),
        ChartModel::Histogram(model) => painter_histogram(model, painter, canvas, hover),
        ChartModel::Heatmap(model) => paint_heatmap(model, painter, canvas, hover),
        ChartModel::BoxPlot(model) => paint_boxplot(model, painter, canvas, hover),
        ChartModel::Pie(model) => paint_pie(model, painter, canvas, hover),
        ChartModel::Contour(model) => paint_contour(model, painter, canvas, hover),
        ChartModel::Isoline(model) => paint_isoline(model, painter, canvas, hover),
        ChartModel::Treemap(model) => paint_treemap(model, painter, canvas, hover),
        ChartModel::Facet(model) => paint_facet(model, painter, canvas, hover),
        ChartModel::Violin(model) => paint_violin(model, painter, canvas, hover),
        ChartModel::Ridgeline(model) => paint_ridgeline(model, painter, canvas, hover),
        ChartModel::Polar(model) => paint_polar(model, painter, canvas, hover),
        ChartModel::Hexbin(model) => paint_hexbin(model, painter, canvas, hover),
        ChartModel::DensityContour(model) => {
            paint_density_contour(model, painter, canvas, hover)
        }
        ChartModel::Sunburst(model) => paint_sunburst(model, painter, canvas, hover),
        ChartModel::Icicle(model) => paint_icicle(model, painter, canvas, hover),
        ChartModel::Pack(model) => paint_pack(model, painter, canvas, hover),
        ChartModel::Tree(model) => paint_tree(model, painter, canvas, hover),
        ChartModel::Voronoi(model) => paint_voronoi(model, painter, canvas, hover),
        ChartModel::Sankey(model) => paint_sankey(model, painter, canvas, hover),
        ChartModel::Chord(model) => paint_chord(model, painter, canvas, hover),
        ChartModel::Network(model) => paint_network(model, painter, canvas, hover),
        ChartModel::Mesh(_) | ChartModel::Surface3D(_) | ChartModel::Plot3D(_) => None,
    }
}

fn paint_flow_label(
    painter: &mut Painter<'_>,
    text: &str,
    position: [f32; 2],
    anchor: FlowLabelAnchor,
    size: f32,
    color: Hsla,
) {
    let label = painter.shape(text, px(size), color);
    let width = f32::from(label.width());
    let x = match anchor {
        FlowLabelAnchor::Start => position[0],
        FlowLabelAnchor::Middle => position[0] - width * 0.5,
        FlowLabelAnchor::End => position[0] - width,
    };
    let origin = painter.origin;
    let _ = label.paint(
        point(px(origin[0] + x), px(origin[1] + position[1] - size * 0.5)),
        px(size),
        TextAlign::Left,
        None,
        painter.window,
        painter.cx,
    );
}

fn paint_sankey(
    model: &SankeyModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    for link in &layout.links {
        let fill = resolve_color(Some(link.color), 0, painter.style, model.options.opacity);
        painter.fill_polygon(&link.polygon, fill);
        let stroke = resolve_color(
            Some(link.color),
            0,
            painter.style,
            (model.options.opacity * 1.35).clamp(0.0, 0.95),
        );
        painter.polyline(&link.polygon, stroke, 0.8, true);
    }
    for node in &layout.nodes {
        let fill = resolve_color(Some(node.color), 0, painter.style, 0.94);
        let stroke = resolve_color(Some(node.color), 0, painter.style, 1.0);
        painter.rect(node.rect, 2.0, fill);
        painter.outline_rect(node.rect, stroke, 1.0);
        paint_flow_label(
            painter,
            &node.name,
            node.label_position,
            node.label_anchor,
            10.5,
            painter.style.plot.label,
        );
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome_plain(
        &layout.frame,
        &[],
        model.options.title.as_deref(),
        None,
        None,
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_chord(
    model: &ChordModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    for ribbon in &layout.ribbons {
        let fill = resolve_color(
            Some(ribbon.color),
            0,
            painter.style,
            model.options.opacity,
        );
        painter.fill_polygon(&ribbon.polygon, fill);
        let stroke = resolve_color(Some(ribbon.color), 0, painter.style, 0.85);
        painter.polyline(&ribbon.polygon, stroke, 0.8, true);
    }
    for group in &layout.groups {
        let fill = resolve_color(Some(group.color), 0, painter.style, 0.94);
        let stroke = resolve_color(Some(group.color), 0, painter.style, 1.0);
        painter.fill_polygon(&group.polygon, fill);
        painter.polyline(&group.polygon, stroke, 1.0, true);
        paint_flow_label(
            painter,
            &group.label,
            group.label_position,
            group.label_anchor,
            10.5,
            painter.style.plot.label,
        );
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome_plain(
        &layout.frame,
        &[],
        model.options.title.as_deref(),
        None,
        None,
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_network(
    model: &NetworkModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    let edge_color = resolve_color(Some(0x94a3b8), 0, painter.style, 0.72);
    for edge in &layout.edges {
        painter.polyline(&[edge.from, edge.to], edge_color, edge.width, false);
    }
    for node in &layout.nodes {
        let fill = resolve_color(
            Some(node.color),
            0,
            painter.style,
            model.options.opacity,
        );
        let stroke = resolve_color(Some(node.color), 0, painter.style, 1.0);
        painter.circle(node.position, node.radius, fill);
        painter.stroke_circle(node.position, node.radius, stroke, 1.4);
        if layout.show_labels
            && let Some(position) = node.label_position
        {
            paint_flow_label(
                painter,
                &node.label,
                position,
                FlowLabelAnchor::Middle,
                10.0,
                painter.style.plot.label,
            );
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    let legend_colors: Vec<Hsla> = layout
        .legend_colors
        .iter()
        .map(|&hex| resolve_color(Some(hex), 0, painter.style, 0.94))
        .collect();
    painter.chrome_plain(
        &layout.frame,
        &legend_colors,
        model.options.title.as_deref(),
        None,
        None,
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_voronoi(
    model: &VoronoiModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    let border = resolve_color(Some(0x334155), 0, painter.style, 0.9);
    for cell in &layout.cells {
        painter.fill_polygon(
            &cell.polygon,
            rgb_hsla(cell.color, model.options.opacity),
        );
        painter.polyline(&cell.polygon, border, 1.0, true);
    }
    let edge_color = resolve_color(Some(0x0f172a), 0, painter.style, 0.55);
    for edge in &layout.delaunay_edges {
        painter.polyline(edge, edge_color, 1.0, false);
    }
    if layout.show_points {
        let fill = hex_hsla(layout.point_color, 0.95);
        let ring = resolve_color(Some(0xffffff), 0, painter.style, 0.95);
        for point in &layout.points {
            painter.stroke_circle(point.position, 4.2, ring, 1.0);
            painter.circle(point.position, 3.2, fill);
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        layout.colorbar.as_ref(),
        &[],
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_sunburst(
    model: &SunburstModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    let edge = resolve_color(Some(0xffffff), 0, painter.style, 0.92);
    for sector in &layout.sectors {
        let color = resolve_color(sector.color, 0, painter.style, model.options.opacity);
        painter.fill_polygon(&sector.polygon, color);
        painter.polyline(&sector.polygon, edge, 1.0, true);
        if let Some(position) = sector.label_position {
            let label = painter.shape(&sector.name, px(9.5), painter.style.foreground);
            let width = f32::from(label.width());
            let origin = painter.origin;
            let _ = label.paint(
                point(
                    px(origin[0] + position[0] - width * 0.5),
                    px(origin[1] + position[1] - 5.0),
                ),
                px(9.5),
                TextAlign::Left,
                None,
                painter.window,
                painter.cx,
            );
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome_plain(
        &layout.frame,
        &[],
        model.options.title.as_deref(),
        None,
        None,
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_icicle(
    model: &IcicleModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    let border = resolve_color(Some(0xffffff), 0, painter.style, 0.35);
    for cell in &layout.cells {
        let color = resolve_color(cell.color, 0, painter.style, model.options.opacity);
        painter.rect(cell.rect, 2.0, color);
        painter.outline_rect(cell.rect, border, 0.8);
        if layout.show_labels && cell.rect.width >= 32.0 && cell.rect.height >= 14.0 {
            let label = painter.shape(&cell.name, px(10.0), painter.style.foreground);
            let width = f32::from(label.width());
            let origin = painter.origin;
            let x = cell.rect.x + (cell.rect.width - width) * 0.5;
            let y = cell.rect.y + cell.rect.height * 0.5 - 5.0;
            let _ = label.paint(
                point(px(origin[0] + x), px(origin[1] + y)),
                px(10.0),
                TextAlign::Left,
                None,
                painter.window,
                painter.cx,
            );
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome_plain(
        &layout.frame,
        &[],
        model.options.title.as_deref(),
        None,
        None,
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_pack(
    model: &PackModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    for circle in &layout.circles {
        let fill = resolve_color(circle.color, 0, painter.style, circle.fill_alpha);
        painter.circle(circle.center, circle.radius, fill);
        let mut stroke = resolve_color(circle.color, 0, painter.style, 0.92);
        stroke.a *= 0.92;
        painter.stroke_circle(circle.center, circle.radius, stroke, 1.2);
        if layout.show_labels && circle.is_leaf && circle.radius >= 14.0 {
            let label = painter.shape(&circle.name, px(9.5), painter.style.foreground);
            let width = f32::from(label.width());
            let origin = painter.origin;
            let _ = label.paint(
                point(
                    px(origin[0] + circle.center[0] - width * 0.5),
                    px(origin[1] + circle.center[1] - 5.0),
                ),
                px(9.5),
                TextAlign::Left,
                None,
                painter.window,
                painter.cx,
            );
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome_plain(
        &layout.frame,
        &[],
        model.options.title.as_deref(),
        None,
        None,
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_tree(
    model: &TreeModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    for link in &layout.links {
        let color = resolve_color(link.color, link.branch_index, painter.style, 0.58);
        painter.polyline(&link.points, color, 1.5, false);
    }
    for node in &layout.nodes {
        let base = resolve_color(node.color, node.branch_index, painter.style, 1.0);
        let fill = if node.is_leaf {
            base
        } else {
            painter.style.plot.background
        };
        painter.circle(node.position, node.radius, fill);
        painter.stroke_circle(node.position, node.radius, base, 1.8);
        if let Some(label_position) = node.label_position {
            let label = painter.shape(&node.name, px(9.8), painter.style.plot.label);
            let width = f32::from(label.width());
            let x = match node.label_anchor {
                TreeLabelAnchor::Start => label_position[0],
                TreeLabelAnchor::Middle => label_position[0] - width * 0.5,
                TreeLabelAnchor::End => label_position[0] - width,
            };
            let origin = painter.origin;
            let _ = label.paint(
                point(px(origin[0] + x), px(origin[1] + label_position[1] - 5.0)),
                px(9.8),
                TextAlign::Left,
                None,
                painter.window,
                painter.cx,
            );
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome_plain(
        &layout.frame,
        &[],
        model.options.title.as_deref(),
        None,
        None,
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_hexbin(
    model: &HexbinModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    let border = resolve_color(Some(0xffffff), 0, painter.style, 0.85);
    for cell in &layout.cells {
        painter.fill_polygon(&cell.polygon, rgb_hsla(cell.color, model.options.opacity));
        painter.polyline(&cell.polygon, border, 0.8, true);
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        layout.colorbar.as_ref(),
        &[],
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_density_contour(
    model: &DensityContourModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    for band in &layout.bands {
        let color = rgb_hsla(band.color, model.options.opacity);
        for ring in &band.rings {
            painter.fill_polygon(ring, color);
        }
        let mut edge = rgb_hsla(band.color, 0.55);
        edge.a *= 0.55;
        for ring in &band.rings {
            painter.polyline(ring, edge, 0.75, true);
        }
    }
    for path in &layout.paths {
        let color = rgb_hsla(path.color, model.options.opacity.max(0.85));
        for ring in &path.rings {
            painter.polyline(ring, color, 1.6, path.closed);
        }
    }
    if model.show_points {
        let color = hex_hsla(layout.point_color, 0.75);
        for point in &layout.points {
            painter.circle(*point, layout.point_radius, color);
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        layout.colorbar.as_ref(),
        &[],
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_violin(
    model: &ViolinModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    for (index, entry) in layout.entries.iter().enumerate() {
        let color = resolve_color(entry.color, index, painter.style, model.options.opacity);
        painter.fill_polygon(&entry.polygon, color);
        let mut stroke_color = resolve_color(entry.color, index, painter.style, 0.95);
        stroke_color.a *= 0.95;
        painter.polyline(&entry.polygon, stroke_color, 1.5, true);
        let dark = resolve_color(Some(0x1e293b), index, painter.style, 0.9);
        painter.line_segment(entry.whisker[0], entry.whisker[1], dark, 1.4);
        painter.rect(entry.box_rect, 1.5, dark);
        painter.circle(entry.median_point, entry.median_radius, painter.style.plot.background);
        for point in &entry.points {
            let mut jitter = resolve_color(entry.color, index, painter.style, 0.78);
            jitter.a *= 0.78;
            painter.circle(*point, 2.0, jitter);
        }
    }
    let colors: Vec<_> = layout
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| resolve_color(entry.color, index, painter.style, 1.0))
        .collect();
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_ridgeline(
    model: &RidgelineModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    for (index, entry) in layout.entries.iter().enumerate() {
        let color = resolve_color(entry.color, index, painter.style, model.options.opacity);
        painter.fill_polygon(&entry.polygon, color);
        let mut stroke_color = resolve_color(entry.color, index, painter.style, 1.0);
        stroke_color.a *= 0.75;
        painter.polyline(&entry.crest, stroke_color, 1.6, false);
        let mut baseline = painter.style.plot.axis;
        baseline.a = 0.6;
        painter.line_segment(entry.baseline[0], entry.baseline[1], baseline, 1.0);
        let label = painter.shape(&entry.label, px(10.0), painter.style.plot.label);
        let width = f32::from(label.width());
        let origin = painter.origin;
        let x = (layout.frame.plot.x - 6.0 - width).max(2.0);
        let y = entry.base_y - 11.0;
        let _ = label.paint(
            point(px(origin[0] + x), px(origin[1] + y)),
            px(10.0),
            TextAlign::Left,
            None,
            painter.window,
            painter.cx,
        );
    }
    let colors: Vec<_> = layout
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| resolve_color(entry.color, index, painter.style, 1.0))
        .collect();
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_polar(
    model: &PolarModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    let grid_color = painter.style.plot.grid;
    for ring in &layout.rings {
        let steps = 64usize;
        let points: Vec<[f32; 2]> = (0..steps)
            .map(|step| {
                let angle = std::f64::consts::TAU * step as f64 / steps as f64;
                [
                    layout.center[0] + ring.radius * angle.cos() as f32,
                    layout.center[1] + ring.radius * angle.sin() as f32,
                ]
            })
            .collect();
        painter.polyline(&points, grid_color, 1.0, true);
        painter.text(
            &ring.label,
            layout.center[0] + 4.0,
            layout.center[1] - ring.radius - 6.0,
            px(9.0),
            painter.style.plot.label,
        );
    }
    for spoke in &layout.spokes {
        painter.line_segment(spoke[0], spoke[1], grid_color, 1.0);
    }
    for axis in &layout.axis_labels {
        let label = painter.shape(&axis.label, px(10.0), painter.style.plot.label);
        let width = f32::from(label.width());
        let x = axis.position[0] - width * 0.5;
        let y = axis.position[1] - 5.0;
        let origin = painter.origin;
        let _ = label.paint(
            point(px(origin[0] + x), px(origin[1] + y)),
            px(10.0),
            TextAlign::Left,
            None,
            painter.window,
            painter.cx,
        );
    }
    for (index, series) in layout.series.iter().enumerate() {
        let points: Vec<[f32; 2]> = series.points.iter().map(|point| point.position).collect();
        let fill = resolve_color(series.color, index, painter.style, model.options.opacity);
        if model.filled && points.len() >= 3 {
            painter.fill_polygon(&points, fill);
        }
        let stroke = resolve_color(series.color, index, painter.style, 1.0);
        painter.polyline(&points, stroke, 2.0, series.closed);
        if model.show_points {
            for point in &points {
                painter.circle(*point, 2.8, stroke);
            }
        }
    }
    let colors: Vec<_> = layout
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| resolve_color(series.color, index, painter.style, 1.0))
        .collect();
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome_plain(
        &layout.frame,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y, 22.0));
    Some((tooltip, layout.frame.plot))
}

fn paint_scatter(
    model: &ScatterModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    for marker in &layout.points {
        let color = resolve_color(marker.color, marker.series, painter.style, model.options.opacity);
        let radius = marker.radius;
        painter.rect(
            Rect::new(
                marker.position[0] - radius,
                marker.position[1] - radius,
                radius * 2.0,
                radius * 2.0,
            ),
            radius,
            color,
        );
    }
    let colors: Vec<_> = model
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| resolve_color(series.color, index, painter.style, 1.0))
        .collect();
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        layout.colorbar.as_ref(),
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y, 18.0));
    Some((tooltip, layout.frame.plot))
}

fn paint_bar(
    model: &BarModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    for bar in &layout.bars {
        let color = resolve_color(bar.color, bar.series, painter.style, model.options.opacity);
        painter.rect(bar.rect, layout.border_radius, color);
    }
    let colors: Vec<_> = model
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| resolve_color(series.color, index, painter.style, 1.0))
        .collect();
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_area(
    model: &AreaModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    for (series_index, layer) in layout.layers.iter().enumerate() {
        if layer.polygon.len() >= 3 {
            let fill = resolve_color(
                layer.color,
                series_index,
                painter.style,
                model.options.opacity,
            );
            painter.fill_polygon(&layer.polygon, fill);
        }
        if layer.top.len() >= 2 {
            let stroke = resolve_color(layer.color, series_index, painter.style, 1.0);
            painter.polyline(&layer.top, stroke, model.stroke_width.max(1.0), false);
        }
    }
    let colors: Vec<_> = model
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| resolve_color(series.color, index, painter.style, 1.0))
        .collect();
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y, 24.0));
    Some((tooltip, layout.frame.plot))
}

fn painter_histogram(
    model: &HistogramModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    let alpha = if model.mode == lace_viz::px::HistMode::Overlay && model.series.len() > 1 {
        model.options.opacity.min(0.58)
    } else {
        model.options.opacity
    };
    for bar in &layout.bars {
        let color = resolve_color(bar.color, bar.series, painter.style, alpha);
        painter.rect(bar.rect, 1.0, color);
    }
    let colors: Vec<_> = model
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| resolve_color(series.color, index, painter.style, 1.0))
        .collect();
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_heatmap(
    model: &HeatmapModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    for cell in &layout.cells {
        let color = rgb_hsla(cell.color, model.options.opacity);
        painter.rect(cell.rect, 0.0, color);
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        layout.colorbar.as_ref(),
        &[],
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_line_static(
    model: &LineModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout: LineLayout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    let plot = layout.frame.plot;
    for (index, series) in layout.series.iter().enumerate() {
        if series.points.len() < 2 {
            continue;
        }
        let color = resolve_color(series.color, index, painter.style, model.options.opacity);
        painter.polyline(&series.points, color, model.stroke_width, false);
        if model.show_points {
            for point in &series.points {
                painter.circle(*point, 2.5, color);
            }
        }
    }
    let colors: Vec<_> = model
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| resolve_color(series.color, index, painter.style, 1.0))
        .collect();
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| {
        let mut best: Option<(f32, [f64; 2])> = None;
        for (series_index, series) in layout.series.iter().enumerate() {
            let Some(source) = model.series.get(series_index) else {
                continue;
            };
            for (position, datum) in series.points.iter().zip(source.points.iter()) {
                let distance = (position[0] - x).hypot(position[1] - y);
                if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                    best = Some((distance, [datum.0, datum.1]));
                }
            }
        }
        let (distance, datum) = best?;
        if distance > 24.0 {
            return None;
        }
        Some(lace_viz::px::layout::tooltip_at(
            [x, y],
            format!(
                "({}, {})",
                lace_viz::px::layout::format_tick(datum[0]),
                lace_viz::px::layout::format_tick(datum[1])
            ),
            layout.frame.size,
        ))
    });
    Some((tooltip, plot))
}

fn paint_dual_axis(
    model: &DualAxisModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    let frame = &layout.frame;
    let plot = frame.plot;
    painter.clip = plot;
    painter.grid(frame, model.options.show_grid);
    for (index, series) in layout.series.iter().enumerate() {
        let color = resolve_color(
            series.color,
            index,
            painter.style,
            model.options.opacity,
        );
        if series.points.len() >= 2 {
            painter.polyline(&series.points, color, model.stroke_width, false);
        }
        if model.show_points || series.points.len() == 1 {
            for point in &series.points {
                painter.circle(*point, model.point_radius, color);
            }
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);

    let inactive = 1.0;
    let active = 2.5;
    let left_width = if model.active_axis == YAxisSide::Left {
        active
    } else {
        inactive
    };
    let right_width = if model.active_axis == YAxisSide::Right {
        active
    } else {
        inactive
    };
    painter.line_segment(
        [plot.x, plot.y],
        [plot.x, plot.bottom()],
        painter.style.plot.axis,
        left_width,
    );
    painter.line_segment(
        [plot.right(), plot.y],
        [plot.right(), plot.bottom()],
        painter.style.plot.axis,
        right_width,
    );
    painter.line_segment(
        [plot.x, plot.bottom()],
        [plot.right(), plot.bottom()],
        painter.style.plot.axis,
        1.0,
    );

    let font_size = painter.style.plot.font_size;
    let label_color = painter.style.plot.label;
    for tick in &frame.x_ticks {
        let label = painter.shape(&tick.label, font_size, label_color);
        let x = tick.position - f32::from(label.width()) * 0.5;
        let y = plot.bottom() + 3.0;
        let _ = label.paint(
            point(px(painter.origin[0] + x), px(painter.origin[1] + y)),
            font_size,
            TextAlign::Left,
            None,
            painter.window,
            painter.cx,
        );
    }
    let left_color = if model.active_axis == YAxisSide::Left {
        painter.style.foreground
    } else {
        label_color
    };
    for tick in &frame.y_ticks {
        let label = painter.shape(&tick.label, font_size, left_color);
        let x = plot.x - 6.0 - f32::from(label.width());
        let y = tick.position - f32::from(font_size) * 0.5;
        let _ = label.paint(
            point(px(painter.origin[0] + x), px(painter.origin[1] + y)),
            font_size,
            TextAlign::Left,
            None,
            painter.window,
            painter.cx,
        );
    }
    let right_color = if model.active_axis == YAxisSide::Right {
        painter.style.foreground
    } else {
        label_color
    };
    for tick in &layout.right_ticks {
        let label = painter.shape(&tick.label, font_size, right_color);
        let x = plot.right() + 6.0;
        let y = tick.position - f32::from(font_size) * 0.5;
        let _ = label.paint(
            point(px(painter.origin[0] + x), px(painter.origin[1] + y)),
            font_size,
            TextAlign::Left,
            None,
            painter.window,
            painter.cx,
        );
    }
    if let (Some(rect), Some(text)) = (frame.title, model.options.title.as_deref()) {
        let title_size = px(12.0);
        let label = painter.shape(text, title_size, painter.style.foreground);
        let x = rect.x + (rect.width - f32::from(label.width())) * 0.5;
        let y = rect.y + 3.0;
        let _ = label.paint(
            point(px(painter.origin[0] + x), px(painter.origin[1] + y)),
            title_size,
            TextAlign::Left,
            None,
            painter.window,
            painter.cx,
        );
    }
    if let (Some(rect), Some(text)) = (frame.x_label, model.options.x_label.as_deref()) {
        let label = painter.shape(text, font_size, label_color);
        let x = rect.x + (rect.width - f32::from(label.width())) * 0.5;
        let y = rect.y + 1.0;
        let _ = label.paint(
            point(px(painter.origin[0] + x), px(painter.origin[1] + y)),
            font_size,
            TextAlign::Left,
            None,
            painter.window,
            painter.cx,
        );
    }
    if let (Some(rect), Some(text)) = (frame.y_label, model.options.y_label.as_deref()) {
        painter.text(text, rect.x, rect.y, font_size, left_color);
    }
    if let Some(text) = model.right_y_label.as_deref() {
        let label = painter.shape(text, font_size, right_color);
        let x = plot.right() + 4.0;
        let y = (plot.y - f32::from(font_size) - 2.0).max(2.0);
        let _ = label.paint(
            point(px(painter.origin[0] + x), px(painter.origin[1] + y)),
            font_size,
            TextAlign::Left,
            None,
            painter.window,
            painter.cx,
        );
    }
    if let Some(legend) = &frame.legend {
        for slot in &legend.items {
            let color = resolve_color(
                model.series.get(slot.series).and_then(|series| series.color),
                slot.series,
                painter.style,
                1.0,
            );
            painter.rect(slot.marker, 2.0, color);
            let label = painter.shape(&slot.label, font_size, label_color);
            let x = slot.label_rect.x;
            let y = slot.label_rect.y + 3.0;
            let _ = label.paint(
                point(px(painter.origin[0] + x), px(painter.origin[1] + y)),
                font_size,
                TextAlign::Left,
                None,
                painter.window,
                painter.cx,
            );
        }
    }
    painter.annotations(frame);
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y, 18.0));
    Some((tooltip, plot))
}

fn paint_boxplot(
    model: &BoxModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    let palette = painter.style.plot.palette(0);
    let mut outline = painter.style.plot.axis;
    outline.a = outline.a.max(0.9);
    let box_color = resolve_color(layout.box_color, 0, painter.style, 0.45);
    let median_color = layout
        .median_color
        .map_or_else(|| palette, |hex| hex_hsla(hex, 1.0));
    let whisker_color = layout.whisker_color.map_or(outline, |hex| hex_hsla(hex, 1.0));
    let outlier_color = layout
        .outlier_color
        .map_or_else(|| palette, |hex| hex_hsla(hex, 1.0));
    for entry in &layout.boxes {
        painter.rect(entry.rect, 1.0, box_color);
        painter.outline_rect(entry.rect, outline, layout.stroke_width);
        painter.line_segment(
            entry.median[0],
            entry.median[1],
            median_color,
            layout.stroke_width.max(1.5),
        );
        painter.line_segment(
            entry.whisker_low[0],
            entry.whisker_low[1],
            whisker_color,
            layout.stroke_width,
        );
        painter.line_segment(
            entry.whisker_high[0],
            entry.whisker_high[1],
            whisker_color,
            layout.stroke_width,
        );
        painter.line_segment(
            entry.cap_low[0],
            entry.cap_low[1],
            whisker_color,
            layout.stroke_width,
        );
        painter.line_segment(
            entry.cap_high[0],
            entry.cap_high[1],
            whisker_color,
            layout.stroke_width,
        );
        if layout.show_outliers {
            for outlier in &entry.outliers {
                painter.circle(*outlier, layout.outlier_radius, outlier_color);
            }
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        None,
        &[box_color],
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_pie(
    model: &PieModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    for slice in &layout.slices {
        let color = resolve_color(
            slice.color.or(model.options.color),
            slice.index,
            painter.style,
            model.options.opacity.min(0.95),
        );
        painter.fill_polygon(&slice.points, color);
        let mut border = painter.style.plot.background;
        border.a = 0.8;
        let mut ring = slice.points.clone();
        if let Some(first) = ring.first().copied() {
            ring.push(first);
        }
        painter.polyline(&ring, border, 1.0, false);
        if let Some(position) = slice.label_position
            && slice.fraction > 0.035
        {
            let label = format!("{:.0}%", slice.fraction * 100.0);
            let text = painter.shape(&label, px(9.0), painter.style.foreground);
            let width = f32::from(text.width());
            let anchor = [
                position[0] - width * 0.5,
                position[1] - 5.0,
            ];
            let origin = painter.origin;
            let _ = text.paint(
                point(px(origin[0] + anchor[0]), px(origin[1] + anchor[1])),
                px(9.0),
                TextAlign::Left,
                None,
                painter.window,
                painter.cx,
            );
        }
    }
    let colors: Vec<_> = (0..layout.slices.len())
        .map(|index| {
            let slice = &layout.slices[index];
            resolve_color(
                slice.color.or(model.options.color),
                index,
                painter.style,
                1.0,
            )
        })
        .collect();
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        None,
        None,
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_contour(
    model: &ContourModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    for band in &layout.bands {
        let color = rgb_hsla(band.color, model.options.opacity);
        for ring in &band.rings {
            painter.fill_polygon(ring, color);
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        layout.colorbar.as_ref(),
        &[],
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_isoline(
    model: &IsolineModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    painter.grid(&layout.frame, model.options.show_grid);
    for path in &layout.paths {
        let color = path.color.map_or_else(
            || rgb_hsla(path.rgb, model.options.opacity),
            |hex| hex_hsla(hex, model.options.opacity),
        );
        for ring in &path.rings {
            painter.polyline(ring, color, layout.stroke_width, false);
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        layout.colorbar.as_ref(),
        &[],
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y, 16.0));
    Some((tooltip, layout.frame.plot))
}

fn paint_treemap(
    model: &TreemapModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.clip = layout.frame.plot;
    for cell in &layout.cells {
        let color = resolve_color(
            cell.color,
            cell.category_index,
            painter.style,
            0.85,
        );
        painter.rect(cell.rect, 0.0, color);
        let mut line = painter.style.plot.axis;
        line.a = 0.7;
        painter.outline_rect(cell.rect, line, 1.0);
        if layout.show_labels && cell.rect.width > 34.0 && cell.rect.height > 16.0 {
            let color = painter.style.foreground;
            let label = painter.shape(&cell.name, px(9.0), color);
            let width = f32::from(label.width());
            let origin = painter.origin;
            let x = cell.rect.x + (cell.rect.width - width) * 0.5;
            let y = cell.rect.y + cell.rect.height * 0.5 - 5.0;
            let _ = label.paint(
                point(px(origin[0] + x), px(origin[1] + y)),
                px(9.0),
                TextAlign::Left,
                None,
                painter.window,
                painter.cx,
            );
        }
    }
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    painter.chrome(
        &layout.frame,
        None,
        &[],
        model.options.title.as_deref(),
        None,
        None,
    );
    let tooltip = hover.and_then(|[x, y]| layout.tooltip_at(x, y));
    Some((tooltip, layout.frame.plot))
}

fn paint_facet(
    model: &FacetModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<(Option<Tooltip>, Rect)> {
    let layout = layout_facets(
        model.rows,
        model.cols,
        model.gap,
        canvas[0],
        canvas[1],
        model.title.as_deref(),
    )
    .ok()?;
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    if let (Some(rect), Some(title)) = (layout.frame.title, model.title.as_deref()) {
        let title_size = px(12.0);
        let label = painter.shape(title, title_size, painter.style.foreground);
        let width = f32::from(label.width());
        let origin = painter.origin;
        let _ = label.paint(
            point(
                px(origin[0] + rect.x + (rect.width - width) * 0.5),
                px(origin[1] + rect.y + 3.0),
            ),
            title_size,
            TextAlign::Left,
            None,
            painter.window,
            painter.cx,
        );
    }
    let base_origin = painter.origin;
    let mut tooltip = None;
    for cell in &layout.cells {
        let Some(child) = model
            .cells
            .iter()
            .find(|entry| entry.row == cell.row && entry.col == cell.col)
        else {
            continue;
        };
        let child_size = [cell.rect.width, cell.rect.height];
        let child_hover = hover.and_then(|[x, y]| {
            if cell.rect.contains(x, y) {
                Some([x - cell.rect.x, y - cell.rect.y])
            } else {
                None
            }
        });
        painter.origin = [
            base_origin[0] + cell.rect.x,
            base_origin[1] + cell.rect.y,
        ];
        if let Some((Some(mut tip), _)) =
            paint_model(&child.model, painter, child_size, child_hover)
        {
            tip.rect.x += cell.rect.x;
            tip.rect.y += cell.rect.y;
            tip.anchor[0] += cell.rect.x;
            tip.anchor[1] += cell.rect.y;
            tooltip = Some(tip);
        }
    }
    painter.origin = base_origin;
    painter.clip = Rect::new(0.0, 0.0, canvas[0], canvas[1]);
    let mut border = painter.style.plot.axis;
    border.a = 0.6;
    for cell in &layout.cells {
        painter.outline_rect(cell.rect, border, 1.0);
    }
    Some((tooltip, layout.frame.plot))
}
