//! `MarkdownView`: the native GPUI Markdown surface on the Mordant backend.
//!
//! `MarkdownView` is a `RenderOnce` builder around `TextView`/`TextViewState`.
//! It:
//! - constructs state with `MarkdownBackend::Mordant` and `MordantOptions`
//!   defaults (core + GFM + footnotes + frontmatter + math; raw HTML literal
//!   and GFM bare-URL linkification disabled);
//! - applies the shared Lace `TextViewStyle` from [`crate::code`];
//! - registers native frontmatter and math renderers from [`crate::extension`];
//! - applies safe default link/image policies from [`MediaPolicy`] through
//!   GPUI's existing `TextView::link` / `TextView::image_source` hooks;
//! - keeps selection, copy, source mapping, hit-testing and streaming append in
//!   `TextView`/`TextViewState` (none of that is reimplemented here).
//!
//! Syntax highlighting is left to GPUI's installed highlighter
//! (`Theme.highlight_theme`, Tree-sitter or Syntect); pass
//! [`MarkdownView::code_block_highlighter`] only to override it.

use std::ops::Range;
use std::sync::Arc;

use gpui_base::text::{
    CodeBlock, DocumentExtensionRegistry, Link, MarkdownBackend, MordantOptions, SelectionFormat,
    TaskToggleEvent, TextView, TextViewMotion, TextViewSelection, TextViewState, TextViewStyle,
};
use gpui_kit::component::theme::{ActiveTheme as _, Theme};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, ElementId, HighlightStyle, ImageSource,
    IntoElement, RenderOnce, SharedString, SharedUri, StyleRefinement, Window,
};

use crate::code;
#[cfg(feature = "mordant-diagram")]
use crate::diagram;
use crate::extension;
use crate::theme::MarkdownPalette;

type LinkOverrideFn = Arc<dyn Fn(&Link, &App) -> Option<Link> + Send + Sync>;
type ImageOverrideFn = Arc<dyn Fn(&SharedUri) -> ImageSource + Send + Sync>;
type CodeActionsOverrideFn =
    Arc<dyn Fn(&CodeBlock, &mut Window, &mut App) -> AnyElement + Send + Sync>;
type CodeHighlighterOverrideFn =
    Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync>;
type LinkClickOverrideFn =
    Arc<dyn Fn(&SharedString, &ClickEvent, &mut Window, &mut App) + Send + Sync>;
type TaskToggleOverrideFn = Arc<dyn Fn(&TaskToggleEvent, &mut Window, &mut App) + Send + Sync>;
type SelectionChangeOverrideFn =
    Arc<dyn for<'a> Fn(Option<&'a TextViewSelection>, &mut Window, &mut App) + 'static>;

/// URL/image scheme policy for untrusted Markdown (such as LLM output).
///
/// The default allows `http`, `https` and `mailto` links plus internal
/// `#fragment` links, and `http`/`https` images. `javascript:`, `data:`,
/// `file:`, other schemes and unbounded relative file paths are rejected;
/// rejected links render as plain text and rejected images load nothing.
///
/// [`MediaPolicy::trusted`] disables both filters for an explicit
/// trusted-document mode. It still never enables HTML execution; raw HTML is
/// controlled separately by [`MordantOptions::raw_html`] and remains literal
/// text even when enabled by the current Mordant adapter.
#[derive(Clone, Debug)]
pub struct MediaPolicy {
    trusted: bool,
    link_schemes: Vec<String>,
    allow_fragments: bool,
    allow_relative_links: bool,
    image_schemes: Vec<String>,
    allow_relative_images: bool,
}

impl Default for MediaPolicy {
    fn default() -> Self {
        Self {
            trusted: false,
            link_schemes: vec!["http".into(), "https".into(), "mailto".into()],
            allow_fragments: true,
            allow_relative_links: false,
            image_schemes: vec!["http".into(), "https".into()],
            allow_relative_images: false,
        }
    }
}

impl MediaPolicy {
    /// Explicit trusted-document mode: no link/image filtering.
    pub fn trusted() -> Self {
        Self {
            trusted: true,
            ..Self::default()
        }
    }

    pub fn is_trusted(&self) -> bool {
        self.trusted
    }

    /// Add an allowed link scheme (lowercase, without `:`).
    pub fn allow_link_scheme(mut self, scheme: impl AsRef<str>) -> Self {
        let scheme = scheme
            .as_ref()
            .trim()
            .trim_end_matches(':')
            .to_ascii_lowercase();
        if !scheme.is_empty() && !self.link_schemes.contains(&scheme) {
            self.link_schemes.push(scheme);
        }
        self
    }

