//! Shared Markdown feature policy for export and headless harness helpers.
//!
//! These defaults mirror the GPUI first-iteration `MordantOptions` shipped by
//! `patches/gpui-base`: core CommonMark + GFM tables/task lists/strikethrough,
//! footnotes, YAML frontmatter and math are enabled; bare-URL GFM linkify is
//! disabled unless explicitly opted into. Deferred extensions (emoji,
//! definition lists, fenced divs, link attributes) are never enabled here.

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
pub(crate) fn build_parser(features: &MarkdownFeatures, diagrams: bool) -> mordant::parser::Parser {
    use mordant::parser;

    let features = features.clone();
    parser::Parser::with_extensions(
        parser::Options::default(),
        parser::parser_extension(move |p: &mut parser::Parser| {
            apply_parser_extensions(p, &features, diagrams);
        }),
    )
}

#[cfg(any(feature = "html-export", feature = "outline"))]
fn apply_parser_extensions(
    p: &mut mordant::parser::Parser,
    features: &MarkdownFeatures,
    diagrams: bool,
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
    if features.frontmatter {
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
}
