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
// crates/gpui-px/src/interaction/{chart_interaction.rs,types.rs,wheel_config.rs}
//! Renderer-free chart interaction state shared by every `px` chart:
//! pan, zoom, brush selection, hover domain coordinates, keyboard navigation
//! and nearest-point lookup.

use super::layout::{PixelScale, ScaleType};

/// Chart interaction mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InteractionMode {
    /// No interaction enabled.
    #[default]
    None,
    /// Explicit box-zoom mode: a plain left-drag box-zooms to (or out
    /// through) the dragged rectangle. In [`InteractionMode::Pan`] box zoom
    /// needs Shift+left-drag instead.
    Brush,
    /// Enables the chart pointer gestures: left- or middle-drag pans,
    /// Shift+left-drag box-zooms, Ctrl+left-drag zooms the axes, the wheel
    /// zooms about the pointer and right-click opens the context menu.
    Pan,
    /// Wheel zooms about the pointer.
    Zoom,
}

/// Keyboard action that can be applied to chart navigation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKeyboardAction {
    /// Zoom in around the plot centre.
    ZoomIn,
    /// Zoom out around the plot centre.
    ZoomOut,
    /// Pan the visible domain left.
    PanLeft,
    /// Pan the visible domain right.
    PanRight,
    /// Pan the visible domain up.
    PanUp,
    /// Pan the visible domain down.
    PanDown,
    /// Reset zoom to the original domain.
    ResetZoom,
}

/// Maps platform key names to chart navigation actions.
#[must_use]
pub fn keyboard_action_for_key(key: &str) -> Option<ChartKeyboardAction> {
    match key.to_ascii_lowercase().as_str() {
        "+" | "=" | "add" => Some(ChartKeyboardAction::ZoomIn),
        "-" | "_" | "subtract" => Some(ChartKeyboardAction::ZoomOut),
        "left" | "arrowleft" => Some(ChartKeyboardAction::PanLeft),
        "right" | "arrowright" => Some(ChartKeyboardAction::PanRight),
        "up" | "arrowup" => Some(ChartKeyboardAction::PanUp),
        "down" | "arrowdown" => Some(ChartKeyboardAction::PanDown),
        "0" | "r" | "home" => Some(ChartKeyboardAction::ResetZoom),
        _ => None,
    }
}

/// Minimum drag extent, in CSS pixels, for a box zoom to be applied.
///
/// Smaller rectangles are treated as clicks (selection / keyboard focus).
pub const MIN_BOX_ZOOM_PIXELS: f32 = 4.0;

/// CSS pixels of Ctrl+drag movement corresponding to a factor of `e`.
const AXIS_ZOOM_PIXELS_PER_E: f32 = 100.0;

/// Returns the zoom factor for a Ctrl+drag axis movement `delta_px`.
///
/// Movement in the zoom-in direction (right for X, up for Y) gives a factor
/// below 1; movement in the opposite direction gives a factor above 1.
#[must_use]
pub fn axis_zoom_factor(delta_px: f32) -> f64 {
    if !delta_px.is_finite() {
        return 1.0;
    }
    (-f64::from(delta_px) / f64::from(AXIS_ZOOM_PIXELS_PER_E)).exp()
}

/// Returns the `(x, y)` zoom factors for Ctrl+drag movement from the press
/// point, in screen pixels (positive `dy` points down).
///
/// Moving the pointer right zooms X in and moving it up zooms Y in.
#[must_use]
pub fn axis_zoom_factors(dx_px: f32, dy_px: f32) -> (f64, f64) {
    (
        axis_zoom_factor(dx_px),
        axis_zoom_factor(-dy_px),
    )
}

/// Scales one axis domain about `focus` by `factor` (`< 1` zooms in).
///
/// Logarithmic scales scale in log space, so the domain stays positive.
#[must_use]
pub fn scale_domain_around(
    domain: [f64; 2],
    focus: f64,
    factor: f64,
    scale: ScaleType,
) -> Option<[f64; 2]> {
    if !factor.is_finite()
        || factor <= 0.0
        || !focus.is_finite()
        || !domain[0].is_finite()
        || !domain[1].is_finite()
        || domain[0] >= domain[1]
    {
        return None;
    }
    if factor == 1.0 {
        return Some(domain);
    }
    let (lo, hi) = if scale.requires_positive() {
        if domain[0] <= 0.0 || domain[1] <= 0.0 || focus <= 0.0 {
            return None;
        }
        let flo = focus.ln();
        (
            (flo + (domain[0].ln() - flo) * factor).exp(),
            (flo + (domain[1].ln() - flo) * factor).exp(),
        )
    } else {
        (
            focus + (domain[0] - focus) * factor,
            focus + (domain[1] - focus) * factor,
        )
    };
    (lo.is_finite() && hi.is_finite() && lo < hi).then_some([lo, hi])
}

