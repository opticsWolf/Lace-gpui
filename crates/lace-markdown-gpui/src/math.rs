//! Native GPUI presentation of Mordant's MathML output.
//!
//! Mordant (through `katex-rs`) converts TeX to MathML markup. This module
//! parses that markup safely with `roxmltree`, rejects `<merror>`/unsupported
//! elements, and lays out common MathML constructs as themed GPUI elements.
//! Anything malformed or unsupported falls back to literal TeX with a subtle
//! error marker; no HTML/CSS/JavaScript or webview is involved.
//!
//! The initial layout approach is adapted from Scrim's native MathML preview
//! (`apps/scrim-gpui/src/preview/math.rs`) and tuned for Lace's typography and
//! theme colors.

use std::panic::AssertUnwindSafe;

use gpui_kit::{
    AnyElement, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div, px,
};
use roxmltree::{Document, Node as XmlNode};

/// Why a TeX expression could not be laid out as MathML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathError {
    /// The TeX source was empty or whitespace only.
    EmptySource,
    /// Mordant's MathML renderer returned an error.
    RenderFailed(String),
    /// Mordant returned markup that was not valid XML.
    InvalidMathMl(String),
    /// The parsed markup has no `<math>` element (for example KaTeX returned
    /// its `<span class="katex-error">` fallback).
    MissingMathElement,
    /// The MathML contains `<merror>`.
    Merror,
    /// The MathML contains an element this native layout does not support.
    UnsupportedElement(String),
    /// The third-party renderer panicked; handled defensively.
    Panicked,
}

/// Testable result of attempting to render TeX to MathML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathRenderStatus {
    Rendered { mathml: String },
    Fallback { tex: String, error: MathError },
}

/// Typography/color inputs for native math layout.
#[derive(Clone, Debug)]
pub struct MathStyle {
    pub size: f32,
    pub color: Hsla,
    pub fallback_color: Hsla,
    /// Font family used for math glyphs; falls back to the surrounding font
    /// when `None`.
    pub font_family: Option<SharedString>,
}

impl MathStyle {
    pub fn new(size: f32, color: Hsla, fallback_color: Hsla) -> Self {
        Self {
            size,
            color,
            fallback_color,
            font_family: None,
        }
    }

    pub fn with_font_family(mut self, font_family: impl Into<SharedString>) -> Self {
        self.font_family = Some(font_family.into());
        self
    }
}

/// MathML element names emitted by katex-rs 0.4.1 plus common standard
/// wrappers. Unknown names trigger the readable TeX fallback rather than being
/// guessed at.
const SUPPORTED_ELEMENTS: &[&str] = &[
    "math",
    "semantics",
    "annotation",
    "annotation-xml",
    "mrow",
    "mi",
    "mn",
    "mo",
    "mtext",
    "ms",
    "mspace",
    "mfrac",
    "msqrt",
    "mroot",
    "msub",
    "msup",
    "msubsup",
    "munder",
    "mover",
    "munderover",
    "mmultiscripts",
    "mprescripts",
    "none",
    "mtable",
    "mtr",
    "mlabeledtr",
    "mtd",
    "menclose",
    "mstyle",
    "mpadded",
    "mphantom",
    "mglyph",
    "mfenced",
    "maction",
    "merror",
];

/// Whether `tag` is handled by the native layout engine.
pub fn is_supported_element(tag: &str) -> bool {
    SUPPORTED_ELEMENTS.contains(&tag)
}

/// Render TeX via Mordant and return validated MathML.
///
/// The result is cached inside `mordant::math` itself; this function only adds
/// panic protection, XML/MathML validation and error classification.
pub fn render_mathml_for_tex(tex: &str, display: bool) -> Result<String, MathError> {
    let tex = tex.trim();
    if tex.is_empty() {
        return Err(MathError::EmptySource);
    }

    let rendered = std::panic::catch_unwind(AssertUnwindSafe(|| {
        mordant::math::render_math(tex, display, "mathml")
    }))
    .map_err(|_| MathError::Panicked)?;

    let markup = match rendered {
        Ok(markup) => markup.to_string(),
        Err(error) => return Err(MathError::RenderFailed(error)),
    };

    validate_mathml(&markup)?;
    Ok(markup)
}

