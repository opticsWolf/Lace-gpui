//! Native renderers for the opaque extension nodes produced by the Mordant
//! backend in `gpui-base`:
//!
//! - `frontmatter` -> native metadata card (expanded in the viewer, compact in
//!   chat; invalid/empty YAML falls back to literal source);
//! - `math.block` / `math.inline` -> native MathML layout via [`crate::math`],
//!   with literal-TeX fallback. Conversion runs on GPUI's background executor
//!   with a generation guard and bounded validated-model cache; while pending
//!   or streaming the node shows plain literal TeX, and only completed failures
//!   add the subtle error marker;
//! - unknown opaque kinds (including `html.block`/`html.inline` when raw HTML
//!   is explicitly enabled) are left to `TextView`'s default plain/Markdown
//!   fallback, which preserves their exact source range and selectable text.
//!   No raw HTML is ever executed.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock};

use gpui_base::{
    DocumentExtensionContext, DocumentExtensionRegistry, FRONTMATTER_EXTENSION_KIND,
    FrontmatterData, InlineElement, InlineRenderContext, MATH_BLOCK_EXTENSION_KIND,
    MATH_INLINE_EXTENSION_KIND, MathExtensionData,
};
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, WeakEntity, Window, div, px,
};

use crate::math::{
    MathError, MathModel, MathStyle, cached_math_model, convert_math_model,
    literal_math_fallback, literal_math_pending, precheck_math_source,
};
use crate::theme::MarkdownPalette;

/// Pure view-model of a frontmatter card, also useful for tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontmatterCardModel {
    pub entries: Vec<(String, String)>,
    pub hidden_count: usize,
    pub source_fallback: String,
}

/// Build the frontmatter card model from parsed `FrontmatterData`.
///
/// In compact (chat) mode only the first three entries are shown and the rest
/// are counted; when no mapping entries parsed, the raw YAML or original
/// source is shown as a literal fallback.
pub fn frontmatter_card_model(data: &FrontmatterData, compact: bool) -> FrontmatterCardModel {
    let total = data.entries.len();
    let take = if compact { total.min(3) } else { total };
    FrontmatterCardModel {
        entries: data.entries.iter().take(take).cloned().collect(),
        hidden_count: total - take,
        source_fallback: if data.raw_yaml.is_empty() {
            String::new()
        } else {
            data.raw_yaml.clone()
        },
    }
}

/// Build the default viewer registry (expanded frontmatter card + math).
pub fn document_extensions() -> DocumentExtensionRegistry {
    build_registry(false)
}

/// Build the compact chat registry (compact frontmatter card + math).
pub fn compact_document_extensions() -> DocumentExtensionRegistry {
    build_registry(true)
}

/// Return a process-cached, shared registry for the requested frontmatter mode.
///
/// Sharing the same `Arc` matters for `TextViewState::set_document_extensions`,
/// which compares the supplied `Arc` pointer to avoid redundant notifications
/// on every frame.
pub fn registry_arc(compact_frontmatter: bool) -> &'static Arc<DocumentExtensionRegistry> {
    static VIEWER: LazyLock<Arc<DocumentExtensionRegistry>> =
        LazyLock::new(|| Arc::new(document_extensions()));
    static CHAT: LazyLock<Arc<DocumentExtensionRegistry>> =
        LazyLock::new(|| Arc::new(compact_document_extensions()));
    if compact_frontmatter { &CHAT } else { &VIEWER }
}

fn build_registry(compact_frontmatter: bool) -> DocumentExtensionRegistry {
    DocumentExtensionRegistry::default()
        .block_renderer(FRONTMATTER_EXTENSION_KIND, move |context, _window, cx| {
            render_frontmatter(context, compact_frontmatter, cx)
        })
        .block_renderer(MATH_BLOCK_EXTENSION_KIND, render_math_block)
        .inline_renderer(MATH_INLINE_EXTENSION_KIND, render_math_inline)
}