/// Maps a box-zoom drag rectangle to the new `[x, y]` domains.
///
/// `start` and `end` are plot-local pixels. A rectangle drawn left to right
/// zooms in to the rectangle. One drawn right to left zooms out: the old view
/// shrinks into the rectangle, i.e. the new domain is the old domain scaled
/// by `old_size / rect_size` around the rectangle centre. Rectangles smaller
/// than [`MIN_BOX_ZOOM_PIXELS`] on either axis are ignored.
#[must_use]
pub fn box_zoom_domains(
    x_domain: [f64; 2],
    y_domain: [f64; 2],
    x_scale: ScaleType,
    y_scale: ScaleType,
    plot_size: (f32, f32),
    start: (f32, f32),
    end: (f32, f32),
) -> Option<[[f64; 2]; 2]> {
    let (width, height) = plot_size;
    if !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || !start.0.is_finite()
        || !start.1.is_finite()
        || !end.0.is_finite()
        || !end.1.is_finite()
    {
        return None;
    }
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    if dx.abs() < MIN_BOX_ZOOM_PIXELS || dy.abs() < MIN_BOX_ZOOM_PIXELS {
        return None;
    }
    let start_x = start.0.clamp(0.0, width);
    let end_x = end.0.clamp(0.0, width);
    let start_y = start.1.clamp(0.0, height);
    let end_y = end.1.clamp(0.0, height);
    let left = start_x.min(end_x);
    let right = start_x.max(end_x);
    let top = start_y.min(end_y);
    let bottom = start_y.max(end_y);
    if right - left < MIN_BOX_ZOOM_PIXELS || bottom - top < MIN_BOX_ZOOM_PIXELS {
        return None;
    }
    let x_pixels = PixelScale::new(x_scale, x_domain, [0.0, width]).ok()?;
    let y_pixels = PixelScale::new(y_scale, y_domain, [height, 0.0]).ok()?;
    let (x, y) = if dx >= 0.0 {
        let a = x_pixels.invert(left)?;
        let b = x_pixels.invert(right)?;
        let c = y_pixels.invert(top)?;
        let d = y_pixels.invert(bottom)?;
        if !a.is_finite() || !b.is_finite() || !c.is_finite() || !d.is_finite() {
            return None;
        }
        ([a.min(b), a.max(b)], [c.min(d), c.max(d)])
    } else {
        let focus_x = x_pixels.invert((left + right) * 0.5)?;
        let focus_y = y_pixels.invert((top + bottom) * 0.5)?;
        let factor_x = f64::from(width / (right - left));
        let factor_y = f64::from(height / (bottom - top));
        let x = scale_domain_around(x_domain, focus_x, factor_x, x_scale)?;
        let y = scale_domain_around(y_domain, focus_y, factor_y, y_scale)?;
        (x, y)
    };
    (x[0] < x[1] && y[0] < y[1]).then_some([x, y])
}

/// Configuration for interactive chart overlays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InteractiveConfig {
    /// Enables pan, wheel zoom and keyboard control.
    pub enabled: bool,
    /// Applies the left-drag box zoom (when disabled, the rectangle is still
    /// drawn and reported but the viewport does not change).
    pub enable_brush_zoom: bool,
    /// Enables wheel zoom.
    pub enable_wheel_zoom: bool,
    /// Enables double-click reset.
    pub enable_double_click_reset: bool,
    /// Draws hover crosshair lines inside the plot.
    pub show_crosshair: bool,
    /// Draws hover tooltips.
    pub show_tooltip: bool,
    /// Zoom multiplier per wheel notch.
    pub wheel_factor: f64,
}

impl Default for InteractiveConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            enable_brush_zoom: true,
            enable_wheel_zoom: true,
            enable_double_click_reset: true,
            show_crosshair: true,
            show_tooltip: true,
            wheel_factor: 1.15,
        }
    }
}

/// State captured when a Ctrl+drag axis zoom starts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AxisZoomStart {
    x: [f64; 2],
    y: [f64; 2],
    focus_x: f64,
    focus_y: f64,
}

/// Chart interaction state that can be shared between components.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartInteraction {
    original_x: [f64; 2],
    original_y: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
    /// Zoom history, oldest first.
    history: Vec<([f64; 2], [f64; 2])>,
    /// Current interaction mode.
    pub mode: InteractionMode,
    /// X axis scale kind.
    pub x_scale: ScaleType,
    /// Y axis scale kind.
    pub y_scale: ScaleType,
    /// Plot dimensions in CSS pixels.
    pub plot_size: (f32, f32),
    /// Last hovered domain coordinate, if the pointer is over the plot.
    pub hover_domain: Option<(f64, f64)>,
    brush_start: Option<(f32, f32)>,
    brush_end: Option<(f32, f32)>,
    axis_zoom: Option<AxisZoomStart>,
    /// While true, `set_x_domain`/`set_y_domain` are ignored by the host.
    pub lock_domains: bool,
}

