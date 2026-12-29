use super::*;

use crate::text::node::{
    BlockNode, CodeBlock, ColumnumnAlign, InlineNode, Paragraph, TextScript,
};

fn parse_doc(source: &str, options: &MordantOptions) -> ParsedDocument {
    let mut cx = NodeContext::default();
    parse(source, options, &mut cx).expect("Mordant parse")
}

fn span_range(
    span: Span,
    base: usize,
    source_len: usize,
    source: &str,
    what: &str,
) -> Range<usize> {
    assert!(
        span.start >= base && span.end >= span.start && span.end <= base + source_len,
        "{what}: span {span:?} outside {base}..{}",
        base + source_len
    );
    let range = span.start - base..span.end - base;
    assert!(
        source.is_char_boundary(range.start) && source.is_char_boundary(range.end),
        "{what}: span {span:?} not on UTF-8 boundaries"
    );
    range
}

fn check_range(range: &Range<usize>, source: &str, parent: Option<&Range<usize>>, what: &str) {
    assert!(range.start <= range.end, "{what}: reversed range {range:?}");
    assert!(
        range.end <= source.len(),
        "{what}: range {range:?} past source"
    );
    assert!(
        source.is_char_boundary(range.start) && source.is_char_boundary(range.end),
        "{what}: range {range:?} not on UTF-8 boundaries"
    );
    if let Some(parent) = parent {
        assert!(
            range.start >= parent.start && range.end <= parent.end,
            "{what}: range {range:?} outside parent {parent:?}"
        );
    }
}

fn is_synthetic_backlink(node: &InlineNode) -> bool {
    node.as_image().is_none()
        && node.as_custom().is_none()
        && node.source_segments.is_empty()
        && node.text().contains('\u{21A9}')
}

fn validate_paragraph(
    paragraph: &Paragraph,
    source: &str,
    base: usize,
    parent: Option<Range<usize>>,
    in_heading: bool,
) -> Option<Range<usize>> {
    let own = paragraph
        .span
        .map(|span| span_range(span, base, source.len(), source, "paragraph"));
    if let Some(range) = &own {
        check_range(range, source, parent.as_ref(), "paragraph");
    } else {
        let synthetic = paragraph
            .children
            .iter()
            .all(|node| node.text().is_empty() || is_synthetic_backlink(node));
        assert!(
            in_heading || synthetic,
            "paragraph has no source span and is not synthetic: {paragraph:?}"
        );
    }
    let bound = own.clone().or(parent);

    let mut previous_end = None;
    for node in &paragraph.children {
        for (range, _) in node.mark_runs() {
            assert!(
                range.start <= range.end && range.end <= node.text().len(),
                "mark {range:?} outside inline text {:?}",
                node.text()
            );
        }
        for range in node.soft_break_ranges() {
            assert!(
                range.start <= range.end && range.end <= node.text().len(),
                "soft break {range:?} outside inline text {:?}",
                node.text()
            );
        }

        let range = if let Some(image) = node.as_image() {
            let span = image.span.expect("image span");
            let range = span_range(span, base, source.len(), source, "image");
            check_range(&range, source, bound.as_ref(), "image");
            assert!(
                node.text().is_empty(),
                "image node carries text {:?}",
                node.text()
            );
            Some(range)
        } else if let Some(custom) = node.as_custom() {
            let span = custom.source_range().expect("custom inline source range");
            let range = span_range(
                Span {
                    start: span.start,
                    end: span.end,
                },
                base,
                source.len(),
                source,
                "custom inline",
            );
            check_range(&range, source, bound.as_ref(), "custom inline");
            assert_eq!(
                custom.as_text(),
                &source[range.clone()],
                "custom {} fallback text",
                custom.name()
            );
            Some(range)
        } else if node.text().is_empty() {
            None
        } else if is_synthetic_backlink(node) {
            None
        } else {
            assert!(
                !node.source_segments.is_empty(),
                "inline text {:?} has no source mapping",
                node.text()
            );
            let mut rendered_cursor = 0;
            let mut source_cursor = 0;
            let mut first_source = None;
            let mut last_source = 0;
            for segment in &node.source_segments {
                assert_eq!(
                    segment.rendered.start,
                    rendered_cursor,
                    "inline {:?}: rendered gaps in source segments",
                    node.text()
                );
                assert!(
                    segment.rendered.end > segment.rendered.start
                        && segment.rendered.end <= node.text().len(),
                    "inline {:?}: rendered segment {:?} outside text",
                    node.text(),
                    segment.rendered
                );
                assert!(
                    segment.source.start >= base
                        && segment.source.end > segment.source.start
                        && segment.source.end <= base + source.len(),
                    "inline {:?}: source segment {:?} outside source",
                    node.text(),
                    segment.source
                );
                let local = segment.source.start - base..segment.source.end - base;
                assert!(
                    source.is_char_boundary(local.start) && source.is_char_boundary(local.end),
                    "inline {:?}: source segment {:?} not on UTF-8 boundaries",
                    node.text(),
                    segment.source
                );
                check_range(&local, source, bound.as_ref(), "inline segment");
                if segment.linear {
                    assert_eq!(
                        segment.rendered.len(),
                        segment.source.len(),
                        "inline {:?}: linear segment length differs",
                        node.text()
                    );
                }
                assert!(
                    local.start >= source_cursor,
                    "inline {:?}: source segments out of order",
                    node.text()
                );
                source_cursor = local.end;
                rendered_cursor = segment.rendered.end;
                first_source.get_or_insert(local.start);
                last_source = local.end;
            }
            assert_eq!(
                rendered_cursor,
                node.text().len(),
                "inline {:?}: source segments do not cover visible text",
                node.text()
            );
            let start = first_source.expect("non-empty text has a segment");
            Some(start..last_source)
        };

        if let Some(range) = range {
            if let Some(previous_end) = previous_end {
                assert!(
                    range.start >= previous_end,
                    "inline siblings overlap or go backwards: {previous_end} then {range:?}"
                );
            }
            previous_end = Some(range.end);
        }
    }
    own
}

fn validate_code_block(
    code_block: &CodeBlock,
    source: &str,
    base: usize,
    parent: Option<&Range<usize>>,
) -> Range<usize> {
    let span = code_block.span.expect("code block span");
    let range = span_range(span, base, source.len(), source, "code block");
    check_range(&range, source, parent, "code block");
    let code = code_block.code();
    let mut rendered_cursor = 0;
    let mut source_cursor = 0;
    for segment in &code_block.source_segments {
        assert_eq!(
            segment.rendered.start, rendered_cursor,
            "code segment rendered gap in {code:?}"
        );
        assert!(
            segment.rendered.end > segment.rendered.start && segment.rendered.end <= code.len(),
            "code segment rendered {:?} outside code {code:?}",
            segment.rendered
        );
        assert!(
            segment.source.start >= base
                && segment.source.end > segment.source.start
                && segment.source.end <= base + source.len(),
            "code segment source {:?} outside source",
            segment.source
        );
        let local = segment.source.start - base..segment.source.end - base;
        check_range(&local, source, Some(&range), "code segment");
        if segment.linear {
            assert_eq!(segment.rendered.len(), segment.source.len());
        }
        assert!(
            local.start >= source_cursor,
            "code segments out of order in {code:?}"
        );
        rendered_cursor = segment.rendered.end;
        source_cursor = local.end;
    }
    assert_eq!(
        rendered_cursor,
        code.len(),
        "code segments do not cover code {code:?}"
    );
    range
}

