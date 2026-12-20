//! Small Lace/gpui-kit theme projections shared by the view, code, extension
//! and chat modules.
//!
//! Lace's `skin::publish` writes its OKLCH-resolved tokens into the active
//! gpui-kit component theme (colors, semantic tokens, radius, typography and
//! the derived `HighlightTheme`). This module maps those public theme values
//! onto the handful of roles the Markdown surface needs; it holds no global
//! state and does not duplicate the palette/theme bridge in `crates/lace-markdown`.

use gpui_kit::component::theme::Theme;
use gpui_kit::{Hsla, Pixels, SharedString};

/// Colors and typography used by Lace's GPUI Markdown surface.
#[derive(Clone, Debug)]
pub struct MarkdownPalette {
    pub foreground: Hsla,
    pub muted_foreground: Hsla,
    pub link: Hsla,
    pub link_hover: Hsla,
    pub selection: Hsla,
    pub code_background: Hsla,
    pub border: Hsla,
    pub radius: Pixels,
    pub radius_small: Pixels,
    pub mono_font: SharedString,
    pub mono_size: Pixels,
    pub inline_mono_size: Pixels,
    pub body_size: Pixels,
    pub padding_x: Pixels,
    pub padding_y: Pixels,
    pub is_dark: bool,
}

impl MarkdownPalette {
    /// Read the active gpui-kit/Lace theme.
    pub fn from_theme(theme: &Theme) -> Self {
        let tokens = theme.semantic_tokens();
        Self {
            foreground: theme.foreground,
            muted_foreground: theme.muted_foreground,
            link: theme.link,
            link_hover: theme.link_hover,
            selection: theme.selection,
            // Lace's `apply_to_theme_color` maps `tokens.color_mid` (the same
            // editor/code background the syntax palette contrasts against)
            // onto gpui-kit's `muted` role.
            code_background: theme.muted,
            border: theme.border,
            radius: tokens.radius.md,
            radius_small: tokens.radius.sm,
            mono_font: tokens.typography.mono,
            mono_size: tokens.typography.mono_md.size,
            inline_mono_size: tokens.typography.sm.size,
            body_size: tokens.typography.md.size,
            padding_x: tokens.spacing.md,
            padding_y: tokens.spacing.sm,
            is_dark: theme.is_dark(),
        }
    }

    /// A card-like background derived from the code surface, used by native
    /// extension cards (frontmatter, thinking/tool segments).
    pub fn card_background(&self) -> Hsla {
        self.code_background
    }

    /// Subtle error/fallback foreground used for malformed math and literal
    /// fallback content.
    pub fn subtle_error(&self, theme: &Theme) -> Hsla {
        let danger = theme.danger;
        mix_hsla(self.muted_foreground, danger, 0.45)
    }

    /// Primary status color for a native chat segment.
    pub fn status_color(&self, theme: &Theme, tone: StatusTone) -> Hsla {
        match tone {
            StatusTone::Neutral => self.muted_foreground,
            StatusTone::Info => theme.info,
            StatusTone::Success => theme.success,
            StatusTone::Warning => theme.warning,
            StatusTone::Error => theme.danger,
        }
    }
}

/// Whether a native chat segment shows neutral, informational, success,
/// warning or error emphasis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusTone {
    #[default]
    Neutral,
    Info,
    Success,
    Warning,
    Error,
}

fn mix_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let a_rgb = a.to_rgb();
    let b_rgb = b.to_rgb();
    let r = a_rgb.r + (b_rgb.r - a_rgb.r) * t;
    let g = a_rgb.g + (b_rgb.g - a_rgb.g) * t;
    let bl = a_rgb.b + (b_rgb.b - a_rgb.b) * t;
    let alpha = a.a + (b.a - a.a) * t;
    gpui_kit::Rgba {
        r,
        g,
        b: bl,
        a: alpha,
    }
    .into()
}
