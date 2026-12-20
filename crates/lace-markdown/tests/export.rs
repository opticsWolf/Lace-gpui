#![cfg(feature = "html-export")]

use lace_markdown::theme::palette::{Color, RoleStyle, SyntaxPalette};
use lace_markdown::{
    ExportErrorKind, HtmlExportOptions, LineBreakStrategy, MarkdownFeatures, RawHtmlPolicy,
    render_html,
};

fn palette_a() -> SyntaxPalette {
    let mut palette = SyntaxPalette::default();
    palette.editor.background = Color::rgb(0x12, 0x34, 0x56);
    palette.editor.foreground = Color::rgb(0xed, 0xed, 0xed);
    palette.editor.active_line = Color::rgb(0x22, 0x44, 0x66);
    palette.syntax.keyword = RoleStyle::new(Color::rgb(0xaa, 0x00, 0xbb)).with_font_weight(700);
    palette.syntax.string = RoleStyle::new(Color::rgb(0x11, 0xcc, 0x22));
    palette.syntax.function = RoleStyle::new(Color::rgb(0x33, 0x44, 0xdd));
    palette.syntax.comment = RoleStyle::new(Color::rgb(0x77, 0x88, 0x99));
    palette
}

fn palette_b() -> SyntaxPalette {
    let mut palette = palette_a();
    palette.editor.background = Color::rgb(0x65, 0x43, 0x21);
    palette.editor.foreground = Color::rgb(0xfa, 0xfa, 0xfa);
    palette.editor.active_line = Color::rgb(0x77, 0x55, 0x33);
    palette.syntax.keyword = RoleStyle::new(Color::rgb(0xcc, 0x11, 0x22));
    palette.syntax.string = RoleStyle::new(Color::rgb(0x22, 0x99, 0xaa));
    palette.syntax.function = RoleStyle::new(Color::rgb(0xff, 0x88, 0x00));
    palette
}

fn render_default(source: &str) -> String {
    render_html(source, &palette_a(), &HtmlExportOptions::default()).expect("export should succeed")
}

fn assert_contains_hex(html: &str, color: &str) {
    assert!(
        html.to_ascii_lowercase()
            .contains(&color.to_ascii_lowercase()),
        "expected palette color {color} in HTML:\n{html}"
    );
}

