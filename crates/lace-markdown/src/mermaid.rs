//! Pure, GPUI-independent Mermaid theme derivation and standalone SVG
//! rendering (plan sections 6.2, 11.2 and 11.3).
//!
//! The public API is Lace-owned: callers pass a Mermaid source string and a
//! [`SyntaxPalette`], and receive a bare `<svg ...>...</svg>` string or a
//! non-panicking [`MermaidError`]. No `mermaid_rs_renderer` (or Mordant
//! wrapper) theme type is exposed in any public signature.
//!
//! Theme derivation uses the shared palette: `SyntaxPalette` → Syntect
//! `Theme` → `mordant::mermaid_theme::derive_mermaid_theme`, then
//! `mermaid_rs_renderer::render_with_options` with the default layout. The
//! renderer is synchronous CPU work; the GPUI layer spawns it on a background
//! executor and caches results.
//!
//! TODO(release): once `mordant::diagram::render_mermaid_svg` is published on
//! crates.io, delegate [`render_svg_with_options`] to that helper while
//! keeping this exact Lace public API and behaviour. Until then, this module
//! calls `mordant::mermaid_theme::derive_mermaid_theme` plus the published
//! `mermaid-rs-renderer` 0.3 directly (same dependency line as Mordant's
//! `diagram` feature).

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::theme::palette::SyntaxPalette;
use crate::theme::syntect::palette_to_syntect;

/// Maximum Mermaid source size accepted by the pure renderer, in UTF-8 bytes.
///
/// This is a resource bound for untrusted/LLM Markdown. Normal chat and
/// document diagrams are far smaller; larger fences stay highlighted source
/// in the GPUI layer rather than blocking on an unbounded render.
pub const MAX_MERMAID_SOURCE_BYTES: usize = 128 * 1024;

/// Why a Mermaid render did not produce an SVG.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MermaidErrorKind {
    /// The source was empty or only whitespace.
    EmptySource,
    /// The source exceeded the configured byte limit.
    SourceTooLarge,
    /// The Mermaid parser/renderer rejected the source.
    Render,
    /// The renderer panicked; caught and converted into an error.
    Panic,
}

/// A non-panicking Mermaid rendering failure with a human-readable message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MermaidError {
    kind: MermaidErrorKind,
    message: String,
}

