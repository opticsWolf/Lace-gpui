//! Lace-owned, bounded KaTeX rendering for HTML export.
//!
//! Published Mordant 0.12's math renderer extensions call an unbounded
//! process-global `render_math_cached` map. Export instead renders with one
//! shared `KatexContext` and Lace's own small FIFO-bounded cache plus source
//! and output size caps. Panics and parse errors become HTML-escaped error
//! spans rather than aborting the export.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use katex::{KatexContext, OutputFormat, Settings, StrictMode, StrictSetting, render_to_string};

/// Maximum accepted LaTeX source bytes for one export formula.
const MAX_EXPORT_MATH_SOURCE_BYTES: usize = 16 * 1024;
/// Maximum accepted rendered HTML/MathML bytes for one export formula.
const MAX_EXPORT_MATH_OUTPUT_BYTES: usize = 256 * 1024;
/// Maximum number of distinct rendered formulas retained process-wide by
/// export. Oldest entries are evicted first.
const MAX_EXPORT_MATH_CACHE_ENTRIES: usize = 64;

static KATEX_CONTEXT: LazyLock<KatexContext> = LazyLock::new(KatexContext::default);

#[derive(Default)]
struct MathCache {
    entries: HashMap<(bool, String), Arc<str>>,
    order: VecDeque<(bool, String)>,
}

impl MathCache {
    fn get(&self, key: &(bool, String)) -> Option<Arc<str>> {
        self.entries.get(key).cloned()
    }

    fn insert(&mut self, key: (bool, String), value: Arc<str>) {
        if self.entries.contains_key(&key) {
            return;
        }
        while self.entries.len() >= MAX_EXPORT_MATH_CACHE_ENTRIES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }
}

static MATH_CACHE: LazyLock<Mutex<MathCache>> = LazyLock::new(|| Mutex::new(MathCache::default()));

fn lock_math_cache() -> MutexGuard<'static, MathCache> {
    MATH_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Render one LaTeX expression to HTML + MathML (`OutputFormat::HtmlAndMathml`)
/// matching Mordant's default math output settings, with Lace-owned bounds.
pub(crate) fn render_math_html(latex: &str, display: bool) -> Arc<str> {
    if latex.len() > MAX_EXPORT_MATH_SOURCE_BYTES {
        return Arc::from(error_fallback(
            latex,
            "math expression exceeds export source size limit",
        ));
    }
    let key = (display, latex.to_owned());
    if let Some(hit) = lock_math_cache().get(&key) {
        return hit;
    }

    let markup = render_uncached(latex, display);
    if markup.len() > MAX_EXPORT_MATH_OUTPUT_BYTES {
        return Arc::from(error_fallback(
            latex,
            "math output exceeds export size limit",
        ));
    }
    let markup: Arc<str> = Arc::from(markup);
    let mut cache = lock_math_cache();
    if let Some(existing) = cache.get(&key) {
        return existing;
    }
    cache.insert(key, markup.clone());
    markup
}

fn render_uncached(latex: &str, display: bool) -> String {
    let rendered = catch_unwind(AssertUnwindSafe(|| {
        let settings = Settings::builder()
            .display_mode(display)
            .output(OutputFormat::HtmlAndMathml)
            .strict(StrictSetting::Mode(StrictMode::Warn))
            .build();
        render_to_string(&KATEX_CONTEXT, latex, &settings)
    }));
    match rendered {
        Ok(Ok(markup)) => markup,
        Ok(Err(error)) => error_fallback(latex, &error.to_string()),
        Err(_) => error_fallback(latex, "math rendering panicked"),
    }
}

fn error_fallback(latex: &str, message: &str) -> String {
    format!(
        "<span class=\"katex-error\" title=\"{}\">{}</span>",
        escape_html(message),
        escape_html(latex),
    )
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_inline_and_display_math_safely() {
        let inline = render_math_html("x^2", false);
        assert!(inline.contains("katex"), "{inline}");
        assert!(!inline.contains("katex-display"), "{inline}");

        let display = render_math_html("E = mc^2", true);
        assert!(display.contains("katex-display"), "{display}");

        let escaped = render_math_html("<script>alert(1)</script>", false);
        assert!(!escaped.contains("<script>"), "{escaped}");
        assert!(escaped.contains("&lt;script&gt;"), "{escaped}");

        let invalid = render_math_html(r"\unknowncommand{x}", false);
        assert!(invalid.contains("katex-error"), "{invalid}");
        assert!(!invalid.contains("<script>"), "{invalid}");
    }

    #[test]
    fn cache_evicts_oldest_entries_at_capacity() {
        let mut cache = MathCache::default();
        for index in 0..(MAX_EXPORT_MATH_CACHE_ENTRIES + 4) {
            let key = (false, format!("x_{index}"));
            cache.insert(key.clone(), Arc::from(format!("<span>{index}</span>")));
        }
        assert_eq!(cache.entries.len(), MAX_EXPORT_MATH_CACHE_ENTRIES);
        assert!(!cache.entries.contains_key(&(false, "x_0".to_string())));
        assert!(!cache.entries.contains_key(&(false, "x_3".to_string())));
        assert!(cache.entries.contains_key(&(false, "x_4".to_string())));
        assert!(
            cache
                .entries
                .contains_key(&(false, format!("x_{}", MAX_EXPORT_MATH_CACHE_ENTRIES + 3)))
        );
    }

    #[test]
    fn oversized_source_returns_escaped_fallback_without_caching() {
        let huge = "a".repeat(MAX_EXPORT_MATH_SOURCE_BYTES + 1);
        let markup = render_math_html(&huge, false);
        assert!(markup.contains("katex-error"), "{markup}");
        assert!(
            markup.contains("exceeds export source size limit"),
            "{markup}"
        );
    }
}
