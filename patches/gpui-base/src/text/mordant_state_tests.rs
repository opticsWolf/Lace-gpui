use super::*;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use gpui::{
    Context, Entity, InteractiveElement as _, IntoElement, Render, TestAppContext,
    VisualTestContext, Window, div, px,
};

use crate::text::{
    DocumentExtensionRegistry, FRONTMATTER_EXTENSION_KIND, FrontmatterData, InlineElement,
    MATH_INLINE_EXTENSION_KIND, MathExtensionData, TextView,
    format::{MarkdownBackend, MordantOptions},
    node::BlockNode,
};

fn mordant_options(revision: usize, pending_text: &str, append: bool) -> UpdateOptions {
    UpdateOptions {
        revision,
        pending_text: pending_text.to_string(),
        append,
        mode: if append {
            ParseMode::Compatible
        } else {
            ParseMode::Replace
        },
        markdown_extensions: Arc::default(),
        markdown_backend: MarkdownBackend::Mordant,
        mordant_options: MordantOptions::default(),
    }
}

fn parse_full_with_options(source: &str, options: &MordantOptions) -> ParsedContent {
    let mut update = mordant_options(1, source, false);
    update.mordant_options = options.clone();
    parse_content(TextViewFormat::Markdown, ParsedContent::default(), &update)
        .expect("full Mordant parse")
}

fn parse_full(source: &str) -> ParsedContent {
    parse_full_with_options(source, &MordantOptions::default())
}

fn append_with_options(
    content: &mut ParsedContent,
    chunk: &str,
    revision: usize,
    options: &MordantOptions,
) -> ParsedUpdate {
    let mut update = mordant_options(revision, chunk, true);
    update.mordant_options = options.clone();
    let next = parse_content(
        TextViewFormat::Markdown,
        content.clone(),
        &update,
    )
    .expect("append Mordant parse");
    let parsed_update = ParsedUpdate::new(&update, Ok(next.clone()));
    *content = next;
    parsed_update
}

fn append(content: &mut ParsedContent, chunk: &str, revision: usize) -> ParsedUpdate {
    append_with_options(content, chunk, revision, &MordantOptions::default())
}

fn assert_documents_match(content: &ParsedContent, full: &ParsedContent, source: &str) {
    assert_eq!(content.document.source.as_ref(), source);
    assert_eq!(
        content.document.blocks, full.document.blocks,
        "source {source:?}"
    );
    assert_eq!(content.document.text(), full.document.text(), "text {source:?}");
    assert_eq!(
        content.document.footnotes, full.document.footnotes,
        "footnotes {source:?}"
    );
    assert_eq!(
        content.document.link_definitions, full.document.link_definitions,
        "link definitions {source:?}"
    );
    assert_eq!(
        content.document.frontmatter_open, full.document.frontmatter_open,
        "frontmatter_open {source:?}"
    );
    assert_eq!(
        content.document.frontmatter_block, full.document.frontmatter_block,
        "frontmatter_block {source:?}"
    );
    assert_eq!(
        content.document.whole_parse, full.document.whole_parse,
        "whole_parse {source:?}"
    );
}

fn assert_matches_full(content: &ParsedContent, source: &str) {
    let full = parse_full(source);
    assert_documents_match(content, &full, source);
}

fn assert_chunks_match_full_with_options(
    initial: &str,
    chunks: &[&str],
    options: &MordantOptions,
) {
    let mut current = initial.to_string();
    let mut content = parse_full_with_options(&current, options);
    for (ix, chunk) in chunks.iter().enumerate() {
        current.push_str(chunk);
        append_with_options(&mut content, chunk, ix + 2, options);
        let full = parse_full_with_options(&current, options);
        assert_documents_match(&content, &full, &current);
    }
}

fn assert_all_char_splits_match_full_with_options(source: &str, options: &MordantOptions) {
    for split in 0..=source.len() {
        if !source.is_char_boundary(split) {
            continue;
        }
        let (prefix, tail) = source.split_at(split);
        let mut content = parse_full_with_options(prefix, options);
        append_with_options(&mut content, tail, 2, options);
        let full = parse_full_with_options(source, options);
        assert_documents_match(&content, &full, source);
    }
}

fn assert_streamed_source_matches_full(source: &str, chunk_size: usize) {
    let chars: Vec<(usize, usize)> = source
        .char_indices()
        .map(|(ix, ch)| (ix, ix + ch.len_utf8()))
        .collect();
    let mut current = String::new();
    let mut content = parse_full("");
    let mut revision = 1;
    for chunk_chars in chars.chunks(chunk_size) {
        let start = chunk_chars[0].0;
        let end = chunk_chars[chunk_chars.len() - 1].1;
        let chunk = &source[start..end];
        current.push_str(chunk);
        revision += 1;
        append(&mut content, chunk, revision);
        assert_matches_full(&content, &current);
    }
    assert_eq!(current, source);
}

#[test]
fn streamed_thematic_break_never_becomes_frontmatter_at_any_split() {
    let source = "Intro\n\n---\nkey: value\n---\n";

    // Every single split boundary, committed as one append.
    for split in 0..=source.len() {
        if !source.is_char_boundary(split) {
            continue;
        }
        let (prefix, tail) = source.split_at(split);
        let mut content = parse_full(prefix);
        append(&mut content, tail, 2);
        assert_matches_full(&content, source);
        assert!(
            content
                .document
                .blocks
                .iter()
                .all(|block| !matches!(block, BlockNode::Custom { .. })),
            "split {split} synthesized frontmatter"
        );
    }

    // Repeated one-character appends.
    assert_streamed_source_matches_full(source, 1);
    // Repeated small multi-character appends.
    assert_streamed_source_matches_full(source, 3);

    // A follow-up footnote whole parse must not hide an earlier divergence:
    // intermediate appends are compared above, and the final document still
    // matches a fresh full parse.
    let follow_up = "Intro\n\n---\nkey: value\n---\n\n[^n]\n\n[^n]: note\n";
    let mut content = parse_full("Intro\n\n---");
    let mut current = "Intro\n\n---".to_string();
    let mut revision = 1;
    for chunk in [
        "\nkey",
        ": value",
        "\n---",
        "\n",
        "\n[^n]",
        "\n\n[^n]: note",
        "\n",
    ] {
        current.push_str(chunk);
        revision += 1;
        append(&mut content, chunk, revision);
        assert_matches_full(&content, &current);
    }
    assert_eq!(current, follow_up);
}

