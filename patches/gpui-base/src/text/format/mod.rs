pub(super) mod html;
mod html5minify;
pub(super) mod markdown;
#[cfg(feature = "mordant")]
pub(super) mod mordant;

use gpui::SharedString;

use crate::text::{document::ParsedDocument, node::NodeContext};

/// Which parser converts Markdown source into GPUI's document model.
///
/// The default is GPUI's existing `markdown-rs` (`Native`) backend, unchanged.
/// [`Self::Mordant`] parses through Mordant and is opt-in. It requires the
/// `mordant` Cargo feature on `gpui-base`; without that feature the selection
/// degrades to a plain-text document instead of failing to build.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MarkdownBackend {
    /// Existing `markdown-rs` parser (the default).
    #[default]
    Native,
    /// Mordant parser adapter. Requires the `mordant` Cargo feature to parse;
    /// otherwise the source is shown as literal plain text.
    Mordant,
}

/// Configuration for the Mordant Markdown backend.
///
/// Defaults are the first-iteration feature set: CommonMark core, GFM tables,
/// task lists and strikethrough, footnotes, YAML frontmatter and math. Raw HTML
/// and GFM bare-URL linkification are off by default because document text is
/// treated as untrusted model output; links written as Markdown (`[text](url)`
/// or `<https://...>`) still work.
///
/// Deferred extensions are represented as fields so adding them later does not
/// change the struct shape. They currently have no effect because the adapter
/// does not compile Mordant's `emoji`, `definition-list`, `fenced-div` or
/// `link-attributes` features. The `mordant` Cargo dependency deliberately
/// enables only `std`, `html-entities`, `meta`, `footnotes` and `math`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MordantOptions {
    /// GFM tables, task list items, strikethrough and (when [`Self::linkify`]
    /// is set) bare-URL autolinking.
    pub gfm: bool,
    /// YAML frontmatter (`---` fenced block at the very start of the source),
    /// exposed as an opaque `frontmatter` extension block.
    pub frontmatter: bool,
    /// Footnotes (`[^label]` references and `[^label]:` definitions).
    pub footnotes: bool,
    /// Inline `$...$` and display `$$...$$` math, exposed as opaque
    /// `math.inline` / `math.block` extension nodes. Currency prose such as
    /// `$5 and $10` stays ordinary text under Mordant's space guards; an
    /// adjacent form such as `$5 and$10` is still inline math (`$5 and$`)
    /// under Mordant's default delimiters, so disable this option or pre-escape
    /// `$` if a stricter currency policy is required.
    pub math: bool,
    /// Reserved raw-HTML policy. `false` (the default) renders raw HTML source
    /// as literal text. When `true`, raw HTML is exposed as opaque
    /// `html.block` / `html.inline` extension nodes whose default fallback is
    /// still the literal source; no HTML is executed or interpreted.
    pub raw_html: bool,
    /// Deferred; no effect until Mordant's `emoji` feature is enabled.
    pub emoji: bool,
    /// Deferred; no effect until Mordant's `definition-list` feature is enabled.
    pub definition_lists: bool,
    /// Deferred; no effect until Mordant's `fenced-div` feature is enabled.
    pub fenced_divs: bool,
    /// Deferred; drives Mordant's `attributes` parser option. Attribute
    /// parsing is only useful when Mordant's `link-attributes` feature is
    /// enabled, which this adapter does not compile.
    pub link_attributes: bool,
    /// Drives Mordant's `auto_heading_ids` parser option.
    pub auto_heading_ids: bool,
    /// GFM bare-URL/`www.`/email autolinking policy. Disabled by default so
    /// plain URL text from untrusted output is not turned into active links;
    /// explicit Markdown links and `<autolinks>` are unaffected.
    pub linkify: bool,
}

impl Default for MordantOptions {
    fn default() -> Self {
        Self {
            gfm: true,
            frontmatter: true,
            footnotes: true,
            math: true,
            raw_html: false,
            emoji: false,
            definition_lists: false,
            fenced_divs: false,
            link_attributes: false,
            auto_heading_ids: false,
            linkify: false,
        }
    }
}

impl MordantOptions {
    /// Options for core CommonMark only (no GFM, footnotes, frontmatter or math).
    pub fn core_only() -> Self {
        Self {
            gfm: false,
            frontmatter: false,
            footnotes: false,
            math: false,
            ..Self::default()
        }
    }

    pub fn with_gfm(mut self, enabled: bool) -> Self {
        self.gfm = enabled;
        self
    }

    pub fn with_frontmatter(mut self, enabled: bool) -> Self {
        self.frontmatter = enabled;
        self
    }

    pub fn with_footnotes(mut self, enabled: bool) -> Self {
        self.footnotes = enabled;
        self
    }

    pub fn with_math(mut self, enabled: bool) -> Self {
        self.math = enabled;
        self
    }

    pub fn with_raw_html(mut self, enabled: bool) -> Self {
        self.raw_html = enabled;
        self
    }

    pub fn with_linkify(mut self, enabled: bool) -> Self {
        self.linkify = enabled;
        self
    }
}

/// Parse Markdown with the selected backend.
pub(crate) fn parse_markdown(
    source: &str,
    backend: &MarkdownBackend,
    mordant_options: &MordantOptions,
    cx: &mut NodeContext,
) -> Result<ParsedDocument, SharedString> {
    match backend {
        MarkdownBackend::Native => markdown::parse(source, cx),
        MarkdownBackend::Mordant => {
            #[cfg(feature = "mordant")]
            {
                mordant::parse(source, mordant_options, cx)
            }
            #[cfg(not(feature = "mordant"))]
            {
                let _ = mordant_options;
                tracing::warn!(
                    "gpui-base built without the `mordant` feature; showing Markdown as plain text"
                );
                Ok(markdown::plain_text_document(source, cx))
            }
        }
    }
}
