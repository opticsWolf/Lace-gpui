//! LLM chat message composition and streaming helpers.
//!
//! A chat message is an ordered list of [`ChatSegment`]s:
//! - [`ChatSegment::Markdown`] segments are rendered by the Mordant backend in
//!   their own `TextViewState` (so streaming only reparses the active segment);
//! - [`ChatSegment::Native`] segments (thinking blocks, tool calls, diffs,
//!   attachments, status chips, or host-provided custom native cards) are never
//!   encoded as Markdown syntax and are never parsed by the Markdown backend.
//!
//! Source offsets are maintained over a virtual message source where Markdown
//! segments contribute their raw Markdown and native segments contribute their
//! plain-text fallback.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use gpui_base::text::{MarkdownBackend, MordantOptions, TextViewState};
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use crate::code;
use crate::extension;
use crate::theme::{MarkdownPalette, StatusTone};

/// Boxed native renderer for a chat segment.
pub type NativeSegmentRenderFn = dyn Fn(&mut Window, &mut App) -> AnyElement + Send + Sync;

/// A native GPUI chat block outside Markdown syntax.
#[derive(Clone)]
pub struct NativeSegment {
    kind: SharedString,
    plain_text: SharedString,
    accessibility_label: Option<SharedString>,
    renderer: Arc<NativeSegmentRenderFn>,
}

impl fmt::Debug for NativeSegment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeSegment")
            .field("kind", &self.kind)
            .field("plain_text", &self.plain_text)
            .field("accessibility_label", &self.accessibility_label)
            .finish_non_exhaustive()
    }
}

impl NativeSegment {
    /// Build a custom native segment with a stable kind name and renderer.
    ///
    /// The renderer is a full native GPUI element builder; the segment is never
    /// passed to the Markdown parser.
    pub fn new<F, E>(
        kind: impl Into<SharedString>,
        plain_text: impl Into<SharedString>,
        renderer: F,
    ) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + Send + Sync + 'static,
        E: IntoElement,
    {
        Self {
            kind: kind.into(),
            plain_text: plain_text.into(),
            accessibility_label: None,
            renderer: Arc::new(move |window, cx| renderer(window, cx).into_any_element()),
        }
    }

    /// Accessibility label; defaults to the plain-text fallback.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub fn plain_text(&self) -> &str {
        &self.plain_text
    }

    /// The accessible label or plain-text fallback this segment exposes.
    pub fn accessible_label(&self) -> &str {
        self.accessibility_label
            .as_deref()
            .unwrap_or(self.plain_text.as_str())
    }

    /// Render the segment with its accessible label applied to the GPUI
    /// element/accessibility tree.
    ///
    /// The renderer's element is wrapped in a layout-transparent block
    /// container carrying the `Group` role and [`Self::accessible_label`] as
    /// its accessible label, so screen readers announce the stored label (or
    /// the plain-text fallback) without changing the segment's visual layout.
    pub fn render(&self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let id = ElementId::from((
            ElementId::from(self.kind.clone()),
            self.accessible_label().to_owned(),
        ));
        self.render_with_id(id, window, cx)
    }

    fn render_with_id(
        &self,
        id: ElementId,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        let label: SharedString = self.accessible_label().to_owned().into();
        div()
            .id(id)
            .role(Role::Group)
            .aria_label(label)
            .child((self.renderer)(window, cx))
    }

    /// Native thinking block card.
    pub fn thinking(text: impl Into<String>) -> Self {
        let text = text.into();
        let plain_text = text.clone();
        Self::new("thinking", plain_text.clone(), move |_, cx| {
            render_native_text_card("Thinking", &text, StatusTone::Neutral, false, cx)
        })
        .accessibility_label("Thinking")
    }

    /// Native tool-call card (name + summary/input).
    pub fn tool_call(name: impl Into<String>, summary: impl Into<String>) -> Self {
        let name = name.into();
        let summary = summary.into();
        let title = if name.is_empty() {
            "Tool call".to_string()
        } else {
            format!("Tool call \u{00b7} {name}")
        };
        let plain_text = if summary.is_empty() {
            name
        } else {
            summary.clone()
        };
        let label = title.clone();
        Self::new("tool_call", plain_text, move |_, cx| {
            render_native_text_card(&title, &summary, StatusTone::Info, true, cx)
        })
        .accessibility_label(label)
    }

    /// Native diff card with simple +/- line coloring.
    pub fn diff(path: impl Into<String>, unified_diff: impl Into<String>) -> Self {
        let path = path.into();
        let diff = unified_diff.into();
        let title = if path.is_empty() {
            "Diff".to_string()
        } else {
            format!("Diff \u{00b7} {path}")
        };
        let label = title.clone();
        Self::new("diff", diff.clone(), move |_, cx| {
            render_diff_card(&title, &diff, cx)
        })
        .accessibility_label(label)
    }

    /// Native attachment chip/card.
    pub fn attachment(name: impl Into<String>, detail: impl Into<String>) -> Self {
        let name = name.into();
        let detail = detail.into();
        let body = if detail.is_empty() {
            name.clone()
        } else {
            format!("{name} \u{00b7} {detail}")
        };
        Self::new("attachment", body.clone(), move |_, cx| {
            render_native_text_card("Attachment", &body, StatusTone::Neutral, false, cx)
        })
        .accessibility_label(name)
    }

    /// Native status chip.
    pub fn status_chip(label: impl Into<String>, tone: StatusTone) -> Self {
        let label = label.into();
        let text = label.clone();
        Self::new("status_chip", label.clone(), move |_, cx| {
            render_status_chip(&text, tone, cx)
        })
        .accessibility_label(label)
    }
}