impl Default for ChartInteraction {
    fn default() -> Self {
        Self::new(0.0, 1.0, 0.0, 1.0)
    }
}

impl ChartInteraction {
    /// Creates interaction state with the given initial domains.
    #[must_use]
    pub fn new(x_min: f64, x_max: f64, y_min: f64, y_max: f64) -> Self {
        let x = if x_min < x_max { [x_min, x_max] } else { [0.0, 1.0] };
        let y = if y_min < y_max { [y_min, y_max] } else { [0.0, 1.0] };
        Self {
            original_x: x,
            original_y: y,
            x,
            y,
            history: Vec::new(),
            mode: InteractionMode::Pan,
            x_scale: ScaleType::Linear,
            y_scale: ScaleType::Linear,
            plot_size: (600.0, 400.0),
            hover_domain: None,
            brush_start: None,
            brush_end: None,
            axis_zoom: None,
            lock_domains: false,
        }
    }

    /// Resets the viewport to new original domains without history.
    pub fn set_original_domains(&mut self, x: [f64; 2], y: [f64; 2]) {
        if x[0].is_finite() && x[1].is_finite() && x[0] < x[1] {
            self.original_x = x;
            self.x = x;
        }
        if y[0].is_finite() && y[1].is_finite() && y[0] < y[1] {
            self.original_y = y;
            self.y = y;
        }
        self.history.clear();
    }

    /// Sets the X axis scale kind.
    #[must_use]
    pub fn with_x_scale(mut self, scale: ScaleType) -> Self {
        self.x_scale = scale;
        self
    }

    /// Sets the Y axis scale kind.
    #[must_use]
    pub fn with_y_scale(mut self, scale: ScaleType) -> Self {
        self.y_scale = scale;
        self
    }

