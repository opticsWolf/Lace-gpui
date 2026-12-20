//! GPUI Markdown surface re-exports (Phase 3).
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

pub use lace_markdown_gpui::*;
