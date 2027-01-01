//! Lazy, cached Mermaid diagram presentation for `mermaid` fenced code blocks
//! (plan sections 6.3 and 11.3–11.5).
//!
//! Mermaid fences stay ordinary [`CodeBlock`]s in the parsed document. This
//! module installs a [`gpui_base::text::CodeBlockRenderer`] hook through
//! `TextView::code_block_renderer`:
//!
//! - while a fence is streaming/open (using the block's `fence_closed()`
//!   metadata, with a container-aware source fallback for blocks built without
//!   it) or is not language `mermaid`, the hook returns the built-in code block
//!   rendering untouched;
//! - once a `mermaid` fence is closed, a stable Diagram/Source card is shown;
//! - SVG rendering happens on GPUI's background executor (never synchronously
//!   in parse or render), keyed by source + full palette hash + renderer schema
//!   version, with a bounded LRU cache and a generation guard that drops stale
//!   results after source or theme changes;
//! - pending work is held in a bounded per-block coalescing queue; at most
//!   [`MAX_CONCURRENT_DIAGRAM_RENDERS`] background renders run at once, and
//!   dead or superseded requests are discarded before taking a render slot;
//! - the diagram is drawn directly as a GPUI SVG image
//!   (`ImageFormat::Svg`), with the source always available through the
//!   Diagram/Source toggle and Copy action. Invalid/oversized/panicking input
//!   falls back to the source plus a subtle inline error badge.
//!
//! Memory model: the global LRU stores a shared combined rendered payload
//! ([`RenderedDiagram`]: the SVG/error outcome plus the `Arc<Image>` built from
//! that SVG) per cache key, so every card for the same source+theme shares the
//! exact same outcome and image `Arc` constructed once per key rather than
//! copying SVG bytes into a per-card image. Cache byte accounting includes both
//! the stored outcome bytes and the shared image byte buffer, and each rendered
//! result is bounded: SVG output over [`MAX_DIAGRAM_SVG_BYTES`] becomes a
//! structured error/source fallback without retaining the huge SVG/image, and
//! error messages are truncated to [`MAX_DIAGRAM_ERROR_BYTES`].
//!
//! The configured LRU caps are not a cap on all live bytes: an actively
//! displayed card's keyed state retains its current shared `Arc<RenderedDiagram>`
//! outside the global LRU until its source/theme changes (which drops the old
//! reference) or the card is removed/hidden and GPUI drops its keyed state.
//! Thus live bytes are bounded by the active/retained cards (one payload per
//! card, each bounded per-result) plus the LRU's own entry/byte budgets. The
//! LRU evicts least-recently-used entries when its entry or byte budget is
//! exceeded (an oversized single entry is dropped rather than retained).
//!
//! No `resvg`/`tiny-skia` raster path is compiled here (`mordant-diagram-raster`
//! remains optional/deferred). No HTML wrapper or remote renderer is used.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};

use gpui_base::text::{CodeBlock, CodeBlockRenderContext};
use gpui_kit::component::theme::{ActiveTheme as _, Theme};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, ElementId, Entity, Image, ImageFormat,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, WeakEntity, Window, div, img,
    px,
};
use lace_markdown::theme::palette::SyntaxPalette;

use crate::theme::MarkdownPalette;

/// Schema/pipeline version mixed into [`DiagramCacheKey`].
///
/// Bump this when the renderer line, layout settings or theme derivation
/// change so cached SVG entries from the old pipeline are not reused.
pub const DIAGRAM_CACHE_SCHEMA_VERSION: u32 = 1;

/// Maximum number of entries retained in the process-wide diagram cache.
pub const MAX_DIAGRAM_CACHE_ENTRIES: usize = 64;

/// Maximum total accounted retained bytes (outcome text + shared SVG image
/// bytes) in the process-wide diagram cache.
pub const MAX_DIAGRAM_CACHE_BYTES: usize = 8 * 1024 * 1024;

/// Maximum SVG bytes accepted for one rendered Mermaid result.
///
/// A render producing a larger SVG is converted into a structured error/source
/// fallback before constructing an `Image`, so an oversized result is never
/// retained in the cache or in a card.
pub const MAX_DIAGRAM_SVG_BYTES: usize = 2 * 1024 * 1024;

/// Maximum retained bytes for one Mermaid error message.
///
/// Longer renderer/precheck error strings are truncated on a UTF-8 boundary
/// before being stored in the cache or shown on a card.
pub const MAX_DIAGRAM_ERROR_BYTES: usize = 1024;

/// Maximum number of Mermaid renders running at once.
///
/// A bounded pending queue feeds a small pool of foreground workers; each
/// worker runs at most one background CPU render at a time, so a document full
/// of diagrams cannot saturate every background worker and no detached timer
/// pollers are created per request.
pub const MAX_CONCURRENT_DIAGRAM_RENDERS: usize = 2;

/// Maximum number of pending (not yet started) diagram renders retained in the
/// process-wide queue.
///
/// Newer requests for the same block entity coalesce with/replace older queued
/// work. When the queue is full, a new request is rejected and its block state
/// is reset so a later frame can retry; pending work therefore cannot grow
/// without bound under document history or theme churn.
pub const MAX_PENDING_DIAGRAM_RENDERS: usize = 64;

const RENDER_PIPELINE_ID: &str = "mermaid-rs-renderer 0.3 / default-layout";

/// One render outcome: `Ok(svg)` or a human-readable error message.
pub type DiagramOutcome = Result<String, String>;

/// Cache key for a rendered Mermaid SVG.
///
/// Hashes the Mermaid source, the complete active [`SyntaxPalette`] (so theme
/// or syntax override changes invalidate entries), and
/// [`DIAGRAM_CACHE_SCHEMA_VERSION`] / the renderer pipeline identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiagramCacheKey {
    source_hash: u64,
    palette_hash: u64,
    renderer_version: u32,
}

impl DiagramCacheKey {
    pub fn new(source: &str, palette: &SyntaxPalette) -> Self {
        let mut source_hasher = DefaultHasher::new();
        DIAGRAM_CACHE_SCHEMA_VERSION.hash(&mut source_hasher);
        RENDER_PIPELINE_ID.hash(&mut source_hasher);
        source.hash(&mut source_hasher);

        let mut palette_hasher = DefaultHasher::new();
        DIAGRAM_CACHE_SCHEMA_VERSION.hash(&mut palette_hasher);
        RENDER_PIPELINE_ID.hash(&mut palette_hasher);
        palette.hash(&mut palette_hasher);

        Self {
            source_hash: source_hasher.finish(),
            palette_hash: palette_hasher.finish(),
            renderer_version: DIAGRAM_CACHE_SCHEMA_VERSION,
        }
    }

    pub fn source_hash(&self) -> u64 {
        self.source_hash
    }

    pub fn palette_hash(&self) -> u64 {
        self.palette_hash
    }

    pub fn renderer_version(&self) -> u32 {
        self.renderer_version
    }
}

/// Combined rendered payload cached and shared by reference per diagram key.
///
/// Contains the (capped) SVG/error outcome and the `Arc<Image>` decoded from
/// that SVG. Cards hold an `Arc<RenderedDiagram>` rather than copying the SVG
/// bytes into their own image/outcome, so duplicate cards and cache reuse
/// share both the outcome and the exact same image allocation.
#[derive(Debug)]
pub(crate) struct RenderedDiagram {
    pub(crate) outcome: DiagramOutcome,
    pub(crate) image: Option<Arc<Image>>,
    /// The drawing's own size, for a box that fits it at any width.
    size: Option<(f32, f32)>,
    bytes: usize,
}

/// The size an SVG's `viewBox` states.
fn view_size(svg: &str) -> Option<(f32, f32)> {
    let tag = &svg[svg.find("<svg")?..];
    let tag = &tag[..tag.find('>')?];
    let value = tag.split_once("viewBox=\"")?.1.split('"').next()?;
    let mut sides = value
        .split([' ', ','])
        .filter(|part| !part.is_empty())
        .skip(2)
        .map(|part| part.parse::<f32>().ok().filter(|side| side.is_finite() && *side > 0.));
    Some((sides.next()??, sides.next()??))
}