impl MermaidError {
    fn new(kind: MermaidErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> MermaidErrorKind {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for MermaidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MermaidError {}

/// Resource bounds for one Mermaid render.
///
/// The default matches [`MAX_MERMAID_SOURCE_BYTES`]. No renderer theme or
/// layout type is exposed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MermaidRenderOptions {
    /// Reject sources larger than this many UTF-8 bytes.
    pub max_source_bytes: usize,
}

impl Default for MermaidRenderOptions {
    fn default() -> Self {
        Self {
            max_source_bytes: MAX_MERMAID_SOURCE_BYTES,
        }
    }
}

impl MermaidRenderOptions {
    pub fn with_max_source_bytes(mut self, max_source_bytes: usize) -> Self {
        self.max_source_bytes = max_source_bytes;
        self
    }
}

/// Render `source` as a bare, standalone SVG using colors derived from
/// `palette`.
///
/// Returns `<svg ...>...</svg>` directly: there is no `<div class="mermaid">`
/// or HTML wrapper. Invalid syntax, empty input, oversized input and renderer
/// panics are returned as [`MermaidError`]; this function never panics on
/// caller-controlled source.
pub fn render_svg(source: &str, palette: &SyntaxPalette) -> Result<String, MermaidError> {
    render_svg_with_options(source, palette, MermaidRenderOptions::default())
}

/// [`render_svg`] with explicit resource bounds.
pub fn render_svg_with_options(
    source: &str,
    palette: &SyntaxPalette,
    options: MermaidRenderOptions,
) -> Result<String, MermaidError> {
    if source.trim().is_empty() {
        return Err(MermaidError::new(
            MermaidErrorKind::EmptySource,
            "Mermaid source is empty",
        ));
    }
    if source.len() > options.max_source_bytes {
        return Err(MermaidError::new(
            MermaidErrorKind::SourceTooLarge,
            format!(
                "Mermaid source is {} bytes, exceeding the {} byte limit",
                source.len(),
                options.max_source_bytes
            ),
        ));
    }

    // Convert through Lace's shared theme bridge, then derive Mermaid colors
    // with Mordant's public helper. `rs_theme` stays internal to this call.
    let syntect_theme = palette_to_syntect(palette);
    let derived = mordant::mermaid_theme::derive_mermaid_theme(&syntect_theme);
    let render_options = mermaid_rs_renderer::RenderOptions {
        theme: derived.rs_theme,
        layout: mermaid_rs_renderer::LayoutConfig::default(),
    };

    // The renderer is pure Rust and should not panic on arbitrary source, but
    // treat untrusted input defensively and convert any panic into an error.
    let svg = catch_render(|| {
        mermaid_rs_renderer::render_with_options(source, render_options)
            .map_err(|error| format!("{error:#}"))
    })?;

    let trimmed = svg.trim_start();
    if !trimmed.starts_with("<svg") {
        return Err(MermaidError::new(
            MermaidErrorKind::Render,
            "Mermaid renderer returned output that is not a standalone SVG",
        ));
    }
    Ok(svg)
}

fn catch_render(
    render: impl FnOnce() -> Result<String, String>,
) -> Result<String, MermaidError> {
    match catch_unwind(AssertUnwindSafe(render)) {
        Ok(Ok(svg)) => Ok(svg),
        Ok(Err(message)) => Err(MermaidError::new(
            MermaidErrorKind::Render,
            if message.trim().is_empty() {
                "Mermaid syntax error".to_owned()
            } else {
                message
            },
        )),
        Err(_) => Err(MermaidError::new(
            MermaidErrorKind::Panic,
            "Mermaid renderer panicked",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::palette::{Color, RoleStyle};

    fn sample_flowchart() -> &'static str {
        "flowchart TD\n    A[Start] --> B{Choice}\n    B -->|Yes| C[Done]\n    B -->|No| D[Retry]\n"
    }

    fn palette_with_colors(
        background: Color,
        foreground: Color,
        active_line: Color,
        keyword: Color,
        string: Color,
    ) -> SyntaxPalette {
        let mut palette = SyntaxPalette::default();
        palette.editor.background = background;
        palette.editor.foreground = foreground;
        palette.editor.active_line = active_line;
        palette.editor.selection = Some(active_line);
        palette.syntax.keyword = RoleStyle::new(keyword);
        palette.syntax.string = RoleStyle::new(string);
        palette.syntax.function = RoleStyle::new(foreground);
        palette.syntax.type_ = RoleStyle::new(string);
        palette
    }

    #[test]
    fn valid_flowchart_returns_single_bare_svg_without_html_wrapper() {
        let palette = SyntaxPalette::default();
        let svg = render_svg(sample_flowchart(), &palette).expect("valid Mermaid renders");
        assert!(svg.starts_with("<svg"), "unexpected prefix: {:?}", &svg[..svg.len().min(80)]);
        assert!(svg.trim_end().ends_with("</svg>"));
        assert_eq!(svg.matches("<svg").count(), 1, "expected one root SVG");
        assert!(!svg.contains("<div"), "SVG must not be wrapped in HTML");
        assert!(!svg.contains("class=\"mermaid\""));
        assert!(!svg.contains("<script"), "renderer must emit no scripts");
    }

    #[test]
    fn different_palettes_change_svg_colors() {
        let dark = palette_with_colors(
            Color::rgb(0x10, 0x20, 0x30),
            Color::rgb(0xee, 0xf0, 0xf2),
            Color::rgb(0x22, 0x33, 0x44),
            Color::rgb(0x6f, 0x8f, 0xf0),
            Color::rgb(0x98, 0xc3, 0x79),
        );
        let light = palette_with_colors(
            Color::rgb(0xfa, 0xfb, 0xfc),
            Color::rgb(0x1f, 0x23, 0x28),
            Color::rgb(0xe2, 0xe8, 0xf0),
            Color::rgb(0xc4, 0x1e, 0x3a),
            Color::rgb(0x0f, 0x7b, 0x58),
        );

        let dark_svg = render_svg(sample_flowchart(), &dark).expect("dark renders");
        let light_svg = render_svg(sample_flowchart(), &light).expect("light renders");

        assert_ne!(dark_svg, light_svg, "palette change must change SVG output");
        // Background and derived line colors come from the palette.
        assert!(
            dark_svg.contains("#102030"),
            "dark background missing from SVG"
        );
        assert!(
            dark_svg.contains("#6f8ff0"),
            "dark keyword/line accent missing from SVG"
        );
        assert!(
            light_svg.contains("#fafbfc"),
            "light background missing from SVG"
        );
        assert!(
            light_svg.contains("#c41e3a"),
            "light keyword/line accent missing from SVG"
        );
        assert!(!light_svg.contains("#102030"));
    }

    #[test]
    fn invalid_syntax_returns_render_error() {
        let palette = SyntaxPalette::default();
        let error = render_svg("not a mermaid diagram at all\n", &palette)
            .expect_err("invalid syntax must fail");
        assert_eq!(error.kind(), MermaidErrorKind::Render);
        assert!(!error.message().is_empty());

        let broken = render_svg("flowchart TD\n    A -->\n", &palette);
        assert!(broken.is_err(), "incomplete edge must not render");
    }

    #[test]
    fn empty_and_whitespace_sources_return_empty_source_error() {
        let palette = SyntaxPalette::default();
        for source in ["", "   \n\t\n"] {
            let error = render_svg(source, &palette).expect_err("empty source fails");
            assert_eq!(error.kind(), MermaidErrorKind::EmptySource);
            assert!(error.to_string().contains("empty"));
        }
    }

    #[test]
    fn oversized_source_is_rejected_without_rendering() {
        let palette = SyntaxPalette::default();
        let source = "flowchart TD\n    A --> B\n".repeat(8);
        let options = MermaidRenderOptions::default().with_max_source_bytes(32);
        let error = render_svg_with_options(&source, &palette, options)
            .expect_err("oversized source fails");
        assert_eq!(error.kind(), MermaidErrorKind::SourceTooLarge);
        assert!(error.message().contains("exceeding"));
    }

    #[test]
    fn panic_is_caught_and_reported_as_error() {
        let error = catch_render(|| panic!("synthetic renderer panic"))
            .expect_err("panic becomes error");
        assert_eq!(error.kind(), MermaidErrorKind::Panic);
        assert!(error.to_string().contains("panicked"));
    }

    #[test]
    fn public_render_signature_does_not_expose_renderer_theme_types() {
        // Compile-time API-shape assertion: the public entry point only names
        // Lace types and standard library types.
        let render: fn(&str, &SyntaxPalette) -> Result<String, MermaidError> = render_svg;
        let palette = SyntaxPalette::default();
        assert!(render(sample_flowchart(), &palette).is_ok());
    }
}