#[test]
fn basic_markdown_and_gfm_render_expected_html() {
    let source = r#"# Heading

Paragraph with **bold**, *em*, ~~strike~~ and [link](https://example.com).

- one
- two

- [x] done

| A | B |
|---|---|
| 1 | 2 |

```rust
fn main() {}
```
"#;
    let html = render_default(source);
    assert!(html.contains("<h1>Heading</h1>"), "{html}");
    assert!(html.contains("<strong>bold</strong>"), "{html}");
    assert!(html.contains("<em>em</em>"), "{html}");
    assert!(html.contains("<del>strike</del>"), "{html}");
    assert!(
        html.contains(r#"<a href="https://example.com">link</a>"#),
        "{html}"
    );
    assert!(html.contains("<ul>"), "{html}");
    assert!(html.contains("one"), "{html}");
    assert!(html.contains(r#"type="checkbox""#), "{html}");
    assert!(html.contains("<table>"), "{html}");
    assert!(html.contains("<th>A</th>"), "{html}");
    assert!(html.contains("<td>1</td>"), "{html}");
    assert!(html.contains("language-rust"), "{html}");
    assert!(html.contains("main"), "{html}");
}

#[test]
fn footnotes_frontmatter_and_math_render() {
    let source = r#"---
title: Demo
---

Body with note[^1] and inline $x^2$.

$$
E = mc^2
$$

[^1]: Footnote text.
"#;
    let html = render_default(source);
    // Mordant's default meta renderer consumes frontmatter without emitting it.
    assert!(!html.contains("title: Demo"), "{html}");
    assert!(
        !html.contains("Demo"),
        "frontmatter should be omitted by default:\n{html}"
    );
    assert!(html.contains("footnote-ref"), "{html}");
    assert!(html.contains("footnotes"), "{html}");
    assert!(html.contains("Footnote text"), "{html}");
    assert!(html.contains("katex"), "inline math should render:\n{html}");
    assert!(
        html.contains("katex-display"),
        "display math should render:\n{html}"
    );

    // Frontmatter disabled: the `---` block is ordinary Markdown.
    let mut no_meta = HtmlExportOptions::default();
    no_meta.features.frontmatter = false;
    let html_no_meta = render_html(source, &palette_a(), &no_meta).unwrap();
    assert!(html_no_meta.contains("Demo"), "{html_no_meta}");
    assert_ne!(html_no_meta, html);

    // Footnotes disabled: literal reference markup, no footnote section.
    let mut no_footnotes = HtmlExportOptions::default();
    no_footnotes.features.footnotes = false;
    let html_no_footnotes = render_html(source, &palette_a(), &no_footnotes).unwrap();
    assert!(!html_no_footnotes.contains("footnote-ref"));

    // Math disabled: literal `$...$`, no KaTeX output.
    let mut no_math = HtmlExportOptions::default();
    no_math.features.math = false;
    let html_no_math = render_html(source, &palette_a(), &no_math).unwrap();
    assert!(!html_no_math.contains("katex"), "{html_no_math}");
    assert!(html_no_math.contains("$x^2$"), "{html_no_math}");
}

#[test]
fn raw_html_is_escaped_by_default_and_unsafe_is_explicit_opt_in() {
    let source = "Hello <script>alert('x')</script>\n\n<div onclick=\"evil()\">block</div>\n\n[bad](javascript:alert(1))\n";
    let html = render_default(source);
    assert!(!html.contains("<script>"), "{html}");
    assert!(html.contains("&lt;script&gt;"), "{html}");
    assert!(html.contains("&lt;div"), "{html}");
    assert!(!html.contains("javascript:"), "{html}");

    let unsafe_options = HtmlExportOptions::default().with_raw_html(RawHtmlPolicy::AllowUnsafe);
    let html_unsafe = render_html(source, &palette_a(), &unsafe_options).unwrap();
    assert!(
        html_unsafe.contains("<script>alert('x')</script>"),
        "{html_unsafe}"
    );
    assert!(
        html_unsafe.contains(r#"<div onclick="evil()">block</div>"#),
        "{html_unsafe}"
    );
    assert!(html_unsafe.contains("javascript:"), "{html_unsafe}");
}

#[test]
fn code_highlighting_uses_palette_derived_theme_and_changes_with_palette() {
    let source = "```rust\nfn main() {\n    let text = \"hello\";\n}\n```\n";
    let html_a = render_html(source, &palette_a(), &HtmlExportOptions::default()).unwrap();
    let html_b = render_html(source, &palette_b(), &HtmlExportOptions::default()).unwrap();

    assert_contains_hex(&html_a, "#123456");
    assert_contains_hex(&html_a, "#aa00bb");
    assert_contains_hex(&html_b, "#654321");
    assert_contains_hex(&html_b, "#cc1122");
    assert!(!html_a.to_ascii_lowercase().contains("#654321"));
    assert!(!html_b.to_ascii_lowercase().contains("#123456"));
    assert_ne!(html_a, html_b);

    // Highlighting disabled: plain escaped code block, no inline theme styles.
    let plain = render_html(
        source,
        &palette_a(),
        &HtmlExportOptions::default().with_highlighting(false),
    )
    .unwrap();
    assert!(
        plain.contains(r#"<pre><code class="language-rust">"#),
        "{plain}"
    );
    assert!(!plain.contains("background-color:"), "{plain}");
    assert!(plain.contains("fn main()"));
}

#[test]
fn unknown_language_degrades_safely() {
    let source = "```notalang\n<tag> & stuff\n```\n";
    let html = render_default(source);
    assert!(html.contains("language-notalang"), "{html}");
    assert!(html.contains("&lt;tag&gt; &amp; stuff"), "{html}");
    assert!(html.contains("<pre"), "{html}");
}

#[test]
fn cjk_line_break_strategy_changes_soft_break_output() {
    let source = "汉语\n测试\n";
    let default_html = render_default(source);
    assert!(default_html.contains("汉语测试"), "{default_html}");

    let none_html = render_html(
        source,
        &palette_a(),
        &HtmlExportOptions::default().with_line_break_strategy(LineBreakStrategy::None),
    )
    .unwrap();
    assert!(none_html.contains("汉语\n测试"), "{none_html}");
    assert_ne!(none_html, default_html);

    let simple_html = render_html(
        source,
        &palette_a(),
        &HtmlExportOptions::default().with_line_break_strategy(LineBreakStrategy::SimpleEastAsian),
    )
    .unwrap();
    assert!(simple_html.contains("汉语测试"), "{simple_html}");

    // CSS Text 3 removes a break next to U+200B; SimpleEastAsian keeps it.
    let zero_width_source = "汉\u{200B}\n字\n";
    let css = render_html(
        zero_width_source,
        &palette_a(),
        &HtmlExportOptions::default().with_line_break_strategy(LineBreakStrategy::CssText3),
    )
    .unwrap();
    let simple = render_html(
        zero_width_source,
        &palette_a(),
        &HtmlExportOptions::default().with_line_break_strategy(LineBreakStrategy::SimpleEastAsian),
    )
    .unwrap();
    assert!(css.contains("汉\u{200B}字"), "{css}");
    assert!(simple.contains("汉\u{200B}\n字"), "{simple}");
}

#[test]
fn engine_toggles_work() {
    let code = "```rust\nfn main() {}\n```\n";
    let plain = render_html(
        code,
        &palette_a(),
        &HtmlExportOptions::default().with_highlighting(false),
    )
    .unwrap();
    let highlighted = render_html(code, &palette_a(), &HtmlExportOptions::default()).unwrap();
    assert!(!plain.contains("background-color:"));
    assert!(highlighted.contains("background-color:"));

    let table = "| A | B |\n|---|---|\n| 1 | 2 |\n";
    let with_gfm = render_default(table);
    let no_gfm = render_html(
        table,
        &palette_a(),
        &HtmlExportOptions::default().with_features(MarkdownFeatures::default().with_gfm(false)),
    )
    .unwrap();
    assert!(with_gfm.contains("<table>"));
    assert!(!no_gfm.contains("<table>"));

    let url = "Visit https://example.com and ftp://example.com.\n";
    let linkify_off = render_default(url);
    let linkify_on = render_html(
        url,
        &palette_a(),
        &HtmlExportOptions::default().with_features(MarkdownFeatures::default().with_linkify(true)),
    )
    .unwrap();
    assert!(!linkify_off.contains("<a href"), "{linkify_off}");
    assert!(
        linkify_on.contains(r#"<a href="https://example.com""#),
        "{linkify_on}"
    );
    assert!(
        !linkify_on.contains(r#"href="ftp://"#),
        "ftp is outside the safe linkify protocol allowlist:\n{linkify_on}"
    );

    // Math engine disabled must keep both inline math and ```math fences as
    // literal/code output even while highlighting is enabled.
    let math = "Inline $x^2$.\n\n```math\nE = mc^2\n```\n";
    let math_on = render_default(math);
    let math_off = render_html(
        math,
        &palette_a(),
        &HtmlExportOptions::default().with_features(MarkdownFeatures::default().with_math(false)),
    )
    .unwrap();
    assert!(math_on.contains("katex"), "{math_on}");
    assert!(!math_off.contains("katex"), "{math_off}");
    assert!(math_off.contains("$x^2$"), "{math_off}");
    assert!(math_off.contains("language-math"), "{math_off}");
}

#[test]
fn mermaid_fence_export_respects_diagram_toggle() {
    let source = "```mermaid\nflowchart TD\n    A[Start] --> B[End]\n```\n";
    let with_diagrams = render_default(source);
    assert!(
        with_diagrams.contains(r#"<div class="mermaid">"#),
        "{with_diagrams}"
    );
    assert!(with_diagrams.contains("<svg"), "{with_diagrams}");
    assert!(with_diagrams.contains("</svg>"), "{with_diagrams}");
    assert_eq!(
        with_diagrams.matches("<div").count(),
        with_diagrams.matches("</div>").count(),
        "diagram div must be balanced:\n{with_diagrams}"
    );

    let without_diagrams = render_html(
        source,
        &palette_a(),
        &HtmlExportOptions::default().with_diagrams(false),
    )
    .unwrap();
    assert!(
        without_diagrams.contains("language-mermaid"),
        "{without_diagrams}"
    );
    assert!(!without_diagrams.contains(r#"<div class="mermaid">"#));
    assert!(!without_diagrams.contains("<svg"));
    assert!(without_diagrams.contains("flowchart TD"));

    // Invalid Mermaid falls back to readable escaped source, never a panic.
    let invalid_source = "```mermaid\nnot a mermaid diagram\n```\n";
    let invalid = render_default(invalid_source);
    assert!(invalid.contains(r#"<pre class="mermaid">"#), "{invalid}");
    assert!(invalid.contains("not a mermaid diagram"), "{invalid}");
    assert!(!invalid.contains(r#"<div class="mermaid">"#));
}

#[test]
fn invalid_and_edge_inputs_do_not_panic() {
    for source in [
        "",
        "   \n\t\n",
        "#",
        "````\nunclosed fence",
        "| broken | table\n|---|\n",
        "$$\nunclosed math\n",
        "---\nunclosed: frontmatter\n",
        "&[".repeat(256).as_str(),
        "> ".repeat(32).as_str(),
        &"# Heading\n\n".repeat(200),
    ] {
        let result = render_html(source, &palette_a(), &HtmlExportOptions::default());
        match result {
            Ok(_) => {}
            Err(error) => {
                assert!(
                    matches!(
                        error.kind(),
                        ExportErrorKind::Panic | ExportErrorKind::Limit
                    ),
                    "unexpected export error: {error:?}"
                );
                assert!(!error.to_string().is_empty());
            }
        }
    }

    let too_deep = render_html(
        &"> ".repeat(1024),
        &palette_a(),
        &HtmlExportOptions::default(),
    );
    assert_eq!(
        too_deep
            .expect_err("pathological nesting is rejected")
            .kind(),
        ExportErrorKind::Limit
    );
}

#[test]
fn public_render_signature_is_lace_owned() {
    let render: fn(
        &str,
        &SyntaxPalette,
        &HtmlExportOptions,
    ) -> Result<String, lace_markdown::ExportError> = render_html;
    assert!(render("# Hi\n", &palette_a(), &HtmlExportOptions::default()).is_ok());
}
