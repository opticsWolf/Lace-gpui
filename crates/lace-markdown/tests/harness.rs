#![cfg(any(feature = "outline", feature = "lint", feature = "chunker"))]

#[cfg(feature = "outline")]
mod outline {
    use lace_markdown::{HarnessErrorKind, MarkdownFeatures, OutlineOptions, outline};

    #[test]
    fn extracts_headings_with_plain_titles_and_ranges() {
        let source =
            "# Title\n\n## Section *em*\n\n### Deep with `code` and [link](https://example.com)\n";
        let items = outline(source, &OutlineOptions::default()).expect("outline succeeds");
        let levels: Vec<u8> = items.iter().map(|item| item.level).collect();
        assert_eq!(levels, vec![1, 2, 3]);
        assert_eq!(items[0].title, "Title");
        assert_eq!(items[1].title, "Section em");
        assert_eq!(items[2].title, "Deep with code and link");
        for (item, expected) in items.iter().zip(["Title", "Section", "Deep with"]) {
            let range = item.range.as_ref().expect("heading range recorded");
            assert!(range.start <= range.end && range.end <= source.len());
            assert!(
                source[range.clone()].contains(expected),
                "range {:?} did not contain `{expected}`: {:?}",
                range,
                &source[range.clone()]
            );
        }
    }

    #[test]
    fn frontmatter_is_consumed_when_enabled() {
        let source = "---\ntitle: Meta\n# not a heading\n---\n\n# Real\n";
        let items = outline(source, &OutlineOptions::default()).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Real");

        let mut options = OutlineOptions::default();
        options.features = MarkdownFeatures::default().with_frontmatter(false);
        let without_meta = outline(source, &options).unwrap();
        assert!(
            without_meta
                .iter()
                .any(|item| item.title == "not a heading"),
            "{without_meta:?}"
        );
    }

