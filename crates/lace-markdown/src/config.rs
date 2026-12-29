//! Shared Markdown feature policy for export and headless harness helpers.
//!
//! These defaults mirror the GPUI first-iteration `MordantOptions` shipped by
//! `patches/gpui-base`: core CommonMark + GFM tables/task lists/strikethrough,
//! footnotes, YAML frontmatter and math are enabled; bare-URL GFM linkify is
//! disabled unless explicitly opted into. Deferred extensions (emoji,
//! definition lists, fenced divs, link attributes) are never enabled here.
//!
//! # Frontmatter eligibility
//!
//! Mordant's `meta` parser consumes everything from an opening `---` line to
//! EOF when no closing delimiter exists, which drops the rest of an unfinished
//! document. Lace therefore registers the `meta` parser extension only when
//! [`scan_frontmatter`] finds the same valid, *closed* candidate the native
//! GPUI adapter accepts:
//!
//! - the `---` opener must be on the first line at absolute byte 0;
//! - the opener line must end with `\n` (or `\r\n`), matching Mordant's
//!   `MetaParser` and `BasicReader`, which only split lines on LF: bare `\r`
//!   is not a frontmatter line terminator and is left to the ordinary
//!   CommonMark/parser behavior;
//! - the next line (trimmed) must look like YAML: it contains `:`, or starts
//!   with `- `, `|`, `>`, `---` or `...`; empty, whitespace-only and bare `---`
//!   lines are not frontmatter;
//! - a later line must start with `---` (the closing delimiter);
//! - no line may hold what Mordant's YAML parser (`yaml-peg` 1.0.9) loops
//!   forever or panics on: an unclosed quote, quotes inside a plain value, a
//!   quoted text over several lines, a backslash other than `\"`, or an
//!   undeclared `!tag!`.
//!
//! Unclosed frontmatter (`---` with no later closing line), empty frontmatter,
//! and non-YAML/degenerate/unsafe closed blocks are parsed as ordinary Markdown, so
//! the document body and headings are preserved. A closed, YAML-looking block
//! is consumed as frontmatter even if its YAML is syntactically invalid:
//! export may surface Mordant's synthetic YAML error comment (escaped under the
//! default raw HTML policy), while the body after the closing delimiter is
//! still rendered. Outline, lint and chunk skip the metadata node itself.
//! The behavior matches the native adapter's `scan_frontmatter` for streaming
//! (`open`) and closed metadata detection.

use std::ops::Range;

/// Parser features shared by HTML export and headless harness helpers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownFeatures {
    /// GFM tables, task list items and strikethrough.
    pub gfm: bool,
    /// GFM bare-URL / `www.` / email autolinking. Only effective when `gfm` is
    /// also true. When enabled, Lace allows only `http`, `https` and `mailto`.
    pub linkify: bool,
    /// PHP Markdown Extra footnotes (`[^label]` references and definitions).
    pub footnotes: bool,
    /// YAML frontmatter at the start of the document (`meta`).
    pub frontmatter: bool,
    /// Inline `$...$` and display `$$...$$` math.
    pub math: bool,
}

impl Default for MarkdownFeatures {
    fn default() -> Self {
        Self {
            gfm: true,
            linkify: false,
            footnotes: true,
            frontmatter: true,
            math: true,
        }
    }
}

impl MarkdownFeatures {
    /// Core CommonMark only: no GFM, footnotes, frontmatter or math.
    pub fn core_only() -> Self {
        Self {
            gfm: false,
            linkify: false,
            footnotes: false,
            frontmatter: false,
            math: false,
        }
    }

    pub fn with_gfm(mut self, enabled: bool) -> Self {
        self.gfm = enabled;
        self
    }

    pub fn with_linkify(mut self, enabled: bool) -> Self {
        self.linkify = enabled;
        self
    }

    pub fn with_footnotes(mut self, enabled: bool) -> Self {
        self.footnotes = enabled;
        self
    }

    pub fn with_frontmatter(mut self, enabled: bool) -> Self {
        self.frontmatter = enabled;
        self
    }

    pub fn with_math(mut self, enabled: bool) -> Self {
        self.math = enabled;
        self
    }
}

/// A closed YAML frontmatter candidate spanning the opening through closing
/// delimiter lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontmatterCandidate {
    /// Source byte range `0..closing_line_content_end` covering the opening
    /// line, YAML body and closing delimiter line (excluding the closing
    /// line's terminator).
    pub range: Range<usize>,
    /// Source byte range of the YAML body between the opening and closing
    /// delimiter lines.
    pub yaml: Range<usize>,
}