    pub fn allow_fragments(mut self, allow: bool) -> Self {
        self.allow_fragments = allow;
        self
    }

    pub fn allow_relative_links(mut self, allow: bool) -> Self {
        self.allow_relative_links = allow;
        self
    }

    /// Add an allowed image URI scheme (lowercase, without `:`).
    pub fn allow_image_scheme(mut self, scheme: impl AsRef<str>) -> Self {
        let scheme = scheme
            .as_ref()
            .trim()
            .trim_end_matches(':')
            .to_ascii_lowercase();
        if !scheme.is_empty() && !self.image_schemes.contains(&scheme) {
            self.image_schemes.push(scheme);
        }
        self
    }

    pub fn allow_relative_images(mut self, allow: bool) -> Self {
        self.allow_relative_images = allow;
        self
    }

    /// Whether a link URL may be drawn/clicked under this policy.
    pub fn allows_link(&self, url: &str) -> bool {
        self.allows(
            url,
            &self.link_schemes,
            self.allow_fragments,
            self.allow_relative_links,
        )
    }

    /// Whether an image URI may be loaded under this policy.
    pub fn allows_image(&self, url: &str) -> bool {
        self.allows(url, &self.image_schemes, false, self.allow_relative_images)
    }

    fn allows(
        &self,
        url: &str,
        schemes: &[String],
        allow_fragments: bool,
        allow_relative: bool,
    ) -> bool {
        if self.trusted {
            return true;
        }
        let url = url.trim();
        if url.is_empty() || url.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
            return false;
        }
        if url.starts_with('#') {
            return allow_fragments;
        }

        // Only a colon before any path/query/fragment delimiter introduces a
        // scheme; otherwise the value is a relative reference.
        let delimiter = url.find([':', '/', '?', '#']);
        match delimiter {
            Some(index) if url.as_bytes().get(index) == Some(&b':') => {
                let scheme = &url[..index];
                if scheme.is_empty()
                    || !scheme
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
                {
                    return false;
                }
                let scheme = scheme.to_ascii_lowercase();
                schemes.iter().any(|allowed| allowed == &scheme)
            }
            _ => allow_relative,
        }
    }

    fn image_source(&self, uri: &SharedUri) -> ImageSource {
        let url = uri.to_string();
        if self.allows_image(&url) {
            uri.clone().into()
        } else {
            // `Custom` returning `None` never touches the network or disk and
            // renders no image for the blocked URI.
            ImageSource::Custom(Arc::new(|_, _| None))
        }
    }
}

/// Native Markdown view builder backed by Mordant.
#[derive(Clone, IntoElement)]
pub struct MarkdownView {
    id: ElementId,
    source: SharedString,
    backend: MarkdownBackend,
    options: MordantOptions,
    style: Option<TextViewStyle>,
    document_extensions: Option<Arc<DocumentExtensionRegistry>>,
    compact_frontmatter: bool,
    selectable: bool,
    selection_format: SelectionFormat,
    scrollable: bool,
    max_lines: Option<usize>,
    media_policy: MediaPolicy,
    link_override: Option<LinkOverrideFn>,
    image_override: Option<ImageOverrideFn>,
    code_actions_override: Option<CodeActionsOverrideFn>,
    code_highlighter_override: Option<CodeHighlighterOverrideFn>,
    link_click_override: Option<LinkClickOverrideFn>,
    task_toggle_override: Option<TaskToggleOverrideFn>,
    selection_change_override: Option<SelectionChangeOverrideFn>,
    motion: Option<TextViewMotion>,
    inline_code_style: Option<StyleRefinement>,
    list_style: Option<StyleRefinement>,
    blockquote_style: Option<StyleRefinement>,
}

