//! Shared inline-code and fenced-code presentation and code-block actions.
//!
//! Both `MarkdownView` and `ChatMarkdown` build their `TextViewStyle` through
//! [`style_for_theme`], so inline code (`CodeSpan`), fenced code blocks, their
//! background, border, radius, padding, typography and selection/link colors
//! stay identical between viewer and chat. Syntax highlighting itself is left
//! to GPUI's installed highlighter (`Theme.highlight_theme`, Tree-sitter or
//! Syntect); Mordant's HTML highlighter is never called on the live path.

use std::ops::Range;

use gpui_base::text::{CodeBlock, TextViewStyle};
use gpui_kit::component::theme::{ActiveTheme as _, Theme};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, HighlightStyle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled as _, Window, div, px, relative,
};

use crate::theme::MarkdownPalette;

/// Build the shared Lace `TextViewStyle` for Markdown content from the active
/// gpui-kit/Lace theme.
///
/// This single helper is used by the viewer and chat:
/// - inline code uses [`TextViewStyle::with_inline_code`] and
///   [`TextViewStyle::with_inline_code_style`];
/// - fenced code uses [`TextViewStyle::with_code_background`] and
///   [`TextViewStyle::with_code_block`];
/// - link/selection/border/foreground colors come from Lace tokens.
pub fn style_for_theme(theme: &Theme) -> TextViewStyle {
    let palette = MarkdownPalette::from_theme(theme);
    TextViewStyle::default()
        .with_foreground(palette.foreground)
        .with_muted_foreground(palette.muted_foreground)
        .with_link(palette.link)
        .with_link_hover(palette.link_hover)
        .with_selection(palette.selection)
        .with_code_background(palette.code_background)
        .with_border(palette.border)
        .with_inline_code(inline_code_highlight(&palette))
        .with_inline_code_style(inline_code_style(&palette))
        .with_code_block(code_block_style(&palette))
        .with_dark(palette.is_dark)
}

/// Inline-code highlight used by [`style_for_theme`].
pub fn inline_code_highlight(palette: &MarkdownPalette) -> HighlightStyle {
    HighlightStyle {
        background_color: Some(palette.code_background),
        ..Default::default()
    }
}

/// Inline-code typography and box refinement used by [`style_for_theme`].
pub fn inline_code_style(palette: &MarkdownPalette) -> StyleRefinement {
    StyleRefinement::default()
        .font_family(palette.mono_font.clone())
        .text_size(palette.inline_mono_size)
        .px(px(4.))
        .py(px(1.))
        .rounded(palette.radius_small)
        .border_1()
        .border_color(palette.border)
}

/// Fenced-code block container refinement used by [`style_for_theme`].
pub fn code_block_style(palette: &MarkdownPalette) -> StyleRefinement {
    StyleRefinement::default()
        .font_family(palette.mono_font.clone())
        .text_size(palette.mono_size)
        .line_height(relative(1.6))
        .px(palette.padding_x)
        .pb(palette.padding_y)
        .rounded(palette.radius)
}

/// Exact text a fenced-code copy action should write.
///
/// It preserves the code body exactly as parsed, including a trailing newline
/// when the fenced block has one, so copy round-trips the original source body.
pub fn code_block_copy_text(block: &CodeBlock) -> SharedString {
    block.code()
}

/// Handle a click on a code block's copy control.
pub fn copy_code_block(block: &CodeBlock, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(
        code_block_copy_text(block).to_string(),
    ));
}

/// Build the default fenced-code actions: the block's language label (when
/// any) and a Copy button.
///
/// The text view hides its built-in language label when custom actions are
/// supplied, so this helper renders the label alongside Copy. A per-block wrap
/// toggle is not offered because `TextView` has no per-block wrapping opt-out:
/// code blocks already wrap with the paragraph layout (`TextViewStyle` has no
/// per-block `white_space` control).
pub fn render_code_block_actions(
    block: &CodeBlock,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let palette = MarkdownPalette::from_theme(cx.theme());
    let theme = cx.theme();
    let copy_text = code_block_copy_text(block);
    let lang = block.lang().filter(|lang| !lang.is_empty());

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(palette.muted_foreground)
        .children(lang)
        .child(
            div()
                .id("copy-code")
                .cursor_pointer()
                .px(px(6.))
                .py(px(2.))
                .rounded(theme.radius)
                .border_1()
                .border_color(palette.border)
                .bg(palette.code_background)
                .text_color(palette.muted_foreground)
                .hover(|style| style.bg(theme.secondary).text_color(theme.foreground))
                .on_click(move |_: &ClickEvent, _window, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_text.to_string()));
                })
                .child("Copy"),
        )
        .into_any_element()
}

/// A freshly built closure for [`gpui_base::TextView::code_block_actions`].
pub fn default_code_block_actions()
-> impl Fn(&CodeBlock, &mut Window, &mut App) -> AnyElement + Send + Sync + 'static {
    render_code_block_actions
}

/// Type of a fenced-code highlighter handed to `TextView`.
pub type CodeHighlighter = dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync;

/// Optional helper for hosts that want to pass the GPUI component theme's
/// highlighter explicitly. Normally leaving this unset lets `TextView` use the
/// installed `TextViewDefaults` highlighter, which follows
/// `Theme.highlight_theme`.
pub fn selected_code_block_highlighter() -> Option<std::sync::Arc<CodeHighlighter>> {
    None
}

/// Keep the `Hsla` import meaningful for downstream helpers while this module
/// stays a single import site for code presentation helpers.
pub fn code_border_color(palette: &MarkdownPalette) -> Hsla {
    palette.border
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_from_theme_has_inline_and_fenced_code_chrome() {
        let theme = Theme::default();
        let palette = MarkdownPalette::from_theme(&theme);
        let style = style_for_theme(&theme);

        assert_eq!(style.code_background(), palette.code_background);
        assert_eq!(
            style.inline_code().background_color,
            Some(palette.code_background)
        );
        let inline = style.inline_code_style();
        assert_eq!(
            inline.text.font_family.as_ref(),
            Some(&palette.mono_font),
            "inline code uses the mono typography token"
        );
        assert!(inline.corner_radii.top_left.is_some());
        assert!(inline.border_widths.left.is_some());

        let block = style.code_block();
        assert_eq!(
            block.text.font_family.as_ref(),
            Some(&palette.mono_font),
            "fenced code uses the mono typography token"
        );
        assert!(block.corner_radii.top_left.is_some());
        assert!(block.padding.left.is_some());
        assert_eq!(style.is_dark(), palette.is_dark);
    }

    #[test]
    fn copy_preserves_exact_code_and_trailing_newline() {
        let fenced = CodeBlock::from_code("let x = 1;\n", Some("rust"));
        assert_eq!(code_block_copy_text(&fenced), "let x = 1;\n");

        let no_newline = CodeBlock::from_code("fn main() {}", Some("rust"));
        assert_eq!(code_block_copy_text(&no_newline), "fn main() {}");

        let crlf = CodeBlock::from_code("a\r\nb\r\n", Some("text"));
        assert_eq!(code_block_copy_text(&crlf), "a\r\nb\r\n");

        let unknown_lang = CodeBlock::from_code("plain", None::<&str>);
        assert_eq!(code_block_copy_text(&unknown_lang), "plain");
    }
}