fn validate_block(
    block: &BlockNode,
    source: &str,
    base: usize,
    parent: Option<&Range<usize>>,
    in_heading: bool,
) -> Option<Range<usize>> {
    match block {
        BlockNode::Root { children, span, .. } => {
            assert!(span.is_none());
            validate_children(children, source, base, parent, false, true);
            None
        }
        BlockNode::Paragraph(paragraph) => {
            validate_paragraph(paragraph, source, base, parent.cloned(), in_heading)
        }
        BlockNode::Heading {
            children, span, ..
        } => {
            let range = span_range(
                span.expect("heading span"),
                base,
                source.len(),
                source,
                "heading",
            );
            check_range(&range, source, parent, "heading");
            validate_paragraph(children, source, base, Some(range.clone()), true);
            Some(range)
        }
        BlockNode::Blockquote { children, span } => {
            let range = span_range(
                span.expect("blockquote span"),
                base,
                source.len(),
                source,
                "blockquote",
            );
            check_range(&range, source, parent, "blockquote");
            validate_children(children, source, base, Some(&range), false, true);
            Some(range)
        }
        BlockNode::List {
            children, span, ..
        } => {
            let range = match span {
                Some(span) => {
                    let range = span_range(*span, base, source.len(), source, "list");
                    check_range(&range, source, parent, "list");
                    Some(range)
                }
                None => None,
            };
            // A synthetic footnote list has no span and its items stay in
            // footnote-number order, which need not be source order.
            validate_children(
                children,
                source,
                base,
                range.as_ref().or(parent),
                false,
                range.is_some(),
            );
            range
        }
        BlockNode::ListItem {
            children, span, ..
        } => {
            let range = span_range(
                span.expect("list item span"),
                base,
                source.len(),
                source,
                "list item",
            );
            check_range(&range, source, parent, "list item");
            validate_children(children, source, base, Some(&range), false, true);
            Some(range)
        }
        BlockNode::CodeBlock(code_block) => {
            Some(validate_code_block(code_block, source, base, parent))
        }
        BlockNode::Table(table) => {
            let range = span_range(
                table.span.expect("table span"),
                base,
                source.len(),
                source,
                "table",
            );
            check_range(&range, source, parent, "table");
            let mut previous_end = None;
            for row in &table.children {
                for cell in &row.children {
                    let cell_range = validate_paragraph(
                        &cell.children,
                        source,
                        base,
                        Some(range.clone()),
                        false,
                    );
                    if let (Some(cell_range), Some(previous_end)) =
                        (cell_range.as_ref(), previous_end)
                    {
                        assert!(
                            cell_range.start >= previous_end,
                            "table cell ranges overlap or go backwards: {previous_end} then {cell_range:?}"
                        );
                    }
                    if let Some(cell_range) = cell_range {
                        previous_end = Some(cell_range.end);
                    }
                }
            }
            Some(range)
        }
        BlockNode::Custom { node, .. } => {
            let span = node.source_range().expect("custom block source range");
            let range = span_range(
                Span {
                    start: span.start,
                    end: span.end,
                },
                base,
                source.len(),
                source,
                "custom block",
            );
            check_range(&range, source, parent, "custom block");
            assert_eq!(
                node.as_text(),
                &source[range.clone()],
                "custom block {} fallback text",
                node.name()
            );
            Some(range)
        }
        BlockNode::HorizontalRule { span } => {
            let range = span_range(
                span.expect("horizontal rule span"),
                base,
                source.len(),
                source,
                "horizontal rule",
            );
            check_range(&range, source, parent, "horizontal rule");
            Some(range)
        }
        BlockNode::Definition { span, .. } => {
            let range = span_range(
                span.expect("definition span"),
                base,
                source.len(),
                source,
                "definition",
            );
            check_range(&range, source, parent, "definition");
            Some(range)
        }
        other => panic!("unexpected block in Mordant output: {other:?}"),
    }
}

fn validate_children(
    blocks: &[BlockNode],
    source: &str,
    base: usize,
    parent: Option<&Range<usize>>,
    in_heading: bool,
    check_order: bool,
) {
    let mut previous_end = None;
    for block in blocks {
        if let Some(range) = validate_block(block, source, base, parent, in_heading) {
            if check_order {
                if let Some(previous_end) = previous_end {
                    assert!(
                        range.start >= previous_end,
                        "block ranges overlap or go backwards: {previous_end} then {range:?} in {block:?}"
                    );
                }
            }
            previous_end = Some(range.end);
        }
    }
}

fn validate_document(source: &str, base: usize, document: &ParsedDocument) {
    assert_eq!(document.source.as_ref(), source);
    validate_children(&document.blocks, source, base, None, false, true);
    if let Some(targets) = &document.footnotes {
        for (key, span) in targets.iter() {
            span_range(*span, base, source.len(), source, key.as_ref());
        }
    }
}

fn paragraph_of(block: &BlockNode) -> &Paragraph {
    let BlockNode::Paragraph(paragraph) = block else {
        panic!("expected paragraph, got {block:?}");
    };
    paragraph
}

fn has_link(node: &InlineNode, url: &str) -> bool {
    node.mark_runs().iter().any(|(_, mark)| {
        mark.link
            .as_ref()
            .is_some_and(|link| link.url.as_ref() == url)
    })
}

fn collect_code_blocks<'a>(blocks: &'a [BlockNode], out: &mut Vec<&'a CodeBlock>) {
    for block in blocks {
        match block {
            BlockNode::CodeBlock(code_block) => out.push(code_block),
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => collect_code_blocks(children, out),
            _ => {}
        }
    }
}

fn collect_custom_inline<'a>(paragraph: &'a Paragraph, out: &mut Vec<&'a crate::text::MarkdownNode>) {
    for node in &paragraph.children {
        if let Some(custom) = node.as_custom() {
            out.push(custom);
        }
    }
}

#[test]
fn core_blocks_inlines_and_source_spans_convert() {
    let source = "# Head *em* **strong** ~~strike~~ `code` [link](https://x \"t\") ![alt *x*](img.png)\n\n> quote **b**\n\n3. three\n4. four\n\n---\n";
    let options = MordantOptions::default();
    let document = parse_doc(source, &options);
    validate_document(source, 0, &document);

    let BlockNode::Heading {
        level,
        children,
        span,
    } = &document.blocks[0]
    else {
        panic!("expected heading");
    };
    assert_eq!(*level, 1);
    let heading_span = span.expect("heading span");
    assert_eq!(
        &source[heading_span.start..heading_span.end],
        "# Head *em* **strong** ~~strike~~ `code` [link](https://x \"t\") ![alt *x*](img.png)"
    );
    assert_eq!(children.text(), "Head em strong strike code link ");
    assert!(children.children.iter().any(|node| {
        node.text() == "em" && node.mark_runs().iter().any(|(_, mark)| mark.italic)
    }));
    assert!(children.children.iter().any(|node| {
        node.text() == "strong" && node.mark_runs().iter().any(|(_, mark)| mark.bold)
    }));
    assert!(children.children.iter().any(|node| {
        node.text() == "strike"
            && node
                .mark_runs()
                .iter()
                .any(|(_, mark)| mark.strikethrough)
    }));
    assert!(children.children.iter().any(|node| {
        node.text() == "code" && node.mark_runs().iter().any(|(_, mark)| mark.code)
    }));
    let link = children
        .children
        .iter()
        .find(|node| node.text() == "link")
        .unwrap();
    assert!(link.mark_runs().iter().any(|(_, mark)| {
        mark.link.as_ref().is_some_and(|link| {
            link.url.as_ref() == "https://x" && link.title.as_deref() == Some("t")
        })
    }));
    let image = children
        .children
        .iter()
        .find_map(InlineNode::as_image)
        .expect("image");
    assert_eq!(image.url.as_ref(), "img.png");
    assert_eq!(image.alt.as_deref(), Some("alt x"));
    let image_span = image.span.expect("image span");
    assert_eq!(
        &source[image_span.start..image_span.end],
        "![alt *x*](img.png)"
    );

    let BlockNode::Blockquote {
        children: quote_children,
        span: quote_span,
    } = &document.blocks[1]
    else {
        panic!("expected blockquote");
    };
    assert_eq!(quote_children.len(), 1);
    assert_eq!(paragraph_of(&quote_children[0]).text(), "quote b");
    assert!(quote_span.is_some());

    let BlockNode::List {
        children: items,
        ordered,
        start,
        ..
    } = &document.blocks[2]
    else {
        panic!("expected list");
    };
    assert!(*ordered);
    assert_eq!(*start, Some(3));
    assert_eq!(items.len(), 2);
    for (item, expected) in items.iter().zip(["three", "four"]) {
        let BlockNode::ListItem {
            children,
            spread,
            ..
        } = item
        else {
            panic!("expected list item");
        };
        assert!(!spread);
        assert_eq!(paragraph_of(&children[0]).text(), expected);
    }

    let BlockNode::HorizontalRule { span } = &document.blocks[3] else {
        panic!("expected horizontal rule");
    };
    let hr_span = span.expect("hr span");
    assert_eq!(&source[hr_span.start..hr_span.end], "---");
}

