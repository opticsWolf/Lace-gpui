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
    fn empty_and_malformed_input_returns_ok() {
        for source in ["", "   \n", "[".repeat(2048).as_str(), "```\nunclosed"] {
            let result = outline(source, &OutlineOptions::default());
            assert!(result.is_ok(), "unexpected error: {result:?}");
        }
        let error = outline(&"> ".repeat(1024), &OutlineOptions::default())
            .expect_err("pathological nesting is rejected");
        assert_eq!(error.kind(), HarnessErrorKind::Limit);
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
}
