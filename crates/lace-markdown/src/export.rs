//! Headless, GPUI-independent Markdown -> HTML export through published
//! Mordant 0.12 (plan sections 6.2, 7.6, 10.3, 13 and 14).
//!
//! The public API is Lace-owned: callers pass a [`SyntaxPalette`] and
//! [`HtmlExportOptions`], and receive an HTML string or a structured
//! non-panicking [`ExportError`]. No Mordant or Syntect type appears in the
//! public signatures.
//!
//! Policy defaults match the GPUI first iteration: core CommonMark + GFM
//! tables/task lists/strikethrough, footnotes, YAML frontmatter and math are
//! enabled; bare-URL GFM linkify is disabled (and, when enabled, restricted to
//! `http`/`https`/`mailto`); syntax highlighting and Mermaid diagram rendering
//! are enabled. Deferred extensions (emoji, definition lists, fenced divs,
//! link attributes) are never compiled into the export feature.
//!
//! Raw HTML is literal-safe by default ([`RawHtmlPolicy::Escape`]): raw block
//! and inline HTML is escaped into visible text. [`RawHtmlPolicy::AllowUnsafe`]
//! is an explicit trusted-document opt-in that passes `allows_unsafe = true`
//! to Mordant's HTML renderer while keeping its default attribute filters in
//! place. Raw HTML policy and [`MediaPolicy`] are separate axes:
//! `AllowUnsafe` does **not** relax link/image destination policy for parsed
//! Markdown; only [`MediaPolicy::trusted`] permits schemes such as
//! `javascript:`, `data:` or `file:`. Raw HTML emitted under `AllowUnsafe` is
//! itself trusted markup and is not parsed as Markdown links/images.
//!
//! Link and image destinations are filtered by the shared [`MediaPolicy`]
//! (default: `http`/`https`/`mailto`/`#fragment` links and `http`/`https`
//! images). Allowed links delegate to Mordant's normal `<a href>` rendering;
//! disallowed links render only their visible link text (no `<a>` wrapper and
//! no destination). Allowed images render a normal `<img src alt>`; disallowed
//! images render only their visible alt text (no `<img>` element and no
//! network/file read). Autolinks, GFM linkify links and reference-style links
//! are all represented as AST link nodes and filtered identically. The check
//! runs against the destination decoded in a single non-recursive pass
//! (backslash escapes and HTML character references, matching the native GPUI
//! adapter's visible-text decoder), and that same canonical destination is
//! passed to the href/src writer so policy decisions and output cannot
//! diverge through double-decoding. For example `\&amp;` stays `&amp;`
//! rather than becoming an exposed entity.
//!
//! `MediaPolicy::allow_fragments(false)` filters `#fragment` destinations on
//! parsed Markdown links. Generated footnote anchors and backlinks emitted by
//! Mordant's footnote renderer (`#fn:...` / `#fnref:...`) are document-internal
//! markup rather than caller-authored destinations; they are intentionally
//! exempt from fragment filtering so footnote references remain navigable
//! when fragment links are disabled.
//!
//! Frontmatter uses Mordant's `meta` parser with its default renderer
//! behaviour (`MetaParserOptions { table: false }`) only when
//! [`crate::config::scan_frontmatter`] finds a valid closed frontmatter block
//! at byte 0. The frontmatter block is consumed and is not emitted by the HTML
//! renderer. Unclosed, empty or non-YAML leading `---` blocks do not register
//! `meta`, so the document body is preserved as ordinary Markdown (thematic
//! break/setext/heading parsing as appropriate). Closed but syntactically
//! invalid YAML is consumed as frontmatter and may surface Mordant's synthetic
//! YAML error comment (escaped by default); the body after the closing
//! delimiter is preserved. Disable `features.frontmatter` to always parse
//! `---` lines as ordinary Markdown.
//!
//! Mermaid fences become diagrams only when `diagrams` is enabled (the
//! default); this registers Mordant's diagram parser extension for the
//! export parse only and never for the live GPUI parser. Diagram rendering
//! mirrors Mordant's server-mode HTML output (`<div class="mermaid">` with a
//! standalone SVG derived from the Lace palette, falling back to
//! `<pre class="mermaid">` escaped source on failure), using Lace's own
//! contained renderer because published 0.12's `diagram_html_renderer_extension`
//! emits a stray closing `</div>` on node exit. When `diagrams` is disabled,
//! Mermaid fences remain ordinary code blocks.
//!
//! Math (`$...$`, `$$...$$` and ```` ```math ```` / ```` ```latex ```` fences)
//! is rendered by Lace's own renderer in `crate::math_render` using a shared
//! KaTeX context, a bounded FIFO cache and source/output size caps. Export does
//! not call published Mordant 0.12's math HTML renderer extensions because
//! their process-global memoization map is unbounded; parse errors, size-cap
//! rejections and caught panics render HTML-escaped `katex-error` spans. No
//! katex or Mordant type appears in the public API.
//!
//! Syntax highlighting uses a `.tmTheme` generated from
//! [`SyntaxPalette`] -> Syntect `Theme` and registered with
//! `mordant::highlighter::register_custom_theme` under a deterministic
//! content-hash name. Registration is on-demand: it is skipped when
//! `highlighting` is disabled or when the parsed AST contains no `CodeBlock`
//! node (for example, a diagram-only or prose-only document). Successful
//! registrations are cached process-wide in Lace keyed by the normalized
//! theme data, so repeated exports with the same palette neither re-serialize
//! the `.tmTheme` nor call into Mordant's globally write-locked registry
//! again. Lace bounds the number of distinct export palettes registered through
//! this path to [`MAX_REGISTERED_EXPORT_THEMES`]: once the bound is reached,
//! same-palette cache hits still succeed, while a new palette fails
//! deterministically with [`ExportErrorKind::ThemeRegistration`] explaining the
//! limit rather than silently using wrong colors. Content-derived names avoid
//! collisions between Lace themes and a Lace-side collision guard adds a
//! deterministic suffix if two distinct palettes ever hash to the same name.
//!
//! Remaining upstream limitation: published Mordant 0.12's highlighter theme
//! registry has no removal API, so palettes already registered through Lace
//! remain in Mordant's process-global registry for the lifetime of the process.
//! Lace's [`MAX_REGISTERED_EXPORT_THEMES`] bound limits further growth from
//! export calls, but does not reclaim those entries; a truly bounded/removable
//! registry requires an upstream Mordant release.
//!
//! TODO(release): once `mordant::highlighter::register_syntect_theme` (and a
//! removable/bounded theme registry) is published on crates.io, register the
//! Syntect `Theme` directly without the global registry lifetime limitation
//! and drop the `.tmTheme` serialization/registration shim while keeping this
//! public API.
//! TODO(release): once the published Mordant diagram HTML renderer no longer
//! emits the extra closing tag, delegate the server-mode diagram renderer in
//! this module to it.

use std::collections::HashMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{LazyLock, Mutex, MutexGuard};