    /// Sets the plot dimensions in CSS pixels.
    #[must_use]
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        self.plot_size = (width.max(1.0), height.max(1.0));
        self
    }

    /// Sets the interaction mode.
    #[must_use]
    pub fn with_mode(mut self, mode: InteractionMode) -> Self {
        self.mode = mode;
        self
    }

    /// The original, unzoomed X domain.
    #[must_use]
    pub fn original_x_domain(&self) -> (f64, f64) {
        (self.original_x[0], self.original_x[1])
    }

    /// The original, unzoomed Y domain.
    #[must_use]
    pub fn original_y_domain(&self) -> (f64, f64) {
        (self.original_y[0], self.original_y[1])
    }

    /// Current X domain.
    #[must_use]
    pub fn x_domain(&self) -> (f64, f64) {
        (self.x[0], self.x[1])
    }

    /// Current Y domain.
    #[must_use]
    pub fn y_domain(&self) -> (f64, f64) {
        (self.y[0], self.y[1])
    }

    /// Current X domain as an array.
    #[must_use]
    pub fn x_domain_array(&self) -> [f64; 2] {
        self.x
    }

    /// Current Y domain as an array.
    #[must_use]
    pub fn y_domain_array(&self) -> [f64; 2] {
        self.y
    }

    /// Updates the current X domain without recording history.
    pub fn set_x_domain(&mut self, domain: [f64; 2]) {
        if domain[0].is_finite() && domain[1].is_finite() && domain[0] < domain[1] {
            self.x = domain;
        }
    }

    /// Updates the current Y domain without recording history.
    pub fn set_y_domain(&mut self, domain: [f64; 2]) {
        if domain[0].is_finite() && domain[1].is_finite() && domain[0] < domain[1] {
            self.y = domain;
        }
    }

    fn push_history(&mut self) {
        if self.history.len() >= 32 {
            self.history.remove(0);
        }
        self.history.push((self.x, self.y));
    }

    /// Zooms the viewport to an explicit domain region.
    pub fn zoom_to(&mut self, x_min: f64, x_max: f64, y_min: f64, y_max: f64) {
        if !x_min.is_finite()
            || !x_max.is_finite()
            || !y_min.is_finite()
            || !y_max.is_finite()
            || x_min >= x_max
            || y_min >= y_max
        {
            return;
        }
        let mut x = [x_min, x_max];
        let mut y = [y_min, y_max];
        if self.x_scale.requires_positive() {
            if x_min <= 0.0 {
                return;
            }
            x = [x_min, x_max];
        }
        if self.y_scale.requires_positive() {
            if y_min <= 0.0 {
                return;
            }
            y = [y_min, y_max];
        }
        if x != self.x || y != self.y {
            self.push_history();
            self.x = x;
            self.y = y;
        }
    }

    /// Updates the viewport without recording a zoom-history entry.
    pub fn set_viewport_without_history(&mut self, x_min: f64, x_max: f64, y_min: f64, y_max: f64) {
        if x_min.is_finite() && x_max.is_finite() && x_min < x_max {
            self.x = [x_min, x_max];
        }
        if y_min.is_finite() && y_max.is_finite() && y_min < y_max {
            self.y = [y_min, y_max];
        }
    }

    /// Resets zoom to the original domain.
    pub fn reset_zoom(&mut self) {
        self.x = self.original_x;
        self.y = self.original_y;
        self.history.clear();
    }

    /// Resets only the X axis to its original domain, keeping Y as it is.
    pub fn reset_x_axis(&mut self) {
        self.x = self.original_x;
    }

    /// Resets only the Y axis to its original domain, keeping X as it is.
    pub fn reset_y_axis(&mut self) {
        self.y = self.original_y;
    }

    /// Whether a Ctrl+drag axis zoom is in progress.
    #[must_use]
    pub fn is_axis_zooming(&self) -> bool {
        self.axis_zoom.is_some()
    }

    /// Steps back one zoom-history entry.
    pub fn zoom_back(&mut self) -> bool {
        if let Some((x, y)) = self.history.pop() {
            self.x = x;
            self.y = y;
            true
        } else {
            false
        }
    }

    /// Whether the viewport differs from its original domain.
    #[must_use]
    pub fn is_zoomed(&self) -> bool {
        self.x != self.original_x || self.y != self.original_y
    }

    /// Number of stored zoom steps.
    #[must_use]
    pub fn zoom_level(&self) -> usize {
        self.history.len()
    }

    /// Builds a pixel scale for the current X viewport.
    fn x_scale_pixels(&self, width: f32, height: f32) -> Option<PixelScale> {
        PixelScale::new(self.x_scale, self.x, [0.0, width.max(1.0)]).ok().filter(|_| height.is_finite())
    }

    /// Builds a pixel scale for the current Y viewport.
    fn y_scale_pixels(&self, width: f32, height: f32) -> Option<PixelScale> {
        PixelScale::new(self.y_scale, self.y, [height.max(1.0), 0.0]).ok().filter(|_| width.is_finite())
    }

    /// Converts a pixel point local to the plot into domain coordinates.
    #[must_use]
    pub fn point_to_domain(&self, x: f32, y: f32) -> (f64, f64) {
        let (width, height) = self.plot_size;
        let dx = self
            .x_scale_pixels(width, height)
            .and_then(|scale| scale.invert(x))
            .unwrap_or(self.x[0]);
        let dy = self
            .y_scale_pixels(width, height)
            .and_then(|scale| scale.invert(y))
            .unwrap_or(self.y[0]);
        (dx, dy)
    }

    /// Converts a domain coordinate into plot-local pixel coordinates.
    #[must_use]
    pub fn domain_to_pixel(&self, domain_x: f64, domain_y: f64) -> (f32, f32) {
        let (width, height) = self.plot_size;
        let px = self
            .x_scale_pixels(width, height)
            .map_or(0.0, |scale| scale.map(domain_x));
        let py = self
            .y_scale_pixels(width, height)
            .map_or(0.0, |scale| scale.map(domain_y));
        (px, py)
    }

    /// Records the hover domain coordinate for plot-local pixel `(x, y)`.
    pub fn update_hover_pixel(&mut self, x: f32, y: f32) -> Option<(f64, f64)> {
        let (width, height) = self.plot_size;
        if !x.is_finite()
            || !y.is_finite()
            || width <= 0.0
            || height <= 0.0
            || x < 0.0
            || y < 0.0
            || x > width
            || y > height
        {
            self.hover_domain = None;
            return None;
        }
        let domain = self.point_to_domain(x, y);
        self.hover_domain = Some(domain);
        self.hover_domain
    }

    /// Clears retained hover state.
    pub fn clear_hover(&mut self) {
        self.hover_domain = None;
        self.brush_end = None;
        self.brush_start = None;
    }

    /// Retained hover domain coordinate.
    #[must_use]
    pub fn hover_domain(&self) -> Option<(f64, f64)> {
        self.hover_domain
    }

    /// Applies a pan delta in plot-local pixels.
    pub fn pan_by_pixels(&mut self, dx: f32, dy: f32) {
        let (width, height) = self.plot_size;
        if width <= 0.0 || height <= 0.0 || !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let (mut x, mut y) = (self.x, self.y);
        if self.x_scale.requires_positive() {
            let span = (x[1].ln() - x[0].ln()).max(1e-12);
            let shift = f64::from(dx) / f64::from(width) * span;
            let factor = (-shift).exp();
            x = [(x[0] * factor).max(f64::MIN_POSITIVE), x[1] * factor];
        } else {
            let shift = f64::from(dx) / f64::from(width) * (x[1] - x[0]);
            x = [x[0] - shift, x[1] - shift];
        }
        if self.y_scale.requires_positive() {
            let span = (y[1].ln() - y[0].ln()).max(1e-12);
            let shift = f64::from(dy) / f64::from(height) * span;
            let factor = shift.exp();
            y = [(y[0] * factor).max(f64::MIN_POSITIVE), y[1] * factor];
        } else {
            let shift = f64::from(dy) / f64::from(height) * (y[1] - y[0]);
            y = [y[0] + shift, y[1] + shift];
        }
        self.zoom_to(x[0], x[1], y[0], y[1]);
    }

    /// Zooms around a plot-local pixel by `factor` (`< 1` zooms in).
    pub fn zoom_around_pixel(&mut self, mouse_x: f32, mouse_y: f32, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let (focus_x, focus_y) = self.point_to_domain(mouse_x, mouse_y);
        self.zoom_around_domain(focus_x, focus_y, factor);
    }

    /// Zooms around a domain focal point by `factor`.
    pub fn zoom_around_domain(&mut self, focus_x: f64, focus_y: f64, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let nx = scale_domain_around(self.x, focus_x, factor, self.x_scale).unwrap_or(self.x);
        let ny = scale_domain_around(self.y, focus_y, factor, self.y_scale).unwrap_or(self.y);
        if nx != self.x || ny != self.y {
            self.push_history();
            self.x = nx;
            self.y = ny;
        }
    }

    /// Starts a continuous Ctrl+drag axis zoom anchored at plot-local
    /// pixel `(x, y)`.
    pub fn start_axis_zoom(&mut self, x: f32, y: f32) {
        let (focus_x, focus_y) = self.point_to_domain(x, y);
        self.axis_zoom = Some(AxisZoomStart {
            x: self.x,
            y: self.y,
            focus_x,
            focus_y,
        });
    }

    /// Applies Ctrl+drag movement from the start point in screen pixels
    /// (positive `dy` points down). Horizontal movement zooms X around the
    /// press point and vertical movement zooms Y around it.
    pub fn update_axis_zoom(&mut self, dx_px: f32, dy_px: f32) -> bool {
        let Some(start) = self.axis_zoom else {
            return false;
        };
        let (factor_x, factor_y) = axis_zoom_factors(dx_px, dy_px);
        let nx = scale_domain_around(start.x, start.focus_x, factor_x, self.x_scale)
            .unwrap_or(self.x);
        let ny = scale_domain_around(start.y, start.focus_y, factor_y, self.y_scale)
            .unwrap_or(self.y);
        if nx != self.x || ny != self.y {
            self.x = nx;
            self.y = ny;
            true
        } else {
            false
        }
    }

    /// Finishes a Ctrl+drag axis zoom, recording one history entry when the
    /// view changed.
    pub fn finish_axis_zoom(&mut self) -> bool {
        let Some(start) = self.axis_zoom.take() else {
            return false;
        };
        if self.x != start.x || self.y != start.y {
            if self.history.len() >= 32 {
                self.history.remove(0);
            }
            self.history.push((start.x, start.y));
            true
        } else {
            false
        }
    }

    /// Cancels a Ctrl+drag axis zoom and restores the pre-drag domains.
    pub fn cancel_axis_zoom(&mut self) {
        if let Some(start) = self.axis_zoom.take() {
            self.x = start.x;
            self.y = start.y;
        }
    }

    /// Begins a brush selection at plot-local pixel `(x, y)`.
    pub fn start_brush(&mut self, x: f32, y: f32) {
        self.brush_start = Some((x, y));
        self.brush_end = Some((x, y));
    }

    /// Extends the active brush selection.
    pub fn update_brush(&mut self, x: f32, y: f32) {
        if self.brush_start.is_some() {
            self.brush_end = Some((x, y));
        }
    }

    /// Finishes a box-zoom drag, optionally zooming to (or out through) the
    /// selected rectangle.
    ///
    /// Rectangles smaller than [`MIN_BOX_ZOOM_PIXELS`] are ignored as clicks
    /// and return `None`. A rectangle dragged left to right zooms in; one
    /// dragged right to left zooms out, shrinking the old view into it.
    pub fn finish_brush(&mut self, apply_zoom: bool) -> Option<[[f64; 2]; 2]> {
        let start = self.brush_start?;
        let end = self.brush_end?;
        let domain = box_zoom_domains(
            self.x,
            self.y,
            self.x_scale,
            self.y_scale,
            self.plot_size,
            start,
            end,
        );
        self.cancel_brush();
        let domain = domain?;
        if apply_zoom {
            self.zoom_to(domain[0][0], domain[0][1], domain[1][0], domain[1][1]);
        }
        Some(domain)
    }

    /// Cancels the current brush selection.
    pub fn cancel_brush(&mut self) {
        self.brush_start = None;
        self.brush_end = None;
    }

    /// Active brush rectangle in plot-local pixels `(x0, y0, x1, y1)`, ordered.
    #[must_use]
    pub fn current_brush_selection(&self) -> Option<(f32, f32, f32, f32)> {
        let (sx, sy) = self.brush_start?;
        let (ex, ey) = self.brush_end?;
        Some((sx.min(ex), sy.min(ey), sx.max(ex), sy.max(ey)))
    }

    /// Whether a brush selection is active.
    #[must_use]
    pub fn is_brushing(&self) -> bool {
        self.brush_start.is_some()
    }

    /// Applies a keyboard navigation action.
    pub fn apply_keyboard_action(
        &mut self,
        action: ChartKeyboardAction,
        pan_step_px: f32,
        zoom_factor: f64,
    ) {
        let pan_step = if pan_step_px.is_finite() && pan_step_px > 0.0 {
            pan_step_px
        } else {
            40.0
        };
        let zoom_factor = if zoom_factor.is_finite() && zoom_factor > 1.0 {
            zoom_factor
        } else {
            1.1
        };
        match action {
            ChartKeyboardAction::ZoomIn => {
                let (width, height) = self.plot_size;
                self.zoom_around_pixel(width * 0.5, height * 0.5, 1.0 / zoom_factor);
            }
            ChartKeyboardAction::ZoomOut => {
                let (width, height) = self.plot_size;
                self.zoom_around_pixel(width * 0.5, height * 0.5, zoom_factor);
            }
            ChartKeyboardAction::PanLeft => self.pan_by_pixels(pan_step, 0.0),
            ChartKeyboardAction::PanRight => self.pan_by_pixels(-pan_step, 0.0),
            ChartKeyboardAction::PanUp => self.pan_by_pixels(0.0, pan_step),
            ChartKeyboardAction::PanDown => self.pan_by_pixels(0.0, -pan_step),
            ChartKeyboardAction::ResetZoom => self.reset_zoom(),
        }
    }

    /// Returns the nearest point index within `max_distance` pixels of `click`.
    #[must_use]
    pub fn nearest_point_index(
        &self,
        points: &[(f64, f64)],
        click: (f64, f64),
        max_distance: f64,
    ) -> Option<usize> {
        let (cx, cy) = self.domain_to_pixel(click.0, click.1);
        let mut best: Option<(f32, usize)> = None;
        for (index, (x, y)) in points.iter().enumerate() {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let (px, py) = self.domain_to_pixel(*x, *y);
            let distance = (px - cx).hypot(py - cy);
            if distance <= max_distance as f32 && best.is_none_or(|(best, _)| distance < best) {
                best = Some((distance, index));
            }
        }
        best.map(|(_, index)| index)
    }
}

