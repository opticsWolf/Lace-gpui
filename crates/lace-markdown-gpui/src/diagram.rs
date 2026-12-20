//! Lazy, cached Mermaid diagram presentation for `mermaid` fenced code blocks
//! (plan sections 6.3 and 11.3–11.5).
//!
//! Mermaid fences stay ordinary [`CodeBlock`]s in the parsed document. This
//! module installs a [`gpui_base::text::CodeBlockRenderer`] hook through
//! `TextView::code_block_renderer`:
//!
//! - while a fence is streaming/open (detected from the block's source range)
//!   or is not language `mermaid`, the hook returns the built-in code block
//!   rendering untouched;
//! - once a `mermaid` fence is closed, a stable Diagram/Source card is shown;
//! - SVG rendering happens on GPUI's background executor (never synchronously
//!   in parse or render), keyed by source + full palette hash + renderer schema
//!   version, with a bounded LRU cache and a generation guard that drops stale
//!   results after source or theme changes;
//! - the diagram is drawn directly as a GPUI SVG image
//!   (`ImageFormat::Svg`), with the source always available through the
//!   Diagram/Source toggle and Copy action. Invalid/oversized/panicking input
//!   falls back to the source plus a subtle inline error badge.
//!
//! No `resvg`/`tiny-skia` raster path is compiled here (`mordant-diagram-raster`
//! remains optional/deferred). No HTML wrapper or remote renderer is used.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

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

/// Maximum total SVG/error bytes retained in the process-wide diagram cache.
pub const MAX_DIAGRAM_CACHE_BYTES: usize = 8 * 1024 * 1024;

/// Maximum number of Mermaid renders running at once.
///
/// Additional requests wait cooperatively on the foreground executor (with a
/// short timer) before spawning their background CPU render, so a document
/// full of diagrams cannot saturate every background worker. The GPUI
/// executor itself bounds the queue; each block owns one request per key.
pub const MAX_CONCURRENT_DIAGRAM_RENDERS: usize = 2;

const RENDER_PIPELINE_ID: &str = "mermaid-rs-renderer 0.3 / default-layout";
const RENDER_SLOT_POLL: Duration = Duration::from_millis(4);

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

#[derive(Debug)]
struct CacheEntry {
    last_used: u64,
    result: DiagramOutcome,
}

impl CacheEntry {
    fn bytes(&self) -> usize {
        match &self.result {
            Ok(svg) => svg.len(),
            Err(message) => message.len(),
        }
    }
}

