//! GPUI Markdown surface re-exports (Phase 3).
//!
//! Enabled by the root `mordant` feature. `MarkdownView` builds on the patched
//! `gpui-base` `TextView` with `MarkdownBackend::Mordant`; `ChatMarkdown`
//! streams Markdown segments and native chat blocks; code styling, frontmatter
//! and math renderers live in `lace-markdown-gpui`.

pub use lace_markdown_gpui::*;