use mordant::ast::{
    Arena, CodeBlock, HtmlBlock, Image, KindData, Link, LinkKind, NodeRef, RawHtml, WalkStatus,
};
use mordant::renderer::html::{self, RendererExtension as _};
use mordant::renderer::{
    BoxRenderNode, NoRendererOptions, NodeRenderer, NodeRendererRegistry, RenderNode,
    RendererOptions,
};
use mordant::text::BasicReader;
use syntect::highlighting::{
    Color as SyntectColor, FontStyle as SyntectFontStyle, Theme as SyntectTheme,
};

use crate::config::{self, MarkdownFeatures};
use crate::decode::decode_text;
use crate::math_render::render_math_html;
use crate::policy::MediaPolicy;
use crate::theme::palette::SyntaxPalette;
use crate::theme::syntect::palette_to_syntect;

/// Resource bound mirroring `crate::mermaid::MAX_MERMAID_SOURCE_BYTES`: larger
/// Mermaid fences fall back to escaped source in export instead of blocking.
const MAX_EXPORT_MERMAID_SOURCE_BYTES: usize = 128 * 1024;

/// Maximum number of distinct palette-derived themes Lace registers with
/// Mordant's process-global highlighter registry for HTML export.
///
/// Same-palette exports reuse the cached registration even at the cap. A new
/// distinct palette beyond this bound fails with
/// [`ExportErrorKind::ThemeRegistration`]. This limits Lace-initiated growth;
/// registered themes remain in published Mordant 0.12's registry for the
/// process lifetime because it has no removal API.
pub const MAX_REGISTERED_EXPORT_THEMES: usize = 32;

/// How raw HTML (block and inline) is handled during HTML export.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RawHtmlPolicy {
    /// Default: raw HTML is escaped and shown as literal text, and dangerous
    /// URL schemes are omitted by Mordant's renderer.
    #[default]
    Escape,
    /// Explicit trusted-document opt-in: passes `allows_unsafe = true` to
    /// Mordant's HTML renderer, emitting raw HTML and permitting dangerous
    /// URL schemes. Default attribute filters remain active.
    AllowUnsafe,
}

/// Soft line-break strategy for HTML export.
///
/// Native GPUI wrapping does not use this; it is export-only. [`CssText3`]
/// is the default for export so soft-wrapped CJK prose does not gain spurious
/// spaces when rendered by a browser (Mordant itself defaults to `None`).
///
/// [`CssText3`]: Self::CssText3
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineBreakStrategy {
    /// Mordant's default: always render a soft line break as a newline.
    None,
    /// Ignore a soft line break when both neighbours are East Asian wide
    /// characters.
    SimpleEastAsian,
    /// Follow CSS Text Module Level 3 (plus CJK enhancements).
    CssText3,
}

impl Default for LineBreakStrategy {
    fn default() -> Self {
        Self::CssText3
    }
}

/// Options for [`render_html`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HtmlExportOptions {
    /// Raw HTML and dangerous-URL policy. Defaults to literal-safe escaping.
    pub raw_html: RawHtmlPolicy,
    /// Soft line-break strategy for browser-facing HTML. Defaults to
    /// [`LineBreakStrategy::CssText3`].
    pub line_break_strategy: LineBreakStrategy,
    /// Core/GFM/footnote/frontmatter/math parser policy shared with the GPUI
    /// first iteration.
    pub features: MarkdownFeatures,
    /// Syntax-highlight fenced code blocks with the Lace palette-derived
    /// theme. Defaults to `true`.
    pub highlighting: bool,
    /// Render `mermaid` fences as `<div class="mermaid">` SVG diagrams using
    /// the Lace-derived Mermaid theme. Defaults to `true`. When `false`,
    /// Mermaid fences remain ordinary code blocks.
    pub diagrams: bool,
    /// Shared link/image URL policy also used by the native GPUI view.
    /// Defaults to [`MediaPolicy::default`].
    pub media_policy: MediaPolicy,
}

impl Default for HtmlExportOptions {
    fn default() -> Self {
        Self {
            raw_html: RawHtmlPolicy::Escape,
            line_break_strategy: LineBreakStrategy::CssText3,
            features: MarkdownFeatures::default(),
            highlighting: true,
            diagrams: true,
            media_policy: MediaPolicy::default(),
        }
    }
}

impl HtmlExportOptions {
    pub fn with_raw_html(mut self, raw_html: RawHtmlPolicy) -> Self {
        self.raw_html = raw_html;
        self
    }

    pub fn with_line_break_strategy(mut self, strategy: LineBreakStrategy) -> Self {
        self.line_break_strategy = strategy;
        self
    }

    pub fn with_features(mut self, features: MarkdownFeatures) -> Self {
        self.features = features;
        self
    }

    pub fn with_highlighting(mut self, enabled: bool) -> Self {
        self.highlighting = enabled;
        self
    }

    pub fn with_diagrams(mut self, enabled: bool) -> Self {
        self.diagrams = enabled;
        self
    }

    pub fn with_media_policy(mut self, policy: MediaPolicy) -> Self {
        self.media_policy = policy;
        self
    }

    /// Convenience for explicit trusted-document link/image mode.
    pub fn with_trusted_media(mut self, trusted: bool) -> Self {
        self.media_policy = if trusted {
            MediaPolicy::trusted()
        } else {
            MediaPolicy::default()
        };
        self
    }
}

/// The category of an [`ExportError`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExportErrorKind {
    /// The Lace palette-derived theme could not be registered with Mordant's
    /// highlighter.
    ThemeRegistration,
    /// The Markdown parse or HTML render returned a Mordant error.
    Render,
    /// The source exceeded Lace's conservative resource/nesting bound before
    /// reaching Mordant.
    Limit,
    /// A third-party parse/render call panicked; caught defensively.
    Panic,
}

/// A non-panicking HTML export failure with a human-readable message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportError {
    kind: ExportErrorKind,
    message: String,
}