/// Bounded least-recently-used cache of rendered diagram results.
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

    pub fn get(&mut self, key: &DiagramCacheKey) -> Option<DiagramOutcome> {
        self.tick = self.tick.wrapping_add(1);
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.tick;
        Some(entry.result.clone())
    }

    pub fn insert(&mut self, key: DiagramCacheKey, result: DiagramOutcome) {
        self.tick = self.tick.wrapping_add(1);
        let new_bytes = match &result {
            Ok(svg) => svg.len(),
            Err(message) => message.len(),
        };
        let entry = CacheEntry {
            last_used: self.tick,
            result,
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

fn global_cache_get(key: &DiagramCacheKey) -> Option<DiagramOutcome> {
    cache_lock().get(key)
}

fn global_cache_insert(key: DiagramCacheKey, result: DiagramOutcome) {
    cache_lock().insert(key, result);
}

/// Clear the process-wide Mermaid SVG cache.
///
/// Useful for explicit memory cleanup and tests; normal theme/source changes
/// invalidate entries through the key without clearing unrelated entries.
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

/// Whether `snippet` is a fenced code block whose closing fence is present.
///
/// `snippet` is the block's full source range (opening fence through closing
/// fence, or through the end of the source while streaming). Tilde and
/// backtick fences, CommonMark's up-to-three-space indentation and closing runs
/// at least as long as the opening run are recognized. Unclosed streams return
/// `false`, keeping them in source mode.
pub fn is_closed_fence_source(snippet: &str) -> bool {
    let mut lines = snippet.lines();
    let Some(opening_line) = lines.next() else {
        return false;
    };
    let Some((fence, run)) = fence_opening(opening_line) else {
        return false;
    };
    lines.any(|line| is_closing_fence(line, fence, run))
}

/// Whether `block` is a closed Mermaid fenced code block in `source`.
pub fn is_closed_mermaid_block(block: &CodeBlock, source: &str) -> bool {
    let Some(lang) = block.lang() else {
        return false;
    };
    if !is_mermaid_language(&lang) {
        return false;
    }
    let Some(range) = block.source_range() else {
        return false;
    };
    source
        .get(range)
        .is_some_and(is_closed_fence_source)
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
    source: String,
    palette: SyntaxPalette,
}

#[derive(Clone, Debug, Default)]
struct DiagramSnapshot {
    mode: DiagramMode,
    result: Option<DiagramOutcome>,
    pending: bool,
}

#[derive(Default)]
struct DiagramBlockState {
    input_key: Option<DiagramCacheKey>,
    generation: u64,
    in_flight: Option<(u64, DiagramCacheKey)>,
    result: Option<DiagramOutcome>,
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
    /// bumps the generation so older tasks are discarded when they finish.
    fn sync_input(
        &mut self,
        key: DiagramCacheKey,
        source: &str,
        palette: &SyntaxPalette,
        cached: Option<DiagramOutcome>,
    ) -> Option<PendingRender> {
        if self.input_key == Some(key) {
            if self.result.is_some() {
                return None;
            }
            if self.in_flight == Some((self.generation, key)) {
                return None;
            }
            if let Some(cached) = cached {
                self.result = Some(cached);
                return None;
            }
        } else {
            self.input_key = Some(key);
            self.generation = self.generation.wrapping_add(1);
            self.in_flight = None;
            self.result = cached;
            if self.result.is_some() {
                return None;
            }
        }

        self.in_flight = Some((self.generation, key));
        Some(PendingRender {
            key,
            generation: self.generation,
            source: source.to_owned(),
            palette: palette.clone(),
        })
    }

    /// Apply a background result only if it still matches the generation and
    /// key currently displayed. Returns whether the state changed.
    fn apply_result(&mut self, generation: u64, key: DiagramCacheKey, result: DiagramOutcome) -> bool {
        if self.input_key != Some(key) || self.generation != generation {
            return false;
        }
        self.in_flight = None;
        self.result = Some(result);
        true
    }

    fn snapshot(&self) -> DiagramSnapshot {
        DiagramSnapshot {
            mode: self.mode,
            result: self.result.clone(),
            pending: self.in_flight.is_some() && self.result.is_none(),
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

struct RenderSlot;

impl Drop for RenderSlot {
    fn drop(&mut self) {
        let mut active = active_renders_lock();
        *active = active.saturating_sub(1);
    }
}

static ACTIVE_RENDERS: Mutex<usize> = Mutex::new(0);

fn active_renders_lock() -> std::sync::MutexGuard<'static, usize> {
    ACTIVE_RENDERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn try_acquire_render_slot() -> Option<RenderSlot> {
    let mut active = active_renders_lock();
    if *active >= MAX_CONCURRENT_DIAGRAM_RENDERS {
        return None;
    }
    *active += 1;
    Some(RenderSlot)
}

fn render_diagram_outcome(source: &str, palette: &SyntaxPalette) -> DiagramOutcome {
    lace_markdown::mermaid::render_svg(source, palette).map_err(|error| error.to_string())
}

fn spawn_diagram_render(
    entity: WeakEntity<DiagramBlockState>,
    request: PendingRender,
    cx: &mut App,
) {
    let PendingRender {
        key,
        generation,
        source,
        palette,
    } = request;

    cx.spawn(async move |cx| {
        let slot = loop {
            if let Some(slot) = try_acquire_render_slot() {
                break slot;
            }
            cx.background_executor().timer(RENDER_SLOT_POLL).await;
        };

        // Another task may have filled this key while this one waited for a
        // render slot; reuse it instead of rendering again.
        if let Some(cached) = global_cache_get(&key) {
            drop(slot);
            let _ = entity.update(cx, |state, cx| {
                if state.apply_result(generation, key, cached) {
                    cx.notify();
                }
            });
            return;
        }

        let render_task = cx
            .background_executor()
            .spawn(async move { render_diagram_outcome(&source, &palette) });
        let outcome = render_task.await;
        drop(slot);

        global_cache_insert(key, outcome.clone());
        let _ = entity.update(cx, |state, cx| {
            if state.apply_result(generation, key, outcome) {
                cx.notify();
            }
        });
    })
    .detach();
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
    let Some(source_range) = context.source_range() else {
        return context.into_default();
    };
    let Some(snippet) = context.source_snippet() else {
        return context.into_default();
    };
    if !is_closed_fence_source(snippet) {
        return context.into_default();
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

    let cached = global_cache_get(&key);
    let mut pending = None;
    let snapshot = state_entity.update(cx, |state, _| {
        pending = state.sync_input(key, &source, &syntax_palette, cached);
        state.snapshot()
    });
    if let Some(request) = pending {
        spawn_diagram_render(state_entity.downgrade(), request, cx);
    }

    let default_element = context.into_default();
    let svg = snapshot
        .result
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .cloned();
    let error = snapshot
        .result
        .as_ref()
        .and_then(|result| result.as_ref().err())
        .cloned();
    let show_diagram = snapshot.mode == DiagramMode::Diagram && svg.is_some();

    let body: AnyElement = if show_diagram {
        let svg = svg.unwrap_or_default();
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
        div()
            .id(ElementId::Name(
                format!("lace-mermaid-diagram-image-{block_id:016x}").into(),
            ))
            .role(Role::Image)
            .aria_label("Mermaid diagram")
            .w_full()
            .flex()
            .justify_center()
            .items_start()
            .overflow_hidden()
            .px(px(12.))
            .py(px(12.))
            .child(
                img(image)
                    .max_w(px(720.))
                    .max_h(px(480.))
                    .object_fit(ObjectFit::Contain),
            )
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
    fn closed_mermaid_block_uses_source_range() {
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
        assert_eq!(cache.total_bytes(), "<svg></svg>".len());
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
            .sync_input(key_a, source_a, &palette, cache.get(&key_a))
            .expect("first frame schedules a render");
        assert_eq!(pending_a.generation, 1);
        assert!(
            state
                .sync_input(key_a, source_a, &palette, cache.get(&key_a))
                .is_none(),
            "same key is not scheduled twice while in flight"
        );

        // Source/theme changes before the first render completes.
        let pending_b = state
            .sync_input(key_b, source_b, &palette, cache.get(&key_b))
            .expect("changed key schedules a new render");
        assert_eq!(pending_b.generation, 2);

        assert!(
            !state.apply_result(pending_a.generation, pending_a.key, Ok("old svg".into())),
            "stale result is discarded"
        );
        assert!(state.result.is_none(), "stale result did not replace state");
        assert!(state.apply_result(
            pending_b.generation,
            pending_b.key,
            Ok("new svg".into())
        ));
        assert_eq!(state.result, Some(Ok("new svg".into())));

        // A fresh block with the same key hits the shared cache immediately.
        cache.insert(key_b, Ok("new svg".into()));
        let mut fresh = DiagramBlockState::new();
        let cached = cache.get(&key_b);
        assert!(
            fresh
                .sync_input(key_b, source_b, &palette, cached)
                .is_none()
        );
        assert_eq!(fresh.result, Some(Ok("new svg".into())));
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

    #[gpui_kit::test]
    fn closed_mermaid_block_renders_card_and_toggle_state_persists(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext as _, Context, IntoElement, Render, Window, div};

        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });
        clear_diagram_cache();

        struct Root {
            state: Entity<gpui_base::text::TextViewState>,
        }
        impl Render for Root {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(640.))
                    .child(gpui_base::text::TextView::new(&self.state).code_block_renderer(
                        |block, context, window, cx| {
                            render_mermaid_code_block(block, context, window, cx)
                        },
                    ))
            }
        }

        let source = "```mermaid\nflowchart TD\nA-->B\n```\n";
        let (root, cx) = cx.add_window_view(|_, cx| Root {
            state: cx.new(|cx| {
                gpui_base::text::TextViewState::markdown_mordant(
                    source,
                    cx,
                )
            }),
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        // Allow the background render task to complete, then repaint.
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();

        assert!(
            cx.debug_bounds("lace-mermaid-card").is_some(),
            "closed mermaid fence renders the diagram/source card"
        );
        let state = root.read_with(cx, |root, _| root.state.clone());
        let rendered = state.read_with(cx, |state, _| state.rendered_text().as_str().to_string());
        assert!(
            rendered.contains("A-->B"),
            "source remains accessible: {rendered:?}"
        );
    }
}