#[test]
fn gfm_tasks_tables_and_strikethrough_convert() {
    let source = "- [x] done\n- [ ] todo\n\n| a | b |\n| :-- | --: |\n| 1 | 2 |\n";
    let document = parse_doc(source, &MordantOptions::default());
    validate_document(source, 0, &document);

    let BlockNode::List {
        children: items,
        ordered,
        ..
    } = &document.blocks[0]
    else {
        panic!("expected task list");
    };
    assert!(!ordered);
    assert_eq!(items.len(), 2);
    for (item, (checked, expected_marker, text)) in items
        .iter()
        .zip([(true, "[x]", "done"), (false, "[ ]", "todo")])
    {
        let BlockNode::ListItem {
            children,
            checked: item_checked,
            task_marker,
            spread,
            ..
        } = item
        else {
            panic!("expected list item");
        };
        assert_eq!(*item_checked, Some(checked));
        assert!(!spread);
        let marker = task_marker.expect("task marker span");
        assert_eq!(&source[marker.start..marker.end], expected_marker);
        assert_eq!(paragraph_of(&children[0]).text(), text);
    }
    let BlockNode::Table(table) = &document.blocks[1] else {
        panic!("expected table");
    };
    assert_eq!(
        table.column_aligns,
        vec![ColumnumnAlign::Left, ColumnumnAlign::Right]
    );
    assert_eq!(table.children.len(), 2);
    let texts: Vec<String> = table
        .children
        .iter()
        .map(|row| {
            row.children
                .iter()
                .map(|cell| cell.children.text())
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect();
    assert_eq!(texts, ["a|b", "1|2"]);
    for row in &table.children {
        for cell in &row.children {
            let span = cell.children.span.expect("cell paragraph span");
            assert_eq!(&source[span.start..span.end], cell.children.text());
        }
    }

    let loose = "- a\n\n- b\n\n  second para\n";
    let loose_doc = parse_doc(loose, &MordantOptions::default());
    validate_document(loose, 0, &loose_doc);
    let BlockNode::List {
        children: loose_items,
        ..
    } = &loose_doc.blocks[0]
    else {
        panic!("expected loose list");
    };
    for item in loose_items {
        let BlockNode::ListItem { spread, .. } = item else {
            panic!("expected item");
        };
        assert!(*spread);
    }
}

#[test]
fn frontmatter_is_opaque_and_incomplete_frontmatter_stays_readable() {
    let source = "---\ntitle: Hello\ncount: 2\nlist:\n  - a\n---\n\nBody";
    let document = parse_doc(source, &MordantOptions::default());
    validate_document(source, 0, &document);
    assert!(!document.parses_whole());
    assert!(!document.frontmatter_open);
    let BlockNode::Custom { node, .. } = &document.blocks[0] else {
        panic!("expected frontmatter custom block");
    };
    assert_eq!(node.name(), FRONTMATTER_EXTENSION_KIND);
    let close = source.rfind("\n---").unwrap() + 1;
    let range = node.source_range().expect("frontmatter range");
    assert_eq!(range, 0..close + 3);
    assert_eq!(node.as_text(), &source[..close + 3]);
    assert_eq!(node.as_markdown(), &source[..close + 3]);
    assert_eq!(node.accessibility_name(), "Frontmatter");
    let data = node.data::<FrontmatterData>().expect("frontmatter data");
    assert_eq!(data.raw_yaml, "title: Hello\ncount: 2\nlist:\n  - a");
    assert_eq!(
        data.entries
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect::<Vec<_>>(),
        vec![("title", "Hello"), ("count", "2"), ("list", "[a]")]
    );
    assert_eq!(paragraph_of(&document.blocks[1]).text(), "Body");

    let crlf = "---\r\ntitle: Hello\r\ncount: 2\r\n---\r\n\r\nBody";
    let crlf_doc = parse_doc(crlf, &MordantOptions::default());
    validate_document(crlf, 0, &crlf_doc);
    let BlockNode::Custom { node, .. } = &crlf_doc.blocks[0] else {
        panic!("expected CRLF frontmatter custom block");
    };
    let close = crlf.rfind("\r\n---").unwrap() + 2;
    assert_eq!(node.source_range(), Some(0..close + 3));
    assert_eq!(&crlf[..close + 3], node.as_text());
    let data = node.data::<FrontmatterData>().expect("frontmatter data");
    assert_eq!(data.raw_yaml, "title: Hello\r\ncount: 2");
    assert_eq!(paragraph_of(&crlf_doc.blocks[1]).text(), "Body");

    let non_mapping = "---\n- a\n- b\n---\n\nBody";
    let non_mapping_doc = parse_doc(non_mapping, &MordantOptions::default());
    validate_document(non_mapping, 0, &non_mapping_doc);
    let BlockNode::Custom { node, .. } = &non_mapping_doc.blocks[0] else {
        panic!("expected non-mapping frontmatter custom block");
    };
    assert_eq!(node.name(), FRONTMATTER_EXTENSION_KIND);
    assert!(node.data::<FrontmatterData>().unwrap().entries.is_empty());
    assert_eq!(node.as_text(), "---\n- a\n- b\n---");

    let unclosed = "---\ntitle: Hello\n\nBody **x**";
    let unclosed_doc = parse_doc(unclosed, &MordantOptions::default());
    validate_document(unclosed, 0, &unclosed_doc);
    assert!(unclosed_doc.frontmatter_open);
    assert!(unclosed_doc.parses_whole());
    assert!(!unclosed_doc
        .blocks
        .iter()
        .any(|block| matches!(block, BlockNode::Custom { .. })));
    assert_eq!(paragraph_of(&unclosed_doc.blocks[1]).text(), "title: Hello");
    assert_eq!(paragraph_of(&unclosed_doc.blocks[2]).text(), "Body x");

    let disabled = parse_doc(source, &MordantOptions::default().with_frontmatter(false));
    validate_document(source, 0, &disabled);
    assert!(!disabled
        .blocks
        .iter()
        .any(|block| matches!(block, BlockNode::Custom { .. })));

    let setext_like = "---\n---x\n---\n\na: b";
    let setext_doc = parse_doc(setext_like, &MordantOptions::default());
    validate_document(setext_like, 0, &setext_doc);
    assert!(!setext_doc
        .blocks
        .iter()
        .any(|block| matches!(block, BlockNode::Custom { .. })));
    assert!(matches!(setext_doc.blocks[0], BlockNode::HorizontalRule { .. }));
}

#[test]
fn footnotes_number_resolve_and_keep_spans() {
    let source = "A[^b] B[^a] C[^missing] D[^b]\n\n[^a]: alpha\n\n[^b]: beta\n\n[^orphan]: orphan\n";
    let document = parse_doc(source, &MordantOptions::default());
    validate_document(source, 0, &document);
    assert!(document.parses_whole());

    let first = paragraph_of(&document.blocks[0]);
    assert_eq!(first.text(), "A1 B2 C[^missing] D1");
    let refs: Vec<_> = first
        .children
        .iter()
        .filter(|node| {
            node.mark_runs()
                .iter()
                .any(|(_, mark)| mark.script == Some(TextScript::Super))
        })
        .collect();
    assert_eq!(refs.len(), 3);
    assert!(has_link(refs[0], "#fn-1"));
    assert!(has_link(refs[1], "#fn-2"));
    assert!(has_link(refs[2], "#fn-1"));

    let targets = document.footnotes.as_ref().expect("footnote targets");
    for (key, expected) in [
        ("fn-1", "[^b]: beta"),
        ("fn-2", "[^a]: alpha"),
        ("fnref-1", "[^b]"),
        ("fnref-1-2", "[^b]"),
        ("fnref-2", "[^a]"),
    ] {
        let span = targets.get(key).unwrap_or_else(|| panic!("missing {key}"));
        assert!(
            source[span.start..span.end].starts_with(expected),
            "{key}: {:?}",
            &source[span.start..span.end]
        );
    }
    assert!(!targets.keys().any(|key| key.contains("orphan")));
    assert_eq!(targets.len(), 5);

    let Some(BlockNode::List {
        ordered,
        start,
        children: items,
        span,
        ..
    }) = document.blocks.last()
    else {
        panic!("expected footnote list");
    };
    assert!(*ordered);
    assert_eq!(*start, Some(1));
    assert!(span.is_none());
    assert_eq!(items.len(), 2);
    for (item, expected_text, link_url) in [
        (&items[0], "beta", "#fnref-1"),
        (&items[1], "alpha", "#fnref-2"),
    ] {
        let BlockNode::ListItem { children, .. } = item else {
            panic!("expected footnote item");
        };
        let paragraph = paragraph_of(&children[0]);
        assert!(paragraph.text().starts_with(expected_text));
        assert!(paragraph.children.iter().any(|node| has_link(node, link_url)));
    }
    let BlockNode::ListItem {
        children: first_children,
        ..
    } = &items[0]
    else {
        panic!("expected first footnote item");
    };
    let first_paragraph = paragraph_of(&first_children[0]);
    assert!(first_paragraph.children.iter().any(|node| has_link(node, "#fnref-1-2")));

    let source = "Ref[^n].\n\n[^n]: First para.\n\n    Second para.\n\n    - nested item\n";
    let document = parse_doc(source, &MordantOptions::default());
    validate_document(source, 0, &document);
    let Some(BlockNode::List {
        children: items, ..
    }) = document.blocks.last()
    else {
        panic!("expected footnote list");
    };
    let BlockNode::ListItem { children, .. } = &items[0] else {
        panic!("expected footnote item");
    };
    assert_eq!(children.len(), 4);
    assert_eq!(paragraph_of(&children[0]).text(), "First para.");
    assert_eq!(paragraph_of(&children[1]).text(), "Second para.");
    let BlockNode::List { children: nested, .. } = &children[2] else {
        panic!("expected nested list in footnote");
    };
    let BlockNode::ListItem {
        children: nested_children,
        ..
    } = &nested[0]
    else {
        panic!("expected nested footnote list item");
    };
    assert_eq!(paragraph_of(&nested_children[0]).text(), "nested item");
    let BlockNode::Paragraph(backlinks) = &children[3] else {
        panic!("expected synthetic backlink paragraph");
    };
    assert!(backlinks.span.is_none());
    assert_eq!(backlinks.text(), "↩");
    assert!(has_link(&backlinks.children[0], "#fnref-1"));
}

#[test]
fn math_nodes_preserve_currency_prose_and_span_delimiters() {
    let options = MordantOptions::default();
    for source in ["$5 and $10", "$5 and $10.", "$5 alone"] {
        let document = parse_doc(source, &options);
        validate_document(source, 0, &document);
        let paragraph = paragraph_of(&document.blocks[0]);
        assert_eq!(paragraph.text(), source);
        assert!(paragraph.children.iter().all(|node| node.as_custom().is_none()));
    }

    let escaped = r"Escaped \$5 and \$10";
    let document = parse_doc(escaped, &options);
    validate_document(escaped, 0, &document);
    let paragraph = paragraph_of(&document.blocks[0]);
    assert_eq!(paragraph.text(), "Escaped $5 and $10");
    assert!(paragraph.children.iter().all(|node| node.as_custom().is_none()));

    // Mordant's space guards avoid `$5 and $10`, but an adjacent-digit pair
    // such as `$5 and$10` still parses as inline math under its defaults.
    let adjacent = "$5 and$10";
    let document = parse_doc(adjacent, &options);
    validate_document(adjacent, 0, &document);
    let paragraph = paragraph_of(&document.blocks[0]);
    let custom = paragraph
        .children
        .iter()
        .find_map(InlineNode::as_custom)
        .expect("adjacent-digit math");
    assert_eq!(custom.name(), MATH_INLINE_EXTENSION_KIND);
    assert_eq!(custom.source_range(), Some(0..7));
    let math = custom.data::<MathExtensionData>().unwrap();
    assert_eq!((math.tex(), math.display()), ("5 and", false));

    let inline = "Inline $x^2$ done.";
    let document = parse_doc(inline, &options);
    validate_document(inline, 0, &document);
    let paragraph = paragraph_of(&document.blocks[0]);
    assert_eq!(paragraph.text(), "Inline $x^2$ done.");
    let custom = paragraph
        .children
        .iter()
        .find_map(InlineNode::as_custom)
        .expect("inline math");
    assert_eq!(custom.name(), MATH_INLINE_EXTENSION_KIND);
    let start = inline.find("$x^2$").unwrap();
    assert_eq!(custom.source_range(), Some(start..start + 5));
    assert_eq!(custom.as_text(), "$x^2$");
    assert_eq!(custom.as_markdown(), "$x^2$");
    assert_eq!(custom.accessibility_name(), "x^2");
    let math = custom.data::<MathExtensionData>().unwrap();
    assert_eq!((math.tex(), math.display()), ("x^2", false));

    let display = "$$\\frac{1}{2}$$\n";
    let document = parse_doc(display, &options);
    validate_document(display, 0, &document);
    let BlockNode::Custom { node, .. } = &document.blocks[0] else {
        panic!("expected display math block");
    };
    assert_eq!(node.name(), MATH_BLOCK_EXTENSION_KIND);
    let end = display.trim_end_matches('\n').len();
    assert_eq!(node.source_range(), Some(0..end));
    assert_eq!(node.as_text(), &display[..end]);
    assert_eq!(node.accessibility_name(), "\\frac{1}{2}");
    let math = node.data::<MathExtensionData>().unwrap();
    assert_eq!((math.tex(), math.display()), ("\\frac{1}{2}", true));

    let multiline = "$$\na + b\n$$\n";
    let document = parse_doc(multiline, &options);
    validate_document(multiline, 0, &document);
    let BlockNode::Custom { node, .. } = &document.blocks[0] else {
        panic!("expected multiline display math block");
    };
    assert_eq!(node.source_range(), Some(0..multiline.trim_end().len()));
    assert_eq!(node.as_text(), multiline.trim_end());
    let math = node.data::<MathExtensionData>().unwrap();
    assert!(math.display());
    assert!(math.tex().contains("a + b"));

    let mixed = "before $$x$$ after";
    let document = parse_doc(mixed, &options);
    validate_document(mixed, 0, &document);
    let paragraph = paragraph_of(&document.blocks[0]);
    let custom = paragraph
        .children
        .iter()
        .find_map(InlineNode::as_custom)
        .expect("display math in paragraph");
    assert_eq!(custom.name(), MATH_BLOCK_EXTENSION_KIND);
    let start = mixed.find("$$x$$").unwrap();
    assert_eq!(custom.source_range(), Some(start..start + 5));
    assert!(custom.data::<MathExtensionData>().unwrap().display());
}

#[test]
fn raw_html_is_literal_by_default_and_opaque_when_enabled() {
    let source = "<div>\nhi\n</div>\n\ntext <b>x</b> <!-- c -->";
    let default = MordantOptions::default();
    let document = parse_doc(source, &default);
    validate_document(source, 0, &document);
    assert_eq!(paragraph_of(&document.blocks[0]).text(), "<div>\nhi\n</div>");
    assert_eq!(
        paragraph_of(&document.blocks[1]).text(),
        "text <b>x</b> <!-- c -->"
    );
    assert!(!document
        .blocks
        .iter()
        .any(|block| matches!(block, BlockNode::Custom { .. })));

    let raw = default.with_raw_html(true);
    let document = parse_doc(source, &raw);
    validate_document(source, 0, &document);
    let BlockNode::Custom { node, .. } = &document.blocks[0] else {
        panic!("expected raw html block");
    };
    assert_eq!(node.name(), HTML_BLOCK_EXTENSION_KIND);
    assert_eq!(node.source_range(), Some(0..16));
    assert_eq!(node.as_text(), &source[..16]);
    assert_eq!(node.accessibility_name(), "Raw HTML");
    assert_eq!(
        node.data::<RawHtmlExtensionData>().unwrap().source,
        &source[..16]
    );
    let paragraph = paragraph_of(&document.blocks[1]);
    let mut customs = Vec::new();
    collect_custom_inline(paragraph, &mut customs);
    assert_eq!(customs.len(), 3);
    assert_eq!(customs[0].name(), HTML_INLINE_EXTENSION_KIND);
    assert_eq!(customs[0].as_text(), "<b>");
    assert_eq!(customs[0].source_range(), Some(22..25));
    assert_eq!(customs[1].as_text(), "</b>");
    assert_eq!(customs[2].as_text(), "<!-- c -->");
    assert_eq!(customs[2].source_range(), Some(31..41));

    let attrs = "text <a title=\"a > b\">x</a>";
    let document = parse_doc(attrs, &raw);
    validate_document(attrs, 0, &document);
    let paragraph = paragraph_of(&document.blocks[0]);
    let mut customs = Vec::new();
    collect_custom_inline(paragraph, &mut customs);
    assert_eq!(customs.len(), 2);
    assert_eq!(customs[0].source_range(), Some(5..22));
    assert_eq!(&attrs[5..22], customs[0].as_text());
}

#[test]
fn code_blocks_and_mermaid_keep_language_meta_and_source() {
    let source = "~~~rust extra meta\nlet x = 1;\n~~~\n";
    let document = parse_doc(source, &MordantOptions::default());
    validate_document(source, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected code block");
    };
    assert_eq!(code_block.lang().as_deref(), Some("rust"));
    assert_eq!(code_block.meta().as_deref(), Some("extra meta"));
    assert_eq!(code_block.code(), "let x = 1;\n");
    let span = code_block.span.unwrap();
    assert_eq!(&source[span.start..span.end], "~~~rust extra meta\nlet x = 1;\n~~~");

    let fence = "````\n```\ncode\n```\n````\n";
    let document = parse_doc(fence, &MordantOptions::default());
    validate_document(fence, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected long-fence code block");
    };
    assert_eq!(code_block.code(), "```\ncode\n```\n");

    let indented = "\tcode\tline\n\n    second  \n\npara";
    let document = parse_doc(indented, &MordantOptions::default());
    validate_document(indented, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected indented code block");
    };
    assert_eq!(code_block.lang(), None);
    assert_eq!(code_block.code(), "code\tline\n\nsecond  \n");
    assert_eq!(paragraph_of(&document.blocks[1]).text(), "para");

    let nested = "> - item\n>\n>   ```rust\n>   fn main() {}\n>   ```\n>\n> - [ ] task";
    let document = parse_doc(nested, &MordantOptions::default());
    validate_document(nested, 0, &document);
    let mut code_blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut code_blocks);
    assert_eq!(code_blocks.len(), 1);
    assert_eq!(code_blocks[0].lang().as_deref(), Some("rust"));
    assert_eq!(code_blocks[0].code(), "fn main() {}\n");

    let mermaid = "```mermaid\ngraph TD; A-->B\n```\n";
    let document = parse_doc(mermaid, &MordantOptions::default());
    validate_document(mermaid, 0, &document);
    assert!(!document.parses_whole());
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected mermaid code block");
    };
    assert_eq!(code_block.lang().as_deref(), Some("mermaid"));
    assert_eq!(code_block.code(), "graph TD; A-->B\n");
    assert!(!document
        .blocks
        .iter()
        .any(|block| matches!(block, BlockNode::Custom { .. })));

    let crlf_code = "```rust\r\nlet x = 1;\r\n```\r\n";
    let document = parse_doc(crlf_code, &MordantOptions::default());
    validate_document(crlf_code, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected CRLF code block");
    };
    assert_eq!(code_block.code(), "let x = 1;\r\n");
}