impl ExportError {
    fn new(kind: ExportErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> ExportErrorKind {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExportError {}

/// Render Markdown `source` to HTML using `palette` for code highlighting and
/// Mermaid diagram colours.
///
/// Third-party panics are caught and returned as [`ExportError`] with
/// [`ExportErrorKind::Panic`].
pub fn render_html(
    source: &str,
    palette: &SyntaxPalette,
    options: &HtmlExportOptions,
) -> Result<String, ExportError> {
    match catch_unwind(AssertUnwindSafe(|| {
        render_html_inner(source, palette, options)
    })) {
        Ok(result) => result,
        Err(_) => Err(ExportError::new(
            ExportErrorKind::Panic,
            "HTML export panicked while parsing or rendering Markdown",
        )),
    }
}

fn render_html_inner(
    source: &str,
    palette: &SyntaxPalette,
    options: &HtmlExportOptions,
) -> Result<String, ExportError> {
    if config::exceeds_block_nesting_depth(source) {
        return Err(ExportError::new(
            ExportErrorKind::Limit,
            format!(
                "Markdown source exceeds the maximum supported block nesting depth of {}",
                config::MAX_BLOCK_NESTING_DEPTH
            ),
        ));
    }
    let parser = config::build_parser(&options.features, options.diagrams, source);
    let mut reader = BasicReader::new(source);
    let (arena, document_ref) = parser.parse(&mut reader);

    let needs_highlighting = options.highlighting && arena_has_code_block(&arena, document_ref);
    let syntect_theme = if needs_highlighting || options.diagrams {
        Some(palette_to_syntect(palette))
    } else {
        None
    };
    let theme_name = if needs_highlighting {
        let theme = syntect_theme
            .as_ref()
            .expect("syntect theme is built when highlighting is needed");
        // TODO(release): replace this `.tmTheme` shim with
        // `mordant::highlighter::register_syntect_theme` once it is published.
        Some(ensure_theme_registered(theme)?)
    } else {
        None
    };

    let allows_unsafe = options.raw_html == RawHtmlPolicy::AllowUnsafe;
    let line_break_strategy = match options.line_break_strategy {
        LineBreakStrategy::None => None,
        LineBreakStrategy::SimpleEastAsian => Some(html::LineBreakStrategy::SimpleEastAsian),
        LineBreakStrategy::CssText3 => Some(html::LineBreakStrategy::CssText3),
    };
    let html_options = html::Options {
        allows_unsafe,
        line_break_strategy,
        // Keep Mordant's default attribute filters (Some(AttributeFilters::default()))
        // and all other defaults.
        ..Default::default()
    };

    let escape_raw_html = !allows_unsafe;
    let math_enabled = options.features.math;
    let footnotes_enabled = options.features.footnotes;
    let diagrams_enabled = options.diagrams;
    let highlighting_enabled = options.highlighting;
    let highlight_theme = theme_name;
    let highlighting_code_blocks = highlighting_enabled && highlight_theme.is_some();
    let code_block_renderer = math_enabled || highlighting_code_blocks;
    let diagram_theme = syntect_theme;
    let media_policy = options.media_policy.clone();

    let renderer_extension =
        html::renderer_extension(move |renderer: &mut html::Renderer<'_, String>| {
            // Always enforce the shared link/image destination policy for
            // parsed Markdown links and images, including autolinks, GFM
            // linkify links and reference links (all become Link/Image AST
            // nodes). `RawHtmlPolicy::AllowUnsafe` intentionally does not
            // bypass this unless the caller also selected MediaPolicy::trusted.
            renderer.add_node_renderer(
                PolicyLinkRenderer::new,
                PolicyRendererOptions {
                    policy: media_policy.clone(),
                },
            );
            renderer.add_node_renderer(
                PolicyImageRenderer::new,
                PolicyRendererOptions {
                    policy: media_policy,
                },
            );

            if escape_raw_html {
                renderer.add_node_renderer(EscapedHtmlBlockRenderer::new, NoRendererOptions);
                renderer.add_node_renderer(EscapedRawHtmlRenderer::new, NoRendererOptions);
            }

            if math_enabled {
                // Lace-owned bounded KaTeX renderer (not published Mordant's
                // unbounded process-global math cache extension).
                renderer.add_node_renderer(LaceMathInlineRenderer::new, NoRendererOptions);
            }

            if footnotes_enabled {
                mordant::footnote::footnote_html_renderer_extension(
                    mordant::footnote::FootnoteHtmlRendererOptions::default(),
                )
                .apply(renderer);
            }

            if diagrams_enabled {
                if let Some(theme) = diagram_theme {
                    renderer.add_node_renderer(
                        ExportDiagramRenderer::new,
                        ExportDiagramOptions { theme },
                    );
                }
            }

            if code_block_renderer {
                renderer.add_node_renderer(
                    ExportCodeBlockRenderer::new,
                    ExportCodeBlockOptions {
                        theme: highlight_theme,
                        mode: mordant::highlighter::HighlightingMode::default(),
                        highlighting: highlighting_code_blocks,
                        math: math_enabled,
                    },
                );
            }
        });

    let renderer = html::Renderer::with_extensions(html_options, renderer_extension);
    let mut output = String::new();
    renderer
        .render(&mut output, source, &arena, document_ref)
        .map_err(|error| {
            ExportError::new(
                ExportErrorKind::Render,
                format!("Mordant HTML render failed: {error}"),
            )
        })?;
    Ok(output)
}

fn arena_has_code_block(arena: &Arena, node_ref: NodeRef) -> bool {
    if matches!(arena[node_ref].kind_data(), KindData::CodeBlock(_)) {
        return true;
    }
    let mut child = arena[node_ref].first_child();
    while let Some(child_ref) = child {
        if arena_has_code_block(arena, child_ref) {
            return true;
        }
        child = arena[child_ref].next_sibling();
    }
    false
}

// ---------------------------------------------------------------------------
// Shared MediaPolicy link/image renderers
// ---------------------------------------------------------------------------

struct PolicyRendererOptions {
    policy: MediaPolicy,
}

impl RendererOptions for PolicyRendererOptions {}

fn write_canonical_url<W: mordant::renderer::TextWrite + ?Sized>(
    writer: &mut W,
    html_writer: &html::Writer,
    destination: &str,
) -> mordant::Result<()> {
    let escaped = mordant::util::escape_url(
        destination.as_bytes(),
        &mordant::util::EscapeUrlOptions::for_url(),
    );
    let escaped = String::from_utf8_lossy(&escaped);
    html_writer.raw_write(writer, &escaped)
}

struct PolicyLinkRenderer {
    writer: html::Writer,
    policy: MediaPolicy,
}

impl PolicyLinkRenderer {
    fn new(html_options: html::Options, options: PolicyRendererOptions) -> Self {
        // The shared policy is authoritative for parsed Markdown links, so
        // allowed destinations bypass Mordant's smaller `is_dangerous_url`
        // denylist (for example a caller-allowed `data:` or trusted scheme).
        let mut allowed_options = html_options;
        allowed_options.allows_unsafe = true;
        Self {
            writer: html::Writer::with_options(allowed_options),
            policy: options.policy,
        }
    }
}

impl<W: mordant::renderer::TextWrite> RenderNode<W> for PolicyLinkRenderer {
    fn render_node<'a>(
        &self,
        writer: &mut W,
        source: &'a str,
        arena: &'a Arena,
        node_ref: NodeRef,
        entering: bool,
        _context: &mut mordant::renderer::Context,
    ) -> mordant::Result<WalkStatus> {
        let link = mordant::as_kind_data!(arena, node_ref, Link);
        let destination = decode_text(link.destination_str(source));
        if !self.policy.allows_link(&destination) {
            // Neutralize the anchor: render only the link's visible children
            // as ordinary inline content (no `<a>` element or destination).
            // For links this returns Continue on both enter and exit so the
            // walker renders children; autolink/GFM linkify nodes have a text
            // child which renders as plain escaped text.
            return Ok(WalkStatus::Continue);
        }
        let is_auto = matches!(link.link_kind(), LinkKind::Auto(_));
        if entering {
            self.writer.write_safe_str(writer, "<a href=\"")?;
            write_canonical_url(writer, &self.writer, &destination)?;
            self.writer.write_safe_str(writer, "\"")?;
            if let Some(title) = link.title() {
                self.writer.write_safe_str(writer, " title=\"")?;
                self.writer.write(writer, &title.str(source))?;
                self.writer.write_safe_str(writer, "\"")?;
            }
            self.writer.write_safe_str(writer, ">")?;
            if is_auto {
                if let Some(first_child) = arena[node_ref].first_child()
                    && let KindData::Text(text) = arena[first_child].kind_data()
                {
                    self.writer.raw_write(writer, text.str(source))?;
                    self.writer.write_safe_str(writer, "</a>")?;
                }
                return Ok(WalkStatus::SkipChildren);
            }
        } else if !is_auto {
            self.writer.write_safe_str(writer, "</a>")?;
        }
        Ok(WalkStatus::Continue)
    }
}

impl<'r, W> NodeRenderer<'r, W> for PolicyLinkRenderer
where
    W: mordant::renderer::TextWrite + 'r,
{
    fn register_node_renderer_fn(self, registry: &mut impl NodeRendererRegistry<'r, W>) {
        registry
            .register_node_renderer_fn(std::any::TypeId::of::<Link>(), BoxRenderNode::new(self));
    }
}

struct PolicyImageRenderer {
    writer: html::Writer,
    options: html::Options,
    policy: MediaPolicy,
}

impl PolicyImageRenderer {
    fn new(html_options: html::Options, options: PolicyRendererOptions) -> Self {
        let mut allowed_options = html_options;
        allowed_options.allows_unsafe = true;
        Self {
            writer: html::Writer::with_options(allowed_options.clone()),
            options: allowed_options,
            policy: options.policy,
        }
    }
}

fn write_alt_text<W: mordant::renderer::TextWrite>(
    writer: &mut W,
    html_writer: &html::Writer,
    options: &html::Options,
    source: &str,
    arena: &Arena,
    node_ref: NodeRef,
) -> mordant::Result<()> {
    for child in arena[node_ref].children(arena) {
        if let KindData::Text(text) = arena[child].kind_data() {
            html_writer.write(writer, text.str(source))?;
            if text.has_qualifiers(mordant::ast::TextQualifier::HARD_LINE_BREAK)
                || (text.has_qualifiers(mordant::ast::TextQualifier::SOFT_LINE_BREAK)
                    && options.hard_wraps)
            {
                if options.xhtml {
                    html_writer.write_safe_str(writer, "<br />\n")?;
                } else {
                    html_writer.write_safe_str(writer, "<br>\n")?;
                }
            }
        } else {
            write_alt_text(writer, html_writer, options, source, arena, child)?;
        }
    }
    Ok(())
}

impl<W: mordant::renderer::TextWrite> RenderNode<W> for PolicyImageRenderer {
    fn render_node<'a>(
        &self,
        writer: &mut W,
        source: &'a str,
        arena: &'a Arena,
        node_ref: NodeRef,
        entering: bool,
        _context: &mut mordant::renderer::Context,
    ) -> mordant::Result<WalkStatus> {
        if !entering {
            return Ok(WalkStatus::Continue);
        }
        let image = mordant::as_kind_data!(arena, node_ref, Image);
        let destination = decode_text(image.destination_str(source));
        if !self.policy.allows_image(&destination) {
            // Neutralize the image: render only its visible alt text as
            // inline content (no `<img>` element and no URL).
            return Ok(WalkStatus::Continue);
        }
        self.writer.write_safe_str(writer, "<img src=\"")?;
        write_canonical_url(writer, &self.writer, &destination)?;
        self.writer.write_safe_str(writer, "\" alt=\"")?;
        write_alt_text(writer, &self.writer, &self.options, source, arena, node_ref)?;
        self.writer.write_safe_str(writer, "\"")?;
        if let Some(title) = image.title() {
            self.writer.write_safe_str(writer, " title=\"")?;
            self.writer.write(writer, &title.str(source))?;
            self.writer.write_safe_str(writer, "\"")?;
        }
        if self.options.xhtml {
            writer.write_str(" />")?;
        } else {
            writer.write_str(">")?;
        }
        Ok(WalkStatus::SkipChildren)
    }
}

