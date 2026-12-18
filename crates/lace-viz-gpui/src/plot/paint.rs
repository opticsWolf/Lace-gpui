//! Painting a [`LinePlot`]: the element wrapper, canvas-level drawing and
//! hover tooltip/crosshair overlays.

use gpui_kit::ContentMask;
use gpui_kit::gpui::{BorderStyle, quad, size, transparent_black};
use gpui_kit::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, Hsla, InspectorElementId, LayoutId,
    PathBuilder, Pixels, Size, Style, TextAlign, TextRun, Window, point, px, relative,
};

use super::{LinePlot, PlotGeometry};

/// The GPUI element that paints a plot inside its bounds.
pub(super) struct PlotElement {
    pub(super) plot: Entity<LinePlot>,
}

impl Element for PlotElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::View(self.plot.entity_id()))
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
        window.with_content_mask(
            Some(ContentMask { bounds }),
            |window| {
                self.plot
                    .update(cx, |plot, cx| plot.paint(bounds, window, cx));
            },
        );
    }
}

impl LinePlot {
    /// Lays the plot out for `bounds`, caches the result for the next pointer
    /// event, and paints it.
    pub(super) fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let geometry = self.layout(bounds.origin, bounds.size);
        if !geometry.is_drawable() {
            return;
        }
        let origin = [f32::from(bounds.origin.x), f32::from(bounds.origin.y)];
        self.paint_grid(&geometry, origin, window);
        self.paint_axes(&geometry, origin, window);
        self.paint_labels(&geometry, origin, window, cx);
        self.paint_series(&geometry, origin, window);
        self.paint_hover(&geometry, bounds, window, cx);
        self.paint_box_zoom(&geometry, origin, window);
    }

    /// The translucent rectangle drawn while dragging a box zoom.
    fn paint_box_zoom(&self, geometry: &PlotGeometry, origin: [f32; 2], window: &mut Window) {
        let Some((x0, y0, x1, y1)) = self.interaction.current_brush_selection() else {
            return;
        };
        let [left, top, right, bottom] = geometry.plot;
        let plot_w = right - left;
        let plot_h = bottom - top;
        let rx0 = x0.min(x1).clamp(0.0, plot_w);
        let rx1 = x0.max(x1).clamp(0.0, plot_w);
        let ry0 = y0.min(y1).clamp(0.0, plot_h);
        let ry1 = y0.max(y1).clamp(0.0, plot_h);
        if rx1 <= rx0 || ry1 <= ry0 {
            return;
        }
        let fill_bounds = Bounds::new(
            point(px(origin[0] + left + rx0), px(origin[1] + top + ry0)),
            size(px(rx1 - rx0), px(ry1 - ry0)),
        );
        let mut fill = self.style.axis;
        fill.a = 0.15;
        window.paint_quad(quad(
            fill_bounds,
            px(0.0),
            fill,
            px(0.0),
            transparent_black(),
            BorderStyle::Solid,
        ));
        let mut path = PathBuilder::stroke(px(1.0));
        path.move_to(point(px(origin[0] + left + rx0), px(origin[1] + top + ry0)));
        path.line_to(point(px(origin[0] + left + rx1), px(origin[1] + top + ry0)));
        path.line_to(point(px(origin[0] + left + rx1), px(origin[1] + top + ry1)));
        path.line_to(point(px(origin[0] + left + rx0), px(origin[1] + top + ry1)));
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, self.style.axis);
        }
    }

    /// Gridlines at every tick on both axes.
    fn paint_grid(&self, geometry: &PlotGeometry, origin: [f32; 2], window: &mut Window) {
        if !self.grid {
            return;
        }
        let [left, top, right, bottom] = geometry.plot;
        let mut path = PathBuilder::stroke(px(1.0));
        for tick in &geometry.x_ticks {
            let x = origin[0] + tick.position;
            path.move_to(point(px(x), px(origin[1] + top)));
            path.line_to(point(px(x), px(origin[1] + bottom)));
        }
        for tick in &geometry.y_ticks {
            let y = origin[1] + tick.position;
            path.move_to(point(px(origin[0] + left), px(y)));
            path.line_to(point(px(origin[0] + right), px(y)));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, self.style.grid);
        }
    }

    /// The left and bottom axis baselines.
    fn paint_axes(&self, geometry: &PlotGeometry, origin: [f32; 2], window: &mut Window) {
        let [left, top, right, bottom] = geometry.plot;
        let mut path = PathBuilder::stroke(px(1.0));
        path.move_to(point(px(origin[0] + left), px(origin[1] + top)));
        path.line_to(point(px(origin[0] + left), px(origin[1] + bottom)));
        path.line_to(point(px(origin[0] + right), px(origin[1] + bottom)));
        if let Ok(path) = path.build() {
            window.paint_path(path, self.style.axis);
        }
    }

    /// Tick labels: X below the axis, Y right-aligned in the left margin.
    fn paint_labels(
        &self,
        geometry: &PlotGeometry,
        origin: [f32; 2],
        window: &mut Window,
        cx: &mut App,
    ) {
        let size = self.style.font_size;
        let [left, _, _, bottom] = geometry.plot;
        for tick in &geometry.x_ticks {
            let text = shape_label(
                window,
                tick.label.clone(),
                size,
                self.style.label,
                self.style.font_family.as_ref(),
            );
            let x = origin[0] + tick.position - f32::from(text.width()) * 0.5;
            let y = origin[1] + bottom + 3.0;
            let _ = text.paint(
                point(px(x), px(y)),
                size,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        for tick in &geometry.y_ticks {
            let text = shape_label(
                window,
                tick.label.clone(),
                size,
                self.style.label,
                self.style.font_family.as_ref(),
            );
            let x = origin[0] + left - 6.0 - f32::from(text.width());
            let y = origin[1] + tick.position - f32::from(size) * 0.5;
            let _ = text.paint(
                point(px(x), px(y)),
                size,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }

    /// One stroked polyline per series, clipped to the plot area.
    fn paint_series(&self, geometry: &PlotGeometry, origin: [f32; 2], window: &mut Window) {
        let [left, top, right, bottom] = geometry.plot;
        let plot_bounds = Bounds::new(
            point(px(origin[0] + left), px(origin[1] + top)),
            size(px(right - left), px(bottom - top)),
        );
        window.with_content_mask(
            Some(ContentMask { bounds: plot_bounds }),
            |window| {
                for series in &geometry.series {
                    if series.points.len() < 2 {
                        continue;
                    }
                    let map = |[x, y]: [f32; 2]| {
                        point(px(origin[0] + x), px(origin[1] + y))
                    };
                    let mut path = PathBuilder::stroke(px(series.stroke_width));
                    let mut points = series.points.iter();
                    if let Some(first) = points.next() {
                        path.move_to(map(*first));
                        for next in points {
                            path.line_to(map(*next));
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, series.color);
                    }
                    if self.show_points {
                        for point in &series.points {
                            if point[0] >= left
                                && point[0] <= right
                                && point[1] >= top
                                && point[1] <= bottom
                            {
                                paint_dot(window, map(*point), 2.5, series.color);
                            }
                        }
                    }
                }
            },
        );
    }

    /// Crosshair, nearest-point marker and tooltip for the hovered position.
    fn paint_hover(
        &self,
        geometry: &PlotGeometry,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(hover) = self.hover else {
            return;
        };
        let Some(layout) = &self.layout else {
            return;
        };
        let local = [
            f32::from(hover.x - bounds.origin.x),
            f32::from(hover.y - bounds.origin.y),
        ];
        let [left, top, right, bottom] = geometry.plot;
        if local[0] < left || local[0] > right || local[1] < top || local[1] > bottom {
            return;
        }
        let origin = [f32::from(bounds.origin.x), f32::from(bounds.origin.y)];
        let mut best: Option<(f32, usize, [f32; 2])> = None;
        for (index, series) in geometry.series.iter().enumerate() {
            for point in &series.points {
                let dx = point[0] - local[0];
                let dy = point[1] - local[1];
                let distance = dx * dx + dy * dy;
                if best.is_none_or(|(best_distance, _, _)| distance < best_distance) {
                    best = Some((distance, index, *point));
                }
            }
        }
        let (distance, series_index, marker) = match best {
            Some(value) if value.0 <= 24.0 * 24.0 => value,
            _ => return,
        };
        let color = geometry
            .series
            .get(series_index)
            .map_or(self.style.palette(0), |series| series.color);
        if self.show_crosshair {
            let mut path = PathBuilder::stroke(px(1.0));
            path.move_to(point(px(origin[0] + marker[0]), px(origin[1] + top)));
            path.line_to(point(
                px(origin[0] + marker[0]),
                px(origin[1] + bottom),
            ));
            path.move_to(point(px(origin[0] + left), px(origin[1] + marker[1])));
            path.line_to(point(
                px(origin[0] + right),
                px(origin[1] + marker[1]),
            ));
            if let Ok(path) = path.build() {
                window.paint_path(path, self.style.grid);
            }
        }
        paint_dot(
            window,
            point(px(origin[0] + marker[0]), px(origin[1] + marker[1])),
            4.0,
            color,
        );
        if !self.show_tooltip {
            return;
        }
        let domain_x = layout.x.invert(marker[0]).unwrap_or(geometry.x_domain[0]);
        let domain_y = layout.y.invert(marker[1]).unwrap_or(geometry.y_domain[0]);
        let name = self
            .series_name(series_index)
            .unwrap_or("series")
            .to_owned();
        let text = format!("{name}: ({domain_x:.3}, {domain_y:.3})");
        let font_size = px(10.0);
        let label = shape_label(
            window,
            text.into(),
            font_size,
            self.style.label,
            self.style.font_family.as_ref(),
        );
        let width = f32::from(label.width()) + 16.0;
        let height = 22.0;
        let box_x = (marker[0] + 10.0)
            .min(right - width - 2.0)
            .max(left + 2.0);
        let box_y = (marker[1] - height - 8.0).max(top + 2.0);
        let bounds = Bounds::new(
            point(
                px(origin[0] + box_x),
                px(origin[1] + box_y),
            ),
            size(px(width), px(height)),
        );
        window.paint_quad(quad(
            bounds,
            px(3.0),
            self.style.background,
            px(1.0),
            self.style.axis,
            BorderStyle::Solid,
        ));
        let _ = label.paint(
            point(
                px(origin[0] + box_x + 8.0),
                px(origin[1] + box_y + 4.0),
            ),
            font_size,
            TextAlign::Left,
            None,
            window,
            cx,
        );
        let _ = distance;
    }
}

fn paint_dot(window: &mut Window, center: gpui_kit::Point<Pixels>, radius: f32, color: Hsla) {
    let bounds = Bounds::new(
        point(
            px(f32::from(center.x) - radius),
            px(f32::from(center.y) - radius),
        ),
        size(px(radius * 2.0), px(radius * 2.0)),
    );
    window.paint_quad(quad(
        bounds,
        px(radius),
        color,
        px(0.0),
        transparent_black(),
        BorderStyle::Solid,
    ));
}

/// Shapes one tick label in the window's font, optionally in the style's
/// family.
fn shape_label(
    window: &mut Window,
    text: gpui_kit::SharedString,
    size: Pixels,
    color: Hsla,
    family: Option<&gpui_kit::SharedString>,
) -> gpui_kit::ShapedLine {
    let mut style = window.text_style();
    if let Some(family) = family {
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
    window
        .text_system()
        .shape_line(text, size, std::slice::from_ref(&run), None)
}
