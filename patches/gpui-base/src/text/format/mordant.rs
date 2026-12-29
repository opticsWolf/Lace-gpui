//! Mordant AST to GPUI document conversion.
//!
//! This module is the only place that knows Mordant's arena AST. Everything it
//! returns is GPUI's backend-neutral document model (`ParsedDocument`,
//! `BlockNode`, `Paragraph`, `InlineNode`), including opaque extension nodes
//! for frontmatter and math.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    ops::Range,
    panic::AssertUnwindSafe,
    sync::Arc,
};

use gpui::SharedString;
use mordant::{
    ast::{
        self, Arena, CodeBlockKind, ExtensionData, HeadingKind, KindData, NodeRef, Task,
        TextQualifier, TypeData,
    },
    footnote, math, meta,
    parser::{self, GfmOptions, LinkifyOptions, Parser, ParserExtension as _},
    text::{BasicReader, Lines},
    util::{is_blank, tab_width},
};

use crate::text::{
    document::ParsedDocument,
    format::{
        MordantOptions,
        markdown::{
            self, aligned_source_segments, decoded_entity, is_east_asian_wide,
            normalize_inline_boundaries, push_source_segment, source_segments,
        },
    },
    markdown_ext::{
        FRONTMATTER_EXTENSION_KIND, FrontmatterData, HTML_BLOCK_EXTENSION_KIND,
        HTML_INLINE_EXTENSION_KIND, MATH_BLOCK_EXTENSION_KIND, MATH_INLINE_EXTENSION_KIND,
        MathExtensionData, OpaqueExtensionData, RawHtmlExtensionData,
    },
    node::{
        BlockNode, CodeBlock, ColumnumnAlign, ImageNode, InlineNode, LinkMark, NodeContext,
        Paragraph, SourceSegment, Span, Table, TextMark,
    },
};

/// Parse `source` with Mordant and convert the arena AST to GPUI's document.
///
/// Panics in the third-party parser or our conversion are caught and turned
/// into a predictable plain-text document, matching GPUI's defensive posture
/// for untrusted Markdown.
pub(crate) fn parse(
    source: &str,
    options: &MordantOptions,
    cx: &mut NodeContext,
) -> Result<ParsedDocument, SharedString> {
    let offset = cx.offset;
    guarded_parse(source, cx, || parse_inner(source, options, offset))
}

/// Run a Mordant parse/conversion under `catch_unwind` and turn panics or
/// conversion errors into GPUI's readable plain-text document.
fn guarded_parse(
    source: &str,
    cx: &mut NodeContext,
    parse: impl FnOnce() -> Result<(ParsedDocument, LinkDefinitions), String>,
) -> Result<ParsedDocument, SharedString> {
    let result = std::panic::catch_unwind(AssertUnwindSafe(parse));
    match result {
        Ok(Ok((document, link_refs))) => {
            for (identifier, link) in link_refs {
                cx.add_ref(identifier, link);
            }
            Ok(document)
        }
        Ok(Err(error)) => {
            tracing::warn!("Mordant conversion failed: {}", error);
            Ok(markdown::plain_text_document(source, cx))
        }
        Err(_) => {
            tracing::warn!("Mordant parser panicked; falling back to plain text");
            Ok(markdown::plain_text_document(source, cx))
        }
    }
}

type LinkDefinitions = BTreeMap<SharedString, LinkMark>;

fn parse_inner(
    source: &str,
    options: &MordantOptions,
    offset: usize,
) -> Result<(ParsedDocument, LinkDefinitions), String> {
    // Frontmatter only ever opens at absolute document offset zero. A suffix
    // append reparses a local slice that may begin with a thematic break (or
    // ordinary text) which looks like `---`; it must never synthesize
    // frontmatter or register the meta extension for that local line.
    let frontmatter = if options.frontmatter && offset == 0 {
        scan_frontmatter(source)
    } else {
        FrontmatterScan::default()
    };
    let frontmatter_block_present = frontmatter.block.is_some();
    let parser = build_parser(options, frontmatter.block.is_some());
    let mut reader = BasicReader::new(source);
    let (arena, document_ref) = parser.parse(&mut reader);

    let metadata_entries = frontmatter
        .block
        .as_ref()
        .map(|_| document_metadata_entries(&arena, document_ref))
        .unwrap_or_default();
    let frontmatter_block = frontmatter.block.as_ref().map(|block| {
        let raw = source
            .get(block.yaml.clone())
            .unwrap_or_default()
            .trim_end_matches(['\r', '\n'])
            .to_string();
        FrontmatterBlock {
            range: block.range.clone(),
            data: FrontmatterData {
                raw_yaml: raw,
                entries: metadata_entries,
            },
        }
    });

    let mut converter = Converter {
        arena: &arena,
        source,
        offset,
        options,
        line_index: LineIndex::new(source),
        frontmatter: frontmatter_block,
        link_refs: BTreeMap::new(),
        footnote_defs: Vec::new(),
        footnote_defs_raw: Vec::new(),
        footnote_refs: Vec::new(),
        footnote_ref_counts: HashMap::new(),
        any_footnote_def: false,
        loose_list: false,
        list_item_offsets: RefCell::new(HashMap::new()),
    };
    converter.collect_footnote_defs(document_ref);

    let root_children: Vec<NodeRef> = arena[document_ref].children(&arena).collect();
    let mut blocks = Vec::new();
    if let Some(frontmatter) = &converter.frontmatter {
        let range = frontmatter.range.clone();
        let source_slice = source[range.clone()].to_string();
        let span = converter.abs_span(range);
        let node = MarkdownNodeBuilder::new(
            FRONTMATTER_EXTENSION_KIND,
            frontmatter.data.clone(),
        )
        .text(source_slice.clone())
        .markdown(source_slice)
        .accessibility_label("Frontmatter")
        .span(span)
        .build();
        blocks.push(BlockNode::Custom {
            node,
            state: Default::default(),
        });
    }
    blocks.extend(converter.convert_children(&root_children));

    // Numbered footnotes are drawn as an ordered list at the end, like GFM.
    if let Some(list) = converter.footnote_list() {
        blocks.push(list);
    }

    let mut targets = HashMap::new();
    for (number, def_span) in &converter.footnote_defs {
        if *number > 0 {
            targets.insert(format!("fn-{number}").into(), *def_span);
        }
    }
    for occurrence in &converter.footnote_refs {
        let fragment = if occurrence.nth == 1 {
            format!("fnref-{}", occurrence.number)
        } else {
            format!("fnref-{}-{}", occurrence.number, occurrence.nth)
        };
        targets.insert(fragment.into(), occurrence.span);
    }
    let has_footnotes = converter.any_footnote_def || !converter.footnote_refs.is_empty();

    let document = ParsedDocument {
        source: source.to_string().into(),
        blocks: Arc::new(blocks),
        footnotes: has_footnotes.then(|| Arc::new(targets)),
        link_definitions: !converter.link_refs.is_empty(),
        frontmatter_open: frontmatter.open,
        frontmatter_block: frontmatter_block_present,
        whole_parse: false,
    };
    Ok((document, converter.link_refs))
}

fn build_parser(options: &MordantOptions, register_meta: bool) -> Parser {
    let mut parser_options = parser::Options::default();
    parser_options.attributes = options.link_attributes;
    parser_options.auto_heading_ids = options.auto_heading_ids;

    let ext_options = options.clone();
    let extension = parser::parser_extension(move |parser: &mut Parser| {
        if ext_options.gfm {
            if ext_options.linkify {
                // Explicit safe protocol policy for bare-URL GFM linkify.
                parser::gfm(GfmOptions {
                    linkify: LinkifyOptions {
                        allowed_protocols: vec![
                            "http".to_string(),
                            "https".to_string(),
                            "mailto".to_string(),
                        ],
                        ..LinkifyOptions::default()
                    },
                })
                .apply(parser);
            } else {
                // Mordant's GfmOptions cannot disable linkify through its
                // public API (the Scan trait is private), so build GFM from
                // the individual public extension functions when linkify is
                // off; this keeps the explicit policy honest.
                parser::gfm_table().apply(parser);
                parser::gfm_strikethrough().apply(parser);
                parser::gfm_task_list_item().apply(parser);
            }
        }
        if ext_options.frontmatter && register_meta {
            meta::meta_parser_extension(meta::MetaParserOptions::default()).apply(parser);
        }
        if ext_options.footnotes {
            footnote::footnote_parser_extension().apply(parser);
        }
        if ext_options.math {
            math::math_parser_extension(math::MathParserOptions::default()).apply(parser);
        }
    });
    Parser::with_extensions(parser_options, extension)
}

struct FrontmatterScan {
    block: Option<FrontmatterCandidate>,
    open: bool,
}

impl Default for FrontmatterScan {
    fn default() -> Self {
        Self {
            block: None,
            open: false,
        }
    }
}

struct FrontmatterCandidate {
    range: Range<usize>,
    yaml: Range<usize>,
}

struct FrontmatterBlock {
    range: Range<usize>,
    data: FrontmatterData,
}

/// Physical lines as Mordant's `BasicReader` sees them: only `\n` ends a
/// line (with a preceding `\r` forming a CRLF terminator). A bare `\r` is
/// ordinary line content, not a line break. Using this for frontmatter
/// eligibility keeps the scanner consistent with the published parser, which
/// requires an LF-terminated opening line in `meta`.
fn scan_frontmatter_lines(source: &str) -> Vec<Line> {
    let bytes = source.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;
    for (i, &byte) in bytes.iter().enumerate() {
        if byte == b'\n' {
            let content_end = if i > start && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            lines.push(Line {
                index,
                start,
                content_end,
                end: i + 1,
            });
            start = i + 1;
            index += 1;
        }
    }
    lines.push(Line {
        index,
        start,
        content_end: bytes.len(),
        end: bytes.len(),
    });
    lines
}

// Lace: the same guard as `lace_markdown::scan_frontmatter`; keep them alike.
/// Guard against endless loops and panics in `yaml-peg 1.0.9`:
/// - `string_quoted` has no EOF check on malformed quoted scalars (and misparses
///   `\\"` as `\` followed by an escaped `\"`, swallowing the closing quote);
/// - `tag` indexes `p.tag[&tag]` directly for `!name!...` handles and panics
///   when the handle is undefined.
///
/// Strict per-line rule:
/// - a block containing `\0` is rejected;
/// - any line containing a `!handle!` tag is rejected;
/// - a line with no `"` and no `'` is allowed;
/// - after a plain `key:` or `- ` prefix, a single complete `"..."`
///   (allowing only `\"` escapes, rejecting `\\` and other backslashes) or
///   `'...'` (respecting `''`) running to the end of the line is allowed;
/// - otherwise, the line must contain no `"` and every `'` must sit strictly
///   between two letters (e.g. `title: It's here`).
///
/// Anything else falls back to ordinary Markdown: a parser that hangs takes
/// the window with it, and no timeout can stop it.
fn has_unsafe_yaml_line(yaml: &str) -> bool {
    if yaml.contains('\0') {
        return true;
    }
    for line in yaml.split(['\n', '\r']) {
        if has_tag_handle(line) {
            return true;
        }
        if !line.contains(['"', '\'']) {
            continue;
        }
        if is_single_quoted_value_line(line) {
            continue;
        }
        if line.contains('"') {
            return true;
        }
        let chars: Vec<char> = line.chars().collect();
        for (i, &ch) in chars.iter().enumerate() {
            if ch == '\'' {
                let between_letters = i > 0
                    && i + 1 < chars.len()
                    && chars[i - 1].is_alphabetic()
                    && chars[i + 1].is_alphabetic();
                if !between_letters {
                    return true;
                }
            }
        }
    }
    false
}