impl RenderedDiagram {
    /// Normalize raw renderer/precheck outcome under the per-result caps and
    /// build the shared image once for accepted SVG output.
    fn from_outcome(outcome: DiagramOutcome) -> Self {
        let outcome = normalize_diagram_outcome(outcome);
        let image = match &outcome {
            Ok(svg) => Some(Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                svg.as_bytes().to_vec(),
            ))),
            Err(_) => None,
        };
        let size = outcome.as_ref().ok().and_then(|svg| view_size(svg));
        let outcome_bytes = match &outcome {
            Ok(svg) => svg.len(),
            Err(message) => message.len(),
        };
        let image_bytes = image
            .as_ref()
            .map(|image| image.bytes.len())
            .unwrap_or(0);
        Self {
            outcome,
            image,
            size,
            bytes: outcome_bytes.saturating_add(image_bytes),
        }
    }

    fn retained_bytes(&self) -> usize {
        self.bytes
    }
}

fn truncate_utf8(message: &str, max_bytes: usize) -> String {
    if message.len() <= max_bytes {
        return message.to_owned();
    }
    if max_bytes == 0 {
        return String::new();
    }
    const ELLIPSIS: &str = "\u{2026}";
    if max_bytes < ELLIPSIS.len() {
        return ".".repeat(max_bytes);
    }
    let budget = max_bytes - ELLIPSIS.len();
    let mut end = budget.min(message.len());
    while end > 0 && !message.is_char_boundary(end) {
        end -= 1;
    }
    let mut truncated = String::with_capacity(end + ELLIPSIS.len());
    truncated.push_str(&message[..end]);
    truncated.push_str(ELLIPSIS);
    truncated
}

/// Apply the per-result SVG size cap and error-message length cap.
fn normalize_diagram_outcome(outcome: DiagramOutcome) -> DiagramOutcome {
    match outcome {
        Ok(svg) if svg.len() > MAX_DIAGRAM_SVG_BYTES => Err(format!(
            "Mermaid diagram output is {} bytes, exceeding the {} byte limit",
            svg.len(),
            MAX_DIAGRAM_SVG_BYTES
        )),
        Ok(svg) => Ok(svg),
        Err(message) => Err(truncate_utf8(&message, MAX_DIAGRAM_ERROR_BYTES)),
    }
}

#[derive(Debug)]
struct CacheEntry {
    last_used: u64,
    rendered: Arc<RenderedDiagram>,
}

impl CacheEntry {
    fn bytes(&self) -> usize {
        self.rendered.retained_bytes()
    }
}

/// Bounded least-recently-used cache of rendered diagram results.
///
/// Entries store a combined [`RenderedDiagram`] (outcome + shared image) and
/// account for both outcome and image bytes in [`Self::total_bytes`].
#[derive(Debug)]
pub struct DiagramCache {
    entries: HashMap<DiagramCacheKey, CacheEntry>,
    tick: u64,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl Default for DiagramCache {
    fn default() -> Self {
        Self::new(MAX_DIAGRAM_CACHE_ENTRIES, MAX_DIAGRAM_CACHE_BYTES)
    }
}

impl DiagramCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            tick: 0,
            total_bytes: 0,
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
        }
    }

    /// Look up a rendered outcome, cloning the SVG/error string for external
    /// callers.
    ///
    /// Internal GPUI paths use [`Self::get_rendered`] so the combined outcome
    /// and shared `Arc<Image>` are passed by cheap `Arc` clone without copying.
    pub fn get(&mut self, key: &DiagramCacheKey) -> Option<DiagramOutcome> {
        self.get_rendered(key).map(|rendered| rendered.outcome.clone())
    }

    pub(crate) fn get_rendered(
        &mut self,
        key: &DiagramCacheKey,
    ) -> Option<Arc<RenderedDiagram>> {
        self.tick = self.tick.wrapping_add(1);
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.tick;
        Some(entry.rendered.clone())
    }

    pub fn insert(&mut self, key: DiagramCacheKey, result: DiagramOutcome) {
        self.insert_rendered(key, Arc::new(RenderedDiagram::from_outcome(result)));
    }

    pub(crate) fn insert_rendered(
        &mut self,
        key: DiagramCacheKey,
        rendered: Arc<RenderedDiagram>,
    ) {
        self.tick = self.tick.wrapping_add(1);
        let new_bytes = rendered.retained_bytes();
        let entry = CacheEntry {
            last_used: self.tick,
            rendered,
        };
        if let Some(previous) = self.entries.insert(key, entry) {
            self.total_bytes = self.total_bytes.saturating_sub(previous.bytes());
        }
        self.total_bytes = self.total_bytes.saturating_add(new_bytes);

        while self.entries.len() > self.max_entries || self.total_bytes > self.max_bytes {
            let Some(oldest_key) = self
                .entries
                .iter()
                .filter(|(candidate, _)| **candidate != key || self.max_entries == 0)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(candidate, _)| *candidate)
            else {
                // Only the just-inserted entry remains and exceeds the byte
                // budget on its own: drop it rather than retain an unbounded
                // oversized value.
                if let Some(removed) = self.entries.remove(&key) {
                    self.total_bytes = self.total_bytes.saturating_sub(removed.bytes());
                }
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes());
            }
            if self.entries.len() == 1 && self.total_bytes > self.max_bytes {
                if let Some(removed) = self.entries.remove(&key) {
                    self.total_bytes = self.total_bytes.saturating_sub(removed.bytes());
                }
                break;
            }
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
        self.tick = 0;
    }
}

static DIAGRAM_CACHE: LazyLock<Mutex<DiagramCache>> =
    LazyLock::new(|| Mutex::new(DiagramCache::default()));

fn cache_lock() -> std::sync::MutexGuard<'static, DiagramCache> {
    DIAGRAM_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn global_cache_get(key: &DiagramCacheKey) -> Option<Arc<RenderedDiagram>> {
    cache_lock().get_rendered(key)
}

fn global_cache_insert_rendered(key: DiagramCacheKey, rendered: Arc<RenderedDiagram>) {
    cache_lock().insert_rendered(key, rendered);
}

/// Clear the process-wide Mermaid SVG cache.
///
/// Useful for explicit memory cleanup and tests; normal theme/source changes
/// invalidate entries through the key without clearing unrelated entries.
/// Cards currently displayed keep their own shared payload `Arc` until their
/// key/source changes or the card is removed, so clearing the cache does not
/// retroactively grab live card payloads.
pub fn clear_diagram_cache() {
    cache_lock().clear();
}

/// Recover the canonical [`SyntaxPalette`] from the active GPUI theme's
/// installed `HighlightTheme` (Lace installs its derived theme there).
///
/// Falls back to [`SyntaxPalette::default`] only if the installed theme cannot
/// be represented in the shared Zed/GPUI JSON model.
pub fn syntax_palette_for_theme(theme: &Theme) -> SyntaxPalette {
    serde_json::to_value(&*theme.highlight_theme)
        .ok()
        .and_then(|value| {
            lace_markdown::theme::zed::highlight_theme_from_json_value(&value).ok()
        })
        .map(|highlight_theme| highlight_theme.to_palette())
        .unwrap_or_default()
}

/// Whether a fenced code block's language string selects Mermaid.
///
/// ASCII case-insensitive after trimming surrounding whitespace.
pub fn is_mermaid_language(lang: &str) -> bool {
    lang.trim().eq_ignore_ascii_case("mermaid")
}

fn fence_opening(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let fence = *bytes.first()?;
    if fence != b'`' && fence != b'~' {
        return None;
    }
    let run = bytes.iter().take_while(|byte| **byte == fence).count();
    (run >= 3).then_some((fence as char, run))
}

fn is_closing_fence(line: &str, fence: char, opening_run: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return false;
    }
    let bytes = trimmed.as_bytes();
    let run = bytes
        .iter()
        .take_while(|byte| **byte == fence as u8)
        .count();
    run >= opening_run
        && bytes[run..]
            .iter()
            .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
}

/// Split a fence snippet into lines, accepting LF, CRLF and bare CR endings.
fn fence_lines(snippet: &str) -> Vec<&str> {
    let bytes = snippet.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                lines.push(&snippet[start..index]);
                if bytes.get(index + 1) == Some(&b'\n') {
                    index += 2;
                } else {
                    index += 1;
                }
                start = index;
            }
            b'\n' => {
                lines.push(&snippet[start..index]);
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }
    if start < snippet.len() {
        lines.push(&snippet[start..]);
    }
    lines
}

/// Width of a CommonMark list marker plus the whitespace that follows it.
fn list_marker_width(line: &str) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let marker_len = match bytes.first().copied()? {
        b'-' | b'+' | b'*' => 1,
        b'0'..=b'9' => {
            let mut digits = 0;
            while digits < 9 && bytes.get(digits).is_some_and(|byte| byte.is_ascii_digit()) {
                digits += 1;
            }
            if matches!(bytes.get(digits), Some(b'.' | b')')) {
                digits + 1
            } else {
                return None;
            }
        }
        _ => return None,
    };
    let mut whitespace = 0;
    while bytes
        .get(marker_len + whitespace)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t'))
    {
        whitespace += 1;
    }
    if whitespace == 0 {
        return None;
    }
    Some((marker_len, whitespace))
}

