use gpui::{
    App, IntoElement, ListState, ParentElement as _, SharedString, Styled as _, Window, div,
};

use std::{
    collections::HashMap,
    ops::{Range, RangeInclusive},
    sync::Arc,
};

use crate::text::{
    SelectionFormat,
    node::{BlockNode, NodeContext, SelectionStyles, SourceRangeSelection, Span},
};

/// The parsed document AST.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ParsedDocument {
    pub(crate) source: SharedString,
    pub(crate) blocks: Arc<Vec<BlockNode>>,
    /// Where the target of each footnote link was written in the source, by
    /// the fragment the link names (`fn-1`, `fnref-1`, `fnref-1-2`).
    ///
    /// `None` when the source defines no footnote. A Markdown source that
    /// defines one is numbered and paired as a whole, so text appended to it
    /// is parsed together with the rest rather than from the last block.
    pub(crate) footnotes: Option<Arc<HashMap<SharedString, Span>>>,
    /// Whether the source defines any link reference (`[label]: url`). A later
    /// definition can change how an earlier reference resolves, so appends to
    /// such a document are parsed whole.
    pub(crate) link_definitions: bool,
    /// Whether the source starts a frontmatter block whose closing delimiter
    /// has not been written yet (or changed). Appending to it must reparse
    /// from the start rather than only the last block.
    pub(crate) frontmatter_open: bool,
    /// Whether the parse produced a closed frontmatter block. Only a parse
    /// starting at absolute document offset zero may do so; seeing this on a
    /// suffix append means the append must be redone as a whole-document parse
    /// rather than spliced. It is not a persistent whole-parse requirement:
    /// once a document has closed frontmatter, ordinary appends may still use
    /// the last-block fast path.
    pub(crate) frontmatter_block: bool,
    /// Cross-block constructs declared by a backend that require whole
    /// document parsing on append (reserved for deferred extensions).
    pub(crate) whole_parse: bool,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct NodeRenderOptions {
    pub(crate) ix: usize,
    pub(crate) in_list: bool,
    pub(crate) todo: bool,
    pub(crate) ordered: bool,
    pub(crate) list_start: Option<u32>,
    pub(crate) depth: usize,
    pub(crate) is_last: bool,
    /// Whether this block opens its flow -- the document or a blockquote --
    /// and so takes no gap above it. An HTML block container passes it on to
    /// its own first child.
    pub(crate) is_first: bool,
    /// The previous sibling block, whose own bottom gap counts toward the
    /// gap above a heading or a rule.
    pub(crate) prev: PrevBlock,
}

/// The kind of block before the one being rendered, as far as the gaps of
/// headings and rules care.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PrevBlock {
    #[default]
    Other,
    /// A heading of the given level.
    Heading(u8),
    Rule,
}

/// Where the block at `ix` stands in its flow: whether it is the first block
/// that shows anything, and the visible block before it. Link definitions
/// and other blocks that render nothing are skipped, so a document opening
/// with `[ref]: url` still starts flush.
pub(crate) fn flow_position<B: std::borrow::Borrow<BlockNode>>(
    blocks: &[B],
    ix: usize,
) -> (bool, PrevBlock) {
    let prev = blocks[..ix].iter().rev().map(B::borrow).find(|block| {
        !matches!(
            block,
            BlockNode::Definition { .. } | BlockNode::Break { .. } | BlockNode::Unknown
        )
    });
    match prev {
        None => (true, PrevBlock::Other),
        Some(BlockNode::Heading { level, .. }) => (false, PrevBlock::Heading(*level)),
        Some(BlockNode::HorizontalRule { .. }) => (false, PrevBlock::Rule),
        Some(_) => (false, PrevBlock::Other),
    }
}

impl NodeRenderOptions {
    pub(crate) fn is_last(mut self, is_last: bool) -> Self {
        self.is_last = is_last;
        self
    }
}

