//! CommonMark 0.31.2 and GFM 0.29 corpus coverage for the Mordant adapter.
//!
//! Fixture provenance:
//! - `fixtures/commonmark_0_31_2.json`: normalized from
//!   `https://spec.commonmark.org/0.31.2/spec.json` (652 examples), keeping
//!   `example`, `section`, and `markdown`. Fetched 2026-12-20.
//! - `fixtures/gfm_0_29_extensions.json`: the GFM extension sections (Tables,
//!   Task list items, Strikethrough, Autolinks extension, Disallowed Raw HTML)
//!   extracted from `https://raw.githubusercontent.com/github/cmark-gfm/master/test/spec.txt`
//!   (version 0.29, 24 examples). Fetched 2026-12-20.
//!
//! Intentional adapter differences from the HTML-oriented spec outputs:
//! - Raw HTML is literal text under the default `raw_html: false` policy, so
//!   examples in the `HTML blocks`, `Raw HTML`, and `Disallowed Raw HTML`
//!   sections validate as text/inline source instead of executing or exposing
//!   HTML. They still must convert without panic, fallback, or span errors.
//! - GFM bare-URL autolinking is disabled by default (`linkify: false`), so
//!   `Autolinks (extension)` examples without explicit Markdown link syntax
//!   remain literal text. Explicit `<scheme:...>` autolinks are core
//!   CommonMark and still link.
//! - GFM tables, task lists, and strikethrough are enabled by default and must
//!   convert with valid spans. The adapter intentionally does not compile the
//!   deferred emoji, definition-list, fenced-div, or link-attributes
//!   extensions.
//! - Frontmatter is enabled by default for a closed `---` YAML block at
//!   absolute offset zero; the CommonMark/GFM corpus has no such example, so
//!   any frontmatter block here would be a regression rather than an
//!   intentional difference.
//!
//! Known adapter span-invariant gaps found by this corpus (not intentional
//! Markdown/HTML differences, and not hidden): the examples below still convert
//! without panics or plain-text fallback, but fail the strict source-span
//! validator in `mordant_tests.rs`. They are listed explicitly so any new
//! failure fails the test, and so fixing one forces this list to be updated.
//! See `KNOWN_COMMONMARK_SPAN_GAPS` for the per-example cause.

use super::*;

use std::panic::AssertUnwindSafe;

use serde::Deserialize;

#[derive(Deserialize)]
struct FixtureFile {
    source: String,
    spec: String,
    version: String,
    examples: Vec<FixtureExample>,
}

#[derive(Deserialize)]
struct FixtureExample {
    example: usize,
    section: String,
    markdown: String,
}

const COMMONMARK_0_31_2: &str = include_str!("fixtures/commonmark_0_31_2.json");
const GFM_0_29_EXTENSIONS: &str = include_str!("fixtures/gfm_0_29_extensions.json");

/// `(CommonMark example number, cause)` for real adapter/helper span-invariant
/// gaps discovered by running the official corpus. These are not spec
/// differences: conversion and visible text succeed, but source segments or
/// block spans violate the document invariants. They are expected failures
/// only until the adapter is fixed in a production-code change.
const KNOWN_COMMONMARK_SPAN_GAPS: &[(usize, &str)] = &[
    (
        5,
        "tab-indented code block in list item: code text starts with padding spaces that have no source segment",
    ),
    (
        6,
        "tab-indented code block in blockquote: code text starts with padding spaces that have no source segment",
    ),
    (
        7,
        "tab-indented code block in list item: code text starts with padding spaces that have no source segment",
    ),
    (
        208,
        "paragraph after a multiline link reference definition starts at the definition line instead of the paragraph line",
    ),
    (
        210,
        "paragraph after a link reference definition with a title line starts at the definition line",
    ),
    (
        317,
        "list item range overlaps the following item when a link reference definition sits inside the earlier item",
    ),
    (
        335,
        "multiline code span with collapsed line endings leaves rendered gaps in source segments",
    ),
    (
        337,
        "multiline code span with trailing spaces and a collapsed newline leaves a rendered gap in source segments",
    ),
    (
        640,
        "code span containing a hard-break newline leaves a rendered gap in source segments",
    ),
];

fn known_gap_cause(example: usize) -> Option<&'static str> {
    KNOWN_COMMONMARK_SPAN_GAPS
        .iter()
        .find_map(|&(number, cause)| (number == example).then_some(cause))
}