#[test]
fn links_images_autolinks_and_reference_definitions_convert() {
    let source = "[**bold** `code`](https://x/a_(b) \"ti\") <https://auto.example> <foo@bar.com> ![alt *x*](data:image/png;base64,xx)\n\n[id]: https://example.com \"Title\"\n\nSee [id].";
    let document = parse_doc(source, &MordantOptions::default());
    validate_document(source, 0, &document);
    assert!(document.link_definitions);
    assert!(document.parses_whole());

    let paragraph = paragraph_of(&document.blocks[0]);
    assert_eq!(
        paragraph.text(),
        "bold code https://auto.example foo@bar.com "
    );
    let bold = paragraph.children.iter().find(|n| n.text() == "bold").unwrap();
    assert!(has_link(bold, "https://x/a_(b)"));
    assert!(bold.mark_runs().iter().any(|(_, mark)| {
        mark.bold
            && mark
                .link
                .as_ref()
                .is_some_and(|link| link.title.as_deref() == Some("ti"))
    }));
    let code = paragraph.children.iter().find(|n| n.text() == "code").unwrap();
    assert!(has_link(code, "https://x/a_(b)"));
    assert!(code.mark_runs().iter().any(|(_, mark)| mark.code));
    let auto = paragraph
        .children
        .iter()
        .find(|n| n.text() == "https://auto.example")
        .unwrap();
    assert!(has_link(auto, "https://auto.example"));
    let email = paragraph
        .children
        .iter()
        .find(|n| n.text() == "foo@bar.com")
        .unwrap();
    assert!(has_link(email, "mailto:foo@bar.com"));
    let image = paragraph
        .children
        .iter()
        .find_map(InlineNode::as_image)
        .expect("image");
    assert_eq!(image.url.as_ref(), "data:image/png;base64,xx");
    assert_eq!(image.alt.as_deref(), Some("alt x"));
    let image_start = source.find("![alt").unwrap();
    let image_span = image.span.unwrap();
    assert_eq!(
        image_span.start..image_span.end,
        image_start..image_start + "![alt *x*](data:image/png;base64,xx)".len()
    );

    let BlockNode::Definition {
        identifier,
        url,
        title,
        span,
    } = &document.blocks[1]
    else {
        panic!("expected link reference definition");
    };
    assert_eq!(identifier.as_ref(), "id");
    assert_eq!(url.as_ref(), "https://example.com");
    assert_eq!(title.as_deref(), Some("Title"));
    let span = span.expect("definition span");
    assert_eq!(
        &source[span.start..span.end],
        "[id]: https://example.com \"Title\""
    );
    let resolved = paragraph_of(&document.blocks[2]);
    let id = resolved.children.iter().find(|n| n.text() == "id").unwrap();
    assert!(has_link(id, "https://example.com"));
    assert!(id.mark_runs().iter().any(|(_, mark)| {
        mark.link
            .as_ref()
            .is_some_and(|link| link.title.as_deref() == Some("Title"))
    }));

    let plain_urls = "Visit https://example.com and www.example.com";
    let document = parse_doc(plain_urls, &MordantOptions::default());
    validate_document(plain_urls, 0, &document);
    assert!(paragraph_of(&document.blocks[0])
        .children
        .iter()
        .all(|node| !has_link(node, "https://example.com")
            && !has_link(node, "http://www.example.com")));

    let linked = parse_doc(
        plain_urls,
        &MordantOptions::default().with_linkify(true),
    );
    validate_document(plain_urls, 0, &linked);
    let paragraph = paragraph_of(&linked.blocks[0]);
    assert!(paragraph
        .children
        .iter()
        .any(|node| node.text() == "https://example.com"
            && has_link(node, "https://example.com")));
    assert!(paragraph
        .children
        .iter()
        .any(|node| node.text() == "www.example.com"
            && has_link(node, "http://www.example.com")));
}