impl<'r, W> NodeRenderer<'r, W> for PolicyImageRenderer
where
    W: mordant::renderer::TextWrite + 'r,
{
    fn register_node_renderer_fn(self, registry: &mut impl NodeRendererRegistry<'r, W>) {
        registry
            .register_node_renderer_fn(std::any::TypeId::of::<Image>(), BoxRenderNode::new(self));
    }
}

// ---------------------------------------------------------------------------
// Raw HTML escaping renderers
// ---------------------------------------------------------------------------

struct EscapedHtmlBlockRenderer {
    writer: html::Writer,
}

impl EscapedHtmlBlockRenderer {
    fn new(html_options: html::Options) -> Self {
        Self {
            writer: html::Writer::with_options(html_options),
        }
    }
}

impl<W: mordant::renderer::TextWrite> RenderNode<W> for EscapedHtmlBlockRenderer {
    fn render_node<'a>(
        &self,
        writer: &mut W,
        source: &'a str,
        arena: &'a Arena,
        node_ref: mordant::ast::NodeRef,
        entering: bool,
        _context: &mut mordant::renderer::Context,
    ) -> mordant::Result<WalkStatus> {
        if entering {
            let block = mordant::as_kind_data!(arena, node_ref, HtmlBlock);
            for line in block.value().iter(source) {
                self.writer.raw_write(writer, &line)?;
            }
        }
        Ok(WalkStatus::Continue)
    }
}

impl<'r, W> NodeRenderer<'r, W> for EscapedHtmlBlockRenderer
where
    W: mordant::renderer::TextWrite + 'r,
{
    fn register_node_renderer_fn(self, registry: &mut impl NodeRendererRegistry<'r, W>) {
        registry.register_node_renderer_fn(
            std::any::TypeId::of::<HtmlBlock>(),
            BoxRenderNode::new(self),
        );
    }
}

struct EscapedRawHtmlRenderer {
    writer: html::Writer,
}

impl EscapedRawHtmlRenderer {
    fn new(html_options: html::Options) -> Self {
        Self {
            writer: html::Writer::with_options(html_options),
        }
    }
}

impl<W: mordant::renderer::TextWrite> RenderNode<W> for EscapedRawHtmlRenderer {
    fn render_node<'a>(
        &self,
        writer: &mut W,
        source: &'a str,
        arena: &'a Arena,
        node_ref: mordant::ast::NodeRef,
        entering: bool,
        _context: &mut mordant::renderer::Context,
    ) -> mordant::Result<WalkStatus> {
        if entering {
            let raw = mordant::as_kind_data!(arena, node_ref, RawHtml);
            self.writer.raw_write(writer, &raw.str(source))?;
        }
        Ok(WalkStatus::Continue)
    }
}

