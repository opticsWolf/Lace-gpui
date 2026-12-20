//! Pure, GPUI-independent headless harness helpers (plan sections 6.2 and
//! 10.3).
//!
//! Everything here is opt-in behind the `outline`, `lint` and `chunker`
//! features (or the unified `harness` feature) so normal builds stay minimal.
//! All entry points are non-panicking on caller-controlled Markdown: panics
//! from third-party Mordant code are caught and returned as [`HarnessError`].
//!
//! The outline parser uses the same core/GFM/footnotes/frontmatter/math policy
//! as HTML export and the GPUI first iteration ([`crate::config::MarkdownFeatures`]).
//! Outline, lint and chunk all share [`crate::config::build_parser`], including
//! the closed-frontmatter eligibility check: unclosed or non-YAML frontmatter
//! is parsed as ordinary Markdown so headings and body chunks are preserved,
//! while a valid closed frontmatter block is consumed. The linter delegates
//! rule/fix logic to published Mordant 0.12 while exposing only Lace-owned
//! option/result types; the chunker drives top-level block classification from
//! Lace's configured Mordant AST (see [`chunker`] docs) instead of published
//! `MarkdownChunker`, whose GFM table parser is unconditional.

use std::fmt;

/// The category of a [`HarnessError`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HarnessErrorKind {
    /// The source exceeded Lace's conservative resource/nesting bound before
    /// reaching Mordant.
    Limit,
    /// A third-party parse/walk/lint/chunk call panicked; caught defensively.
    Panic,
}

/// A non-panicking harness failure with a human-readable message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HarnessError {
    kind: HarnessErrorKind,
    message: String,
}