/// A Markdown or native segment in a chat message.
#[derive(Clone, Debug)]
pub enum ChatSegment {
    Markdown {
        source: String,
        range_in_message: Range<usize>,
    },
    Native {
        segment: NativeSegment,
        range_in_message: Range<usize>,
    },
}

impl ChatSegment {
    pub fn range_in_message(&self) -> Range<usize> {
        match self {
            Self::Markdown {
                range_in_message, ..
            }
            | Self::Native {
                range_in_message, ..
            } => range_in_message.clone(),
        }
    }

    pub fn markdown_source(&self) -> Option<&str> {
        match self {
            Self::Markdown { source, .. } => Some(source),
            Self::Native { .. } => None,
        }
    }

    pub fn native(&self) -> Option<&NativeSegment> {
        match self {
            Self::Markdown { .. } => None,
            Self::Native { segment, .. } => Some(segment),
        }
    }
}

/// Pure ordered-segment message model. `ChatMarkdown` pairs it with one
/// `TextViewState` per Markdown segment for streaming.
#[derive(Clone, Debug, Default)]
pub struct ChatMessage {
    segments: Vec<ChatSegment>,
    total_len: usize,
}

impl ChatMessage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn segments(&self) -> &[ChatSegment] {
        &self.segments
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Total length of the virtual message source: Markdown source bytes plus
    /// native plain-text fallback bytes.
    pub fn source_len(&self) -> usize {
        self.total_len
    }

    /// Virtual message source: Markdown segments contribute raw Markdown and
    /// native segments contribute their plain-text fallback.
    pub fn source_text(&self) -> String {
        let mut out = String::with_capacity(self.total_len);
        for segment in &self.segments {
            match segment {
                ChatSegment::Markdown { source, .. } => out.push_str(source),
                ChatSegment::Native { segment, .. } => out.push_str(segment.plain_text()),
            }
        }
        out
    }

    /// Append Markdown text to the current trailing Markdown segment, or start
    /// a new Markdown segment after a native segment.
    ///
    /// Returns `true` when an existing trailing Markdown segment was extended.
    pub fn append_markdown(&mut self, text: &str) -> bool {
        if let Some(ChatSegment::Markdown {
            source,
            range_in_message,
        }) = self.segments.last_mut()
        {
            source.push_str(text);
            self.total_len += text.len();
            range_in_message.end = self.total_len;
            true
        } else {
            let start = self.total_len;
            self.total_len += text.len();
            self.segments.push(ChatSegment::Markdown {
                source: text.to_string(),
                range_in_message: start..self.total_len,
            });
            false
        }
    }