#[test]
fn streamed_leading_break_and_frontmatter_documents_match_full_parse() {
    for source in [
        "---\n\nIntro\n\n---\nkey: value\n---\n",
        "---\ntitle: Hi\n---\n\nIntro\n\n---\nkey: value\n---\n",
        "---\ntitle: Draft\n\n# Body\n\nparagraph\n",
        "---\ntitle: Hi\n---\n\nBody\n",
    ] {
        assert_streamed_source_matches_full(source, 1);
        assert_streamed_source_matches_full(source, 2);
        for split in 0..=source.len() {
            if !source.is_char_boundary(split) {
                continue;
            }
            let (prefix, tail) = source.split_at(split);
            let mut content = parse_full(prefix);
            append(&mut content, tail, 2);
            assert_matches_full(&content, source);
        }
    }
}

#[test]
fn streaming_mordant_append_matches_full_parse_across_split_points() {
    let chunks = [
        "# Title\n\nfirst para",
        "graph with `co",
        "de` and $x",
        "^2$ and \\$5.\n\n- one\n",
        "- two\n\n```rust\nfn main() {",
        "}\n```\n\n| a | b |\n| :-- | --: |\n| 1 | 2 |\n\n",
        "Cost $5",
        " and $10.",
        "\n\n$$\\frac{1",
        "}{2}$$",
        "\n\nInline $a",
        "+ b$ done.",
        "\n\nPrice \\$",
        "5 and \\$10.",
        "\n\n```mermaid\ngraph TD; A-->",
        "B\n```",
        "\n\n> quote\n> lazy",
        " continuation",
        "\n\nlast[^n]\n\n[^n]: note",
    ];
    let mut source = chunks[0].to_string();
    let mut content = parse_full(&source);
    let mut updates = Vec::new();
    for (ix, chunk) in chunks.iter().enumerate().skip(1) {
        source.push_str(chunk);
        let update = append(&mut content, chunk, ix + 1);
        assert_eq!(content.document.source.as_ref(), source);
        updates.push(update);
    }
    let full = parse_full(&source);
    assert_eq!(content.document.blocks, full.document.blocks);
    assert_eq!(content.document.footnotes, full.document.footnotes);
    assert_eq!(updates.len(), chunks.len() - 1);
    assert!(
        updates.iter().any(|update| !update.full_parse),
        "some appends should use the last-block fast path"
    );
    assert!(
        updates.iter().any(|update| update.whole_append),
        "footnotes should force a whole append"
    );
    assert!(updates.last().unwrap().full_parse);
    assert!(content.document.parses_whole());
}

#[test]
fn mordant_append_whole_parse_triggers_cover_streaming_states() {
    // Setext underline after a paragraph.
    let source = "first\n\nsecond\n===";
    let mut content = parse_full("first\n\nsecond");
    let update = append(&mut content, "\n===", 2);
    assert!(update.full_parse);
    assert!(update.whole_append);
    assert_eq!(content.document.blocks, parse_full(source).document.blocks);
    assert!(matches!(
        content.document.blocks[1],
        BlockNode::Heading { level: 1, .. }
    ));

    // Table delimiter completes a table on the last-block fast path.
    let source = "| a | b |\n| - | - |";
    let mut content = parse_full("| a | b |");
    let update = append(&mut content, "\n| - | - |", 2);
    assert!(!update.full_parse);
    assert!(!update.whole_append);
    assert!(matches!(content.document.blocks[0], BlockNode::Table(_)));
    assert_eq!(content.document.blocks, parse_full(source).document.blocks);

    // A link reference definition resolves an earlier reference.
    let source = "See [id].\n\n[id]: https://example.com";
    let mut content = parse_full("See [id].");
    let update = append(&mut content, "\n\n[id]: https://example.com", 2);
    assert!(update.full_parse);
    assert!(update.whole_append);
    assert!(content.document.link_definitions);
    assert!(content.document.parses_whole());
    let paragraph = match &content.document.blocks[0] {
        BlockNode::Paragraph(paragraph) => paragraph,
        block => panic!("expected paragraph, got {block:?}"),
    };
    assert!(paragraph.children.iter().any(|node| {
        node.mark_runs().iter().any(|(_, mark)| {
            mark.link
                .as_ref()
                .is_some_and(|link| link.url.as_ref() == "https://example.com")
        })
    }));
    assert_eq!(content.document.blocks, parse_full(source).document.blocks);

    // A footnote definition after its reference.
    let source = "Text[^a]\n\n[^a]: note";
    let mut content = parse_full("Text[^a]");
    let update = append(&mut content, "\n\n[^a]: note", 2);
    assert!(update.full_parse);
    assert!(update.whole_append);
    assert!(content.document.footnotes.is_some());
    assert!(content.document.parses_whole());
    assert_eq!(content.document.blocks, parse_full(source).document.blocks);

    // Open frontmatter becomes an opaque block when its delimiter arrives,
    // then later paragraphs use the fast path again.
    let mut source = "---\ntitle: Hi".to_string();
    let mut content = parse_full(&source);
    assert!(content.document.frontmatter_open);
    assert!(content.document.parses_whole());
    source.push_str("\n---\n\nBody");
    let update = append(&mut content, "\n---\n\nBody", 2);
    assert!(update.full_parse);
    assert!(update.whole_append);
    assert!(!content.document.frontmatter_open);
    assert!(!content.document.parses_whole());
    assert!(matches!(
        content.document.blocks[0],
        BlockNode::Custom { .. }
    ));
    assert_eq!(content.document.blocks, parse_full(&source).document.blocks);
    source.push_str("\n\nMore");
    let update = append(&mut content, "\n\nMore", 3);
    assert!(!update.full_parse);
    assert!(!update.whole_append);
    assert_eq!(content.document.blocks, parse_full(&source).document.blocks);

    // Open fence, list, blockquote and CRLF split points all stay fast.
    let source = "```rust\nfn main() {}\n```";
    let mut content = parse_full("```rust\nfn");
    let update = append(&mut content, " main() {}\n```", 2);
    assert!(!update.full_parse);
    assert!(matches!(
        content.document.blocks[0],
        BlockNode::CodeBlock(_)
    ));
    assert_eq!(content.document.blocks, parse_full(source).document.blocks);

    let source = "> quote\n> more";
    let mut content = parse_full("> quote");
    let update = append(&mut content, "\n> more", 2);
    assert!(!update.full_parse);
    assert_eq!(content.document.blocks, parse_full(source).document.blocks);

    let source = "- one\n- two";
    let mut content = parse_full("- one");
    let update = append(&mut content, "\n- two", 2);
    assert!(!update.full_parse);
    assert_eq!(content.document.blocks, parse_full(source).document.blocks);

    let source = "# Hi\r\n\r\npara\r\nmore";
    let mut content = parse_full("# Hi\r\n\r\npara");
    let update = append(&mut content, "\r\nmore", 2);
    assert!(!update.full_parse);
    assert_eq!(content.document.blocks, parse_full(source).document.blocks);

    // Currency prose split across chunks stays prose.
    let source = "Cost $5 and $10.";
    let mut content = parse_full("Cost $5");
    let update = append(&mut content, " and $10.", 2);
    assert!(!update.full_parse);
    let BlockNode::Paragraph(paragraph) = &content.document.blocks[0] else {
        panic!("expected paragraph");
    };
    assert_eq!(paragraph.text(), source);
    assert!(paragraph.children.iter().all(|node| node.as_custom().is_none()));
    assert_eq!(content.document.blocks, parse_full(source).document.blocks);
}

