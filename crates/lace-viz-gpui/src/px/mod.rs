//! GPUI elements for the `px`-style chart builders.
//!
//! Builders live in [`lace_viz::px`] (pure validation, layout, scales, colour
//! scales and hover hit-testing). This module adds the GPUI half: a
//! [`BuildChart`] extension trait whose `.build(cx)` resolves a builder into a
//! [`ChartView`] entity painted with `gpui_kit` paths, quads and text.
//!
//! Line charts are drawn by the existing streaming [`crate::LinePlot`], so
//! they keep viewport decimation, drag-to-pan and wheel zoom. Scatter, bar,
//! area, histogram and heatmap charts paint from their pure layouts and show
//! hover tooltips. Colours come from the active gpui-kit theme through
//! [`PlotStyle::from_theme`] unless a builder sets an explicit `0xRRGGBB`.

mod paint;

pub use lace_viz::px::*;

use gpui_kit::component::theme::{ActiveTheme, Theme};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Hsla, InteractiveElement as _, IntoElement, MouseMoveEvent,
    ParentElement as _, Render, Rgba, SharedString, Styled as _, Window, div, px,
};

use crate::plot::{LinePlot, PlotStyle};

/// Theme colours used by the `px` painter.
#[derive(Clone, Debug, PartialEq)]
pub struct PxStyle {
    /// Frame, axis, grid, tick and palette colours (shared with `LinePlot`).
    pub plot: PlotStyle,
    /// Foreground text colour for titles and labels.
    pub foreground: Hsla,
    /// Muted text colour.
    pub muted: Hsla,
    /// Tooltip background.
    pub tooltip_bg: Hsla,
    /// Tooltip border.
    pub tooltip_border: Hsla,
    /// Tooltip text.
    pub tooltip_text: Hsla,
}

impl PxStyle {
    /// Derives the chart palette and typography from the active theme.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let colors = &theme.colors;
        Self {
            plot: PlotStyle::from_theme(theme),
            foreground: colors.foreground,
            muted: colors.muted_foreground,
            tooltip_bg: colors.popover,
            tooltip_border: colors.border,
            tooltip_text: colors.popover_foreground,
        }
    }
}

/// Converts a `0xRRGGBB` literal to an HSLA colour.
pub(crate) fn hex_hsla(hex: u32, alpha: f32) -> Hsla {
    Hsla::from(Rgba {
        r: f32::from(((hex >> 16) & 0xff) as u8) / 255.0,
        g: f32::from(((hex >> 8) & 0xff) as u8) / 255.0,
        b: f32::from((hex & 0xff) as u8) / 255.0,
        a: alpha,
    })
}

/// A resolved chart model, one variant per ported chart kind.
#[derive(Clone, Debug)]
pub enum ChartModel {
    /// Line chart.
    Line(LineModel),
    /// Scatter chart.
    Scatter(ScatterModel),
    /// Bar chart.
    Bar(BarModel),
    /// Area chart.
    Area(AreaModel),
    /// Histogram.
    Histogram(HistogramModel),
    /// Heatmap.
    Heatmap(HeatmapModel),
}

impl ChartModel {
    fn preferred_size(&self) -> Option<[f32; 2]> {
        match self {
            Self::Line(model) => model.options.size,
            Self::Scatter(model) => model.options.size,
            Self::Bar(model) => model.options.size,
            Self::Area(model) => model.options.size,
            Self::Histogram(model) => model.options.size,
            Self::Heatmap(model) => model.options.size,
        }
    }
}

/// Resolves a `px` builder into an entity that renders a chart.
pub trait BuildChart: 'static {
    /// Validates and resolves the builder into a model.
    fn into_chart_model(self) -> Result<ChartModel, ChartError>;

    /// Resolves and builds a GPUI entity for this chart.
    ///
    /// Returns the validation error when the builder is missing an accessor,
    /// has mismatched data lengths or uses an invalid scale/range.
    fn build(self, cx: &mut App) -> Result<Entity<ChartView>, ChartError>
    where
        Self: Sized,
    {
        let model = self.into_chart_model()?;
        Ok(cx.new(|cx| ChartView::new(model, cx)))
    }
}