impl<'r, W> NodeRenderer<'r, W> for EscapedRawHtmlRenderer
where
    W: mordant::renderer::TextWrite + 'r,
{
    fn register_node_renderer_fn(self, registry: &mut impl NodeRendererRegistry<'r, W>) {
        registry
            .register_node_renderer_fn(std::any::TypeId::of::<RawHtml>(), BoxRenderNode::new(self));
    }
}

// ---------------------------------------------------------------------------
// Code-block/math renderers (Lace-owned bounded export engines)
// ---------------------------------------------------------------------------

struct LaceMathInlineRenderer;

impl LaceMathInlineRenderer {
    fn new(_html_options: html::Options) -> Self {
        Self
    }
}

impl<W: mordant::renderer::TextWrite> RenderNode<W> for LaceMathInlineRenderer {
    fn render_node<'a>(
        &self,
        writer: &mut W,
        _source: &'a str,
        arena: &'a Arena,
        node_ref: NodeRef,
        entering: bool,
        _context: &mut mordant::renderer::Context,
    ) -> mordant::Result<WalkStatus> {
        if entering {
            let math = mordant::as_extension_data!(arena, node_ref, mordant::math::MathData);
            let markup = render_math_html(math.latex(), math.display());
            writer.write_str(&markup)?;
        }
        Ok(WalkStatus::Continue)
    }
}

impl<'r, W> NodeRenderer<'r, W> for LaceMathInlineRenderer
where
    W: mordant::renderer::TextWrite + 'r,
{
    fn register_node_renderer_fn(self, registry: &mut impl NodeRendererRegistry<'r, W>) {
        registry.register_node_renderer_fn(
            std::any::TypeId::of::<mordant::math::MathData>(),
            BoxRenderNode::new(self),
        );
    }
}

struct ExportCodeBlockOptions {
    theme: Option<String>,
    mode: mordant::highlighter::HighlightingMode,
    highlighting: bool,
    math: bool,
}

impl RendererOptions for ExportCodeBlockOptions {}

struct ExportCodeBlockRenderer {
    writer: html::Writer,
    options: ExportCodeBlockOptions,
}

impl ExportCodeBlockRenderer {
    fn new(html_options: html::Options, options: ExportCodeBlockOptions) -> Self {
        Self {
            writer: html::Writer::with_options(html_options),
            options,
        }
    }
}

impl<W: mordant::renderer::TextWrite> RenderNode<W> for ExportCodeBlockRenderer {
    fn render_node<'a>(
        &self,
        writer: &mut W,
        source: &'a str,
        arena: &'a Arena,
        node_ref: mordant::ast::NodeRef,
        entering: bool,
        _context: &mut mordant::renderer::Context,
    ) -> mordant::Result<WalkStatus> {
        if !entering {
            return Ok(WalkStatus::Continue);
        }
        let block = mordant::as_kind_data!(arena, node_ref, CodeBlock);
        let mut code = String::new();
        for line in block.value().iter(source) {
            code.push_str(&line);
        }
        let language = block.language_str(source).unwrap_or("");
        let is_math_fence = language == "math" || language == "latex";
        if is_math_fence && self.options.math {
            // Render fenced display math with Lace's own bounded KaTeX path;
            // never call published Mordant's unbounded math cache extension.
            let latex = code.trim_end_matches('\n');
            let markup = render_math_html(latex, true);
            writer.write_str(&markup)?;
        } else if !is_math_fence
            && self.options.highlighting
            && let Some(theme) = &self.options.theme
        {
            let html =
                mordant::highlighter::highlight_code(language, &code, theme, &self.options.mode);
            writer.write_str(&html)?;
        } else {
            // Math disabled (or highlighting disabled): keep fenced math as an
            // ordinary escaped code block and other code plain.
            self.writer.write_safe_str(writer, "<pre><code")?;
            if let Some(language) = block.language_str(source) {
                self.writer.write_safe_str(writer, " class=\"language-")?;
                self.writer.write(writer, language)?;
                self.writer.write_safe_str(writer, "\"")?;
            }
            self.writer.write_safe_str(writer, ">")?;
            for line in block.value().iter(source) {
                self.writer.raw_write(writer, &line)?;
            }
            self.writer.write_safe_str(writer, "</code></pre>\n")?;
        }
        Ok(WalkStatus::Continue)
    }
}

impl<'r, W> NodeRenderer<'r, W> for ExportCodeBlockRenderer
where
    W: mordant::renderer::TextWrite + 'r,
{
    fn register_node_renderer_fn(self, registry: &mut impl NodeRendererRegistry<'r, W>) {
        registry.register_node_renderer_fn(
            std::any::TypeId::of::<CodeBlock>(),
            BoxRenderNode::new(self),
        );
    }
}

// ---------------------------------------------------------------------------
// Mermaid diagram renderer (export-only)
// ---------------------------------------------------------------------------

struct ExportDiagramOptions {
    theme: SyntectTheme,
}

impl RendererOptions for ExportDiagramOptions {}

struct ExportDiagramRenderer {
    writer: html::Writer,
    resolved: mermaid_rs_renderer::theme::Theme,
}

impl ExportDiagramRenderer {
    fn new(html_options: html::Options, options: ExportDiagramOptions) -> Self {
        let resolved = mordant::mermaid_theme::derive_mermaid_theme(&options.theme).rs_theme;
        Self {
            writer: html::Writer::with_options(html_options),
            resolved,
        }
    }
}

impl<W: mordant::renderer::TextWrite> RenderNode<W> for ExportDiagramRenderer {
    fn render_node<'a>(
        &self,
        writer: &mut W,
        source: &'a str,
        arena: &'a Arena,
        node_ref: mordant::ast::NodeRef,
        entering: bool,
        _context: &mut mordant::renderer::Context,
    ) -> mordant::Result<WalkStatus> {
        if !entering {
            return Ok(WalkStatus::Continue);
        }
        let diagram = mordant::as_extension_data!(arena, node_ref, mordant::diagram::Diagram);
        let mut diagram_source = String::new();
        for line in diagram.value().iter(source) {
            diagram_source.push_str(&line);
        }

        let rendered = if diagram_source.len() > MAX_EXPORT_MERMAID_SOURCE_BYTES {
            None
        } else {
            match catch_unwind(AssertUnwindSafe(|| {
                mermaid_rs_renderer::render_with_options(
                    &diagram_source,
                    mermaid_rs_renderer::RenderOptions {
                        theme: self.resolved.clone(),
                        layout: mermaid_rs_renderer::LayoutConfig::default(),
                    },
                )
            })) {
                Ok(Ok(svg)) => Some(svg),
                _ => None,
            }
        };

        match rendered {
            Some(svg) => {
                self.writer
                    .write_html(writer, &format!("<div class=\"mermaid\">{svg}</div>"))?;
            }
            None => {
                // Mirror Mordant's server-mode fallback: keep the source
                // readable and escaped when rendering fails.
                self.writer
                    .write_safe_str(writer, "<pre class=\"mermaid\">\n")?;
                for line in diagram.value().iter(source) {
                    self.writer.raw_write(writer, &line)?;
                }
                self.writer.write_safe_str(writer, "</pre>\n")?;
            }
        }
        Ok(WalkStatus::Continue)
    }
}