/// True when `line` contains a YAML named tag handle (`!<alnum-or-hyphen>+!`),
/// which panics inside `yaml-peg 1.0.9` when not declared in `%TAG`.
fn has_tag_handle(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'!' && bytes.get(i + 1).is_some_and(u8::is_ascii_alphanumeric) {
            let mut j = i + 2;
            while bytes.get(j).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'!') {
                return true;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

/// True when `key` is a simple unquoted YAML mapping key (no block-scalar,
/// flow, tag, anchor, quote, or whitespace characters).
fn is_plain_yaml_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_alphanumeric() || first == '_') {
        return false;
    }
    chars.all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.'))
}

/// True when `line` is `<plain key: | - > <"..." | '...'>` with nothing after
/// the closing quote except whitespace.
fn is_single_quoted_value_line(line: &str) -> bool {
    let trimmed = line.trim_end_matches([' ', '\t']);
    let value = if let Some((prefix, rest)) = trimmed.split_once(':') {
        if !is_plain_yaml_key(prefix.trim_matches([' ', '\t'])) {
            return false;
        }
        rest.trim_start_matches([' ', '\t'])
    } else if let Some(rest) = trimmed.trim_start_matches([' ', '\t']).strip_prefix("- ") {
        rest.trim_start_matches([' ', '\t'])
    } else {
        return false;
    };
    let chars: Vec<char> = value.chars().collect();
    let Some(&quote @ ('"' | '\'')) = chars.first() else {
        return false;
    };
    let mut i = 1;
    while i < chars.len() {
        if quote == '"' && chars[i] == '\\' {
            // `yaml-peg 1.0.9` misparses `\\"` as `\` + escaped `\"`, which
            // swallows the closing quote and loops at EOF; only allow `\"`.
            if chars.get(i + 1) != Some(&'"') {
                return false;
            }
            i += 2;
            continue;
        }
        if quote == '\'' && chars[i] == '\'' && chars.get(i + 1) == Some(&'\'') {
            i += 2;
            continue;
        }
        if chars[i] == quote {
            return i + 1 == chars.len();
        }
        i += 1;
    }
    false
}

fn scan_frontmatter(source: &str) -> FrontmatterScan {
    let lines = scan_frontmatter_lines(source);
    let first = lines.first().copied().unwrap_or(Line {
        index: 0,
        start: 0,
        content_end: 0,
        end: 0,
    });
    if first.start != 0 || !source[..first.content_end].starts_with("---") {
        return FrontmatterScan::default();
    }
    if first.end == first.content_end {
        // `---` without a line ending (including a bare CR, which is not a
        // line ending to Mordant): could still become frontmatter when the
        // streamed newline and body arrive.
        return FrontmatterScan {
            block: None,
            open: true,
        };
    }
    let content_start = first.end;
    if content_start >= source.len() {
        return FrontmatterScan {
            block: None,
            open: true,
        };
    }
    // Mirror Mordant's meta parser: it only opens on a `---` first line, then
    // looks at the next line's trimmed text to avoid stealing setext headings.
    let content_line_index = lines
        .partition_point(|line| line.start <= content_start)
        .saturating_sub(1)
        .min(lines.len() - 1);
    let content_line = lines[content_line_index];
    let content = source[content_line.start..content_line.content_end].trim();
    let looks_yaml = content.contains(':')
        || content.starts_with("- ")
        || content.starts_with('|')
        || content.starts_with('>')
        || content.starts_with("---")
        || content.starts_with("...");
    if content.is_empty() || content == "---" || !looks_yaml {
        return FrontmatterScan::default();
    }

    // Mordant's cont() closes on the first following line that starts with
    // `---`, including a line that starts with it on the first content line.
    // Such an empty frontmatter is not registered so its lines are parsed
    // normally rather than hidden.
    let mut closing = None;
    for line in lines.iter().skip(content_line.index) {
        let text = &source[line.start..line.content_end];
        if text.starts_with("---") {
            closing = Some(*line);
            break;
        }
    }
    match closing {
        Some(close_line) if close_line.index > content_line.index => {
            let range = 0..close_line.content_end;
            let yaml = first.end..close_line.start;
            if has_unsafe_yaml_line(&source[yaml.clone()]) {
                return FrontmatterScan::default();
            }
            FrontmatterScan {
                block: Some(FrontmatterCandidate { range, yaml }),
                open: false,
            }
        }
        Some(_) => FrontmatterScan::default(),
        None => FrontmatterScan {
            block: None,
            open: true,
        },
    }
}

fn document_metadata_entries(arena: &Arena, document_ref: NodeRef) -> Vec<(String, String)> {
    let metadata = match arena[document_ref].kind_data() {
        KindData::Document(document) => document.metadata(),
        _ => return Vec::new(),
    };
    metadata
        .iter()
        .map(|(key, value)| (key.to_string(), format_meta(value)))
        .collect()
}

fn format_meta(meta: &ast::Meta) -> String {
    match meta {
        ast::Meta::Null => "null".to_string(),
        ast::Meta::Bool(value) => value.to_string(),
        ast::Meta::Int(value) => value.to_string(),
        ast::Meta::Float(value) => value.to_string(),
        ast::Meta::String(value) => value.clone(),
        ast::Meta::Sequence(items) => format!(
            "[{}]",
            items
                .iter()
                .map(format_meta)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        ast::Meta::Mapping(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, value)| format!("{}: {}", key, format_meta(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}


/// Small builder around `MarkdownNode` so this module can set the crate-private
/// source span without exposing it publicly.
struct MarkdownNodeBuilder {
    node: crate::text::markdown_ext::MarkdownNode,
    span: Option<Span>,
}

impl MarkdownNodeBuilder {
    fn new<T>(kind: &str, data: T) -> Self
    where
        T: Send + Sync + 'static,
    {
        Self {
            node: crate::text::markdown_ext::MarkdownNode::new(kind.to_string(), data),
            span: None,
        }
    }

    fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.node = self.node.text(text);
        self
    }

    fn markdown(mut self, markdown: impl Into<SharedString>) -> Self {
        self.node = self.node.markdown(markdown);
        self
    }

    fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.node = self.node.accessibility_label(label);
        self
    }

    fn span(mut self, span: Span) -> Self {
        self.span = Some(span);
        self
    }

    fn build(mut self) -> crate::text::markdown_ext::MarkdownNode {
        self.node.set_span(self.span);
        self.node
    }
}

impl From<MarkdownNodeBuilder> for crate::text::markdown_ext::MarkdownNode {
    fn from(builder: MarkdownNodeBuilder) -> Self {
        builder.build()
    }
}

#[derive(Clone, Copy, Debug)]
struct Line {
    index: usize,
    start: usize,
    content_end: usize,
    end: usize,
}

#[derive(Clone, Debug)]
struct LineIndex {
    lines: Vec<Line>,
    source_len: usize,
}

impl LineIndex {
    fn new(source: &str) -> Self {
        let bytes = source.as_bytes();
        let mut lines = Vec::new();
        let mut start = 0;
        let mut i = 0;
        let mut index = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\n' => {
                    lines.push(Line {
                        index,
                        start,
                        content_end: i,
                        end: i + 1,
                    });
                    i += 1;
                    start = i;
                    index += 1;
                }
                b'\r' => {
                    let end = if bytes.get(i + 1) == Some(&b'\n') {
                        i + 2
                    } else {
                        i + 1
                    };
                    lines.push(Line {
                        index,
                        start,
                        content_end: i,
                        end,
                    });
                    i = end;
                    start = i;
                    index += 1;
                }
                _ => i += 1,
            }
        }
        lines.push(Line {
            index,
            start,
            content_end: bytes.len(),
            end: bytes.len(),
        });
        Self {
            lines,
            source_len: source.len(),
        }
    }

    fn line_at(&self, offset: usize) -> Line {
        if self.lines.is_empty() {
            return Line {
                index: 0,
                start: 0,
                content_end: 0,
                end: 0,
            };
        }
        let offset = offset.min(self.source_len);
        let ix = self
            .lines
            .partition_point(|line| line.start <= offset)
            .saturating_sub(1);
        let line = self.lines[ix.min(self.lines.len() - 1)];
        if offset >= self.source_len && self.source_len > 0 {
            // At EOF, stay on the last line.
            line
        } else {
            line
        }
    }

    fn line_start(&self, offset: usize) -> usize {
        self.line_at(offset).start
    }

    fn line_content_end(&self, offset: usize) -> usize {
        self.line_at(offset).content_end
    }

    fn line_end(&self, offset: usize) -> usize {
        self.line_at(offset).end
    }
}

struct FootnotesRefOccurrence {
    number: usize,
    nth: usize,
    span: Span,
}

struct FootnoteDefEntry {
    number: usize,
    def_ref: NodeRef,
}

#[cfg(test)]
thread_local! {
    /// Counts `list_item_offset` queries so the nesting-scaling test can assert
    /// the conversion stays polynomial rather than exponential in depth.
    static LIST_ITEM_OFFSET_CALLS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

struct Converter<'a> {
    arena: &'a Arena,
    source: &'a str,
    offset: usize,
    options: &'a MordantOptions,
    line_index: LineIndex,
    frontmatter: Option<FrontmatterBlock>,
    link_refs: LinkDefinitions,
    /// Numbered footnote definitions (number, span), filled after the
    /// definition blocks are measured.
    footnote_defs: Vec<(usize, Span)>,
    footnote_defs_raw: Vec<FootnoteDefEntry>,
    footnote_refs: Vec<FootnotesRefOccurrence>,
    footnote_ref_counts: HashMap<usize, usize>,
    any_footnote_def: bool,
    /// Whether items converted right now belong to a loose list.
    loose_list: bool,
    /// Memoized continuation offsets of list items, keyed by the item's
    /// unique local source position. Computing an inner item's offset strips
    /// its enclosing containers, which includes calling back into
    /// `list_item_offset` for outer items; without this cache that recursion
    /// repeats every smaller ancestor chain and becomes exponential in list
    /// nesting depth.
    list_item_offsets: RefCell<HashMap<usize, Option<usize>>>,
}

impl<'a> Converter<'a> {
    fn abs_span(&self, range: Range<usize>) -> Span {
        let start = (self.offset + range.start.min(self.source.len()))
            .min(self.offset + self.source.len());
        let end = (self.offset + range.end.min(self.source.len()).max(range.start.min(self.source.len())))
            .min(self.offset + self.source.len());
        Span {
            start: self.clamp_boundary_abs(start),
            end: self.clamp_boundary_abs(end).max(self.clamp_boundary_abs(start)),
        }
    }