    #[test]
    fn unclosed_frontmatter_preserves_headings() {
        for source in [
            "---\ntitle: Draft\n\n# Body\n\nparagraph\n",
            "---\ntitle: Draft\n# Body\n",
            "---\r\ntitle: Draft\r\n\r\n# Body\r\n",
        ] {
            let items = outline(source, &OutlineOptions::default()).unwrap();
            assert_eq!(items.len(), 1, "{source:?} => {items:?}");
            assert_eq!(items[0].title, "Body", "{source:?} => {items:?}");
        }

        // Closed but invalid (non-mapping) frontmatter is consumed; the body
        // heading is still extracted.
        let invalid_closed = "---\n- item\n---\n\n# Body\n\nsecond\nline\n===\n";
        let items = outline(invalid_closed, &OutlineOptions::default()).unwrap();
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, vec!["Body", "second line"], "{items:?}");
    }

    #[test]
    fn headings_decode_entities_and_soft_breaks_with_full_ranges() {
        let source = "# Hello &amp; world\n\nsecond\nline\n===\n";
        let items = outline(source, &OutlineOptions::default()).unwrap();
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0].level, 1);
        assert_eq!(items[0].title, "Hello & world");
        assert_eq!(items[1].level, 1);
        assert_eq!(items[1].title, "second line");
        let first = items[0].range.clone().expect("atx range");
        assert_eq!(&source[first.clone()], "# Hello &amp; world");
        assert_eq!(first, 0..source.find('\n').unwrap());
        let second = items[1].range.clone().expect("setext range");
        assert_eq!(&source[second.clone()], "second\nline\n===");
        assert_eq!(second.end, source.len() - 1);
    }

    #[test]
    fn headings_handle_markup_nested_quotes_and_utf8_boundaries() {
        let source = "# 标题 &amp; café `code` *em* \\*escaped\\* 🚀\n\n> ## Quoted &lt;tag&gt;\n\n标题\ncafé\n---\n";
        let items = outline(source, &OutlineOptions::default()).unwrap();
        assert_eq!(items.len(), 3, "{items:?}");
        assert_eq!(items[0].title, "标题 & café code em *escaped* 🚀");
        assert_eq!(items[1].title, "Quoted <tag>");
        assert_eq!(items[2].title, "标题 café");
        for item in &items {
            let range = item.range.as_ref().expect("range");
            assert!(range.start <= range.end && range.end <= source.len());
            assert!(source.is_char_boundary(range.start));
            assert!(source.is_char_boundary(range.end));
            assert!(source.get(range.clone()).is_some());
        }
        assert_eq!(
            &source[items[0].range.clone().unwrap()],
            "# 标题 &amp; café `code` *em* \\*escaped\\* 🚀"
        );
        assert_eq!(
            &source[items[1].range.clone().unwrap()],
            "> ## Quoted &lt;tag&gt;"
        );
        assert_eq!(&source[items[2].range.clone().unwrap()], "标题\ncafé\n---");
    }

    #[test]
    fn crlf_setext_headings_decode_soft_breaks_and_cover_underline() {
        let source = "second\r\nline\r\n===\r\n";
        let items = outline(source, &OutlineOptions::default()).unwrap();
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].title, "second line");
        let range = items[0].range.clone().expect("range");
        assert_eq!(&source[range.clone()], "second\r\nline\r\n===");
        assert!(source.is_char_boundary(range.start));
        assert!(source.is_char_boundary(range.end));
    }

    #[test]
    fn headings_include_literal_raw_html_and_markup_text() {
        let source = "# A <br> B &amp; `c` *d*\n";
        let items = outline(source, &OutlineOptions::default()).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "A <br> B & c d");
        let range = items[0].range.clone().expect("range");
        assert_eq!(&source[range], "# A <br> B &amp; `c` *d*");
    }

    #[test]
    fn headings_in_quotes_lists_and_nested_levels_are_extracted() {
        let source = "# Top\n\n## Nested\n\n> ### Quoted\n\n- #### Listed\n";
        let items = outline(source, &OutlineOptions::default()).unwrap();
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(
            titles,
            vec!["Top", "Nested", "Quoted", "Listed"],
            "{items:?}"
        );
        for item in &items {
            let range = item.range.as_ref().expect("range");
            assert!(source.is_char_boundary(range.start));
            assert!(source.is_char_boundary(range.end));
        }
    }

    #[test]
    fn empty_and_malformed_input_returns_ok() {
        for source in ["", "   \n", "[".repeat(2048).as_str(), "```\nunclosed"] {
            let result = outline(source, &OutlineOptions::default());
            assert!(result.is_ok(), "unexpected error: {result:?}");
        }
        let error = outline(&"> ".repeat(1024), &OutlineOptions::default())
            .expect_err("pathological nesting is rejected");
        assert_eq!(error.kind(), HarnessErrorKind::Limit);
    }

    #[test]
    fn outline_decodes_escapes_and_entities_like_native_visible_text() {
        let source = "# Escaped \\&amp; and literal &amp; and \\&#65;\n\n# Numeric &#65; &#x41;\n\n# Slash \\\\ &amp; escape \\&amp;\n";
        let items = outline(source, &OutlineOptions::default()).unwrap();
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "Escaped &amp; and literal & and &#65;",
                "Numeric A A",
                "Slash \\ & escape &amp;",
            ],
            "{items:?}"
        );
    }

    #[test]
    fn bare_cr_frontmatter_uses_mordant_lf_line_model() {
        // Bare CR is not a frontmatter line ending for Mordant's meta opener,
        // and published Mordant parses the CR-only fixture as one paragraph
        // rather than an LF-delimited heading.
        let bare = "---\rtitle: Draft\r---\r\r# Body\r";
        let items = outline(bare, &OutlineOptions::default()).unwrap();
        assert!(
            items.is_empty(),
            "bare CR should not synthesize metadata: {items:?}"
        );

        // CRLF-delimited closed frontmatter is still consumed; mixed fixtures
        // where a heading is on an LF line preserve that heading.
        let crlf = "---\r\ntitle: Draft\r\n---\r\n\r\n# Body\r\n";
        let items = outline(crlf, &OutlineOptions::default()).unwrap();
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].title, "Body");
        assert_eq!(&crlf[items[0].range.clone().unwrap()], "# Body");

        let mixed = "---\r\ntitle: Draft\r---\r\n\r\n# Body\r\n";
        let items = outline(mixed, &OutlineOptions::default()).unwrap();
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].title, "Body");
    }

    #[test]
    fn outline_handles_many_headings_with_a_shared_line_index() {
        let mut source = String::new();
        for index in 0..1000 {
            source.push_str(&format!("# Heading {index}\n\nParagraph {index}.\n\n"));
        }
        let items = outline(&source, &OutlineOptions::default()).unwrap();
        assert_eq!(items.len(), 1000);
        assert_eq!(items[0].title, "Heading 0");
        assert_eq!(items[999].title, "Heading 999");
        for (index, item) in items.iter().enumerate() {
            let expected = format!("# Heading {index}");
            let range = item.range.clone().expect("heading range");
            assert_eq!(&source[range], expected);
        }
    }
}