#[test]
fn unicode_crlf_escapes_and_breaks_map_all_source_bytes() {
    let source = "# héllo 世界 😀\r\n\r\n*漢字*和emoji 😀\r\n";
    let document = parse_doc(source, &MordantOptions::default());
    validate_document(source, 0, &document);
    let BlockNode::Heading { children, span, .. } = &document.blocks[0] else {
        panic!("expected heading");
    };
    let span = span.expect("heading span");
    assert_eq!(span.end, source.find("\r\n").unwrap());
    assert_eq!(children.text(), "héllo 世界 😀");
    assert_eq!(paragraph_of(&document.blocks[1]).text(), "漢字和emoji 😀");

    let breaks = "foo\nbar  \nbaz\\\nqux";
    let document = parse_doc(breaks, &MordantOptions::default());
    validate_document(breaks, 0, &document);
    let paragraph = paragraph_of(&document.blocks[0]);
    assert_eq!(
        paragraph.children.iter().map(InlineNode::text).collect::<Vec<_>>(),
        ["foo ", "bar", "\n", "baz", "\n", "qux"]
    );
    assert_eq!(paragraph.children[0].soft_break_ranges(), [3..4]);
    let hard = &paragraph.children[2];
    assert_eq!(&breaks[hard.source_segments[0].source.start..hard.source_segments[0].source.end], "  \n");
    let hard_backslash = &paragraph.children[4];
    assert_eq!(
        &breaks[hard_backslash.source_segments[0].source.start..hard_backslash.source_segments[0].source.end],
        "\\\n"
    );

    let cjk = "漢字\n漢字 abc\ndef 漢字\n漢字";
    let document = parse_doc(cjk, &MordantOptions::default());
    validate_document(cjk, 0, &document);
    let paragraph = paragraph_of(&document.blocks[0]);
    assert_eq!(
        paragraph.children.iter().map(InlineNode::text).collect::<Vec<_>>(),
        ["漢字", "漢字 abc ", "def 漢字", "漢字"]
    );
    assert_eq!(paragraph.text(), "漢字漢字 abc def 漢字漢字");
    assert_eq!(paragraph.children[0].soft_break_ranges(), [6..6]);

    let escapes = r"a\*b &amp; c &#x1F600; d &copy; e";
    let document = parse_doc(escapes, &MordantOptions::default());
    validate_document(escapes, 0, &document);
    let paragraph = paragraph_of(&document.blocks[0]);
    assert_eq!(paragraph.text(), "a*b & c 😀 d © e");
    let node = &paragraph.children[0];
    let star_source = escapes.find("\\*").unwrap();
    assert!(node.source_segments.iter().any(|segment| {
        !segment.linear
            && segment.rendered.start <= 1
            && 1 < segment.rendered.end
            && segment.source.start as usize == star_source
            && segment.source.end == star_source + 2
    }));
    let amp_source = escapes.find("&amp;").unwrap();
    let amp_rendered = node.text().find('&').unwrap();
    assert!(node.source_segments.iter().any(|segment| {
        !segment.linear
            && segment.rendered.start <= amp_rendered
            && amp_rendered < segment.rendered.end
            && segment.source.start as usize == amp_source
            && segment.source.end == amp_source + 5
    }));
}

#[test]
fn core_only_disables_gfm_footnotes_frontmatter_and_math() {
    let source = "# H\n\n- [x] task\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n$x$\n\nfoo~~bar~~";
    let options = MordantOptions::core_only();
    let document = parse_doc(source, &options);
    validate_document(source, 0, &document);
    assert!(!document.parses_whole());
    let BlockNode::List { children: items, .. } = &document.blocks[1] else {
        panic!("expected list");
    };
    let BlockNode::ListItem {
        checked, children, ..
    } = &items[0]
    else {
        panic!("expected item");
    };
    assert_eq!(*checked, None);
    assert_eq!(paragraph_of(&children[0]).text(), "[x] task");
    assert!(document
        .blocks
        .iter()
        .all(|block| !matches!(block, BlockNode::Table(_) | BlockNode::Custom { .. })));
    assert_eq!(paragraph_of(&document.blocks[2]).text(), "| a | b | | - | - | | 1 | 2 |");
    assert_eq!(paragraph_of(&document.blocks[3]).text(), "$x$");
    let strike = paragraph_of(&document.blocks[4]);
    assert_eq!(strike.text(), "foo~~bar~~");
    assert!(strike
        .children
        .iter()
        .all(|node| !node.mark_runs().iter().any(|(_, mark)| mark.strikethrough)));
}