impl<T: 'static> BuildChart for LineChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Line(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for ScatterChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Scatter(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for BarChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Bar(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for AreaChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Area(self.resolve()?))
    }
}

impl<T: 'static> BuildChart for HistogramChart<T> {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Histogram(self.resolve()?))
    }
}

impl BuildChart for HeatmapChart {
    fn into_chart_model(self) -> Result<ChartModel, ChartError> {
        Ok(ChartModel::Heatmap(self.resolve()?))
    }
}

/// A GPUI view that paints one ported `px` chart.
pub struct ChartView {
    model: ChartModel,
    line_plot: Option<Entity<LinePlot>>,
    hover: Option<[f32; 2]>,
    origin: [f32; 2],
    _theme_subscription: gpui_kit::Subscription,
}

impl ChartView {
    /// Creates a view for a resolved model.
    pub fn new(model: ChartModel, cx: &mut Context<Self>) -> Self {
        let line_plot = match &model {
            ChartModel::Line(line) => {
                let style = PlotStyle::from_theme(cx.theme());
                let mut plot = LinePlot::new(style);
                for (index, series) in line.series.iter().enumerate() {
                    let name = series
                        .label
                        .clone()
                        .unwrap_or_else(|| format!("series {}", index + 1));
                    let handle = plot.add_series(name);
                    plot.extend(handle, series.points.iter().copied());
                    if let Some(hex) = series.color {
                        plot.set_series_color(handle, hex_hsla(hex, 1.0));
                    }
                }
                plot.set_x_domain(line.x_domain);
                plot.set_y_domain(Some(line.y_domain));
                Some(cx.new(|_| plot))
            }
            _ => None,
        };
        let theme_subscription = cx.observe_global::<Theme>(|_, cx| cx.notify());
        Self {
            model,
            line_plot,
            hover: None,
            origin: [0.0, 0.0],
            _theme_subscription: theme_subscription,
        }
    }

    /// The resolved model behind this view.
    #[must_use]
    pub fn model(&self) -> &ChartModel {
        &self.model
    }

    fn on_hover(&mut self, position: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut Context<Self>) {
        let local = [
            f32::from(position.x) - self.origin[0],
            f32::from(position.y) - self.origin[1],
        ];
        if self.hover != Some(local) {
            self.hover = Some(local);
            cx.notify();
        }
    }

    fn clear_hover(&mut self, cx: &mut Context<Self>) {
        if self.hover.take().is_some() {
            cx.notify();
        }
    }
}

impl Render for ChartView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_style = PxStyle::from_theme(cx.theme());
        if let Some(plot) = self.line_plot.clone() {
            plot.update(cx, |plot, _| {
                if plot.style() != &theme_style.plot {
                    plot.set_style(theme_style.plot.clone());
                }
            });
            let model = match &self.model {
                ChartModel::Line(model) => model,
                _ => return div().into_any_element(),
            };
            let mut container = div()
                .flex()
                .flex_col()
                .bg(theme_style.plot.background);
            container = match model.options.size {
                Some([width, height]) => container.w(px(width)).h(px(height)),
                None => container.size_full(),
            };
            if let Some(title) = &model.options.title {
                container = container.child(
                    div()
                        .h(px(22.0))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .text_color(theme_style.foreground)
                        .child(SharedString::from(title.clone())),
                );
            }
            return container
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(self.line_plot.clone().expect("line plot exists")),
                )
                .into_any_element();
        }
        let view = cx.entity();
        let mut container = div()
            .relative()
            .bg(theme_style.plot.background)
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.on_hover(event.position, cx);
            }))
            .on_mouse_exit(cx.listener(|this, _, _, cx| this.clear_hover(cx)));
        container = match self.model.preferred_size() {
            Some([width, height]) => container.w(px(width)).h(px(height)),
            None => container.size_full(),
        };
        container
            .child(paint::ChartElement { view })
            .into_any_element()
    }
}