fn load_fixture(json: &str) -> FixtureFile {
    let fixture: FixtureFile =
        serde_json::from_str(json).expect("corpus fixture JSON is well formed");
    assert!(!fixture.examples.is_empty(), "empty corpus fixture");
    assert!(
        fixture.source.starts_with("https://"),
        "fixture records provenance URL"
    );
    assert!(!fixture.spec.is_empty() && !fixture.version.is_empty());
    fixture
}

fn unchecked_doc(
    source: &str,
    options: &MordantOptions,
) -> Result<ParsedDocument, String> {
    parse_inner(source, options, 0)
        .map(|(document, _)| document)
        .map_err(|error| error.to_string())
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

enum CorpusCheck {
    Ok,
    ConversionFailure(String),
    SpanFailure(String),
}

fn check_corpus_example(example: &FixtureExample, options: &MordantOptions) -> CorpusCheck {
    let source = example.markdown.as_str();
    let checked = std::panic::catch_unwind(AssertUnwindSafe(|| {
        // Call the unwrapped conversion directly: a conversion error or panic
        // must fail the corpus test rather than silently becoming plain text.
        let unchecked = match parse_inner(source, options, 0) {
            Ok((document, _)) => document,
            Err(error) => {
                return CorpusCheck::ConversionFailure(format!(
                    "Mordant conversion error for {} example {} ({}): {error}",
                    example.section,
                    example.example,
                    source.escape_debug()
                ));
            }
        };

        let mut cx = NodeContext::default();
        let public = match parse(source, options, &mut cx) {
            Ok(document) => document,
            Err(error) => {
                return CorpusCheck::ConversionFailure(format!(
                    "public parse error for {} example {} ({}): {error}",
                    example.section,
                    example.example,
                    source.escape_debug()
                ));
            }
        };

        if public != unchecked {
            return CorpusCheck::ConversionFailure(format!(
                "public parse differed from direct conversion (unexpected plain-text fallback?) for {} example {} ({})",
                example.section,
                example.example,
                source.escape_debug()
            ));
        }

        // Validate separately so a span-invariant failure cannot mask a
        // conversion/fallback failure above.
        let validated = std::panic::catch_unwind(AssertUnwindSafe(|| {
            validate_document(source, 0, &public);
        }));
        match validated {
            Ok(()) => CorpusCheck::Ok,
            Err(payload) => CorpusCheck::SpanFailure(format!(
                "span invariant panic in {} example {} ({:?}): {}",
                example.section,
                example.example,
                source,
                panic_message(payload)
            )),
        }
    }));
    match checked {
        Ok(check) => check,
        Err(payload) => CorpusCheck::ConversionFailure(format!(
            "panic in conversion of {} example {} ({:?}): {}",
            example.section,
            example.example,
            source,
            panic_message(payload)
        )),
    }
}

struct CorpusResult {
    count: usize,
    conversion_failures: Vec<String>,
    span_failures: Vec<(usize, String)>,
}

fn run_corpus(fixture: &FixtureFile, options: &MordantOptions) -> CorpusResult {
    let mut conversion_failures = Vec::new();
    let mut span_failures = Vec::new();
    for example in &fixture.examples {
        match check_corpus_example(example, options) {
            CorpusCheck::Ok => {}
            CorpusCheck::ConversionFailure(failure) => conversion_failures.push(format!(
                "{} example {} ({}): {failure}",
                fixture.spec, example.example, example.section
            )),
            CorpusCheck::SpanFailure(failure) => {
                span_failures.push((example.example, format!(
                    "{} example {} ({}): {failure}",
                    fixture.spec, example.example, example.section
                )));
            }
        }
    }
    CorpusResult {
        count: fixture.examples.len(),
        conversion_failures,
        span_failures,
    }
}

/// Assert conversion succeeded for every example and that span failures are
/// exactly the documented known gaps (for CommonMark; GFM has none).
fn assert_corpus_clean(fixture: &FixtureFile, result: &CorpusResult, expected_known: bool) {
    assert!(
        result.conversion_failures.is_empty(),
        "{} of {} {} examples panicked or fell back during conversion:\n{}",
        result.conversion_failures.len(),
        result.count,
        fixture.spec,
        result.conversion_failures.join("\n")
    );

    let mut unexpected = Vec::new();
    let mut observed_known = std::collections::BTreeSet::new();
    for (example, failure) in &result.span_failures {
        if expected_known && known_gap_cause(*example).is_some() {
            observed_known.insert(*example);
        } else {
            unexpected.push(failure.clone());
        }
    }
    assert!(
        unexpected.is_empty(),
        "{} unexpected span-invariant failures out of {} {} examples:\n{}",
        unexpected.len(),
        result.count,
        fixture.spec,
        unexpected.join("\n")
    );

    if expected_known {
        for &(example, cause) in KNOWN_COMMONMARK_SPAN_GAPS {
            assert!(
                observed_known.contains(&example),
                "documented span gap for CommonMark example {example} ({cause}) no longer fails; remove it from KNOWN_COMMONMARK_SPAN_GAPS"
            );
        }
        if !result.span_failures.is_empty() {
            eprintln!(
                "note: {} documented Mordant adapter span-invariant gap(s) remain (examples {:?}); conversion and visible text succeeded",
                result.span_failures.len(),
                observed_known
            );
        }
    } else {
        assert!(
            result.span_failures.is_empty(),
            "{} span-invariant failures out of {} {} examples:\n{}",
            result.span_failures.len(),
            result.count,
            fixture.spec,
            result
                .span_failures
                .iter()
                .map(|(_, failure)| failure.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

#[test]
fn commonmark_0_31_2_corpus_converts_without_panic_fallback_or_span_errors() {
    let fixture = load_fixture(COMMONMARK_0_31_2);
    assert_eq!(fixture.spec, "CommonMark");
    assert_eq!(fixture.version, "0.31.2");
    assert_eq!(fixture.examples.len(), 652);
    let options = MordantOptions::default();
    let result = run_corpus(&fixture, &options);
    assert_eq!(result.count, 652);
    assert_corpus_clean(&fixture, &result, true);
}

#[test]
fn gfm_0_29_extension_corpus_converts_without_panic_fallback_or_span_errors() {
    let fixture = load_fixture(GFM_0_29_EXTENSIONS);
    assert_eq!(fixture.spec, "GitHub Flavored Markdown");
    assert_eq!(fixture.version, "0.29");
    assert_eq!(fixture.examples.len(), 24);
    let options = MordantOptions::default();
    let result = run_corpus(&fixture, &options);
    assert_eq!(result.count, 24);
    assert_corpus_clean(&fixture, &result, false);
}

#[test]
fn corpus_core_only_options_also_convert_all_commonmark_examples() {
    let fixture = load_fixture(COMMONMARK_0_31_2);
    let options = MordantOptions::core_only();
    let result = run_corpus(&fixture, &options);
    assert_eq!(result.count, 652);
    assert_corpus_clean(&fixture, &result, true);
}

#[test]
fn review_fixed_cases_pass_span_invariants_through_direct_conversion() {
    let options = MordantOptions::default();

    // Streamed thematic break must never become frontmatter in a full parse.
    let streamed = "Intro\n\n---\nkey: value\n---\n";
    let document = unchecked_doc(streamed, &options).expect("streamed thematic break");
    validate_document(streamed, 0, &document);
    assert!(
        document
            .blocks
            .iter()
            .all(|block| !matches!(block, BlockNode::Custom { .. })),
        "thematic break became frontmatter"
    );

    // Unclosed frontmatter remains ordinary readable Markdown.
    let unclosed = "---\ntitle: Draft\n\n# Body\n\nparagraph\n";
    let document = unchecked_doc(unclosed, &options).expect("unclosed frontmatter");
    validate_document(unclosed, 0, &document);
    assert!(
        document
            .blocks
            .iter()
            .all(|block| !matches!(block, BlockNode::Custom { .. })),
        "unclosed frontmatter was consumed as a metadata block"
    );

    // Nested quote/list fences, multiline setext headings, and header-only
    // tables keep exact spans (the detailed exact-span assertions live in
    // `mordant_tests.rs`; here the full invariant validator reinforces them).
    for source in [
        "> ```mermaid\n> flowchart TD\n>```\n\nAfter",
        "> > ```rust\n> > fn main() {}\n> >```\n\nAfter",
        "- item\n\n  ```rust\n  fn main() {}\n  ```\n\nAfter",
        "> - item\n>\n>   ```rust\n>   fn main() {}\n>   ```\n>\n> After",
        "one\ntwo\n===",
        "| a | b |\n| :-- | --: |\n\nAfter",
        "> | a | b |\n> | - | - |\n\nAfter",
    ] {
        let document = unchecked_doc(source, &options).expect("review-fixed fixture");
        validate_document(source, 0, &document);
    }
}