#[test]
fn spans_stay_absolute_when_parsing_at_a_document_offset() {
    let base = 10usize;
    let fragment = "Text[^a] and *em* $x$ `code`\n\n[^a]: note\n";
    let mut cx = NodeContext {
        offset: base,
        ..Default::default()
    };
    let document = parse(fragment, &MordantOptions::default(), &mut cx).expect("offset parse");
    validate_document(fragment, base, &document);
    let first = paragraph_of(&document.blocks[0]);
    let start = first.span.expect("paragraph span").start;
    assert_eq!(start, base);
    let math = first
        .children
        .iter()
        .find_map(InlineNode::as_custom)
        .expect("math");
    let range = math.source_range().unwrap();
    assert_eq!(&fragment[range.start - base..range.end - base], "$x$");
    let targets = document.footnotes.as_ref().unwrap();
    let note = targets.get("fn-1").unwrap();
    assert!(fragment[note.start - base..note.end - base].starts_with("[^a]: note"));

    // Sparse table rows create implicit cells without source; they must not
    // receive spans outside the table or at source offset zero.
    let table = "| a | b |\n| - | - |\n| 1 |";
    let mut cx = NodeContext {
        offset: base,
        ..Default::default()
    };
    let sparse = parse(table, &MordantOptions::default(), &mut cx).expect("offset table parse");
    validate_document(table, base, &sparse);
    let BlockNode::Table(table_block) = &sparse.blocks[0] else {
        panic!("expected sparse table");
    };
    assert_eq!(table_block.children[1].children.len(), 2);
    assert!(table_block.children[1].children[1].children.span.is_none());
}

#[test]
fn parser_panic_and_conversion_error_fall_back_to_plain_text() {
    let source = "**fallback**\n\nsecond line";
    let mut cx = NodeContext::default();
    let panicked = guarded_parse(source, &mut cx, || panic!("simulated parser panic"))
        .expect("panic fallback");
    assert_eq!(panicked.source.as_ref(), source);
    assert_eq!(panicked.blocks.len(), 1);
    assert_eq!(paragraph_of(&panicked.blocks[0]).text(), source);

    let mut cx = NodeContext::default();
    let errored = guarded_parse(source, &mut cx, || Err("simulated error".to_string()))
        .expect("error fallback");
    assert_eq!(errored.source.as_ref(), source);
    assert_eq!(paragraph_of(&errored.blocks[0]).text(), source);

    let native_panic_input = "a\n===\n---\nb\n===";
    let document = parse_doc(native_panic_input, &MordantOptions::default());
    validate_document(native_panic_input, 0, &document);
}

fn assert_exact_span(span: Option<Span>, source: &str, snippet: &str) {
    let span = span.expect("block span");
    let start = source
        .find(snippet)
        .unwrap_or_else(|| panic!("snippet not found: {snippet:?} in {source:?}"));
    assert_eq!(
        span.start..span.end,
        start..start + snippet.len(),
        "span snippet for {snippet:?} in {source:?}"
    );
    assert_eq!(&source[span.start..span.end], snippet);
}

#[test]
fn fenced_code_block_ranges_follow_container_and_closing_fence() {
    let options = MordantOptions::default();

    // A blockquote fence must stop at its closing fence, not include the
    // following sibling paragraph.
    let quote = "> ```mermaid\n> flowchart TD\n>```\n\nAfter";
    let document = parse_doc(quote, &options);
    validate_document(quote, 0, &document);
    let mut blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut blocks);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].code(), "flowchart TD\n");
    assert_eq!(blocks[0].lang().as_deref(), Some("mermaid"));
    assert_eq!(blocks[0].fence_closed(), Some(true));
    assert_exact_span(blocks[0].span, quote, "> ```mermaid\n> flowchart TD\n>```");
    assert!(!quote[blocks[0].span.unwrap().start..blocks[0].span.unwrap().end].contains("After"));

    // Nested blockquote with a shorter closing marker prefix.
    let nested_quote = "> > ```rust\n> > fn main() {}\n> >```\n\nAfter";
    let document = parse_doc(nested_quote, &options);
    validate_document(nested_quote, 0, &document);
    let mut blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut blocks);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].fence_closed(), Some(true));
    assert_exact_span(
        blocks[0].span,
        nested_quote,
        "> > ```rust\n> > fn main() {}\n> >```",
    );

    // List-indented fence.
    let list_fence = "- item\n\n  ```rust\n  fn main() {}\n  ```\n\nAfter";
    let document = parse_doc(list_fence, &options);
    validate_document(list_fence, 0, &document);
    let mut blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut blocks);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].code(), "fn main() {}\n");
    assert_eq!(blocks[0].fence_closed(), Some(true));
    assert_exact_span(
        blocks[0].span,
        list_fence,
        "  ```rust\n  fn main() {}\n  ```",
    );

    // Blockquote containing a list item containing a fence.
    let quote_list = "> - item\n>\n>   ```rust\n>   fn main() {}\n>   ```\n>\n> After";
    let document = parse_doc(quote_list, &options);
    validate_document(quote_list, 0, &document);
    let mut blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut blocks);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].fence_closed(), Some(true));
    assert_exact_span(
        blocks[0].span,
        quote_list,
        ">   ```rust\n>   fn main() {}\n>   ```",
    );

    // Ordered list item with a wider marker.
    let ordered_list = "1. item\n\n   ```rust\n   fn main() {}\n   ```\n\nAfter";
    let document = parse_doc(ordered_list, &options);
    validate_document(ordered_list, 0, &document);
    let mut blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut blocks);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].fence_closed(), Some(true));
    assert_exact_span(
        blocks[0].span,
        ordered_list,
        "   ```rust\n   fn main() {}\n   ```",
    );

    // Opening and closing fences may have different indentation widths.
    let varied_indent = "  ```rust\ncode\n```\n\nAfter";
    let document = parse_doc(varied_indent, &options);
    validate_document(varied_indent, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected code block");
    };
    assert_eq!(code_block.fence_closed(), Some(true));
    assert_exact_span(code_block.span, varied_indent, "  ```rust\ncode\n```");

    let wider_closing = "```rust\ncode\n   ```\n\nAfter";
    let document = parse_doc(wider_closing, &options);
    validate_document(wider_closing, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected code block");
    };
    assert_eq!(code_block.fence_closed(), Some(true));
    assert_exact_span(code_block.span, wider_closing, "```rust\ncode\n   ```");

    // Closing fence run at least as long as the opening run, with tilde fences.
    let longer_close = "```\ncode\n````\n\nAfter";
    let document = parse_doc(longer_close, &options);
    validate_document(longer_close, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected code block");
    };
    assert_eq!(code_block.fence_closed(), Some(true));
    assert_exact_span(code_block.span, longer_close, "```\ncode\n````");

    // Empty body.
    let empty_body = "```\n```\n\nAfter";
    let document = parse_doc(empty_body, &options);
    validate_document(empty_body, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected empty code block");
    };
    assert_eq!(code_block.code(), "");
    assert_eq!(code_block.fence_closed(), Some(true));
    assert_exact_span(code_block.span, empty_body, "```\n```");

    let empty_tilde = "~~~~\n~~~~\n";
    let document = parse_doc(empty_tilde, &options);
    validate_document(empty_tilde, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected empty tilde code block");
    };
    assert_eq!(code_block.fence_closed(), Some(true));
    assert_exact_span(code_block.span, empty_tilde, "~~~~\n~~~~");

    // CRLF fences.
    let crlf = "```rust\r\nlet x = 1;\r\n```\r\n\r\nAfter";
    let document = parse_doc(crlf, &options);
    validate_document(crlf, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected CRLF code block");
    };
    assert_eq!(code_block.fence_closed(), Some(true));
    assert_exact_span(code_block.span, crlf, "```rust\r\nlet x = 1;\r\n```");

    // A closing fence terminated by a bare CR is still a closed fence, and
    // the range stops at the closing fence's content end.
    let bare_cr_close = "```\ncode\n```\r";
    let document = parse_doc(bare_cr_close, &options);
    validate_document(bare_cr_close, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected bare-CR-terminated code block");
    };
    assert_eq!(code_block.fence_closed(), Some(true));
    assert_exact_span(code_block.span, bare_cr_close, "```\ncode\n```");

    // Unclosed fence inside a blockquote stays inside the container and does
    // not spill into the following sibling paragraph.
    let unclosed_quote = "> ```mermaid\n> flowchart TD\n\nAfter";
    let document = parse_doc(unclosed_quote, &options);
    validate_document(unclosed_quote, 0, &document);
    let mut blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut blocks);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].fence_closed(), Some(false));
    let span = blocks[0].span.unwrap();
    assert!(
        span.end <= unclosed_quote.find("After").unwrap(),
        "unclosed fence spilled into following sibling: {span:?}"
    );
    assert!(&unclosed_quote[span.start..span.end].starts_with("> ```mermaid\n> flowchart TD"));
    assert!(!unclosed_quote[span.start..span.end].contains("After"));

    let unclosed_eof = "```rust\nlet x = 1;\n";
    let document = parse_doc(unclosed_eof, &options);
    validate_document(unclosed_eof, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected unclosed code block");
    };
    assert_eq!(code_block.fence_closed(), Some(false));
    assert_eq!(
        code_block.span.unwrap().start..code_block.span.unwrap().end,
        0..unclosed_eof.len()
    );

    // An unclosed fence in a list item does not spill into the next item.
    let unclosed_list = "- ```\n  code\n- next";
    let document = parse_doc(unclosed_list, &options);
    validate_document(unclosed_list, 0, &document);
    let mut blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut blocks);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].fence_closed(), Some(false));
    let span = blocks[0].span.unwrap();
    assert!(!unclosed_list[span.start..span.end].contains("next"));
    assert!(unclosed_list[span.start..span.end].starts_with("- ```\n  code"));

    let non_fenced = "    indented code\n\nAfter";
    let document = parse_doc(non_fenced, &options);
    validate_document(non_fenced, 0, &document);
    let BlockNode::CodeBlock(code_block) = &document.blocks[0] else {
        panic!("expected indented code block");
    };
    assert_eq!(code_block.fence_closed(), None);
}

