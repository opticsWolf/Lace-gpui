//! Plot colours and typography.

use gpui_kit::{Hsla, Pixels, SharedString, px};
use gpui_kit::component::theme::Theme;

/// How a [`crate::LinePlot`] draws its frame, axes and series.
///
/// Build one from the active theme with [`PlotStyle::from_theme`], or set the
/// colours directly when a host owns its palette (Lace passes its own tokens
/// and keeps the core theme-free).
#[derive(Clone, Debug, PartialEq)]
pub struct PlotStyle {
    /// Plot background.
    pub background: Hsla,
    /// Gridline colour.
    pub grid: Hsla,
    /// Axis line colour.
    pub axis: Hsla,
    /// Tick label colour.
    pub label: Hsla,
    /// Series colours, cycled by index; a series may override its own.
    pub palette: Vec<Hsla>,
    /// Font family for the tick labels, when the host wants one instead of
    /// the window's default.
    pub font_family: Option<SharedString>,
    /// Tick label size.
    pub font_size: Pixels,
    /// Multiplier applied per wheel notch: `< 1` zooms in on scroll up.
    pub zoom_factor: f64,
}

impl Default for PlotStyle {
    fn default() -> Self {
        Self {
            background: Hsla {
                h: 0.0,
                s: 0.0,
                l: 0.13,
                a: 1.0,
            },
            grid: Hsla {
                h: 0.0,
                s: 0.0,
                l: 0.28,
                a: 1.0,
            },
            axis: Hsla {
                h: 0.0,
                s: 0.0,
                l: 0.45,
                a: 1.0,
            },
            label: Hsla {
                h: 0.0,
                s: 0.0,
                l: 0.68,
                a: 1.0,
            },
            palette: DEFAULT_PALETTE.to_vec(),
            font_family: None,
            font_size: px(10.0),
            zoom_factor: 0.92,
        }
    }
}

impl PlotStyle {
    /// Derives a plot style from the active gpui-kit theme: the chart colours
    /// for the grid and series, the border for the axes and the muted
    /// foreground for the labels.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let colors = &theme.colors;
        let palette = vec![
            colors.chart_1,
            colors.chart_2,
            colors.chart_3,
            colors.chart_4,
            colors.chart_5,
            colors.primary,
        ];
        Self {
            background: colors.background,
            grid: colors.chart_grid,
            axis: colors.border,
            label: colors.muted_foreground,
            palette,
            font_family: Some(theme.font_family.clone()),
            font_size: px(10.0),
            zoom_factor: 0.92,
        }
    }

    /// The colour a series takes when it has none of its own.
    #[must_use]
    pub fn palette(&self, index: usize) -> Hsla {
        if self.palette.is_empty() {
            return self.axis;
        }
        self.palette[index % self.palette.len()]
    }
}

/// Fallback series colours, used when no theme is available.
const DEFAULT_PALETTE: [Hsla; 6] = [
    Hsla {
        h: 0.58,
        s: 0.72,
        l: 0.62,
        a: 1.0,
    },
    Hsla {
        h: 0.09,
        s: 0.78,
        l: 0.62,
        a: 1.0,
    },
    Hsla {
        h: 0.33,
        s: 0.62,
        l: 0.55,
        a: 1.0,
    },
    Hsla {
        h: 0.79,
        s: 0.62,
        l: 0.66,
        a: 1.0,
    },
    Hsla {
        h: 0.14,
        s: 0.82,
        l: 0.6,
        a: 1.0,
    },
    Hsla {
        h: 0.47,
        s: 0.7,
        l: 0.58,
        a: 1.0,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_cycles() {
        let style = PlotStyle::default();
        assert_eq!(style.palette(0), style.palette(style.palette.len()));
    }
}
