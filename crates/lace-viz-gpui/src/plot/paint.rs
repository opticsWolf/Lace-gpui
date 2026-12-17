//! Painting a [`LinePlot`]: the element wrapper and the canvas-level drawing.

use gpui_kit::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, InspectorElementId, LayoutId,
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
        self.plot
            .update(cx, |plot, cx| plot.paint(bounds, window, cx));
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
        let clamp = |[x, y]: [f32; 2]| {
            point(
                px((origin[0] + x).clamp(origin[0] + left, origin[0] + right)),
                px((origin[1] + y).clamp(origin[1] + top, origin[1] + bottom)),
            )
        };
        for series in &geometry.series {
            if series.points.len() < 2 {
                continue;
            }
            let mut path = PathBuilder::stroke(px(1.5));
            let mut points = series.points.iter();
            if let Some(first) = points.next() {
                path.move_to(clamp(*first));
                for next in points {
                    path.line_to(clamp(*next));
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, series.color);
            }
        }
    }
}

/// Shapes one tick label in the window's font, optionally in the style's
/// family.
fn shape_label(
    window: &mut Window,
    text: gpui_kit::SharedString,
    size: Pixels,
    color: gpui_kit::Hsla,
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