fn find_heading(block: &BlockNode) -> Option<(&u8, Option<Span>, &Paragraph)> {
    match block {
        BlockNode::Heading {
            level,
            span,
            children,
        } => Some((level, *span, children)),
        BlockNode::Blockquote { children, .. }
        | BlockNode::List { children, .. }
        | BlockNode::ListItem { children, .. }
        | BlockNode::Root { children, .. } => children.iter().find_map(find_heading),
        _ => None,
    }
}

#[test]
fn setext_heading_ranges_include_content_and_underline() {
    let options = MordantOptions::default();
    for (source, level, snippet) in [
        ("one\ntwo\n===", 1, "one\ntwo\n==="),
        (
            "first line\nsecond line\nthird\n---\n\nAfter",
            2,
            "first line\nsecond line\nthird\n---",
        ),
        ("> one\n> two\n> ===\n\nAfter", 1, "> one\n> two\n> ==="),
    ] {
        let document = parse_doc(source, &options);
        validate_document(source, 0, &document);
        let Some((actual_level, span, children)) = document.blocks.iter().find_map(find_heading)
        else {
            panic!("expected setext heading for {source:?}");
        };
        assert_eq!(*actual_level, level);
        assert_exact_span(span, source, snippet);
        assert!(!children.text().is_empty());
    }
}

#[test]
fn table_ranges_include_header_delimiter_and_body_rows() {
    let options = MordantOptions::default();

    let header_only = "| a | b |\n| :-- | --: |\n\nAfter";
    let document = parse_doc(header_only, &options);
    validate_document(header_only, 0, &document);
    let BlockNode::Table(table) = &document.blocks[0] else {
        panic!("expected header-only table");
    };
    assert_eq!(table.children.len(), 1);
    assert_exact_span(table.span, header_only, "| a | b |\n| :-- | --: |");

    let header_only_eof = "| a | b |\n| - | - |";
    let document = parse_doc(header_only_eof, &options);
    validate_document(header_only_eof, 0, &document);
    let BlockNode::Table(table) = &document.blocks[0] else {
        panic!("expected header-only table at EOF");
    };
    assert_eq!(
        table.span.unwrap().start..table.span.unwrap().end,
        0..header_only_eof.len()
    );

    let with_body = "| a | b |\n| - | - |\n| 1 | 2 |\n\nAfter";
    let document = parse_doc(with_body, &options);
    validate_document(with_body, 0, &document);
    let BlockNode::Table(table) = &document.blocks[0] else {
        panic!("expected body table");
    };
    assert_eq!(table.children.len(), 2);
    assert_exact_span(table.span, with_body, "| a | b |\n| - | - |\n| 1 | 2 |");

    let quoted = "> | a | b |\n> | - | - |\n\nAfter";
    let document = parse_doc(quoted, &options);
    validate_document(quoted, 0, &document);
    let BlockNode::Blockquote { children, .. } = &document.blocks[0] else {
        panic!("expected quoted table");
    };
    let BlockNode::Table(table) = &children[0] else {
        panic!("expected table in quote");
    };
    assert_exact_span(table.span, quoted, "> | a | b |\n> | - | - |");
}

fn code_segment_tuples(code_block: &CodeBlock) -> Vec<(Range<usize>, Range<usize>, bool)> {
    code_block
        .source_segments
        .iter()
        .map(|segment| (segment.rendered.clone(), segment.source.clone(), segment.linear))
        .collect()
}

fn inline_segment_tuples(node: &InlineNode) -> Vec<(Range<usize>, Range<usize>, bool)> {
    node.source_segments
        .iter()
        .map(|segment| (segment.rendered.clone(), segment.source.clone(), segment.linear))
        .collect()
}

#[test]
fn tab_indented_code_blocks_map_padding_spaces_to_source() {
    let options = MordantOptions::default();

    // List item with two leading tabs: the parser renders two virtual padding
    // spaces produced by the tab columns consumed by list/code indentation.
    let list_source = "- foo\n\n\t\tbar\n";
    let document = parse_doc(list_source, &options);
    validate_document(list_source, 0, &document);
    let mut code_blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut code_blocks);
    assert_eq!(code_blocks.len(), 1);
    assert_eq!(code_blocks[0].code(), "  bar\n");
    assert_eq!(
        code_segment_tuples(code_blocks[0]),
        vec![
            (0..2, 7..9, false),
            (2..6, 9..13, true),
        ]
    );

    let blockquote_source = ">\t\tfoo\n";
    let document = parse_doc(blockquote_source, &options);
    validate_document(blockquote_source, 0, &document);
    let mut code_blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut code_blocks);
    assert_eq!(code_blocks.len(), 1);
    assert_eq!(code_blocks[0].code(), "  foo\n");
    assert_eq!(
        code_segment_tuples(code_blocks[0]),
        vec![
            (0..2, 0..3, false),
            (2..6, 3..7, true),
        ]
    );

    let list_marker_source = "-\t\tfoo\n";
    let document = parse_doc(list_marker_source, &options);
    validate_document(list_marker_source, 0, &document);
    let mut code_blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut code_blocks);
    assert_eq!(code_blocks.len(), 1);
    assert_eq!(code_blocks[0].code(), "  foo\n");
    assert_eq!(
        code_segment_tuples(code_blocks[0]),
        vec![
            (0..2, 0..3, false),
            (2..6, 3..7, true),
        ]
    );

    // Multi-line definition with nested tab padding and trailing newline.
    let nested = "- item\n\n\t\tline one\n\t\tline two\n";
    let document = parse_doc(nested, &options);
    validate_document(nested, 0, &document);
    let mut code_blocks = Vec::new();
    collect_code_blocks(&document.blocks, &mut code_blocks);
    assert_eq!(code_blocks.len(), 1);
    assert_eq!(code_blocks[0].code(), "  line one\n  line two\n");
}