    fn clamp_boundary_abs(&self, abs: usize) -> usize {
        let mut local = abs.saturating_sub(self.offset).min(self.source.len());
        while local > 0 && !self.source.is_char_boundary(local) {
            local -= 1;
        }
        self.offset + local
    }

    fn line_at(&self, local: usize) -> Line {
        self.line_index.line_at(local.min(self.source.len()))
    }

    fn line_start(&self, local: usize) -> usize {
        self.line_index.line_start(local.min(self.source.len()))
    }

    fn line_content_end(&self, local: usize) -> usize {
        self.line_index.line_content_end(local.min(self.source.len()))
    }

    fn line_end(&self, local: usize) -> usize {
        self.line_index.line_end(local.min(self.source.len()))
    }

    fn local_node_pos(&self, node_ref: NodeRef) -> Option<usize> {
        self.arena[node_ref].pos()
    }

    fn children(&self, node_ref: NodeRef) -> Vec<NodeRef> {
        self.arena[node_ref].children(self.arena).collect()
    }

    fn collect_footnote_defs(&mut self, node_ref: NodeRef) {
        if let Some(def) = extension_data::<footnote::FootnoteDefinition>(self.arena, node_ref) {
            self.any_footnote_def = true;
            if def.index() > 0 {
                self.footnote_defs_raw.push(FootnoteDefEntry {
                    number: def.index(),
                    def_ref: node_ref,
                });
            }
        }
        for child in self.children(node_ref) {
            self.collect_footnote_defs(child);
        }
    }
}

fn extension_data<'a, T: ExtensionData + 'static>(
    arena: &'a Arena,
    node_ref: NodeRef,
) -> Option<&'a T> {
    match arena[node_ref].kind_data() {
        KindData::Extension(extension) => extension.as_any().downcast_ref::<T>(),
        _ => None,
    }
}

fn decode_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            if let Some(next) = raw[i + 1..].chars().next()
                && next.is_ascii_punctuation()
            {
                out.push(next);
                i += 1 + next.len_utf8();
                continue;
            }
        }
        if bytes[i] == b'&'
            && let Some((decoded, consumed)) = decoded_entity(&raw[i..])
        {
            out.push_str(&decoded);
            i += consumed;
            continue;
        }
        let ch = raw[i..].chars().next().expect("utf8 boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn plain_text_of_children(arena: &Arena, source: &str, node_ref: NodeRef) -> String {
    let mut out = String::new();
    for child in arena[node_ref].children(arena) {
        let node = &arena[child];
        match node.kind_data() {
            KindData::Text(text) => {
                out.push_str(&decode_text(text.str(source)));
                if text.has_qualifiers(TextQualifier::SOFT_LINE_BREAK)
                    || text.has_qualifiers(TextQualifier::HARD_LINE_BREAK)
                {
                    out.push(' ');
                }
            }
            KindData::CodeSpan(code) => out.push_str(&code.str(source)),
            KindData::RawHtml(html) => out.push_str(&html.str(source)),
            _ => {
                for child in node.children(arena) {
                    collect_plain_text(arena, child, source, &mut out);
                }
            }
        }
    }
    out
}

fn collect_plain_text(arena: &Arena, node_ref: NodeRef, source: &str, out: &mut String) {
    let node = &arena[node_ref];
    match node.kind_data() {
        KindData::Text(text) => {
            out.push_str(&decode_text(text.str(source)));
            if text.has_qualifiers(TextQualifier::SOFT_LINE_BREAK)
                || text.has_qualifiers(TextQualifier::HARD_LINE_BREAK)
            {
                out.push(' ');
            }
        }
        KindData::CodeSpan(code) => out.push_str(&code.str(source)),
        KindData::RawHtml(html) => out.push_str(&html.str(source)),
        _ => {
            for child in node.children(arena) {
                collect_plain_text(arena, child, source, out);
            }
        }
    }
}

fn value_source_stop(value: &mordant::text::Value) -> Option<usize> {
    match value {
        mordant::text::Value::Index(index) => Some(index.stop()),
        _ => None,
    }
}

fn multiline_value_source_stop(value: &mordant::text::MultilineValue) -> Option<usize> {
    match value {
        mordant::text::MultilineValue::Indices(indices) => {
            indices.iter().map(|index| index.stop()).max()
        }
        _ => None,
    }
}

fn convert_alignment(alignment: ast::TableCellAlignment) -> ColumnumnAlign {
    match alignment {
        ast::TableCellAlignment::Left => ColumnumnAlign::Left,
        ast::TableCellAlignment::Center => ColumnumnAlign::Center,
        ast::TableCellAlignment::Right => ColumnumnAlign::Right,
        _ => ColumnumnAlign::None,
    }
}

struct InlineTextPiece {
    text: String,
    segments: Vec<SourceSegment>,
    marks: TextMark,
    soft_break: Option<Range<usize>>,
    soft_break_ranges: Vec<Range<usize>>,
}

enum InlinePiece {
    Text(InlineTextPiece),
    Break { source_range: Range<usize> },
    Image(ImageNode),
    Custom {
        node: crate::text::markdown_ext::MarkdownNode,
        marks: TextMark,
    },
}

impl<'a> Converter<'a> {
    fn convert_children(&mut self, children: &[NodeRef]) -> Vec<BlockNode> {
        let mut blocks = Vec::new();
        for (ix, &child) in children.iter().enumerate() {
            let next_start = children[ix + 1..]
                .iter()
                .find_map(|&node| self.block_content_start_local(node));
            if let Some(block) = self.convert_block(child, next_start) {
                blocks.push(block);
            }
        }
        blocks
    }

    /// The first source byte belonging to a block's visible content.
    ///
    /// A paragraph's node position survives its paragraph transformers, so a
    /// link reference definition extracted from the start of a paragraph
    /// leaves `pos()` on the definition line. The paragraph block's remaining
    /// source lines carry the real first content line instead.
    fn block_content_start_local(&self, node_ref: NodeRef) -> Option<usize> {
        let node = &self.arena[node_ref];
        if matches!(node.kind_data(), KindData::Paragraph(_))
            && let TypeData::Block(block) = node.type_data()
            && let Some(first) = block.source().first()
        {
            return Some(first.start());
        }
        node.pos().or_else(|| {
            node.children(self.arena)
                .find_map(|child| self.block_content_start_local(child))
        })
    }

    fn convert_block(&mut self, node_ref: NodeRef, next_start: Option<usize>) -> Option<BlockNode> {
        let arena = self.arena;
        let source = self.source;
        let node = &arena[node_ref];
        let kind = node.kind_data();
        if matches!(kind, KindData::Extension(extension) if extension.as_any().is::<footnote::FootnoteDefinition>())
        {
            return None;
        }
        if node.pos().is_none() {
            if let KindData::HtmlBlock(html) = kind {
                let text: String = html.value().iter(source).collect();
                if text.starts_with("<!--") {
                    // Synthetic metadata error comments inserted by the meta
                    // transformer have no source range; the source itself is
                    // rendered as the frontmatter fallback.
                    return None;
                }
            }
        }

        let raw_start = self.block_content_start_local(node_ref).unwrap_or(0);
        let start = self.line_start(raw_start);

        match kind {
            KindData::Paragraph(paragraph_node) => {
                let children = self.children(node_ref);
                if let Some(block) = self.standalone_display_math(node_ref, &children) {
                    let _ = paragraph_node;
                    return Some(block);
                }
                let mut paragraph = self.convert_inline_children(&children);
                let end = self.paragraph_end_local(node_ref, &children, start);
                paragraph.span = Some(self.abs_span(start..end));
                Some(BlockNode::Paragraph(paragraph))
            }
            KindData::Heading(heading) => {
                let children = self.children(node_ref);
                let paragraph = self.convert_inline_children(&children);
                let end = match heading.heading_kind() {
                    HeadingKind::Setext => {
                        let last_content_line = match self.arena[node_ref].type_data() {
                            TypeData::Block(block) => {
                                block.source().last().map(|seg| self.line_at(seg.start()).index)
                            }
                            _ => None,
                        };
                        last_content_line
                            .and_then(|ix| self.line_index.lines.get(ix + 1))
                            .map(|line| line.content_end)
                            .unwrap_or_else(|| {
                                self.paragraph_end_local(node_ref, &children, start)
                            })
                    }
                    _ => self.line_content_end(raw_start),
                };
                let span = self.abs_span(start..end);
                Some(BlockNode::Heading {
                    level: heading.level(),
                    children: paragraph,
                    span: Some(span),
                })
            }
            KindData::ThematicBreak(_) => {
                let end = self.line_content_end(raw_start);
                Some(BlockNode::HorizontalRule {
                    span: Some(self.abs_span(start..end)),
                })
            }
            KindData::CodeBlock(code_block) => {
                let (span_range, fence_closed) =
                    self.code_block_range(node_ref, raw_start, code_block);
                let span = self.abs_span(span_range.clone());
                let info = code_block.info_str(source).unwrap_or("");
                let lang = code_block.language_str(source).unwrap_or("");
                let lang = lang.trim();
                let lang_opt = (!lang.is_empty())
                    .then(|| SharedString::from(lang.to_string()));
                let meta = info
                    .trim()
                    .strip_prefix(lang)
                    .map(str::trim)
                    .filter(|rest| !rest.is_empty())
                    .map(|rest| SharedString::from(rest.to_string()));
                let mut code = String::new();
                for line in code_block.value().iter(source) {
                    code.push_str(line.as_ref());
                }
                let segments = self.code_segments(code_block.value());
                let code_block = CodeBlock::new(code.into(), lang_opt, Some(span))
                    .with_meta(meta)
                    .with_fence_closed(fence_closed)
                    .source_segments(segments);
                Some(BlockNode::CodeBlock(code_block))
            }
            KindData::Blockquote(_) => {
                let children = self.children(node_ref);
                let blocks = self.convert_children(&children);
                let end = self.blocks_end_local(&blocks, start);
                Some(BlockNode::Blockquote {
                    children: blocks,
                    span: Some(self.abs_span(start..end)),
                })
            }
            KindData::List(list) => {
                let children = self.children(node_ref);
                let outer_loose = self.loose_list;
                self.loose_list = !list.is_tight();
                let blocks = self.convert_children(&children);
                self.loose_list = outer_loose;
                let end = self.blocks_end_local(&blocks, start);
                let ordered = list.is_ordered();
                Some(BlockNode::List {
                    children: blocks,
                    ordered,
                    start: ordered.then_some(list.start()),
                    span: Some(self.abs_span(start..end)),
                })
            }
            KindData::ListItem(item) => {
                let children = self.children(node_ref);
                let blocks = self.convert_children(&children);
                let end = self.blocks_end_local(&blocks, start);
                let task_marker = if item.is_task() {
                    self.task_marker_range(start, end)
                        .map(|range| self.abs_span(range))
                } else {
                    None
                };
                let checked = match item.task() {
                    Some(Task::Active) => Some(false),
                    Some(Task::Completed) => Some(true),
                    _ => None,
                };
                let spread = self.loose_list;
                Some(BlockNode::ListItem {
                    children: blocks,
                    spread,
                    checked,
                    task_marker,
                    span: Some(self.abs_span(start..end)),
                })
            }
            KindData::HtmlBlock(html) => {
                let end = self.html_block_end(raw_start, html.value());
                let range = start..end;
                let span = self.abs_span(range.clone());
                let literal = source[range.clone()].to_string();
                if self.options.raw_html {
                    let node = MarkdownNodeBuilder::new(
                        HTML_BLOCK_EXTENSION_KIND,
                        RawHtmlExtensionData {
                            source: literal.clone(),
                        },
                    )
                    .text(literal.clone())
                    .markdown(literal)
                    .accessibility_label("Raw HTML")
                    .span(span)
                    .build();
                    Some(BlockNode::Custom {
                        node,
                        state: Default::default(),
                    })
                } else {
                    let mut paragraph = self.literal_paragraph(trim_trailing_line_ending(source, range));
                    paragraph.span = Some(span);
                    Some(BlockNode::Paragraph(paragraph))
                }
            }
            KindData::LinkReferenceDefinition(definition) => {
                let end = self.definition_block_end(node_ref, start, next_start);
                let identifier = definition.label_str(source).to_string();
                let url = definition.destination_str(source).to_string();
                let title = definition
                    .title_str(source)
                    .map(|title| SharedString::from(title.to_string()));
                self.link_refs
                    .entry(SharedString::from(identifier.clone()))
                    .or_insert_with(|| LinkMark {
                        url: SharedString::from(url.clone()),
                        identifier: Some(SharedString::from(identifier.clone())),
                        title: title.clone(),
                    });
                Some(BlockNode::Definition {
                    identifier: identifier.into(),
                    url: url.into(),
                    title,
                    span: Some(self.abs_span(start..end)),
                })
            }
            KindData::Table(_) => Some(self.convert_table(node_ref, start)),
            KindData::Extension(extension) => {
                if extension.as_any().is::<footnote::FootnoteDefinition>() {
                    return None;
                }
                if let Some(math_data) = extension.as_any().downcast_ref::<math::MathData>() {
                    let range = self.math_range(raw_start, math_data.display());
                    let span = self.abs_span(start.max(range.start)..range.end.max(start));
                    let fallback = source[range.clone()].to_string();
                    let node = MarkdownNodeBuilder::new(
                        if math_data.display() {
                            MATH_BLOCK_EXTENSION_KIND
                        } else {
                            MATH_INLINE_EXTENSION_KIND
                        },
                        MathExtensionData::new(math_data.latex().to_string(), math_data.display()),
                    )
                    .text(fallback.clone())
                    .markdown(fallback)
                    .accessibility_label(math_data.latex().to_string())
                    .span(span)
                    .build();
                    return Some(BlockNode::Custom {
                        node,
                        state: Default::default(),
                    });
                }
                let kind_name = extension.kind_name().to_string();
                let end = self.line_content_end(raw_start).max(start);
                let range = start..end;
                let literal = source[range.clone()].to_string();
                let node = MarkdownNodeBuilder::new(
                    &kind_name,
                    OpaqueExtensionData {
                        kind: kind_name.clone(),
                        source: literal.clone(),
                    },
                )
                .text(literal.clone())
                .markdown(literal)
                .span(self.abs_span(range))
                .build();
                Some(BlockNode::Custom {
                    node,
                    state: Default::default(),
                })
            }
            KindData::Document(_) => {
                let children = self.children(node_ref);
                let blocks = self.convert_children(&children);
                Some(BlockNode::Root {
                    children: blocks,
                    align: None,
                    indent: false,
                    span: None,
                })
            }
            _ => {
                // Unsupported or synthetic block: keep its source readable.
                let end = self.line_content_end(raw_start).max(start);
                let range = start..end;
                if range.is_empty() {
                    return Some(BlockNode::Unknown);
                }
                let span = self.abs_span(range.clone());
                let mut paragraph = self.literal_paragraph(trim_trailing_line_ending(source, range));
                paragraph.span = Some(span);
                Some(BlockNode::Paragraph(paragraph))
            }
        }
    }