#[test]
fn whole_append_keeps_unchanged_mordant_blocks() {
    let source = "First.\n\nSecond[^n].\n\n[^n]: Note.";
    let mut content = parse_full(source);
    let first_state = match &content.document.blocks[0] {
        BlockNode::Paragraph(paragraph) => paragraph.state.clone(),
        block => panic!("expected paragraph, got {block:?}"),
    };
    let update = append(&mut content, " more", 2);
    assert!(update.full_parse);
    assert!(update.whole_append);
    let first_state_after = match &content.document.blocks[0] {
        BlockNode::Paragraph(paragraph) => paragraph.state.clone(),
        block => panic!("expected paragraph, got {block:?}"),
    };
    assert!(Arc::ptr_eq(&first_state, &first_state_after));
    let full = parse_full(&format!("{source} more"));
    assert_eq!(content.document.blocks, full.document.blocks);
}

#[test]
fn unclosed_frontmatter_stays_readable_in_mordant_parse() {
    let source = "---\ntitle: Hi\n\nBody **x**";
    let content = parse_full(source);
    assert_matches_full(&content, source);
    assert!(content.document.frontmatter_open);
    assert!(content.document.parses_whole());
    assert!(content
        .document
        .blocks
        .iter()
        .all(|block| !matches!(block, BlockNode::Custom { .. })));
    let last = match content.document.blocks.last().unwrap() {
        BlockNode::Paragraph(paragraph) => paragraph,
        block => panic!("expected paragraph, got {block:?}"),
    };
    assert_eq!(last.text(), "Body x");
}

#[gpui::test]
fn mordant_state_renders_and_selects_opaque_extensions(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let source = "---\ntitle: Hi\n---\n\nValue $x^2$ and **bold**.";
    let block_records = Arc::new(Mutex::new(Vec::new()));
    let inline_records = Arc::new(Mutex::new(Vec::new()));

    let registry = DocumentExtensionRegistry::default();
    assert!(registry.is_empty());
    let block_records_c = block_records.clone();
    let registry = registry.block_renderer(FRONTMATTER_EXTENSION_KIND, move |context, _, _| {
        let data = context.data::<FrontmatterData>().expect("frontmatter data");
        block_records_c.lock().unwrap().push((
            context.kind().to_string(),
            context.text().to_string(),
            context.source_range(),
            context.source_snippet().map(str::to_string),
            context.markdown().to_string(),
            context.accessibility_name().to_string(),
            data.raw_yaml.clone(),
            data.entries.clone(),
        ));
        div()
            .debug_selector(|| "mordant-frontmatter".into())
            .w(px(200.))
            .h(px(32.))
            .child(context.text().to_string())
    });
    let inline_records_c = inline_records.clone();
    let registry = registry.inline_renderer(MATH_INLINE_EXTENSION_KIND, move |context, _, _, _| {
        let data = context.data::<MathExtensionData>().expect("math data");
        inline_records_c.lock().unwrap().push((
            context.kind().to_string(),
            context.text().to_string(),
            context.markdown().to_string(),
            context.source_range(),
            context.source_snippet().map(str::to_string),
            context.accessibility_name().to_string(),
            data.tex().to_string(),
            data.display(),
        ));
        Some(InlineElement::new(
            div()
                .debug_selector(|| "mordant-math-inline".into())
                .w(px(30.))
                .h(px(18.)),
        ))
    });
    assert!(!registry.is_empty());

    struct Root {
        state: Entity<TextViewState>,
        registry: Option<DocumentExtensionRegistry>,
    }
    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut view = TextView::new(&self.state);
            if let Some(registry) = &self.registry {
                view = view.document_extensions(registry.clone());
            }
            div().w(px(520.)).child(crate::TextSelectionLayer).child(view)
        }
    }

    let (root, cx): (_, &mut VisualTestContext) = cx.add_window_view(|_, cx| Root {
        state: cx.new(|cx| TextViewState::markdown_mordant(source, cx)),
        registry: Some(registry),
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let close_end = source.find("\n\nValue").unwrap();
    {
        let records = block_records.lock().unwrap();
        assert!(!records.is_empty(), "frontmatter renderer was not called");
        let record = &records[0];
        assert_eq!(record.0, FRONTMATTER_EXTENSION_KIND);
        assert_eq!(record.1, &source[..close_end]);
        assert_eq!(record.2, Some(0..close_end));
        assert_eq!(record.3.as_deref(), Some(&source[..close_end]));
        assert_eq!(record.4, &source[..close_end]);
        assert_eq!(record.5, "Frontmatter");
        assert_eq!(record.6, "title: Hi");
        assert_eq!(record.7, vec![("title".to_string(), "Hi".to_string())]);
    }
    {
        let records = inline_records.lock().unwrap();
        assert!(!records.is_empty(), "math renderer was not called");
        let record = &records[0];
        let start = source.find("$x^2$").unwrap();
        assert_eq!(record.0, MATH_INLINE_EXTENSION_KIND);
        assert_eq!(record.1, "$x^2$");
        assert_eq!(record.2, "$x^2$");
        assert_eq!(record.3, Some(start..start + 5));
        assert_eq!(record.4.as_deref(), Some("$x^2$"));
        assert_eq!(record.5, "x^2");
        assert_eq!(record.6, "x^2");
        assert!(!record.7);
    }
    assert!(cx.debug_bounds("mordant-frontmatter").is_some());
    assert!(cx.debug_bounds("mordant-math-inline").is_some());

    let state = root.read_with(cx, |root, _| root.state.clone());
    state.update(cx, |state, cx| state.select_all(cx));
    assert_eq!(
        state.read_with(cx, |state, _| state.selected_source_range()),
        Some(0..source.len())
    );

    // Clearing the registry changes presentation only: the parsed document is
    // retained and opaque nodes render their source fallback.
    let blocks_before = state.read_with(cx, |state, _| state.parsed_content.document.blocks.clone());
    root.update(cx, |root, cx| {
        root.registry = None;
        cx.notify();
    });
    state.update(cx, |state, cx| {
        state.set_document_extensions(Arc::new(DocumentExtensionRegistry::default()), cx);
    });
    cx.run_until_parked();
    let calls_before_final_draw = block_records.lock().unwrap().len();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("mordant-frontmatter").is_none());
    assert!(cx.debug_bounds("mordant-math-inline").is_none());
    assert_eq!(
        block_records.lock().unwrap().len(),
        calls_before_final_draw,
        "renderer should not run after clearing the registry"
    );
    assert_eq!(
        state.read_with(cx, |state, _| state.parsed_content.document.blocks.clone()),
        blocks_before
    );
    let rendered = state.read_with(cx, |state, _| state.rendered_text().as_str().to_string());
    assert!(rendered.contains("---\ntitle: Hi\n---"), "{rendered:?}");
    assert!(rendered.contains("$x^2$"), "{rendered:?}");
}