    /// Replace the trailing Markdown segment's source. Returns `false` when
    /// the trailing segment is native (or there is none).
    pub fn replace_last_markdown(&mut self, source: &str) -> bool {
        if let Some(ChatSegment::Markdown {
            source: current,
            range_in_message,
        }) = self.segments.last_mut()
        {
            let start = range_in_message.start;
            *current = source.to_string();
            range_in_message.end = start + source.len();
            self.total_len = range_in_message.end;
            true
        } else {
            false
        }
    }

    /// Append a native segment after the current Markdown segment(s).
    pub fn append_native(&mut self, segment: NativeSegment) {
        let start = self.total_len;
        self.total_len += segment.plain_text.len();
        self.segments.push(ChatSegment::Native {
            segment,
            range_in_message: start..self.total_len,
        });
    }
}

/// Streaming chat Markdown helper.
///
/// Each Markdown segment owns a `TextViewState`. Deltas extend the active
/// trailing Markdown segment via `TextViewState::push_str`; a full replacement
/// uses `TextViewState::set_text` (which already turns prefix extensions into
/// append updates). Native segments split segments and are rendered outside
/// the Markdown parser.
pub struct ChatMarkdown {
    message: ChatMessage,
    states: Vec<Option<gpui_kit::Entity<TextViewState>>>,
    backend: MarkdownBackend,
    options: MordantOptions,
    compact_frontmatter: bool,
}

impl ChatMarkdown {
    /// New streaming chat Markdown with Mordant defaults and compact
    /// frontmatter (chat style).
    pub fn new() -> Self {
        Self::with_options(MordantOptions::default(), true)
    }

    pub fn with_options(options: MordantOptions, compact_frontmatter: bool) -> Self {
        Self {
            message: ChatMessage::new(),
            states: Vec::new(),
            backend: MarkdownBackend::Mordant,
            options,
            compact_frontmatter,
        }
    }

    pub fn message(&self) -> &ChatMessage {
        &self.message
    }

    pub fn segments(&self) -> &[ChatSegment] {
        self.message.segments()
    }

    pub fn source_len(&self) -> usize {
        self.message.source_len()
    }

    /// The state entities for Markdown segments, in message order.
    pub fn markdown_states(&self) -> Vec<gpui_kit::Entity<TextViewState>> {
        self.states.iter().flatten().cloned().collect()
    }

    /// Entity state for the segment at `index`, when it is a Markdown segment.
    pub fn markdown_state(&self, index: usize) -> Option<&gpui_kit::Entity<TextViewState>> {
        self.states.get(index).and_then(Option::as_ref)
    }

    /// Append a streaming Markdown delta.
    pub fn push_delta(&mut self, delta: &str, cx: &mut App) {
        if delta.is_empty() {
            return;
        }
        if self.message.append_markdown(delta) {
            let index = self.states.len() - 1;
            if let Some(Some(state)) = self.states.get(index) {
                state.update(cx, |state, cx| state.push_str(delta, cx));
            }
        } else {
            let source = self
                .message
                .segments()
                .last()
                .and_then(ChatSegment::markdown_source)
                .unwrap_or_default()
                .to_string();
            let state = self.create_markdown_state(&source, cx);
            self.states.push(Some(state));
        }
    }

    /// Alias for [`Self::push_delta`].
    pub fn push_markdown(&mut self, markdown: &str, cx: &mut App) {
        self.push_delta(markdown, cx);
    }

    /// Replace (or prefix-extend through `TextViewState::set_text`) the
    /// trailing Markdown segment. If the last segment is native, a new
    /// Markdown segment is started instead.
    pub fn set_markdown_source(&mut self, source: &str, cx: &mut App) {
        if self.message.replace_last_markdown(source) {
            let index = self.states.len() - 1;
            if let Some(Some(state)) = self.states.get(index) {
                state.update(cx, |state, cx| state.set_text(source, cx));
            }
        } else {
            self.message.append_markdown(source);
            let state = self.create_markdown_state(source, cx);
            self.states.push(Some(state));
        }
    }