fn render_frontmatter(
    context: &DocumentExtensionContext<'_>,
    compact: bool,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let palette = MarkdownPalette::from_theme(theme);
    let empty = FrontmatterData::default();
    let data = context.data::<FrontmatterData>().unwrap_or(&empty);
    let model = frontmatter_card_model(data, compact);

    let mut card = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(12.))
        .py(px(8.))
        .rounded(palette.radius)
        .border_1()
        .border_color(palette.border)
        .bg(palette.card_background());

    card = card.child(
        div()
            .text_size(px(11.))
            .text_color(palette.muted_foreground)
            .child("Frontmatter"),
    );

    if model.entries.is_empty() {
        let fallback = if model.source_fallback.is_empty() {
            context.text().to_string()
        } else {
            model.source_fallback
        };
        card = card.child(
            div()
                .font_family(palette.mono_font.clone())
                .text_size(palette.mono_size)
                .text_color(palette.foreground)
                .child(fallback),
        );
    } else {
        for (key, value) in model.entries {
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w(px(72.))
                            .text_size(px(12.))
                            .text_color(palette.muted_foreground)
                            .child(key),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(palette.foreground)
                            .child(value),
                    ),
            );
        }
        if model.hidden_count > 0 {
            card = card.child(
                div()
                    .text_size(px(11.))
                    .text_color(palette.muted_foreground)
                    .child(format!("+{} more", model.hidden_count)),
            );
        }
    }

    card.into_any_element()
}

fn math_style_for_theme(cx: &mut App, size: f32) -> MathStyle {
    let theme = cx.theme();
    let palette = MarkdownPalette::from_theme(theme);
    MathStyle::new(size, palette.foreground, palette.subtle_error(theme))
        .with_font_family(theme.font_family.clone())
}

#[derive(Clone, Debug, Default)]
struct MathRequest {
    generation: u64,
    tex: Arc<str>,
    display: bool,
}

#[derive(Default)]
struct MathNodeState {
    input: Option<(String, bool)>,
    generation: u64,
    in_flight: Option<u64>,
    model: Option<Arc<MathModel>>,
    error: Option<MathError>,
}

impl MathNodeState {
    fn new() -> Self {
        Self::default()
    }

    /// Synchronize the keyed node state with the current normalized input.
    ///
    /// Cached models and immediate precheck errors need no background work;
    /// otherwise one conversion request is returned and tracked by generation.
    fn sync_input(
        &mut self,
        tex: &str,
        display: bool,
        precheck_error: Option<MathError>,
        cached: Option<Arc<MathModel>>,
    ) -> Option<MathRequest> {
        let normalized = tex.trim();
        let same_input = self
            .input
            .as_ref()
            .is_some_and(|(current, current_display)| {
                current == normalized && *current_display == display
            });
        if same_input {
            if self.model.is_some() || self.error.is_some() {
                return None;
            }
            if self.in_flight == Some(self.generation) {
                return None;
            }
            if let Some(cached) = cached {
                self.model = Some(cached);
                return None;
            }
            if let Some(error) = precheck_error {
                self.error = Some(error);
                return None;
            }
        } else {
            self.input = Some((normalized.to_owned(), display));
            self.generation = self.generation.wrapping_add(1);
            self.in_flight = None;
            self.model = cached;
            self.error = precheck_error;
            if self.model.is_some() || self.error.is_some() {
                return None;
            }
        }
        self.in_flight = Some(self.generation);
        Some(MathRequest {
            generation: self.generation,
            tex: Arc::from(normalized),
            display,
        })
    }

    /// Apply a completed background conversion only when it is still current.
    fn apply_result(
        &mut self,
        generation: u64,
        result: Result<Arc<MathModel>, MathError>,
    ) -> bool {
        if self.generation != generation || self.in_flight != Some(generation) {
            return false;
        }
        self.in_flight = None;
        match result {
            Ok(model) => {
                self.model = Some(model);
                self.error = None;
            }
            Err(error) => {
                self.model = None;
                self.error = Some(error);
            }
        }
        true
    }

    fn snapshot(&self) -> MathSnapshot {
        if let Some(model) = &self.model {
            MathSnapshot::Model(model.clone())
        } else if self.error.is_some() {
            MathSnapshot::Error
        } else {
            MathSnapshot::Pending
        }
    }
}

#[derive(Clone)]
enum MathSnapshot {
    Model(Arc<MathModel>),
    Pending,
    Error,
}

fn math_state_key(
    context: &DocumentExtensionContext<'_>,
    tex: &str,
    display: bool,
    kind: &str,
) -> ElementId {
    let mut hasher = DefaultHasher::new();
    kind.hash(&mut hasher);
    context
        .source_range()
        .map(|range| (range.start, range.end))
        .hash(&mut hasher);
    tex.trim().hash(&mut hasher);
    display.hash(&mut hasher);
    ElementId::Name(
        format!("lace-math-state-{kind}-{:016x}", hasher.finish()).into(),
    )
}

