//! Colour adjustments and soft elevation for the optional modern look.

use crate::color::{self, Rgba};
use crate::{ThemeSpec, Tokens};

/// Increase OKLCH chroma by six percent, preserving hue, lightness and alpha.
pub fn vibrant(color: Rgba) -> Rgba {
    let (lightness, chroma, hue) = color::to_oklch(color);
    color::from_oklch_a(lightness, chroma * 1.06, hue, color[3])
}

/// Increase the foreground's contrast against its surface by four percent,
/// within the limits of its opacity and the display gamut.
pub fn stronger(foreground: Rgba, surface: Rgba) -> Rgba {
    color::ensure_contrast(
        foreground,
        surface,
        color::contrast_ratio(foreground, surface) * 1.04,
    )
}

/// Derive the modern look from the application's current palette.
pub(crate) fn theme_spec(spec: &ThemeSpec, tokens: &Tokens) -> ThemeSpec {
    ThemeSpec {
        accent: vibrant(spec.accent),
        text: stronger(tokens.text, tokens.panel_bg),
        border: Some(stronger(tokens.border_color, tokens.panel_bg)),
        focus_border: spec.focus_border.map(vibrant),
        sidebar_tab_border_active: spec.sidebar_tab_border_active.map(vibrant),
        tab_outline_active: spec.tab_outline_active.map(vibrant),
        success: spec.success.map(vibrant),
        warning: spec.warning.map(vibrant),
        error: spec.error.map(vibrant),
        info: spec.info.map(vibrant),
        outline_strength: (spec.outline_strength * 1.04).min(1.0),
        ..*spec
    }
}

/// How high a surface sits above what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Elevation {
    /// A raised face: button, knob, switch thumb.
    Raised,
    /// A dock card in its gap.
    Card,
    /// A popup, menu, tooltip, the slide-out sidebar panel, a floating pane.
    Overlay,
}

/// One drop shadow layer: colour, vertical offset, blur, spread (px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// Shadow colour (black at some alpha).
    pub color: Rgba,
    /// Downward offset, px.
    pub offset_y: f32,
    /// Blur radius, px.
    pub blur: f32,
    /// Spread, px (negative pulls the shadow in under the face).
    pub spread: f32,
}

const fn black(alpha: u8) -> Rgba {
    [0, 0, 0, alpha]
}

/// The shadow layers for `level` on a light or dark canvas, tight key
/// shadow first, then the soft ambient one. Dark canvases need denser
/// shadows to read at all; light ones stay airy.
pub fn shadow(level: Elevation, is_light: bool) -> [Shadow; 2] {
    let (key, ambient) = match (level, is_light) {
        (Elevation::Raised, true) => ((18, 1.0, 2.0, 0.0), (10, 1.0, 3.0, 0.0)),
        (Elevation::Raised, false) => ((60, 1.0, 2.0, 0.0), (28, 1.0, 4.0, 0.0)),
        (Elevation::Card, true) => ((14, 1.0, 3.0, 0.0), (12, 4.0, 14.0, -2.0)),
        (Elevation::Card, false) => ((70, 1.0, 3.0, 0.0), (60, 6.0, 18.0, -2.0)),
        (Elevation::Overlay, true) => ((26, 2.0, 6.0, 0.0), (30, 10.0, 28.0, -4.0)),
        (Elevation::Overlay, false) => ((96, 2.0, 6.0, 0.0), (110, 12.0, 32.0, -4.0)),
    };
    let layer = |(alpha, offset_y, blur, spread)| Shadow {
        color: black(alpha),
        offset_y,
        blur,
        spread,
    };
    [layer(key), layer(ambient)]
}

/// Convert the elevation layers to GPUI shadows.
pub fn box_shadows(level: Elevation, is_light: bool) -> Vec<gpui_kit::gpui::BoxShadow> {
    use gpui_kit::gpui::{point, px, BoxShadow};

    shadow(level, is_light)
        .into_iter()
        .map(|layer| BoxShadow {
            color: crate::skin::hsla(layer.color),
            offset: point(px(0.), px(layer.offset_y)),
            blur_radius: px(layer.blur),
            spread_radius: px(layer.spread),
            inset: false,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_presets_keep_theme_geometry_and_text_contrast() {
        for spec in crate::ALL {
            let classic = crate::build(spec);
            let adjusted = theme_spec(spec, &classic);
            let modern = crate::build(&adjusted);
            assert_eq!(modern.is_light, classic.is_light, "{}", spec.name);
            assert_eq!(modern.button_radius, classic.button_radius, "{}", spec.name);
            assert_eq!(modern.corner_radius, classic.corner_radius, "{}", spec.name);
            assert_eq!(modern.tab_radius, classic.tab_radius, "{}", spec.name);
            assert_eq!(
                modern.tab_indicator_pos, classic.tab_indicator_pos,
                "{}",
                spec.name
            );
            assert_eq!(
                modern.tab_indicator_width, classic.tab_indicator_width,
                "{}",
                spec.name
            );
            assert!(
                color::contrast_ratio(modern.text, modern.panel_bg)
                    >= color::contrast_ratio(classic.text, classic.panel_bg),
                "{}",
                spec.name
            );
        }
    }

    #[test]
    fn elevation_has_a_tight_and_an_ambient_layer() {
        for level in [Elevation::Raised, Elevation::Card, Elevation::Overlay] {
            let light = shadow(level, true);
            let dark = shadow(level, false);
            assert!(light[0].blur < light[1].blur);
            assert!(dark[0].color[3] > light[0].color[3]);
            assert!(dark[1].color[3] > light[1].color[3]);
        }
    }
}