#[gpui::test]
fn stateless_text_view_builders_select_mordant_backend(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_c = calls.clone();
    let registry = DocumentExtensionRegistry::default().block_renderer(
        FRONTMATTER_EXTENSION_KIND,
        move |context, _, _| {
            calls_c.fetch_add(1, Ordering::Relaxed);
            div()
                .debug_selector(|| "stateless-mordant-block".into())
                .w(px(120.))
                .h(px(24.))
                .child(context.text().to_string())
        },
    );
    struct Root {
        registry: DocumentExtensionRegistry,
    }
    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(400.))
                .child(
                    TextView::markdown_mordant(
                        "mordant-direct",
                        "---\ntitle: A\n---\n",
                        MordantOptions::default(),
                    )
                    .document_extensions(self.registry.clone()),
                )
                .child(
                    TextView::markdown("mordant-backend", "---\ntitle: B\n---\n")
                        .markdown_backend(MarkdownBackend::Mordant, MordantOptions::default())
                        .document_extensions(self.registry.clone()),
                )
        }
    }
    let (_, cx): (_, &mut VisualTestContext) = cx.add_window_view(|_, _| Root { registry });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(calls.load(Ordering::Relaxed) >= 2);
    assert!(cx.debug_bounds("stateless-mordant-block").is_some());
}

#[gpui::test]
fn code_block_renderer_hook_receives_block_source_and_default(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let records = Arc::new(Mutex::new(Vec::new()));
    let records_c = records.clone();
    let source = "```rust\nlet x = 1;\n```\n\n```mermaid\nflowchart TD\nA-->B\n```\n";
    let hook = move |block: &crate::text::CodeBlock,
                     context: crate::text::CodeBlockRenderContext<'_>,
                     _: &mut Window,
                     _: &mut gpui::App| {
        let lang = block.lang().unwrap_or_default().to_string();
        let range = context.source_range();
        let snippet = context.source_snippet().map(str::to_string);
        let default = context.into_default();
        records_c.lock().unwrap().push((lang.clone(), range, snippet));
        if lang == "mermaid" {
            div()
                .debug_selector(|| "custom-mermaid-block".into())
                .w(px(180.))
                .h(px(32.))
                .into_any_element()
        } else {
            default
        }
    };
    struct Root {
        source: &'static str,
        hook: Arc<
            dyn for<'a> Fn(
                    &crate::text::CodeBlock,
                    crate::text::CodeBlockRenderContext<'a>,
                    &mut Window,
                    &mut gpui::App,
                ) -> gpui::AnyElement
                + Send
                + Sync,
        >,
    }
    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let hook = self.hook.clone();
            div().w(px(420.)).child(
                TextView::markdown_mordant(
                    "hook",
                    self.source,
                    MordantOptions::default(),
                )
                .code_block_renderer(move |block, context, window, cx| {
                    hook(block, context, window, cx)
                }),
            )
        }
    }
    let (_, cx): (_, &mut VisualTestContext) = cx.add_window_view(|_, _| Root {
        source,
        hook: Arc::new(hook),
    });
    cx.run_until_parked();
    records.lock().unwrap().clear();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("custom-mermaid-block").is_some());
    let records = records.lock().unwrap();
    assert_eq!(records.len(), 2, "hook runs once per code block per frame");
    assert_eq!(records[0].0, "rust");
    assert!(
        records[0].1.is_some(),
        "context exposes the block's source range"
    );
    assert_eq!(
        records[0].2.as_deref(),
        Some("```rust\nlet x = 1;\n```")
    );
    assert_eq!(records[1].0, "mermaid");
    assert_eq!(
        records[1].2.as_deref(),
        Some("```mermaid\nflowchart TD\nA-->B\n```")
    );
}

fn assert_all_char_splits_match_full(source: &str) {
    for split in 0..=source.len() {
        if !source.is_char_boundary(split) {
            continue;
        }
        let (prefix, tail) = source.split_at(split);
        let mut content = parse_full(prefix);
        append(&mut content, tail, 2);
        assert_matches_full(&content, source);
    }
}