/// Classify how TeX will be presented.
pub fn math_render_status(tex: &str, display: bool) -> MathRenderStatus {
    match render_mathml_for_tex(tex, display) {
        Ok(mathml) => MathRenderStatus::Rendered { mathml },
        Err(error) => MathRenderStatus::Fallback {
            tex: tex.trim().to_string(),
            error,
        },
    }
}

/// Parse and validate MathML safely.
///
/// Rejects non-XML, markup without `<math>`, `<merror>` and unsupported
/// elements.
pub fn validate_mathml(mathml: &str) -> Result<(), MathError> {
    let document =
        Document::parse(mathml).map_err(|error| MathError::InvalidMathMl(error.to_string()))?;
    let math = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "math")
        .ok_or(MathError::MissingMathElement)?;

    for node in math.descendants().filter(XmlNode::is_element) {
        let name = node.tag_name().name();
        if name == "merror" {
            return Err(MathError::Merror);
        }
        if !is_supported_element(name) {
            return Err(MathError::UnsupportedElement(name.to_string()));
        }
    }
    Ok(())
}

/// Element tag names in a MathML document, in document order.
///
/// Exposed for tests and diagnostics; validates the markup first.
pub fn mathml_element_names(mathml: &str) -> Result<Vec<String>, MathError> {
    validate_mathml(mathml)?;
    let document =
        Document::parse(mathml).map_err(|error| MathError::InvalidMathMl(error.to_string()))?;
    Ok(document
        .descendants()
        .filter(XmlNode::is_element)
        .map(|node| node.tag_name().name().to_string())
        .collect())
}

/// Lay out the math in `tex` natively, or return a subtle literal-TeX fallback.
pub fn math_element(tex: &str, display: bool, style: &MathStyle) -> AnyElement {
    match render_mathml_for_tex(tex, display) {
        Ok(mathml) => mathml_element(&mathml, style)
            .unwrap_or_else(|| literal_math_fallback(tex.trim(), style)),
        Err(_) => literal_math_fallback(tex.trim(), style),
    }
}

/// Lay out validated MathML natively. Returns `None` if parsing fails.
pub fn mathml_element(mathml: &str, style: &MathStyle) -> Option<AnyElement> {
    validate_mathml(mathml).ok()?;
    let document = Document::parse(mathml).ok()?;
    let math = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "math")?;
    Some(layout_node(math, style))
}

/// Literal TeX rendering used when MathML rendering/validation fails.
///
/// The text remains readable and copyable through the enclosing node's source
/// fallback; a single subtle warning glyph and error-colored underline mark
/// that the formula could not be typeset without flashing a large error box.
pub fn literal_math_fallback(tex: &str, style: &MathStyle) -> AnyElement {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(3.))
        .text_size(px(style.size))
        .text_color(style.color);
    if let Some(font) = &style.font_family {
        row = row.font_family(font.clone());
    }
    row.child(
        div()
            .text_size(px((style.size * 0.75).max(9.)))
            .text_color(style.fallback_color)
            .child("\u{26a0}"),
    )
    .child(
        div()
            .border_b_1()
            .border_color(style.fallback_color)
            .child(tex.to_string()),
    )
    .into_any_element()
}

fn math_row(size: f32, color: Hsla, font_family: Option<&SharedString>) -> gpui_kit::Div {
    let mut row = div()
        .flex()
        .items_center()
        .text_size(px(size))
        .text_color(color);
    if let Some(font) = font_family {
        row = row.font_family(font.clone());
    }
    row
}

fn math_column() -> gpui_kit::Div {
    div().flex().flex_col().items_center()
}