impl MarkdownView {
    /// Create a Markdown view with the Mordant backend and first-iteration
    /// defaults (`MordantOptions::default()`).
    pub fn new(id: impl Into<ElementId>, source: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            backend: MarkdownBackend::Mordant,
            options: MordantOptions::default(),
            style: None,
            document_extensions: None,
            compact_frontmatter: false,
            selectable: true,
            selection_format: SelectionFormat::Plain,
            scrollable: false,
            max_lines: None,
            media_policy: MediaPolicy::default(),
            link_override: None,
            image_override: None,
            code_actions_override: None,
            code_highlighter_override: None,
            link_click_override: None,
            task_toggle_override: None,
            selection_change_override: None,
            motion: None,
            inline_code_style: None,
            list_style: None,
            blockquote_style: None,
        }
    }

    /// Alias for [`Self::new`], naming the default backend explicitly.
    pub fn mordant(id: impl Into<ElementId>, source: impl Into<SharedString>) -> Self {
        Self::new(id, source)
    }

    pub fn backend(mut self, backend: MarkdownBackend) -> Self {
        self.backend = backend;
        self
    }

    pub fn options(mut self, options: MordantOptions) -> Self {
        self.options = options;
        self
    }

    /// Alias for [`Self::options`].
    pub fn mordant_options(self, options: MordantOptions) -> Self {
        self.options(options)
    }

    pub fn gfm(mut self, enabled: bool) -> Self {
        self.options.gfm = enabled;
        self
    }

    pub fn frontmatter(mut self, enabled: bool) -> Self {
        self.options.frontmatter = enabled;
        self
    }

    pub fn footnotes(mut self, enabled: bool) -> Self {
        self.options.footnotes = enabled;
        self
    }

    pub fn math(mut self, enabled: bool) -> Self {
        self.options.math = enabled;
        self
    }

    /// Raw HTML stays literal in the Mordant adapter; enabling this only
    /// exposes raw HTML nodes as opaque extension nodes with literal fallback.
    pub fn raw_html(mut self, enabled: bool) -> Self {
        self.options.raw_html = enabled;
        self
    }

    pub fn linkify(mut self, enabled: bool) -> Self {
        self.options.linkify = enabled;
        self
    }

    /// Override the shared Lace `TextViewStyle`. By default the style is
    /// derived from the active gpui-kit/Lace theme on every frame.
    pub fn style(mut self, style: TextViewStyle) -> Self {
        self.style = Some(style);
        self
    }

    /// Replace the default backend-neutral extension registry.
    pub fn document_extensions(mut self, extensions: DocumentExtensionRegistry) -> Self {
        self.document_extensions = Some(Arc::new(extensions));
        self
    }

    /// Compact/collapsed frontmatter card for chat.
    pub fn compact_frontmatter(mut self, compact: bool) -> Self {
        self.compact_frontmatter = compact;
        self
    }

    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    pub fn selection_format(mut self, format: SelectionFormat) -> Self {
        self.selection_format = format;
        self
    }

    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    pub fn max_lines(mut self, max_lines: usize) -> Self {
        self.max_lines = Some(max_lines);
        self
    }

    pub fn media_policy(mut self, policy: MediaPolicy) -> Self {
        self.media_policy = policy;
        self
    }

    /// Explicit trusted-document mode for links/images.
    pub fn trusted_document(mut self, trusted: bool) -> Self {
        self.media_policy = if trusted {
            MediaPolicy::trusted()
        } else {
            MediaPolicy::default()
        };
        self
    }

    pub fn link<F>(mut self, f: F) -> Self
    where
        F: Fn(&Link, &App) -> Option<Link> + Send + Sync + 'static,
    {
        self.link_override = Some(Arc::new(f));
        self
    }

    pub fn image_source<F>(mut self, f: F) -> Self
    where
        F: Fn(&SharedUri) -> ImageSource + Send + Sync + 'static,
    {
        self.image_override = Some(Arc::new(f));
        self
    }

    pub fn code_block_actions<F, E>(mut self, f: F) -> Self
    where
        F: Fn(&CodeBlock, &mut Window, &mut App) -> E + Send + Sync + 'static,
        E: IntoElement,
    {
        self.code_actions_override = Some(Arc::new(move |block, window, cx| {
            f(block, window, cx).into_any_element()
        }));
        self
    }

    pub fn code_block_highlighter<F>(mut self, f: F) -> Self
    where
        F: Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync + 'static,
    {
        self.code_highlighter_override = Some(Arc::new(f));
        self
    }

    pub fn on_link_click<F>(mut self, f: F) -> Self
    where
        F: Fn(&SharedString, &ClickEvent, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.link_click_override = Some(Arc::new(f));
        self
    }

    pub fn on_task_toggle<F>(mut self, f: F) -> Self
    where
        F: Fn(&TaskToggleEvent, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.task_toggle_override = Some(Arc::new(f));
        self
    }

    pub fn on_selection_change<F>(mut self, f: F) -> Self
    where
        F: Fn(Option<&TextViewSelection>, &mut Window, &mut App) + 'static,
    {
        self.selection_change_override = Some(Arc::new(f));
        self
    }

    pub fn motion(mut self, motion: TextViewMotion) -> Self {
        self.motion = Some(motion);
        self
    }

    pub fn inline_code_style(mut self, style: StyleRefinement) -> Self {
        self.inline_code_style = Some(style);
        self
    }

    pub fn list_style(mut self, style: StyleRefinement) -> Self {
        self.list_style = Some(style);
        self
    }

    pub fn blockquote_style(mut self, style: StyleRefinement) -> Self {
        self.blockquote_style = Some(style);
        self
    }

    /// Create a standalone `TextViewState` with this builder's backend and
    /// options (useful for streaming/changing the source yourself).
    pub fn create_state(&self, cx: &mut App) -> gpui_kit::Entity<TextViewState> {
        let source = self.source.clone();
        let backend = self.backend.clone();
        let options = self.options.clone();
        let state = cx.new(move |cx| {
            TextViewState::markdown_with_backend(source.as_ref(), backend, options, cx)
        });
        let extensions = self.extensions_arc();
        state.update(cx, |state, cx| {
            state.set_document_extensions(extensions, cx);
        });
        state
    }

    /// Render an existing state with this view's style, extensions and media
    /// policy applied. The state owns its source and streaming append.
    pub fn render_state(&self, state: &gpui_kit::Entity<TextViewState>, cx: &mut App) -> TextView {
        let extensions = self.extensions_arc();
        state.update(cx, |state, cx| {
            state.set_document_extensions(extensions, cx);
        });
        self.configure_text_view(TextView::new(state), cx)
    }

    fn extensions_arc(&self) -> Arc<DocumentExtensionRegistry> {
        self.document_extensions
            .clone()
            .unwrap_or_else(|| extension::registry_arc(self.compact_frontmatter).clone())
    }

    fn configure_text_view(&self, mut view: TextView, cx: &App) -> TextView {
        let theme = cx.theme();
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| code::style_for_theme(theme));
        view = view
            .style(style)
            .selectable(self.selectable)
            .selection_format(self.selection_format)
            .scrollable(self.scrollable);

        if let Some(max_lines) = self.max_lines {
            view = view.max_lines(max_lines);
        }
        if let Some(inline) = &self.inline_code_style {
            view = view.inline_code_style(inline.clone());
        }
        if let Some(list) = &self.list_style {
            view = view.list_style(list.clone());
        }
        if let Some(blockquote) = &self.blockquote_style {
            view = view.blockquote_style(blockquote.clone());
        }

        let custom_actions = self.code_actions_override.clone();
        view = view.code_block_actions(move |block, window, cx| match &custom_actions {
            Some(actions) => actions(block, window, cx),
            None => code::render_code_block_actions(block, window, cx),
        });
        #[cfg(feature = "mordant-diagram")]
        {
            view = view.code_block_renderer(diagram::render_mermaid_code_block);
        }
        if let Some(highlighter) = self.code_highlighter_override.clone() {
            view = view.code_block_highlighter(move |block| highlighter(block));
        }

        if let Some(link_override) = self.link_override.clone() {
            view = view.link(move |link, cx| link_override(link, cx));
        } else if !self.media_policy.is_trusted() {
            let policy = self.media_policy.clone();
            view = view.link(move |link, _cx| policy.allows_link(&link.url).then(|| link.clone()));
        }

        if let Some(image_override) = self.image_override.clone() {
            view = view.image_source(move |uri| image_override(uri));
        } else if !self.media_policy.is_trusted() {
            let policy = self.media_policy.clone();
            view = view.image_source(move |uri| policy.image_source(uri));
        }

        if let Some(link_click) = self.link_click_override.clone() {
            view = view
                .on_link_click(move |url, event, window, cx| link_click(url, event, window, cx));
        }
        if let Some(task_toggle) = self.task_toggle_override.clone() {
            view = view.on_task_toggle(move |event, window, cx| task_toggle(event, window, cx));
        }
        if let Some(selection_change) = self.selection_change_override.clone() {
            view = view.on_selection_change(move |selection, window, cx| {
                selection_change(selection, window, cx)
            });
        }
        if let Some(motion) = &self.motion {
            view = view.motion(motion.clone());
        }
        view
    }

    /// The `TextViewStyle` this view will use for `theme`.
    pub fn resolved_style(&self, theme: &Theme) -> TextViewStyle {
        self.style
            .clone()
            .unwrap_or_else(|| code::style_for_theme(theme))
    }
}