#[derive(Clone, Copy, Debug)]
struct FenceSpec {
    fence: char,
    run: usize,
    quote_depth: usize,
    list_content_indent: usize,
}

/// Parse the opening line of a fence snippet, including blockquote/list
/// container prefixes as written in source.
fn parse_fence_spec(line: &str) -> Option<FenceSpec> {
    let mut rest = line;
    let mut quote_depth = 0;
    loop {
        let trimmed = rest.trim_start_matches(' ');
        let leading = rest.len() - trimmed.len();
        if leading <= 3 && trimmed.starts_with('>') {
            quote_depth += 1;
            let after = &trimmed[1..];
            rest = after
                .strip_prefix(' ')
                .or_else(|| after.strip_prefix('\t'))
                .unwrap_or(after);
        } else {
            break;
        }
    }

    let mut list_content_indent = 0;
    let after_marker = {
        let trimmed = rest.trim_start_matches(' ');
        let leading = rest.len() - trimmed.len();
        if leading <= 3
            && let Some((marker_len, whitespace)) = list_marker_width(trimmed)
        {
            list_content_indent = leading + marker_len + whitespace;
            Some(&trimmed[marker_len + whitespace..])
        } else {
            None
        }
    };
    let fence_rest = after_marker.unwrap_or(rest);
    let (fence, run) = fence_opening(fence_rest)?;
    Some(FenceSpec {
        fence,
        run,
        quote_depth,
        list_content_indent,
    })
}

/// Strip the opening line's container prefix from a candidate line.
///
/// Returns `None` when the line left the container (a missing blockquote
/// marker, a new list item, or insufficient list indentation), which prevents a
/// following sibling block from being mistaken for this fence's closing line.
fn strip_container_for_match<'a>(line: &'a str, spec: &FenceSpec) -> Option<&'a str> {
    if line.trim().is_empty() {
        return (spec.quote_depth == 0).then_some("");
    }
    let mut rest = line;
    for _ in 0..spec.quote_depth {
        let trimmed = rest.trim_start_matches(' ');
        let leading = rest.len() - trimmed.len();
        if leading > 3 || !trimmed.starts_with('>') {
            return None;
        }
        let after = &trimmed[1..];
        rest = after
            .strip_prefix(' ')
            .or_else(|| after.strip_prefix('\t'))
            .unwrap_or(after);
    }
    if spec.list_content_indent > 0 {
        let trimmed = rest.trim_start_matches(' ');
        if list_marker_width(trimmed).is_some() {
            return None;
        }
        let spaces = rest.len() - trimmed.len();
        if spaces < spec.list_content_indent {
            return None;
        }
        rest = &rest[spec.list_content_indent..];
    }
    Some(rest)
}

/// Whether `snippet` is a fenced code block whose closing fence is present.
///
/// `snippet` is the block's full source range (opening fence through closing
/// fence, or through the end of the source while streaming). Tilde and
/// backtick fences, CommonMark's up-to-three-space indentation and closing runs
/// at least as long as the opening run are recognized. Container prefixes as
/// written in source (blockquote `>` markers and list indentation) are
/// stripped before matching, and scanning stops when a line leaves the opening
/// container so a following sibling line cannot close the fence. Unclosed
/// streams return `false`, keeping them in source mode.
pub fn is_closed_fence_source(snippet: &str) -> bool {
    let mut lines = fence_lines(snippet).into_iter();
    let Some(opening_line) = lines.next() else {
        return false;
    };
    let Some(spec) = parse_fence_spec(opening_line) else {
        return false;
    };
    for line in lines {
        let Some(rest) = strip_container_for_match(line, &spec) else {
            return false;
        };
        if is_closing_fence(rest, spec.fence, spec.run) {
            return true;
        }
    }
    false
}