    /// Append a native chat segment; subsequent Markdown starts a new segment.
    pub fn push_native(&mut self, segment: NativeSegment) {
        self.message.append_native(segment);
        self.states.push(None);
    }

    fn create_markdown_state(&self, source: &str, cx: &mut App) -> gpui_kit::Entity<TextViewState> {
        let backend = self.backend.clone();
        let options = self.options.clone();
        let source = source.to_string();
        let state =
            cx.new(move |cx| TextViewState::markdown_with_backend(&source, backend, options, cx));
        let extensions = extension::registry_arc(self.compact_frontmatter).clone();
        state.update(cx, |state, cx| {
            state.set_document_extensions(extensions, cx);
        });
        state
    }

    /// Render the segments as a column: Markdown segments use `TextView` over
    /// their persistent state; native segments call their own renderer.
    pub fn render(&self, cx: &mut App) -> AnyElement {
        let mut children = Vec::with_capacity(self.message.segments().len());
        for (index, segment) in self.message.segments().iter().enumerate() {
            match segment {
                ChatSegment::Markdown { .. } => {
                    if let Some(state) = self.markdown_state(index) {
                        children.push(
                            crate::view::chat_text_view(state, self.compact_frontmatter, cx)
                                .into_any_element(),
                        );
                    }
                }
                ChatSegment::Native { segment, .. } => {
                    children.push(
                        NativeSegmentElement {
                            segment: segment.clone(),
                            id: ElementId::from(("chat-native-segment", index)),
                        }
                        .into_any_element(),
                    );
                }
            }
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(children)
            .into_any_element()
    }
}

impl Default for ChatMarkdown {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(IntoElement)]
struct NativeSegmentElement {
    segment: NativeSegment,
    id: ElementId,
}

impl RenderOnce for NativeSegmentElement {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.segment.render_with_id(self.id, window, cx)
    }
}

fn render_native_text_card(
    title: &str,
    body: &str,
    tone: StatusTone,
    monospace: bool,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let palette = MarkdownPalette::from_theme(theme);
    let accent = palette.status_color(theme, tone);
    let mut body_el = div()
        .text_size(px(12.))
        .text_color(palette.foreground)
        .child(body.to_string());
    if monospace {
        body_el = body_el
            .font_family(palette.mono_font.clone())
            .text_size(palette.mono_size);
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(10.))
        .py(px(8.))
        .rounded(palette.radius)
        .border_1()
        .border_color(palette.border)
        .bg(palette.card_background())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(div().w(px(3.)).h(px(12.)).rounded(px(2.)).bg(accent))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(palette.muted_foreground)
                        .child(title.to_string()),
                ),
        )
        .child(body_el)
        .into_any_element()
}

fn render_diff_card(title: &str, diff: &str, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    let palette = MarkdownPalette::from_theme(theme);
    let lines = diff.lines().map(|line| {
        let color = if line.starts_with('+') && !line.starts_with("+++") {
            theme.success
        } else if line.starts_with('-') && !line.starts_with("---") {
            theme.danger
        } else if line.starts_with("@@") {
            theme.info
        } else {
            palette.foreground
        };
        div()
            .whitespace_nowrap()
            .text_color(color)
            .child(line.to_string())
    });
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(10.))
        .py(px(8.))
        .rounded(palette.radius)
        .border_1()
        .border_color(palette.border)
        .bg(palette.card_background())
        .child(
            div()
                .text_size(px(11.))
                .text_color(palette.muted_foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .font_family(palette.mono_font.clone())
                .text_size(palette.mono_size)
                .children(lines),
        )
        .into_any_element()
}

fn render_status_chip(label: &str, tone: StatusTone, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    let palette = MarkdownPalette::from_theme(theme);
    let accent = palette.status_color(theme, tone);
    div()
        .flex()
        .w_auto()
        .items_center()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(9999.))
        .border_1()
        .border_color(accent.opacity(0.45))
        .bg(palette.card_background())
        .text_size(px(11.))
        .text_color(accent)
        .child(label.to_string())
        .into_any_element()
}