fn layout_node(node: XmlNode<'_, '_>, style: &MathStyle) -> AnyElement {
    let size = style.size;
    let color = style.color;
    let font = style.font_family.as_ref();
    let name = node.tag_name().name();
    let mut children = node
        .children()
        .filter(XmlNode::is_element)
        .filter(|child| !matches!(child.tag_name().name(), "annotation" | "annotation-xml"));
    let small = size * 0.72;
    let empty = || div().into_any_element();
    let item = |child, size| {
        layout_node(
            child,
            &MathStyle {
                size,
                ..style.clone()
            },
        )
    };

    if matches!(
        name,
        "annotation" | "annotation-xml" | "none" | "mprescripts"
    ) {
        return div().into_any_element();
    }

    match name {
        "math" | "mrow" | "mstyle" | "mpadded" | "mphantom" | "mmultiscripts" | "maction"
        | "mfenced" => math_row(size, color, font)
            .children(children.map(|child| item(child, size)))
            .into_any_element(),
        "semantics" => {
            // Presentation MathML is the first child; annotations describe the
            // source. Our filter above already drops annotations.
            let first = children.next();
            match first {
                Some(child) => item(child, size),
                None => math_row(size, color, font).into_any_element(),
            }
        }
        "mi" | "mn" | "mo" | "mtext" | "ms" => {
            let text = node.text().unwrap_or_default().to_owned();
            let italic = name == "mi"
                && text.chars().count() == 1
                && node.attribute("mathvariant") != Some("normal");
            let mut token = math_row(size, color, font).child(text);
            if italic {
                token = token.italic();
            }
            if name == "mo" {
                token = token.px(px(size * 0.07));
            }
            token.into_any_element()
        }
        "mglyph" => {
            let alt = node.attribute("alt").unwrap_or_default().to_owned();
            math_row(size, color, font).child(alt).into_any_element()
        }
        "menclose" => math_row(size, color, font)
            .border_1()
            .border_color(color)
            .px(px(2.))
            .children(children.map(|child| item(child, size)))
            .into_any_element(),
        "mfrac" => {
            let numerator = children
                .next()
                .map(|child| item(child, size * 0.84))
                .unwrap_or_else(empty);
            let denominator = children
                .next()
                .map(|child| item(child, size * 0.84))
                .unwrap_or_else(empty);
            let mut fraction = math_column()
                .gap(px(1.))
                .child(div().px(px(3.)).child(numerator));
            if node.attribute("linethickness") != Some("0px") {
                fraction = fraction.child(div().w_full().h(px(1.)).bg(color));
            }
            fraction
                .child(div().px(px(3.)).child(denominator))
                .into_any_element()
        }
        "msqrt" | "mroot" => {
            let mut radical = math_row(size, color, font);
            let radicand = if name == "mroot" {
                let base = children
                    .next()
                    .map(|child| item(child, size))
                    .unwrap_or_else(empty);
                if let Some(index) = children.next() {
                    radical = radical.child(math_column().child(item(index, small)));
                }
                base
            } else {
                math_row(size, color, font)
                    .children(children.map(|child| item(child, size)))
                    .into_any_element()
            };
            radical
                .child(
                    math_row(size, color, font)
                        .text_size(px(size * 1.2))
                        .child("\u{221a}"),
                )
                .child(
                    div()
                        .border_t_1()
                        .border_color(color)
                        .pr(px(2.))
                        .child(radicand),
                )
                .into_any_element()
        }
        "msub" | "msup" | "msubsup" => {
            let base = children
                .next()
                .map(|child| item(child, size))
                .unwrap_or_else(empty);
            let mut scripts = div().flex().flex_col().items_start();
            let first = children.next();
            let second = children.next();
            if let Some(sup) = if name == "msup" { first } else { second } {
                scripts = scripts.child(item(sup, small));
            }
            if let Some(sub) = first.filter(|_| name != "msup") {
                scripts = scripts.child(item(sub, small));
            }
            let expression = math_row(size, color, font).child(base);
            match name {
                "msub" => expression.child(scripts.self_end()),
                "msup" => expression.child(scripts.self_start()),
                _ => expression.child(scripts),
            }
            .min_h(px(size * 1.35))
            .into_any_element()
        }
        "munder" | "mover" | "munderover" => {
            let base = children
                .next()
                .map(|child| item(child, size))
                .unwrap_or_else(empty);
            let first = children.next();
            let upper = if name == "mover" {
                first
            } else {
                children.next()
            };
            let mut stack = math_column();
            if let Some(upper) = upper {
                stack = stack.child(item(upper, small));
            }
            stack = stack.child(base);
            if let Some(lower) = first.filter(|_| name != "mover") {
                stack = stack.child(item(lower, small));
            }
            stack.into_any_element()
        }
        "mtable" => {
            let rows: Vec<Vec<_>> = children
                .map(|row| {
                    row.children()
                        .filter(XmlNode::is_element)
                        .collect::<Vec<_>>()
                })
                .collect();
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            math_row(size, color, font)
                .gap(px(size * 0.55))
                .children((0..columns).map(|index| {
                    math_column().gap(px(2.)).children(rows.iter().map(|row| {
                        div()
                            .min_h(px(size))
                            .children(row.get(index).map(|node| item(*node, size)))
                    }))
                }))
                .into_any_element()
        }
        "mtr" | "mlabeledtr" | "mtd" => math_row(size, color, font)
            .gap(px(size * 0.55))
            .children(children.map(|child| item(child, size)))
            .into_any_element(),
        "mspace" => {
            let width = node
                .attribute("width")
                .and_then(|width| width.strip_suffix("em"))
                .and_then(|width| width.parse::<f32>().ok())
                .unwrap_or(0.15);
            div()
                .w(px(width.clamp(0., 4.) * size))
                .h(px(size * 0.6))
                .into_any_element()
        }
        _ => math_row(size, color, font)
            .children(children.map(|child| item(child, size)))
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::black;

    fn style() -> MathStyle {
        MathStyle::new(16., black(), black())
    }

    #[test]
    fn inline_and_display_math_render_to_mathml() {
        let inline = render_mathml_for_tex("x^2 + y_i", false).expect("inline mathml");
        assert!(inline.contains("<math"), "{inline}");
        assert!(inline.contains("<msup"), "{inline}");
        assert!(inline.contains("<msub"), "{inline}");

        let display = render_mathml_for_tex(r"\frac{1}{2}", true).expect("display mathml");
        assert!(display.contains("<math"), "{display}");
        assert!(display.contains("display=\"block\""), "{display}");
        assert!(display.contains("<mfrac"), "{display}");

        let status = math_render_status(r"\sqrt{2}", false);
        assert!(matches!(status, MathRenderStatus::Rendered { .. }));
    }

    #[test]
    fn malformed_tex_and_merror_fall_back() {
        assert!(matches!(
            render_mathml_for_tex("", false),
            Err(MathError::EmptySource)
        ));

        let malformed = math_render_status(r"\frac{1}{", false);
        assert!(
            matches!(malformed, MathRenderStatus::Fallback { ref tex, .. } if tex == r"\frac{1}{"),
            "{malformed:?}"
        );

        assert_eq!(
            validate_mathml(
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><merror><mtext>bad</mtext></merror></math>"#
            ),
            Err(MathError::Merror)
        );
        assert_eq!(
            validate_mathml("<math><mrow><mi>x</mi></mrow></math>"),
            Ok(())
        );
        assert!(matches!(
            validate_mathml("<math><unknown/></math>"),
            Err(MathError::UnsupportedElement(_))
        ));
        assert_eq!(
            validate_mathml(r#"<span class="katex-error">bad</span>"#),
            Err(MathError::MissingMathElement)
        );
    }

    fn math_nodes_in(source: &str) -> Vec<(String, bool)> {
        use mordant::ast::{Arena, KindData, NodeRef};
        use mordant::math::{MathData, MathParserOptions, math_parser_extension};
        use mordant::parser::{Options, Parser, ParserExtension as _};
        use mordant::text::BasicReader;

        fn walk(arena: &Arena, node_ref: NodeRef, found: &mut Vec<(String, bool)>) {
            let node = &arena[node_ref];
            if let KindData::Extension(data) = node.kind_data()
                && let Some(math) = data.as_any().downcast_ref::<MathData>()
            {
                found.push((math.latex().to_string(), math.display()));
            }
            for child in node.children(arena) {
                walk(arena, child, found);
            }
        }

        let extension = mordant::parser::parser_extension(move |parser: &mut Parser| {
            math_parser_extension(MathParserOptions::default()).apply(parser);
        });
        let parser = Parser::with_extensions(Options::default(), extension);
        let mut reader = BasicReader::new(source);
        let (arena, root) = parser.parse(&mut reader);
        let mut found = Vec::new();
        walk(&arena, root, &mut found);
        found
    }

    #[test]
    fn currency_prose_and_escaped_dollars_stay_text() {
        assert!(math_nodes_in("$5 and $10").is_empty());
        assert!(math_nodes_in(r"$5 and $10.").is_empty());
        assert!(math_nodes_in(r"Cost \$5 and \$10.").is_empty());
        assert!(math_nodes_in("$5").is_empty());

        let math = math_nodes_in("Inline $x^2$ done.");
        assert_eq!(math, vec![("x^2".to_string(), false)]);

        let display = math_nodes_in("$$\\frac{1}{2}$$");
        assert_eq!(display, vec![("\\frac{1}{2}".to_string(), true)]);
    }

    #[gpui_kit::test]
    fn currency_prose_and_escaped_dollars_render_as_text_in_text_view(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_base::text::{MarkdownBackend, MordantOptions, TextViewState};
        use gpui_kit::AppContext as _;

        cx.update(gpui_base::init);
        for (source, expected) in [
            ("$5 and $10", "$5 and $10"),
            (r"Cost \$5 and \$10.", "Cost $5 and $10."),
        ] {
            let state = cx.update(|cx| {
                cx.new(|cx| {
                    TextViewState::markdown_with_backend(
                        source,
                        MarkdownBackend::Mordant,
                        MordantOptions::default(),
                        cx,
                    )
                })
            });
            cx.run_until_parked();
            state.read_with(cx, |state, _| {
                let rendered = state.rendered_text();
                assert_eq!(rendered.source(), source);
                assert_eq!(rendered.as_str().trim_end(), expected);
            });
        }
    }

    #[test]
    fn basic_layout_mapping_covers_common_constructs() {
        let fraction = render_mathml_for_tex(r"\frac{a}{b}", false).unwrap();
        let fraction_tags = mathml_element_names(&fraction).unwrap();
        assert!(fraction_tags.contains(&"mfrac".to_string()));
        assert!(fraction_tags.contains(&"mi".to_string()));

        let root = render_mathml_for_tex(r"\sqrt{x}", false).unwrap();
        assert!(
            mathml_element_names(&root)
                .unwrap()
                .contains(&"msqrt".to_string())
        );

        let script = render_mathml_for_tex(r"x_a^b", false).unwrap();
        assert!(
            mathml_element_names(&script)
                .unwrap()
                .contains(&"msubsup".to_string())
        );

        let matrix =
            render_mathml_for_tex(r"\begin{matrix}a & b\\ c & d\end{matrix}", true).unwrap();
        let matrix_tags = mathml_element_names(&matrix).unwrap();
        assert!(matrix_tags.contains(&"mtable".to_string()));
        assert!(matrix_tags.contains(&"mtr".to_string()));
        assert!(matrix_tags.contains(&"mtd".to_string()));

        // Building the native element does not panic for supported and
        // fallback inputs.
        let _ = math_element(r"\frac{a}{b}", false, &style());
        let _ = math_element(r"\frac{1}{", false, &style());
    }
}
