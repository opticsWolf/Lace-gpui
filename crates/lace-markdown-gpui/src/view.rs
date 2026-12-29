//! `MarkdownView`: the native GPUI Markdown surface on the Mordant backend.
//!
//! `MarkdownView` is a `RenderOnce` builder around `TextView`/`TextViewState`.
//! It:
//! - constructs state with `MarkdownBackend::Mordant` and `MordantOptions`
//!   defaults (core + GFM + footnotes + frontmatter + math; raw HTML literal
//!   and GFM bare-URL linkification disabled);
//! - applies the shared Lace `TextViewStyle` from [`crate::code`];
//! - registers native frontmatter and math renderers from [`crate::extension`];
//! - applies safe default link/image policies from the shared
//!   [`lace_markdown::MediaPolicy`] through GPUI's existing `TextView::link` /
//!   `TextView::image_source` hooks (and composes those policies with
//!   [`MarkdownView::link`] / [`MarkdownView::image_source`] /
//!   [`MarkdownView::image_resource`] overrides unless trusted mode or an
//!   explicit `*_unfiltered` override is chosen; filtered image callbacks are
//!   skipped for blocked inputs and their returned structured resources are
//!   validated, while opaque `Custom`/preloaded payloads own their boundary);
//! - keys its `TextViewState` by view ID, backend and [`MordantOptions`], so a
//!   rerender with the same ID but changed parser settings reinitializes the
//!   state while source updates with unchanged settings retain it;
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
    IntoElement, RenderOnce, Resource, SharedString, SharedUri, StyleRefinement, Window,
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
/// Re-exported from the pure `lace-markdown` crate so the live GPUI view and
/// the pure HTML exporter share exactly the same decisions. The default allows
/// `http`, `https` and `mailto` links plus internal `#fragment` links, and
/// `http`/`https` images. `javascript:`, `data:`, `file:`, other schemes and
/// relative references are rejected; rejected links render as plain text and
/// rejected images load nothing.
///
/// [`MediaPolicy::trusted`] (or [`MarkdownView::trusted_document`]) disables
/// both filters, including filtering of the results returned by
/// [`MarkdownView::link`] and [`MarkdownView::image_source`]. It still never
/// enables HTML execution; raw HTML is controlled separately by
/// [`MordantOptions::raw_html`] and remains literal text even when enabled by
/// the current Mordant adapter.
pub use lace_markdown::MediaPolicy;

#[derive(Clone)]
enum LinkOverride {
    /// Run the override, then filter its returned link through [`MediaPolicy`].
    Filtered(LinkOverrideFn),
    /// Run the override and pass its result through without policy filtering.
    Unfiltered(LinkOverrideFn),
}

#[derive(Clone)]
enum ImageOverride {
    /// Reject policy-disallowed inputs before running the override, then
    /// validate any returned structured resource location through
    /// [`MediaPolicy`].
    Filtered(ImageOverrideFn),
    /// Run the override and pass its result through without policy filtering.
    Unfiltered(ImageOverrideFn),
}

fn blocked_image_source() -> ImageSource {
    // `Custom` returning `None` never touches the network or disk and renders
    // no image for the blocked URI.
    ImageSource::Custom(Arc::new(|_, _| None))
}

fn policy_image_source(policy: &MediaPolicy, uri: &SharedUri) -> ImageSource {
    if policy.allows_image(&uri.to_string()) {
        uri.clone().into()
    } else {
        blocked_image_source()
    }
}

/// Validate a structured [`ImageSource`] result against `policy`.
///
/// GPUI's structured location variants are checked with
/// [`MediaPolicy::allows_image`]: `Resource::Uri` by its URI string,
/// `Resource::Path` by its path string (relative paths obey
/// `allow_relative_images`; absolute paths with a drive/scheme prefix are
/// rejected as an unknown scheme and rooted `/...` paths are relative
/// references), and `Resource::Embedded` by its asset name. Already-loaded
/// in-memory payloads (`Image`/`Render`) and opaque `Custom` loader closures
/// have no structured location to validate and are treated as owning their
/// own trust boundary.
fn validate_image_source(policy: &MediaPolicy, source: ImageSource) -> ImageSource {
    if policy.is_trusted() {
        return source;
    }
    let allowed = match &source {
        ImageSource::Resource(Resource::Uri(uri)) => policy.allows_image(&uri.to_string()),
        ImageSource::Resource(Resource::Path(path)) => {
            policy.allows_image(&path.to_string_lossy())
        }
        ImageSource::Resource(Resource::Embedded(name)) => policy.allows_image(name.as_ref()),
        ImageSource::Image(_) | ImageSource::Render(_) | ImageSource::Custom(_) => true,
    };
    if allowed {
        source
    } else {
        blocked_image_source()
    }
}