impl HarnessError {
    fn new(kind: HarnessErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> HarnessErrorKind {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for HarnessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HarnessError {}

#[cfg(feature = "outline")]
pub mod outline {
    use std::ops::Range;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use mordant::ast::{Arena, HeadingKind, KindData, NodeRef, TextQualifier, TypeData};
    use mordant::text::BasicReader;

    use super::{HarnessError, HarnessErrorKind};
    use crate::config::{self, MarkdownFeatures};
    use crate::decode::decode_text;
    use crate::source::LineIndex;

    /// A heading extracted from a Markdown document.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct OutlineItem {
        /// Heading level (`1`..=`6`).
        pub level: u8,
        /// Visible plain-text heading title: inline Markdown formatting is
        /// stripped, entities and backslash escapes are decoded, and soft line
        /// breaks (for example in multiline setext headings) become spaces.
        pub title: String,
        /// Byte range in the source covering the full heading source span
        /// (ATX line from marker through content, or setext content lines plus
        /// the underline), excluding the final line terminator.
        pub range: Option<Range<usize>>,
    }

    /// Options for [`outline`].
    #[non_exhaustive]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct OutlineOptions {
        /// Parser feature policy shared with HTML export / GPUI first
        /// iteration.
        pub features: MarkdownFeatures,
    }

    impl Default for OutlineOptions {
        fn default() -> Self {
            Self {
                features: MarkdownFeatures::default(),
            }
        }
    }

    impl OutlineOptions {
        pub fn with_features(mut self, features: MarkdownFeatures) -> Self {
            self.features = features;
            self
        }
    }

    /// Extract headings from `source` in document order.
    ///
    /// Uses the same core/GFM/footnotes/frontmatter/math parser configuration
    /// as HTML export and the GPUI first iteration. Frontmatter is consumed
    /// when `features.frontmatter` is enabled and a valid closed frontmatter
    /// block exists at byte 0; unclosed or non-YAML leading `---` blocks are
    /// parsed as ordinary Markdown so headings in the body are preserved.
    pub fn outline(
        source: &str,
        options: &OutlineOptions,
    ) -> Result<Vec<OutlineItem>, HarnessError> {
        if config::exceeds_block_nesting_depth(source) {
            return Err(HarnessError::new(
                HarnessErrorKind::Limit,
                format!(
                    "Markdown source exceeds the maximum supported block nesting depth of {}",
                    config::MAX_BLOCK_NESTING_DEPTH
                ),
            ));
        }
        let features = options.features.clone();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let parser = config::build_parser(&features, false, source);
            let mut reader = BasicReader::new(source);
            let (arena, document_ref) = parser.parse(&mut reader);
            let mut items = Vec::new();
            let lines = LineIndex::new(source);
            collect_headings(&arena, document_ref, source, &lines, &mut items);
            items
        }));
        match result {
            Ok(items) => Ok(items),
            Err(_) => Err(HarnessError::new(
                HarnessErrorKind::Panic,
                "Markdown outline extraction panicked while parsing",
            )),
        }
    }

    fn collect_headings(
        arena: &Arena,
        node_ref: NodeRef,
        source: &str,
        lines: &LineIndex,
        out: &mut Vec<OutlineItem>,
    ) {
        if let KindData::Heading(heading) = arena[node_ref].kind_data() {
            let mut title = String::new();
            collect_heading_text(arena, node_ref, source, &mut title);
            out.push(OutlineItem {
                level: heading.level(),
                title: title.trim().to_string(),
                range: heading_range(arena, node_ref, source, lines),
            });
            return;
        }
        let mut child = arena[node_ref].first_child();
        while let Some(child_ref) = child {
            collect_headings(arena, child_ref, source, lines, out);
            child = arena[child_ref].next_sibling();
        }
    }

    fn collect_heading_text(arena: &Arena, node_ref: NodeRef, source: &str, out: &mut String) {
        for child_ref in arena[node_ref].children(arena) {
            match arena[child_ref].kind_data() {
                KindData::Text(text) => {
                    out.push_str(&decode_text(text.str(source)));
                    if text.has_qualifiers(TextQualifier::SOFT_LINE_BREAK)
                        || text.has_qualifiers(TextQualifier::HARD_LINE_BREAK)
                    {
                        out.push(' ');
                    }
                }
                KindData::CodeSpan(code) => out.push_str(code.str(source).as_ref()),
                // Raw HTML is literal text in Lace's default raw-HTML
                // policy, matching the native adapter's plain-text helper.
                KindData::RawHtml(html) => out.push_str(html.str(source).as_ref()),
                // Extension nodes (math, footnotes) have no plain-text
                // equivalent in this minimal outline extractor.
                KindData::Extension(_) => {}
                _ => collect_heading_text(arena, child_ref, source, out),
            }
        }
    }

    fn heading_range(
        arena: &Arena,
        node_ref: NodeRef,
        source: &str,
        lines: &LineIndex,
    ) -> Option<Range<usize>> {
        let segments = match arena[node_ref].type_data() {
            TypeData::Block(block) => block.source(),
            _ => &[],
        };
        let raw_start = arena[node_ref]
            .pos()
            .or_else(|| segments.first().map(|segment| segment.start()))
            .or_else(|| {
                arena[node_ref]
                    .children(arena)
                    .next()
                    .and_then(|child| arena[child].pos())
            })
            .unwrap_or(0)
            .min(source.len());
        let start = lines.line_start(raw_start);
        let end = match arena[node_ref].kind_data() {
            KindData::Heading(heading) => match heading.heading_kind() {
                HeadingKind::Setext => {
                    // Block source contains the heading content lines; the
                    // setext underline is the line immediately after the last
                    // content line (including multiline setext headings).
                    let last_content_end = segments
                        .last()
                        .map(|segment| segment.stop())
                        .unwrap_or(raw_start);
                    let probe = last_content_end.saturating_sub(1).max(start);
                    let content_line = lines.line_at(probe.min(source.len()));
                    lines
                        .lines
                        .get(content_line.index + 1)
                        .map(|underline| underline.content_end)
                        .unwrap_or(content_line.content_end)
                }
                _ => lines.line_content_end(raw_start),
            },
            _ => lines.line_content_end(raw_start),
        };
        let end = end.clamp(start, source.len());
        if start <= end && source.is_char_boundary(start) && source.is_char_boundary(end) {
            Some(start..end)
        } else {
            None
        }
    }
}

#[cfg(feature = "lint")]
pub mod lint {
    use std::ops::Range;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use mordant::linter::{LintConfig as MordantLintConfig, RuleParams, Severity, Violation};
    use mordant::text::BasicReader;

