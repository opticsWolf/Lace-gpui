//! GPUI Markdown surface re-exports (feature `mordant`) plus optional pure
//! headless export/harness re-exports.
//!
//! The `markdown` module exists for any of the root `mordant`,
//! `mordant-export` or `mordant-harness` features. The GPUI surface is gated on
//! `mordant`: `MarkdownView` builds on the patched `gpui-base` `TextView` with
//! `MarkdownBackend::Mordant`; `ChatMarkdown` streams Markdown segments and
//! native chat blocks; code styling, frontmatter and math renderers live in
//! `lace-markdown-gpui`.
//!
//! Enable `mordant-diagram` (desktop) for lazy, cached Mermaid SVG cards on
//! closed `mermaid` code fences (Diagram/Source toggle, source copy, error
//! fallback). Mermaid still parses as an ordinary `CodeBlock`, and the diagram
//! renderer runs off the UI thread on GPUI's background executor.
//!
//! `mordant-export` and `mordant-harness` are pure headless features: they
//! depend only on `lace-markdown` and do not require `gpui-kit`, a GPUI
//! backend or `lace-markdown-gpui`. Enable `mordant-export` for the pure HTML
//! exporter (`render_html`, `HtmlExportOptions`, `RawHtmlPolicy`,
//! `LineBreakStrategy`, shared `MediaPolicy`) and `mordant-harness` for the
//! pure headless outline, lint and chunker helpers. When combined with
//! `mordant` (for example `gpui-fast,mordant-export`) both surfaces are
//! available together.

#[cfg(feature = "mordant")]
pub use lace_markdown_gpui::*;

#[cfg(any(feature = "mordant-export", feature = "mordant-harness"))]
pub use lace_markdown::MarkdownFeatures;
#[cfg(feature = "mordant-export")]
pub use lace_markdown::export::{
    ExportError, ExportErrorKind, HtmlExportOptions, LineBreakStrategy, RawHtmlPolicy, render_html,
};
#[cfg(feature = "mordant-harness")]
pub use lace_markdown::harness::{
    ChunkKind, ChunkerOptions, HarnessError, HarnessErrorKind, LintFixResult, LintOptions,
    LintSeverity, LintViolation, MarkdownChunk, OutlineItem, OutlineOptions, chunk, fix_lint, lint,
    outline,
};
