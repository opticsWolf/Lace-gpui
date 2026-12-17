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
// crates/gpui-px/src/lib/misc.rs and the builder blocks of the px charts.
//! Builder options shared by every `px` chart.

use crate::px::annotations::ChartAnnotation;
use crate::px::interaction::{InteractionMode, InteractiveConfig};
use crate::px::layout::{LegendEntry, LegendPosition};

/// Accessor from a data item to a numeric coordinate.
pub(crate) type NumberAccessor<T> = Box<dyn Fn(&T) -> f64>;
/// Accessor from a data item to a category label.
pub(crate) type LabelAccessor<T> = Box<dyn Fn(&T) -> String>;

/// Options every chart builder exposes.
#[derive(Clone, Debug)]
pub struct CommonOptions {
    /// Chart title.
    pub title: Option<String>,
    /// X axis label.
    pub x_label: Option<String>,
    /// Y axis label.
    pub y_label: Option<String>,
    /// Explicit primary colour (`0xRRGGBB`), or `None` to use the theme palette.
    pub color: Option<u32>,
    /// Fill/stroke opacity in `[0, 1]`.
    pub opacity: f32,
    /// Draw gridlines.
    pub show_grid: bool,
    /// Draw the legend when labelled series exist.
    pub show_legend: bool,
    /// Legend placement.
    pub legend_position: LegendPosition,
    /// Preferred tick count per axis.
    pub tick_count: Option<usize>,
    /// Optional fixed chart size; `None` fills the host bounds.
    pub size: Option<[f32; 2]>,
    /// Annotations resolved to pixel geometry in each layout.
    pub annotations: Vec<ChartAnnotation>,
    /// Shared interaction and overlay configuration.
    pub interactive: InteractiveConfig,
    /// Interaction mode (pan, brush or zoom; `None` disables pointer editing).
    pub interaction_mode: InteractionMode,
}

impl Default for CommonOptions {
    fn default() -> Self {
        Self {
            title: None,
            x_label: None,
            y_label: None,
            color: None,
            opacity: 1.0,
            show_grid: true,
            show_legend: true,
            legend_position: LegendPosition::Right,
            tick_count: None,
            size: None,
            annotations: Vec::new(),
            interactive: InteractiveConfig::default(),
            interaction_mode: InteractionMode::Pan,
        }
    }
}

/// Builds legend entries from labelled series in order.
pub(crate) fn legend_entries(entries: &[(Option<String>, usize)]) -> Vec<LegendEntry> {
    entries
        .iter()
        .filter_map(|(label, series)| {
            label.as_ref().map(|label| LegendEntry {
                label: label.clone(),
                series: *series,
            })
        })
        .collect()
}

/// Proposes `count` x/y axis ticks from a plot rectangle and an optional cap.
pub(crate) fn tick_counts(
    width: f32,
    height: f32,
    cap: Option<usize>,
) -> (usize, usize) {
    let x = (width / 74.0).floor() as usize;
    let y = (height / 40.0).floor() as usize;
    let cap = cap.unwrap_or(6).max(2);
    (x.clamp(2, cap), y.clamp(2, cap))
}

macro_rules! impl_common_builder {
    ($chart:ident) => {
        impl_common_builder!(@impl $chart);
    };
    ($chart:ident, $data:ident) => {
        impl<$data> $chart<$data> {
            impl_common_builder!(@methods);
        }
    };
    (@impl $chart:ident) => {
        impl $chart {
            impl_common_builder!(@methods);
        }
    };
    (@methods) => {
        /// Sets the chart title.
        pub fn title(mut self, title: impl Into<String>) -> Self {
            self.options.title = Some(title.into());
            self
        }
        /// Sets the X axis label.
        pub fn x_label(mut self, label: impl Into<String>) -> Self {
            self.options.x_label = Some(label.into());
            self
        }
        /// Sets the Y axis label.
        pub fn y_label(mut self, label: impl Into<String>) -> Self {
            self.options.y_label = Some(label.into());
            self
        }
        /// Sets the primary colour (`0xRRGGBB`).
        pub fn color(mut self, hex: u32) -> Self {
            self.options.color = Some(hex);
            self
        }
        /// Sets the opacity in `[0, 1]`.
        pub fn opacity(mut self, opacity: f32) -> Self {
            self.options.opacity = opacity.clamp(0.0, 1.0);
            self
        }
        /// Turns gridlines on or off.
        pub fn show_grid(mut self, show: bool) -> Self {
            self.options.show_grid = show;
            self
        }
        /// Turns the legend on or off.
        pub fn show_legend(mut self, show: bool) -> Self {
            self.options.show_legend = show;
            self
        }
        /// Sets the legend position.
        pub fn legend_position(mut self, position: crate::px::layout::LegendPosition) -> Self {
            self.options.legend_position = position;
            self
        }
        /// Sets the preferred tick count.
        pub fn tick_count(mut self, count: usize) -> Self {
            self.options.tick_count = Some(count);
            self
        }
        /// Sets a fixed preferred size.
        pub fn size(mut self, width: f32, height: f32) -> Self {
            self.options.size = Some([width, height]);
            self
        }
        /// Adds an annotation (text, reference line, band or arrow).
        pub fn annotation(mut self, annotation: crate::px::annotations::ChartAnnotation) -> Self {
            self.options.annotations.push(annotation);
            self
        }
        /// Adds several annotations.
        pub fn annotations(
            mut self,
            annotations: impl IntoIterator<Item = crate::px::annotations::ChartAnnotation>,
        ) -> Self {
            self.options.annotations.extend(annotations);
            self
        }
        /// Enables or disables pointer/keyboard editing (pan, zoom, brush).
        pub fn interactive(mut self, enabled: bool) -> Self {
            self.options.interactive.enabled = enabled;
            self
        }
        /// Enables or disables the hover crosshair overlay.
        pub fn crosshair(mut self, enabled: bool) -> Self {
            self.options.interactive.show_crosshair = enabled;
            self
        }
        /// Enables or disables hover tooltips.
        pub fn tooltip(mut self, enabled: bool) -> Self {
            self.options.interactive.show_tooltip = enabled;
            self
        }
        /// Chooses how drag gestures edit the viewport.
        pub fn interaction_mode(mut self, mode: crate::px::interaction::InteractionMode) -> Self {
            self.options.interaction_mode = mode;
            self
        }
    };
}

pub(crate) use impl_common_builder;