    use super::{HarnessError, HarnessErrorKind};
    use crate::config::{self, MarkdownFeatures};

    /// Severity of a lint diagnostic.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum LintSeverity {
        Warning,
        Error,
    }

    /// A Lace-owned lint diagnostic mapped from Mordant's `Violation`.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LintViolation {
        /// Rule id (for example `MD009`).
        pub rule: String,
        /// Rule name (for example `no-trailing-spaces`).
        pub name: String,
        /// Human-readable diagnostic message.
        pub message: String,
        /// 1-indexed source line, if known.
        pub line: Option<usize>,
        /// 1-indexed column within the line, if known.
        pub column: Option<usize>,
        /// Source byte range in the half-open form `[start, end)`, if known.
        pub range: Option<Range<usize>>,
        /// Severity reported by Mordant.
        pub severity: LintSeverity,
        /// Whether Mordant knows how to auto-fix this diagnostic.
        pub fixable: bool,
    }

    /// Options for [`lint`] and [`fix_lint`].
    #[non_exhaustive]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LintOptions {
        /// Parser feature policy shared with HTML export / GPUI first
        /// iteration.
        pub features: MarkdownFeatures,
        /// Rule ids to disable. Ignored when `enable` is `Some`.
        pub disable: Vec<String>,
        /// When set, only these rule ids run.
        pub enable: Option<Vec<String>>,
        /// MD013 line-length limit (default 80).
        pub line_length: usize,
    }

    impl Default for LintOptions {
        fn default() -> Self {
            Self {
                features: MarkdownFeatures::default(),
                disable: Vec::new(),
                enable: None,
                line_length: 80,
            }
        }
    }

    impl LintOptions {
        pub fn with_features(mut self, features: MarkdownFeatures) -> Self {
            self.features = features;
            self
        }

        pub fn with_disabled(mut self, rules: impl IntoIterator<Item = impl Into<String>>) -> Self {
            self.disable = rules.into_iter().map(Into::into).collect();
            self
        }

        pub fn with_enabled(mut self, rules: impl IntoIterator<Item = impl Into<String>>) -> Self {
            self.enable = Some(rules.into_iter().map(Into::into).collect());
            self
        }

        fn to_mordant_config(&self) -> MordantLintConfig {
            MordantLintConfig {
                disable: self.disable.clone(),
                enable: self.enable.clone(),
                params: RuleParams {
                    line_length: self.line_length,
                    ..Default::default()
                },
                ..Default::default()
            }
        }
    }

    /// Result of [`fix_lint`], mapping Mordant's `FixOutcome`.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LintFixResult {
        /// Corrected source text.
        pub output: String,
        /// Diagnostics that were auto-fixed.
        pub fixed: Vec<LintViolation>,
        /// Diagnostics that require manual attention.
        pub unfixable: Vec<LintViolation>,
        /// Diagnostics remaining after fixing (computed by re-linting).
        pub remaining: Vec<LintViolation>,
    }

    fn map_violation(violation: Violation) -> LintViolation {
        let severity = match violation.severity {
            Severity::Warning => LintSeverity::Warning,
            Severity::Error => LintSeverity::Error,
        };
        let range = violation.span.map(|(start, end)| start..end.max(start));
        let fixable = matches!(violation.fix, Some(_));
        LintViolation {
            rule: violation.rule.to_string(),
            name: violation.name.to_string(),
            message: violation.message,
            line: violation.line,
            column: violation.column,
            range,
            severity,
            fixable,
        }
    }

    /// Lint `source` using the same parser configuration as export/GPUI and
    /// Mordant's markdownlint-style rules.
    ///
    /// This wraps `mordant::linter::run_lint`; rule semantics and fixability
    /// come from Mordant 0.12. Panics are caught and returned as
    /// [`HarnessError`].
    pub fn lint(source: &str, options: &LintOptions) -> Result<Vec<LintViolation>, HarnessError> {
        if config::exceeds_block_nesting_depth(source) {
            return Err(HarnessError::new(
                HarnessErrorKind::Limit,
                format!(
                    "Markdown source exceeds the maximum supported block nesting depth of {}",
                    config::MAX_BLOCK_NESTING_DEPTH
                ),
            ));
        }
        let features = options.features.clone();
        let config = options.to_mordant_config();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let parser = config::build_parser(&features, false, source);
            let mut reader = BasicReader::new(source);
            let (arena, root) = parser.parse(&mut reader);
            mordant::linter::run_lint(source, &arena, root, &config)
                .into_iter()
                .map(map_violation)
                .collect::<Vec<_>>()
        }));
        result.map_err(|_| {
            HarnessError::new(
                HarnessErrorKind::Panic,
                "Markdown lint run panicked while parsing or linting",
            )
        })
    }

    /// Lint and auto-correct `source` with Mordant's fix engine, re-parsing
    /// with the Lace parser configuration on every iteration.
    ///
    /// `default_language` is only used for the MD040 code-fence language fix
    /// (pass `None` to leave missing fence languages unfixable).
    pub fn fix_lint(
        source: &str,
        options: &LintOptions,
        default_language: Option<&str>,
    ) -> Result<LintFixResult, HarnessError> {
        if config::exceeds_block_nesting_depth(source) {
            return Err(HarnessError::new(
                HarnessErrorKind::Limit,
                format!(
                    "Markdown source exceeds the maximum supported block nesting depth of {}",
                    config::MAX_BLOCK_NESTING_DEPTH
                ),
            ));
        }
        let features = options.features.clone();
        let config = options.to_mordant_config();
        let default_language = default_language.map(str::to_string);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let parser = config::build_parser(&features, false, source);
            let outcome = mordant::linter::run_fix_with_parser_and_params(
                source,
                &parser,
                &config,
                &config.params,
                default_language.as_deref(),
            );
            LintFixResult {
                output: outcome.output,
                fixed: outcome.fixed.into_iter().map(map_violation).collect(),
                unfixable: outcome.unfixable.into_iter().map(map_violation).collect(),
                remaining: outcome.remaining.into_iter().map(map_violation).collect(),
            }
        }));
        result.map_err(|_| {
            HarnessError::new(
                HarnessErrorKind::Panic,
                "Markdown lint fix run panicked while parsing or linting",
            )
        })
    }
}