/// Result of scanning source for a YAML frontmatter candidate at byte 0.
///
/// Mirrors the native GPUI adapter's `scan_frontmatter` rules and is shared
/// with export, outline, lint and chunk parsing.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FrontmatterScan {
    /// Valid, YAML-looking and closed frontmatter candidate, if any.
    pub block: Option<FrontmatterCandidate>,
    /// True when the source begins with a frontmatter opener (`---` first
    /// line) that has not yet been closed, including `---` without a line
    /// ending. Streaming callers can use this to wait for more input; closed
    /// eligibility is [`Self::is_closed`].
    pub open: bool,
}

impl FrontmatterScan {
    /// Whether a closed, valid-looking frontmatter block may register
    /// Mordant's `meta` parser extension.
    pub fn is_closed(&self) -> bool {
        self.block.is_some()
    }
}

#[derive(Clone, Copy)]
struct FrontmatterLine {
    index: usize,
    start: usize,
    content_end: usize,
    end: usize,
}

/// Split `source` on LF only, matching published Mordant's `BasicReader`
/// line model. A `\r` immediately before `\n` is treated as part of the CRLF
/// terminator for content/range purposes, while a bare `\r` is ordinary line
/// content rather than a line break.
fn frontmatter_lines(source: &str) -> Vec<FrontmatterLine> {
    let bytes = source.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let content_end = if i > start && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            lines.push(FrontmatterLine {
                index,
                start,
                content_end,
                end: i + 1,
            });
            i += 1;
            start = i;
            index += 1;
        } else {
            i += 1;
        }
    }
    lines.push(FrontmatterLine {
        index,
        start,
        content_end: bytes.len(),
        end: bytes.len(),
    });
    lines
}

