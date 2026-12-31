//! Lace's UI font sizes.
//!
//! Lace describes its chrome in points (a 10pt title and tab font) while
//! GPUI sizes text in logical pixels or rems. A point is 4/3 logical pixels
//! at 96 dpi and the kit's default rem is 16px = 12pt, so a point size in
//! rems follows both the window's DPI scaling and the kit's theme font size
//! (and Lace's central font scale).

use gpui_kit::gpui::{px, rems, App, Pixels, Rems};
use gpui_kit::component::Theme;

/// A point size in rems, so it follows the kit's theme font size and Lace's
/// central font scale. The kit's default rem is 16px = 12pt at 96 dpi.
pub(crate) const fn pt(points: f32) -> Rems {
    rems(points / 12.0)
}

/// How much larger than its default the kit's font is: the app's font size,
/// which Lace's central font scale sets.
pub(crate) fn font_scale(cx: &App) -> f32 {
    cx.try_global::<Theme>().map_or(1.0, |theme| f32::from(theme.font_size) / 16.0)
}

/// `size`, a size of the chrome beside text of the default font size, at the
/// app's font size: a bar's height, a button's box.
pub(crate) fn scaled(size: Pixels, cx: &App) -> Pixels {
    px(f32::from(size) * font_scale(cx))
}

/// Lace's 10pt UI font: sidebar titles, sidebar rail tabs/buttons, dock tabs
/// (regular and pill) and floating pane tabs.
pub(crate) const TEXT_SIZE: Rems = pt(10.0);