    fn standalone_display_math(
        &mut self,
        node_ref: NodeRef,
        children: &[NodeRef],
    ) -> Option<BlockNode> {
        let mut math_ref = None;
        for &child in children {
            let arena = self.arena;
            let node = &arena[child];
            match node.kind_data() {
                KindData::Text(text) => {
                    if !decode_text(text.str(self.source)).trim().is_empty() {
                        return None;
                    }
                }
                KindData::Extension(extension) => {
                    let Some(math_data) = extension.as_any().downcast_ref::<math::MathData>() else {
                        return None;
                    };
                    if !math_data.display() || math_ref.is_some() {
                        return None;
                    }
                    math_ref = Some((node_ref, math_data));
                }
                _ => return None,
            }
        }
        let (_, math_data) = math_ref?;
        let tex = math_data.latex().to_string();
        let raw_start = self.local_node_pos(node_ref).unwrap_or(0);
        let start = self.line_start(raw_start);
        let math = self.math_range(raw_start, true);
        let end = math.end.max(self.line_content_end(raw_start)).min(self.source.len());
        let range = start..end;
        let fallback = self.source[range.clone()].to_string();
        let node = MarkdownNodeBuilder::new(
            MATH_BLOCK_EXTENSION_KIND,
            MathExtensionData::new(tex.clone(), true),
        )
        .text(fallback.clone())
        .markdown(fallback)
        .accessibility_label(tex)
        .span(self.abs_span(range))
        .build();
        Some(BlockNode::Custom {
            node,
            state: Default::default(),
        })
    }

    fn convert_table(&mut self, node_ref: NodeRef, start: usize) -> BlockNode {
        let mut rows: Vec<Vec<Paragraph>> = Vec::new();
        let mut aligns: Vec<ColumnumnAlign> = Vec::new();
        let mut last_row_start = self.local_node_pos(node_ref).unwrap_or(start);
        let mut has_body = false;
        let table_children = self.children(node_ref);
        for child in table_children {
            let kind_name = self.arena[child].kind_data().kind_name();
            if kind_name == "TableRow" {
                self.push_table_row(child, &mut rows, &mut aligns, &mut last_row_start);
            } else if kind_name == "TableHeader" || kind_name == "TableBody" {
                if kind_name == "TableBody" {
                    has_body = true;
                }
                for row in self.children(child) {
                    self.push_table_row(row, &mut rows, &mut aligns, &mut last_row_start);
                }
            }
        }
        if aligns.is_empty() {
            aligns = rows
                .first()
                .map(|row| vec![ColumnumnAlign::None; row.len()])
                .unwrap_or_default();
        }
        let columns = aligns.len();
        for row in &mut rows {
            row.truncate(columns);
        }
        let end = if has_body {
            self.line_content_end(last_row_start).max(start)
        } else {
            // A GFM table with only a header row still has its delimiter row
            // in the source, immediately after the header line.
            let header_line = self.line_at(last_row_start);
            self.line_index
                .lines
                .get(header_line.index + 1)
                .map(|line| line.content_end)
                .unwrap_or_else(|| self.line_content_end(last_row_start))
                .max(start)
        };
        let span = self.abs_span(start..end);
        let mut table = Table::new(rows, aligns);
        table.span = Some(span);
        BlockNode::Table(table)
    }