impl ParsedDocument {
    /// Whether text appended to this document has to be parsed together
    /// with all of it rather than from its last block: its footnotes are
    /// paired with their references, link reference definitions can resolve
    /// earlier labels, frontmatter is still open, or a backend declared a
    /// cross-block construct. Closed frontmatter is handled separately (see
    /// [`Self::frontmatter_block`]) because it only guards a suffix parse that
    /// unexpectedly synthesized frontmatter, not later ordinary appends.
    pub(crate) fn parses_whole(&self) -> bool {
        self.footnotes.is_some()
            || self.link_definitions
            || self.frontmatter_open
            || self.whole_parse
    }

    /// The source a footnote link's target was drawn from, for a link to
    /// `#fragment`.
    pub(crate) fn footnote_target(&self, url: &str) -> Option<Range<usize>> {
        let span = self.footnotes.as_ref()?.get(url.strip_prefix('#')?)?;
        Some(span.start..span.end)
    }

    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for block in self.blocks.iter() {
            text.push_str(&block.text());
        }
        text
    }

    /// The selected text across all blocks, in `format`.
    ///
    /// In [`SelectionFormat::Source`] each block reconstructs its own Markdown
    /// source (inline markup, and block prefixes for headings and lists), and
    /// top-level blocks are joined with a blank line so the result re-renders
    /// with the same block structure.
    ///
    /// Paint and synchronous Copy project the current gesture onto retained
    /// native layouts. In a scrollable (virtualized) view some covered blocks
    /// have never been laid out and report nothing. The selection is continuous,
    /// so its interior blocks are emitted whole rather than dropped. `blocks`
    /// bounds that span; it comes from the selection endpoints, which hold on
    /// to their block index even after scrolling out of view. Without it, fall
    /// back to the blocks with projected selections.
    ///
    /// A standalone image (a paragraph that is only an image) has no selectable
    /// text run, so it never carries a selection of its own. It is therefore
    /// included when it is *enclosed* by the selection — some block before and
    /// some block after it are selected — mirroring how an inline image is
    /// emitted when the selection runs into it. (Select-all returns the source
    /// verbatim, so a leading or trailing image is still copied there.)
    pub(super) fn selected_text(
        &self,
        format: SelectionFormat,
        blocks: Option<RangeInclusive<usize>>,
    ) -> String {
        let requested_blocks = blocks.clone();
        let painted = self
            .blocks
            .iter()
            .map(|block| block.has_selection())
            .collect::<Vec<_>>();
        let (Some(painted_first), Some(painted_last)) = (
            painted.iter().position(|painted| *painted),
            painted.iter().rposition(|painted| *painted),
        ) else {
            return String::new();
        };

        let last_ix = self.blocks.len().saturating_sub(1);
        let (first, last) = match blocks {
            Some(blocks) => (*blocks.start().min(&last_ix), *blocks.end().min(&last_ix)),
            None => (painted_first, painted_last),
        };

        // A selection within one style copies as the text it renders; one
        // that is only partly painted cannot tell, and keeps its source.
        let format = match format {
            SelectionFormat::SourceAcrossStyles
                if first == last
                    && painted[first]
                    && self.blocks[first].selection_styles() != SelectionStyles::Mixed =>
            {
                SelectionFormat::Plain
            }
            SelectionFormat::SourceAcrossStyles => SelectionFormat::Source,
            format => format,
        };

        if format == SelectionFormat::Plain {
            let mut text = String::new();
            for (ix, block) in self.blocks.iter().enumerate().take(last + 1).skip(first) {
                let selected = block.selected_text(format);
                let is_virtual_endpoint = requested_blocks
                    .as_ref()
                    .is_some_and(|blocks| ix == *blocks.start() || ix == *blocks.end());
                if requested_blocks.is_some() && !is_virtual_endpoint {
                    text.push_str(&block.text());
                } else if !selected.is_empty() {
                    text.push_str(&selected);
                } else if !painted[ix] {
                    // Never painted, so it cannot report a selection of its own
                    // even though the span covers it. A painted block that came
                    // up empty really has nothing selected, and stays empty.
                    text.push_str(&block.text());
                }
            }
            return text;
        }

        let mut out: Vec<String> = Vec::new();
        for (ix, block) in self.blocks.iter().enumerate().take(last + 1).skip(first) {
            // The selection is one continuous range, so only the block it
            // starts in and the block it ends in can be partly selected.
            // Everything between them is covered whole, and so is any block
            // that reports nothing — it either scrolled past without painting,
            // or renders no selectable text run at all (a rule, a break, a
            // custom node, a standalone image).
            let source = if (ix == first || ix == last) && painted[ix] {
                block.selected_text(format)
            } else {
                self.whole_source(block)
            };

            let trimmed = source.trim_end_matches('\n');
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        out.join("\n\n")
    }

    /// The whole source of a block the selection covers.
    ///
    /// Copied straight out of the original text, which the Markdown parser
    /// locates per block. That keeps whatever the author wrote — `_italic_`
    /// stays `_italic_`, a reference link keeps its `[ref]` form, a table keeps
    /// its column padding — and it needs no rule of its own per block type.
    /// Blocks the parser could not locate fall back to reconstruction.
    fn whole_source(&self, block: &BlockNode) -> String {
        if let Some(span) = block.span()
            && let Some(source) = self.source.get(span.start..span.end)
        {
            return source.to_string();
        }

        block.selected_text(SelectionFormat::Source)
    }

    pub(super) fn selected_source_range(&self) -> Option<Range<usize>> {
        let mut selected = SourceRangeSelection::Unselected;
        for block in self.blocks.iter() {
            selected.merge(block.selected_source_range());
        }
        selected.into_range()
    }

    /// Synchronously clear the selection stored in every inline state.
    ///
    /// This mirrors the [`selected_text`](Self::selected_text) traversal so the
    /// stored selection can be cleared without relying on a repaint. Offscreen
    /// (virtualized) views do not repaint, so their `InlineState.selection`
    /// would otherwise retain stale values from the last painted frame.
    pub(super) fn clear_selection(&self) {
        for block in self.blocks.iter() {
            block.clear_selection();
        }
    }

    /// Converts the node to markdown format.
    ///
    /// This is used to generate markdown for test.
    #[allow(dead_code)]
    pub(crate) fn to_markdown(&self) -> String {
        self.blocks
            .iter()
            .map(|child| child.to_markdown())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub(super) fn render_root(
        &self,
        list_state: Option<ListState>,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let Some(list_state) = list_state else {
            let blocks_len = self.blocks.len();
            return div().children(self.blocks.iter().enumerate().map(move |(ix, node)| {
                let is_last = ix + 1 == blocks_len;
                let (is_first, prev) = flow_position(&self.blocks, ix);
                node.render_block(
                    NodeRenderOptions {
                        ix,
                        is_last,
                        is_first,
                        prev,
                        ..Default::default()
                    },
                    node_cx,
                    window,
                    cx,
                )
            }));
        };

        let options = NodeRenderOptions {
            is_last: true,
            ..Default::default()
        };

        let blocks = &self.blocks;
        if list_state.item_count() != blocks.len() {
            list_state.reset(blocks.len());
        }

        div().size_full().child(
            gpui::list(list_state, {
                let node_cx = node_cx.clone();
                let blocks = blocks.clone();
                move |ix, window, cx| {
                    let is_last = ix + 1 == blocks.len();
                    let (is_first, prev) = flow_position(&blocks, ix);
                    blocks[ix]
                        .render_block(
                            NodeRenderOptions {
                                ix,
                                is_last,
                                is_first,
                                prev,
                                ..options
                            },
                            &node_cx,
                            window,
                            cx,
                        )
                        .into_any_element()
                }
            })
            .size_full(),
        )
    }
}

/// Whether appending `appended_tail` to `document` must reparse the whole
/// document instead of only its last block.
///
/// This is the single conservative decision point for streaming appends. It is
/// pure so the split-point tests can exercise it without a GPUI view. The
/// four triggers are:
///
/// 1. the document already defines footnotes or link reference definitions
///    (or declares a cross-block construct);
/// 2. the appended tail contains a footnote reference/definition, a link
///    reference definition, or a potentially unresolved reference label;
/// 3. the appended tail starts with a `---`/`===` line (setext underline,
///    thematic break or frontmatter delimiter);
/// 4. frontmatter is currently open, or the tail closes/changes frontmatter.
pub(crate) fn tail_requires_whole_parse(document: &ParsedDocument, appended_tail: &str) -> bool {
    // Trigger 1: document-global definitions already exist.
    if document.footnotes.is_some() || document.link_definitions || document.whole_parse {
        return true;
    }
    // Trigger 2: global constructs arrive in the tail.
    let line_prefix = document
        .source
        .as_ref()
        .rsplit(['\r', '\n'])
        .next()
        .unwrap_or("");
    if tail_contains_global_construct(appended_tail, line_prefix) {
        return true;
    }
    // Trigger 3: conservative setext/thematic-break/frontmatter guard.
    if starts_with_setext_or_delimiter_line(appended_tail) {
        return true;
    }
    // Trigger 4: raw HTML classification can change across the append
    // boundary. A new `<` in the tail can start an HTML block/inline tag that
    // merges with or splits a preceding paragraph, and an unclosed `<` still
    // open in the existing source (after its last completed `>`, possibly on
    // an earlier line) can become an HTML block when the tail completes or
    // extends its tag name or comment. Reparse whole in those cases; ordinary
    // prose and fixtures without raw HTML markup keep the last-block fast
    // path. A lone `>` (such as a blockquote marker) is harmless when the
    // existing source has no open `<`.
    let source = document.source.as_ref();
    let source_after_last_tag = source
        .rfind('>')
        .map_or(source, |ix| &source[ix + 1..]);
    if appended_tail.contains('<') || source_after_last_tag.contains('<') {
        return true;
    }
    // Trigger 5: frontmatter is open, its header line can still change how the
    // block is recognized, or the tail may close/change it.
    if document.frontmatter_open {
        return true;
    }
    if source_starts_frontmatter(document.source.as_ref())
        && (tail_has_frontmatter_delimiter_line(appended_tail)
            || frontmatter_header_incomplete(document.source.as_ref()))
    {
        return true;
    }
    false
}

/// A cheap conservative scan for constructs that can change how earlier blocks
/// parse: footnotes, link reference definitions, and reference-style labels.
fn tail_contains_global_construct(tail: &str, line_prefix: &str) -> bool {
    if tail.contains("[^") {
        return true;
    }
    let bytes = tail.as_bytes();
    let mut line_start = 0;
    while line_start <= bytes.len() {
        let line_end = bytes[line_start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |ix| line_start + ix);
        let line = &tail[line_start..line_end];
        if line_has_link_reference_definition(line) {
            return true;
        }
        if line_start == bytes.len() {
            break;
        }
        line_start = line_end + 1;
    }
    tail_has_reference_label(tail, line_prefix)
}

fn line_has_link_reference_definition(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut start = 0;
    while start < bytes.len() && start < 3 && matches!(bytes[start], b' ' | b'\t') {
        start += 1;
    }
    if bytes.get(start) != Some(&b'[') {
        return false;
    }
    let mut i = start + 1;
    let mut label_len = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => {
                i += 2;
                label_len += 1;
            }
            b']' => {
                return label_len > 0 && bytes.get(i + 1) == Some(&b':');
            }
            b'\r' => return false,
            _ => {
                i += 1;
                label_len += 1;
            }
        }
    }
    false
}

