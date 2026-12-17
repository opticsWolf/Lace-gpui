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
// crates/gpui-px/src/lib/annotations.rs
//! Renderer-free chart annotations: text callouts, reference lines, bands and
//! arrows resolved to local pixel geometry.

use super::layout::{FrameLayout, PixelScale, Rect};
use super::ChartError;

/// Target position for a chart annotation.
#[derive(Debug, Clone, PartialEq)]
pub enum ChartAnnotationTarget {
    /// Pinned to an x/y chart coordinate.
    Point {
        /// X coordinate.
        x: f64,
        /// Y coordinate.
        y: f64,
    },
    /// Tied to a vertical x-axis marker.
    XValue {
        /// X coordinate.
        x: f64,
    },
    /// Tied to a horizontal y-axis marker.
    YValue {
        /// Y coordinate.
        y: f64,
    },
    /// Tied to a categorical entry.
    Category {
        /// Category label.
        category: String,
    },
}

impl ChartAnnotationTarget {
    /// Short kind name, used by metadata summaries.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Point { .. } => "point",
            Self::XValue { .. } => "x-value",
            Self::YValue { .. } => "y-value",
            Self::Category { .. } => "category",
        }
    }
}

/// Resolved visual geometry of an annotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChartAnnotationShape {
    /// Text callout pinned at a point or category.
    Text,
    /// Horizontal reference line at `y`.
    HLine {
        /// Y coordinate.
        y: f64,
    },
    /// Vertical reference line at `x`.
    VLine {
        /// X coordinate.
        x: f64,
    },
    /// Shaded band between two y values.
    HRect {
        /// Lower y value.
        y0: f64,
        /// Upper y value.
        y1: f64,
    },
    /// Shaded band between two x values.
    VRect {
        /// Left x value.
        x0: f64,
        /// Right x value.
        x1: f64,
    },
    /// Arrow from a label position to a target point.
    Arrow {
        /// Tail x.
        from_x: f64,
        /// Tail y.
        from_y: f64,
        /// Target x.
        to_x: f64,
        /// Target y.
        to_y: f64,
    },
}

/// A chart annotation specification.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartAnnotation {
    /// Stable identifier.
    pub id: String,
    /// Display label.
    pub label: String,
    /// Anchor target.
    pub target: ChartAnnotationTarget,
    /// Optional colour override.
    pub color: Option<u32>,
    /// Optional series index for palette colours.
    pub series_index: Option<usize>,
    /// Resolved shape.
    pub shape: ChartAnnotationShape,
    /// Optional opacity in `[0, 1]`.
    pub opacity: Option<f32>,
    /// Optional stroke width in pixels.
    pub stroke_width: Option<f32>,
}