    fn push_table_row(
        &mut self,
        row_ref: NodeRef,
        rows: &mut Vec<Vec<Paragraph>>,
        aligns: &mut Vec<ColumnumnAlign>,
        last_row_start: &mut usize,
    ) {
        if let Some(pos) = self.local_node_pos(row_ref) {
            *last_row_start = pos;
        }
        let mut cells = Vec::new();
        let mut cell_aligns = Vec::new();
        for cell_ref in self.children(row_ref) {
            let cell_children = self.children(cell_ref);
            let mut paragraph = self.convert_inline_children(&cell_children);
            if let Some((cell_start, cell_end)) = self.block_source_range(cell_ref) {
                paragraph.span = Some(self.abs_span(cell_start..cell_end));
            }
            if let KindData::TableCell(cell) = self.arena[cell_ref].kind_data() {
                cell_aligns.push(convert_alignment(cell.alignment()));
            }
            cells.push(paragraph);
        }
        if aligns.is_empty() && !cell_aligns.is_empty() {
            *aligns = cell_aligns;
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
    }

    fn block_source_range(&self, node_ref: NodeRef) -> Option<(usize, usize)> {
        if let TypeData::Block(block) = self.arena[node_ref].type_data()
            && let Some(first) = block.source().first()
            && let Some(last) = block.source().last()
        {
            // The block's source lines are the trimmed cell content; the node
            // position points at the preceding pipe delimiter.
            let start = first.start();
            let end = last.stop();
            return Some((start, end.max(start)));
        }
        // Implicit cells created to pad a sparse table row have no source.
        self.local_node_pos(node_ref).map(|pos| (pos, pos))
    }

    fn blocks_end_local(&self, blocks: &[BlockNode], start: usize) -> usize {
        let mut end = start;
        for block in blocks {
            if let Some(span) = block.span() {
                end = end.max(span.end.saturating_sub(self.offset));
            }
        }
        if end <= start {
            self.line_content_end(start)
        } else {
            end.max(self.line_end(end.saturating_sub(1)).min(self.source.len()))
        }
    }

    fn paragraph_end_local(
        &self,
        node_ref: NodeRef,
        children: &[NodeRef],
        start: usize,
    ) -> usize {
        let mut end = start;
        for &child in children {
            let range = self.inline_range_local(child);
            end = end.max(range.end);
        }
        if let TypeData::Block(block) = self.arena[node_ref].type_data() {
            if let Some(last) = block.source().last() {
                end = end.max(last.stop());
            }
        }
        if end <= start {
            self.line_content_end(start)
        } else {
            let probe = end.saturating_sub(1).max(start);
            end.max(self.line_content_end(probe))
        }
        .min(self.source.len())
    }

    fn task_marker_range(&self, start: usize, end: usize) -> Option<Range<usize>> {
        let first_line_end = self.line_content_end(start).min(end).min(self.source.len());
        let bytes = self.source.as_bytes();
        let mut i = start;
        while i + 2 < first_line_end {
            if bytes[i] == b'['
                && bytes[i + 2] == b']'
                && matches!(bytes[i + 1], b' ' | b'x' | b'X')
            {
                return Some(i..i + 3);
            }
            i += 1;
        }
        None
    }

    fn definition_block_end(
        &self,
        node_ref: NodeRef,
        start: usize,
        next_start: Option<usize>,
    ) -> usize {
        // Derive the definition's span from the AST's own label, destination
        // and title indices. Greedily consuming following nonblank lines would
        // absorb a following paragraph, title line, or sibling list item.
        if let KindData::LinkReferenceDefinition(definition) = self.arena[node_ref].kind_data()
            && let Some(last_stop) = [
                multiline_value_source_stop(definition.label()),
                value_source_stop(definition.destination()),
                definition
                    .title()
                    .and_then(multiline_value_source_stop),
            ]
            .into_iter()
            .flatten()
            .max()
        {
            let probe = last_stop.saturating_sub(1).max(start);
            return self.line_content_end(probe).max(start).min(self.source.len());
        }
        let limit = next_start
            .map(|next| self.line_start(next).max(start))
            .unwrap_or(self.source.len());
        let mut end = self.line_content_end(start);
        let mut ix = self.line_at(start).index + 1;
        while ix < self.line_index.lines.len() {
            let line = self.line_index.lines[ix];
            if line.start >= limit {
                break;
            }
            let text = &self.source[line.start..line.content_end];
            if text.trim().is_empty() {
                break;
            }
            end = line.content_end;
            ix += 1;
        }
        end
    }

    fn html_block_end(&self, raw_start: usize, lines: &Lines) -> usize {
        let start = self.line_start(raw_start);
        let end = match lines {
            Lines::Segments(segments) => segments
                .last()
                .map(|line| line.stop())
                .unwrap_or(raw_start),
            Lines::String(text) => raw_start + text.len(),
            _ => raw_start,
        };
        end.max(self.line_content_end(start))
            .min(self.source.len())
    }

    fn code_block_range(
        &self,
        node_ref: NodeRef,
        raw_start: usize,
        code_block: &ast::CodeBlock,
    ) -> (Range<usize>, Option<bool>) {
        let start = self.line_start(raw_start);
        match code_block.code_block_kind() {
            CodeBlockKind::Indented => {
                let end = match code_block.value() {
                    Lines::Segments(segments) => segments.last().map(|line| line.stop()),
                    Lines::String(text) => Some(raw_start + text.len()),
                    _ => None,
                }
                .unwrap_or_else(|| self.line_content_end(raw_start));
                let end = end
                    .max(self.line_content_end(raw_start))
                    .min(self.source.len());
                (start..end, None)
            }
            _ => {
                let opening_line = self.line_at(raw_start);
                let fence_char = self.source[raw_start..]
                    .bytes()
                    .next()
                    .filter(|byte| matches!(byte, b'`' | b'~'));
                let Some(fence_char) = fence_char else {
                    return (start..self.line_content_end(raw_start), None);
                };
                let run_len = self.source[raw_start..]
                    .bytes()
                    .take_while(|&byte| byte == fence_char)
                    .count();
                let last_value_line = match code_block.value() {
                    Lines::Segments(segments) => {
                        segments.last().map(|line| self.line_at(line.start()).index)
                    }
                    _ => None,
                }
                .filter(|&ix| ix > opening_line.index);
                let candidate_ix = last_value_line
                    .map(|ix| ix + 1)
                    .unwrap_or(opening_line.index + 1);
                if let Some(close_line) = self.line_index.lines.get(candidate_ix).copied()
                    && close_line.start < self.source.len()
                    && self.line_is_closing_fence(node_ref, close_line, fence_char, run_len)
                {
                    return (start..close_line.content_end, Some(true));
                }
                let end = last_value_line
                    .and_then(|ix| self.line_index.lines.get(ix))
                    .map(|line| line.end.max(line.content_end))
                    .unwrap_or(opening_line.content_end)
                    .max(opening_line.content_end)
                    .min(self.source.len());
                (start..end, Some(false))
            }
        }
    }

    fn ancestor_containers(&self, node_ref: NodeRef) -> Vec<NodeRef> {
        let mut chain = Vec::new();
        let mut current = self.arena[node_ref].parent();
        while let Some(parent) = current {
            if matches!(self.arena[parent].kind_data(), KindData::Document(_)) {
                break;
            }
            chain.push(parent);
            current = self.arena[parent].parent();
        }
        chain.reverse();
        chain
    }

    /// Strip the container prefixes (`>` markers and list item indentation)
    /// that enclose `node_ref` from the start of a physical line.
    fn strip_ancestor_prefixes(
        &self,
        node_ref: NodeRef,
        bytes: &[u8],
        mut cursor: LineCursor,
    ) -> Option<LineCursor> {
        for ancestor in self.ancestor_containers(node_ref) {
            match self.arena[ancestor].kind_data() {
                KindData::Blockquote(_) => {
                    cursor = strip_blockquote_prefix(bytes, cursor)?;
                }
                KindData::ListItem(_) => {
                    let offset = self.list_item_offset(ancestor)?;
                    cursor = consume_indent_columns(bytes, cursor, offset)?;
                }
                _ => {}
            }
        }
        Some(cursor)
    }

    /// The continuation indentation width of a list item, computed from its
    /// marker line the same way the parser computes it.
    ///
    /// Results are memoized by the item's unique source position: an inner
    /// item's computation asks for each outer item's offset, and without the
    /// cache each query would recompute the entire ancestor chain (exponential
    /// in list nesting depth).
    fn list_item_offset(&self, item_ref: NodeRef) -> Option<usize> {
        #[cfg(test)]
        LIST_ITEM_OFFSET_CALLS.with(|calls| calls.set(calls.get() + 1));
        let item_pos = self.local_node_pos(item_ref)?;
        if let Some(cached) = self.list_item_offsets.borrow().get(&item_pos) {
            return *cached;
        }
        let offset = self.compute_list_item_offset(item_ref, item_pos);
        self.list_item_offsets.borrow_mut().insert(item_pos, offset);
        offset
    }

    fn compute_list_item_offset(&self, item_ref: NodeRef, item_pos: usize) -> Option<usize> {
        let line = self.line_at(item_pos);
        if item_pos < line.start || item_pos >= line.content_end {
            return None;
        }
        let bytes = &self.source.as_bytes()[line.start..line.content_end];
        let cursor = self.strip_ancestor_prefixes(item_ref, bytes, LineCursor::new())?;
        let marker_index = item_pos - line.start;
        if marker_index < cursor.byte {
            return None;
        }
        let outer_column = cursor.col;
        let mut marker_cursor = cursor;
        while marker_cursor.byte < marker_index {
            if marker_cursor.pad > 0 {
                marker_cursor.pad -= 1;
                marker_cursor.col += 1;
                continue;
            }
            match bytes.get(marker_cursor.byte).copied() {
                Some(b' ') => {
                    marker_cursor.byte += 1;
                    marker_cursor.col += 1;
                }
                Some(b'\t') => {
                    marker_cursor.byte += 1;
                    marker_cursor.col += tab_width(marker_cursor.col);
                }
                _ => return None,
            }
        }
        let marker_column = marker_cursor.col + marker_cursor.pad;
        let leading_width = marker_column.saturating_sub(outer_column);
        let marker = *bytes.get(marker_index)?;
        let marker_len = match marker {
            b'-' | b'+' | b'*' => 1,
            b'0'..=b'9' => {
                let mut digits = 0;
                while digits < 9
                    && bytes
                        .get(marker_index + digits)
                        .is_some_and(|byte| byte.is_ascii_digit())
                {
                    digits += 1;
                }
                if matches!(bytes.get(marker_index + digits), Some(b'.' | b')')) {
                    digits + 1
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        let after_marker = marker_index + marker_len;
        let mut column = marker_column + marker_len;
        let mut following_width = 0;
        let mut i = after_marker;
        while let Some(&byte) = bytes.get(i) {
            match byte {
                b' ' => {
                    following_width += 1;
                    column += 1;
                    i += 1;
                }
                b'\t' => {
                    let width = tab_width(column);
                    following_width += width;
                    column += width;
                    i += 1;
                }
                _ => break,
            }
        }
        let content_is_blank = i >= bytes.len();
        let item_offset = if content_is_blank || following_width == 0 || following_width > 4 {
            1
        } else {
            following_width
        };
        Some(leading_width + marker_len + item_offset)
    }

    fn line_is_closing_fence(
        &self,
        node_ref: NodeRef,
        line: Line,
        fence_char: u8,
        run_len: usize,
    ) -> bool {
        let bytes = &self.source.as_bytes()[line.start..line.content_end];
        let Some(cursor) = self.strip_ancestor_prefixes(node_ref, bytes, LineCursor::new()) else {
            return false;
        };
        let (indent_width, cursor) = cursor_indent_width(bytes, cursor, None);
        if indent_width >= 4 {
            return false;
        }
        if bytes.get(cursor.byte) != Some(&fence_char) {
            return false;
        }
        let mut run = 0;
        while bytes.get(cursor.byte + run) == Some(&fence_char) {
            run += 1;
        }
        if run < run_len {
            return false;
        }
        bytes[cursor.byte + run..]
            .iter()
            .all(|&byte| matches!(byte, b' ' | b'\t'))
    }

    fn code_segments(&self, lines: &Lines) -> Vec<SourceSegment> {
        let Lines::Segments(segments) = lines else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut rendered_offset = 0;
        for segment in segments {
            let rendered_line = segment.str(self.source);
            let len = rendered_line.len();
            let local_start = segment.start();
            let local_stop = segment.stop().min(self.source.len());
            let pad = segment.padding().min(len);
            if pad > 0 {
                // `Segment::padding` renders spaces produced when a tab is
                // partially consumed by container indentation and the code
                // block's own four-column indent. Map those virtual columns
                // back to the source prefix and indentation bytes on the line.
                let line_start = self.line_start(local_start).min(local_start);
                if line_start < local_start {
                    push_source_segment(
                        &mut out,
                        SourceSegment {
                            rendered: rendered_offset..rendered_offset + pad,
                            source: self.offset + line_start..self.offset + local_start,
                            linear: false,
                        },
                    );
                } else if len > 0 && local_start < local_stop {
                    push_source_segment(
                        &mut out,
                        SourceSegment {
                            rendered: rendered_offset..rendered_offset + len,
                            source: self.offset + local_start..self.offset + local_stop,
                            linear: false,
                        },
                    );
                    rendered_offset += len;
                    continue;
                }
            }
            if local_start <= local_stop && len >= pad {
                let raw = &self.source[local_start..local_stop];
                let suffix = &rendered_line[pad..];
                if !suffix.is_empty() {
                    if suffix.as_bytes() == raw.as_bytes() {
                        push_source_segment(
                            &mut out,
                            SourceSegment {
                                rendered: rendered_offset + pad..rendered_offset + len,
                                source: self.offset + local_start..self.offset + local_stop,
                                linear: true,
                            },
                        );
                    } else if local_stop > local_start {
                        // `Segment::str` may append a synthetic newline that
                        // is not in the source slice; map the whole rendered
                        // suffix to the line's source range.
                        push_source_segment(
                            &mut out,
                            SourceSegment {
                                rendered: rendered_offset + pad..rendered_offset + len,
                                source: self.offset + local_start..self.offset + local_stop,
                                linear: false,
                            },
                        );
                    } else if let Some(replacement) =
                        self.source[local_start..].find('\n').map(|rel| {
                            self.offset + local_start + rel..self.offset + local_start + rel + 1
                        })
                    {
                        push_source_segment(
                            &mut out,
                            SourceSegment {
                                rendered: rendered_offset + pad..rendered_offset + len,
                                source: replacement,
                                linear: false,
                            },
                        );
                    }
                }
            }
            rendered_offset += len;
        }
        out
    }

    fn literal_paragraph(&self, range: Range<usize>) -> Paragraph {
        let mut paragraph = Paragraph::default();
        let end = range.end.min(self.source.len());
        let mut pos = range.start.min(end);
        while pos < end {
            let line = self.line_at(pos);
            let content_end = line.content_end.min(end);
            if content_end > pos {
                let text = &self.source[pos..content_end];
                let node = InlineNode::new(text.to_string()).source_segments(vec![
                    SourceSegment {
                        rendered: 0..text.len(),
                        source: self.offset + pos..self.offset + content_end,
                        linear: true,
                    },
                ]);
                paragraph.push(node);
            }
            let break_end = line.end.min(end);
            if break_end > content_end {
                let node = InlineNode::new("\n").source_segments(vec![SourceSegment {
                    rendered: 0..1,
                    source: self.offset + content_end..self.offset + break_end,
                    linear: false,
                }]);
                paragraph.push(node);
            }
            if break_end <= pos {
                break;
            }
            pos = break_end;
        }
        paragraph
    }

    fn line_break_range(&self, from: usize) -> Option<(Range<usize>, usize)> {
        let bytes = self.source.as_bytes();
        let len = bytes.len();
        let mut i = from.min(len);
        if i < len && bytes[i] == b'\\' {
            i += 1;
        } else {
            while i < len && matches!(bytes[i], b' ' | b'\t') {
                i += 1;
            }
        }
        let mut end = i;
        if self.source[end..].starts_with("\r\n") {
            end += 2;
        } else if matches!(bytes.get(end), Some(b'\n' | b'\r')) {
            end += 1;
        }
        if end > from {
            Some((from..end, end))
        } else {
            None
        }
    }

    fn auto_link_range(&self, link: &ast::Link) -> Option<Range<usize>> {
        let ast::LinkKind::Auto(auto) = link.link_kind() else {
            return None;
        };
        match auto.text() {
            mordant::text::Value::Index(index) => Some(index.start()..index.stop()),
            _ => None,
        }
    }

    fn inline_range_local(&self, node_ref: NodeRef) -> Range<usize> {
        let arena = self.arena;
        let source = self.source;
        let node = &arena[node_ref];
        let kind = node.kind_data();
        let child_refs: Vec<NodeRef> = node.children(arena).collect();
        let children_end = || {
            child_refs
                .iter()
                .map(|&child| self.inline_range_local(child).end)
                .max()
        };
        let pos = node.pos();
        let mut start = pos
            .or_else(|| match kind {
                KindData::Text(text) => text.index().map(|index| index.start()),
                _ => child_refs
                    .first()
                    .map(|&child| self.inline_range_local(child).start),
            })
            .unwrap_or(0);
        if let KindData::Link(link) = kind
            && let Some(range) = self.auto_link_range(link)
        {
            start = range.start;
        }
        let mut end = match kind {
            KindData::Text(text) => {
                let mut end = text
                    .index()
                    .map(|index| index.stop())
                    .unwrap_or(start + text.str(source).len());
                if (text.has_qualifiers(TextQualifier::SOFT_LINE_BREAK)
                    || text.has_qualifiers(TextQualifier::HARD_LINE_BREAK))
                    && let Some((_, break_end)) = self.line_break_range(end)
                {
                    end = break_end;
                }
                end
            }
            KindData::CodeSpan(_) => self.code_span_end(start),
            KindData::Emphasis(_) => {
                self.container_end(child_refs.as_slice(), start, 1, children_end())
            }
            KindData::Strong(_) | KindData::Strikethrough(_) => {
                self.container_end(child_refs.as_slice(), start, 2, children_end())
            }
            KindData::Link(link) => self
                .auto_link_range(link)
                .map(|range| range.end)
                .or_else(|| self.link_span_end(start, false))
                .unwrap_or_else(|| children_end().unwrap_or(start)),
            KindData::Image(_) => self
                .link_span_end(start, true)
                .unwrap_or_else(|| self.line_content_end(start)),
            KindData::RawHtml(html) => self.raw_html_end(start, html.str(source).len()),
            KindData::Extension(extension) => {
                if extension.as_any().is::<footnote::FootnoteReference>() {
                    self.footnote_ref_end(start)
                } else if let Some(math_data) = extension.as_any().downcast_ref::<math::MathData>() {
                    self.math_range(start, math_data.display()).end
                } else {
                    children_end().unwrap_or_else(|| self.line_content_end(start))
                }
            }
            _ => children_end().unwrap_or_else(|| self.line_content_end(start)),
        };
        end = end.max(start).min(source.len());
        let mut start = start.min(end);
        while start > 0 && !source.is_char_boundary(start) {
            start -= 1;
        }
        while end > start && !source.is_char_boundary(end) {
            end -= 1;
        }
        start..end
    }

    fn container_end(
        &self,
        _children: &[NodeRef],
        start: usize,
        width: usize,
        children_end: Option<usize>,
    ) -> usize {
        let mut end = children_end.unwrap_or(start + width);
        if let Some(ch) = self.source[start..].chars().next()
            && matches!(ch, '*' | '_' | '~')
        {
            let mut cursor = end.min(self.source.len());
            while cursor < self.source.len() {
                match self.source[cursor..].chars().next() {
                    Some(next) if next == ch => cursor += next.len_utf8(),
                    _ => break,
                }
            }
            if cursor > end {
                end = cursor;
            } else {
                end = (end + width).min(self.source.len());
            }
        } else {
            end = (end + width).min(self.source.len());
        }
        end
    }

    fn code_span_end(&self, start: usize) -> usize {
        let bytes = self.source.as_bytes();
        let Some(&b'`') = bytes.get(start) else {
            return self.line_content_end(start);
        };
        let mut open_run = 0;
        while bytes.get(start + open_run) == Some(&b'`') {
            open_run += 1;
        }
        let mut i = start + open_run;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                let mut run = 0;
                while bytes.get(i + run) == Some(&b'`') {
                    run += 1;
                }
                if run == open_run {
                    return i + run;
                }
                i += run;
            } else {
                i += 1;
            }
        }
        self.line_content_end(start)
    }

    fn link_span_end(&self, start: usize, is_image: bool) -> Option<usize> {
        let bytes = self.source.as_bytes();
        let mut p = start;
        if bytes.get(p) == Some(&b'<') {
            let close = self.source[p + 1..].find('>')?;
            return Some(p + 1 + close + 1);
        }
        if is_image && bytes.get(p) == Some(&b'!') {
            p += 1;
        }
        if bytes.get(p) != Some(&b'[') {
            return None;
        }
        let mut i = p + 1;
        let mut depth = 0usize;
        let mut close = None;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'[' => {
                    depth += 1;
                    i += 1;
                }
                b']' => {
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                    depth -= 1;
                    i += 1;
                }
                _ => i += 1,
            }
        }
        let close = close?;
        let mut end = close + 1;
        match bytes.get(end) {
            Some(b'(') => {
                let mut j = end + 1;
                let mut paren_depth = 1usize;
                let mut quote: Option<u8> = None;
                while j < bytes.len() {
                    let byte = bytes[j];
                    if byte == b'\\' && quote.is_some() {
                        j += 2;
                        continue;
                    }
                    if let Some(q) = quote {
                        if byte == q {
                            quote = None;
                        }
                        j += 1;
                        continue;
                    }
                    match byte {
                        b'"' | b'\'' => {
                            quote = Some(byte);
                            j += 1;
                        }
                        b'(' => {
                            paren_depth += 1;
                            j += 1;
                        }
                        b')' => {
                            paren_depth -= 1;
                            j += 1;
                            if paren_depth == 0 {
                                end = j;
                                break;
                            }
                        }
                        b'\n' | b'\r' => break,
                        _ => j += 1,
                    }
                }
            }
            Some(b'[') => {
                let mut j = end + 1;
                while j < bytes.len() {
                    match bytes[j] {
                        b'\\' => j += 2,
                        b']' => {
                            end = j + 1;
                            break;
                        }
                        b'\n' | b'\r' => break,
                        _ => j += 1,
                    }
                }
            }
            _ => {}
        }
        Some(end.min(self.source.len()))
    }