impl<'r, W> NodeRenderer<'r, W> for ExportDiagramRenderer
where
    W: mordant::renderer::TextWrite + 'r,
{
    fn register_node_renderer_fn(self, registry: &mut impl NodeRendererRegistry<'r, W>) {
        registry.register_node_renderer_fn(
            std::any::TypeId::of::<mordant::diagram::Diagram>(),
            BoxRenderNode::new(self),
        );
    }
}

// ---------------------------------------------------------------------------
// SyntaxPalette / Syntect Theme -> .tmTheme plist XML
// ---------------------------------------------------------------------------

/// Serialize a Syntect `Theme` to a minimal `.tmTheme` plist XML document
/// accepted by `mordant::highlighter::register_custom_theme` (and
/// `syntect::highlighting::ThemeSet::load_from_reader`).
fn theme_to_tmtheme(theme: &SyntectTheme) -> String {
    let mut out = String::with_capacity(4096 + theme.scopes.len() * 160);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n");
    out.push_str("<plist version=\"1.0\">\n<dict>\n");
    out.push_str("<key>name</key>\n<string>");
    let name = theme
        .name
        .as_deref()
        .filter(|name| !name.is_empty())
        .unwrap_or("Lace Markdown");
    push_xml_escaped(&mut out, name);
    out.push_str("</string>\n");

    out.push_str("<key>settings</key>\n<array>\n");
    out.push_str("<dict>\n<key>settings</key>\n<dict>\n");
    let settings = &theme.settings;
    push_setting_color(&mut out, "foreground", settings.foreground);
    push_setting_color(&mut out, "background", settings.background);
    push_setting_color(&mut out, "caret", settings.caret);
    push_setting_color(&mut out, "lineHighlight", settings.line_highlight);
    push_setting_color(&mut out, "gutter", settings.gutter);
    push_setting_color(&mut out, "gutterForeground", settings.gutter_foreground);
    push_setting_color(&mut out, "selection", settings.selection);
    out.push_str("</dict>\n</dict>\n");

    for item in &theme.scopes {
        out.push_str("<dict>\n<key>scope</key>\n<string>");
        push_xml_escaped(&mut out, &scope_selectors_to_string(&item.scope));
        out.push_str("</string>\n<key>settings</key>\n<dict>\n");
        push_setting_color(&mut out, "foreground", item.style.foreground);
        push_setting_color(&mut out, "background", item.style.background);
        if let Some(font_style) = item.style.font_style {
            let mut flags = Vec::new();
            if font_style.contains(SyntectFontStyle::BOLD) {
                flags.push("bold");
            }
            if font_style.contains(SyntectFontStyle::UNDERLINE) {
                flags.push("underline");
            }
            if font_style.contains(SyntectFontStyle::ITALIC) {
                flags.push("italic");
            }
            if !flags.is_empty() {
                out.push_str("<key>fontStyle</key>\n<string>");
                out.push_str(&flags.join(" "));
                out.push_str("</string>\n");
            }
        }
        out.push_str("</dict>\n</dict>\n");
    }

    out.push_str("</array>\n</dict>\n</plist>\n");
    out
}

fn push_setting_color(out: &mut String, key: &str, color: Option<syntect::highlighting::Color>) {
    let Some(color) = color else {
        return;
    };
    out.push_str("<key>");
    out.push_str(key);
    out.push_str("</key>\n<string>");
    out.push_str(&syntect_color_hex(color));
    out.push_str("</string>\n");
}

fn syntect_color_hex(color: syntect::highlighting::Color) -> String {
    if color.a == 255 {
        format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
    } else {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            color.r, color.g, color.b, color.a
        )
    }
}