/// Whether `block` is a closed Mermaid fenced code block in `source`.
///
/// `CodeBlock::fence_closed()` is authoritative when the block carries closure
/// metadata (`Some(true)` / `Some(false)`). Blocks built without that metadata
/// (`None`, such as native/built blocks) fall back to scanning the block's
/// source range with [`is_closed_fence_source`].
pub fn is_closed_mermaid_block(block: &CodeBlock, source: &str) -> bool {
    let Some(lang) = block.lang() else {
        return false;
    };
    if !is_mermaid_language(&lang) {
        return false;
    }
    match block.fence_closed() {
        Some(closed) => closed,
        None => {
            let Some(range) = block.source_range() else {
                return false;
            };
            source
                .get(range)
                .is_some_and(is_closed_fence_source)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DiagramMode {
    #[default]
    Diagram,
    Source,
}

struct PendingRender {
    key: DiagramCacheKey,
    generation: u64,
    source: Arc<str>,
    palette: Arc<SyntaxPalette>,
}

#[derive(Clone, Debug, Default)]
struct DiagramSnapshot {
    mode: DiagramMode,
    rendered: Option<Arc<RenderedDiagram>>,
    pending: bool,
}

#[derive(Default)]
struct DiagramBlockState {
    input_key: Option<DiagramCacheKey>,
    generation: u64,
    in_flight: Option<(u64, DiagramCacheKey)>,
    rendered: Option<Arc<RenderedDiagram>>,
    mode: DiagramMode,
}

impl DiagramBlockState {
    fn new() -> Self {
        Self::default()
    }

    /// Synchronize the state with the current source/theme key.
    ///
    /// Returns a request to render in the background only when the key is not
    /// cached, not already pending, and changed since the last frame. A new key
    /// bumps the generation so older tasks are discarded when they finish and
    /// drops the previous shared payload reference promptly. Empty or oversized
    /// sources become immediate bounded error results without a request; the
    /// caller caches that error.
    fn sync_input(
        &mut self,
        key: DiagramCacheKey,
        source: &str,
        palette: &SyntaxPalette,
        cached: Option<Arc<RenderedDiagram>>,
    ) -> Option<PendingRender> {
        if self.input_key == Some(key) {
            if self.rendered.is_some() {
                return None;
            }
            if self.in_flight == Some((self.generation, key)) {
                return None;
            }
            if let Some(cached) = cached {
                self.set_result(cached);
                return None;
            }
        } else {
            self.input_key = Some(key);
            self.generation = self.generation.wrapping_add(1);
            self.in_flight = None;
            self.rendered = None;
            if let Some(cached) = cached {
                self.set_result(cached);
                return None;
            }
        }

        if let Err(error) = precheck_mermaid_source(source) {
            self.in_flight = None;
            self.set_result(Arc::new(RenderedDiagram::from_outcome(Err(error))));
            return None;
        }

        self.in_flight = Some((self.generation, key));
        Some(PendingRender {
            key,
            generation: self.generation,
            source: Arc::from(source),
            palette: Arc::new(palette.clone()),
        })
    }

    fn set_result(&mut self, rendered: Arc<RenderedDiagram>) {
        self.rendered = Some(rendered);
    }

    fn cancel_pending(&mut self, generation: u64, key: DiagramCacheKey) {
        if self.generation == generation && self.in_flight == Some((generation, key)) {
            self.in_flight = None;
        }
    }

    /// Whether `(generation, key)` is still the request this block is waiting
    /// for. Used by the queue worker to drop superseded work before rendering.
    fn is_current(&self, generation: u64, key: DiagramCacheKey) -> bool {
        self.input_key == Some(key)
            && self.generation == generation
            && self.in_flight == Some((generation, key))
    }

    /// Apply a background result only if it still matches the generation and
    /// key currently displayed. Returns whether the state changed.
    fn apply_result(
        &mut self,
        generation: u64,
        key: DiagramCacheKey,
        rendered: Arc<RenderedDiagram>,
    ) -> bool {
        if self.input_key != Some(key) || self.generation != generation {
            return false;
        }
        self.in_flight = None;
        self.set_result(rendered);
        true
    }

    fn snapshot(&self) -> DiagramSnapshot {
        DiagramSnapshot {
            mode: self.mode,
            rendered: self.rendered.clone(),
            pending: self.in_flight.is_some() && self.rendered.is_none(),
        }
    }

    fn set_mode(&mut self, mode: DiagramMode) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        true
    }
}

fn precheck_mermaid_source(source: &str) -> Result<(), String> {
    let options = lace_markdown::mermaid::MermaidRenderOptions::default();
    if source.trim().is_empty() {
        return Err("Mermaid source is empty".to_owned());
    }
    if source.len() > options.max_source_bytes {
        return Err(format!(
            "Mermaid source is {} bytes, exceeding the {} byte limit",
            source.len(),
            options.max_source_bytes
        ));
    }
    Ok(())
}

fn render_diagram_outcome(source: &str, palette: &SyntaxPalette) -> DiagramOutcome {
    normalize_diagram_outcome(
        lace_markdown::mermaid::render_svg(source, palette).map_err(|error| error.to_string()),
    )
}

#[derive(Clone)]
struct QueuedRender {
    entity: WeakEntity<DiagramBlockState>,
    key: DiagramCacheKey,
    generation: u64,
    source: Arc<str>,
    palette: Arc<SyntaxPalette>,
}

impl QueuedRender {
    fn from_pending(entity: WeakEntity<DiagramBlockState>, request: PendingRender) -> Self {
        Self {
            entity,
            key: request.key,
            generation: request.generation,
            source: request.source,
            palette: request.palette,
        }
    }
}

/// Bounded pending-render queue with per-block-entity coalescing.
///
/// Kept as a standalone structure so coalescing, saturation, dead-entry and
/// superseded-entry behaviour can be unit tested without a GPUI app.
struct DiagramQueue {
    pending: VecDeque<QueuedRender>,
    max_pending: usize,
}

impl Default for DiagramQueue {
    fn default() -> Self {
        Self::new(MAX_PENDING_DIAGRAM_RENDERS)
    }
}

impl DiagramQueue {
    fn new(max_pending: usize) -> Self {
        Self {
            pending: VecDeque::new(),
            max_pending: max_pending.max(1),
        }
    }

    fn len(&self) -> usize {
        self.pending.len()
    }

    /// Enqueue `request`, replacing any older queued request for the same block
    /// entity. Returns `false` when the queue is at its pending bound.
    fn enqueue(&mut self, request: QueuedRender) -> bool {
        let entity_id = request.entity.entity_id();
        self.pending
            .retain(|queued| queued.entity.entity_id() != entity_id);
        if self.pending.len() >= self.max_pending {
            return false;
        }
        self.pending.push_back(request);
        true
    }

    fn purge_dead(&mut self) {
        self.pending.retain(|queued| queued.entity.is_upgradable());
    }

    /// Pop the next request accepted by `is_live`, discarding dead or
    /// superseded entries before they can take a render slot.
    fn pop_next(&mut self, mut is_live: impl FnMut(&QueuedRender) -> bool) -> Option<QueuedRender> {
        while let Some(request) = self.pending.pop_front() {
            if is_live(&request) {
                return Some(request);
            }
        }
        None
    }
}

#[derive(Default)]
struct DiagramScheduler {
    queue: DiagramQueue,
    active_workers: usize,
}

impl gpui_kit::Global for DiagramScheduler {}

/// Enqueue a render request and ensure enough bounded workers are running.
///
/// The queue lives in GPUI's per-app global state so separate windows/apps
/// never share entity handles or worker counts. Returns `false` if the pending
/// queue is full; the caller resets the block's in-flight marker so a later
/// frame can retry.
fn enqueue_diagram_render(
    entity: WeakEntity<DiagramBlockState>,
    request: PendingRender,
    cx: &mut App,
) -> bool {
    let queued = QueuedRender::from_pending(entity, request);
    let workers_to_spawn = {
        let scheduler = cx.default_global::<DiagramScheduler>();
        scheduler.queue.purge_dead();
        if !scheduler.queue.enqueue(queued) {
            return false;
        }
        let desired = scheduler
            .queue
            .len()
            .min(MAX_CONCURRENT_DIAGRAM_RENDERS)
            .max(1);
        let spawn_count = desired.saturating_sub(scheduler.active_workers);
        scheduler.active_workers += spawn_count;
        spawn_count
    };

    for _ in 0..workers_to_spawn {
        cx.spawn(async move |cx| loop {
            let Some(request) = cx.update(|cx| {
                let scheduler = cx.default_global::<DiagramScheduler>();
                match scheduler
                    .queue
                    .pop_next(|queued| queued.entity.is_upgradable())
                {
                    Some(request) => Some(request),
                    None => {
                        scheduler.active_workers =
                            scheduler.active_workers.saturating_sub(1);
                        None
                    }
                }
            }) else {
                return;
            };

            // Drop superseded/dead work before taking a render slot.
            let still_current = cx.update(|cx| {
                request
                    .entity
                    .read_with(&*cx, |state, _| {
                        state.is_current(request.generation, request.key)
                    })
                    .unwrap_or(false)
            });
            if !still_current {
                continue;
            }

            if let Some(cached) = global_cache_get(&request.key) {
                let _ = request.entity.update(cx, |state, cx| {
                    if state.apply_result(request.generation, request.key, cached) {
                        cx.notify();
                    }
                });
                continue;
            }

            let source = request.source.clone();
            let palette = request.palette.clone();
            let outcome = cx
                .background_executor()
                .spawn(async move { render_diagram_outcome(&source, &palette) })
                .await;
            // Re-check the cache after rendering: if another worker filled the
            // same key while this render ran, share its combined payload so all
            // cards for the key reference the exact same outcome/image `Arc`.
            let rendered = if let Some(cached) = global_cache_get(&request.key) {
                cached
            } else {
                let rendered = Arc::new(RenderedDiagram::from_outcome(outcome));
                global_cache_insert_rendered(request.key, rendered.clone());
                rendered
            };
            let _ = request.entity.update(cx, |state, cx| {
                if state.apply_result(request.generation, request.key, rendered) {
                    cx.notify();
                }
            });
        })
        .detach();
    }
    true
}

fn hash_block_identity(span_start: usize, key: &DiagramCacheKey) -> u64 {
    let mut hasher = DefaultHasher::new();
    span_start.hash(&mut hasher);
    key.hash(&mut hasher);
    hasher.finish()
}

/// `TextView::code_block_renderer` hook for Mermaid fences.
///
/// Non-Mermaid blocks and open (streaming) fences get the built-in code block
/// rendering unchanged. Closed Mermaid fences get the cached Diagram/Source
/// card; the callback itself never runs the renderer synchronously.
pub fn render_mermaid_code_block(
    block: &CodeBlock,
    context: CodeBlockRenderContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(lang) = block.lang() else {
        return context.into_default();
    };
    if !is_mermaid_language(&lang) {
        return context.into_default();
    }
    // `fence_closed()` is authoritative when present: streaming/open fences
    // stay in code mode until the closing fence is in the parsed document.
    if block.fence_closed() == Some(false) {
        return context.into_default();
    }
    let Some(source_range) = context.source_range() else {
        return context.into_default();
    };
    if block.fence_closed().is_none() {
        let Some(snippet) = context.source_snippet() else {
            return context.into_default();
        };
        if !is_closed_fence_source(snippet) {
            return context.into_default();
        }
    }

    let theme = cx.theme();
    let palette = MarkdownPalette::from_theme(theme);
    let subtle_error = palette.subtle_error(theme);
    let syntax_palette = syntax_palette_for_theme(theme);

    let source = block.code().to_string();
    let key = DiagramCacheKey::new(&source, &syntax_palette);
    let block_id = hash_block_identity(source_range.start, &key);
    let state_key = ElementId::Name(
        format!(
            "lace-mermaid-diagram-state-{:016x}-{:016x}",
            source_range.start, key.source_hash
        )
        .into(),
    );
    let state_entity: Entity<DiagramBlockState> =
        window.use_keyed_state(state_key, cx, |_, _| DiagramBlockState::new());

    let mut cached = global_cache_get(&key);
    if cached.is_none()
        && let Err(error) = precheck_mermaid_source(&source)
    {
        let shared = Arc::new(RenderedDiagram::from_outcome(Err(error)));
        global_cache_insert_rendered(key, shared.clone());
        cached = Some(shared);
    }
    let mut pending = None;
    let mut snapshot = state_entity.update(cx, |state, _| {
        pending = state.sync_input(key, &source, &syntax_palette, cached);
        state.snapshot()
    });
    if let Some(request) = pending {
        let generation = request.generation;
        let request_key = request.key;
        if !enqueue_diagram_render(state_entity.downgrade(), request, cx) {
            snapshot = state_entity.update(cx, |state, _| {
                state.cancel_pending(generation, request_key);
                state.snapshot()
            });
        }
    }

    let default_element = context.into_default();
    let error = snapshot
        .rendered
        .as_deref()
        .and_then(|rendered| rendered.outcome.as_ref().err());
    let image = snapshot
        .rendered
        .as_deref()
        .and_then(|rendered| rendered.image.clone());
    let show_diagram = snapshot.mode == DiagramMode::Diagram && image.is_some();

    let body: AnyElement = if show_diagram {
        let image = image.expect("checked above");
        let size = snapshot.rendered.as_deref().and_then(|rendered| rendered.size);
        // A picture that is only narrowed keeps its height, and stands in an
        // empty box. One that knows its proportions shrinks whole.
        let drawing = match size {
            Some((width, height)) => {
                let scale = (720. / width).min(480. / height).min(1.);
                div()
                    .w_full()
                    .max_w(px(width * scale))
                    .aspect_ratio(width / height)
                    .child(img(image).size_full().object_fit(ObjectFit::Contain))
                    .into_any_element()
            }
            None => img(image)
                .max_w(px(720.))
                .max_h(px(480.))
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        };
        div()
            .id(ElementId::Name(
                format!("lace-mermaid-diagram-image-{block_id:016x}").into(),
            ))
            .debug_selector(|| "lace-mermaid-diagram-image".into())
            .role(Role::Image)
            .aria_label("Mermaid diagram")
            .w_full()
            .flex()
            .justify_center()
            .items_start()
            .overflow_hidden()
            .px(px(12.))
            .py(px(12.))
            .child(drawing)
            .into_any_element()
    } else {
        default_element
    };

    let toggle_button = |label: &'static str,
                         suffix: &'static str,
                         active: bool,
                         mode: DiagramMode| {
        let hover_bg = palette.foreground.opacity(0.08);
        div()
            .id(ElementId::Name(
                format!("lace-mermaid-{suffix}-{block_id:016x}").into(),
            ))
            .debug_selector(move || format!("lace-mermaid-{suffix}"))
            .cursor_pointer()
            .px(px(6.))
            .py(px(2.))
            .rounded(palette.radius_small)
            .border_1()
            .border_color(if active {
                palette.link
            } else {
                palette.border
            })
            .bg(if active {
                palette.link.opacity(0.16)
            } else {
                palette.code_background
            })
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(if active {
                palette.foreground
            } else {
                palette.muted_foreground
            })
            .hover(move |style| style.bg(hover_bg))
            .on_click({
                let entity = state_entity.clone();
                move |_: &ClickEvent, _window, cx| {
                    cx.stop_propagation();
                    entity.update(cx, |state, cx| {
                        if state.set_mode(mode) {
                            cx.notify();
                        }
                    });
                }
            })
            .child(label)
    };

    let copy_text = block.code().to_string();
    let copy_button = div()
        .id(ElementId::Name(
            format!("lace-mermaid-copy-{block_id:016x}").into(),
        ))
        .cursor_pointer()
        .px(px(6.))
        .py(px(2.))
        .rounded(palette.radius_small)
        .border_1()
        .border_color(palette.border)
        .bg(palette.code_background)
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(palette.muted_foreground)
        .hover({
            let hover_bg = palette.foreground.opacity(0.08);
            move |style| style.bg(hover_bg)
        })
        .on_click(move |_: &ClickEvent, _window, cx| {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
        })
        .child("Copy");

    let mut header_left = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(palette.muted_foreground)
                .child("Mermaid"),
        );
    if snapshot.pending {
        header_left = header_left.child(
            div()
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(palette.muted_foreground)
                .child("Rendering diagram\u{2026}"),
        );
    }

    let header = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(10.))
        .py(px(6.))
        .border_b_1()
        .border_color(palette.border)
        .child(header_left)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(toggle_button(
                    "Diagram",
                    "mode-diagram",
                    snapshot.mode == DiagramMode::Diagram,
                    DiagramMode::Diagram,
                ))
                .child(toggle_button(
                    "Source",
                    "mode-source",
                    snapshot.mode == DiagramMode::Source,
                    DiagramMode::Source,
                ))
                .child(copy_button),
        );

    let mut card = div()
        .id(ElementId::Name(
            format!("lace-mermaid-card-{block_id:016x}").into(),
        ))
        .debug_selector(|| "lace-mermaid-card".into())
        .aria_label("Mermaid diagram card")
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .rounded(palette.radius)
        .border_1()
        .border_color(palette.border)
        .bg(palette.code_background)
        .child(header)
        .child(body);

    if let Some(error) = error {
        card = card.child(
            div()
                .w_full()
                .px(px(10.))
                .py(px(5.))
                .border_t_1()
                .border_color(palette.border)
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(subtle_error)
                .child(format!("Diagram unavailable \u{00b7} {error}")),
        );
    }

    card.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_base::text::Span;
    use lace_markdown::theme::palette::{Color, RoleStyle};
    use lace_markdown::mermaid;

    #[test]
    fn a_drawing_knows_its_proportions() {
        assert_eq!(view_size("<svg viewBox=\"0 0 640 160.5\" x=\"1\"><g/></svg>"), Some((640., 160.5)));
        assert_eq!(view_size("<svg width=\"10\"><g viewBox=\"0 0 1 1\"/></svg>"), None);
        assert_eq!(view_size("<svg viewBox=\"0 0 0 5\">"), None);
        let svg = mermaid::render_svg("flowchart LR\nA-->B", &SyntaxPalette::default());
        assert!(svg.ok().and_then(|svg| view_size(&svg)).is_some_and(|(w, h)| w > h));
    }

    #[test]
    fn mermaid_language_is_case_insensitive() {
        assert!(is_mermaid_language("mermaid"));
        assert!(is_mermaid_language("MeRmAiD"));
        assert!(is_mermaid_language("  mermaid\n"));
        assert!(!is_mermaid_language("rust"));
        assert!(!is_mermaid_language(""));
    }

    #[test]
    fn closed_and_open_fences_are_detected() {
        assert!(is_closed_fence_source("```mermaid\nflowchart TD\nA-->B\n```"));
        assert!(is_closed_fence_source("~~~mermaid\nA-->B\n~~~\n"));
        assert!(is_closed_fence_source("  ```mermaid\nA-->B\n  ````"));
        assert!(!is_closed_fence_source("```mermaid\nflowchart TD\nA-->B"));
        assert!(!is_closed_fence_source("```mermaid\nA-->B\n~~~"));
        assert!(!is_closed_fence_source("```mermaid\nA-->B\n``"));
        assert!(!is_closed_fence_source("not a fence"));
        assert!(!is_closed_fence_source(""));
    }

    #[test]
    fn nested_quote_and_list_fences_are_detected_without_sibling_closers() {
        // Blockquote with shorter closing prefix, nested quote, and list.
        assert!(is_closed_fence_source("> ```mermaid\n> flowchart TD\n>```"));
        assert!(is_closed_fence_source(
            "> > ```rust\n> > fn main() {}\n> >```"
        ));
        assert!(is_closed_fence_source(
            ">   ```rust\n>   fn main() {}\n>   ```"
        ));
        assert!(is_closed_fence_source(
            "  ```rust\n  fn main() {}\n  ```"
        ));
        assert!(is_closed_fence_source(
            "- ```rust\n  fn main() {}\n  ```"
        ));
        assert!(is_closed_fence_source(
            "   ```rust\n   fn main() {}\n   ```"
        ));
        // Opening/closing indentation widths may differ within the limit.
        assert!(is_closed_fence_source("  ```rust\ncode\n```"));
        assert!(is_closed_fence_source("```rust\ncode\n   ```"));

        // CRLF, bare CR and empty bodies.
        assert!(is_closed_fence_source("```mermaid\r\nA-->B\r\n```"));
        assert!(is_closed_fence_source("```mermaid\rA-->B\r```"));
        assert!(is_closed_fence_source("```mermaid\n```"));

        // Open fences, including a quote/list that ends before a following
        // sibling fence or paragraph, must not be closed by the sibling.
        assert!(!is_closed_fence_source("> ```mermaid\n> A-->B\n\nAfter"));
        assert!(!is_closed_fence_source(
            "> ```mermaid\n> A-->B\n\n```rust\nlet x = 1;\n```"
        ));
        assert!(!is_closed_fence_source(
            "- ```mermaid\n  A-->B\n\n```rust\nlet x = 1;\n```"
        ));
        assert!(!is_closed_fence_source("- ```mermaid\n  A-->B\n- next"));
        // A following sibling paragraph after a closed container fence is fine.
        assert!(is_closed_fence_source(
            "> ```mermaid\n> A-->B\n> ```\n\nAfter"
        ));
    }

    #[test]
    fn closed_mermaid_block_uses_fence_metadata_then_source_fallback() {
        let source = "```mermaid\nflowchart TD\nA-->B\n```";
        let block = CodeBlock::new(
            "flowchart TD\nA-->B\n".into(),
            Some("mermaid".into()),
            Some(Span {
                start: 0,
                end: source.len(),
            }),
        );
        assert!(is_closed_mermaid_block(&block, source));

        let open_source = "```mermaid\nflowchart TD\nA-->B";
        let open_block = CodeBlock::new(
            "flowchart TD\nA-->B".into(),
            Some("mermaid".into()),
            Some(Span {
                start: 0,
                end: open_source.len(),
            }),
        );
        assert!(!is_closed_mermaid_block(&open_block, open_source));

        // A built block without source-range metadata falls back to `false`.
        let built = CodeBlock::from_code(
            "flowchart TD\nA-->B",
            Some("mermaid"),
        );
        assert!(!is_closed_mermaid_block(&built, source));

        let quote = "> ```mermaid\n> flowchart TD\n>```\n\nAfter";
        let quote_block = CodeBlock::new(
            "flowchart TD\n".into(),
            Some("mermaid".into()),
            Some(Span {
                start: 0,
                end: quote.find(">```").unwrap() + ">```".len(),
            }),
        );
        assert!(is_closed_mermaid_block(&quote_block, quote));

        let rust_block = CodeBlock::new(
            "let x = 1;".into(),
            Some("rust".into()),
            Some(Span {
                start: 0,
                end: source.len(),
            }),
        );
        assert!(!is_closed_mermaid_block(&rust_block, source));

        let no_span = CodeBlock::new(
            "A-->B".into(),
            Some("mermaid".into()),
            None::<Span>,
        );
        assert!(!is_closed_mermaid_block(&no_span, source));
    }

    #[test]
    fn cache_shares_results_through_arcs_and_accounts_for_bytes() {
        let palette = SyntaxPalette::default();
        let source = "flowchart TD\nA-->B";
        let key = DiagramCacheKey::new(source, &palette);
        let shared: Arc<RenderedDiagram> =
            Arc::new(RenderedDiagram::from_outcome(Ok("<svg></svg>".into())));
        let mut cache = DiagramCache::default();
        cache.insert_rendered(key, shared.clone());
        let hit = cache.get_rendered(&key).expect("cached result");
        assert!(Arc::ptr_eq(&shared, &hit), "cache shares the Arc payload");
        assert!(
            hit.image.is_some(),
            "shared payload builds one SVG image once"
        );
        assert_eq!(
            cache.total_bytes(),
            "<svg></svg>".len() * 2,
            "byte accounting includes stored outcome and shared image bytes"
        );
    }

    #[test]
    fn rendered_payload_shares_image_identity_across_duplicate_cards_and_cache_reuse() {
        let palette = SyntaxPalette::default();
        let source = "flowchart TD\nA-->B";
        let key = DiagramCacheKey::new(source, &palette);
        let mut cache = DiagramCache::default();
        cache.insert(key, Ok("<svg>shared</svg>".into()));

        let first = cache.get_rendered(&key).expect("first cache hit");
        let second = cache.get_rendered(&key).expect("second cache hit");
        assert!(Arc::ptr_eq(&first, &second), "cache returns the same payload");
        assert!(
            Arc::ptr_eq(
                first.image.as_ref().expect("first image"),
                second.image.as_ref().expect("second image")
            ),
            "duplicate cache users share the exact same Arc<Image>"
        );

        let mut card_a = DiagramBlockState::new();
        let mut card_b = DiagramBlockState::new();
        assert!(
            card_a
                .sync_input(key, source, &palette, cache.get_rendered(&key))
                .is_none()
        );
        assert!(
            card_b
                .sync_input(key, source, &palette, cache.get_rendered(&key))
                .is_none()
        );
        let rendered_a = card_a.rendered.as_ref().expect("card A payload");
        let rendered_b = card_b.rendered.as_ref().expect("card B payload");
        assert!(Arc::ptr_eq(rendered_a, rendered_b));
        assert!(
            Arc::ptr_eq(
                rendered_a.image.as_ref().expect("card A image"),
                rendered_b.image.as_ref().expect("card B image")
            ),
            "duplicate cards never build their own image payload"
        );
    }

    #[test]
    fn eviction_replacement_and_key_change_release_shared_payload_references() {
        let palette = SyntaxPalette::default();
        let key_a = DiagramCacheKey::new("flowchart TD\nA-->B", &palette);
        let key_b = DiagramCacheKey::new("flowchart TD\nC-->D", &palette);
        let payload_a = Arc::new(RenderedDiagram::from_outcome(Ok(
            "<svg>a</svg>".into(),
        )));
        let mut cache = DiagramCache::new(1, MAX_DIAGRAM_CACHE_BYTES);
        cache.insert_rendered(key_a, payload_a.clone());
        assert_eq!(Arc::strong_count(&payload_a), 2);

        // A card holds a clone of the shared payload outside the cache.
        let mut state = DiagramBlockState::new();
        assert!(
            state
                .sync_input(key_a, "flowchart TD\nA-->B", &palette, cache.get_rendered(&key_a))
                .is_none()
        );
        assert_eq!(Arc::strong_count(&payload_a), 3);

        let payload_b = Arc::new(RenderedDiagram::from_outcome(Ok(
            "<svg>b</svg>".into(),
        )));
        cache.insert_rendered(key_b, payload_b.clone());
        assert_eq!(
            Arc::strong_count(&payload_a),
            2,
            "cache eviction drops its reference while the live card retains its payload"
        );
        assert_eq!(Arc::strong_count(&payload_b), 2);

        // Changing the card's key drops the old payload reference promptly.
        let pending = state.sync_input(key_b, "flowchart TD\nC-->D", &palette, None);
        assert!(pending.is_some());
        assert_eq!(
            Arc::strong_count(&payload_a),
            1,
            "key change releases the card's previous payload"
        );

        // Replacing a cached key and clearing the cache release cache references.
        let payload_b_new = Arc::new(RenderedDiagram::from_outcome(Ok(
            "<svg>b new</svg>".into(),
        )));
        cache.insert_rendered(key_b, payload_b_new.clone());
        assert_eq!(
            Arc::strong_count(&payload_b),
            1,
            "replacing a cached key releases the previous payload"
        );
        cache.clear();
        assert_eq!(Arc::strong_count(&payload_b_new), 1);
    }

    #[test]
    fn per_result_caps_reject_oversized_svg_and_bound_error_messages() {
        let oversized_svg = format!(
            "<svg>{}</svg>",
            "x".repeat(MAX_DIAGRAM_SVG_BYTES)
        );
        assert!(oversized_svg.len() > MAX_DIAGRAM_SVG_BYTES);
        let rendered = RenderedDiagram::from_outcome(Ok(oversized_svg.clone()));
        let err = rendered
            .outcome
            .as_ref()
            .err()
            .expect("oversized output becomes a structured error");
        assert!(err.contains("exceeding"), "{err}");
        assert!(
            rendered.image.is_none(),
            "oversized output never builds/retains an image"
        );
        assert!(
            rendered.retained_bytes() <= MAX_DIAGRAM_ERROR_BYTES + 128,
            "oversized output retains only the bounded error message"
        );

        let palette = SyntaxPalette::default();
        let key = DiagramCacheKey::new("oversized-outcome", &palette);
        let mut cache = DiagramCache::default();
        cache.insert(key, Ok(oversized_svg));
        assert!(matches!(
            cache.get(&key),
            Some(Err(message)) if message.contains("exceeding")
        ));
        assert!(
            cache.total_bytes() <= MAX_DIAGRAM_ERROR_BYTES + 128,
            "cache retains only the bounded error, not the huge SVG/image"
        );

        let long_error = format!(
            "prefix-{}-suffix",
            "e".repeat(MAX_DIAGRAM_ERROR_BYTES * 4)
        );
        let rendered = RenderedDiagram::from_outcome(Err(long_error));
        let err = rendered.outcome.as_ref().err().expect("error");
        assert!(
            err.len() <= MAX_DIAGRAM_ERROR_BYTES,
            "error length {} exceeds {}",
            err.len(),
            MAX_DIAGRAM_ERROR_BYTES
        );
        assert!(err.starts_with("prefix-"));
        assert!(err.ends_with('\u{2026}'));
        assert!(rendered.image.is_none());

        // Truncation never splits a UTF-8 code point.
        let multibyte = "\u{e9}".repeat(MAX_DIAGRAM_ERROR_BYTES);
        let rendered = RenderedDiagram::from_outcome(Err(multibyte));
        let err = rendered.outcome.as_ref().err().expect("error");
        assert!(err.len() <= MAX_DIAGRAM_ERROR_BYTES);
        assert!(err.ends_with('\u{2026}'));
    }

    #[test]
    fn queue_coalesces_per_entity_and_is_bounded() {
        let palette = SyntaxPalette::default();
        let entity = WeakEntity::<DiagramBlockState>::new_invalid();
        let key_a = DiagramCacheKey::new("flowchart TD\nA-->B", &palette);
        let key_b = DiagramCacheKey::new("flowchart TD\nC-->D", &palette);
        let queued = |entity: WeakEntity<DiagramBlockState>, key, generation, source: &str| {
            QueuedRender {
                entity,
                key,
                generation,
                source: Arc::from(source),
                palette: Arc::new(palette.clone()),
            }
        };

        let mut queue = DiagramQueue::new(4);
        assert!(queue.enqueue(queued(entity.clone(), key_a, 1, "a")));
        assert!(queue.enqueue(queued(entity.clone(), key_b, 2, "b")));
        assert_eq!(queue.len(), 1, "newer generation replaces older work");
        let popped = queue.pop_next(|_| true).expect("coalesced request");
        assert_eq!(popped.generation, 2);
        assert_eq!(popped.key, key_b);
        assert!(queue.pop_next(|_| true).is_none());

        let mut bounded = DiagramQueue::new(2);
        for generation in 1..=3 {
            let entity = WeakEntity::<DiagramBlockState>::new_invalid();
            let accepted = bounded.enqueue(queued(entity, key_a, generation, "x"));
            assert_eq!(accepted, generation <= 2, "pending bound enforced");
        }
        assert_eq!(bounded.len(), 2);
    }

    #[test]
    fn queue_drops_dead_and_superseded_requests_before_render() {
        let palette = SyntaxPalette::default();
        let key = DiagramCacheKey::new("flowchart TD\nA-->B", &palette);
        let make = |generation| QueuedRender {
            entity: WeakEntity::<DiagramBlockState>::new_invalid(),
            key,
            generation,
            source: Arc::from("flowchart TD\nA-->B"),
            palette: Arc::new(palette.clone()),
        };
        let mut queue = DiagramQueue::new(4);
        assert!(queue.enqueue(make(1)));
        assert!(queue.enqueue(make(2)));
        // Invalid WeakEntities are dead; a liveness predicate drops them.
        assert!(queue.pop_next(|request| request.entity.is_upgradable()).is_none());
        assert_eq!(queue.len(), 0);

        let mut superseded = DiagramQueue::new(4);
        assert!(superseded.enqueue(make(1)));
        assert!(superseded.enqueue(make(2)));
        let live = superseded
            .pop_next(|request| request.generation == 2)
            .expect("superseded entry skipped");
        assert_eq!(live.generation, 2);
        assert!(superseded.pop_next(|_| true).is_none());
    }

    #[test]
    fn cache_hits_on_same_source_and_theme_misses_on_changes() {
        let source = "flowchart TD\nA-->B";
        let palette = SyntaxPalette::default();
        let key = DiagramCacheKey::new(source, &palette);
        assert_eq!(key, DiagramCacheKey::new(source, &palette));

        let other_source = DiagramCacheKey::new("flowchart TD\nA-->C", &palette);
        assert_ne!(key, other_source);

        let mut changed_palette = palette.clone();
        changed_palette.syntax.keyword = RoleStyle::new(Color::rgb(1, 2, 3));
        let other_theme = DiagramCacheKey::new(source, &changed_palette);
        assert_ne!(key, other_theme);
        assert_ne!(key.palette_hash(), other_theme.palette_hash());
        assert_eq!(key.renderer_version(), DIAGRAM_CACHE_SCHEMA_VERSION);

        let mut cache = DiagramCache::default();
        assert!(cache.get(&key).is_none());
        cache.insert(key, Ok("<svg></svg>".into()));
        assert_eq!(cache.get(&key), Some(Ok("<svg></svg>".into())));
        assert!(cache.get(&other_source).is_none());
        assert!(cache.get(&other_theme).is_none());
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.total_bytes(), "<svg></svg>".len() * 2);
    }

    #[test]
    fn cache_is_bounded_by_entries_and_bytes() {
        let palette = SyntaxPalette::default();
        let mut cache = DiagramCache::new(2, 1024);
        let keys: Vec<_> = (0..4)
            .map(|ix| DiagramCacheKey::new(&format!("flowchart TD\nA{ix}-->B"), &palette))
            .collect();
        for (ix, key) in keys.iter().enumerate() {
            cache.insert(*key, Ok(format!("<svg>{ix:0>200}</svg>")));
        }
        assert_eq!(cache.len(), 2, "entry cap enforced");
        assert!(cache.total_bytes() <= 1024, "byte cap enforced");
        assert!(cache.get(&keys[0]).is_none(), "oldest entry evicted");
        assert!(cache.get(&keys[3]).is_some(), "newest entry retained");

        let mut byte_cache = DiagramCache::new(10, 16);
        let big_key = DiagramCacheKey::new("big", &palette);
        byte_cache.insert(big_key, Ok("<svg>this is larger than sixteen bytes</svg>".into()));
        assert_eq!(byte_cache.len(), 0, "oversized single entry is not retained");
    }

    #[test]
    fn generation_guard_discards_stale_results_and_reuses_cached_entries() {
        let palette = SyntaxPalette::default();
        let source_a = "flowchart TD\nA-->B";
        let source_b = "flowchart TD\nC-->D";
        let key_a = DiagramCacheKey::new(source_a, &palette);
        let key_b = DiagramCacheKey::new(source_b, &palette);
        let mut cache = DiagramCache::default();
        let mut state = DiagramBlockState::new();

        let pending_a = state
            .sync_input(key_a, source_a, &palette, cache.get_rendered(&key_a))
            .expect("first frame schedules a render");
        assert_eq!(pending_a.generation, 1);
        assert!(state.is_current(pending_a.generation, pending_a.key));
        assert!(
            state
                .sync_input(key_a, source_a, &palette, cache.get_rendered(&key_a))
                .is_none(),
            "same key is not scheduled twice while in flight"
        );

        // Source/theme changes before the first render completes.
        let pending_b = state
            .sync_input(key_b, source_b, &palette, cache.get_rendered(&key_b))
            .expect("changed key schedules a new render");
        assert_eq!(pending_b.generation, 2);
        assert!(!state.is_current(pending_a.generation, pending_a.key));
        assert!(state.is_current(pending_b.generation, pending_b.key));

        assert!(
            !state.apply_result(
                pending_a.generation,
                pending_a.key,
                Arc::new(RenderedDiagram::from_outcome(Ok("old svg".into())))
            ),
            "stale result is discarded"
        );
        assert!(
            state.rendered.is_none(),
            "stale result did not replace state"
        );
        assert!(state.apply_result(
            pending_b.generation,
            pending_b.key,
            Arc::new(RenderedDiagram::from_outcome(Ok("new svg".into())))
        ));
        let rendered = state.rendered.as_deref().expect("rendered payload");
        assert_eq!(rendered.outcome, Ok("new svg".to_string()));
        assert!(
            rendered.image.is_some(),
            "SVG result carries its shared image"
        );

        // A fresh block with the same key hits the shared cache immediately.
        cache.insert(key_b, Ok("new svg".into()));
        let mut fresh = DiagramBlockState::new();
        let cached = cache.get_rendered(&key_b);
        assert!(
            fresh
                .sync_input(key_b, source_b, &palette, cached)
                .is_none()
        );
        assert_eq!(
            fresh
                .rendered
                .as_deref()
                .map(|rendered| rendered.outcome.clone()),
            Some(Ok("new svg".to_string()))
        );
        assert!(fresh.rendered.as_deref().and_then(|r| r.image.as_ref()).is_some());
    }

    #[test]
    fn oversized_and_empty_sources_become_immediate_errors_without_requests() {
        let palette = SyntaxPalette::default();
        let oversized = "flowchart TD\n".repeat(20_000);
        let key = DiagramCacheKey::new(&oversized, &palette);
        let mut state = DiagramBlockState::new();
        assert!(
            state
                .sync_input(key, &oversized, &palette, None)
                .is_none(),
            "oversized input must not be enqueued"
        );
        assert!(
            matches!(
                state
                    .rendered
                    .as_deref()
                    .and_then(|rendered| rendered.outcome.as_ref().err()),
                Some(message) if message.contains("exceeding")
            ),
            "oversized input becomes an immediate error result"
        );
        assert!(!state.is_current(state.generation, key));

        let empty_key = DiagramCacheKey::new("   ", &palette);
        let mut empty = DiagramBlockState::new();
        assert!(empty.sync_input(empty_key, "   ", &palette, None).is_none());
        assert!(matches!(
            empty
                .rendered
                .as_deref()
                .and_then(|rendered| rendered.outcome.as_ref().err()),
            Some(_)
        ));
    }

    #[test]
    fn render_outcome_maps_pure_svg_and_error_fallback() {
        let palette = SyntaxPalette::default();
        let ok = render_diagram_outcome("flowchart TD\nA-->B", &palette);
        let svg = ok.expect("valid diagram renders");
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("</svg>"));
        assert!(!svg.contains("<div"));

        let err = render_diagram_outcome("not a diagram", &palette)
            .expect_err("invalid diagram returns a fallback error");
        assert!(!err.is_empty());

        let oversized = render_diagram_outcome(&"flowchart TD\n".repeat(20_000), &palette)
            .expect_err("oversized source returns a fallback error");
        assert!(oversized.contains("exceeding"), "{oversized}");
    }

    #[test]
    fn installed_gpui_highlight_theme_bridges_to_syntax_palette() {
        let mut theme = Theme::default();
        theme.highlight_theme =
            gpui_kit::component::highlighter::HighlightTheme::default_dark();
        let value = serde_json::to_value(&*theme.highlight_theme).expect("serialize theme");
        let parsed = lace_markdown::theme::zed::highlight_theme_from_json_value(&value);
        assert!(
            parsed.is_ok(),
            "installed GPUI HighlightTheme must bridge into Lace's palette model: {value}"
        );
        let palette = syntax_palette_for_theme(&theme);
        assert_eq!(palette, parsed.unwrap().to_palette());
    }

    #[test]
    fn diagram_mode_toggle_is_idempotent() {
        let mut state = DiagramBlockState::new();
        assert_eq!(state.mode, DiagramMode::Diagram);
        assert!(state.set_mode(DiagramMode::Source));
        assert!(!state.set_mode(DiagramMode::Source));
        assert_eq!(state.snapshot().mode, DiagramMode::Source);
        assert!(state.set_mode(DiagramMode::Diagram));
    }

    #[test]
    fn pure_module_has_no_renderer_theme_in_public_signature() {
        let render: fn(&str, &SyntaxPalette) -> Result<String, mermaid::MermaidError> =
            mermaid::render_svg;
        assert!(render("flowchart TD\nA-->B", &SyntaxPalette::default()).is_ok());
    }

    struct MermaidTestRoot {
        state: Entity<gpui_base::text::TextViewState>,
    }

    impl gpui_kit::Render for MermaidTestRoot {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            div()
                .w(px(640.))
                .child(gpui_base::text::TextView::new(&self.state).code_block_renderer(
                    |block, context, window, cx| {
                        render_mermaid_code_block(block, context, window, cx)
                    },
                ))
        }
    }

    fn init_gpui_test(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });
        clear_diagram_cache();
    }

    fn mermaid_test_window<'a>(
        source: &'static str,
        cx: &'a mut gpui_kit::TestAppContext,
    ) -> (
        Entity<MermaidTestRoot>,
        &'a mut gpui_kit::VisualTestContext,
    ) {
        use gpui_kit::AppContext as _;
        cx.add_window_view(|_, cx| MermaidTestRoot {
            state: cx.new(|cx| gpui_base::text::TextViewState::markdown_mordant(source, cx)),
        })
    }

    fn draw_test_frame(cx: &mut gpui_kit::VisualTestContext) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[gpui_kit::test]
    fn closed_mermaid_block_renders_card_and_toggle_state_persists(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::Modifiers;
        init_gpui_test(cx);

        let source = "```mermaid\nflowchart TD\nA-->B\n```\n";
        let (root, cx) = mermaid_test_window(source, cx);
        cx.run_until_parked();
        draw_test_frame(cx);
        // Allow the background render task to complete, then repaint.
        cx.run_until_parked();
        draw_test_frame(cx);
        cx.run_until_parked();

        assert!(
            cx.debug_bounds("lace-mermaid-card").is_some(),
            "closed mermaid fence renders the diagram/source card"
        );
        assert!(
            cx.debug_bounds("lace-mermaid-diagram-image").is_some(),
            "completed render shows the SVG image in diagram mode"
        );
        let state = root.read_with(cx, |root, _| root.state.clone());
        let rendered = state.read_with(cx, |state, _| state.rendered_text().as_str().to_string());
        assert!(
            rendered.contains("A-->B"),
            "source remains accessible: {rendered:?}"
        );
        let source_button = cx
            .debug_bounds("lace-mermaid-mode-source")
            .expect("source toggle is rendered");
        cx.simulate_click(source_button.center(), Modifiers::default());
        draw_test_frame(cx);
        assert!(
            cx.debug_bounds("lace-mermaid-card").is_some(),
            "card stays present in source mode"
        );
        assert!(
            cx.debug_bounds("lace-mermaid-diagram-image").is_none(),
            "source mode hides the SVG image"
        );

        // Redraw another frame to prove the toggle state persisted in keyed
        // state rather than resetting each frame.
        draw_test_frame(cx);
        assert!(cx.debug_bounds("lace-mermaid-diagram-image").is_none());

        let diagram_button = cx
            .debug_bounds("lace-mermaid-mode-diagram")
            .expect("diagram toggle is rendered");
        cx.simulate_click(diagram_button.center(), Modifiers::default());
        draw_test_frame(cx);
        assert!(
            cx.debug_bounds("lace-mermaid-diagram-image").is_some(),
            "diagram mode shows the SVG image again"
        );
    }

    #[gpui_kit::test]
    fn blockquote_mermaid_fence_renders_card(cx: &mut gpui_kit::TestAppContext) {
        init_gpui_test(cx);
        let source = "> ```mermaid\n> flowchart TD\n> A-->B\n> ```\n\nAfter\n";
        let (_root, cx) = mermaid_test_window(source, cx);
        cx.run_until_parked();
        draw_test_frame(cx);
        cx.run_until_parked();
        draw_test_frame(cx);
        assert!(
            cx.debug_bounds("lace-mermaid-card").is_some(),
            "a blockquote-contained closed mermaid fence renders its card"
        );
        assert!(cx.debug_bounds("lace-mermaid-diagram-image").is_some());
    }

    #[gpui_kit::test]
    fn stale_pending_render_is_dropped_after_source_change(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::AppContext as _;
        init_gpui_test(cx);
        let palette = SyntaxPalette::default();
        let source_a = "flowchart TD\nA-->B";
        let source_b = "flowchart TD\nC-->D";
        let key_a = DiagramCacheKey::new(source_a, &palette);
        let key_b = DiagramCacheKey::new(source_b, &palette);
        let entity: Entity<DiagramBlockState> =
            cx.update(|cx| cx.new(|_| DiagramBlockState::new()));

        cx.update(|cx| {
            let request = entity
                .update(cx, |state, _| {
                    state.sync_input(key_a, source_a, &palette, None)
                })
                .expect("first request");
            assert!(enqueue_diagram_render(entity.downgrade(), request, cx));
            // Change source/theme before the worker renders: the queued
            // request is now superseded and must be dropped.
            let _ = entity.update(cx, |state, _| {
                state.sync_input(key_b, source_b, &palette, None)
            });
        });
        cx.run_until_parked();
        entity.read_with(cx, |state, _| {
            assert!(state.rendered.is_none(), "stale result was not applied");
            assert_eq!(state.input_key, Some(key_b));
        });
    }

    #[gpui_kit::test]
    fn removing_mermaid_card_drops_state_without_stale_updates(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        init_gpui_test(cx);
        let source = "```mermaid\nflowchart TD\nA-->B\n```\n";
        let (root, cx) = mermaid_test_window(source, cx);
        cx.run_until_parked();
        draw_test_frame(cx);
        cx.run_until_parked();
        draw_test_frame(cx);
        assert!(cx.debug_bounds("lace-mermaid-card").is_some());

        let state = root.read_with(cx, |root, _| root.state.clone());
        state.update(cx, |state, cx| state.set_text("No diagrams here", cx));
        cx.run_until_parked();
        draw_test_frame(cx);
        assert!(
            cx.debug_bounds("lace-mermaid-card").is_none(),
            "removing the fence removes the card"
        );
        cx.run_until_parked();
        draw_test_frame(cx);
        assert!(cx.debug_bounds("lace-mermaid-card").is_none());
    }
}