fn spawn_math_conversion(
    entity: WeakEntity<MathNodeState>,
    request: MathRequest,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let MathRequest {
            generation,
            tex,
            display,
        } = request;
        let conversion = cx
            .background_executor()
            .spawn(async move { convert_math_model(tex.as_ref(), display) })
            .await;
        let _ = entity.update(cx, |state, cx| {
            if state.apply_result(generation, conversion) {
                cx.notify();
            }
        });
    })
    .detach();
}

fn math_render_for_node(
    context: &DocumentExtensionContext<'_>,
    tex: &str,
    display: bool,
    style: &MathStyle,
    kind: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> (AnyElement, &'static str) {
    let precheck_error = precheck_math_source(tex).err();
    let cached = if precheck_error.is_none() {
        cached_math_model(tex, display).ok().flatten()
    } else {
        None
    };
    let state_key = math_state_key(context, tex, display, kind);
    let state_entity: Entity<MathNodeState> =
        window.use_keyed_state(state_key, cx, |_, _| MathNodeState::new());
    let (snapshot, request) = state_entity.update(cx, |state, _| {
        let request = state.sync_input(tex, display, precheck_error, cached);
        (state.snapshot(), request)
    });
    if let Some(request) = request {
        spawn_math_conversion(state_entity.downgrade(), request, cx);
    }

    let inline = kind == "inline";
    let selector = match &snapshot {
        MathSnapshot::Model(_) => {
            if inline {
                "lace-math-inline-rendered"
            } else {
                "lace-math-block-rendered"
            }
        }
        MathSnapshot::Pending => {
            if inline {
                "lace-math-inline-pending"
            } else {
                "lace-math-block-pending"
            }
        }
        MathSnapshot::Error => {
            if inline {
                "lace-math-inline-error"
            } else {
                "lace-math-block-error"
            }
        }
    };
    let element = match snapshot {
        MathSnapshot::Model(model) => model.layout(style),
        MathSnapshot::Pending => literal_math_pending(tex.trim(), style),
        MathSnapshot::Error => literal_math_fallback(tex.trim(), style),
    };
    (element, selector)
}

fn render_math_inline(
    context: &DocumentExtensionContext<'_>,
    inline_context: &InlineRenderContext,
    window: &mut Window,
    cx: &mut App,
) -> Option<InlineElement> {
    let data = context.data::<MathExtensionData>()?;
    let mut style = math_style_for_theme(cx, f32::from(inline_context.font_size()));
    // Follow the surrounding text style (including inversion on a filled
    // surface) while keeping the fallback color subtle.
    style.color = inline_context.text_style().color;
    style.font_family = Some(inline_context.text_style().font_family.clone());
    let (element, selector) = math_render_for_node(
        context,
        data.tex(),
        data.display(),
        &style,
        "inline",
        window,
        cx,
    );
    Some(InlineElement::new(
        div()
            .debug_selector(|| selector.into())
            .child(element),
    ))
}

fn render_math_block(
    context: &DocumentExtensionContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(data) = context.data::<MathExtensionData>() else {
        return div().child(context.text().to_string()).into_any_element();
    };
    let theme = cx.theme();
    let body_size = f32::from(theme.font_size) * 1.1;
    let style = math_style_for_theme(cx, body_size);
    let (element, selector) = math_render_for_node(
        context,
        data.tex(),
        data.display(),
        &style,
        "block",
        window,
        cx,
    );
    div()
        .w_full()
        .flex()
        .justify_center()
        .py(px(4.))
        .debug_selector(|| selector.into())
        .child(element)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_model_uses_entries_and_falls_back_to_source() {
        let data = FrontmatterData {
            raw_yaml: "title: Hi\nauthor: Lace\n".into(),
            entries: vec![
                ("title".into(), "Hi".into()),
                ("author".into(), "Lace".into()),
            ],
        };
        let card = frontmatter_card_model(&data, false);
        assert_eq!(card.entries.len(), 2);
        assert_eq!(card.hidden_count, 0);
        assert_eq!(card.entries[0], ("title".into(), "Hi".into()));

        let compact = frontmatter_card_model(
            &FrontmatterData {
                raw_yaml: String::new(),
                entries: vec![
                    ("a".into(), "1".into()),
                    ("b".into(), "2".into()),
                    ("c".into(), "3".into()),
                    ("d".into(), "4".into()),
                ],
            },
            true,
        );
        assert_eq!(compact.entries.len(), 3);
        assert_eq!(compact.hidden_count, 1);

        let invalid = FrontmatterData {
            raw_yaml: "not: [valid".into(),
            entries: Vec::new(),
        };
        let fallback = frontmatter_card_model(&invalid, true);
        assert!(fallback.entries.is_empty());
        assert_eq!(fallback.source_fallback, "not: [valid");
    }

    #[test]
    fn math_state_schedules_once_and_guards_generations() {
        let mut state = MathNodeState::new();
        assert!(matches!(state.snapshot(), MathSnapshot::Pending));
        let request = state
            .sync_input("x^2", false, None, None)
            .expect("first input schedules conversion");
        assert_eq!(request.generation, 1);
        assert!(
            state.sync_input("x^2", false, None, None).is_none(),
            "same input is not scheduled twice while in flight"
        );
        let model = convert_math_model("x^2", false).expect("model");
        assert!(state.apply_result(1, Ok(model.clone())));
        assert!(matches!(state.snapshot(), MathSnapshot::Model(_)));
        assert!(state.sync_input("x^2", false, None, None).is_none());

        // Changed input bumps the generation and discards stale results.
        let request_b = state
            .sync_input("y^2", false, None, None)
            .expect("changed input schedules conversion");
        assert_eq!(request_b.generation, 2);
        assert!(!state.apply_result(1, Ok(model.clone())));
        assert!(matches!(state.snapshot(), MathSnapshot::Pending));
        assert!(state.apply_result(2, Err(MathError::RenderFailed("bad".into()))));
        assert!(matches!(state.snapshot(), MathSnapshot::Error));

        // Precheck errors and cached models resolve immediately.
        let oversized = "x".repeat(crate::math::MAX_MATH_TEX_BYTES + 1);
        let error = precheck_math_source(&oversized).unwrap_err();
        assert!(state.sync_input(&oversized, false, Some(error), None).is_none());
        assert!(matches!(state.snapshot(), MathSnapshot::Error));

        let cached = convert_math_model("z^3", false).expect("model");
        assert!(state.sync_input("z^3", false, None, Some(cached)).is_none());
        assert!(matches!(state.snapshot(), MathSnapshot::Model(_)));
    }

    #[gpui_kit::test]
    fn math_converts_in_background_with_pending_literal_fallback(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_base::text::{TextView, TextViewState};
        use gpui_kit::{AppContext as _, Context, IntoElement, Render, Window, div};

        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });

        struct Root {
            state: Entity<TextViewState>,
            show: bool,
        }
        impl Render for Root {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let mut container = div().w(px(640.));
                if self.show {
                    container = container.child(TextView::new(&self.state));
                }
                container
            }
        }

        let source = "Inline $\\alpha_{123} + \\beta_{456}$ here.\n\n$$\\frac{17}{29}$$\n";
        let (root, cx) = cx.add_window_view(|_, cx| {
            let state = cx.new(|cx| TextViewState::markdown_mordant(source, cx));
            let extensions = crate::extension::registry_arc(false).clone();
            state.update(cx, |state, cx| state.set_document_extensions(extensions, cx));
            Root { state, show: false }
        });
        cx.run_until_parked();
        // Render the math document for the first time without ticking the
        // scheduler: the conversion is scheduled but not yet polled, so the
        // pending literal fallback must be visible.
        root.update(cx, |root, cx| {
            root.show = true;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("lace-math-inline-pending").is_some(),
            "inline math shows literal pending fallback before conversion completes"
        );
        assert!(
            cx.debug_bounds("lace-math-block-pending").is_some(),
            "block math shows literal pending fallback before conversion completes"
        );
        assert!(cx.debug_bounds("lace-math-inline-rendered").is_none());
        assert!(cx.debug_bounds("lace-math-inline-error").is_none());

        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("lace-math-inline-rendered").is_some());
        assert!(cx.debug_bounds("lace-math-block-rendered").is_some());
        assert!(cx.debug_bounds("lace-math-inline-pending").is_none());

        // Malformed TeX completes as a subtle error fallback, not pending.
        root.update(cx, |root, cx| {
            root.show = false;
            cx.notify();
        });
        let state = root.read_with(cx, |root, _| root.state.clone());
        state.update(cx, |state, cx| state.set_text("Bad $\\frac{1}{$", cx));
        cx.run_until_parked();
        root.update(cx, |root, cx| {
            root.show = true;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("lace-math-inline-pending").is_some());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("lace-math-inline-error").is_some(),
            "completed conversion failure renders literal TeX with error marker"
        );
        assert!(cx.debug_bounds("lace-math-inline-pending").is_none());
    }
}