impl ChartAnnotation {
    fn base(id: impl Into<String>, label: impl Into<String>, target: ChartAnnotationTarget, shape: ChartAnnotationShape) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            target,
            color: None,
            series_index: None,
            shape,
            opacity: None,
            stroke_width: None,
        }
    }

    /// Text callout pinned at `(x, y)`.
    #[must_use]
    pub fn point(id: impl Into<String>, label: impl Into<String>, x: f64, y: f64) -> Self {
        Self::base(
            id,
            label,
            ChartAnnotationTarget::Point { x, y },
            ChartAnnotationShape::Text,
        )
    }

    /// Text callout pinned at `(x, y)`.
    #[must_use]
    pub fn text(id: impl Into<String>, label: impl Into<String>, x: f64, y: f64) -> Self {
        Self::point(id, label, x, y)
    }

    /// Vertical reference line at `x`.
    #[must_use]
    pub fn x_value(id: impl Into<String>, label: impl Into<String>, x: f64) -> Self {
        Self::base(
            id,
            label,
            ChartAnnotationTarget::XValue { x },
            ChartAnnotationShape::VLine { x },
        )
    }

    /// Vertical reference line at `x`.
    #[must_use]
    pub fn vline(id: impl Into<String>, label: impl Into<String>, x: f64) -> Self {
        Self::x_value(id, label, x)
    }

    /// Horizontal reference line at `y`.
    #[must_use]
    pub fn y_value(id: impl Into<String>, label: impl Into<String>, y: f64) -> Self {
        Self::base(
            id,
            label,
            ChartAnnotationTarget::YValue { y },
            ChartAnnotationShape::HLine { y },
        )
    }

    /// Horizontal reference line at `y`.
    #[must_use]
    pub fn hline(id: impl Into<String>, label: impl Into<String>, y: f64) -> Self {
        Self::y_value(id, label, y)
    }

    /// Shaded horizontal band between `y0` and `y1`.
    #[must_use]
    pub fn hrect(id: impl Into<String>, label: impl Into<String>, y0: f64, y1: f64) -> Self {
        Self::base(
            id,
            label,
            ChartAnnotationTarget::YValue {
                y: f64::midpoint(y0, y1),
            },
            ChartAnnotationShape::HRect {
                y0: y0.min(y1),
                y1: y0.max(y1),
            },
        )
    }

    /// Shaded vertical band between `x0` and `x1`.
    #[must_use]
    pub fn vrect(id: impl Into<String>, label: impl Into<String>, x0: f64, x1: f64) -> Self {
        Self::base(
            id,
            label,
            ChartAnnotationTarget::XValue {
                x: f64::midpoint(x0, x1),
            },
            ChartAnnotationShape::VRect {
                x0: x0.min(x1),
                x1: x0.max(x1),
            },
        )
    }

    /// Arrow from `(from_x, from_y)` to `(to_x, to_y)`.
    #[must_use]
    pub fn arrow(
        id: impl Into<String>,
        label: impl Into<String>,
        from_x: f64,
        from_y: f64,
        to_x: f64,
        to_y: f64,
    ) -> Self {
        Self::base(
            id,
            label,
            ChartAnnotationTarget::Point {
                x: to_x,
                y: to_y,
            },
            ChartAnnotationShape::Arrow {
                from_x,
                from_y,
                to_x,
                to_y,
            },
        )
    }

    /// Sets an explicit colour.
    #[must_use]
    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets a palette series index.
    #[must_use]
    pub fn series_index(mut self, index: usize) -> Self {
        self.series_index = Some(index);
        self
    }

    /// Sets opacity in `[0, 1]`.
    #[must_use]
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity.clamp(0.0, 1.0));
        self
    }

    /// Sets stroke width in pixels.
    #[must_use]
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = Some(width.max(0.0));
        self
    }
}

/// Pixel geometry of a laid-out annotation.
#[derive(Clone, Debug, PartialEq)]
pub enum AnnotationKind {
    /// Text at a local pixel position.
    Text {
        /// Anchor position.
        position: [f32; 2],
        /// Label text.
        label: String,
    },
    /// Line between two local positions.
    Line {
        /// Start position.
        from: [f32; 2],
        /// End position.
        to: [f32; 2],
    },
    /// Shaded band rectangle.
    Rect {
        /// Local rectangle.
        rect: Rect,
    },
    /// Arrow between two local positions with a label.
    Arrow {
        /// Tail position.
        from: [f32; 2],
        /// Target position.
        to: [f32; 2],
        /// Label text.
        label: String,
    },
}

/// A resolved annotation ready to paint.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationLayout {
    /// Geometry.
    pub kind: AnnotationKind,
    /// Explicit colour override.
    pub color: Option<u32>,
    /// Palette series index.
    pub series_index: Option<usize>,
    /// Opacity in `[0, 1]`.
    pub opacity: f32,
    /// Stroke width in pixels.
    pub stroke_width: f32,
}