#[cfg(feature = "lint")]
mod lint {
    use lace_markdown::{LintOptions, fix_lint, lint};

    #[test]
    fn clean_document_has_no_violations() {
        let violations = lint("# Title\n\nA short paragraph.\n", &LintOptions::default())
            .expect("lint succeeds");
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[test]
    fn trailing_spaces_are_reported_with_rule_location() {
        let source = "# Title\n\nLine with trailing spaces   \n";
        let violations = lint(source, &LintOptions::default()).expect("lint succeeds");
        let trailing = violations
            .iter()
            .find(|violation| violation.rule == "MD009")
            .expect("MD009 violation");
        assert_eq!(trailing.name, "no-trailing-spaces");
        assert_eq!(trailing.line, Some(3));
        assert!(trailing.range.is_some());
        assert!(trailing.fixable);
    }

    #[test]
    fn enable_and_disable_filters_rules() {
        let source = "# Title\n\nLine with trailing spaces   \n\n```\ncode\n```\n";
        let only_md040 = LintOptions::default().with_enabled(["MD040"]);
        let violations = lint(source, &only_md040).expect("lint succeeds");
        assert!(!violations.is_empty());
        assert!(violations.iter().all(|violation| violation.rule == "MD040"));

        let disabled = LintOptions::default().with_disabled(["MD009", "MD040"]);
        let violations = lint(source, &disabled).expect("lint succeeds");
        assert!(
            !violations
                .iter()
                .any(|v| v.rule == "MD009" || v.rule == "MD040")
        );
    }

    #[test]
    fn fix_lint_applies_simple_fixes() {
        let source = "# Title\n\nTrailing spaces   \n";
        let result = fix_lint(source, &LintOptions::default(), None).expect("fix succeeds");
        assert!(!result.output.contains("   \n"), "{:?}", result.output);
        assert!(
            result
                .fixed
                .iter()
                .any(|violation| violation.rule == "MD009")
        );
        assert!(
            result
                .remaining
                .iter()
                .all(|violation| violation.rule != "MD009")
        );
    }

    #[test]
    fn unclosed_frontmatter_does_not_hide_lint_findings() {
        let source = "---\ntitle: Draft\n\n# Body\n\ntrailing spaces   \n";
        let violations = lint(source, &LintOptions::default()).expect("lint succeeds");
        let trailing = violations
            .iter()
            .find(|violation| violation.rule == "MD009")
            .expect("MD009 should be reported after unclosed frontmatter");
        assert_eq!(trailing.line, Some(6));
    }
}

#[cfg(feature = "chunker")]
mod chunker {
    use lace_markdown::{ChunkKind, ChunkerOptions, HarnessErrorKind, MarkdownFeatures, chunk};

    #[test]
    fn splits_multi_heading_document_with_context_and_ranges() {
        let source = "# Intro\n\nFirst paragraph.\n\n## Second\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn x() {}\n```\n";
        let chunks = chunk(source, &ChunkerOptions::default()).expect("chunk succeeds");
        assert_eq!(chunks.len(), 3, "{chunks:?}");
        assert_eq!(chunks[0].kind, ChunkKind::Paragraph);
        assert_eq!(chunks[0].text, "First paragraph.");
        assert_eq!(chunks[0].header.as_deref(), Some("# Intro"));
        assert_eq!(chunks[0].context_text, "# Intro\n\nFirst paragraph.");
        assert_eq!(chunks[1].kind, ChunkKind::Table);
        assert_eq!(chunks[1].header.as_deref(), Some("## Second"));
        assert!(chunks[1].context_text.starts_with("## Second\n\n| A | B |"));
        assert_eq!(chunks[2].kind, ChunkKind::CodeBlock);
        assert!(chunks[2].text.contains("fn x() {}"));
        for item in &chunks {
            assert!(item.range.start <= item.range.end);
            assert!(item.range.end <= source.len());
            assert!(source.get(item.range.clone()).is_some());
        }
    }