    fn raw_html_end(&self, start: usize, hint: usize) -> usize {
        let start = start.min(self.source.len());
        let source = &self.source[start..];
        let find = |pattern: &str, extra: usize| source.find(pattern).map(|ix| start + ix + extra);
        let end = if source.starts_with("<!--") {
            find("-->", 3)
        } else if source.starts_with("<?") {
            find("?>", 2)
        } else if source.starts_with("<![CDATA[") {
            find("]]>", 3)
        } else if source.starts_with("<!") {
            scan_tag_end(source).map(|len| start + len)
        } else {
            scan_tag_end(source).map(|len| start + len)
        };
        end.unwrap_or((start + hint).min(self.source.len()))
    }

    fn math_range(&self, start: usize, display: bool) -> Range<usize> {
        let bytes = self.source.as_bytes();
        let len = bytes.len();
        let start = start.min(len);
        if display {
            if self.source[start..].starts_with("$$") {
                let mut i = start + 2;
                while i + 1 < len {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'$' && bytes[i + 1] == b'$' {
                        return start..i + 2;
                    }
                    i += 1;
                }
                return start..self.line_content_end(start).max(start + 2).min(len);
            }
        } else if bytes.get(start) == Some(&b'$') {
            let mut i = start + 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'$' && !matches!(bytes.get(i.wrapping_sub(1)), Some(b' ' | b'\t')) {
                    return start..i + 1;
                }
                i += 1;
            }
        }
        start..self.line_content_end(start).max(start + 1).min(len)
    }

    fn footnote_ref_end(&self, start: usize) -> usize {
        let bytes = self.source.as_bytes();
        let mut p = start;
        if bytes.get(p) == Some(&b'!') {
            p += 1;
        }
        if bytes.get(p) == Some(&b'[') {
            p += 1;
        }
        if bytes.get(p) == Some(&b'^') {
            p += 1;
        }
        while p < bytes.len() {
            match bytes[p] {
                b'\\' => p += 2,
                b']' => return p + 1,
                b'\n' | b'\r' => break,
                _ => p += 1,
            }
        }
        self.line_content_end(start)
    }
}

/// Returns the byte length of an HTML tag/declaration starting at `source[0]`,
/// through its closing `>`, skipping `>` inside quoted attribute values.
fn scan_tag_end(source: &str) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut quote = None;
    for (ix, &byte) in bytes.iter().enumerate().skip(1) {
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'>' => return Some(ix + 1),
            _ => {}
        }
    }
    None
}

fn trim_trailing_line_ending(source: &str, range: Range<usize>) -> Range<usize> {
    let mut end = range.end.min(source.len());
    while end > range.start {
        match source.as_bytes()[end - 1] {
            b'\n' | b'\r' => end -= 1,
            _ => break,
        }
    }
    range.start..end
}

/// A cursor over one physical line's content, tracking both the byte index
/// and the visual column used by tab-aware Markdown container rules.
#[derive(Clone, Copy)]
struct LineCursor {
    byte: usize,
    col: usize,
    /// Virtual spaces left over from consuming part of a tab.
    pad: usize,
}

impl LineCursor {
    fn new() -> Self {
        Self {
            byte: 0,
            col: 0,
            pad: 0,
        }
    }
}