/// Returns the zoom factor for a wheel event, only when Ctrl is held.
///
/// The wheel zooms the chart under the pointer (the chart consumes the
/// event, so the enclosing pane does not scroll).
/// Returns `None` when the configuration disables wheel zoom, Ctrl is not
/// held, or the delta is not finite.
pub fn wheel_zoom_factor(config: &InteractiveConfig, delta_y: f32) -> Option<f64> {
    if !config.enable_wheel_zoom || !delta_y.is_finite() || delta_y == 0.0 {
        return None;
    }
    let factor = config.wheel_factor.powf(-f64::from(delta_y / 40.0));
    (factor.is_finite() && factor > 0.0).then_some(factor)
}

/// Returns the zoom factor for a pinch/trackpad gesture delta.
///
/// Positive `delta` zooms in (`factor < 1` for the chart interaction zoom).
pub fn pinch_zoom_factor(delta: f32) -> Option<f64> {
    if !delta.is_finite() {
        return None;
    }
    let factor = 1.0 / (1.0 + f64::from(delta.clamp(-0.9, 4.0)));
    (factor.is_finite() && factor > 0.0).then_some(factor)
}

/// Applies mouse-wheel zoom to chart interaction state when Ctrl is held.
///
/// Returns `true` when the event was consumed as a zoom; `false` means the
/// caller should let the wheel scroll the enclosing pane.
pub fn apply_wheel_zoom(
    interaction: &mut ChartInteraction,
    delta_y: f32,
    mouse_x: f32,
    mouse_y: f32,
    factor: f64,
    ctrl: bool,
) -> bool {
    if !factor.is_finite() || factor <= 1.0 || !ctrl || delta_y == 0.0 {
        return false;
    }
    let zoom = if delta_y > 0.0 { factor } else { 1.0 / factor };
    interaction.zoom_around_pixel(mouse_x, mouse_y, zoom);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interaction_converts_pixels_and_domains() {
        let state = ChartInteraction::new(0.0, 10.0, 0.0, 10.0).with_size(200.0, 100.0);
        let (px, py) = state.domain_to_pixel(5.0, 5.0);
        assert!((px - 100.0).abs() < 1e-3);
        assert!((py - 50.0).abs() < 1e-3);
        let (dx, dy) = state.point_to_domain(px, py);
        assert!((dx - 5.0).abs() < 1e-6);
        assert!((dy - 5.0).abs() < 1e-6);
    }

    #[test]
    fn zoom_wheel_pan_and_history() {
        let mut state = ChartInteraction::new(0.0, 100.0, 0.0, 10.0).with_size(200.0, 100.0);
        let original = state.x_domain();
        state.zoom_around_pixel(100.0, 50.0, 0.5);
        assert!(state.x_domain().1 - state.x_domain().0 < 100.0);
        assert!(state.is_zoomed());
        assert_eq!(state.zoom_level(), 1);
        state.pan_by_pixels(10.0, 0.0);
        assert_eq!(state.zoom_level(), 2);
        assert!(state.zoom_back());
        state.reset_zoom();
        assert_eq!(state.x_domain(), original);
        assert!(!state.is_zoomed());
    }

    #[test]
    fn log_zoom_and_pan_stay_positive() {
        let mut state = ChartInteraction::new(1.0, 1000.0, 1.0, 1000.0)
            .with_x_scale(ScaleType::Log)
            .with_y_scale(ScaleType::Log)
            .with_size(300.0, 200.0);
        state.zoom_around_pixel(150.0, 100.0, 0.5);
        assert!(state.x_domain().0 > 0.0 && state.x_domain().1 > 0.0);
        state.pan_by_pixels(25.0, -25.0);
        assert!(state.x_domain().0 > 0.0 && state.y_domain().0 > 0.0);
    }

    #[test]
    fn brush_selection_maps_and_zooms() {
        let mut state = ChartInteraction::new(0.0, 10.0, 0.0, 10.0).with_size(200.0, 100.0);
        state.start_brush(50.0, 25.0);
        state.update_brush(150.0, 75.0);
        assert!(state.is_brushing());
        let rect = state.current_brush_selection().unwrap();
        assert_eq!(rect, (50.0, 25.0, 150.0, 75.0));
        let domain = state.finish_brush(true).unwrap();
        assert!((domain[0][0] - 2.5).abs() < 1e-3);
        assert!((domain[0][1] - 7.5).abs() < 1e-3);
        assert!(!state.is_brushing());
        assert!(state.is_zoomed());
    }

    #[test]
    fn hover_and_keyboard_actions() {
        let mut state = ChartInteraction::new(0.0, 10.0, 0.0, 10.0).with_size(100.0, 100.0);
        assert!(state.update_hover_pixel(50.0, 50.0).is_some());
        assert!(state.hover_domain().is_some());
        assert!(state.update_hover_pixel(-1.0, 50.0).is_none());
        assert_eq!(keyboard_action_for_key("r"), Some(ChartKeyboardAction::ResetZoom));
        state.apply_keyboard_action(ChartKeyboardAction::ZoomIn, 20.0, 1.2);
        assert!(state.is_zoomed());
        state.apply_keyboard_action(ChartKeyboardAction::ResetZoom, 20.0, 1.2);
        assert!(!state.is_zoomed());
    }

    #[test]
    fn wheel_zoom_requires_ctrl_and_pinch_scales() {
        let config = InteractiveConfig::default();
        assert!(wheel_zoom_factor(&config, 0.0).is_none());
        let factor = wheel_zoom_factor(&config, 40.0).unwrap();
        assert!(factor < 1.0);
        let mut state = ChartInteraction::new(0.0, 100.0, 0.0, 10.0).with_size(200.0, 100.0);
        assert!(!apply_wheel_zoom(&mut state, 40.0, 100.0, 50.0, 1.15, false));
        assert!(!state.is_zoomed());
        assert!(apply_wheel_zoom(&mut state, 40.0, 100.0, 50.0, 1.15, true));
        assert!(state.is_zoomed());
        assert!(pinch_zoom_factor(0.5).unwrap() < 1.0);
        assert!(pinch_zoom_factor(-0.5).unwrap() > 1.0);
        assert!(pinch_zoom_factor(f32::NAN).is_none());
    }

    #[test]
    fn nearest_point_uses_pixel_distance() {
        let state = ChartInteraction::new(0.0, 10.0, 0.0, 10.0).with_size(100.0, 100.0);
        let points = [(1.0, 1.0), (5.0, 5.0), (9.0, 9.0)];
        assert_eq!(state.nearest_point_index(&points, (5.1, 5.0), 10.0), Some(1));
        assert_eq!(state.nearest_point_index(&points, (2.0, 2.0), 1.0), None);
    }

    #[test]
    fn box_zoom_right_to_left_zooms_out_through_the_rectangle() {
        let domains = box_zoom_domains(
            [0.0, 100.0],
            [0.0, 10.0],
            ScaleType::Linear,
            ScaleType::Linear,
            (200.0, 100.0),
            (150.0, 25.0),
            (50.0, 75.0),
        )
        .unwrap();
        // Rectangle is 100x50 px at centre domain (50, 5): half the plot on
        // each axis, so the old domain doubles around the centre.
        assert!((domains[0][0] + 50.0).abs() < 1e-6);
        assert!((domains[0][1] - 150.0).abs() < 1e-6);
        assert!((domains[1][0] + 5.0).abs() < 1e-6);
        assert!((domains[1][1] - 15.0).abs() < 1e-6);

        let mut state = ChartInteraction::new(0.0, 100.0, 0.0, 10.0).with_size(200.0, 100.0);
        state.start_brush(150.0, 25.0);
        state.update_brush(50.0, 75.0);
        let domain = state.finish_brush(true).unwrap();
        assert_eq!(domain, domains);
        assert!(state.x_domain().0 < 0.0 && state.x_domain().1 > 100.0);
        assert!(state.y_domain().0 < 0.0 && state.y_domain().1 > 10.0);
    }

    #[test]
    fn tiny_box_zoom_is_ignored_as_a_click() {
        let mut state = ChartInteraction::new(0.0, 100.0, 0.0, 10.0).with_size(200.0, 100.0);
        state.start_brush(50.0, 50.0);
        state.update_brush(53.0, 80.0);
        assert!(state.finish_brush(true).is_none());
        assert!(!state.is_brushing());
        assert_eq!(state.x_domain(), (0.0, 100.0));
        assert!(!state.is_zoomed());

        state.start_brush(50.0, 50.0);
        state.update_brush(90.0, 53.0);
        assert!(state.finish_brush(true).is_none());
    }

    #[test]
    fn box_zoom_in_and_log_scales() {
        let mut state = ChartInteraction::new(0.0, 100.0, 0.0, 10.0).with_size(200.0, 100.0);
        state.start_brush(50.0, 25.0);
        state.update_brush(150.0, 75.0);
        let domain = state.finish_brush(true).unwrap();
        assert!((domain[0][0] - 25.0).abs() < 1e-6);
        assert!((domain[0][1] - 75.0).abs() < 1e-6);
        assert!((domain[1][0] - 2.5).abs() < 1e-6);
        assert!((domain[1][1] - 7.5).abs() < 1e-6);

        let log = box_zoom_domains(
            [1.0, 1000.0],
            [1.0, 1000.0],
            ScaleType::Log,
            ScaleType::Log,
            (300.0, 300.0),
            (200.0, 200.0),
            (100.0, 100.0),
        )
        .unwrap();
        assert!(log[0][0] > 0.0 && log[0][0] < log[0][1]);
        assert!(log[1][0] > 0.0 && log[1][0] < log[1][1]);
    }

    #[test]
    fn axis_zoom_factors_zoom_in_right_and_up() {
        let right = axis_zoom_factor(100.0);
        assert!((right - (-1.0_f64).exp()).abs() < 1e-12);
        assert!(right < 1.0);
        assert!(axis_zoom_factor(-100.0) > 1.0);
        let (x_in, y_neutral) = axis_zoom_factors(100.0, 0.0);
        assert!(x_in < 1.0);
        assert!((y_neutral - 1.0).abs() < 1e-12);
        // Screen dy is positive downward: moving up zooms Y in.
        let (x_neutral, y_in) = axis_zoom_factors(0.0, -100.0);
        assert!((x_neutral - 1.0).abs() < 1e-12);
        assert!((y_in - right).abs() < 1e-12);
        assert!(axis_zoom_factors(0.0, 100.0).1 > 1.0);
    }

    #[test]
    fn ctrl_drag_axis_zoom_is_continuous_and_anchored() {
        let mut state = ChartInteraction::new(0.0, 100.0, 0.0, 100.0).with_size(200.0, 200.0);
        state.start_axis_zoom(100.0, 100.0);
        assert!(state.is_axis_zooming());
        assert!(state.update_axis_zoom(50.0, 0.0));
        let x = state.x_domain();
        assert!(x.0 > 0.0 && x.1 < 100.0);
        assert!((x.0 + x.1 - 100.0).abs() < 1e-6);
        assert_eq!(state.y_domain(), (0.0, 100.0));
        assert!(state.update_axis_zoom(50.0, -50.0));
        let y = state.y_domain();
        assert!(y.0 > 0.0 && y.1 < 100.0);
        assert!((y.0 + y.1 - 100.0).abs() < 1e-6);
        assert_eq!(state.zoom_level(), 0);
        assert!(state.finish_axis_zoom());
        assert!(!state.is_axis_zooming());
        assert_eq!(state.zoom_level(), 1);
        state.reset_x_axis();
        assert_eq!(state.x_domain(), (0.0, 100.0));
        assert_eq!(state.y_domain(), y);
        state.reset_y_axis();
        assert_eq!(state.y_domain(), (0.0, 100.0));
    }
}