#[cfg(feature = "chunker")]
pub mod chunker {
    use std::ops::Range;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use mordant::ast::{Arena, CodeBlockKind, HeadingKind, KindData, NodeRef, TypeData};
    use mordant::text::{BasicReader, Lines};

    use super::{HarnessError, HarnessErrorKind};
    use crate::config::{self, MarkdownFeatures};
    use crate::source::LineIndex;

    /// Lace-owned block kind for a chunk.
    #[non_exhaustive]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum ChunkKind {
        Heading,
        Paragraph,
        CodeBlock,
        List,
        Table,
        Blockquote,
        /// Reserved for Mermaid diagram extension nodes. Lace never registers
        /// the diagram parser extension in the chunker path, so Mermaid fences
        /// remain [`ChunkKind::CodeBlock`] chunks.
        Diagram,
        Other,
    }

    impl ChunkKind {
        pub fn as_str(self) -> &'static str {
            match self {
                Self::Heading => "Heading",
                Self::Paragraph => "Paragraph",
                Self::CodeBlock => "CodeBlock",
                Self::List => "List",
                Self::Table => "Table",
                Self::Blockquote => "Blockquote",
                Self::Diagram => "Diagram",
                Self::Other => "Other",
            }
        }
    }

    fn classify_node(arena: &Arena, node_ref: NodeRef) -> ChunkKind {
        match arena[node_ref].kind_data() {
            KindData::Heading(_) => ChunkKind::Heading,
            KindData::Paragraph(_) => ChunkKind::Paragraph,
            KindData::CodeBlock(_) => ChunkKind::CodeBlock,
            KindData::List(_) => ChunkKind::List,
            KindData::Table(_) => ChunkKind::Table,
            KindData::Blockquote(_) => ChunkKind::Blockquote,
            // Extension nodes (math, footnotes, etc.) are non-content for
            // chunking, matching Mordant's chunker classification.
            _ => ChunkKind::Other,
        }
    }

    /// A Lace-owned chunk extracted by [`chunk`].
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct MarkdownChunk {
        /// Raw block text without any heading prefix (trailing whitespace
        /// trimmed).
        pub text: String,
        /// The chunk text prefixed with the current heading context, matching
        /// Mordant's `get_chunks_with_context` formatting.
        pub context_text: String,
        /// The most recent top-level heading before this chunk, if any.
        pub header: Option<String>,
        /// Block kind classified from Lace's configured parser AST.
        pub kind: ChunkKind,
        /// Byte range in the original source.
        pub range: Range<usize>,
    }

    /// Options for [`chunk`].
    #[non_exhaustive]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ChunkerOptions {
        /// Parser feature policy shared with HTML export / GPUI first
        /// iteration. All parsed features apply: with `gfm` disabled a GFM
        /// table is classified as ordinary paragraph content, not
        /// [`ChunkKind::Table`]; frontmatter only registers for a valid closed
        /// block at byte 0; footnotes/math use the same extensions as export
        /// and outline; GFM linkify/strikethrough/task-list affect inline
        /// parsing only and do not change top-level chunk boundaries.
        pub features: MarkdownFeatures,
    }

    impl Default for ChunkerOptions {
        fn default() -> Self {
            Self {
                features: MarkdownFeatures::default(),
            }
        }
    }

    impl ChunkerOptions {
        pub fn with_features(mut self, features: MarkdownFeatures) -> Self {
            self.features = features;
            self
        }
    }

    struct RawChunk {
        kind: ChunkKind,
        text: String,
        range: Range<usize>,
    }

    fn raw_chunks(source: &str, arena: &Arena, document_ref: NodeRef) -> Vec<RawChunk> {
        let lines = LineIndex::new(source);
        let mut chunks = Vec::new();
        for child_ref in arena[document_ref].children(arena) {
            let kind = classify_node(arena, child_ref);
            // Definition blocks (link reference definitions and extension
            // nodes such as footnote definitions), thematic breaks and raw
            // HTML blocks are non-content: skipping them entirely also keeps
            // their source lines out of adjacent chunks.
            if kind == ChunkKind::Other {
                continue;
            }
            let Some(range) = block_chunk_range(arena, child_ref, kind, source, &lines) else {
                continue;
            };
            let Some(slice) = source.get(range.clone()) else {
                continue;
            };
            let trimmed = slice.trim_end();
            if trimmed.is_empty() {
                continue;
            }
            let start = range.start;
            let end = start + trimmed.len();
            chunks.push(RawChunk {
                kind,
                text: trimmed.to_string(),
                range: start..end,
            });
        }
        chunks
    }

    fn block_chunk_range(
        arena: &Arena,
        node_ref: NodeRef,
        kind: ChunkKind,
        source: &str,
        lines: &LineIndex,
    ) -> Option<Range<usize>> {
        let raw_start = chunk_start_raw(arena, node_ref)?.min(source.len());
        let start = lines.line_start(raw_start).min(source.len());
        let end = match kind {
            ChunkKind::Heading => heading_end(arena, node_ref, source, lines),
            ChunkKind::Paragraph => paragraph_end(arena, node_ref, source, lines),
            ChunkKind::CodeBlock => code_block_end(arena, node_ref, source, lines),
            ChunkKind::List | ChunkKind::Blockquote => {
                container_end(arena, node_ref, source, lines)
            }
            ChunkKind::Table => table_end(arena, node_ref, source, lines),
            _ => Some(lines.line_content_end(raw_start)),
        }
        .unwrap_or_else(|| lines.line_content_end(raw_start))
        .clamp(start, source.len());
        if source.is_char_boundary(start) && source.is_char_boundary(end) {
            Some(start..end)
        } else {
            None
        }
    }

    /// First source byte belonging to a block's visible content. A paragraph
    /// node position can survive link-reference definition extraction at the
    /// definition line, so paragraphs use their first remaining source
    /// segment instead.
    fn chunk_start_raw(arena: &Arena, node_ref: NodeRef) -> Option<usize> {
        let node = &arena[node_ref];
        if matches!(node.kind_data(), KindData::Paragraph(_))
            && let TypeData::Block(block) = node.type_data()
            && let Some(first) = block.source().first()
        {
            return Some(first.start());
        }
        node.pos()
            .or_else(|| match node.type_data() {
                TypeData::Block(block) => block.source().first().map(|segment| segment.start()),
                _ => None,
            })
            .or_else(|| {
                node.children(arena)
                    .find_map(|child| chunk_start_raw(arena, child))
            })
    }

    fn paragraph_end(
        arena: &Arena,
        node_ref: NodeRef,
        source: &str,
        lines: &LineIndex,
    ) -> Option<usize> {
        let source_len = source.len();
        let node = &arena[node_ref];
        let mut probe = node.pos();
        if let TypeData::Block(block) = node.type_data()
            && let Some(last) = block.source().last()
        {
            let stop = last.stop().min(source_len);
            let last_probe = if stop > last.start().min(source_len) {
                stop.saturating_sub(1)
            } else {
                stop
            };
            probe = Some(probe.map_or(last_probe, |pos| pos.max(last_probe)));
        }
        if probe.is_none() {
            probe = subtree_max_probe(arena, node_ref);
        }
        Some(
            probe
                .map(|pos| lines.line_content_end(pos.min(source_len)))
                .unwrap_or(source_len),
        )
    }

    fn heading_end(
        arena: &Arena,
        node_ref: NodeRef,
        source: &str,
        lines: &LineIndex,
    ) -> Option<usize> {
        let node = &arena[node_ref];
        let KindData::Heading(heading) = node.kind_data() else {
            return None;
        };
        let source_len = source.len();
        let raw_start = node
            .pos()
            .or_else(|| match node.type_data() {
                TypeData::Block(block) => block.source().first().map(|segment| segment.start()),
                _ => None,
            })
            .unwrap_or(0)
            .min(source_len);
        match heading.heading_kind() {
            HeadingKind::Setext => {
                let last_content_line = match node.type_data() {
                    TypeData::Block(block) => block
                        .source()
                        .last()
                        .map(|segment| lines.line_at(segment.start().min(source_len)).index),
                    _ => None,
                }
                .unwrap_or_else(|| lines.line_at(raw_start).index);
                Some(
                    lines
                        .lines
                        .get(last_content_line + 1)
                        .map(|underline| underline.content_end)
                        .unwrap_or_else(|| lines.line_content_end(raw_start)),
                )
            }
            _ => Some(lines.line_content_end(raw_start)),
        }
    }

    fn code_block_end(
        arena: &Arena,
        node_ref: NodeRef,
        source: &str,
        lines: &LineIndex,
    ) -> Option<usize> {
        let source_len = source.len();
        let node = &arena[node_ref];
        let KindData::CodeBlock(code) = node.kind_data() else {
            return None;
        };
        let raw_start = node
            .pos()
            .or_else(|| match node.type_data() {
                TypeData::Block(block) => block.source().first().map(|segment| segment.start()),
                _ => None,
            })
            .unwrap_or(0)
            .min(source_len);
        let start = lines.line_start(raw_start);
        match code.code_block_kind() {
            CodeBlockKind::Indented => {
                let probe = match code.value() {
                    Lines::Segments(segments) => segments.last().map(|segment| {
                        let stop = segment.stop().min(source_len);
                        if stop > segment.start().min(source_len) {
                            stop.saturating_sub(1)
                        } else {
                            stop
                        }
                    }),
                    Lines::String(text) => {
                        Some((start + text.len()).min(source_len).saturating_sub(1))
                    }
                    _ => None,
                };
                Some(
                    probe
                        .map(|pos| lines.line_content_end(pos.max(start).min(source_len)))
                        .unwrap_or_else(|| lines.line_content_end(raw_start)),
                )
            }
            _ => fenced_code_block_end(code, source, lines, raw_start, start),
        }
    }

    fn fenced_code_block_end(
        code: &mordant::ast::CodeBlock,
        source: &str,
        lines: &LineIndex,
        raw_start: usize,
        start: usize,
    ) -> Option<usize> {
        let source_len = source.len();
        let opening = lines.line_at(raw_start.min(source_len));
        let fence_char = source
            .get(raw_start..)
            .and_then(|rest| rest.bytes().next())
            .filter(|byte| matches!(byte, b'`' | b'~'));
        let Some(fence_char) = fence_char else {
            return Some(lines.line_content_end(raw_start));
        };
        let run_len = source[raw_start..]
            .bytes()
            .take_while(|&byte| byte == fence_char)
            .count();
        let last_value_line = match code.value() {
            Lines::Segments(segments) => segments
                .last()
                .map(|segment| lines.line_at(segment.start().min(source_len)).index)
                .filter(|&index| index > opening.index),
            _ => None,
        };
        let candidate_ix = last_value_line
            .map(|index| index + 1)
            .unwrap_or(opening.index + 1);
        if let Some(close_line) = lines.lines.get(candidate_ix).copied()
            && close_line.start < source_len
            && line_is_closing_fence(
                source
                    .get(close_line.start..close_line.content_end)
                    .unwrap_or(""),
                fence_char,
                run_len,
            )
        {
            return Some(close_line.content_end);
        }
        let end = last_value_line
            .and_then(|index| lines.lines.get(index))
            .map(|line| line.content_end)
            .unwrap_or(opening.content_end);
        Some(end.max(start).min(source_len))
    }

    fn line_is_closing_fence(line: &str, fence_char: u8, run_len: usize) -> bool {
        let mut rest = line;
        loop {
            let trimmed = rest.trim_start_matches([' ', '\t']);
            if let Some(after_quote) = trimmed.strip_prefix('>') {
                rest = after_quote.strip_prefix(' ').unwrap_or(after_quote);
            } else {
                rest = trimmed;
                break;
            }
        }
        let bytes = rest.as_bytes();
        if bytes.first() != Some(&fence_char) {
            return false;
        }
        let run = bytes.iter().take_while(|&&byte| byte == fence_char).count();
        if run < run_len {
            return false;
        }
        bytes[run..]
            .iter()
            .all(|&byte| matches!(byte, b' ' | b'\t' | b'\r'))
    }

    fn container_end(
        arena: &Arena,
        node_ref: NodeRef,
        source: &str,
        lines: &LineIndex,
    ) -> Option<usize> {
        let source_len = source.len();
        let node = &arena[node_ref];
        let mut end = node
            .pos()
            .map(|pos| lines.line_content_end(pos.min(source_len)));
        for child in node.children(arena) {
            if let Some(child_end) = node_content_end(arena, child, source, lines) {
                end = Some(end.map_or(child_end, |current| current.max(child_end)));
            }
        }
        end
    }

    fn node_content_end(
        arena: &Arena,
        node_ref: NodeRef,
        source: &str,
        lines: &LineIndex,
    ) -> Option<usize> {
        let source_len = source.len();
        let node = &arena[node_ref];
        match node.kind_data() {
            KindData::Paragraph(_) => paragraph_end(arena, node_ref, source, lines),
            KindData::Heading(_) => heading_end(arena, node_ref, source, lines),
            KindData::CodeBlock(_) => code_block_end(arena, node_ref, source, lines),
            KindData::List(_) | KindData::Blockquote(_) | KindData::ListItem(_) => {
                container_end(arena, node_ref, source, lines)
            }
            KindData::Table(_) => table_end(arena, node_ref, source, lines),
            KindData::TableHeader(_)
            | KindData::TableBody(_)
            | KindData::TableRow(_)
            | KindData::TableCell(_) => subtree_max_probe(arena, node_ref)
                .map(|pos| lines.line_content_end(pos.min(source_len))),
            _ => node
                .pos()
                .or_else(|| subtree_max_probe(arena, node_ref))
                .map(|pos| lines.line_content_end(pos.min(source_len))),
        }
    }

    fn table_end(
        arena: &Arena,
        node_ref: NodeRef,
        source: &str,
        lines: &LineIndex,
    ) -> Option<usize> {
        let source_len = source.len();
        let node = &arena[node_ref];
        let start_raw = node
            .pos()
            .or_else(|| subtree_max_probe(arena, node_ref))
            .unwrap_or(0)
            .min(source_len);
        let max_probe = subtree_max_probe(arena, node_ref)
            .unwrap_or(start_raw)
            .min(source_len);
        let header_index = lines.line_at(start_raw).index;
        let last_index = lines.line_at(max_probe).index;
        // A GFM table with only a header row still has its delimiter row in
        // the source immediately after the header line.
        let end_index = if last_index <= header_index {
            header_index + 1
        } else {
            last_index
        };
        lines
            .lines
            .get(end_index)
            .map(|line| line.content_end)
            .or_else(|| Some(lines.line_content_end(max_probe)))
    }

    fn subtree_max_probe(arena: &Arena, node_ref: NodeRef) -> Option<usize> {
        let node = &arena[node_ref];
        let mut max = node.pos();
        if let TypeData::Block(block) = node.type_data() {
            for segment in block.source() {
                let stop = segment.stop();
                let probe = if stop > segment.start() {
                    stop.saturating_sub(1)
                } else {
                    stop
                };
                max = Some(max.map_or(probe, |current| current.max(probe)));
            }
        }
        for child in node.children(arena) {
            if let Some(pos) = subtree_max_probe(arena, child) {
                max = Some(max.map_or(pos, |current| current.max(pos)));
            }
        }
        max
    }

    /// Split `source` into top-level bounded content chunks with heading
    /// context and source byte ranges.
    ///
    /// Chunk boundaries and kinds are derived from Lace's configured Mordant
    /// parser AST (the same core/GFM/footnotes/frontmatter/math policy used by
    /// HTML export and outline) rather than published Mordant 0.12's
    /// `MarkdownChunker`, whose GFM table parser is unconditional. Headings
    /// are treated as context (not yielded as body chunks) and non-content
    /// blocks such as thematic breaks, raw HTML blocks, link reference
    /// definitions and extension nodes are skipped. An empty or malformed
    /// document returns `Ok` with an empty or partial chunk list; panics are
    /// caught as [`HarnessError`].
    pub fn chunk(
        source: &str,
        options: &ChunkerOptions,
    ) -> Result<Vec<MarkdownChunk>, HarnessError> {
        if config::exceeds_block_nesting_depth(source) {
            return Err(HarnessError::new(
                HarnessErrorKind::Limit,
                format!(
                    "Markdown source exceeds the maximum supported block nesting depth of {}",
                    config::MAX_BLOCK_NESTING_DEPTH
                ),
            ));
        }
        let features = options.features.clone();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let parser = config::build_parser(&features, false, source);
            let mut reader = BasicReader::new(source);
            let (arena, document_ref) = parser.parse(&mut reader);
            let raw_chunks = raw_chunks(source, &arena, document_ref);
            let mut header: Option<String> = None;
            let mut chunks = Vec::new();
            for raw in raw_chunks {
                if raw.kind == ChunkKind::Heading {
                    header = Some(raw.text);
                    continue;
                }
                if raw.kind == ChunkKind::Other {
                    continue;
                }
                let context_text = match &header {
                    Some(heading) => format!("{heading}\n\n{}", raw.text),
                    None => raw.text.clone(),
                };
                chunks.push(MarkdownChunk {
                    text: raw.text,
                    context_text,
                    header: header.clone(),
                    kind: raw.kind,
                    range: raw.range,
                });
            }
            chunks
        }));
        result.map_err(|_| {
            HarnessError::new(
                HarnessErrorKind::Panic,
                "Markdown chunker panicked while parsing or chunking",
            )
        })
    }
}

#[cfg(feature = "outline")]
pub use outline::{OutlineItem, OutlineOptions, outline};

#[cfg(feature = "lint")]
pub use lint::{LintFixResult, LintOptions, LintSeverity, LintViolation, fix_lint, lint};

#[cfg(feature = "chunker")]
pub use chunker::{ChunkKind, ChunkerOptions, MarkdownChunk, chunk};
