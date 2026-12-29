#![cfg(feature = "html-export")]

use lace_markdown::theme::palette::{Color, RoleStyle, SyntaxPalette};
use lace_markdown::{
    ExportErrorKind, HtmlExportOptions, LineBreakStrategy, MarkdownFeatures, MediaPolicy,
    RawHtmlPolicy, render_html,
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
    // RawHtmlPolicy::AllowUnsafe does not silently bypass MediaPolicy for
    // parsed Markdown links; the `javascript:` Markdown link stays neutralized.
    assert!(
        !html_unsafe.contains(r#"href="javascript:"#),
        "{html_unsafe}"
    );
    assert!(html_unsafe.contains("bad"), "{html_unsafe}");

    // Explicit trusted media policy is required to emit the Markdown link.
    let trusted_unsafe = HtmlExportOptions::default()
        .with_raw_html(RawHtmlPolicy::AllowUnsafe)
        .with_media_policy(MediaPolicy::trusted());
    let html_trusted_unsafe = render_html(source, &palette_a(), &trusted_unsafe).unwrap();
    assert!(
        html_trusted_unsafe.contains(r#"href="javascript:"#),
        "{html_trusted_unsafe}"
    );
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
fn media_policy_default_blocks_unsafe_links_and_images() {
    let source = "[web](https://example.com) [http](http://example.com/a) [mail](mailto:user@example.com) [sec](#section) [rel](docs/guide.md) [ftp](ftp://example.com/archive) [js](javascript:alert(1)) [jsent](java&#x73;cript:alert(1)) [data](data:text/html,hi) [file](file:///secret.txt)\n\n![ok](https://example.com/a.png) ![http](http://example.com/a.png) ![relimg](images/a.png) ![ftpimg](ftp://example.com/a.png) ![dataimg](data:image/png;base64,AAAA) ![fileimg](file:///secret.png)\n";
    let html = render_default(source);
    assert!(
        html.contains(r#"<a href="https://example.com">web</a>"#),
        "{html}"
    );
    assert!(
        html.contains(r#"<a href="http://example.com/a">http</a>"#),
        "{html}"
    );
    assert!(
        html.contains(r#"<a href="mailto:user@example.com">mail</a>"#),
        "{html}"
    );
    assert!(html.contains(r##"<a href="#section">sec</a>"##), "{html}");
    assert!(
        html.contains(r#"<img src="https://example.com/a.png" alt="ok""#),
        "{html}"
    );
    assert!(
        html.contains(r#"<img src="http://example.com/a.png" alt="http""#),
        "{html}"
    );
    assert!(!html.contains(r#"<a href="">"#), "{html}");
    for blocked in [
        "docs/guide.md",
        "ftp://",
        "javascript:",
        "data:",
        "file:///secret",
        "images/a.png",
    ] {
        assert!(
            !html.contains(blocked),
            "blocked destination `{blocked}` leaked into HTML:\n{html}"
        );
    }
    // Link text and image alt text remain visible when destinations are
    // neutralized.
    for text in [
        "rel", "ftp", "js", "jsent", "data", "file", "relimg", "ftpimg", "dataimg", "fileimg",
    ] {
        assert!(
            html.contains(text),
            "expected visible text `{text}`:\n{html}"
        );
    }
}

#[test]
fn media_policy_custom_and_trusted_allow_selected_destinations() {
    let source = "[ftp](ftp://example.com/archive) [rel](docs/guide.md) ![data](data:image/png;base64,AAAA) ![relimg](images/a.png)\n";
    let custom = MediaPolicy::default()
        .allow_link_scheme("ftp")
        .allow_relative_links(true)
        .allow_image_scheme("data")
        .allow_relative_images(true);
    let html = render_html(
        source,
        &palette_a(),
        &HtmlExportOptions::default().with_media_policy(custom),
    )
    .unwrap();
    assert!(
        html.contains(r#"<a href="ftp://example.com/archive">ftp</a>"#),
        "{html}"
    );
    assert!(
        html.contains(r#"<a href="docs/guide.md">rel</a>"#),
        "{html}"
    );
    assert!(html.contains(r#"<img src="data:image/"#), "{html}");
    assert!(html.contains(r#"<img src="images/a.png""#), "{html}");

    let trusted = render_html(
        source,
        &palette_a(),
        &HtmlExportOptions::default().with_trusted_media(true),
    )
    .unwrap();
    assert!(trusted.contains(r#"<a href="ftp://example.com/archive">ftp</a>"#));
    assert!(trusted.contains(r#"<a href="docs/guide.md">rel</a>"#));
    assert!(trusted.contains(r#"<img src="data:image/"#));
    assert!(trusted.contains(r#"<img src="images/a.png""#));

    // The same policy also applies to reference links, autolinks and GFM
    // linkify links.
    let reference =
        "[ref][id] <ftp://example.com/x> <https://example.com/y>\n\n[id]: ftp://example.com/ref\n";
    let html = render_default(reference);
    assert!(!html.contains(r#"href="ftp"#), "{html}");
    assert!(
        html.contains(r#"<a href="https://example.com/y">https://example.com/y</a>"#),
        "{html}"
    );
    assert!(html.contains("ref"), "{html}");
    assert!(html.contains("ftp://example.com/x"), "{html}");
}

#[test]
fn unclosed_frontmatter_preserves_document_body() {
    let unclosed = "---\ntitle: Draft\n\n# Body\n\nparagraph\n";
    let html = render_default(unclosed);
    assert!(html.contains("<h1>Body</h1>"), "{html}");
    assert!(html.contains("paragraph"), "{html}");
    assert!(html.contains("title: Draft"), "{html}");
    assert!(!html.contains("Error parsing YAML"), "{html}");

    // With frontmatter disabled the same body is preserved too.
    let disabled = render_html(
        unclosed,
        &palette_a(),
        &HtmlExportOptions::default()
            .with_features(MarkdownFeatures::default().with_frontmatter(false)),
    )
    .unwrap();
    assert!(disabled.contains("<h1>Body</h1>"), "{disabled}");
    assert!(disabled.contains("paragraph"), "{disabled}");

    // No closing delimiter variant as well.
    let no_close = "---\ntitle: Draft\n# Body\n";
    let html = render_default(no_close);
    assert!(html.contains("<h1>Body</h1>"), "{html}");
    assert!(html.contains("title: Draft"), "{html}");

    // CRLF variants.
    let crlf_unclosed = "---\r\ntitle: Draft\r\n\r\n# Body\r\n\r\nparagraph\r\n";
    let html = render_default(crlf_unclosed);
    assert!(html.contains("<h1>Body</h1>"), "{html}");
    assert!(html.contains("paragraph"), "{html}");
    assert!(html.contains("title: Draft"), "{html}");
}

#[test]
fn closed_frontmatter_behaviour_matches_native_eligibility() {
    // Valid closed frontmatter is consumed and hidden.
    let closed = "---\ntitle: Demo\n---\n\n# Body\n\nparagraph\n";
    let html = render_default(closed);
    assert!(html.contains("<h1>Body</h1>"), "{html}");
    assert!(html.contains("paragraph"), "{html}");
    assert!(!html.contains("title: Demo"), "{html}");

    // Frontmatter disabled preserves the source as ordinary Markdown.
    let disabled = render_html(
        closed,
        &palette_a(),
        &HtmlExportOptions::default()
            .with_features(MarkdownFeatures::default().with_frontmatter(false)),
    )
    .unwrap();
    assert!(disabled.contains("title: Demo"), "{disabled}");
    assert!(disabled.contains("Body"), "{disabled}");

    // CRLF valid closed frontmatter is also consumed.
    let closed_crlf = "---\r\ntitle: Demo\r\n---\r\n\r\n# Body\r\n";
    let html = render_default(closed_crlf);
    assert!(html.contains("<h1>Body</h1>"), "{html}");
    assert!(!html.contains("title: Demo"), "{html}");

    // Empty, degenerate and non-YAML closed blocks do not register metadata;
    // the body survives in each case.
    for source in [
        "---\n\n---\n\n# Body\n\nparagraph\n",
        "---\n---\n\n# Body\n\nparagraph\n",
        "---\nplain text\n---\n\n# Body\n\nparagraph\n",
    ] {
        let html = render_default(source);
        assert!(html.contains("<h1>Body</h1>"), "{source:?} => {html}");
        assert!(html.contains("paragraph"), "{source:?} => {html}");
        assert!(
            !html.contains("Error parsing YAML metadata"),
            "{source:?} => {html}"
        );
    }
    let non_yaml = render_default("---\nplain text\n---\n\n# Body\n");
    assert!(non_yaml.contains("plain text"), "{non_yaml}");

    // Closed but invalid frontmatter (YAML that is not a mapping) is still
    // consumed as frontmatter; the body is preserved and the synthetic error
    // comment is escaped.
    let invalid_closed = "---\n- item\n---\n\n# Body\n\nparagraph\n";
    let html = render_default(invalid_closed);
    assert!(html.contains("<h1>Body</h1>"), "{html}");
    assert!(html.contains("paragraph"), "{html}");
    assert!(
        html.contains("&lt;!-- YAML metadata must be a mapping"),
        "{html}"
    );
    assert!(!html.contains("- item"), "{html}");
}

#[test]
fn bare_cr_frontmatter_is_not_consumed_or_hidden() {
    let bare = "---\rtitle: Draft\r---\r\r# Body\r";
    let html = render_default(bare);
    assert!(!html.contains("YAML metadata"), "{html}");
    assert!(html.contains("title: Draft"), "{html}");
    assert!(html.contains("Body"), "{html}");

    // Mixed CR/CRLF where the closing delimiter only has a bare CR before it
    // must not be treated as closed frontmatter and hidden.
    let no_body = "---\ntitle: Draft\r---\n";
    let html = render_default(no_body);
    assert!(!html.contains("YAML metadata"), "{html}");
    assert!(html.contains("title: Draft"), "{html}");

    let mixed = "---\r\ntitle: Draft\r---\r\n\r\n# Body\r\n";
    let html = render_default(mixed);
    assert!(!html.contains("YAML metadata"), "{html}");
    assert!(html.contains("title: Draft"), "{html}");
    assert!(html.contains("<h1>Body</h1>"), "{html}");

    // LF/CRLF closed frontmatter still consumes metadata and renders body.
    let closed = "---\r\ntitle: Draft\r\n---\r\n\r\n# Body\r\n";
    let html = render_default(closed);
    assert!(!html.contains("title: Draft"), "{html}");
    assert!(html.contains("<h1>Body</h1>"), "{html}");
}

#[test]
fn destinations_use_single_pass_decoding_for_policy_and_output() {
    let source = "[escaped](https://example.com/?q=\\&amp;x=1) [entity](https://example.com/?a=1&amp;b=2) [numeric](https://example.com/?c=&#49;)\n";
    let html = render_default(source);
    // `\&amp;` decodes once to the literal text `&amp;`, not to `&`; the
    // canonical decoded destination is then URL-escaped and HTML-escaped once
    // (`;` is percent-encoded by Mordant's URL escaper).
    assert!(
        html.contains(r#"href="https://example.com/?q=&amp;amp%3Bx=1""#),
        "{html}"
    );
    assert!(
        !html.contains(r#"href="https://example.com/?q=&amp;x=1""#),
        "escaped ampersand must not be double-decoded: {html}"
    );
    assert!(
        html.contains(r#"href="https://example.com/?a=1&amp;b=2""#),
        "{html}"
    );
    assert!(
        html.contains(r#"href="https://example.com/?c=1""#),
        "{html}"
    );
    // A destination that only looks safe after double-decoding stays blocked
    // or resolves consistently with the same single-pass decoder.
    let obfuscated = render_default("[bad](javascript&#x3a;alert(1))\n");
    assert!(!obfuscated.contains("href=\"javascript"), "{obfuscated}");
}

#[test]
fn disabling_fragments_filters_markdown_links_but_exempts_generated_footnotes() {
    let source = "[section](#section) and a note[^1]\n\n[^1]: Footnote text.\n";
    let policy = MediaPolicy::default().allow_fragments(false);
    let html = render_html(
        source,
        &palette_a(),
        &HtmlExportOptions::default().with_media_policy(policy),
    )
    .unwrap();
    assert!(!html.contains(r##"href="#section""##), "{html}");
    assert!(html.contains("section"), "{html}");
    assert!(html.contains("footnote-ref"), "{html}");
    assert!(html.contains(r##"href="#fn:1""##), "{html}");
    assert!(html.contains(r##"href="#fnref:1""##), "{html}");
    assert!(html.contains("Footnote text"), "{html}");
}

#[test]
fn export_math_renders_through_lace_bounded_renderer() {
    let source = "Inline $x^2$ math.\n\n$$\nE = mc^2\n$$\n\n```math\n\\frac{1}{2}\n```\n";
    let html = render_default(source);
    assert!(html.contains("katex"), "{html}");
    assert!(html.contains("katex-display"), "{html}");
    assert!(
        html.matches("katex-display").count() >= 2,
        "display math and math fence should both be display output:\n{html}"
    );
    assert!(!html.contains("language-math"), "{html}");

    // HTML-like math input is safely escaped rather than emitted raw.
    let unsafe_math = render_default("$<script>alert(1)</script>$\n");
    assert!(!unsafe_math.contains("<script>"), "{unsafe_math}");
    assert!(unsafe_math.contains("&lt;script&gt;"), "{unsafe_math}");

    // Invalid LaTeX produces an escaped error span, not a panic or raw HTML.
    let invalid = render_default("$\\unknowncommand{x}$\n");
    assert!(!invalid.contains("<script>"), "{invalid}");
    assert!(invalid.contains("katex-error"), "{invalid}");
    assert!(!invalid.contains("<span class=\"katex\">"), "{invalid}");

    // Re-enabling math disabled behavior still keeps fences as code.
    let disabled = render_html(
        source,
        &palette_a(),
        &HtmlExportOptions::default().with_features(MarkdownFeatures::default().with_math(false)),
    )
    .unwrap();
    assert!(!disabled.contains("katex"), "{disabled}");
    assert!(disabled.contains("language-math"), "{disabled}");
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

/// Blocks that made `yaml-peg` 1.0.9 loop forever or panic.
const UNSAFE: [&str; 10] = [
    "---\ntitle: \"unclosed\n---\n\nBody",
    "---\nt: >\"\n---\n\nBody",
    "---\n>'\n---\n\nBody",
    "---\nt: >-'\\\n---\n\nBody",
    "---\nk: v\n\n-\t\"\n  k: v\n\"\n---\n\nBody",
    "---\nt: \"\\\\\"\n---\n\nBody",
    "---\npath: \"C:\\\\\"\n---\n\nBody",
    "---\nt: !foo!bar\n---\n\nBody",
    "---\ntitle: \"line1\nline2\"\n---\n\nBody",
    "---\r\ntitle: 'unclosed\r\n---\r\n\r\nBody",
];

#[test]
fn every_unsafe_frontmatter_is_exported_as_text() {
    for doc in UNSAFE {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(render_default(doc)));
        let html = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap_or_else(|e| panic!("no answer for {doc:?}: {e}"));
        assert!(html.contains("Body"), "{doc:?}: {html}");
        assert!(!html.contains("Error parsing YAML"), "{doc:?}: {html}");
    }
}
