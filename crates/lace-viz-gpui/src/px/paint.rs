//! Painting the `px` charts with `gpui_kit` paths, quads and shaped text.

use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::gpui::{BorderStyle, quad, size, transparent_black};
use gpui_kit::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, Hsla, InspectorElementId, LayoutId,
    PathBuilder, Pixels, Rgba, ShapedLine, SharedString, Size, Style, TextAlign, TextRun, Window,
    point, px, relative,
};

use super::{
    AreaModel, BarModel, ChartModel, ChartView, ColorbarLayout, FrameLayout, HeatmapModel,
    HistogramModel, PxStyle, Rect, ScatterModel, Tooltip, hex_hsla,
};
use lace_viz::px::Rgb;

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
        self.view
            .update(cx, |view, cx| view.paint(bounds, window, cx));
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

struct Painter<'a> {
    style: &'a PxStyle,
    origin: [f32; 2],
    window: &'a mut Window,
    cx: &'a mut App,
}

impl Painter<'_> {
    fn rect(&mut self, rect: Rect, radius: f32, color: Hsla) {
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
        let hover = self.hover;
        let mut painter = Painter {
            style: &style,
            origin,
            window,
            cx,
        };
        let canvas = [width, height];
        let tooltip = match &self.model {
            ChartModel::Line(_) => None,
            ChartModel::Scatter(model) => paint_scatter(model, &mut painter, canvas, hover),
            ChartModel::Bar(model) => paint_bar(model, &mut painter, canvas, hover),
            ChartModel::Area(model) => paint_area(model, &mut painter, canvas, hover),
            ChartModel::Histogram(model) => painter_histogram(model, &mut painter, canvas, hover),
            ChartModel::Heatmap(model) => paint_heatmap(model, &mut painter, canvas, hover),
        };
        if let Some(tooltip) = tooltip {
            painter.tooltip(&tooltip);
        }
    }
}

fn paint_scatter(
    model: &ScatterModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<Tooltip> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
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
    painter.chrome(
        &layout.frame,
        layout.colorbar.as_ref(),
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    hover.and_then(|[x, y]| layout.tooltip_at(x, y, 18.0))
}

fn paint_bar(
    model: &BarModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<Tooltip> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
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
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    hover.and_then(|[x, y]| layout.tooltip_at(x, y))
}

fn paint_area(
    model: &AreaModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<Tooltip> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.grid(&layout.frame, model.options.show_grid);
    let plot = layout.frame.plot;
    let clamp = |[x, y]: [f32; 2]| {
        [
            x.clamp(plot.x, plot.right()),
            y.clamp(plot.y, plot.bottom()),
        ]
    };
    for (series_index, layer) in layout.layers.iter().enumerate() {
        if layer.polygon.len() < 3 {
            continue;
        }
        let fill = resolve_color(
            layer.color,
            series_index,
            painter.style,
            model.options.opacity,
        );
        let mut path = PathBuilder::fill();
        let mut vertices = layer.polygon.iter().map(|vertex| {
            let [x, y] = clamp(*vertex);
            point(
                px(painter.origin[0] + x),
                px(painter.origin[1] + y),
            )
        });
        if let Some(first) = vertices.next() {
            path.move_to(first);
            for next in vertices {
                path.line_to(next);
            }
            path.close();
            if let Ok(path) = path.build() {
                painter.window.paint_path(path, fill);
            }
        }
        if layer.top.len() >= 2 {
            let stroke = resolve_color(layer.color, series_index, painter.style, 1.0);
            let mut path = PathBuilder::stroke(px(model.stroke_width.max(1.0)));
            let mut vertices = layer.top.iter().map(|vertex| {
                let [x, y] = clamp(*vertex);
                point(
                    px(painter.origin[0] + x),
                    px(painter.origin[1] + y),
                )
            });
            if let Some(first) = vertices.next() {
                path.move_to(first);
                for next in vertices {
                    path.line_to(next);
                }
                if let Ok(path) = path.build() {
                    painter.window.paint_path(path, stroke);
                }
            }
        }
    }
    let colors: Vec<_> = model
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| resolve_color(series.color, index, painter.style, 1.0))
        .collect();
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    hover.and_then(|[x, y]| layout.tooltip_at(x, y, 24.0))
}

fn painter_histogram(
    model: &HistogramModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<Tooltip> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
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
    painter.chrome(
        &layout.frame,
        None,
        &colors,
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    hover.and_then(|[x, y]| layout.tooltip_at(x, y))
}

fn paint_heatmap(
    model: &HeatmapModel,
    painter: &mut Painter<'_>,
    canvas: [f32; 2],
    hover: Option<[f32; 2]>,
) -> Option<Tooltip> {
    let layout = model.layout(canvas[0], canvas[1]).ok()?;
    painter.grid(&layout.frame, model.options.show_grid);
    for cell in &layout.cells {
        let color = rgb_hsla(cell.color, model.options.opacity);
        painter.rect(cell.rect, 0.0, color);
    }
    painter.chrome(
        &layout.frame,
        layout.colorbar.as_ref(),
        &[],
        model.options.title.as_deref(),
        model.options.x_label.as_deref(),
        model.options.y_label.as_deref(),
    );
    hover.and_then(|[x, y]| layout.tooltip_at(x, y))
}