/// Resolves annotations into chart-local pixel geometry.
///
/// Category annotations are skipped because bar/box layouts resolve categories
/// separately; the other target kinds only need the axis pixel scales.
#[must_use]
pub fn layout_annotations(
    annotations: &[ChartAnnotation],
    x: &PixelScale,
    y: &PixelScale,
    plot: Rect,
) -> Vec<AnnotationLayout> {
    let clip = |px: f32, py: f32| {
        [
            px.clamp(plot.x, plot.right()),
            py.clamp(plot.y, plot.bottom()),
        ]
    };
    let mut out = Vec::with_capacity(annotations.len());
    for annotation in annotations {
        let opacity = annotation.opacity.unwrap_or(1.0);
        let stroke_width = annotation.stroke_width.unwrap_or(1.5);
        let kind = match annotation.shape {
            ChartAnnotationShape::Text => match &annotation.target {
                ChartAnnotationTarget::Point { x: dx, y: dy } => AnnotationKind::Text {
                    position: clip(x.map(*dx), y.map(*dy)),
                    label: annotation.label.clone(),
                },
                ChartAnnotationTarget::XValue { x: dx } => AnnotationKind::Text {
                    position: clip(x.map(*dx), plot.y + 12.0),
                    label: annotation.label.clone(),
                },
                ChartAnnotationTarget::YValue { y: dy } => AnnotationKind::Text {
                    position: clip(plot.x + 4.0, y.map(*dy)),
                    label: annotation.label.clone(),
                },
                ChartAnnotationTarget::Category { .. } => continue,
            },
            ChartAnnotationShape::VLine { x: dx } => {
                let px = x.map(dx);
                AnnotationKind::Line {
                    from: [px, plot.y],
                    to: [px, plot.bottom()],
                }
            }
            ChartAnnotationShape::HLine { y: dy } => {
                let py = y.map(dy);
                AnnotationKind::Line {
                    from: [plot.x, py],
                    to: [plot.right(), py],
                }
            }
            ChartAnnotationShape::HRect { y0, y1 } => {
                let p0 = y.map(y0);
                let p1 = y.map(y1);
                AnnotationKind::Rect {
                    rect: Rect::new(
                        plot.x,
                        p0.min(p1),
                        plot.width,
                        (p1 - p0).abs(),
                    ),
                }
            }
            ChartAnnotationShape::VRect { x0, x1 } => {
                let p0 = x.map(x0);
                let p1 = x.map(x1);
                AnnotationKind::Rect {
                    rect: Rect::new(
                        p0.min(p1),
                        plot.y,
                        (p1 - p0).abs(),
                        plot.height,
                    ),
                }
            }
            ChartAnnotationShape::Arrow {
                from_x,
                from_y,
                to_x,
                to_y,
            } => AnnotationKind::Arrow {
                from: clip(x.map(from_x), y.map(from_y)),
                to: clip(x.map(to_x), y.map(to_y)),
                label: annotation.label.clone(),
            },
        };
        out.push(AnnotationLayout {
            kind,
            color: annotation.color,
            series_index: annotation.series_index,
            opacity,
            stroke_width,
        });
    }
    out
}

/// Populates a frame's resolved annotations from its plot rectangle.
pub fn apply_annotations(
    frame: &mut FrameLayout,
    annotations: &[ChartAnnotation],
    x: &PixelScale,
    y: &PixelScale,
) {
    frame.annotations = layout_annotations(annotations, x, y, frame.plot);
}

/// Validates an annotation list.
pub fn validate_annotations(annotations: &[ChartAnnotation]) -> Result<(), ChartError> {
    for annotation in annotations {
        if annotation.id.is_empty() {
            return Err(ChartError::invalid("annotation", "annotation id must not be empty"));
        }
        if let Some(opacity) = annotation.opacity
            && (!opacity.is_finite() || !(0.0..=1.0).contains(&opacity))
        {
            return Err(ChartError::invalid(
                "annotation",
                "annotation opacity must be within [0, 1]",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotations_resolve_to_pixels() {
        let x = PixelScale::new(super::super::ScaleType::Linear, [0.0, 10.0], [20.0, 120.0]).unwrap();
        let y = PixelScale::new(super::super::ScaleType::Linear, [0.0, 10.0], [80.0, 10.0]).unwrap();
        let plot = Rect::new(20.0, 10.0, 100.0, 70.0);
        let items = vec![
            ChartAnnotation::vline("v", "threshold", 5.0),
            ChartAnnotation::hline("h", "limit", 2.0),
            ChartAnnotation::hrect("band", "band", 2.0, 4.0),
            ChartAnnotation::point("p", "peak", 5.0, 5.0),
            ChartAnnotation::arrow("a", "to peak", 1.0, 1.0, 5.0, 5.0),
        ];
        let resolved = layout_annotations(&items, &x, &y, plot);
        assert_eq!(resolved.len(), 5);
        match &resolved[0].kind {
            AnnotationKind::Line { from, to } => {
                assert!((from[0] - 70.0).abs() < 1e-4);
                assert_eq!(from[1], plot.y);
                assert_eq!(to[1], plot.bottom());
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(resolved[2].kind, AnnotationKind::Rect { .. }));
        assert!(matches!(resolved[3].kind, AnnotationKind::Text { .. }));
        assert!(matches!(resolved[4].kind, AnnotationKind::Arrow { .. }));
    }

    #[test]
    fn annotation_validation_rejects_empty_id() {
        let bad = ChartAnnotation::point("", "x", 0.0, 0.0);
        assert!(validate_annotations(&[bad]).is_err());
    }
}
