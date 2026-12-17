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
// crates/gpui-px/src/color_scale.rs and crates/gpui-px/src/color_range.rs
//! Renderer-free colour scales and display ranges for `px` charts.
//!
//! Upstream maps through `d3rs::color::D3Color`; this port keeps the same
//! palettes and mapping rules on a small local [`Rgb`] type, because Lace's
//! vendored `d3` subset does not include the colour module.

use std::sync::Arc;

use super::ChartError;

/// An 8-bit sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

impl Rgb {
    /// Builds a colour from a `0xRRGGBB` literal.
    #[must_use]
    pub const fn from_hex(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xff) as u8,
            g: ((hex >> 8) & 0xff) as u8,
            b: (hex & 0xff) as u8,
        }
    }

    /// The `0xRRGGBB` representation.
    #[must_use]
    pub const fn to_hex(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | self.b as u32
    }

    /// Linear interpolation towards `other` at `t` in `[0, 1]`.
    #[must_use]
    pub fn interpolate(self, other: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| {
            (f64::from(a) + (f64::from(b) - f64::from(a)) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self {
            r: mix(self.r, other.r),
            g: mix(self.g, other.g),
            b: mix(self.b, other.b),
        }
    }
}

/// Colour scale for 2D visualizations (heatmaps) and continuous channels.
///
/// The palette names and endpoints follow `gpui-px`'s `ColorScale`.
#[derive(Clone, Default)]
pub enum ColorScale {
    /// Viridis: perceptually uniform, colour-blind friendly (purple to yellow).
    #[default]
    Viridis,
    /// Plasma: perceptually uniform (purple to orange to yellow).
    Plasma,
    /// Inferno: perceptually uniform (black to yellow).
    Inferno,
    /// Magma: perceptually uniform (black to near-white).
    Magma,
    /// Heat: blue, white, red.
    Heat,
    /// Coolwarm: cool blue to warm red.
    Coolwarm,
    /// Greys: white to black.
    Greys,
    /// Cividis: colour-vision-deficiency optimised sequential ramp.
    Cividis,
    /// Turbo: high-contrast rainbow ramp.
    Turbo,
    /// Warm: warm sequential ramp.
    Warm,
    /// Cool: cool sequential ramp.
    Cool,
    /// YlGnBu: yellow, green, blue.
    YlGnBu,
    /// YlOrRd: yellow, orange, red.
    YlOrRd,
    /// RdBu: red, white, blue diverging ramp.
    RdBu,
    /// Spectral: spectral diverging ramp.
    Spectral,
    /// Sinebow: cyclic rainbow ramp.
    Sinebow,
    /// Custom function mapping `[0, 1]` to a colour.
    Custom(Arc<dyn Fn(f64) -> Rgb + Send + Sync>),
}

impl std::fmt::Debug for ColorScale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Viridis => "Viridis",
            Self::Plasma => "Plasma",
            Self::Inferno => "Inferno",
            Self::Magma => "Magma",
            Self::Heat => "Heat",
            Self::Coolwarm => "Coolwarm",
            Self::Greys => "Greys",
            Self::Cividis => "Cividis",
            Self::Turbo => "Turbo",
            Self::Warm => "Warm",
            Self::Cool => "Cool",
            Self::YlGnBu => "YlGnBu",
            Self::YlOrRd => "YlOrRd",
            Self::RdBu => "RdBu",
            Self::Spectral => "Spectral",
            Self::Sinebow => "Sinebow",
            Self::Custom(_) => return write!(f, "ColorScale::Custom(...)"),
        };
        write!(f, "ColorScale::{name}")
    }
}

impl ColorScale {
    /// Creates a custom colour scale from a function mapping `[0, 1]`.
    pub fn custom<F>(f: F) -> Self
    where
        F: Fn(f64) -> Rgb + Send + Sync + 'static,
    {
        Self::Custom(Arc::new(f))
    }