impl RenderOnce for MarkdownView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = ElementId::from((self.id.clone(), "markdown-view-state"));
        let source = self.source.clone();
        let backend = self.backend.clone();
        let options = self.options.clone();
        let state = window.use_keyed_state(key, cx, move |_, cx| {
            TextViewState::markdown_with_backend(source.as_ref(), backend, options, cx)
        });

        let source = self.source.clone();
        let extensions = self.extensions_arc();
        state.update(cx, |state, cx| {
            state.set_text(source.as_ref(), cx);
            state.set_document_extensions(extensions, cx);
        });

        self.configure_text_view(TextView::new(&state), cx)
            .into_any_element()
    }
}

/// Convenience constructor matching `gpui_base::markdown` style.
pub fn markdown_view(id: impl Into<ElementId>, source: impl Into<SharedString>) -> MarkdownView {
    MarkdownView::new(id, source)
}

/// Configure a chat Markdown segment's existing state with the same shared
/// style, code actions, native extension renderers and safe media policy as
/// [`MarkdownView`].
pub(crate) fn chat_text_view(
    state: &gpui_kit::Entity<TextViewState>,
    compact_frontmatter: bool,
    cx: &mut App,
) -> TextView {
    MarkdownView::new("chat-markdown-segment", "")
        .compact_frontmatter(compact_frontmatter)
        .render_state(state, cx)
}