/// Whether `tail` contains an unescaped `[...]` label that is not immediately
/// an inline link destination (`(url)`). Backtick code spans and syntactically
/// recognized GFM task-list markers are skipped.
fn tail_has_reference_label(tail: &str, line_prefix: &str) -> bool {
    let bytes = tail.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'`' => {
                let mut run = 1;
                while i + run < bytes.len() && bytes[i + run] == b'`' {
                    run += 1;
                }
                // Skip a matching closing run; an unclosed run is just text.
                let mut j = i + run;
                let mut closed = None;
                while j < bytes.len() {
                    if bytes[j] == b'`' {
                        let mut close_run = 1;
                        while j + close_run < bytes.len() && bytes[j + close_run] == b'`' {
                            close_run += 1;
                        }
                        if close_run == run {
                            closed = Some(j + close_run);
                            break;
                        }
                        j += close_run;
                    } else {
                        j += 1;
                    }
                }
                i = closed.unwrap_or(i + run);
            }
            b'[' => {
                if bytes.get(i + 1) == Some(&b'^') {
                    return true;
                }
                if task_list_marker_at(tail, i, line_prefix) {
                    i += 3;
                    continue;
                }
                let mut j = i + 1;
                let mut close = None;
                while j < bytes.len() && !matches!(bytes[j], b'\n' | b'\r') {
                    match bytes[j] {
                        b'\\' => j += 2,
                        b']' => {
                            close = Some(j);
                            break;
                        }
                        _ => j += 1,
                    }
                }
                if let Some(close) = close {
                    let label = &tail[i + 1..close];
                    let next = bytes.get(close + 1).copied();
                    if !label.trim().is_empty() && next != Some(b'(') {
                        return true;
                    }
                    i = close + 1;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    false
}

/// Whether `[x]`/`[X]`/`[ ]` at `at` is a GFM task-list item marker: it must
/// follow a list marker on the same line, and not be a link reference
/// definition label (`- [x]: /url`).
fn task_list_marker_at(tail: &str, at: usize, line_prefix: &str) -> bool {
    let bytes = tail.as_bytes();
    if bytes.get(at) != Some(&b'[')
        || at + 3 > bytes.len()
        || !matches!(bytes[at + 1], b' ' | b'x' | b'X')
        || bytes[at + 2] != b']'
        || bytes.get(at + 3) == Some(&b':')
    {
        return false;
    }
    let before = &tail[..at];
    if let Some(line_start) = before.rfind(['\r', '\n']).map(|ix| ix + 1) {
        return line_prefix_is_list_item_marker(&bytes[line_start..at]);
    }
    if line_prefix.is_empty() {
        return line_prefix_is_list_item_marker(&bytes[..at]);
    }
    let prefix = line_prefix.as_bytes();
    let mut combined = Vec::with_capacity(prefix.len() + at);
    combined.extend_from_slice(prefix);
    combined.extend_from_slice(&bytes[..at]);
    line_prefix_is_list_item_marker(&combined)
}

/// Whether `prefix` (the bytes from a physical line start up to a task marker)
/// is a sequence of blockquote markers and list-item markers ending in a list
/// marker followed by whitespace. Container prefixes and same-line nested list
/// markers are accepted; ordinary prose containing `[x]` is not.
fn line_prefix_is_list_item_marker(prefix: &[u8]) -> bool {
    let mut i = 0;
    let mut last_was_list_marker = false;
    loop {
        while i < prefix.len() && matches!(prefix[i], b' ' | b'\t') {
            i += 1;
        }
        if i >= prefix.len() {
            break;
        }
        if prefix[i] == b'>' {
            i += 1;
            last_was_list_marker = false;
            continue;
        }
        match prefix[i] {
            b'-' | b'+' | b'*' => i += 1,
            b'0'..=b'9' => {
                let mut digits = 0;
                while i < prefix.len() && digits < 9 && prefix[i].is_ascii_digit() {
                    i += 1;
                    digits += 1;
                }
                if !matches!(prefix.get(i), Some(b'.' | b')')) {
                    return false;
                }
                i += 1;
            }
            _ => return false,
        }
        let ws_start = i;
        while i < prefix.len() && matches!(prefix[i], b' ' | b'\t') {
            i += 1;
        }
        if i == ws_start {
            return false;
        }
        last_was_list_marker = true;
    }
    last_was_list_marker
}

fn starts_with_setext_or_delimiter_line(tail: &str) -> bool {
    let trimmed = tail.trim_start_matches([' ', '\t', '\r', '\n']);
    let line = trimmed.split(['\r', '\n']).next().unwrap_or("");
    let line = line.trim_start_matches([' ', '\t']);
    line.starts_with("---") || line.starts_with("===")
}

fn source_starts_frontmatter(source: &str) -> bool {
    let first = source.split(['\r', '\n']).next().unwrap_or("");
    first.starts_with("---")
}

/// Whether the source starts with `---` and its second line is not yet ended.
/// Appending to that line can turn it from ordinary text into the YAML-looking
/// line that unlocks frontmatter, so the whole document must be reparsed.
fn frontmatter_header_incomplete(source: &str) -> bool {
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !matches!(bytes[i], b'\r' | b'\n') {
        i += 1;
    }
    if i >= bytes.len() {
        return false;
    }
    if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
        i += 2;
    } else {
        i += 1;
    }
    !bytes[i..].iter().any(|&byte| matches!(byte, b'\r' | b'\n'))
}

fn tail_has_frontmatter_delimiter_line(tail: &str) -> bool {
    tail.split(['\r', '\n'])
        .any(|line| line.starts_with("---"))
}

#[cfg(test)]
mod tests {
    use super::{ParsedDocument, PrevBlock, flow_position, tail_requires_whole_parse};
    use crate::text::{format::markdown, node::NodeContext};

    fn positions(source: &str) -> Vec<(bool, PrevBlock)> {
        let document = markdown::parse(source, &mut NodeContext::default()).unwrap();
        (0..document.blocks.len())
            .map(|ix| flow_position(&document.blocks, ix))
            .collect()
    }

    #[test]
    fn flow_position_skips_blocks_that_render_nothing() {
        // The definition renders nothing, so the heading still opens the flow.
        let flow = positions("[ref]: https://example.com\n\n# Title\n\ntext");
        assert_eq!(flow[1], (true, PrevBlock::Other));
        assert_eq!(flow[2], (false, PrevBlock::Heading(1)));
    }

    #[test]
    fn flow_position_reports_the_previous_heading_or_rule() {
        let flow = positions("text\n\n## A\n\n---\n\n### B");
        assert_eq!(
            flow,
            [
                (true, PrevBlock::Other),
                (false, PrevBlock::Other),
                (false, PrevBlock::Heading(2)),
                (false, PrevBlock::Rule),
            ]
        );
    }

    fn doc_with(source: &str) -> ParsedDocument {
        ParsedDocument {
            source: source.to_string().into(),
            ..Default::default()
        }
    }

    #[test]
    fn tail_requires_whole_parse_keeps_the_fast_path_for_plain_tails() {
        let document = doc_with("plain text");
        for tail in [
            "",
            " more",
            "\n\nanother paragraph",
            " [link](https://example.com)",
            " ![alt](image.png)",
            " `[looks like a reference]`",
            r" \[escaped]",
            " ~~strike~~",
            "-- -",
            "not --- a delimiter",
        ] {
            assert!(
                !tail_requires_whole_parse(&document, tail),
                "tail {tail:?} should keep the last-block fast path"
            );
        }
    }

    #[test]
    fn tail_requires_whole_parse_triggers_on_existing_global_constructs() {
        let mut with_footnotes = doc_with("text[^a]");
        with_footnotes.footnotes = Some(std::sync::Arc::new(std::collections::HashMap::new()));
        assert!(tail_requires_whole_parse(&with_footnotes, " more"));

        let mut with_link_defs = doc_with("[id]: https://example.com");
        with_link_defs.link_definitions = true;
        assert!(tail_requires_whole_parse(&with_link_defs, " more"));

        let mut backend_whole = doc_with("extension");
        backend_whole.whole_parse = true;
        assert!(tail_requires_whole_parse(&backend_whole, " more"));
    }

    #[test]
    fn tail_requires_whole_parse_triggers_on_global_constructs_in_the_tail() {
        let document = doc_with("plain text");
        for tail in [
            "[^a]",
            "\n[^a]: footnote",
            "[id]: https://example.com",
            "\n\nSee [id].",
            " [label][ref]",
            " [^1]",
            " `[^a]`",
        ] {
            assert!(
                tail_requires_whole_parse(&document, tail),
                "tail {tail:?} should force a whole parse"
            );
        }
        for tail in [
            " `[id]`",
            r" \[escaped]",
            "[inline](https://example.com)",
            " ![alt](image.png)",
        ] {
            assert!(
                !tail_requires_whole_parse(&document, tail),
                "tail {tail:?} should not force a whole parse"
            );
        }
    }

    #[test]
    fn tail_requires_whole_parse_skips_gfm_task_list_markers() {
        let document = doc_with("plain text");
        for tail in [
            "\n- [x] done",
            "\n- [X] done",
            "\n- [ ] open",
            "\n* [x] star",
            "\n+ [x] plus",
            "\n1. [ ] ordered",
            "\n12) [x] ordered paren",
            "\n  - [x] nested indent",
            "\n    - [x] deeper nested",
            "\n> - [x] blockquote list",
            "\n> > 1. [ ] nested quote list",
            "\n- - [x] same-line nested marker",
        ] {
            assert!(
                !tail_requires_whole_parse(&document, tail),
                "task marker tail {tail:?} should keep the fast path"
            );
        }
        // A list marker split from its task marker across an append boundary.
        assert!(!tail_requires_whole_parse(&doc_with("- "), "[x] done"));
        assert!(!tail_requires_whole_parse(&doc_with("> - "), "[X] done"));
        assert!(!tail_requires_whole_parse(&doc_with("1. "), "[ ] todo"));

        // Legitimate reference labels and definition-like list content remain
        // conservative whole-parse triggers.
        for tail in [
            "\nSee [x] in prose.",
            "\n[x]",
            "\n[x] standalone",
            "\n[label]",
            "\n- text [x]",
            "\n- [x]: https://example.com",
            "\n[x]: https://example.com",
            "\n> [x] quoted prose",
            "\n- [x] see [ref].",
            "\n- [x] done\nnext [ref]",
        ] {
            assert!(
                tail_requires_whole_parse(&document, tail),
                "tail {tail:?} should force a whole parse"
            );
        }
        assert!(tail_requires_whole_parse(
            &doc_with("prose "),
            "[x] later"
        ));
    }

    #[test]
    fn tail_requires_whole_parse_guards_setext_lines_and_frontmatter() {
        let document = doc_with("plain text");
        for tail in ["---", "===", "\n---\n", "  ===  ", "\n  ---"] {
            assert!(
                tail_requires_whole_parse(&document, tail),
                "setext-like tail {tail:?} should force a whole parse"
            );
        }

        let mut open = doc_with("---\ntitle: Hello");
        open.frontmatter_open = true;
        assert!(tail_requires_whole_parse(&open, "\n---\n\nBody"));

        let closed = doc_with("---\ntitle: Hello\n---\n\nBody");
        assert!(!tail_requires_whole_parse(&closed, "\n\nMore"));
        assert!(tail_requires_whole_parse(&closed, "\n---\nchanged"));
        assert!(!tail_requires_whole_parse(
            &doc_with("plain"),
            "\nMore\n---\nstill text"
        ));
    }
}