    /// Maps a value in `[0, 1]` to a colour, clamping out-of-range values.
    #[must_use]
    pub fn map(&self, t: f64) -> Rgb {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            Self::Viridis => interpolate_palette(
                t,
                &[
                    0x440154, 0x482878, 0x3e4a89, 0x31688e, 0x26838f, 0x1f9e89, 0x35b779,
                    0x6ece58, 0xb5de2b, 0xfde725,
                ],
            ),
            Self::Plasma => interpolate_palette(
                t,
                &[
                    0x0d0887, 0x46039f, 0x7201a8, 0x9c179e, 0xbd3786, 0xd8576b, 0xed7953,
                    0xfb9f3a, 0xfdca26, 0xf0f921,
                ],
            ),
            Self::Inferno => interpolate_palette(
                t,
                &[
                    0x000004, 0x1b0c41, 0x4a0c6b, 0x781c6d, 0xa52c60, 0xcf4446, 0xed6925,
                    0xfb9b06, 0xf7d13d, 0xfcffa4,
                ],
            ),
            Self::Magma => interpolate_palette(
                t,
                &[
                    0x000004, 0x180f3d, 0x440f76, 0x721f81, 0x9e2f7f, 0xcd4071, 0xf1605d,
                    0xfd9668, 0xfeca8d, 0xfcfdbf,
                ],
            ),
            Self::Heat => {
                if t < 0.5 {
                    Rgb::from_hex(0x0571b0).interpolate(Rgb::from_hex(0xf7f7f7), t * 2.0)
                } else {
                    Rgb::from_hex(0xf7f7f7).interpolate(Rgb::from_hex(0xca0020), (t - 0.5) * 2.0)
                }
            }
            Self::Coolwarm => interpolate_palette(
                t,
                &[
                    0x3b4cc0, 0x6788ee, 0x9abbff, 0xc9d7f0, 0xedd1c2, 0xf7a789, 0xe36a53,
                    0xb40426,
                ],
            ),
            Self::Greys => Rgb::from_hex(0xffffff).interpolate(Rgb::from_hex(0x000000), t),
            Self::Cividis => interpolate_palette(
                t,
                &[
                    0x00204d, 0x00306f, 0x39486b, 0x575d6d, 0x707173, 0x8a8779, 0xa69d75,
                    0xc3b36f, 0xe3c964, 0xffea46,
                ],
            ),
            Self::Turbo => interpolate_palette(
                t,
                &[
                    0x30123b, 0x4662d7, 0x2cc9f0, 0x45f08a, 0xc9e13a, 0xfe9b2f, 0xe4461c,
                    0x7a0402,
                ],
            ),
            Self::Warm => interpolate_palette(
                t,
                &[0x6e4ea8, 0xa252a0, 0xd3577f, 0xf36a5f, 0xfe9b56, 0xfdcf6b, 0xf7f5ae],
            ),
            Self::Cool => interpolate_palette(
                t,
                &[0x6e40aa, 0x4c6edb, 0x2b93f1, 0x28bce8, 0x44d8cf, 0x7ee8b1, 0xc8f2a9],
            ),
            Self::YlGnBu => interpolate_palette(
                t,
                &[
                    0xffffd9, 0xedf8b1, 0xc7e9b4, 0x7fcdbb, 0x41b6c4, 0x1d91c0, 0x225ea8,
                    0x253494, 0x081d58,
                ],
            ),
            Self::YlOrRd => interpolate_palette(
                t,
                &[
                    0xffffcc, 0xffeda0, 0xfed976, 0xfeb24c, 0xfd8d3c, 0xfc4e2a, 0xe31a1c,
                    0xbd0026, 0x800026,
                ],
            ),
            Self::RdBu => interpolate_palette(
                t,
                &[
                    0x67001f, 0xb2182b, 0xd6604d, 0xf4a582, 0xfddbc7, 0xf7f7f7, 0xd1e5f0,
                    0x92c5de, 0x4393c3, 0x2166ac, 0x053061,
                ],
            ),
            Self::Spectral => interpolate_palette(
                t,
                &[
                    0x9e0142, 0xd53e4f, 0xf46d43, 0xfdae61, 0xfee08b, 0xffffbf, 0xe6f598,
                    0xabdda4, 0x66c2a5, 0x3288bd, 0x5e4fa2,
                ],
            ),
            Self::Sinebow => sinebow(t),
            Self::Custom(f) => f(t),
        }
    }

    /// Returns a cloned closure equivalent to [`ColorScale::map`].
    pub fn to_fn(&self) -> impl Fn(f64) -> Rgb + Send + Sync + Clone + 'static {
        let scale = self.clone();
        move |t: f64| scale.map(t)
    }
}

fn interpolate_palette(t: f64, hexes: &[u32]) -> Rgb {
    if hexes.is_empty() {
        return Rgb::default();
    }
    if hexes.len() == 1 {
        return Rgb::from_hex(hexes[0]);
    }
    let scaled = t * (hexes.len() - 1) as f64;
    let index = (scaled.floor() as usize).min(hexes.len() - 2);
    let local = scaled - index as f64;
    Rgb::from_hex(hexes[index]).interpolate(Rgb::from_hex(hexes[index + 1]), local)
}

fn sinebow(t: f64) -> Rgb {
    let segment = t * 3.0;
    let local = segment - segment.floor();
    let (from, to) = match segment.floor() as usize % 3 {
        0 => (Rgb::from_hex(0xff4040), Rgb::from_hex(0x40ff40)),
        1 => (Rgb::from_hex(0x40ff40), Rgb::from_hex(0x4040ff)),
        _ => (Rgb::from_hex(0x4040ff), Rgb::from_hex(0xff4040)),
    };
    from.interpolate(to, local)
}

/// Whether a symmetric range infers its extent from the data or fixes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AutoOrFixed {
    /// Infer the extent from the data around the centre.
    Auto,
    /// A fixed half-width.
    Fixed(f64),
}

