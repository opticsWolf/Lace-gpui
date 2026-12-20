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
//! The linter and chunker wrappers delegate parsing and rule/chunk logic to
//! published Mordant 0.12 while exposing only Lace-owned option/result types.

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

    use mordant::ast::{Arena, KindData, NodeRef, TypeData};
    use mordant::text::BasicReader;

    use super::{HarnessError, HarnessErrorKind};
    use crate::config::{self, MarkdownFeatures};

    /// A heading extracted from a Markdown document.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct OutlineItem {
        /// Heading level (`1`..=`6`).
        pub level: u8,
        /// Plain-text heading title (inline Markdown formatting stripped).
        pub title: String,
        /// Byte range in the source covering the heading block, when the
        /// Mordant parser records it.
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
    /// when `features.frontmatter` is enabled.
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
            let parser = config::build_parser(&features, false);
            let mut reader = BasicReader::new(source);
            let (arena, document_ref) = parser.parse(&mut reader);
            let mut items = Vec::new();
            collect_headings(&arena, document_ref, source, &mut items);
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
        out: &mut Vec<OutlineItem>,
    ) {
        if let KindData::Heading(heading) = arena[node_ref].kind_data() {
            let mut title = String::new();
            collect_heading_text(arena, node_ref, source, &mut title);
            out.push(OutlineItem {
                level: heading.level(),
                title: title.trim().to_string(),
                range: heading_range(arena, node_ref, source),
            });
            return;
        }
        let mut child = arena[node_ref].first_child();
        while let Some(child_ref) = child {
            collect_headings(arena, child_ref, source, out);
            child = arena[child_ref].next_sibling();
        }
    }

    fn collect_heading_text(arena: &Arena, node_ref: NodeRef, source: &str, out: &mut String) {
        for child_ref in arena[node_ref].children(arena) {
            match arena[child_ref].kind_data() {
                KindData::Text(text) => out.push_str(text.str(source)),
                KindData::CodeSpan(code) => out.push_str(&code.str(source)),
                // Markup is not plain title text; extension nodes (math,
                // footnotes) have no plain-text equivalent in this minimal
                // outline extractor.
                KindData::RawHtml(_) | KindData::Extension(_) => {}
                _ => collect_heading_text(arena, child_ref, source, out),
            }
        }
    }

    fn heading_range(arena: &Arena, node_ref: NodeRef, source: &str) -> Option<Range<usize>> {
        if let TypeData::Block(block) = arena[node_ref].type_data() {
            let segments = block.source();
            if let (Some(first), Some(last)) = (segments.first(), segments.last()) {
                let start = first.start();
                let end = last.stop();
                if start <= end
                    && end <= source.len()
                    && source.is_char_boundary(start)
                    && source.is_char_boundary(end)
                {
                    return Some(start..end);
                }
            }
        }
        arena[node_ref].pos().and_then(|pos| {
            if pos <= source.len() && source.is_char_boundary(pos) {
                let end = source[pos..]
                    .find('\n')
                    .map(|offset| pos + offset + 1)
                    .unwrap_or(source.len());
                Some(pos..end)
            } else {
                None
            }
        })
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
            let parser = config::build_parser(&features, false);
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
            let parser = config::build_parser(&features, false);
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

    use mordant::chunker::{BlockType, MarkdownChunker};
    use mordant::{Engine, Engines};

    use super::{HarnessError, HarnessErrorKind};
    use crate::config::MarkdownFeatures;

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

    fn map_kind(kind: BlockType) -> ChunkKind {
        match kind {
            BlockType::Heading => ChunkKind::Heading,
            BlockType::Paragraph => ChunkKind::Paragraph,
            BlockType::CodeBlock => ChunkKind::CodeBlock,
            BlockType::List => ChunkKind::List,
            BlockType::Table => ChunkKind::Table,
            BlockType::Blockquote => ChunkKind::Blockquote,
            BlockType::Diagram => ChunkKind::Diagram,
            BlockType::Other => ChunkKind::Other,
        }
    }

    /// A Lace-owned chunk extracted by [`chunk`].
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct MarkdownChunk {
        /// Raw block text without any heading prefix (trailing whitespace
        /// trimmed by Mordant's chunker).
        pub text: String,
        /// The chunk text prefixed with the current heading context, matching
        /// Mordant's `get_chunks_with_context` formatting.
        pub context_text: String,
        /// The most recent top-level heading before this chunk, if any.
        pub header: Option<String>,
        /// Block kind classified by Mordant's chunker.
        pub kind: ChunkKind,
        /// Byte range in the original source.
        pub range: Range<usize>,
    }

    /// Options for [`chunk`].
    #[non_exhaustive]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ChunkerOptions {
        /// Parser feature policy shared with HTML export / GPUI first
        /// iteration. Drives meta/footnotes/math parser extensions.
        ///
        /// Mordant's chunker always enables GFM table classification
        /// internally and does not apply GFM linkify/strikethrough/task-list
        /// extensions itself; those inline options do not affect top-level
        /// chunk boundaries here. Mermaid fences remain `CodeBlock` chunks
        /// unless the diagram engine is enabled inside Mordant (Lace leaves it
        /// off to match the native parser path).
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

    fn chunk_engines(features: &MarkdownFeatures) -> Engines {
        let mut engines = Engines::none();
        engines.set(Engine::Meta, features.frontmatter);
        engines.set(Engine::Footnotes, features.footnotes);
        engines.set(Engine::Math, features.math);
        engines
    }

    /// Split `source` into top-level bounded content chunks with heading
    /// context and source byte ranges.
    ///
    /// This wraps `mordant::chunker::MarkdownChunker::get_all_chunks`. Like
    /// Mordant's chunker, headings are treated as context (not yielded as
    /// body chunks) and non-content blocks such as thematic breaks or raw HTML
    /// blocks are skipped. An empty or malformed document returns `Ok` with an
    /// empty or partial chunk list; panics are caught as [`HarnessError`].
    pub fn chunk(
        source: &str,
        options: &ChunkerOptions,
    ) -> Result<Vec<MarkdownChunk>, HarnessError> {
        if crate::config::exceeds_block_nesting_depth(source) {
            return Err(HarnessError::new(
                HarnessErrorKind::Limit,
                format!(
                    "Markdown source exceeds the maximum supported block nesting depth of {}",
                    crate::config::MAX_BLOCK_NESTING_DEPTH
                ),
            ));
        }
        let engines = chunk_engines(&options.features);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut chunker = MarkdownChunker::with_engines(source.to_string(), engines);
            let raw_chunks = chunker.get_all_chunks();
            let mut header: Option<String> = None;
            let mut chunks = Vec::new();
            for raw in raw_chunks {
                if raw.block_type == BlockType::Heading {
                    header = Some(raw.text);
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
                    kind: map_kind(raw.block_type),
                    range: raw.start_offset..raw.end_offset,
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