#[test]
fn streaming_representative_constructs_match_full_parse() {
    // Representative documents cover every construct called out by the plan:
    // GFM tables/tasks/strikethrough, footnotes, link reference definitions,
    // frontmatter (closed and unclosed), setext headings, open/closed fences,
    // blockquotes/lists with lazy continuation, math and currency prose, raw
    // HTML, CRLF, CJK/emoji, and hard breaks/entities/tabs.
    let documents = [
        "# Title\n\n- [x] done **bold** _em_ ~~strike~~ `code`\n- [ ] todo [link](https://example.com/a?b=c)\n\n| left | center | right |\n| :--- | :---: | ---: |\n| 1 | `a|b` | **c** |\n\n> quote line\nlazy continuation\n\nAfter.\n",
        "Text with note[^a] and again[^a].\n\n[^a]: Footnote **body**.\n\nTail.\n",
        "See [label][id] and [id].\n\n[id]: https://example.com \"Title\"\n\nTail.\n",
        "---\ntitle: Chat\ncount: 2\n---\n\n# Body\n\n- item\n\n---\n\nAfter.\n",
        "---\ntitle: Draft\n\n# Body\n\nparagraph\n",
        "one\ntwo\n===\n\nthree\n---\n\nAfter\n",
        "```rust\nfn main() {\n    let x = 1;\n}\n```\n\n```mermaid\ngraph TD; A-->B\n```\n\n~~~~\ntilde\n~~~~\n\nTail\n",
        "> quote\n> more\nlazy\n\n- item\n  continued\n\n  - nested\n\n1. one\n2. two\n\nAfter\n",
        "Cost $5 and $10. Inline $a^2 + b^2$ done.\n\n$$\n\\frac{1}{2}\n$$\n\nEscaped \\$5 and \\$10.\n",
        "<div>\nraw <span>html</span>\n</div>\n\nInline <em>tag</em> and <!-- comment -->.\n",
        "# Title\r\n\r\nPara **bold**\r\nnext\r\n\r\n```rust\r\nfn x() {}\r\n```\r\n\r\n- a\r\n- b\r\n",
        "# 标题 🚀\n\n你好，世界！**粗体** `代码` 😀\n\n- 项目一\n- 项目二\n\n| 列 | 值 |\n| --- | --- |\n| 日本 | 👨‍👩‍👧‍👦 |\n\nTail.\n",
        "Intro\n\n---\nkey: value\n---\n\nTail\n",
        "line  \nbreak\\\nnext &amp; &#35; \\*literal\\*\n\n\tindented code\n\n    four spaces\n",
    ];

    for source in documents {
        // Chunk sizes exercise every character boundary, multi-character
        // splits inside UTF-8/CRLF/fence markers, and larger streaming chunks.
        for chunk_size in [1, 2, 3, 7] {
            assert_streamed_source_matches_full(source, chunk_size);
        }
    }

    // Every single split point on the compact tricky fixtures (including
    // unclosed frontmatter and the streamed thematic-break/frontmatter case).
    for source in [
        "Intro\n\n---\nkey: value\n---\n",
        "---\ntitle: Draft\n\n# Body\n\nparagraph\n",
        "one\ntwo\n===\n",
        "| a | b |\n| :-- | --: |\n\nAfter",
        "Cost $5 and $10.",
        "你好 😀\r\nnext",
    ] {
        assert_all_char_splits_match_full(source);
    }
}

/// Deterministic ~50 KiB streaming chat fixture used by the promotion
/// benchmark. It contains frontmatter, headings, paragraphs with emphasis,
/// links and inline code, ordered/unordered/task lists, a blockquote with a
/// lazy continuation, fenced code, GFM tables, currency prose, and a final
/// footnote reference/definition (so the final appends exercise the
/// whole-document path while earlier appends use the last-block fast path).
fn streaming_chat_fixture(target_bytes: usize) -> String {
    let mut source = String::from(
        "---\ntitle: Streaming chat benchmark\ntags: [chat, streaming]\n---\n\n",
    );
    let mut index = 0usize;
    while source.len() < target_bytes {
        index += 1;
        source.push_str(&format!(
            "## Section {index}\n\nParagraph {index} with **bold text**, *italic text*, ~~strikethrough~~, `inline code`, and a [documentation link](https://example.com/docs/{index}). Prices like $5 and $10 stay prose.\n\n- first item {index}\n- second item with `code`\n  - nested item\n- third item\n\n1. ordered one\n2. ordered two\n\n- [x] completed task {index}\n- [ ] open task {index}\n\n> Blockquote {index}\nlazy continuation line\n\n```rust\nfn section_{index}(value: usize) -> usize {{\n    value + {index}\n}}\n```\n\n| name | value | note |\n| :--- | ---: | :--- |\n| alpha | {index} | **bold** |\n| beta | {index} | `code` |\n\n"
        ));
    }
    source.push_str("Final paragraph references a note[^note].\n\n[^note]: Final footnote body.\n");
    source
}

const STREAMING_CHAT_FIXTURE_BYTES: usize = 50 * 1024;

fn benchmark_options(
    backend: MarkdownBackend,
    revision: usize,
    pending_text: &str,
    append: bool,
) -> UpdateOptions {
    UpdateOptions {
        revision,
        pending_text: pending_text.to_string(),
        append,
        mode: if append {
            ParseMode::Compatible
        } else {
            ParseMode::Replace
        },
        markdown_extensions: Arc::default(),
        markdown_backend: backend,
        mordant_options: MordantOptions::default(),
    }
}

fn stream_fixture(
    backend: &MarkdownBackend,
    fixture: &str,
    chunk_bytes: usize,
) -> (ParsedContent, usize, usize) {
    let mut content = parse_content(
        TextViewFormat::Markdown,
        ParsedContent::default(),
        &benchmark_options(backend.clone(), 1, "", false),
    )
    .expect("initial empty parse");
    let mut revision = 1usize;
    let mut full_parses = 0usize;
    let mut whole_appends = 0usize;
    let mut cursor = 0usize;
    while cursor < fixture.len() {
        let mut end = (cursor + chunk_bytes).min(fixture.len());
        while end < fixture.len() && !fixture.is_char_boundary(end) {
            end += 1;
        }
        let chunk = &fixture[cursor..end];
        revision += 1;
        let options = benchmark_options(backend.clone(), revision, chunk, true);
        let next = parse_content(TextViewFormat::Markdown, content.clone(), &options)
            .expect("append parse");
        let update = ParsedUpdate::new(&options, Ok(next.clone()));
        if update.full_parse {
            full_parses += 1;
        }
        if update.whole_append {
            whole_appends += 1;
        }
        content = next;
        cursor = end;
    }
    (content, full_parses, whole_appends)
}