#[test]
fn definitions_do_not_shift_following_paragraphs_or_sibling_items() {
    let options = MordantOptions::default();

    let multiline_label = "[\nfoo\n]: /url\nbar\n";
    let document = parse_doc(multiline_label, &options);
    validate_document(multiline_label, 0, &document);
    let BlockNode::Definition { span, .. } = &document.blocks[0] else {
        panic!("expected multiline definition");
    };
    assert_exact_span(*span, multiline_label, "[\nfoo\n]: /url");
    let paragraph = paragraph_of(&document.blocks[1]);
    assert_exact_span(paragraph.span, multiline_label, "bar");

    let definition_before_title_text = "[foo]: /url\n\"title\" ok\n";
    let document = parse_doc(definition_before_title_text, &options);
    validate_document(definition_before_title_text, 0, &document);
    let BlockNode::Definition { span, .. } = &document.blocks[0] else {
        panic!("expected definition");
    };
    assert_exact_span(*span, definition_before_title_text, "[foo]: /url");
    let paragraph = paragraph_of(&document.blocks[1]);
    assert_exact_span(paragraph.span, definition_before_title_text, "\"title\" ok");

    let list_with_definition = "- a\n- b\n\n  [ref]: /url\n- d\n";
    let document = parse_doc(list_with_definition, &options);
    validate_document(list_with_definition, 0, &document);
    let BlockNode::List { children, .. } = &document.blocks[0] else {
        panic!("expected list");
    };
    assert_eq!(children.len(), 3);
    let BlockNode::ListItem {
        children: second,
        span: second_span,
        ..
    } = &children[1]
    else {
        panic!("expected second list item");
    };
    let BlockNode::Definition { span, .. } = &second[1] else {
        panic!("expected definition inside second list item");
    };
    assert_exact_span(*span, list_with_definition, "  [ref]: /url");
    assert_eq!(
        second_span.unwrap().start..second_span.unwrap().end,
        list_with_definition.find("- b").unwrap()
            ..list_with_definition.find("- d").unwrap()
    );
    assert!(
        !list_with_definition
            [second_span.unwrap().start..second_span.unwrap().end]
            .contains("- d")
    );

    // Multiline title and CRLF definitions keep exact ranges.
    let multiline_title = "[ref]: /url\n  \"multi\n  line title\"\nAfter\n";
    let document = parse_doc(multiline_title, &options);
    validate_document(multiline_title, 0, &document);
    let BlockNode::Definition { span, title, .. } = &document.blocks[0] else {
        panic!("expected definition with multiline title");
    };
    assert_exact_span(
        *span,
        multiline_title,
        "[ref]: /url\n  \"multi\n  line title\"",
    );
    assert!(title.as_deref().is_some_and(|title| title.contains("line title")));
    let paragraph = paragraph_of(&document.blocks[1]);
    assert_exact_span(paragraph.span, multiline_title, "After");

    let crlf = "[ref]: /url\r\n\r\nAfter\r\n";
    let document = parse_doc(crlf, &options);
    validate_document(crlf, 0, &document);
    let BlockNode::Definition { span, .. } = &document.blocks[0] else {
        panic!("expected CRLF definition");
    };
    assert_exact_span(*span, crlf, "[ref]: /url");
    let paragraph = paragraph_of(&document.blocks[1]);
    assert_exact_span(paragraph.span, crlf, "After");

    // Blockquote-contained definition followed by a paragraph.
    let quoted = "> [ref]: /url\n>\n> After\n";
    let document = parse_doc(quoted, &options);
    validate_document(quoted, 0, &document);
    let BlockNode::Blockquote { children, .. } = &document.blocks[0] else {
        panic!("expected blockquote");
    };
    let BlockNode::Definition { span, .. } = &children[0] else {
        panic!("expected quoted definition");
    };
    assert_exact_span(*span, quoted, "> [ref]: /url");
    let paragraph = paragraph_of(&children[1]);
    assert_exact_span(paragraph.span, quoted, "> After");
}

#[test]
fn multiline_code_spans_cover_normalized_rendered_text() {
    let options = MordantOptions::default();
    let cases = [
        (
            "``\nfoo\nbar  \nbaz\n``\n",
            "foo bar   baz",
            vec![
                (0..3, 3..6, true),
                (3..4, 6..7, false),
                (4..9, 7..12, true),
                (9..10, 12..13, false),
                (10..13, 13..16, true),
            ],
        ),
        (
            "`foo   bar \nbaz`\n",
            "foo   bar  baz",
            vec![
                (0..10, 1..11, true),
                (10..11, 11..12, false),
                (11..14, 12..15, true),
            ],
        ),
        (
            "`code  \nspan`\n",
            "code   span",
            vec![
                (0..6, 1..7, true),
                (6..7, 7..8, false),
                (7..11, 8..12, true),
            ],
        ),
    ];
    for (source, expected_text, expected_segments) in cases {
        let document = parse_doc(source, &options);
        validate_document(source, 0, &document);
        let paragraph = paragraph_of(&document.blocks[0]);
        assert_eq!(paragraph.text(), expected_text);
        let node = &paragraph.children[0];
        assert_eq!(inline_segment_tuples(node), expected_segments);
    }

    // CRLF line endings are normalized the same way Mordant renders them.
    let crlf = "`code\r\nspan`\r\n";
    let document = parse_doc(crlf, &options);
    validate_document(crlf, 0, &document);
    let paragraph = paragraph_of(&document.blocks[0]);
    assert_eq!(paragraph.text(), "code\r span");
    assert_eq!(
        inline_segment_tuples(&paragraph.children[0]),
        vec![
            (0..5, 1..6, true),
            (5..6, 6..7, false),
            (6..10, 7..11, true),
        ]
    );

    // A multiline code span inside a blockquote skips continuation prefixes.
    let quoted = "> `foo\n> bar`\n";
    let document = parse_doc(quoted, &options);
    validate_document(quoted, 0, &document);
    let BlockNode::Blockquote { children, .. } = &document.blocks[0] else {
        panic!("expected blockquote");
    };
    let paragraph = paragraph_of(&children[0]);
    assert_eq!(paragraph.text(), "foo bar");
    assert_eq!(
        inline_segment_tuples(&paragraph.children[0]),
        vec![
            (0..3, 3..6, true),
            (3..4, 6..7, false),
            (4..7, 9..12, true),
        ]
    );
}

#[test]
fn deeply_nested_list_fences_compute_ranges_without_exponential_ancestor_work() {
    for depth in [32usize, 64] {
        let mut source = String::new();
        for level in 0..depth {
            source.push_str(&"  ".repeat(level));
            source.push_str("- item\n");
        }
        let indent = "  ".repeat(depth);
        source.push_str(&format!(
            "{indent}```rust\n{indent}fn main() {{}}\n{indent}```\n"
        ));

        LIST_ITEM_OFFSET_CALLS.with(|calls| calls.set(0));
        let document = parse_doc(&source, &MordantOptions::default());
        let calls = LIST_ITEM_OFFSET_CALLS.with(|calls| calls.get());
        validate_document(&source, 0, &document);

        let mut blocks = Vec::new();
        collect_code_blocks(&document.blocks, &mut blocks);
        assert_eq!(blocks.len(), 1, "depth {depth}: expected one code block");
        assert_eq!(blocks[0].code(), "fn main() {}\n");
        assert_eq!(blocks[0].fence_closed(), Some(true));
        let expected = format!("{indent}```rust\n{indent}fn main() {{}}\n{indent}```");
        assert_exact_span(blocks[0].span, &source, &expected);

        // Quadratic ancestor-chain queries are expected; exponential repeated
        // chains would exceed this by an enormous margin at depth 64. Keep a
        // generous polynomial budget so small implementation changes do not
        // make the test brittle.
        assert!(
            calls <= depth * depth * 4 + 64,
            "depth {depth}: {calls} list-item offset queries exceeded the polynomial budget"
        );
    }
}

#[test]
fn bare_cr_and_mixed_frontmatter_follow_lf_parser_rules() {
    let options = MordantOptions::default();

    // The published meta parser requires a `\n`-terminated opening line, so
    // bare-CR input is ordinary text even though its first bytes are `---`,
    // and a bare CR is not a physical line boundary for eligibility.
    let bare_cr = "---\rtitle: Draft\r---\r\r# Body\r";
    assert!(scan_frontmatter(bare_cr).block.is_none());
    let document = parse_doc(bare_cr, &options);
    validate_document(bare_cr, 0, &document);
    assert!(
        !document
            .blocks
            .iter()
            .any(|block| matches!(block, BlockNode::Custom { .. })),
        "bare-CR input must not synthesize a frontmatter card"
    );
    assert!(
        document.blocks.len() <= 1
            || document
                .blocks
                .iter()
                .filter(|block| !matches!(block, BlockNode::Definition { .. }))
                .count()
                == 1,
        "bare-CR input should parse as one ordinary text block: {:?}",
        document.blocks
    );
    assert!(!document.frontmatter_block);

    // Mixed terminators: no LF-only closing line here, so this is ordinary
    // text rather than a duplicated metadata card plus the same source.
    let mixed_final_crlf = "---\rtitle: Draft\r---\r\n\r\n# Body\r";
    assert!(scan_frontmatter(mixed_final_crlf).block.is_none());
    let mixed = parse_doc(mixed_final_crlf, &options);
    validate_document(mixed_final_crlf, 0, &mixed);
    assert!(
        !mixed
            .blocks
            .iter()
            .any(|block| matches!(block, BlockNode::Custom { .. }))
    );
    assert!(!mixed.frontmatter_block);

    // Genuine CRLF frontmatter (even with a bare-CR body line afterwards) is
    // still recognized once, with non-overlapping spans.
    let crlf = "---\r\ntitle: Draft\r\n---\r\n\r\n# Body\r";
    assert!(scan_frontmatter(crlf).block.is_some());
    let crlf_doc = parse_doc(crlf, &options);
    validate_document(crlf, 0, &crlf_doc);
    let BlockNode::Custom { node, .. } = &crlf_doc.blocks[0] else {
        panic!("expected CRLF frontmatter card");
    };
    assert_eq!(node.source_range(), Some(0..crlf.find("\r\n\r\n# Body").unwrap()));
    assert!(matches!(crlf_doc.blocks[1], BlockNode::Heading { level: 1, .. }));
}

#[test]
fn frontmatter_the_yaml_parser_hangs_on_stays_text() {
    let bad = format!("---{0}title: {1}unclosed{0}---{0}{0}# Body{0}", char::from(10u8), '"');
    assert!(scan_frontmatter(&bad).block.is_none());
    let document = parse_doc(&bad, &MordantOptions::default());
    validate_document(&bad, 0, &document);
}