/// Scan `source` for a closed YAML frontmatter candidate at absolute byte 0.
///
/// Only [`FrontmatterScan::is_closed`] sources should register the `meta`
/// parser extension; unclosed or non-YAML input must be parsed as ordinary
/// Markdown so the body is preserved.
pub fn scan_frontmatter(source: &str) -> FrontmatterScan {
    let lines = frontmatter_lines(source);
    let first = lines[0];
    if first.start != 0 || !source[..first.content_end].starts_with("---") {
        return FrontmatterScan::default();
    }
    if first.end == first.content_end {
        // `---` without an LF line ending: could still become frontmatter when
        // the streamed newline and body arrive. Bare CR is not an LF, so a
        // CR-only prefix stays non-closed here just like Mordant's meta opener.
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
    // looks at the next LF-delimited line's trimmed text to avoid stealing
    // setext headings.
    let content_line = *lines
        .iter()
        .find(|line| line.start >= content_start)
        .unwrap_or(&lines[lines.len() - 1]);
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

    // Mordant's cont() closes on the first following LF-delimited line that
    // starts with `---`, including a line that starts with it on the first
    // content line. Such an empty frontmatter is not registered so its lines
    // are parsed normally rather than hidden.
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
            while bytes
                .get(j)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-')
            {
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

/// Convenience wrapper returning whether [`scan_frontmatter`] found a closed
/// candidate that may register Mordant's `meta` parser extension.
pub fn has_closed_frontmatter(source: &str) -> bool {
    scan_frontmatter(source).is_closed()
}

#[cfg(any(feature = "html-export", feature = "outline"))]
/// Conservative upper bound on repeated blockquote/list marker nesting in one
/// line. Exceeding it is rejected before calling Mordant so pathological
/// untrusted Markdown cannot exhaust the thread stack (a Rust stack overflow
/// cannot be caught by `catch_unwind`).
pub(crate) const MAX_BLOCK_NESTING_DEPTH: usize = 256;

/// Returns true when a non-code line starts with more than
/// [`MAX_BLOCK_NESTING_DEPTH`] consecutive blockquote/list markers.
#[cfg(any(feature = "html-export", feature = "outline"))]
pub(crate) fn exceeds_block_nesting_depth(source: &str) -> bool {
    let mut fence: Option<(u8, usize)> = None;
    for line in source.lines() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let fence_char = match trimmed.as_bytes().first() {
            Some(b'`') => Some(b'`'),
            Some(b'~') => Some(b'~'),
            _ => None,
        };
        if let Some((active_char, active_len)) = fence {
            if let Some(ch) = fence_char {
                if ch == active_char {
                    let run = trimmed.bytes().take_while(|&b| b == ch).count();
                    if run >= active_len {
                        fence = None;
                    }
                }
            }
            continue;
        }
        if let Some(ch) = fence_char {
            let run = trimmed.bytes().take_while(|&b| b == ch).count();
            if run >= 3 {
                fence = Some((ch, run));
                continue;
            }
        }

        let bytes = line.as_bytes();
        let mut index = 0usize;
        let mut depth = 0usize;
        while index < bytes.len() {
            while index < bytes.len() && matches!(bytes[index], b' ' | b'\t') {
                index += 1;
            }
            if index >= bytes.len() {
                break;
            }
            match bytes[index] {
                b'>' => {
                    depth += 1;
                    index += 1;
                }
                b'-' | b'*' | b'+'
                    if index + 1 < bytes.len() && matches!(bytes[index + 1], b' ' | b'\t') =>
                {
                    depth += 1;
                    index += 2;
                }
                _ => break,
            }
            if depth > MAX_BLOCK_NESTING_DEPTH {
                return true;
            }
        }
    }
    false
}

#[cfg(any(feature = "html-export", feature = "outline"))]
pub(crate) fn build_parser(
    features: &MarkdownFeatures,
    diagrams: bool,
    source: &str,
) -> mordant::parser::Parser {
    use mordant::parser;

    let features = features.clone();
    // Unclosed frontmatter must not register Meta: Mordant consumes through
    // EOF when the closing delimiter is missing, dropping the document body.
    let register_meta = features.frontmatter && has_closed_frontmatter(source);
    parser::Parser::with_extensions(
        parser::Options::default(),
        parser::parser_extension(move |p: &mut parser::Parser| {
            apply_parser_extensions(p, &features, diagrams, register_meta);
        }),
    )
}

#[cfg(any(feature = "html-export", feature = "outline"))]
fn apply_parser_extensions(
    p: &mut mordant::parser::Parser,
    features: &MarkdownFeatures,
    diagrams: bool,
    register_meta: bool,
) {
    use mordant::parser::{self, ParserExtension as _};

    if features.gfm {
        if features.linkify {
            // Explicit safe protocol allowlist for bare-URL GFM linkify,
            // matching the GPUI first-iteration policy.
            let mut gfm_options = parser::GfmOptions::default();
            gfm_options.linkify.allowed_protocols = vec![
                "http".to_string(),
                "https".to_string(),
                "mailto".to_string(),
            ];
            parser::gfm(gfm_options).apply(p);
        } else {
            // Mordant's GfmOptions cannot disable linkify through its public
            // API, so compose the individual GFM extensions when it is off.
            parser::gfm_table()
                .and(parser::gfm_strikethrough())
                .and(parser::gfm_task_list_item())
                .apply(p);
        }
    }
    if register_meta {
        mordant::meta::meta_parser_extension(mordant::meta::MetaParserOptions::default()).apply(p);
    }
    if features.footnotes {
        mordant::footnote::footnote_parser_extension().apply(p);
    }
    if features.math {
        mordant::math::math_parser_extension(mordant::math::MathParserOptions::default()).apply(p);
    }

    // The diagram parser extension is export-only and never registered in the
    // live GPUI parse path. `html-export` is the only Lace feature guaranteed
    // to compile Mordant's `diagram` feature for this helper.
    #[cfg(feature = "html-export")]
    {
        if diagrams {
            mordant::diagram::diagram_parser_extension(
                mordant::diagram::DiagramParserOptions::default(),
            )
            .apply(p);
        }
    }
    #[cfg(not(feature = "html-export"))]
    {
        let _ = diagrams;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_first_iteration_policy() {
        let features = MarkdownFeatures::default();
        assert!(features.gfm);
        assert!(!features.linkify);
        assert!(features.footnotes);
        assert!(features.frontmatter);
        assert!(features.math);
        assert!(!features.with_gfm(false).gfm);
    }

    #[test]
    fn core_only_disables_optional_features() {
        let features = MarkdownFeatures::core_only();
        assert!(!features.gfm);
        assert!(!features.linkify);
        assert!(!features.footnotes);
        assert!(!features.frontmatter);
        assert!(!features.math);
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
    fn scan_frontmatter_leaves_out_what_the_yaml_parser_hangs_on() {
        for doc in UNSAFE {
            assert_eq!(
                scan_frontmatter(doc),
                FrontmatterScan::default(),
                "accepted {doc:?}"
            );
        }
        for doc in [
            "---\ntitle: It's here\n---\n\nBody",
            "---\ntitle: \"a \\\"b\\\" c\"\n---\n\nBody",
            "---\ntitle: 'it''s'\n---\n\nBody",
            "---\ntitle: !!str hello\n---\n\nBody",
            "---\nitems:\n  - \"one\"\n  - 'two'\n---\n\nBody",
        ] {
            assert!(scan_frontmatter(doc).is_closed(), "refused {doc:?}");
        }
    }

    #[test]
    fn scan_frontmatter_accepts_only_closed_yaml_candidates() {
        let closed = scan_frontmatter("---\ntitle: Draft\n---\n\n# Body\n");
        assert!(closed.is_closed());
        assert!(!closed.open);
        let block = closed.block.expect("closed frontmatter candidate");
        assert_eq!(
            &"---\ntitle: Draft\n---\n\n# Body\n"[block.range.clone()],
            "---\ntitle: Draft\n---"
        );
        assert_eq!(
            &"---\ntitle: Draft\n---\n\n# Body\n"[block.yaml.clone()],
            "title: Draft\n"
        );

        let closed_crlf_source = "---\r\ntitle: Draft\r\n---\r\n# Body\r\n";
        let closed_crlf = scan_frontmatter(closed_crlf_source);
        assert!(closed_crlf.is_closed());
        let crlf_block = closed_crlf.block.unwrap();
        assert_eq!(
            &closed_crlf_source[crlf_block.range],
            "---\r\ntitle: Draft\r\n---"
        );

        // Unclosed frontmatter is "open", never closed.
        for source in [
            "---\ntitle: Draft\n\n# Body\n\nparagraph\n",
            "---",
            "---\n",
            "---\ntitle: Draft\n",
            "---\r\ntitle: Draft\r\n\r\n# Body\r\n",
        ] {
            let scan = scan_frontmatter(source);
            assert!(
                !scan.is_closed(),
                "expected no closed candidate for {source:?}"
            );
            assert!(scan.open, "expected open scan for {source:?}");
        }

        // Empty, non-YAML and degenerate closed blocks are not frontmatter.
        for source in [
            "---\n\n---\n# Body\n",
            "---\n---\n# Body\n",
            "---\nplain text\n---\n# Body\n",
            "---\n# Heading\n---\n",
            "not---\ntitle: Draft\n---\n",
            "---\ntitle: Draft\n",
        ] {
            let scan = scan_frontmatter(source);
            assert!(
                !scan.is_closed(),
                "expected no closed candidate for {source:?}: {scan:?}"
            );
        }

        // YAML-looking list/block scalars and partial delimiters.
        for source in [
            "---\n- item\n---\n",
            "---\n| block\n---\n",
            "---\n> quote\n---\n",
            "---\n...\n---\n",
            "---\ntitle: Draft\n--- extra\n",
        ] {
            assert!(
                scan_frontmatter(source).is_closed(),
                "expected closed candidate for {source:?}"
            );
        }

        // A head line that starts with `---` is treated as degenerate; like
        // the native adapter and Mordant's meta parser, longer dash runs whose
        // first bytes are `---` still open a candidate.
        assert!(!scan_frontmatter("--- foo\n---\n").is_closed());
        assert!(!has_closed_frontmatter("---\ntitle: Draft\n"));
        assert!(has_closed_frontmatter("----\ntitle: Draft\n---\n"));

        // Bare CR is not a frontmatter line terminator for published Mordant's
        // meta opener: the LF-only scanner must not claim a closed candidate.
        let bare_cr = "---\rtitle: Draft\r---\r\r# Body\r";
        let scan = scan_frontmatter(bare_cr);
        assert!(!scan.is_closed(), "{scan:?}");
        assert!(scan.block.is_none());

        // Mixed CR/CRLF where the closing delimiter is only preceded by a bare
        // CR (not at an LF-delimited line start) is likewise not closed.
        assert!(!scan_frontmatter("---\ntitle: Draft\r---\n").is_closed());
        assert!(!scan_frontmatter("---\r\ntitle: Draft\r---\r\n\r\n# Body\r\n").is_closed());

        // CRLF and mixed LF/CRLF delimiters with LF line starts remain valid.
        assert!(scan_frontmatter("---\ntitle: Draft\r\n---\n").is_closed());
        assert!(scan_frontmatter("---\r\ntitle: Draft\n---\r\n\r\n# Body\r\n").is_closed());
    }
}