fn resolve_link_with(
    policy: &MediaPolicy,
    mode: Option<&LinkOverride>,
    link: &Link,
    cx: &App,
) -> Option<Link> {
    match mode {
        Some(LinkOverride::Unfiltered(override_fn)) => override_fn(link, cx),
        Some(LinkOverride::Filtered(override_fn)) => {
            let resolved = override_fn(link, cx)?;
            (policy.is_trusted() || policy.allows_link(&resolved.url)).then_some(resolved)
        }
        None => (policy.is_trusted() || policy.allows_link(&link.url)).then(|| link.clone()),
    }
}

fn resolve_image_with(
    policy: &MediaPolicy,
    mode: Option<&ImageOverride>,
    uri: &SharedUri,
) -> ImageSource {
    match mode {
        Some(ImageOverride::Unfiltered(override_fn)) => override_fn(uri),
        Some(ImageOverride::Filtered(override_fn)) => {
            // Reject a blocked input before invoking the consumer callback so
            // a filtered resolver never runs for policy-denied sources.
            if !policy.allows_image(&uri.to_string()) {
                return blocked_image_source();
            }
            let resolved = override_fn(uri);
            validate_image_source(policy, resolved)
        }
        None => policy_image_source(policy, uri),
    }
}

/// Native Markdown view builder backed by Mordant.
///
/// `MarkdownView` is a `RenderOnce` builder. Its keyed `TextViewState` is
/// keyed by the view's [`ElementId`], backend and [`MordantOptions`] parser
/// settings: rerendering with the same ID and parser settings keeps the state
/// and updates the source/extensions in place, while changing the backend or a
/// parser option reinitializes the state with the new configuration (selection
/// and other state do not carry across that reinitialization). Media policy,
/// style, extension registry and callback configuration update the existing
/// state on each render as before.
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
    link_override: Option<LinkOverride>,
    image_override: Option<ImageOverride>,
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

    /// Set the shared link/image [`MediaPolicy`] applied to default URL
    /// resolution and to the results of [`Self::link`] and
    /// [`Self::image_source`]. Defaults to [`MediaPolicy::default`].
    pub fn media_policy(mut self, policy: MediaPolicy) -> Self {
        self.media_policy = policy;
        self
    }

    /// Explicit trusted-document mode for links/images.
    ///
    /// `true` selects [`MediaPolicy::trusted`], disabling policy filtering for
    /// default resolution and for the results of [`Self::link`] /
    /// [`Self::image_source`] (use [`Self::link_unfiltered`] /
    /// [`Self::image_source_unfiltered`] for always-unfiltered overrides).
    /// `false` resets the policy to [`MediaPolicy::default`]. This never
    /// enables raw HTML execution; see [`Self::raw_html`].
    pub fn trusted_document(mut self, trusted: bool) -> Self {
        self.media_policy = if trusted {
            MediaPolicy::trusted()
        } else {
            MediaPolicy::default()
        };
        self
    }

    /// Resolve each link through `f`, then filter the returned link through
    /// this view's [`MediaPolicy`].
    ///
    /// If `f` returns `None`, or the resolved link's URL is rejected by the
    /// policy, the link is drawn as plain text and is not clickable. If `f`
    /// rewrites a blocked source URL into an allowed destination, the rewritten
    /// URL is what the policy checks. Use [`Self::link_unfiltered`] to bypass
    /// policy filtering entirely; [`Self::trusted_document`] /
    /// [`MediaPolicy::trusted`] also disables filtering.
    pub fn link<F>(mut self, f: F) -> Self
    where
        F: Fn(&Link, &App) -> Option<Link> + Send + Sync + 'static,
    {
        self.link_override = Some(LinkOverride::Filtered(Arc::new(f)));
        self
    }

    /// Like [`Self::link`], but do **not** apply [`MediaPolicy`] to the
    /// returned link.
    ///
    /// The caller is responsible for validating URLs before returning a link;
    /// prefer [`Self::link`] with a policy unless the override is itself the
    /// trust boundary.
    pub fn link_unfiltered<F>(mut self, f: F) -> Self
    where
        F: Fn(&Link, &App) -> Option<Link> + Send + Sync + 'static,
    {
        self.link_override = Some(LinkOverride::Unfiltered(Arc::new(f)));
        self
    }

    /// Resolve each image URI through `f`, then apply this view's
    /// [`MediaPolicy`] to both the input and any returned structured location.
    ///
    /// A policy-disallowed input URI is rejected **before** `f` runs, so a
    /// filtered resolver callback is never invoked for blocked `data:`,
    /// `file:` or relative image URLs. For an allowed input, `f` runs and any
    /// returned structured resource location
    /// (`ImageSource::Resource(Resource::Uri | Resource::Path |
    /// Resource::Embedded)`) is validated with [`MediaPolicy::allows_image`]
    /// against its URI/path/name string; a disallowed replacement is swapped
    /// for a no-load custom source that never touches the network or disk.
    ///
    /// Already-loaded in-memory payloads (`ImageSource::Image` /
    /// `ImageSource::Render`) and opaque loader closures
    /// (`ImageSource::Custom`) carry no structured location that the policy
    /// can inspect, so returning one explicitly makes the callback the trust
    /// boundary for that payload. Use [`Self::image_source_unfiltered`] to
    /// bypass policy filtering entirely (including the input check);
    /// [`Self::trusted_document`] / [`MediaPolicy::trusted`] also disables
    /// filtering.
    pub fn image_source<F>(mut self, f: F) -> Self
    where
        F: Fn(&SharedUri) -> ImageSource + Send + Sync + 'static,
    {
        self.image_override = Some(ImageOverride::Filtered(Arc::new(f)));
        self
    }

    /// Structured image rewrite: resolve each allowed image URI to a GPUI
    /// [`Resource`] through `f`, validating both the input URI and the
    /// returned resource location against this view's [`MediaPolicy`].
    ///
    /// This is a convenience wrapper over [`Self::image_source`] for callbacks
    /// that only need to rewrite a location (URI, filesystem path or embedded
    /// asset name) without constructing an opaque loader. Disallowed inputs
    /// never invoke `f`; disallowed returned resources load nothing.
    pub fn image_resource<F>(mut self, f: F) -> Self
    where
        F: Fn(&SharedUri) -> Resource + Send + Sync + 'static,
    {
        self.image_override = Some(ImageOverride::Filtered(Arc::new(move |uri| {
            ImageSource::Resource(f(uri))
        })));
        self
    }

    /// Like [`Self::image_source`], but do **not** apply [`MediaPolicy`] to
    /// the returned source.
    ///
    /// The caller is responsible for validating URIs before returning a
    /// source; prefer [`Self::image_source`] with a policy unless the override
    /// is itself the trust boundary.
    pub fn image_source_unfiltered<F>(mut self, f: F) -> Self
    where
        F: Fn(&SharedUri) -> ImageSource + Send + Sync + 'static,
    {
        self.image_override = Some(ImageOverride::Unfiltered(Arc::new(f)));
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
        let options = self.parser_options();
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

        let link_override = self.link_override.clone();
        if link_override.is_some() || !self.media_policy.is_trusted() {
            let policy = self.media_policy.clone();
            view = view
                .link(move |link, cx| resolve_link_with(&policy, link_override.as_ref(), link, cx));
        }

        let image_override = self.image_override.clone();
        if image_override.is_some() || !self.media_policy.is_trusted() {
            let policy = self.media_policy.clone();
            view = view
                .image_source(move |uri| resolve_image_with(&policy, image_override.as_ref(), uri));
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

    /// Resolve a link through this view's override and media policy.
    ///
    /// This is the same composition `configure_text_view` installs on
    /// `TextView::link`.
    #[cfg(test)]
    fn resolve_link(&self, link: &Link, cx: &App) -> Option<Link> {
        resolve_link_with(&self.media_policy, self.link_override.as_ref(), link, cx)
    }

    /// Resolve an image URI through this view's override and media policy.
    ///
    /// This is the same composition `configure_text_view` installs on
    /// `TextView::image_source`. Note that when no override is set and the
    /// policy is trusted, `configure_text_view` leaves GPUI's default image
    /// loader in place; this helper reports the equivalent direct URI source.
    #[cfg(test)]
    fn resolve_image(&self, uri: &SharedUri) -> ImageSource {
        resolve_image_with(&self.media_policy, self.image_override.as_ref(), uri)
    }

    /// The parser options for this view's source: frontmatter is off for a
    /// leading `---` block that is not closed, safe YAML, because the YAML
    /// parser loops forever on some malformed ones and would freeze the window.
    fn parser_options(&self) -> MordantOptions {
        let mut options = self.options.clone();
        let scan = lace_markdown::scan_frontmatter(&self.source);
        if self.source.starts_with("---") && !scan.is_closed() && !scan.open {
            options.frontmatter = false;
        }
        options
    }

    /// Keyed-state identity for this view: the view ID, backend and every
    /// `MordantOptions` parser field. Changing any parser setting reinitializes
    /// the state; changing only source, extensions or media policy keeps it.
    fn keyed_state_id(&self) -> ElementId {
        let backend = match &self.backend {
            MarkdownBackend::Native => "native",
            MarkdownBackend::Mordant => "mordant",
            _ => "other",
        };
        let options = self.parser_options();
        let config = format!(
            "markdown-view-state:{backend}:gfm={}:frontmatter={}:footnotes={}:math={}:raw_html={}:emoji={}:definition_lists={}:fenced_divs={}:link_attributes={}:auto_heading_ids={}:linkify={}",
            options.gfm,
            options.frontmatter,
            options.footnotes,
            options.math,
            options.raw_html,
            options.emoji,
            options.definition_lists,
            options.fenced_divs,
            options.link_attributes,
            options.auto_heading_ids,
            options.linkify,
        );
        ElementId::from((self.id.clone(), config))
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
        let key = self.keyed_state_id();
        let source = self.source.clone();
        let backend = self.backend.clone();
        let options = self.parser_options();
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
    use gpui_kit::{Context, ParentElement as _, Render, Styled as _, TestAppContext, div, px};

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

    #[gpui_kit::test]
    fn link_override_composes_with_media_policy(cx: &mut TestAppContext) {
        cx.update(gpui_base::init);
        cx.update(|cx| {
            let blocked = Link::new("javascript:alert(1)");

            // Filtered override + blocked result is rejected.
            let view =
                MarkdownView::new("override-link-blocked", "").link(|link, _| Some(link.clone()));
            assert!(view.resolve_link(&blocked, cx).is_none());

            // An override returning None stays None even for an allowed URL.
            let view = MarkdownView::new("override-link-none", "").link(|_, _| None);
            assert!(
                view.resolve_link(&Link::new("https://example.com"), cx)
                    .is_none()
            );

            // Filtered override + allowed URL passes, including rewrites.
            let view = MarkdownView::new("override-link-allowed", "")
                .link(|link, _| Some(link.clone().url("https://example.com/resolved")));
            let resolved = view
                .resolve_link(&Link::new("docs/guide.md"), cx)
                .expect("allowed rewritten URL passes");
            assert_eq!(resolved.url.as_ref(), "https://example.com/resolved");

            // An override returning a blocked destination is filtered.
            let view = MarkdownView::new("override-link-blocked-result", "")
                .link(|_, _| Some(Link::new("file:///secret.txt")));
            assert!(
                view.resolve_link(&Link::new("https://example.com"), cx)
                    .is_none()
            );

            // An override rewriting a blocked source to an allowed destination
            // passes: policy checks the returned link.
            let view = MarkdownView::new("override-link-rewrite", "").link(|link, _| {
                Some(
                    link.clone()
                        .url(format!("https://example.com/{}", link.url)),
                )
            });
            assert!(view.resolve_link(&Link::new("docs/guide.md"), cx).is_some());

            // trusted_document(true) and MediaPolicy::trusted() let the
            // filtered override through unfiltered.
            for view in [
                MarkdownView::new("override-link-trusted", "")
                    .trusted_document(true)
                    .link(|link, _| Some(link.clone())),
                MarkdownView::new("override-link-trusted-policy", "")
                    .media_policy(MediaPolicy::trusted())
                    .link(|link, _| Some(link.clone())),
            ] {
                assert!(view.resolve_link(&blocked, cx).is_some());
            }

            // Unfiltered override bypasses policy.
            let view = MarkdownView::new("override-link-unfiltered", "")
                .link_unfiltered(|link, _| Some(link.clone()));
            assert!(view.resolve_link(&blocked, cx).is_some());

            // Default resolution matches the shared pure policy.
            let default_view = MarkdownView::new("default-link", "");
            let pure = MediaPolicy::default();
            for url in [
                "https://example.com",
                "http://example.com/a",
                "mailto:user@example.com",
                "#section",
                "javascript:alert(1)",
                "data:text/html,hi",
                "file:///secret.txt",
                "docs/guide.md",
            ] {
                assert_eq!(
                    default_view.resolve_link(&Link::new(url), cx).is_some(),
                    pure.allows_link(url),
                    "link policy mismatch for {url:?}"
                );
            }
            assert_eq!(
                default_view
                    .clone()
                    .trusted_document(true)
                    .resolve_link(&blocked, cx)
                    .is_some(),
                true
            );
            assert_eq!(
                default_view
                    .media_policy(MediaPolicy::trusted())
                    .resolve_link(&blocked, cx)
                    .is_some(),
                !pure.allows_link("javascript:alert(1)")
            );
        });
    }

    #[gpui_kit::test]
    fn image_override_composes_with_media_policy(cx: &mut TestAppContext) {
        cx.update(gpui_base::init);
        let blocked = SharedUri::from("data:image/png;base64,AAAA");
        let allowed = SharedUri::from("https://example.com/a.png");
        let resolved =
            |uri: &SharedUri| ImageSource::Resource(gpui_kit::Resource::Uri(uri.clone()));

        // Filtered override: blocked URI yields a no-load custom source,
        // allowed URI passes the override result.
        let view = MarkdownView::new("override-image", "").image_source(resolved);
        assert!(matches!(
            view.resolve_image(&blocked),
            ImageSource::Custom(_)
        ));
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Resource(gpui_kit::Resource::Uri(uri)) if uri == allowed
        ));

        // trusted_document(true) lets the filtered override through.
        let view = MarkdownView::new("override-image-trusted", "")
            .trusted_document(true)
            .image_source(resolved);
        assert!(matches!(
            view.resolve_image(&blocked),
            ImageSource::Resource(gpui_kit::Resource::Uri(uri)) if uri == blocked
        ));

        // trusted MediaPolicy behaves the same way.
        let view = MarkdownView::new("override-image-trusted-policy", "")
            .media_policy(MediaPolicy::trusted())
            .image_source(resolved);
        assert!(matches!(
            view.resolve_image(&blocked),
            ImageSource::Resource(gpui_kit::Resource::Uri(uri)) if uri == blocked
        ));

        // Explicit unfiltered override bypasses policy.
        let view =
            MarkdownView::new("override-image-unfiltered", "").image_source_unfiltered(resolved);
        assert!(matches!(
            view.resolve_image(&blocked),
            ImageSource::Resource(gpui_kit::Resource::Uri(uri)) if uri == blocked
        ));

        // Default image policy matches the shared pure policy.
        let default_view = MarkdownView::new("default-image", "");
        let pure = MediaPolicy::default();
        for url in [
            "https://example.com/a.png",
            "http://example.com/a.png",
            "data:image/png;base64,AAAA",
            "file:///secret.png",
            "relative/image.png",
            "javascript:alert(1)",
        ] {
            let uri = SharedUri::from(url);
            assert_eq!(
                !matches!(default_view.resolve_image(&uri), ImageSource::Custom(_)),
                pure.allows_image(url),
                "image policy mismatch for {url:?}"
            );
        }
    }

    #[gpui_kit::test]
    fn filtered_image_callbacks_validate_input_and_structured_result(
        cx: &mut TestAppContext,
    ) {
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use gpui_kit::{ImageCacheError, ImageFormat, RenderImage};

        cx.update(gpui_base::init);
        let blocked = SharedUri::from("data:image/png;base64,AAAA");
        let allowed = SharedUri::from("https://example.com/a.png");

        // A blocked input never invokes the callback.
        let calls = Arc::new(AtomicUsize::new(0));
        let callback_calls = calls.clone();
        let view = MarkdownView::new("image-callback-input", "").image_source(move |uri| {
            callback_calls.fetch_add(1, Ordering::SeqCst);
            ImageSource::Resource(Resource::Uri(uri.clone()))
        });
        assert!(matches!(
            view.resolve_image(&blocked),
            ImageSource::Custom(_)
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "blocked input skips callback");
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Resource(Resource::Uri(uri)) if uri == allowed
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // An allowed callback result whose location is allowed passes.
        let view = MarkdownView::new("image-callback-rewrite", "").image_source(|_| {
            ImageSource::Resource(Resource::Uri(SharedUri::from(
                "https://cdn.example.com/rewritten.png",
            )))
        });
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Resource(Resource::Uri(uri))
                if uri == SharedUri::from("https://cdn.example.com/rewritten.png")
        ));

        // An allowed input whose callback returns a blocked URI is neutralized.
        let view = MarkdownView::new("image-callback-blocked-uri", "").image_source(|_| {
            ImageSource::Resource(Resource::Uri(SharedUri::from("file:///secret.png")))
        });
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Custom(_)
        ));

        // Relative/absolute filesystem paths are validated by path string:
        // default policy rejects them, enabling relative images allows them.
        let relative_path = PathBuf::from("images/diagram.svg");
        let blocked_path = relative_path.clone();
        let view = MarkdownView::new("image-callback-blocked-path", "").image_source(move |_| {
            ImageSource::Resource(Resource::Path(blocked_path.clone().into()))
        });
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Custom(_)
        ));
        let allowed_path = relative_path.clone();
        let view = MarkdownView::new("image-callback-allowed-path", "")
            .media_policy(MediaPolicy::default().allow_relative_images(true))
            .image_source(move |_| {
                ImageSource::Resource(Resource::Path(allowed_path.clone().into()))
            });
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Resource(Resource::Path(path)) if path.as_ref() == relative_path.as_path()
        ));
        let absolute_path = PathBuf::from("/etc/secret.png");
        let absolute_path_for_callback = absolute_path.clone();
        let view =
            MarkdownView::new("image-callback-blocked-absolute", "").image_source(move |_| {
                ImageSource::Resource(Resource::Path(absolute_path_for_callback.clone().into()))
            });
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Custom(_)
        ));

        // Embedded asset names are structured locations too.
        let view = MarkdownView::new("image-callback-embedded", "")
            .image_source(|_| ImageSource::Resource(Resource::Embedded("logo.png".into())));
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Custom(_)
        ));

        // Opaque loader closures and preloaded payloads own their boundary
        // and pass through unchanged for allowed inputs.
        type Loader = Arc<
            dyn Fn(&mut Window, &mut App) -> Option<Result<Arc<RenderImage>, ImageCacheError>>,
        >;
        let opaque_calls = Arc::new(AtomicUsize::new(0));
        let opaque_calls_for_callback = opaque_calls.clone();
        let view = MarkdownView::new("image-callback-opaque", "").image_source(move |_| {
            opaque_calls_for_callback.fetch_add(1, Ordering::SeqCst);
            let loader: Loader = Arc::new(|_, _| None);
            ImageSource::Custom(loader)
        });
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Custom(_)
        ));
        assert_eq!(
            opaque_calls.load(Ordering::SeqCst),
            1,
            "opaque loader callback runs for allowed inputs and its Custom source passes through"
        );
        let image = Arc::new(gpui_kit::Image::from_bytes(
            ImageFormat::Svg,
            b"<svg></svg>".to_vec(),
        ));
        let image_for_callback = image.clone();
        let view = MarkdownView::new("image-callback-preloaded", "")
            .image_source(move |_| ImageSource::Image(image_for_callback.clone()));
        match view.resolve_image(&allowed) {
            ImageSource::Image(returned) => {
                assert!(Arc::ptr_eq(&returned, &image), "preloaded image passes unchanged")
            }
            _ => panic!("preloaded image should pass unchanged"),
        }

        // Structured rewrite API applies the same input/output policy.
        let rewrites = Arc::new(AtomicUsize::new(0));
        let rewrite_calls = rewrites.clone();
        let rewrite_path = relative_path.clone();
        let view = MarkdownView::new("image-resource", "").image_resource(move |_| {
            rewrite_calls.fetch_add(1, Ordering::SeqCst);
            Resource::Path(rewrite_path.clone().into())
        });
        assert!(matches!(
            view.resolve_image(&blocked),
            ImageSource::Custom(_)
        ));
        assert_eq!(
            rewrites.load(Ordering::SeqCst),
            0,
            "blocked input skips structured rewrite"
        );
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Custom(_)
        ));
        assert_eq!(rewrites.load(Ordering::SeqCst), 1);
        let allowed_rewrite_path = relative_path.clone();
        let view = MarkdownView::new("image-resource-allowed", "")
            .media_policy(MediaPolicy::default().allow_relative_images(true))
            .image_resource(move |_| Resource::Path(allowed_rewrite_path.clone().into()));
        assert!(matches!(
            view.resolve_image(&allowed),
            ImageSource::Resource(Resource::Path(path)) if path.as_ref() == relative_path.as_path()
        ));

        // Explicit unfiltered overrides remain full escape hatches.
        let view = MarkdownView::new("image-callback-unfiltered", "")
            .image_source_unfiltered(|uri| ImageSource::Resource(Resource::Uri(uri.clone())));
        assert!(matches!(
            view.resolve_image(&blocked),
            ImageSource::Resource(Resource::Uri(uri)) if uri == blocked
        ));
    }

    #[test]
    fn keyed_state_id_depends_on_id_backend_and_parser_options_not_source() {
        let base = MarkdownView::new("stable", "one");
        let same_config_new_source = MarkdownView::new("stable", "two");
        assert_eq!(
            base.keyed_state_id(),
            same_config_new_source.keyed_state_id()
        );

        let changed_id = MarkdownView::new("other", "one");
        assert_ne!(base.keyed_state_id(), changed_id.keyed_state_id());

        let core_only = MarkdownView::new("stable", "one").options(MordantOptions::core_only());
        assert_ne!(base.keyed_state_id(), core_only.keyed_state_id());

        let native = MarkdownView::new("stable", "one").backend(MarkdownBackend::Native);
        assert_ne!(base.keyed_state_id(), native.keyed_state_id());

        let no_math = MarkdownView::new("stable", "one").math(false);
        assert_ne!(base.keyed_state_id(), no_math.keyed_state_id());

        // Media policy and other non-parser state are intentionally not part
        // of the parser identity; they update the existing state in place.
        let trusted = MarkdownView::new("stable", "one").trusted_document(true);
        assert_eq!(base.keyed_state_id(), trusted.keyed_state_id());
    }

    struct KeyedStateRoot {
        source: SharedString,
        options: MordantOptions,
    }

    impl Render for KeyedStateRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(600.)).child(
                MarkdownView::new("keyed-stable-view", self.source.clone())
                    .options(self.options.clone()),
            )
        }
    }

    fn current_text(cx: &mut gpui_kit::VisualTestContext) -> String {
        cx.update(|window, _| {
            gpui_base::test_support::texts(window)
                .into_iter()
                .map(|text| text.text().to_string())
                .collect::<Vec<_>>()
                .join("|")
        })
    }

    #[gpui_kit::test]
    fn keyed_state_reinitializes_when_parser_options_change(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });
        let table = "# Title\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n";
        let (root, cx) = cx.add_window_view(|_, _| KeyedStateRoot {
            source: table.into(),
            options: MordantOptions::default(),
        });

        let gfm_text = current_text(cx);
        assert!(
            gfm_text.contains('a') && gfm_text.contains('1'),
            "GFM table renders its cells: {gfm_text:?}"
        );
        assert!(
            !gfm_text.contains("| a | b |"),
            "GFM table should not paint raw pipe syntax: {gfm_text:?}"
        );

        // Change only parser options on the same stable view ID.
        let before = current_text(cx).len();
        root.update(cx, |root, cx| {
            root.options = MordantOptions::core_only();
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let core_text = current_text(cx)[before..].to_string();
        assert!(
            core_text.contains("| a | b |"),
            "changed options reinitialize keyed state and paint literal table syntax: {core_text:?}"
        );

        // Same parser options, new source: state is retained and updates.
        let before = current_text(cx).len();
        root.update(cx, |root, cx| {
            root.source = "Updated body".into();
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let updated_text = current_text(cx)[before..].to_string();
        assert!(
            updated_text.contains("Updated body"),
            "source update with unchanged config should render: {updated_text:?}"
        );
        assert!(
            !updated_text.contains("| a | b |"),
            "stale table text after source update: {updated_text:?}"
        );
    }
}
