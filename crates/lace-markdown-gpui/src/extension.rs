//! Native renderers for the opaque extension nodes produced by the Mordant
//! backend in `gpui-base`:
//!
//! - `frontmatter` -> native metadata card (expanded in the viewer, compact in
//!   chat; invalid/empty YAML falls back to literal source);
//! - `math.block` / `math.inline` -> native MathML layout via [`crate::math`],
//!   with literal-TeX fallback;
//! - unknown opaque kinds (including `html.block`/`html.inline` when raw HTML
//!   is explicitly enabled) are left to `TextView`'s default plain/Markdown
//!   fallback, which preserves their exact source range and selectable text.
//!   No raw HTML is ever executed.

use std::sync::{Arc, LazyLock};

use gpui_base::{
    DocumentExtensionContext, DocumentExtensionRegistry, FRONTMATTER_EXTENSION_KIND,
    FrontmatterData, InlineElement, InlineRenderContext, MATH_BLOCK_EXTENSION_KIND,
    MATH_INLINE_EXTENSION_KIND, MathExtensionData,
};
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, Window, div, px};

use crate::math::{MathStyle, math_element};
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

fn render_math_inline(
    context: &DocumentExtensionContext<'_>,
    inline_context: &InlineRenderContext,
    _window: &mut Window,
    cx: &mut App,
) -> Option<InlineElement> {
    let data = context.data::<MathExtensionData>()?;
    let mut style = math_style_for_theme(cx, f32::from(inline_context.font_size()));
    // Follow the surrounding text style (including inversion on a filled
    // surface) while keeping the fallback color subtle.
    style.color = inline_context.text_style().color;
    style.font_family = Some(inline_context.text_style().font_family.clone());
    let element = math_element(data.tex(), data.display(), &style);
    Some(InlineElement::new(element))
}

fn render_math_block(
    context: &DocumentExtensionContext<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(data) = context.data::<MathExtensionData>() else {
        return div().child(context.text().to_string()).into_any_element();
    };
    let theme = cx.theme();
    let body_size = f32::from(theme.font_size) * 1.1;
    let style = math_style_for_theme(cx, body_size);
    div()
        .w_full()
        .flex()
        .justify_center()
        .py(px(4.))
        .child(math_element(data.tex(), data.display(), &style))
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
}