    #[test]
    fn options_and_edge_inputs_are_non_panicking() {
        let empty = chunk("", &ChunkerOptions::default()).expect("empty chunks");
        assert!(empty.is_empty());

        let malformed = "```\nunclosed fence\n";
        assert!(chunk(malformed, &ChunkerOptions::default()).is_ok());

        let mut options = ChunkerOptions::default();
        options.features = MarkdownFeatures::default().with_math(false);
        let chunks = chunk("Intro $x$\n", &options).expect("chunk succeeds");
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].header, None);
        assert_eq!(chunks[0].context_text, chunks[0].text);

        let error = chunk(&"> ".repeat(1024), &ChunkerOptions::default())
            .expect_err("pathological nesting is rejected");
        assert_eq!(error.kind(), HarnessErrorKind::Limit);
    }

    #[test]
    fn gfm_tables_only_classify_as_tables_when_gfm_is_enabled() {
        let source = "| A | B |\n|---|---|\n| 1 | 2 |\n";
        let gfm = chunk(source, &ChunkerOptions::default()).unwrap();
        assert_eq!(gfm.len(), 1, "{gfm:?}");
        assert_eq!(gfm[0].kind, ChunkKind::Table);
        assert_eq!(gfm[0].text, source.trim_end());

        let core_only = chunk(
            source,
            &ChunkerOptions::default().with_features(MarkdownFeatures::core_only()),
        )
        .unwrap();
        assert_eq!(core_only.len(), 1, "{core_only:?}");
        assert_ne!(core_only[0].kind, ChunkKind::Table);
        assert_eq!(core_only[0].kind, ChunkKind::Paragraph);
    }

    #[test]
    fn unclosed_frontmatter_preserves_body_chunks() {
        let source = "---\ntitle: Draft\n\n# Body\n\nparagraph\n";
        let chunks = chunk(source, &ChunkerOptions::default()).unwrap();
        let paragraph = chunks
            .iter()
            .find(|chunk| chunk.text == "paragraph")
            .unwrap_or_else(|| panic!("body paragraph preserved: {chunks:?}"));
        assert_eq!(paragraph.kind, ChunkKind::Paragraph);
        assert_eq!(paragraph.header.as_deref(), Some("# Body"));
        assert_eq!(paragraph.context_text, "# Body\n\nparagraph");
        assert!(chunks.iter().any(|chunk| chunk.text == "title: Draft"));

        let crlf = chunk(
            "---\r\ntitle: Draft\r\n\r\n# Body\r\n\r\nparagraph\r\n",
            &ChunkerOptions::default(),
        )
        .unwrap();
        assert!(
            crlf.iter().any(|chunk| chunk.text == "paragraph"),
            "{crlf:?}"
        );
    }

    #[test]
    fn closed_frontmatter_is_hidden_and_disable_preserves_it() {
        let source = "---\ntitle: Draft\n---\n\nparagraph\n";
        let hidden = chunk(source, &ChunkerOptions::default()).unwrap();
        assert_eq!(hidden.len(), 1, "{hidden:?}");
        assert_eq!(hidden[0].text, "paragraph");
        assert_eq!(hidden[0].header, None);

        let disabled = chunk(
            source,
            &ChunkerOptions::default()
                .with_features(MarkdownFeatures::default().with_frontmatter(false)),
        )
        .unwrap();
        assert_eq!(disabled.len(), 1, "{disabled:?}");
        assert_eq!(disabled[0].text, "paragraph");
        assert!(
            disabled[0]
                .header
                .as_deref()
                .is_some_and(|header| header.contains("title: Draft")),
            "{disabled:?}"
        );

        // Closed invalid frontmatter is consumed; the body survives.
        let invalid_closed = chunk(
            "---\n- item\n---\n\nparagraph\n",
            &ChunkerOptions::default(),
        )
        .unwrap();
        assert_eq!(invalid_closed.len(), 1, "{invalid_closed:?}");
        assert_eq!(invalid_closed[0].text, "paragraph");
        assert_eq!(invalid_closed[0].header, None);
    }

    #[test]
    fn raw_chunk_content_reparses_for_default_and_core_only_features() {
        let fixtures: &[(&str, &[(&str, ChunkKind)])] = &[
            (
                "Intro\n\n    alpha\n    beta\n\nAfter\n",
                &[
                    ("Intro", ChunkKind::Paragraph),
                    ("    alpha\n    beta", ChunkKind::CodeBlock),
                    ("After", ChunkKind::Paragraph),
                ],
            ),
            (
                "```rust\nfn x() {}\n```\n",
                &[("```rust\nfn x() {}\n```", ChunkKind::CodeBlock)],
            ),
            (
                "[id]: https://example.com\nvisible\n",
                &[("visible", ChunkKind::Paragraph)],
            ),
            (
                "Intro\n\n[id]: https://example.com\n\nvisible\n",
                &[
                    ("Intro", ChunkKind::Paragraph),
                    ("visible", ChunkKind::Paragraph),
                ],
            ),
            (
                "# Top\n\n- outer\n  - inner\n\n> quoted\n> > nested\n\nParagraph\n",
                &[
                    ("- outer\n  - inner", ChunkKind::List),
                    ("> quoted\n> > nested", ChunkKind::Blockquote),
                    ("Paragraph", ChunkKind::Paragraph),
                ],
            ),
            (
                "- item\n\n  ```rust\n  fn x() {}\n  ```\n",
                &[("- item\n\n  ```rust\n  fn x() {}\n  ```", ChunkKind::List)],
            ),
            (
                "# ATX\n\nBody\n\nSetext\n------\n\nAfter\n",
                &[
                    ("Body", ChunkKind::Paragraph),
                    ("After", ChunkKind::Paragraph),
                ],
            ),
        ];
        let feature_sets = [MarkdownFeatures::default(), MarkdownFeatures::core_only()];
        for features in feature_sets {
            let options = ChunkerOptions::default().with_features(features.clone());
            for (source, expected) in fixtures {
                let chunks = chunk(source, &options).expect("chunk succeeds");
                let actual: Vec<(&str, ChunkKind)> = chunks
                    .iter()
                    .map(|chunk| (chunk.text.as_str(), chunk.kind))
                    .collect();
                assert_eq!(actual, *expected, "source {source:?} features {features:?}");
                for markdown_chunk in &chunks {
                    assert_eq!(&source[markdown_chunk.range.clone()], markdown_chunk.text);
                    assert!(source.is_char_boundary(markdown_chunk.range.start));
                    assert!(source.is_char_boundary(markdown_chunk.range.end));
                    let reparsed =
                        chunk(&markdown_chunk.text, &options).expect("chunk reparse succeeds");
                    assert_eq!(
                        reparsed.len(),
                        1,
                        "reparse of {:?} yielded {reparsed:?}",
                        markdown_chunk.text
                    );
                    assert_eq!(
                        reparsed[0].kind, markdown_chunk.kind,
                        "{:?}",
                        markdown_chunk.text
                    );
                    assert_eq!(
                        reparsed[0].text, markdown_chunk.text,
                        "{:?}",
                        markdown_chunk.text
                    );
                }
            }
        }
    }

    #[test]
    fn chunk_ranges_handle_nested_blocks_headers_crlf_and_definitions() {
        let source = "# Intro\r\n\r\n- outer\r\n  - inner\r\n\r\n> quoted\r\n\r\n[ref]: https://example.com\r\n\r\n    café\r\n    más\r\n\r\nAfter\r\n";
        let options = ChunkerOptions::default();
        let chunks = chunk(source, &options).unwrap();
        let actual: Vec<(&str, ChunkKind, Option<&str>)> = chunks
            .iter()
            .map(|chunk| (chunk.text.as_str(), chunk.kind, chunk.header.as_deref()))
            .collect();
        assert_eq!(
            actual,
            vec![
                ("- outer\r\n  - inner", ChunkKind::List, Some("# Intro")),
                ("> quoted", ChunkKind::Blockquote, Some("# Intro")),
                ("    café\r\n    más", ChunkKind::CodeBlock, Some("# Intro")),
                ("After", ChunkKind::Paragraph, Some("# Intro")),
            ],
            "{chunks:?}"
        );
        for markdown_chunk in &chunks {
            assert_eq!(&source[markdown_chunk.range.clone()], markdown_chunk.text);
            assert!(!markdown_chunk.text.contains("[ref]"));
            let reparsed = chunk(&markdown_chunk.text, &options).unwrap();
            assert_eq!(reparsed.len(), 1, "{reparsed:?}");
            assert_eq!(reparsed[0].kind, markdown_chunk.kind);
        }

        // Setext header context preserves the full raw heading source.
        let setext = "# ATX\n\nBody\n\nSetext\n------\n\nAfter\n";
        let chunks = chunk(setext, &ChunkerOptions::default()).unwrap();
        assert_eq!(chunks[0].header.as_deref(), Some("# ATX"));
        assert_eq!(chunks[0].context_text, "# ATX\n\nBody");
        assert_eq!(chunks[1].header.as_deref(), Some("Setext\n------"));
        assert_eq!(chunks[1].context_text, "Setext\n------\n\nAfter");
        assert_eq!(&setext[chunks[1].range.clone()], "After");
    }

    #[test]
    fn footnote_definitions_are_skipped_from_chunks() {
        let source = "text[^a]\n\n[^a]: footnote body\n";
        let chunks = chunk(source, &ChunkerOptions::default()).unwrap();
        assert_eq!(chunks.len(), 1, "{chunks:?}");
        assert_eq!(chunks[0].kind, ChunkKind::Paragraph);
        assert_eq!(chunks[0].text, "text[^a]");
        assert!(!chunks[0].text.contains("footnote body"));
        assert_eq!(&source[chunks[0].range.clone()], chunks[0].text);
    }

    #[test]
    fn bare_cr_and_mixed_frontmatter_do_not_hide_chunk_content() {
        let bare = "---\rtitle: Draft\r---\r\r# Body\r";
        let chunks = chunk(bare, &ChunkerOptions::default()).unwrap();
        assert_eq!(chunks.len(), 1, "{chunks:?}");
        assert_eq!(chunks[0].kind, ChunkKind::Paragraph);
        assert_eq!(chunks[0].header, None);
        assert!(chunks[0].text.contains("title: Draft"), "{chunks:?}");
        assert!(chunks[0].text.contains("Body"), "{chunks:?}");
        assert_eq!(&bare[chunks[0].range.clone()], chunks[0].text);

        let mixed = "---\r\ntitle: Draft\r---\r\n\r\n# Body\r\n\r\nparagraph\r\n";
        let chunks = chunk(mixed, &ChunkerOptions::default()).unwrap();
        assert!(
            chunks
                .iter()
                .any(|chunk| chunk.text.contains("title: Draft")),
            "mixed fixture must not hide metadata as frontmatter: {chunks:?}"
        );
        assert!(
            chunks.iter().any(|chunk| chunk.text == "paragraph"),
            "{chunks:?}"
        );
    }

    #[test]
    fn chunk_ranges_and_kinds_match_configured_parser() {
        let source = "# Intro\n\nFirst paragraph.\n\n> quote\n\n- item one\n- item two\n\n```rust\nfn x() {}\n```\n";
        let chunks = chunk(source, &ChunkerOptions::default()).unwrap();
        let kinds: Vec<ChunkKind> = chunks.iter().map(|chunk| chunk.kind).collect();
        assert_eq!(
            kinds,
            vec![
                ChunkKind::Paragraph,
                ChunkKind::Blockquote,
                ChunkKind::List,
                ChunkKind::CodeBlock
            ],
            "{chunks:?}"
        );
        for chunk in &chunks {
            assert_eq!(&source[chunk.range.clone()], chunk.text);
            assert_eq!(chunk.header.as_deref(), Some("# Intro"));
        }
    }
}
