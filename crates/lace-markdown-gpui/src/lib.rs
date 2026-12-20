//! `lace-markdown-gpui` — Lace's native GPUI Markdown surface on Mordant.
//!
//! Phase 3 of the Mordant integration: a `TextView`/`TextViewState` builder
//! (`MarkdownView`), shared Lace code styling and code-block actions
//! (`code`), native frontmatter/math extension renderers (`extension`,
//! `math`), and an LLM chat message/segment streaming helper (`chat`).
//!
//! With the opt-in `mordant-diagram` feature, closed `mermaid` code fences
//! are presented by `diagram` as lazily rendered, bounded-cache SVG cards
//! with a Diagram/Source toggle, source copy and inline error fallback.
//! Mermaid fences stay ordinary `CodeBlock`s; no diagram parser extension is
//! registered and rendering never runs synchronously in parse/render.
//!
//! The crate never replaces GPUI's selection, copy, hit-testing or streaming
//! append machinery and never calls Mordant's HTML renderer or highlighter on
//! the live path. Syntax highlighting follows GPUI's installed
//! `Theme.highlight_theme` (Tree-sitter preferred, Syntect fallback).
//!
//! ```no_run
//! use gpui_kit::{div, prelude::*};
//! use lace_markdown_gpui::MarkdownView;
//!
//! fn view() -> impl gpui_kit::IntoElement {
//!     div().child(MarkdownView::new("doc", "# Hello\n\nNative **GPUI** Markdown."))
//! }
//! ```

pub mod chat;
pub mod code;
#[cfg(feature = "mordant-diagram")]
pub mod diagram;
pub mod extension;
pub mod math;
pub mod theme;
pub mod view;

pub use chat::{ChatMarkdown, ChatMessage, ChatSegment, NativeSegment};
pub use code::{
    code_block_copy_text, default_code_block_actions, render_code_block_actions,
    style_for_theme as code_style_for_theme,
};
#[cfg(feature = "mordant-diagram")]
pub use diagram::{
    DIAGRAM_CACHE_SCHEMA_VERSION, DiagramCache, DiagramCacheKey, DiagramOutcome,
    MAX_CONCURRENT_DIAGRAM_RENDERS, MAX_DIAGRAM_CACHE_BYTES, MAX_DIAGRAM_CACHE_ENTRIES,
    clear_diagram_cache, is_closed_fence_source, is_closed_mermaid_block, is_mermaid_language,
    render_mermaid_code_block, syntax_palette_for_theme,
};
pub use extension::{
    FrontmatterCardModel, compact_document_extensions, document_extensions, frontmatter_card_model,
    registry_arc,
};
pub use math::{
    MathError, MathRenderStatus, MathStyle, literal_math_fallback, math_element,
    math_render_status, mathml_element, render_mathml_for_tex, validate_mathml,
};
pub use theme::{MarkdownPalette, StatusTone};
pub use view::{MarkdownView, MediaPolicy, markdown_view, palette_for_theme};
