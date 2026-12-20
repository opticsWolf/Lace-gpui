//! `lace-markdown-gpui` — Lace's native GPUI Markdown surface on Mordant.
//!
//! Phase 3 of the Mordant integration: a `TextView`/`TextViewState` builder
//! (`MarkdownView`), shared Lace code styling and code-block actions
//! (`code`), native frontmatter/math extension renderers (`extension`,
//! `math`), and an LLM chat message/segment streaming helper (`chat`).
//!
//! Frontmatter cards expose keyboard-accessible disclosure (show all / show
//! less) and fields/source toggles with group/control accessibility labels;
//! malformed or empty YAML still falls back to literal source.
//!
//! With the opt-in `mordant-diagram` feature, closed `mermaid` code fences
//! are presented by `diagram` as lazily rendered, bounded-cache SVG cards
//! with a Diagram/Source toggle, source copy and inline error fallback.
//! Mermaid fences stay ordinary `CodeBlock`s; no diagram parser extension is
//! registered and rendering never runs synchronously in parse/render. The
//! rendering queue is bounded by `MAX_PENDING_DIAGRAM_RENDERS`, the global LRU
//! stores a combined shared outcome+image payload per key, and per-result SVG
//! and error-message caps are re-exported here alongside the cache limits.
//! Live cards retain their current shared payload outside the LRU until their
//! key changes or their keyed state is dropped; the math renderer's
//! source/MathML/cache limits, per-app scheduler bounds
//! (`MAX_PENDING_MATH_CONVERSIONS`, `MAX_CONCURRENT_MATH_CONVERSIONS`) and
//! `clear_math_cache` are re-exported too. Displayed math nodes retain their
//! own `Arc` model outside the bounded cache while live.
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
    MAX_DIAGRAM_ERROR_BYTES, MAX_DIAGRAM_SVG_BYTES, MAX_PENDING_DIAGRAM_RENDERS,
    clear_diagram_cache, is_closed_fence_source, is_closed_mermaid_block, is_mermaid_language,
    render_mermaid_code_block, syntax_palette_for_theme,
};
pub use extension::{
    FrontmatterCardModel, compact_document_extensions, document_extensions, frontmatter_card_model,
    registry_arc,
};
pub use math::{
    MAX_CONCURRENT_MATH_CONVERSIONS, MAX_MATH_CACHE_BYTES, MAX_MATH_CACHE_ENTRIES,
    MAX_MATH_TEX_BYTES, MAX_MATHML_BYTES, MAX_PENDING_MATH_CONVERSIONS, MathError,
    MathRenderStatus, MathStyle, clear_math_cache, literal_math_fallback, math_element,
    math_render_status, mathml_element, render_mathml_for_tex, validate_mathml,
};
pub use theme::{MarkdownPalette, StatusTone};
pub use view::{MarkdownView, MediaPolicy, markdown_view, palette_for_theme};