/// Expose palette access for callers that want theme colors without
/// duplicating the projection.
pub fn palette_for_theme(theme: &Theme) -> MarkdownPalette {
    MarkdownPalette::from_theme(theme)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[test]
    fn media_policy_blocks_unsafe_links_and_images_by_default() {
        let policy = MediaPolicy::default();
        for ok in [
            "https://example.com",
            "http://example.com/a",
            "mailto:user@example.com",
            "#section",
            "HTTPS://EXAMPLE.COM",
        ] {
            assert!(policy.allows_link(ok), "expected allowed link {ok:?}");
        }
        for blocked in [
            "",
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,hi",
            "file:///C:/secret.txt",
            "vbscript:msgbox(1)",
            "/etc/passwd",
            "docs/guide.md",
            "java\nscript:alert(1)",
        ] {
            assert!(
                !policy.allows_link(blocked),
                "expected blocked link {blocked:?}"
            );
        }
        assert!(policy.allows_image("https://example.com/a.png"));
        assert!(policy.allows_image("http://example.com/a.png"));
        assert!(!policy.allows_image("file:///C:/secret.png"));
        assert!(!policy.allows_image("data:image/png;base64,AAAA"));
        assert!(!policy.allows_image("javascript:alert(1)"));
        assert!(!policy.allows_image("relative/image.png"));

        let trusted = MediaPolicy::trusted();
        assert!(trusted.allows_link("file:///tmp/a"));
        assert!(trusted.allows_image("data:image/png;base64,AAAA"));
        assert!(trusted.allows_link("docs/guide.md"));

        let custom = MediaPolicy::default()
            .allow_relative_links(true)
            .allow_image_scheme("data");
        assert!(custom.allows_link("docs/guide.md"));
        assert!(custom.allows_image("data:image/png;base64,AAAA"));
    }

    #[test]
    fn builder_defaults_to_mordant_and_shared_code_style() {
        let view = MarkdownView::new("doc", "# Hi");
        assert_eq!(view.backend, MarkdownBackend::Mordant);
        assert!(view.options.gfm);
        assert!(view.options.frontmatter);
        assert!(view.options.footnotes);
        assert!(view.options.math);
        assert!(!view.options.raw_html);
        assert!(!view.options.linkify);
        let style = code::style_for_theme(&Theme::default());
        assert_eq!(
            view.resolved_style(&Theme::default()).code_background(),
            style.code_background()
        );
    }

    #[gpui_kit::test]
    fn create_state_parses_with_mordant_defaults(cx: &mut TestAppContext) {
        cx.update(gpui_base::init);
        let view = MarkdownView::new("doc-state", "# Title\n\nCost $5 and $10.");
        let state = cx.update(|cx| view.create_state(cx));
        cx.run_until_parked();
        state.read_with(cx, |state, _| {
            let text = state.rendered_text();
            assert_eq!(text.source(), "# Title\n\nCost $5 and $10.");
            assert!(text.as_str().contains("Cost $5 and $10."));
        });
    }
}