/// Consume leading whitespace and return its width; when `limit` is set,
/// stop once the width reaches it (matching the parser's `indent_width_n`).
fn cursor_indent_width(
    bytes: &[u8],
    mut cursor: LineCursor,
    limit: Option<usize>,
) -> (usize, LineCursor) {
    let mut width = 0;
    loop {
        if limit.is_some_and(|limit| width >= limit) {
            break;
        }
        if cursor.pad > 0 {
            cursor.pad -= 1;
            cursor.col += 1;
            width += 1;
            continue;
        }
        match bytes.get(cursor.byte).copied() {
            Some(b' ') => {
                cursor.byte += 1;
                cursor.col += 1;
                width += 1;
            }
            Some(b'\t') => {
                let tab = tab_width(cursor.col);
                cursor.byte += 1;
                cursor.col += tab;
                width += tab;
            }
            _ => break,
        }
    }
    (width, cursor)
}

fn strip_blockquote_prefix(bytes: &[u8], cursor: LineCursor) -> Option<LineCursor> {
    let (width, mut cursor) = cursor_indent_width(bytes, cursor, Some(4));
    if width > 3 || bytes.get(cursor.byte) != Some(&b'>') {
        return None;
    }
    cursor.byte += 1;
    cursor.col += 1;
    match bytes.get(cursor.byte).copied() {
        Some(b' ') => {
            cursor.byte += 1;
            cursor.col += 1;
        }
        Some(b'\t') => {
            let tab = tab_width(cursor.col);
            cursor.byte += 1;
            cursor.col += 1;
            cursor.pad = tab.saturating_sub(1);
        }
        _ => {}
    }
    Some(cursor)
}

/// Consume exactly `target` columns of indentation. A tab that overshoots
/// leaves virtual padding for the inner block, like the parser's
/// `indent_position_padding`.
fn consume_indent_columns(
    bytes: &[u8],
    mut cursor: LineCursor,
    target: usize,
) -> Option<LineCursor> {
    let mut width = 0;
    while width < target {
        if cursor.pad > 0 {
            let take = (target - width).min(cursor.pad);
            cursor.pad -= take;
            cursor.col += take;
            width += take;
            continue;
        }
        match bytes.get(cursor.byte).copied() {
            Some(b' ') => {
                cursor.byte += 1;
                cursor.col += 1;
                width += 1;
            }
            Some(b'\t') => {
                let tab = tab_width(cursor.col);
                cursor.byte += 1;
                if width + tab <= target {
                    cursor.col += tab;
                    width += tab;
                } else {
                    let consumed = target - width;
                    cursor.col += consumed;
                    cursor.pad = tab - consumed;
                    width = target;
                }
            }
            _ => return None,
        }
    }
    Some(cursor)
}

impl<'a> Converter<'a> {
    fn convert_inline_children(&mut self, children: &[NodeRef]) -> Paragraph {
        let mut pieces = Vec::new();
        for &child in children {
            self.collect_inline(child, &TextMark::default(), &mut pieces);
        }
        self.pieces_to_paragraph(pieces)
    }

    fn pieces_to_paragraph(&mut self, mut pieces: Vec<InlinePiece>) -> Paragraph {
        self.fix_soft_breaks(&mut pieces);
        let mut paragraph = Paragraph::default();
        for piece in pieces {
            match piece {
                InlinePiece::Text(text) => {
                    if text.text.is_empty() && text.soft_break_ranges.is_empty() {
                        continue;
                    }
                    let mut node = InlineNode::new(text.text.clone())
                        .source_segments(text.segments);
                    if !marks_are_empty(&text.marks) {
                        node = node.marks(vec![(0..text.text.len(), text.marks)]);
                    }
                    if !text.soft_break_ranges.is_empty() {
                        node.soft_break_ranges = text.soft_break_ranges;
                    }
                    paragraph.push(node);
                }
                InlinePiece::Break { source_range } => {
                    let node = InlineNode::new("\n").source_segments(vec![SourceSegment {
                        rendered: 0..1,
                        source: source_range,
                        linear: false,
                    }]);
                    paragraph.push(node);
                }
                InlinePiece::Image(image) => {
                    paragraph.push(InlineNode::image(image));
                }
                InlinePiece::Custom { node, marks } => {
                    let len = node.as_text().len();
                    let mut inline = InlineNode::custom(node);
                    if !marks_are_empty(&marks) {
                        inline = inline.marks(vec![(0..len, marks)]);
                    }
                    paragraph.push(inline);
                }
            }
        }
        normalize_inline_boundaries(&mut paragraph);
        paragraph
    }

    fn fix_soft_breaks(&mut self, pieces: &mut Vec<InlinePiece>) {
        let mut ix = 0;
        while ix < pieces.len() {
            let soft_range = match &mut pieces[ix] {
                InlinePiece::Text(text) => text.soft_break.take(),
                _ => None,
            };
            let Some(source_range) = soft_range else {
                ix += 1;
                continue;
            };
            let last_char = match &pieces[ix] {
                InlinePiece::Text(text) => text
                    .text
                    .chars()
                    .next_back()
                    .or_else(|| {
                        pieces[..ix].iter().rev().find_map(|piece| match piece {
                            InlinePiece::Text(text) => text.text.chars().next_back(),
                            InlinePiece::Break { .. } => Some('\n'),
                            InlinePiece::Custom { node, .. } => {
                                node.as_text().chars().next_back()
                            }
                            InlinePiece::Image(_) => Some('\u{FFFC}'),
                        })
                    }),
                _ => None,
            };
            let next_char = pieces[ix + 1..].iter().find_map(|piece| match piece {
                InlinePiece::Text(text) if text.text.is_empty() => None,
                InlinePiece::Text(text) => Some(text.text.chars().next().unwrap_or(' ')),
                InlinePiece::Break { .. } => Some('\n'),
                InlinePiece::Custom { node, .. } => node.as_text().chars().next(),
                InlinePiece::Image(_) => Some('\u{FFFC}'),
            });
            let collapse = last_char.is_some_and(is_east_asian_wide)
                && next_char.is_some_and(is_east_asian_wide);
            if collapse {
                if let InlinePiece::Text(text) = &mut pieces[ix] {
                    let len = text.text.len();
                    text.soft_break_ranges.push(len..len);
                }
            } else if let InlinePiece::Text(text) = &mut pieces[ix] {
                let old_len = text.text.len();
                text.text.push(' ');
                push_source_segment(
                    &mut text.segments,
                    SourceSegment {
                        rendered: old_len..old_len + 1,
                        source: source_range,
                        linear: false,
                    },
                );
                text.soft_break_ranges.push(old_len..old_len + 1);
            }
            ix += 1;
        }
    }

    fn collect_inline(
        &mut self,
        node_ref: NodeRef,
        inherited: &TextMark,
        out: &mut Vec<InlinePiece>,
    ) {
        let arena = self.arena;
        let source = self.source;
        let node = &arena[node_ref];
        match node.kind_data() {
            KindData::Text(text) => {
                let decoded = decode_text(text.str(source));
                let raw_len = text.str(source).len();
                let index_range = text.index().map(|index| index.start()..index.stop()).or_else(|| {
                    node.pos().map(|start| {
                        let end = (start + raw_len).min(source.len());
                        start..end
                    })
                });
                let soft = text.has_qualifiers(TextQualifier::SOFT_LINE_BREAK);
                let hard = text.has_qualifiers(TextQualifier::HARD_LINE_BREAK);
                let content_end = index_range
                    .as_ref()
                    .map_or_else(|| node.pos().unwrap_or(0) + raw_len, |range| range.end);
                let segments = index_range
                    .as_ref()
                    .map(|range| {
                        source_segments(
                            source,
                            &decoded,
                            Some(self.abs_span(range.clone())),
                            self.offset,
                            false,
                        )
                    })
                    .unwrap_or_default();
                let soft_range = soft
                    .then(|| {
                        self.line_break_range(content_end)
                            .map(|(range, _)| self.offset + range.start..self.offset + range.end)
                    })
                    .flatten();
                let hard_range = hard
                    .then(|| self.line_break_range(content_end).map(|(range, _)| range))
                    .flatten();
                if !decoded.is_empty() || soft_range.is_some() {
                    out.push(InlinePiece::Text(InlineTextPiece {
                        text: decoded,
                        segments,
                        marks: inherited.clone(),
                        soft_break: soft_range.clone(),
                        soft_break_ranges: Vec::new(),
                    }));
                }
                if let Some(range) = hard_range {
                    out.push(InlinePiece::Break {
                        source_range: self.offset + range.start..self.offset + range.end,
                    });
                }
            }
            KindData::Emphasis(_) => {
                let mut mark = inherited.clone();
                mark.italic = true;
                for child in self.children(node_ref) {
                    self.collect_inline(child, &mark, out);
                }
            }
            KindData::Strong(_) => {
                let mut mark = inherited.clone();
                mark.bold = true;
                for child in self.children(node_ref) {
                    self.collect_inline(child, &mark, out);
                }
            }
            KindData::Strikethrough(_) => {
                let mut mark = inherited.clone();
                mark.strikethrough = true;
                for child in self.children(node_ref) {
                    self.collect_inline(child, &mark, out);
                }
            }
            KindData::CodeSpan(code_span) => {
                let text = code_span.str(source).to_string();
                let range = self.inline_range_local(node_ref);
                let mut mark = inherited.clone();
                mark.code = true;
                let segments = self.inline_code_segments(node_ref, &text, range);
                if !text.is_empty() {
                    out.push(InlinePiece::Text(InlineTextPiece {
                        text,
                        segments,
                        marks: mark,
                        soft_break: None,
                        soft_break_ranges: Vec::new(),
                    }));
                }
            }
            KindData::Link(link) => {
                let destination = decode_text(link.destination_str(source));
                let title = link
                    .title_str(source)
                    .map(|title| SharedString::from(decode_text(title.as_ref())));
                let mut mark = inherited.clone();
                mark.link = Some(LinkMark {
                    url: SharedString::from(destination),
                    identifier: None,
                    title,
                });
                let children = self.children(node_ref);
                let child_has_source = children.iter().any(|&child| {
                    let node = &arena[child];
                    node.pos().is_some()
                        || matches!(node.kind_data(), KindData::Text(text) if text.index().is_some())
                });
                if let Some(range) = self.auto_link_range(link)
                    && !child_has_source
                {
                    // GFM linkify creates its text as a detached String value;
                    // the AutoLink text carries the source segment.
                    let label = plain_text_of_children(arena, source, node_ref);
                    if !label.is_empty() {
                        let segments = source_segments(
                            source,
                            &label,
                            Some(self.abs_span(range)),
                            self.offset,
                            false,
                        );
                        out.push(InlinePiece::Text(InlineTextPiece {
                            text: label,
                            segments,
                            marks: mark,
                            soft_break: None,
                            soft_break_ranges: Vec::new(),
                        }));
                    }
                    return;
                }
                for child in children {
                    self.collect_inline(child, &mark, out);
                }
            }
            KindData::Image(image) => {
                let destination = decode_text(image.destination_str(source));
                let title = image
                    .title_str(source)
                    .map(|title| SharedString::from(decode_text(title.as_ref())));
                let alt = plain_text_of_children(arena, source, node_ref);
                let range = self.inline_range_local(node_ref);
                let mut image_node = ImageNode {
                    url: destination.into(),
                    title,
                    alt: Some(alt.into()),
                    ..Default::default()
                };
                image_node.link = inherited.link.clone();
                image_node.span = Some(self.abs_span(range));
                out.push(InlinePiece::Image(image_node));
            }
            KindData::RawHtml(html) => {
                let literal_text = html.str(source).to_string();
                let range = self.raw_html_range(node_ref);
                let literal = source[range.clone()].to_string();
                if self.options.raw_html {
                    let node = MarkdownNodeBuilder::new(
                        HTML_INLINE_EXTENSION_KIND,
                        RawHtmlExtensionData {
                            source: literal.clone(),
                        },
                    )
                    .text(literal.clone())
                    .markdown(literal)
                    .accessibility_label("Raw HTML")
                    .span(self.abs_span(range))
                    .build();
                    out.push(InlinePiece::Custom {
                        node,
                        marks: inherited.clone(),
                    });
                } else {
                    let text = if literal.is_empty() {
                        literal_text
                    } else {
                        literal
                    };
                    let range = self.raw_html_range(node_ref);
                    let segments = vec![SourceSegment {
                        rendered: 0..text.len(),
                        source: self.offset + range.start..self.offset + range.end,
                        linear: true,
                    }];
                    if !text.is_empty() {
                        out.push(InlinePiece::Text(InlineTextPiece {
                            text,
                            segments,
                            marks: inherited.clone(),
                            soft_break: None,
                            soft_break_ranges: Vec::new(),
                        }));
                    }
                    let _ = node_ref;
                }
            }
            KindData::Extension(extension) => {
                if let Some(reference) =
                    extension.as_any().downcast_ref::<footnote::FootnoteReference>()
                {
                    let number = reference.index();
                    let range = self.inline_range_local(node_ref);
                    let span = self.abs_span(range);
                    let nth = {
                        let count = self.footnote_ref_counts.entry(number).or_insert(0);
                        *count += 1;
                        *count
                    };
                    self.footnote_refs.push(FootnotesRefOccurrence { number, nth, span });
                    let text = number.to_string();
                    let mut mark = inherited.clone();
                    mark.merge(
                        TextMark::default()
                            .link(LinkMark {
                                url: format!("#fn-{number}").into(),
                                ..Default::default()
                            })
                            .superscript(),
                    );
                    out.push(InlinePiece::Text(InlineTextPiece {
                        text: text.clone(),
                        segments: vec![SourceSegment {
                            rendered: 0..text.len(),
                            source: span.start..span.end,
                            linear: false,
                        }],
                        marks: mark,
                        soft_break: None,
                        soft_break_ranges: Vec::new(),
                    }));
                    let _ = reference;
                } else if let Some(math_data) =
                    extension.as_any().downcast_ref::<math::MathData>()
                {
                    let range = self.math_range(
                        self.local_node_pos(node_ref).unwrap_or(0),
                        math_data.display(),
                    );
                    let fallback = source[range.clone()].to_string();
                    let span = self.abs_span(range);
                    let node = MarkdownNodeBuilder::new(
                        if math_data.display() {
                            MATH_BLOCK_EXTENSION_KIND
                        } else {
                            MATH_INLINE_EXTENSION_KIND
                        },
                        MathExtensionData::new(math_data.latex().to_string(), math_data.display()),
                    )
                    .text(fallback.clone())
                    .markdown(fallback)
                    .accessibility_label(math_data.latex().to_string())
                    .span(span)
                    .build();
                    out.push(InlinePiece::Custom {
                        node,
                        marks: inherited.clone(),
                    });
                } else {
                    let kind_name = extension.kind_name().to_string();
                    let range = self.inline_range_local(node_ref);
                    let literal = source[range.clone()].to_string();
                    let node = MarkdownNodeBuilder::new(
                        &kind_name,
                        OpaqueExtensionData {
                            kind: kind_name.clone(),
                            source: literal.clone(),
                        },
                    )
                    .text(literal.clone())
                    .markdown(literal)
                    .span(self.abs_span(range))
                    .build();
                    out.push(InlinePiece::Custom {
                        node,
                        marks: inherited.clone(),
                    });
                }
            }
            _ => {}
        }
    }

