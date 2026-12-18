//! SVG export of a [`LinePlot`].
//!
//! The export shares [`LinePlot::layout`] with the screen, so the same
//! viewport, decimation budget and ticks produce both. It is deliberately
//! renderer-free: a host writes the string wherever it wants.

use std::fmt::Write as _;

use gpui_kit::{Point, Rgba, Size, px};

use super::LinePlot;

impl LinePlot {
    /// Renders the plot at `width`×`height` CSS pixels as a standalone SVG
    /// document.
    ///
    /// The current viewport, style and decimation budget decide what appears,
    /// exactly as on screen; the export never rescales a stale cached frame.
    #[must_use]
    pub fn to_svg(&mut self, width: u32, height: u32) -> String {
        let geometry = self.layout(
            Point::new(px(0.0), px(0.0)),
            Size {
                width: px(width as f32),
                height: px(height as f32),
            },
        );
        let mut svg = String::with_capacity(2048 + geometry.drawn * 16);
        let _ = write!(
            svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
             viewBox=\"0 0 {width} {height}\" font-family=\"{family}\">",
            family = self.svg_font_family()
        );
        let [left, top, right, bottom] = geometry.plot;
        let _ = write!(
            svg,
            "<rect x=\"0\" y=\"0\" width=\"{width}\" height=\"{height}\" fill=\"{}\"/>",
            rgb(self.style.background)
        );
        if !geometry.is_drawable() {
            svg.push_str("</svg>");
            return svg;
        }
        if self.grid() {
            let mut group = String::new();
            for tick in &geometry.x_ticks {
                let _ = write!(
                    group,
                    "<line x1=\"{x:.2}\" y1=\"{top:.2}\" x2=\"{x:.2}\" y2=\"{bottom:.2}\"/>",
                    x = tick.position
                );
            }
            for tick in &geometry.y_ticks {
                let _ = write!(
                    group,
                    "<line x1=\"{left:.2}\" y1=\"{y:.2}\" x2=\"{right:.2}\" y2=\"{y:.2}\"/>",
                    y = tick.position
                );
            }
            let _ = write!(
                svg,
                "<g stroke=\"{}\" stroke-width=\"1\">{group}</g>",
                rgb(self.style.grid)
            );
        }
        let _ = write!(
            svg,
            "<g stroke=\"{}\" stroke-width=\"1\"><line x1=\"{left:.2}\" y1=\"{top:.2}\" \
             x2=\"{left:.2}\" y2=\"{bottom:.2}\"/><line x1=\"{left:.2}\" y1=\"{bottom:.2}\" \
             x2=\"{right:.2}\" y2=\"{bottom:.2}\"/></g>",
            rgb(self.style.axis)
        );
        let size = f32::from(self.style.font_size);
        for tick in &geometry.x_ticks {
            let _ = write!(
                svg,
                "<text x=\"{x:.2}\" y=\"{y:.2}\" font-size=\"{size}\" fill=\"{color}\" \
                 text-anchor=\"middle\">{label}</text>",
                x = tick.position,
                y = bottom + 3.0 + size,
                color = rgb(self.style.label),
                label = tick.label
            );
        }
        for tick in &geometry.y_ticks {
            let _ = write!(
                svg,
                "<text x=\"{x:.2}\" y=\"{y:.2}\" font-size=\"{size}\" fill=\"{color}\" \
                 text-anchor=\"end\">{label}</text>",
                x = left - 6.0,
                y = tick.position + size * 0.35,
                color = rgb(self.style.label),
                label = tick.label
            );
        }
        let _ = write!(
            svg,
            "<defs><clipPath id=\"plot-clip\"><rect x=\"{left:.2}\" y=\"{top:.2}\" \
             width=\"{w:.2}\" height=\"{h:.2}\"/></clipPath></defs>",
            w = (right - left).max(0.0),
            h = (bottom - top).max(0.0)
        );
        for series in &geometry.series {
            if series.points.len() < 2 {
                continue;
            }
            let mut points = String::new();
            for [x, y] in &series.points {
                let _ = write!(points, "{x:.2},{y:.2} ");
            }
            let _ = write!(
                svg,
                "<polyline clip-path=\"url(#plot-clip)\" fill=\"none\" stroke=\"{}\" \
                 stroke-width=\"1.5\" points=\"{}\"/>",
                rgb(series.color),
                points.trim_end()
            );
        }
        svg.push_str("</svg>");
        svg
    }

    fn svg_font_family(&self) -> &str {
        self.style()
            .font_family
            .as_ref()
            .map_or("sans-serif", |family| family.as_ref())
    }
}

/// `#rrggbb` for an HSLA colour, silently dropping alpha (the SVG background
/// is painted first).
fn rgb(color: gpui_kit::Hsla) -> String {
    let Rgba { r, g, b, .. } = Rgba::from(color);
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", channel(r), channel(g), channel(b))
}

#[cfg(test)]
mod tests {
    use crate::plot::PlotStyle;

    use super::*;

    #[test]
    fn svg_contains_axes_ticks_and_a_polyline() {
        let mut plot = LinePlot::new(PlotStyle::default());
        let series = plot.add_series("s");
        for index in 0..500 {
            plot.push(series, f64::from(index), (f64::from(index) * 0.05).cos());
        }
        plot.fit_x();
        let svg = plot.to_svg(300, 160);
        assert!(svg.starts_with("<svg"), "{svg}");
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains("<polyline"), "{svg}");
        assert!(svg.contains("<text"), "{svg}");
        assert!(svg.contains("viewBox=\"0 0 300 160\""));
    }

    #[test]
    fn svg_escapes_nothing_but_stays_well_formed_for_empty_data() {
        let mut plot = LinePlot::new(PlotStyle::default());
        plot.add_series("empty");
        let svg = plot.to_svg(120, 80);
        assert!(svg.contains("<rect"));
        assert!(!svg.contains("<polyline"));
        assert_eq!(svg.matches("<svg").count(), 1);
    }

    #[test]
    fn rgb_serialises_each_channel() {
        let black = gpui_kit::Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: 1.0,
        };
        assert_eq!(rgb(black), "#000000");
        let white = gpui_kit::Hsla {
            h: 0.0,
            s: 0.0,
            l: 1.0,
            a: 1.0,
        };
        assert_eq!(rgb(white), "#ffffff");
    }
}