#[test]
fn streaming_chat_fixture_harness_sanity() {
    let fixture = streaming_chat_fixture(STREAMING_CHAT_FIXTURE_BYTES);
    assert!(
        (48 * 1024..=54 * 1024).contains(&fixture.len()),
        "fixture size {} is not about 50 KB",
        fixture.len()
    );

    let (mordant, _, _) = stream_fixture(&MarkdownBackend::Mordant, &fixture, 4096);
    assert_eq!(mordant.document.source.as_ref(), fixture.as_str());
    let full = parse_full(&fixture);
    assert_eq!(mordant.document.blocks, full.document.blocks);
    assert_eq!(mordant.document.footnotes, full.document.footnotes);

    let (native, _, _) = stream_fixture(&MarkdownBackend::Native, &fixture, 4096);
    assert_eq!(native.document.source.as_ref(), fixture.as_str());
}

/// Promotion benchmark: Mordant append/reparse latency vs the existing
/// `markdown-rs` native backend on a ~50 KiB streaming chat fixture.
///
/// Run in release with:
///   cargo test --release --manifest-path patches/gpui-base/Cargo.toml --features test-support,mordant --lib mordant_append_benchmark_vs_native_50kb -- --ignored --nocapture
///
/// The benchmark drives the same `parse_content` append path used by
/// `TextViewState` streaming (last-block fast path, whole-append guards, and
/// `ParsedUpdate::new` accounting), with 256-byte streaming chunks.
#[test]
#[ignore = "run explicitly with --ignored --nocapture to measure append latency"]
fn mordant_append_benchmark_vs_native_50kb() {
    use std::time::{Duration, Instant};

    fn median(mut values: Vec<Duration>) -> Duration {
        values.sort_unstable();
        values[values.len() / 2]
    }

    fn run_once(
        backend: &MarkdownBackend,
        fixture: &str,
        chunk_bytes: usize,
    ) -> (Duration, Duration, usize, usize, usize, usize) {
        let mut content = parse_content(
            TextViewFormat::Markdown,
            ParsedContent::default(),
            &benchmark_options(backend.clone(), 1, "", false),
        )
        .expect("initial empty parse");
        let mut revision = 1usize;
        let mut per_append = Vec::new();
        let mut full_parses = 0usize;
        let mut whole_appends = 0usize;
        let mut cursor = 0usize;
        while cursor < fixture.len() {
            let mut end = (cursor + chunk_bytes).min(fixture.len());
            while end < fixture.len() && !fixture.is_char_boundary(end) {
                end += 1;
            }
            let chunk = &fixture[cursor..end];
            revision += 1;
            let options = benchmark_options(backend.clone(), revision, chunk, true);
            let start = Instant::now();
            let next = parse_content(TextViewFormat::Markdown, content.clone(), &options)
                .expect("append parse");
            per_append.push(start.elapsed());
            let update = ParsedUpdate::new(&options, Ok(next.clone()));
            if update.full_parse {
                full_parses += 1;
            }
            if update.whole_append {
                whole_appends += 1;
            }
            content = next;
            cursor = end;
        }
        assert_eq!(content.document.source.as_ref(), fixture);
        let appends = per_append.len();
        (
            per_append.iter().copied().sum(),
            median(per_append),
            appends,
            full_parses,
            whole_appends,
            content.document.blocks.len(),
        )
    }

    let fixture = streaming_chat_fixture(STREAMING_CHAT_FIXTURE_BYTES);
    let chunk_bytes = 256usize;
    let mut append_count = 0usize;
    let mut cursor = 0usize;
    while cursor < fixture.len() {
        let mut end = (cursor + chunk_bytes).min(fixture.len());
        while end < fixture.len() && !fixture.is_char_boundary(end) {
            end += 1;
        }
        append_count += 1;
        cursor = end;
    }
    let reps = 5usize;

    // Warm up both parsers before measuring.
    let _ = run_once(&MarkdownBackend::Mordant, &fixture, chunk_bytes);
    let _ = run_once(&MarkdownBackend::Native, &fixture, chunk_bytes);

    let mut mordant_totals = Vec::new();
    let mut native_totals = Vec::new();
    let mut mordant_medians = Vec::new();
    let mut native_medians = Vec::new();
    let mut mordant_counts = (0, 0, 0, 0);
    let mut native_counts = (0, 0, 0, 0);
    for _ in 0..reps {
        let (total, median, appends, full, whole, blocks) =
            run_once(&MarkdownBackend::Mordant, &fixture, chunk_bytes);
        mordant_totals.push(total);
        mordant_medians.push(median);
        mordant_counts = (appends, full, whole, blocks);

        let (total, median, appends, full, whole, blocks) =
            run_once(&MarkdownBackend::Native, &fixture, chunk_bytes);
        native_totals.push(total);
        native_medians.push(median);
        native_counts = (appends, full, whole, blocks);
    }

    let mordant_total_median = median(mordant_totals.clone());
    let native_total_median = median(native_totals.clone());
    let mordant_append_median = median(mordant_medians);
    let native_append_median = median(native_medians);
    let total_ratio = mordant_total_median.as_secs_f64() / native_total_median.as_secs_f64();
    let median_ratio =
        mordant_append_median.as_secs_f64() / native_append_median.as_secs_f64();

    println!("=== Mordant vs native 50 KB streaming append benchmark ===");
    println!(
        "fixture: {} bytes, {} appends at {} byte chunks, {reps} measured reps after warmup",
        fixture.len(),
        append_count,
        chunk_bytes
    );
    println!(
        "mordant: total median {:?}, per-append median {:?}, appends={} full_parses={} whole_appends={} final_blocks={}",
        mordant_total_median,
        mordant_append_median,
        mordant_counts.0,
        mordant_counts.1,
        mordant_counts.2,
        mordant_counts.3
    );
    println!(
        "native:  total median {:?}, per-append median {:?}, appends={} full_parses={} whole_appends={} final_blocks={}",
        native_total_median,
        native_append_median,
        native_counts.0,
        native_counts.1,
        native_counts.2,
        native_counts.3
    );
    println!(
        "mordant total samples: {:?}",
        mordant_totals
            .iter()
            .map(|duration| duration.as_secs_f64() * 1000.0)
            .collect::<Vec<_>>()
    );
    println!(
        "native total samples: {:?}",
        native_totals
            .iter()
            .map(|duration| duration.as_secs_f64() * 1000.0)
            .collect::<Vec<_>>()
    );
    println!(
        "ratio (mordant/native): total {:.3}x ({:+.1}%), per-append median {:.3}x ({:+.1}%)",
        total_ratio,
        (total_ratio - 1.0) * 100.0,
        median_ratio,
        (median_ratio - 1.0) * 100.0
    );
    println!(
        "promotion criterion (no >10% append-reparse regression): {}",
        if total_ratio <= 1.10 && median_ratio <= 1.10 {
            "PASS"
        } else {
            "FAIL"
        }
    );
    assert!(mordant_counts.0 == append_count && native_counts.0 == append_count);

    // Diagnostic: isolate the checked task-list `[x]` marker, which the
    // Mordant tail guard conservatively treats as a possible reference label
    // and therefore re-parses the whole document once per section.
    let diagnostic_fixture = fixture.replace("- [x] ", "- [ ] ");
    if diagnostic_fixture != fixture {
        let _ = run_once(&MarkdownBackend::Mordant, &diagnostic_fixture, chunk_bytes);
        let _ = run_once(&MarkdownBackend::Native, &diagnostic_fixture, chunk_bytes);
        let mut diag_mordant = Vec::new();
        let mut diag_native = Vec::new();
        let mut diag_mordant_full = 0usize;
        let mut diag_native_full = 0usize;
        for _ in 0..3 {
            let (total, _, _, full, _, _) =
                run_once(&MarkdownBackend::Mordant, &diagnostic_fixture, chunk_bytes);
            diag_mordant.push(total);
            diag_mordant_full = full;
            let (total, _, _, full, _, _) =
                run_once(&MarkdownBackend::Native, &diagnostic_fixture, chunk_bytes);
            diag_native.push(total);
            diag_native_full = full;
        }
        let diag_mordant = median(diag_mordant);
        let diag_native = median(diag_native);
        let diag_ratio = diag_mordant.as_secs_f64() / diag_native.as_secs_f64();
        println!(
            "diagnostic without checked `[x]` markers: mordant total median {:?} (full_parses={diag_mordant_full}), native total median {:?} (full_parses={diag_native_full}), ratio {:.3}x ({:+.1}%)",
            diag_mordant,
            diag_native,
            diag_ratio,
            (diag_ratio - 1.0) * 100.0
        );
    }
}