    fn inline_code_segments(
        &self,
        node_ref: NodeRef,
        rendered: &str,
        range: Range<usize>,
    ) -> Vec<SourceSegment> {
        let raw = &self.source[range.clone()];
        let backticks = raw.bytes().take_while(|&byte| byte == b'`').count();
        if backticks == 0
            || raw.len() < backticks * 2
            || !raw[raw.len() - backticks..]
                .bytes()
                .all(|byte| byte == b'`')
        {
            return aligned_source_segments(
                raw,
                rendered,
                self.offset + range.start,
                false,
                false,
            );
        }
        let body_start = range.start + backticks;
        let body_end = range.end - backticks;
        if body_start > body_end {
            return aligned_source_segments(
                raw,
                rendered,
                self.offset + range.start,
                false,
                false,
            );
        }

        // Reconstruct the per-line source slices Mordant fed to its code span
        // parser. Continuation lines exclude container prefixes and paragraph
        // leading indentation, and each non-final line includes its line
        // ending so the parser's trimming/newline rules can be mirrored.
        let mut chunks: Vec<Range<usize>> = Vec::new();
        if body_start < body_end {
            let first_line = self.line_at(body_start).index;
            let last_line = self.line_at(body_end - 1).index;
            for ix in first_line..=last_line {
                let line = self.line_index.lines[ix];
                let chunk_start = if ix == first_line {
                    body_start.clamp(body_start, body_end)
                } else {
                    let line_bytes = &self.source.as_bytes()[line.start..line.content_end];
                    let cursor = self
                        .strip_ancestor_prefixes(node_ref, line_bytes, LineCursor::new())
                        .unwrap_or_else(LineCursor::new);
                    let mut byte = cursor.byte.min(line_bytes.len());
                    while byte < line_bytes.len()
                        && matches!(line_bytes[byte], b' ' | b'\t')
                    {
                        byte += 1;
                    }
                    (line.start + byte).clamp(body_start, body_end)
                };
                let line_limit = if ix == last_line {
                    body_end
                } else {
                    line.end.min(body_end)
                };
                let chunk_end = line_limit.max(chunk_start).min(body_end);
                if chunk_start < chunk_end {
                    chunks.push(chunk_start..chunk_end);
                }
            }
        }

        // CommonMark code span normalization: if the content is not all
        // whitespace and both begins and ends with a space or line ending,
        // strip one of each. Mordant trims the first and last parsed segment
        // by one byte under the same rule.
        let blank = chunks
            .iter()
            .all(|chunk| is_blank(&self.source.as_bytes()[chunk.clone()]));
        if !blank && !chunks.is_empty() {
            let first_start = chunks[0].start;
            let last_ix = chunks.len() - 1;
            let last_stop = chunks[last_ix].end;
            let trims_first = matches!(self.source.as_bytes()[first_start], b' ' | b'\n');
            let trims_last =
                matches!(self.source.as_bytes()[last_stop - 1], b' ' | b'\n');
            if trims_first && trims_last {
                chunks[0].start += 1;
                chunks[last_ix].end -= 1;
                if chunks[last_ix].end < chunks[last_ix].start {
                    chunks[last_ix].end = chunks[last_ix].start;
                }
            }
        }

        let mut normalized = String::with_capacity(rendered.len());
        for chunk in &chunks {
            for ch in self.source[chunk.clone()].chars() {
                normalized.push(if ch == '\n' { ' ' } else { ch });
            }
        }
        if normalized != rendered {
            return aligned_source_segments(
                &self.source[body_start..body_end],
                rendered,
                self.offset + body_start,
                false,
                false,
            );
        }

        let mut segments = Vec::new();
        let mut rendered_cursor = 0;
        for chunk in chunks {
            let text = &self.source[chunk.clone()];
            for (relative, ch) in text.char_indices() {
                let source_start = chunk.start + relative;
                let source_end = source_start + ch.len_utf8();
                if ch == '\n' {
                    push_source_segment(
                        &mut segments,
                        SourceSegment {
                            rendered: rendered_cursor..rendered_cursor + 1,
                            source: self.offset + source_start..self.offset + source_end,
                            linear: false,
                        },
                    );
                    rendered_cursor += 1;
                } else {
                    let len = ch.len_utf8();
                    push_source_segment(
                        &mut segments,
                        SourceSegment {
                            rendered: rendered_cursor..rendered_cursor + len,
                            source: self.offset + source_start..self.offset + source_end,
                            linear: true,
                        },
                    );
                    rendered_cursor += len;
                }
            }
        }
        debug_assert_eq!(rendered_cursor, rendered.len());
        segments
    }

    fn raw_html_range(&self, node_ref: NodeRef) -> Range<usize> {
        let start = self.local_node_pos(node_ref).unwrap_or(0);
        let hint = match self.arena[node_ref].kind_data() {
            KindData::RawHtml(html) => html.str(self.source).len(),
            _ => 0,
        };
        self.inline_range_local(node_ref).start..self.raw_html_end(start, hint)
    }

    fn footnote_list(&mut self) -> Option<BlockNode> {
        if self.footnote_defs_raw.is_empty() {
            return None;
        }
        // Measure each definition in document order for its source range.
        let defs: Vec<FootnoteDefEntry> = std::mem::take(&mut self.footnote_defs_raw);
        let mut measured = Vec::new();
        for entry in defs {
            let raw_start = self.local_node_pos(entry.def_ref).unwrap_or(0);
            let start = self.line_start(raw_start);
            let children = self.children(entry.def_ref);
            let blocks = self.convert_children(&children);
            let end = self.blocks_end_local(&blocks, start);
            let span = self.abs_span(start..end);
            measured.push((entry.number, blocks, span));
        }
        measured.sort_by_key(|(number, _, _)| *number);
        if measured.is_empty() {
            return None;
        }
        let mut items = Vec::new();
        for (number, mut children, span) in measured {
            let reference_count = self
                .footnote_refs
                .iter()
                .filter(|occurrence| occurrence.number == number)
                .count();
            match children.last_mut() {
                Some(BlockNode::Paragraph(paragraph)) => {
                    paragraph.push(markdown::back_links(number, reference_count, true));
                }
                _ => {
                    let mut paragraph = Paragraph::default();
                    paragraph.push(markdown::back_links(number, reference_count, false));
                    children.push(BlockNode::Paragraph(paragraph));
                }
            }
            self.footnote_defs.push((number, span));
            items.push(BlockNode::ListItem {
                spread: children.len() > 1,
                children,
                checked: None,
                task_marker: None,
                span: Some(span),
            });
        }
        if items.is_empty() {
            return None;
        }
        Some(BlockNode::List {
            children: items,
            ordered: true,
            start: Some(1),
            span: None,
        })
    }
}

fn marks_are_empty(mark: &TextMark) -> bool {
    *mark == TextMark::default()
}


#[cfg(test)]
mod tests {
    include!("mordant_tests.rs");

    // Not `#[path]`: inside this module it would go through a folder that
    // does not exist, which only Windows forgives.
    mod mordant_corpus_tests {
        include!("mordant_corpus_tests.rs");
    }
}