fn scope_selectors_to_string(selectors: &syntect::highlighting::ScopeSelectors) -> String {
    selectors
        .selectors
        .iter()
        .map(|selector| {
            let mut text = selector
                .path
                .scopes
                .iter()
                .map(|scope| scope.build_string())
                .collect::<Vec<_>>()
                .join(" ");
            for exclude in &selector.excludes {
                text.push_str(" - ");
                text.push_str(
                    &exclude
                        .scopes
                        .iter()
                        .map(|scope| scope.build_string())
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
            text
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn push_xml_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
}

/// Deterministic FNV-1a 64-bit hash used to derive a stable theme name from
/// serialized theme content.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn theme_name_for_tmtheme(tmtheme: &str) -> String {
    format!("lace-markdown-{:016x}", fnv1a_64(tmtheme.as_bytes()))
}

// ---------------------------------------------------------------------------
// Process-wide theme registration cache
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ThemeCache {
    /// Normalized theme signature -> registered Mordant theme name.
    entries: HashMap<Vec<u8>, String>,
    /// Registered name -> signature that owns it (collision guard).
    names: HashMap<String, Vec<u8>>,
}

impl ThemeCache {
    /// Ensure `theme` is registered with the injected registrar, capping the
    /// number of distinct registered palettes at `max_entries`.
    fn ensure<F>(
        &mut self,
        theme: &SyntectTheme,
        max_entries: usize,
        register: F,
    ) -> Result<String, ExportError>
    where
        F: FnOnce(&str, &str) -> Result<(), String>,
    {
        let signature = theme_signature(theme);
        if let Some(name) = self.entries.get(&signature) {
            return Ok(name.clone());
        }
        if self.entries.len() >= max_entries {
            return Err(ExportError::new(
                ExportErrorKind::ThemeRegistration,
                format!(
                    "Lace Markdown export theme registration limit reached: at most {max_entries} distinct palette themes may be registered per process; \
                     reuse a previously exported palette or restart the process to register new palettes"
                ),
            ));
        }

        // TODO(release): replace this `.tmTheme` shim with
        // `mordant::highlighter::register_syntect_theme` once it is published.
        // TODO(release): upstream 0.12 has no theme removal API, so already
        // registered entries remain in Mordant's process-global registry for
        // the process lifetime; this cap only bounds further Lace growth.
        let tmtheme = theme_to_tmtheme(theme);
        let base_name = theme_name_for_tmtheme(&tmtheme);
        let mut name = base_name.clone();
        let mut suffix = 2u32;
        let existing_names = mordant::highlighter::list_themes();
        while self
            .names
            .get(&name)
            .is_some_and(|existing| existing != &signature)
            || (!self.names.contains_key(&name)
                && existing_names.iter().any(|existing| existing == &name))
        {
            name = format!("{base_name}-{suffix}");
            suffix += 1;
        }
        register(&name, &tmtheme).map_err(|message| {
            ExportError::new(
                ExportErrorKind::ThemeRegistration,
                format!("could not register Lace Markdown theme `{name}`: {message}"),
            )
        })?;
        self.entries.insert(signature.clone(), name.clone());
        self.names.insert(name.clone(), signature);
        Ok(name)
    }
}

static THEME_CACHE: LazyLock<Mutex<ThemeCache>> =
    LazyLock::new(|| Mutex::new(ThemeCache::default()));

fn lock_theme_cache() -> MutexGuard<'static, ThemeCache> {
    THEME_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn push_u32(signature: &mut Vec<u8>, value: u32) {
    signature.extend_from_slice(&value.to_le_bytes());
}

fn push_color(signature: &mut Vec<u8>, color: Option<SyntectColor>) {
    match color {
        Some(color) => {
            signature.push(1);
            signature.extend_from_slice(&[color.r, color.g, color.b, color.a]);
        }
        None => signature.push(0),
    }
}

fn push_len_prefixed(signature: &mut Vec<u8>, bytes: &[u8]) {
    push_u32(signature, bytes.len() as u32);
    signature.extend_from_slice(bytes);
}

/// Canonical binary signature of every Syntect theme field that affects the
/// generated `.tmTheme`: effective name, editor/settings colors, scope
/// selectors and per-scope style colors/font flags. Two themes with equal
/// signatures would serialize to identical `.tmTheme` content.
fn theme_signature(theme: &SyntectTheme) -> Vec<u8> {
    let mut signature = Vec::with_capacity(256 + theme.scopes.len() * 96);
    let name = theme
        .name
        .as_deref()
        .filter(|name| !name.is_empty())
        .unwrap_or("Lace Markdown");
    push_len_prefixed(&mut signature, name.as_bytes());

    let settings = &theme.settings;
    push_color(&mut signature, settings.foreground);
    push_color(&mut signature, settings.background);
    push_color(&mut signature, settings.caret);
    push_color(&mut signature, settings.line_highlight);
    push_color(&mut signature, settings.gutter);
    push_color(&mut signature, settings.gutter_foreground);
    push_color(&mut signature, settings.selection);

    push_u32(&mut signature, theme.scopes.len() as u32);
    for item in &theme.scopes {
        let selector = scope_selectors_to_string(&item.scope);
        push_len_prefixed(&mut signature, selector.as_bytes());
        push_color(&mut signature, item.style.foreground);
        push_color(&mut signature, item.style.background);
        let font_style = item.style.font_style.unwrap_or_default();
        signature.push(u8::from(font_style.contains(SyntectFontStyle::BOLD)));
        signature.push(u8::from(font_style.contains(SyntectFontStyle::UNDERLINE)));
        signature.push(u8::from(font_style.contains(SyntectFontStyle::ITALIC)));
    }
    signature
}

/// Ensure `theme` is registered in Mordant's process-global theme registry,
/// returning the content-derived theme name.
///
/// Repeated calls for the same normalized theme data hit the Lace cache and
/// do not serialize the `.tmTheme` or acquire Mordant's global write lock.
/// Failed registrations are not cached, so a later export can retry.
fn ensure_theme_registered(theme: &SyntectTheme) -> Result<String, ExportError> {
    ensure_theme_registered_with(theme, |name, tmtheme| {
        mordant::highlighter::register_custom_theme(name, tmtheme)
    })
}

fn ensure_theme_registered_with<F>(theme: &SyntectTheme, register: F) -> Result<String, ExportError>
where
    F: FnOnce(&str, &str) -> Result<(), String>,
{
    let mut cache = lock_theme_cache();
    cache.ensure(theme, MAX_REGISTERED_EXPORT_THEMES, register)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::palette::{Color, RoleStyle};

    fn sample_palette() -> SyntaxPalette {
        let mut palette = SyntaxPalette::default();
        palette.editor.background = Color::rgb(0x10, 0x14, 0x1c);
        palette.editor.foreground = Color::rgb(0xd0, 0xd6, 0xe0);
        palette.editor.active_line = Color::rgb(0x1a, 0x20, 0x28);
        palette.editor.line_number = Color::rgb(0x60, 0x6a, 0x78);
        palette.editor.gutter = Color::rgb(0x0c, 0x10, 0x14);
        palette.editor.selection = Some(Color::rgb(0x30, 0x50, 0x70));
        palette.syntax.keyword = RoleStyle::new(Color::rgb(0xaa, 0x00, 0xbb)).with_font_weight(700);
        palette.syntax.string = RoleStyle::new(Color::rgb(0x11, 0xcc, 0x22))
            .with_font_style(crate::theme::palette::FontStyle::Italic);
        palette.syntax.comment = RoleStyle::new(Color::rgb(0x66, 0x66, 0x66));
        palette
    }

    #[test]
    fn tmtheme_round_trips_through_syntect_plist_loader() {
        let theme = palette_to_syntect(&sample_palette());
        let xml = theme_to_tmtheme(&theme);
        let mut cursor = std::io::Cursor::new(xml.as_bytes());
        let parsed = syntect::highlighting::ThemeSet::load_from_reader(&mut cursor)
            .expect("generated tmTheme must parse as plist XML");
        assert_eq!(parsed.scopes.len(), theme.scopes.len());
        assert_eq!(parsed.settings.background, theme.settings.background);
        assert_eq!(parsed.settings.foreground, theme.settings.foreground);
        assert_eq!(parsed.settings.selection, theme.settings.selection);
        // Spot-check a representative scope + font style survives.
        let keyword_rule = theme
            .scopes
            .iter()
            .find(|item| {
                scope_selectors_to_string(&item.scope)
                    .split_whitespace()
                    .any(|scope| scope.starts_with("keyword"))
            })
            .expect("palette emits keyword rules");
        let parsed_rule = parsed
            .scopes
            .iter()
            .find(|item| {
                scope_selectors_to_string(&item.scope)
                    == scope_selectors_to_string(&keyword_rule.scope)
            })
            .expect("keyword scope round-trips");
        assert_eq!(parsed_rule.style.foreground, keyword_rule.style.foreground);
        assert_eq!(parsed_rule.style.font_style, keyword_rule.style.font_style);
    }

    #[test]
    fn theme_name_is_deterministic_and_content_derived() {
        let a = palette_to_syntect(&sample_palette());
        let mut other = sample_palette();
        other.syntax.keyword = RoleStyle::new(Color::rgb(0x01, 0x02, 0x03));
        let b = palette_to_syntect(&other);
        let xml_a = theme_to_tmtheme(&a);
        let xml_b = theme_to_tmtheme(&b);
        assert_eq!(
            theme_name_for_tmtheme(&xml_a),
            theme_name_for_tmtheme(&theme_to_tmtheme(&a))
        );
        assert_ne!(
            theme_name_for_tmtheme(&xml_a),
            theme_name_for_tmtheme(&xml_b)
        );
    }

    #[test]
    fn tmtheme_escapes_selector_xml() {
        let mut theme = palette_to_syntect(&sample_palette());
        theme.name = Some("A & B".to_string());
        theme.scopes.push(syntect::highlighting::ThemeItem {
            scope: "source.a&b".parse().expect("scope parses"),
            style: Default::default(),
        });
        let xml = theme_to_tmtheme(&theme);
        assert!(xml.contains("A &amp; B"));
        assert!(xml.contains("source.a&amp;b"));
    }

    fn cache_contains(theme: &SyntectTheme) -> bool {
        lock_theme_cache()
            .entries
            .contains_key(&theme_signature(theme))
    }

    #[test]
    fn theme_registration_is_cached_and_failures_are_not_cached() {
        let mut palette = sample_palette();
        palette.editor.background = Color::rgb(0xde, 0xad, 0x01);
        let theme = palette_to_syntect(&palette);
        let before = cache_contains(&theme);

        let error = ensure_theme_registered_with(&theme, |_, _| Err("boom".to_string()))
            .expect_err("injected registration failure surfaces");
        assert_eq!(error.kind(), ExportErrorKind::ThemeRegistration);
        assert!(error.message().contains("boom"));
        assert_eq!(cache_contains(&theme), before);

        let calls = std::sync::atomic::AtomicUsize::new(0);
        let name = ensure_theme_registered_with(&theme, |name, tmtheme| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            mordant::highlighter::register_custom_theme(name, tmtheme)
        })
        .expect("registration succeeds");
        let again = ensure_theme_registered_with(&theme, |name, tmtheme| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            mordant::highlighter::register_custom_theme(name, tmtheme)
        })
        .expect("cached registration succeeds");
        assert_eq!(name, again);
        assert!(name.starts_with("lace-markdown-"));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(cache_contains(&theme));
    }

    #[test]
    fn theme_is_only_converted_and_registered_on_demand() {
        let mut palette = sample_palette();
        palette.editor.background = Color::rgb(0xde, 0xad, 0x02);
        let theme = palette_to_syntect(&palette);
        assert!(!cache_contains(&theme));

        // Highlighting disabled with a code block: no registration.
        let code = "```rust\nfn main() {}\n```\n";
        let plain = render_html(
            code,
            &palette,
            &HtmlExportOptions::default().with_highlighting(false),
        )
        .expect("plain export succeeds");
        assert!(!plain.contains("background-color:"));
        assert!(!cache_contains(&theme));

        // Highlighting enabled but no code block: no registration.
        let prose = "# Heading\n\nparagraph\n";
        let html = render_html(prose, &palette, &HtmlExportOptions::default())
            .expect("prose export succeeds");
        assert!(html.contains("<h1>Heading</h1>"));
        assert!(!cache_contains(&theme));

        // Highlighting enabled and a code block exists: registered once.
        let highlighted =
            render_html(code, &palette, &HtmlExportOptions::default()).expect("highlighted");
        assert!(highlighted.contains("background-color:"));
        assert!(cache_contains(&theme));
    }

    #[test]
    fn concurrent_exports_with_shared_and_distinct_palettes_do_not_panic() {
        let mut palette_a = sample_palette();
        palette_a.editor.background = Color::rgb(0xde, 0xad, 0x03);
        let mut palette_b = sample_palette();
        palette_b.editor.background = Color::rgb(0xde, 0xad, 0x04);
        let source = "```rust\nfn main() {\n    let x = 1;\n}\n```\n";
        let handles: Vec<_> = (0..8)
            .map(|index| {
                let palette = if index % 2 == 0 {
                    palette_a.clone()
                } else {
                    palette_b.clone()
                };
                std::thread::spawn(move || {
                    render_html(source, &palette, &HtmlExportOptions::default())
                        .expect("concurrent export succeeds")
                })
            })
            .collect();
        let outputs: Vec<String> = handles
            .into_iter()
            .map(|handle| handle.join().expect("export thread should not panic"))
            .collect();
        for (index, output) in outputs.iter().enumerate() {
            assert!(output.contains("background-color:"), "{output}");
            let expected = &outputs[index % 2];
            assert_eq!(output, expected, "per-palette output must be stable");
        }
        let even = outputs[0].to_ascii_lowercase();
        let odd = outputs[1].to_ascii_lowercase();
        // Distinct palettes must produce distinct output colors.
        assert_ne!(even, odd);
    }

    fn theme_with_background(r: u8, g: u8, b: u8) -> SyntectTheme {
        let mut palette = sample_palette();
        palette.editor.background = Color::rgb(r, g, b);
        palette_to_syntect(&palette)
    }

    #[test]
    fn theme_registration_cap_rejects_new_palettes_but_keeps_cache_hits() {
        let mut cache = ThemeCache::default();
        let theme_a = theme_with_background(0x11, 0x22, 0x33);
        let theme_b = theme_with_background(0x44, 0x55, 0x66);
        let name_a = cache
            .ensure(&theme_a, 1, |_, _| Ok::<(), String>(()))
            .expect("first palette registers under cap");

        let error = cache
            .ensure(&theme_b, 1, |_, _| {
                unreachable!("register must not run at cap")
            })
            .expect_err("new palette beyond cap is rejected");
        assert_eq!(error.kind(), ExportErrorKind::ThemeRegistration);
        assert!(error.message().contains("at most 1"), "{}", error.message());
        assert!(
            error.message().contains("limit reached"),
            "{}",
            error.message()
        );
        assert_eq!(cache.entries.len(), 1);
        assert!(!cache.entries.contains_key(&theme_signature(&theme_b)));

        let cached = cache
            .ensure(&theme_a, 1, |_, _| {
                unreachable!("cache hit must not re-register")
            })
            .expect("same palette still hits cache at cap");
        assert_eq!(cached, name_a);
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn concurrent_theme_registration_respects_cap() {
        let cache = std::sync::Arc::new(Mutex::new(ThemeCache::default()));
        let successes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let failures = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let handles: Vec<_> = (0..8u8)
            .map(|index| {
                let cache = std::sync::Arc::clone(&cache);
                let successes = std::sync::Arc::clone(&successes);
                let failures = std::sync::Arc::clone(&failures);
                let theme = theme_with_background(0xe0, index, 0x5a);
                std::thread::spawn(move || {
                    let result = cache
                        .lock()
                        .expect("cache mutex")
                        .ensure(&theme, 4, |_, _| Ok::<(), String>(()));
                    match result {
                        Ok(_) => {
                            successes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        }
                        Err(error) => {
                            assert_eq!(error.kind(), ExportErrorKind::ThemeRegistration);
                            failures.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        }
                    }
                })
            })
            .collect();
        for handle in handles {
            handle
                .join()
                .expect("theme registration thread should not panic");
        }
        assert_eq!(successes.load(std::sync::atomic::Ordering::SeqCst), 4);
        assert_eq!(failures.load(std::sync::atomic::Ordering::SeqCst), 4);
        assert_eq!(cache.lock().expect("cache mutex").entries.len(), 4);
    }
}