#[test]
fn streamed_leading_whitespace_and_indented_first_block_match_full_parse() {
    let options = MordantOptions::default();

    // A whitespace-only initial document has no reusable last block span; the
    // append must reparse from byte zero so the leading space still contributes
    // to an indented code block instead of turning `***` into a thematic break.
    assert_chunks_match_full_with_options(" ", &["   ***\n"], &options);

    // CommonMark example 1: splitting the leading tab off must preserve the
    // indented code block kind (not reclassify the rest as a paragraph).
    let example_1 = "\tfoo\tbaz\t\tbim\n";
    assert_chunks_match_full_with_options("\t", &["foo\tbaz\t\tbim\n"], &options);
    assert_all_char_splits_match_full_with_options(example_1, &options);

    // Leading spaces combined with headings, fences and lists at every split.
    for source in [
        "   # Heading\n",
        "    # indented code, not a heading\n",
        "   ```rust\n   fn main() {}\n   ```\n",
        "  - item\n    - nested item\n",
        " \t  ***\n",
    ] {
        assert_all_char_splits_match_full_with_options(source, &options);
    }
    for chunk_size in [1usize, 2, 3] {
        for source in [
            "   # Heading\n\nAfter\n",
            "   ```rust\nfn main() {}\n```\n",
            "  - one\n  - two\n",
        ] {
            assert_streamed_source_matches_full(source, chunk_size);
        }
    }

    // Repeated tiny appends of leading whitespace before content.
    assert_chunks_match_full_with_options(
        "",
        &[" ", "  ", "\t", "   # not a heading\n"],
        &options,
    );
    assert_chunks_match_full_with_options("", &[" ", " ", " ", " ", "***\n"], &options);
}

#[test]
fn streamed_list_marker_completion_merges_with_previous_list() {
    let options = MordantOptions::default();
    for source in [
        "1. foo\n2.\n3. bar\n",
        "1. a\n\n  2. b\n\n   3. c\n",
        "1. a\n\n  2. b\n\n    3. c\n",
    ] {
        assert_all_char_splits_match_full_with_options(source, &options);
    }
}

#[test]
fn streamed_partial_html_reclassification_matches_full_parse() {
    for options in [
        MordantOptions::default(),
        MordantOptions::default().with_raw_html(true),
    ] {
        // The review repro: completing `</pre>` turns the trailing block into
        // inline HTML that must merge back into the preceding paragraph.
        assert_chunks_match_full_with_options("a\n</p", &["re>\n"], &options);

        // Interrupted tag names and complete prefixes at the boundary.
        assert_chunks_match_full_with_options("a\n</", &["p", "re", ">", "\n"], &options);
        assert_chunks_match_full_with_options("a\n<", &["/pre>\n"], &options);
        assert_chunks_match_full_with_options("a\n", &["</pre>\n"], &options);
        assert_chunks_match_full_with_options("a\n</pre>", &["\n"], &options);
        assert_chunks_match_full_with_options("a\n</pr", &["e", ">", "\n"], &options);
        // Tag-name completion without `>` can still start an HTML block type.
        assert_chunks_match_full_with_options("a\n<pr", &["e\n"], &options);
        assert_chunks_match_full_with_options("a\n<!-- co", &["mment", " -->", "\n"], &options);

        // Raw HTML block/inline transitions across every character split.
        for source in [
            "a\n</pre>\n",
            "<div>\nraw <span>html</span>\n</div>\n\nInline <em>tag</em> and <!-- c -->.\n",
            "a\n<span>inline</span>\n",
        ] {
            assert_all_char_splits_match_full_with_options(source, &options);
        }
    }
}