/// Ensure the code presentation helper remains the single source of shared
/// inline/fenced styling for chat too (used by `render` through `view`).
#[allow(dead_code)]
fn chat_code_style(cx: &mut App) -> gpui_base::text::TextViewStyle {
    code::style_for_theme(cx.theme())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Element as _, TestAppContext};

    #[test]
    fn native_segment_constructors_expose_metadata() {
        let thinking = NativeSegment::thinking("step by step");
        assert_eq!(thinking.kind(), "thinking");
        assert_eq!(thinking.plain_text(), "step by step");
        assert_eq!(thinking.accessible_label(), "Thinking");

        let tool = NativeSegment::tool_call("search", "query=rust");
        assert_eq!(tool.kind(), "tool_call");
        assert!(tool.accessible_label().contains("search"));
        assert_eq!(tool.plain_text(), "query=rust");

        let diff = NativeSegment::diff("src/lib.rs", "+added\n-removed\n");
        assert_eq!(diff.kind(), "diff");
        assert_eq!(diff.plain_text(), "+added\n-removed\n");

        let attachment = NativeSegment::attachment("report.pdf", "12 KB");
        assert_eq!(attachment.kind(), "attachment");
        assert_eq!(attachment.accessible_label(), "report.pdf");

        let chip = NativeSegment::status_chip("Done", StatusTone::Success);
        assert_eq!(chip.kind(), "status_chip");
        assert_eq!(chip.plain_text(), "Done");
    }

    #[gpui_kit::test]
    fn native_segment_render_applies_accessible_label_and_role(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });
        struct Probe;
        impl gpui_kit::Render for Probe {
            fn render(
                &mut self,
                _: &mut gpui_kit::Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                div()
            }
        }
        let (_, cx) = cx.add_window_view(|_, _| Probe);

        cx.update(|window, cx| {
            let segments = [
                (NativeSegment::thinking("step by step"), "Thinking"),
                (
                    NativeSegment::tool_call("search", "query=rust"),
                    "Tool call \u{00b7} search",
                ),
                (
                    NativeSegment::diff("src/lib.rs", "+added\n-removed\n"),
                    "Diff \u{00b7} src/lib.rs",
                ),
                (
                    NativeSegment::attachment("report.pdf", "12 KB"),
                    "report.pdf",
                ),
                (
                    NativeSegment::status_chip("Done", StatusTone::Success),
                    "Done",
                ),
                (
                    NativeSegment::new("custom", "plain fallback", |_, _| div()),
                    "plain fallback",
                ),
                (
                    NativeSegment::new("custom", "plain fallback", |_, _| div())
                        .accessibility_label("Custom label"),
                    "Custom label",
                ),
            ];

            for (segment, expected) in segments {
                let element = segment.render(window, cx).into_element();
                assert_eq!(
                    element.a11y_role(),
                    Some(Role::Group),
                    "kind {} should expose Group role",
                    segment.kind()
                );
                let mut node = gpui_kit::accesskit::Node::new(Role::Group);
                element.write_a11y_info(&mut node);
                assert_eq!(
                    node.label(),
                    Some(expected),
                    "kind {} should expose accessible label",
                    segment.kind()
                );
            }

            // Chat composition path uses the indexed wrapper and applies the
            // same label/role.
            let segment = NativeSegment::status_chip("Ready", StatusTone::Info);
            let element = NativeSegmentElement {
                segment: segment.clone(),
                id: ElementId::from(("chat-native-segment", 7usize)),
            }
            .render(window, cx)
            .into_element();
            assert_eq!(element.a11y_role(), Some(Role::Group));
            let mut node = gpui_kit::accesskit::Node::new(Role::Group);
            element.write_a11y_info(&mut node);
            assert_eq!(node.label(), Some("Ready"));
        });
    }

    #[test]
    fn message_model_tracks_ranges_and_keeps_segments_separate() {
        let mut message = ChatMessage::new();
        assert!(!message.append_markdown("Hello "));
        assert!(message.append_markdown("world"));
        message.append_native(NativeSegment::tool_call("search", "query=rust"));
        assert!(!message.append_markdown("After"));
        assert_eq!(message.segments().len(), 3);
        assert_eq!(message.segments()[0].range_in_message(), 0..11);
        assert_eq!(message.segments()[1].range_in_message(), 11..21);
        assert_eq!(message.segments()[2].range_in_message(), 21..26);
        assert_eq!(message.source_text(), "Hello worldquery=rustAfter");
        assert_eq!(message.segments()[0].markdown_source(), Some("Hello world"));
        assert_eq!(message.segments()[2].markdown_source(), Some("After"));
    }

    #[gpui_kit::test]
    fn streaming_deltas_append_into_one_markdown_state(cx: &mut TestAppContext) {
        cx.update(gpui_base::init);
        let mut chat = ChatMarkdown::new();
        cx.update(|cx| {
            chat.push_delta("# Title\n\n", cx);
            chat.push_delta("Hello ", cx);
            chat.push_delta("**world**", cx);
        });
        cx.run_until_parked();

        assert_eq!(chat.segments().len(), 1);
        assert_eq!(
            chat.segments()[0].markdown_source(),
            Some("# Title\n\nHello **world**")
        );
        let states = chat.markdown_states();
        assert_eq!(states.len(), 1);
        states[0].read_with(cx, |state, _| {
            let text = state.rendered_text();
            assert_eq!(text.source(), "# Title\n\nHello **world**");
            assert!(text.as_str().contains("Hello world"));
        });
    }

    #[gpui_kit::test]
    fn native_segments_split_markdown_and_are_never_parsed_as_markdown(cx: &mut TestAppContext) {
        cx.update(gpui_base::init);
        let mut chat = ChatMarkdown::new();
        cx.update(|cx| {
            chat.push_delta("before", cx);
            chat.push_native(NativeSegment::tool_call("search", "query=rust"));
            chat.push_delta("after **bold**", cx);
        });
        cx.run_until_parked();

        assert_eq!(chat.segments().len(), 3);
        assert_eq!(chat.segments()[0].range_in_message(), 0..6);
        assert_eq!(chat.segments()[1].range_in_message(), 6..16);
        assert_eq!(chat.segments()[2].range_in_message(), 16..30);
        assert_eq!(chat.source_len(), 30);

        let states = chat.markdown_states();
        assert_eq!(states.len(), 2);
        states[0].read_with(cx, |state, _| {
            let text = state.rendered_text();
            assert_eq!(text.source(), "before");
            assert!(!text.source().contains("query=rust"));
        });
        states[1].read_with(cx, |state, _| {
            let text = state.rendered_text();
            assert_eq!(text.source(), "after **bold**");
            assert!(!text.source().contains("query=rust"));
            assert!(text.as_str().contains("after bold"));
        });
        assert!(chat.markdown_state(1).is_none());
    }

    #[gpui_kit::test]
    fn set_markdown_source_extends_prefix_and_replaces(cx: &mut TestAppContext) {
        cx.update(gpui_base::init);
        let mut chat = ChatMarkdown::with_options(MordantOptions::default(), false);
        cx.update(|cx| {
            chat.push_delta("hello", cx);
            chat.set_markdown_source("hello world", cx);
        });
        cx.run_until_parked();
        let state = chat.markdown_states()[0].clone();
        state.read_with(cx, |state, _| {
            assert_eq!(state.rendered_text().source(), "hello world");
        });
        assert_eq!(chat.source_len(), 11);

        cx.update(|cx| chat.set_markdown_source("reset", cx));
        cx.run_until_parked();
        state.read_with(cx, |state, _| {
            assert_eq!(state.rendered_text().source(), "reset");
            assert_eq!(state.rendered_text().as_str().trim_end(), "reset");
        });
        assert_eq!(chat.source_len(), 5);
        assert_eq!(chat.segments().len(), 1);
    }
}
