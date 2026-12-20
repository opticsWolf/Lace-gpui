//! `lace-markdown` — the pure, GPUI-independent side of Lace's Markdown
//! integration.
//!
//! Phase 1 provides the theme bridge described in
//! `docs/plans/mordant-markdown-integration.md` (sections 6.2 and 7):
//!
//! - [`theme::palette::SyntaxPalette`] — Lace's canonical syntax, editor and
//!   status palette, including all 41 GPUI `SyntaxColors` roles.
//! - [`theme::mapping`] — the semantic role ↔ TextMate scope table and the
//!   ordered probe stacks used by inverse import.
//! - [`theme::zed`] — a Zed/GPUI-compatible `HighlightTheme` JSON model and
//!   lossless file-model conversion between it and `SyntaxPalette`.
//! - [`theme::syntect`] *(feature `syntect`)* — `SyntaxPalette` → Syntect
//!   `Theme`.
//! - [`theme::import`] — Syntect `Theme`, `.tmTheme` XML and (feature
//!   `vscode-jsonc`) VSCode JSONC theme import into a `SyntaxPalette`, with a
//!   [`theme::report::ConversionReport`] for everything approximate.
//! - [`config::MarkdownFeatures`] — shared core/GFM/footnotes/frontmatter/math
//!   feature policy.
//! - [`export`] *(feature `html-export`)* — pure Mordant HTML export with Lace
//!   palette-derived highlighting/diagram themes, engine switches, CJK
//!   line-break strategies and a literal-safe raw HTML policy.
//! - [`harness`] *(features `outline`, `lint`, `chunker`)* — pure headless
//!   outline, lint/fix and chunker helpers.
//!
//! This crate deliberately has no GPUI or `gpui-kit` dependency. JSON is the
//! bridge to the GPUI `HighlightTheme` type, whose fields are not all
//! constructible from outside `gpui-component`.

pub mod config;
#[cfg(any(feature = "outline", feature = "html-export"))]
mod decode;
pub mod policy;
#[cfg(any(feature = "outline", feature = "chunker"))]
mod source;
pub mod theme;

#[cfg(feature = "html-export")]
pub mod export;
#[cfg(feature = "html-export")]
mod math_render;

#[cfg(any(feature = "outline", feature = "lint", feature = "chunker"))]
pub mod harness;

#[cfg(feature = "mermaid")]
pub mod mermaid;

pub use config::{
    FrontmatterCandidate, FrontmatterScan, MarkdownFeatures, has_closed_frontmatter,
    scan_frontmatter,
};
pub use policy::MediaPolicy;
pub use theme::mapping::{MAPPINGS, RoleMapping};
pub use theme::palette::{
    Color, EditorColors, FontStyle, RoleStyle, StatusColors, SyntaxColors, SyntaxPalette,
    SyntaxRole,
};
pub use theme::report::{ConversionReport, DroppedTokenBackground, InferredRole, WeightCollapse};
pub use theme::zed::{
    Appearance, HighlightTheme, HighlightThemeStyle, ZedJsonError, ZedStatusColors,
    ZedSyntaxColors, ZedThemeStyle,
};

#[cfg(feature = "html-export")]
pub use export::{
    ExportError, ExportErrorKind, HtmlExportOptions, LineBreakStrategy,
    MAX_REGISTERED_EXPORT_THEMES, RawHtmlPolicy, render_html,
};
#[cfg(feature = "chunker")]
pub use harness::{ChunkKind, ChunkerOptions, MarkdownChunk, chunk};
#[cfg(any(feature = "outline", feature = "lint", feature = "chunker"))]
pub use harness::{HarnessError, HarnessErrorKind};
#[cfg(feature = "lint")]
pub use harness::{LintFixResult, LintOptions, LintSeverity, LintViolation, fix_lint, lint};
#[cfg(feature = "outline")]
pub use harness::{OutlineItem, OutlineOptions, outline};

#[cfg(feature = "mermaid")]
pub use mermaid::{
    MAX_MERMAID_SOURCE_BYTES, MermaidError, MermaidErrorKind, MermaidRenderOptions, render_svg,
    render_svg_with_options,
};
