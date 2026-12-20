//! GPUI Markdown surface re-exports (Phase 3) plus optional pure headless
//! export/harness re-exports.
//!
//! Enabled by the root `mordant` feature. `MarkdownView` builds on the patched
//! `gpui-base` `TextView` with `MarkdownBackend::Mordant`; `ChatMarkdown`
//! streams Markdown segments and native chat blocks; code styling, frontmatter
//! and math renderers live in `lace-markdown-gpui`.
//!
//! Enable `mordant-diagram` for lazy, cached Mermaid SVG cards on closed
//! `mermaid` code fences (Diagram/Source toggle, source copy, error fallback).
//! Mermaid still parses as an ordinary `CodeBlock`, and the diagram renderer
//! runs off the UI thread on GPUI's background executor.
//!
//! Enable `mordant-export` for the pure `lace-markdown` HTML exporter
//! (`render_html`, `HtmlExportOptions`, `RawHtmlPolicy`,
//! `LineBreakStrategy`) and `mordant-harness` for the pure headless outline,
//! lint and chunker helpers. Both are re-exported here and remain optional.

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