#[test]
fn streamed_bare_cr_and_mixed_frontmatter_match_full_parse() {
    let options = MordantOptions::default();
    for source in [
        "---\rtitle: Draft\r---\r\r# Body\r",
        "---\rtitle: Draft\r---\r\n\r\n# Body\r",
        "---\r\ntitle: Draft\r---\r\n\r\n# Body\r\n",
        "---\r\ntitle: Draft\r\n---\r\n\r\n# Body\r",
    ] {
        // Every split plus repeated one-character appends must match a full
        // parse and never duplicate/overlap frontmatter source.
        assert_all_char_splits_match_full_with_options(source, &options);
        let chars = source
            .char_indices()
            .map(|(start, ch)| &source[start..start + ch.len_utf8()])
            .collect::<Vec<_>>();
        assert_chunks_match_full_with_options("", &[source], &options);
        assert_chunks_match_full_with_options("", &chars, &options);
    }
}

#[gpui::test]
fn public_text_view_state_streaming_matches_full_parse_for_whitespace_html_and_cr(
    cx: &mut TestAppContext,
) {
    cx.update(crate::init);

    fn make_state(
        cx: &mut TestAppContext,
        text: &str,
        options: &MordantOptions,
    ) -> Entity<TextViewState> {
        let options = options.clone();
        cx.update(|cx| {
            cx.new(|cx| {
                TextViewState::markdown_with_backend(
                    text,
                    MarkdownBackend::Mordant,
                    options,
                    cx,
                )
            })
        })
    }

    let cases: &[(&str, &[&str], bool)] = &[
        (" ", &["   ***\n"], false),
        ("\t", &["foo\tbaz\t\tbim\n"], false),
        ("", &[" ", "  ", "\t", "   # not a heading\n"], false),
        ("", &["---\r", "title: Draft\r", "---\r", "\r# Body\r"], false),
        (
            "",
            &["---\r", "title: Draft\r", "---\r\n", "\r\n# Body\r"],
            false,
        ),
        ("a\n</p", &["re>\n"], false),
        ("a\n</p", &["re>\n"], true),
        ("a\n</", &["p", "re", ">", "\n"], false),
    ];

    for &(initial, chunks, raw_html) in cases {
        let options = MordantOptions::default().with_raw_html(raw_html);
        let streamed = make_state(cx, initial, &options);
        cx.run_until_parked();
        let mut text = initial.to_string();
        for chunk in chunks {
            text.push_str(chunk);
            streamed.update(cx, |state, cx| state.push_str(chunk, cx));
            cx.run_until_parked();
        }

        let full = make_state(cx, &text, &options);
        cx.run_until_parked();
        let streamed_snapshot = streamed.read_with(cx, |state, _| {
            (
                state.source().as_str().to_string(),
                state.rendered_text().as_str().to_string(),
                state.parsed_content.document.blocks.clone(),
            )
        });
        let full_snapshot = full.read_with(cx, |state, _| {
            (
                state.source().as_str().to_string(),
                state.rendered_text().as_str().to_string(),
                state.parsed_content.document.blocks.clone(),
            )
        });
        assert_eq!(streamed_snapshot.0, text);
        assert_eq!(
            streamed_snapshot.1, full_snapshot.1,
            "rendered text mismatch for {initial:?} + {chunks:?} (raw_html={raw_html})"
        );
        assert_eq!(
            streamed_snapshot.2, full_snapshot.2,
            "block shape mismatch for {initial:?} + {chunks:?} (raw_html={raw_html})"
        );
        if text.starts_with("---\r") {
            assert_eq!(
                streamed_snapshot.1.matches("title: Draft").count(),
                1,
                "bare-CR metadata duplicated in rendered text: {:?}",
                streamed_snapshot.1
            );
        }
    }
}

#[test]
#[ignore = "exhaustive 652-example CommonMark streaming split probe; run explicitly with --ignored --nocapture"]
fn commonmark_corpus_streaming_splits_match_full_parse_exhaustively() {
    #[derive(serde::Deserialize)]
    struct FixtureFile {
        examples: Vec<FixtureExample>,
    }

    #[derive(serde::Deserialize)]
    struct FixtureExample {
        example: usize,
        section: String,
        markdown: String,
    }

    let fixture: FixtureFile =
        serde_json::from_str(include_str!("format/fixtures/commonmark_0_31_2.json"))
            .expect("corpus fixture JSON is well formed");
    assert_eq!(fixture.examples.len(), 652);

    let mut mismatches = Vec::new();
    let mut splits_checked = 0usize;
    let mut examples_with_mismatches = 0usize;
    for example in &fixture.examples {
        let source = example.markdown.as_str();
        let full = parse_full(source);
        for split in 0..=source.len() {
            if !source.is_char_boundary(split) {
                continue;
            }
            splits_checked += 1;
            let (prefix, tail) = source.split_at(split);
            let mut content = parse_full(prefix);
            append(&mut content, tail, 2);
            if content.document.blocks != full.document.blocks
                || content.document.text() != full.document.text()
                || content.document.source.as_ref() != source
                || content.document.footnotes != full.document.footnotes
                || content.document.frontmatter_open != full.document.frontmatter_open
                || content.document.frontmatter_block != full.document.frontmatter_block
            {
                examples_with_mismatches += 1;
                mismatches.push(format!(
                    "{} example {} ({}), split {split}: streamed={:?} full={:?}",
                    example.section,
                    example.example,
                    source.escape_debug(),
                    content.document.text(),
                    full.document.text()
                ));
                break;
            }
        }
    }
    eprintln!(
        "checked {splits_checked} char-boundary splits across {} CommonMark examples; {examples_with_mismatches} examples mismatched",
        fixture.examples.len()
    );
    assert!(
        mismatches.is_empty(),
        "{} examples differed between streamed and full parse:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