/// How a display range is resolved from the data extent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorRange {
    /// Use the data extent, expanding a constant field to a useful range.
    Auto,
    /// Use an explicitly validated minimum and maximum.
    Fixed {
        /// Minimum colour value.
        min: f64,
        /// Maximum colour value.
        max: f64,
    },
    /// Centre the range around `center` with an automatic or fixed extent.
    Symmetric {
        /// Centre of the symmetric range.
        center: f64,
        /// Half-width mode.
        extent: AutoOrFixed,
    },
}

impl ColorRange {
    /// Resolves this display range from a finite data extent.
    pub fn resolve(&self, data_min: f64, data_max: f64) -> Result<[f64; 2], ChartError> {
        if !data_min.is_finite() || !data_max.is_finite() || data_min > data_max {
            return Err(ChartError::InvalidData {
                field: "color_range",
                reason: "data extent must be finite and ordered",
            });
        }
        let range = match *self {
            Self::Auto => {
                if (data_max - data_min).abs() <= f64::EPSILON {
                    let padding = 1.0_f64.max(data_min.abs() * 0.05);
                    [data_min - padding, data_max + padding]
                } else {
                    [data_min, data_max]
                }
            }
            Self::Fixed { min, max } => [min, max],
            Self::Symmetric { center, extent } => {
                if !center.is_finite() {
                    return Err(ChartError::InvalidData {
                        field: "color_range",
                        reason: "symmetric center must be finite",
                    });
                }
                let extent = match extent {
                    AutoOrFixed::Auto => (data_min - center).abs().max((data_max - center).abs()),
                    AutoOrFixed::Fixed(extent) => extent,
                };
                [center - extent, center + extent]
            }
        };
        if range[0].is_finite() && range[1].is_finite() && range[0] < range[1] {
            Ok(range)
        } else {
            Err(ChartError::InvalidData {
                field: "color_range",
                reason: "range bounds must be finite and min must be less than max",
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viridis_endpoints_and_clamping() {
        let start = ColorScale::Viridis.map(0.0);
        let end = ColorScale::Viridis.map(1.0);
        assert!(start.r < 80 && start.b > 60);
        assert!(end.r > 200 && end.g > 200);
        assert_eq!(ColorScale::Viridis.map(-0.5), start);
        assert_eq!(ColorScale::Viridis.map(1.5), end);
    }

    #[test]
    fn heat_is_diverging() {
        let low = ColorScale::Heat.map(0.0);
        let mid = ColorScale::Heat.map(0.5);
        let high = ColorScale::Heat.map(1.0);
        assert!(low.b > low.r);
        assert!(mid.r > 230 && mid.g > 230 && mid.b > 230);
        assert!(high.r > high.b);
    }

    #[test]
    fn custom_scale_and_debug() {
        let scale = ColorScale::custom(|t| {
            Rgb::from_hex(0xff0000).interpolate(Rgb::from_hex(0x00ff00), t)
        });
        let mid = scale.map(0.5);
        assert!(mid.r > 100 && mid.g > 100);
        assert_eq!(format!("{scale:?}"), "ColorScale::Custom(...)");
        assert_eq!(format!("{:?}", ColorScale::Viridis), "ColorScale::Viridis");
    }

    #[test]
    fn named_scales_are_finite() {
        for scale in [
            ColorScale::Viridis,
            ColorScale::Plasma,
            ColorScale::Inferno,
            ColorScale::Magma,
            ColorScale::Heat,
            ColorScale::Coolwarm,
            ColorScale::Greys,
            ColorScale::Cividis,
            ColorScale::Turbo,
            ColorScale::Warm,
            ColorScale::Cool,
            ColorScale::YlGnBu,
            ColorScale::YlOrRd,
            ColorScale::RdBu,
            ColorScale::Spectral,
            ColorScale::Sinebow,
        ] {
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let c = scale.map(t);
                assert_eq!(c.to_hex() >> 16, u32::from(c.r));
            }
        }
    }

    #[test]
    fn auto_range_uses_data_extent() {
        assert_eq!(ColorRange::Auto.resolve(-2.0, 8.0).unwrap(), [-2.0, 8.0]);
    }

    #[test]
    fn symmetric_range_centers_zero() {
        let range = ColorRange::Symmetric {
            center: 0.0,
            extent: AutoOrFixed::Auto,
        }
        .resolve(-3.0, 8.0)
        .unwrap();
        assert_eq!(range, [-8.0, 8.0]);
    }

    #[test]
    fn fixed_range_is_validated() {
        ColorRange::Fixed { min: 5.0, max: 5.0 }
            .resolve(0.0, 1.0)
            .unwrap_err();
    }

    #[test]
    fn constant_field_expands_to_a_valid_range() {
        let range = ColorRange::Auto.resolve(3.0, 3.0).unwrap();
        assert!(range[0] < range[1]);
        assert!(range[0] <= 3.0 && range[1] >= 3.0);
    }
}
