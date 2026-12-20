//! Native GPUI presentation of MathML output.
//!
//! TeX is converted to MathML with an uncached `katex-rs` render path using a
//! single Lace-owned shared `KatexContext`, so Lace does not grow Mordant
//! Mordant 0.13's unbounded process-global math cache. This module parses and
//! validates that markup safely with `roxmltree` once per normalized
//! `(tex, display)` model, rejects `<merror>`/unsupported elements, and caches
//! a bounded LRU of validated layout models. Typography and theme colors are
//! applied when GPUI elements are built, so theme changes do not require
//! conversion. Anything malformed or unsupported falls back to literal TeX
//! with a subtle error marker; no HTML/CSS/JavaScript or webview is involved.
//!
//! The GPUI render callbacks in [`crate::extension`] schedule conversion on
//! GPUI's background executor and show plain literal TeX while it is pending,
//! so conversion never blocks the UI thread and streaming never flashes error
//! markers.
//!
//! Scheduling and memory bounds (see [`crate::extension`] for the scheduler):
//! each GPUI app has a bounded pending conversion queue
//! ([`MAX_PENDING_MATH_CONVERSIONS`] distinct `(normalized tex, display)`
//! keys) and at most [`MAX_CONCURRENT_MATH_CONVERSIONS`] background
//! conversions running at once. Identical pending or active keys coalesce
//! onto one background conversion and broadcast the result to all waiting
//! nodes. Dead or superseded waiters are dropped before a queued request takes
//! a conversion slot, and results are published only if the node's generation
//! and current input still match; conversion already running on a background
//! executor cannot be preempted mid-formula. Literal TeX remains visible while
//! pending or after an error.
//!
//! Two different byte budgets are intentionally separate:
//! - The **validated model cache** is bounded process-wide by
//!   [`MAX_MATH_CACHE_ENTRIES`] entries and [`MAX_MATH_CACHE_BYTES`] retained
//!   bytes (normalized TeX key + markup + owned layout tree).
//! - A **currently displayed node** keeps its own `Arc<MathModel>` in GPUI
//!   keyed node state so layout does not depend on cache residency. That live
//!   reference is outside the LRU: cache eviction or [`clear_math_cache`] can
//!   drop the cache's strong reference while the node still lays out. Live
//!   model bytes are bounded by the number of live/retained rendered math
//!   nodes (one model per node, each output capped by [`MAX_MATHML_BYTES`]),
//!   not by the cache limits. Superseding a node's input drops its old model
//!   reference promptly, and hidden/removed nodes release their keyed GPUI
//!   state.
//!
//! TODO(math): once an uncached/bounded Mordant math API is published on
//! crates.io, delegate [`convert_tex_to_mathml`] to it while keeping this
//! module's public API, caps, caching and fallback behavior unchanged. Until
//! then Lace depends directly on the same `katex-rs` 0.4.1 already pulled by
//! Mordant's `math` feature and keeps Mordant for its AST/extension types.
//!
//! The initial layout approach is adapted from Scrim's native MathML preview
//! (`apps/scrim-gpui/src/preview/math.rs`) and tuned for Lace's typography and
//! theme colors.

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, LazyLock, Mutex};

use gpui_kit::{
    AnyElement, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div, px,
};
use roxmltree::{Document, Node as XmlNode};

/// Maximum TeX source size accepted for conversion, in UTF-8 bytes.
///
/// Larger formulas fall back to literal TeX without invoking KaTeX.
pub const MAX_MATH_TEX_BYTES: usize = 16 * 1024;

/// Maximum resulting MathML markup size retained, in UTF-8 bytes.
///
/// Larger output is discarded and falls back to literal TeX.
pub const MAX_MATHML_BYTES: usize = 256 * 1024;

/// Maximum number of validated math models retained in the process-wide cache.
pub const MAX_MATH_CACHE_ENTRIES: usize = 128;

/// Maximum retained bytes (normalized TeX key + markup + owned layout tree)
/// in the process-wide validated math model cache.
pub const MAX_MATH_CACHE_BYTES: usize = 4 * 1024 * 1024;

/// Maximum number of math conversions running at once in one GPUI app.
///
/// A bounded pending queue feeds this many foreground workers; each worker
/// runs at most one background CPU conversion at a time, so a document full of
/// formulas cannot saturate the background executor. Identical
/// `(normalized tex, display)` requests share one active conversion.
pub const MAX_CONCURRENT_MATH_CONVERSIONS: usize = 2;

/// Maximum number of distinct pending (not yet started) math conversions
/// retained in one GPUI app's queue.
///
/// Duplicate requests for the same normalized `(tex, display)` key coalesce
/// into the existing pending or active entry instead of consuming another
/// slot. When the queue is full for a new key, that request is rejected and
/// its node can retry on a later frame, so pending work cannot grow without
/// bound under document history or edit churn.
pub const MAX_PENDING_MATH_CONVERSIONS: usize = 64;

/// Why a TeX expression could not be laid out as MathML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathError {
    /// The TeX source was empty or whitespace only.
    EmptySource,
    /// The TeX source exceeded [`MAX_MATH_TEX_BYTES`].
    SourceTooLarge { bytes: usize, limit: usize },
    /// The rendered MathML markup exceeded [`MAX_MATHML_BYTES`].
    OutputTooLarge { bytes: usize, limit: usize },
    /// The MathML renderer returned an error.
    RenderFailed(String),
    /// Mordant returned markup that was not valid XML.
    InvalidMathMl(String),
    /// The parsed markup has no `<math>` element (for example KaTeX returned
    /// its `<span class="katex-error">` fallback).
    MissingMathElement,
    /// The MathML contains `<merror>`.
    Merror,
    /// The MathML contains an element this native layout does not support.
    UnsupportedElement(String),
    /// The third-party renderer panicked; handled defensively.
    Panicked,
}

/// Testable result of attempting to render TeX to MathML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathRenderStatus {
    Rendered { mathml: String },
    Fallback { tex: String, error: MathError },
}

/// Typography/color inputs for native math layout.
#[derive(Clone, Debug)]
pub struct MathStyle {
    pub size: f32,
    pub color: Hsla,
    pub fallback_color: Hsla,
    /// Font family used for math glyphs; falls back to the surrounding font
    /// when `None`.
    pub font_family: Option<SharedString>,
}

impl MathStyle {
    pub fn new(size: f32, color: Hsla, fallback_color: Hsla) -> Self {
        Self {
            size,
            color,
            fallback_color,
            font_family: None,
        }
    }

    pub fn with_font_family(mut self, font_family: impl Into<SharedString>) -> Self {
        self.font_family = Some(font_family.into());
        self
    }
}

/// MathML element names emitted by katex-rs 0.4.1 plus common standard
/// wrappers. Unknown names trigger the readable TeX fallback rather than being
/// guessed at.
const SUPPORTED_ELEMENTS: &[&str] = &[
    "math",
    "semantics",
    "annotation",
    "annotation-xml",
    "mrow",
    "mi",
    "mn",
    "mo",
    "mtext",
    "ms",
    "mspace",
    "mfrac",
    "msqrt",
    "mroot",
    "msub",
    "msup",
    "msubsup",
    "munder",
    "mover",
    "munderover",
    "mmultiscripts",
    "mprescripts",
    "none",
    "mtable",
    "mtr",
    "mlabeledtr",
    "mtd",
    "menclose",
    "mstyle",
    "mpadded",
    "mphantom",
    "mglyph",
    "mfenced",
    "maction",
    "merror",
];

/// Whether `tag` is handled by the native layout engine.
pub fn is_supported_element(tag: &str) -> bool {
    SUPPORTED_ELEMENTS.contains(&tag)
}

#[derive(Debug)]
struct MathNode {
    name: String,
    text: String,
    attrs: Vec<(String, String)>,
    children: Vec<MathNode>,
}

impl MathNode {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn retained_bytes(&self) -> usize {
        std::mem::size_of::<MathNode>()
            + self.name.capacity()
            + self.text.capacity()
            + self
                .attrs
                .iter()
                .map(|(key, value)| {
                    key.capacity() + value.capacity() + 2 * std::mem::size_of::<String>()
                })
                .sum::<usize>()
            + self.children.capacity() * std::mem::size_of::<MathNode>()
            + self
                .children
                .iter()
                .map(Self::retained_bytes)
                .sum::<usize>()
    }
}

/// Validated, parsed MathML layout model shared through the bounded cache.
pub(crate) struct MathModel {
    markup: String,
    root: MathNode,
    node_bytes: usize,
}

impl MathModel {
    pub(crate) fn layout(&self, style: &MathStyle) -> AnyElement {
        layout_node(&self.root, style)
    }

    fn retained_bytes(&self) -> usize {
        self.markup.len() + self.node_bytes
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct MathModelKey {
    pub(crate) tex: String,
    pub(crate) display: bool,
}

struct MathCacheEntry {
    last_used: u64,
    model: Arc<MathModel>,
    bytes: usize,
}

/// Bounded LRU of validated math models keyed by normalized `(tex, display)`.
struct MathModelCache {
    entries: HashMap<MathModelKey, MathCacheEntry>,
    tick: u64,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl Default for MathModelCache {
    fn default() -> Self {
        Self::new(MAX_MATH_CACHE_ENTRIES, MAX_MATH_CACHE_BYTES)
    }
}

impl MathModelCache {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            tick: 0,
            total_bytes: 0,
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
        }
    }

    fn get(&mut self, key: &MathModelKey) -> Option<Arc<MathModel>> {
        self.tick = self.tick.wrapping_add(1);
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.tick;
        Some(entry.model.clone())
    }

    fn insert(&mut self, key: MathModelKey, model: Arc<MathModel>) {
        self.tick = self.tick.wrapping_add(1);
        let bytes = key.tex.len() + model.retained_bytes();
        let entry = MathCacheEntry {
            last_used: self.tick,
            model,
            bytes,
        };
        if let Some(previous) = self.entries.insert(key.clone(), entry) {
            self.total_bytes = self.total_bytes.saturating_sub(previous.bytes);
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes);

        while self.entries.len() > self.max_entries || self.total_bytes > self.max_bytes {
            let Some(oldest_key) = self
                .entries
                .iter()
                .filter(|(candidate, _)| **candidate != key || self.max_entries == 0)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(candidate, _)| candidate.clone())
            else {
                if let Some(removed) = self.entries.remove(&key) {
                    self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                }
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
            if self.entries.len() == 1 && self.total_bytes > self.max_bytes {
                if let Some(removed) = self.entries.remove(&key) {
                    self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                }
                break;
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
        self.tick = 0;
    }
}

static MATH_MODEL_CACHE: LazyLock<Mutex<MathModelCache>> =
    LazyLock::new(|| Mutex::new(MathModelCache::default()));

fn math_cache_lock() -> std::sync::MutexGuard<'static, MathModelCache> {
    MATH_MODEL_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Clear the process-wide validated math model cache.
///
/// Useful for explicit memory cleanup and tests; normal theme changes do not
/// need clearing because colors/typography are applied at element build time.
pub fn clear_math_cache() {
    math_cache_lock().clear();
}

static KATEX_CONTEXT: LazyLock<katex::KatexContext> =
    LazyLock::new(katex::KatexContext::default);

fn check_mathml_output_size(bytes: usize) -> Result<(), MathError> {
    if bytes > MAX_MATHML_BYTES {
        Err(MathError::OutputTooLarge {
            bytes,
            limit: MAX_MATHML_BYTES,
        })
    } else {
        Ok(())
    }
}

pub(crate) fn precheck_math_source(tex: &str) -> Result<(), MathError> {
    if tex.len() > MAX_MATH_TEX_BYTES {
        return Err(MathError::SourceTooLarge {
            bytes: tex.len(),
            limit: MAX_MATH_TEX_BYTES,
        });
    }
    if tex.trim().is_empty() {
        return Err(MathError::EmptySource);
    }
    Ok(())
}

/// Convert TeX to MathML with a shared `KatexContext` and no process cache.
///
/// Settings match Mordant 0.13's `render_math(..., "mathml")` path:
/// display mode as requested, MathML-only output, warn-and-continue strict
/// mode and trust disabled. Panics in the renderer are caught.
fn convert_tex_to_mathml(tex: &str, display: bool) -> Result<String, MathError> {
    precheck_math_source(tex)?;
    let trimmed = tex.trim();
    let settings = katex::Settings::builder()
        .display_mode(display)
        .output(katex::OutputFormat::Mathml)
        .strict(katex::StrictSetting::Mode(katex::StrictMode::Warn))
        .trust(katex::TrustSetting::Bool(false))
        .build();
    let rendered = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let context = &*KATEX_CONTEXT;
        katex::render_to_string(context, trimmed, &settings)
    }))
    .map_err(|_| MathError::Panicked)?;
    let markup = rendered.map_err(|error| MathError::RenderFailed(error.to_string()))?;
    check_mathml_output_size(markup.len())?;
    Ok(markup)
}

fn find_validated_math<'a, 'input>(
    document: &'a Document<'input>,
) -> Result<XmlNode<'a, 'input>, MathError> {
    let math = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "math")
        .ok_or(MathError::MissingMathElement)?;

    for node in math.descendants().filter(XmlNode::is_element) {
        let name = node.tag_name().name();
        if name == "merror" {
            return Err(MathError::Merror);
        }
        if !is_supported_element(name) {
            return Err(MathError::UnsupportedElement(name.to_string()));
        }
    }
    Ok(math)
}

fn build_math_node(node: XmlNode<'_, '_>) -> MathNode {
    let mut text = String::new();
    for child in node.children() {
        if child.is_text()
            && let Some(value) = child.text()
        {
            text.push_str(value);
        }
    }
    let attrs = node
        .attributes()
        .map(|attribute| (attribute.name().to_string(), attribute.value().to_string()))
        .collect();
    let children = node
        .children()
        .filter(XmlNode::is_element)
        .map(build_math_node)
        .collect();
    MathNode {
        name: node.tag_name().name().to_string(),
        text,
        attrs,
        children,
    }
}

fn build_math_model(tex: &str, display: bool) -> Result<MathModel, MathError> {
    let markup = convert_tex_to_mathml(tex, display)?;
    let document = Document::parse(&markup)
        .map_err(|error| MathError::InvalidMathMl(error.to_string()))?;
    let math = find_validated_math(&document)?;
    let root = build_math_node(math);
    let node_bytes = root.retained_bytes();
    Ok(MathModel {
        markup,
        root,
        node_bytes,
    })
}

fn math_model_for_tex(tex: &str, display: bool) -> Result<Arc<MathModel>, MathError> {
    precheck_math_source(tex)?;
    let normalized = tex.trim();
    let key = MathModelKey {
        tex: normalized.to_owned(),
        display,
    };
    if let Some(model) = math_cache_lock().get(&key) {
        return Ok(model);
    }
    // Convert/parse outside the lock so one slow formula does not serialize
    // other lookups. The GPUI scheduler coalesces identical pending/active
    // keys; direct callers of this helper may still convert the same formula
    // concurrently, which is harmless because each inserts an equivalent model.
    let model = Arc::new(build_math_model(normalized, display)?);
    math_cache_lock().insert(key, model.clone());
    Ok(model)
}

/// Look up an already validated model without converting on this thread.
pub(crate) fn cached_math_model(
    tex: &str,
    display: bool,
) -> Result<Option<Arc<MathModel>>, MathError> {
    precheck_math_source(tex)?;
    let key = MathModelKey {
        tex: tex.trim().to_owned(),
        display,
    };
    Ok(math_cache_lock().get(&key))
}

/// Convert/validate on the calling thread; callers on the UI path must invoke
/// this only from a background executor task.
pub(crate) fn convert_math_model(
    tex: &str,
    display: bool,
) -> Result<Arc<MathModel>, MathError> {
    math_model_for_tex(tex, display)
}

/// Look up the cache entry for an already-normalized key without converting.
pub(crate) fn cached_math_model_for_key(
    key: &MathModelKey,
) -> Result<Option<Arc<MathModel>>, MathError> {
    precheck_math_source(&key.tex)?;
    Ok(math_cache_lock().get(key))
}

/// Convert TeX to validated MathML, sharing the bounded model cache.
pub fn render_mathml_for_tex(tex: &str, display: bool) -> Result<String, MathError> {
    let model = math_model_for_tex(tex, display)?;
    Ok(model.markup.clone())
}

/// Classify how TeX will be presented.
pub fn math_render_status(tex: &str, display: bool) -> MathRenderStatus {
    match render_mathml_for_tex(tex, display) {
        Ok(mathml) => MathRenderStatus::Rendered { mathml },
        Err(error) => MathRenderStatus::Fallback {
            tex: tex.trim().to_string(),
            error,
        },
    }
}

/// Parse and validate MathML safely.
///
/// Rejects non-XML, markup without `<math>`, `<merror>` and unsupported
/// elements. Parsing happens once per call; hot layout paths use the validated
/// model cache instead.
pub fn validate_mathml(mathml: &str) -> Result<(), MathError> {
    let document =
        Document::parse(mathml).map_err(|error| MathError::InvalidMathMl(error.to_string()))?;
    find_validated_math(&document)?;
    Ok(())
}

/// Element tag names in a MathML document, in document order.
///
/// Exposed for tests and diagnostics; validates the markup first.
pub fn mathml_element_names(mathml: &str) -> Result<Vec<String>, MathError> {
    let document =
        Document::parse(mathml).map_err(|error| MathError::InvalidMathMl(error.to_string()))?;
    find_validated_math(&document)?;
    Ok(document
        .descendants()
        .filter(XmlNode::is_element)
        .map(|node| node.tag_name().name().to_string())
        .collect())
}

/// Lay out the math in `tex` natively, or return a subtle literal-TeX fallback.
///
/// This synchronous diagnostic/test helper uses the bounded model cache; the
/// live GPUI renderers convert on the background executor instead.
pub fn math_element(tex: &str, display: bool, style: &MathStyle) -> AnyElement {
    match math_model_for_tex(tex, display) {
        Ok(model) => model.layout(style),
        Err(_) => literal_math_fallback(tex.trim(), style),
    }
}

/// Lay out validated MathML natively. Returns `None` if parsing fails.
pub fn mathml_element(mathml: &str, style: &MathStyle) -> Option<AnyElement> {
    let document = Document::parse(mathml).ok()?;
    let math = find_validated_math(&document).ok()?;
    let root = build_math_node(math);
    Some(layout_node(&root, style))
}

/// Literal TeX rendering used while conversion is pending.
///
/// No warning glyph or error underline is shown so streaming/incomplete math
/// does not flash an error state before the background conversion completes.
pub(crate) fn literal_math_pending(tex: &str, style: &MathStyle) -> AnyElement {
    let mut text = div()
        .text_size(px(style.size))
        .text_color(style.color)
        .child(tex.to_string());
    if let Some(font) = &style.font_family {
        text = text.font_family(font.clone());
    }
    text.into_any_element()
}

/// Literal TeX rendering used when MathML rendering/validation fails.
///
/// The text remains readable and copyable through the enclosing node's source
/// fallback; a single subtle warning glyph and error-colored underline mark
/// that the formula could not be typeset without flashing a large error box.
pub fn literal_math_fallback(tex: &str, style: &MathStyle) -> AnyElement {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(3.))
        .text_size(px(style.size))
        .text_color(style.color);
    if let Some(font) = &style.font_family {
        row = row.font_family(font.clone());
    }
    row.child(
        div()
            .text_size(px((style.size * 0.75).max(9.)))
            .text_color(style.fallback_color)
            .child("\u{26a0}"),
    )
    .child(
        div()
            .border_b_1()
            .border_color(style.fallback_color)
            .child(tex.to_string()),
    )
    .into_any_element()
}

fn math_row(size: f32, color: Hsla, font_family: Option<&SharedString>) -> gpui_kit::Div {
    let mut row = div()
        .flex()
        .items_center()
        .text_size(px(size))
        .text_color(color);
    if let Some(font) = font_family {
        row = row.font_family(font.clone());
    }
    row
}

fn math_column() -> gpui_kit::Div {
    div().flex().flex_col().items_center()
}

fn layout_node(node: &MathNode, style: &MathStyle) -> AnyElement {
    let size = style.size;
    let color = style.color;
    let font = style.font_family.as_ref();
    let name = node.name.as_str();
    let mut children = node
        .children
        .iter()
        .filter(|child| !matches!(child.name.as_str(), "annotation" | "annotation-xml"));
    let small = size * 0.72;
    let empty = || div().into_any_element();
    let item = |child: &MathNode, size: f32| {
        layout_node(
            child,
            &MathStyle {
                size,
                ..style.clone()
            },
        )
    };

    if matches!(
        name,
        "annotation" | "annotation-xml" | "none" | "mprescripts"
    ) {
        return div().into_any_element();
    }

    match name {
        "math" | "mrow" | "mstyle" | "mpadded" | "mphantom" | "mmultiscripts" | "maction"
        | "mfenced" => math_row(size, color, font)
            .children(children.map(|child| item(child, size)))
            .into_any_element(),
        "semantics" => {
            // Presentation MathML is the first child; annotations describe the
            // source. Our filter above already drops annotations.
            let first = children.next();
            match first {
                Some(child) => item(child, size),
                None => math_row(size, color, font).into_any_element(),
            }
        }
        "mi" | "mn" | "mo" | "mtext" | "ms" => {
            let text = node.text.clone();
            let italic = name == "mi"
                && text.chars().count() == 1
                && node.attr("mathvariant") != Some("normal");
            let mut token = math_row(size, color, font).child(text);
            if italic {
                token = token.italic();
            }
            if name == "mo" {
                token = token.px(px(size * 0.07));
            }
            token.into_any_element()
        }
        "mglyph" => {
            let alt = node.attr("alt").unwrap_or_default().to_owned();
            math_row(size, color, font).child(alt).into_any_element()
        }
        "menclose" => math_row(size, color, font)
            .border_1()
            .border_color(color)
            .px(px(2.))
            .children(children.map(|child| item(child, size)))
            .into_any_element(),
        "mfrac" => {
            let numerator = children
                .next()
                .map(|child| item(child, size * 0.84))
                .unwrap_or_else(empty);
            let denominator = children
                .next()
                .map(|child| item(child, size * 0.84))
                .unwrap_or_else(empty);
            let mut fraction = math_column()
                .gap(px(1.))
                .child(div().px(px(3.)).child(numerator));
            if node.attr("linethickness") != Some("0px") {
                fraction = fraction.child(div().w_full().h(px(1.)).bg(color));
            }
            fraction
                .child(div().px(px(3.)).child(denominator))
                .into_any_element()
        }
        "msqrt" | "mroot" => {
            let mut radical = math_row(size, color, font);
            let radicand = if name == "mroot" {
                let base = children
                    .next()
                    .map(|child| item(child, size))
                    .unwrap_or_else(empty);
                if let Some(index) = children.next() {
                    radical = radical.child(math_column().child(item(index, small)));
                }
                base
            } else {
                math_row(size, color, font)
                    .children(children.map(|child| item(child, size)))
                    .into_any_element()
            };
            radical
                .child(
                    math_row(size, color, font)
                        .text_size(px(size * 1.2))
                        .child("\u{221a}"),
                )
                .child(
                    div()
                        .border_t_1()
                        .border_color(color)
                        .pr(px(2.))
                        .child(radicand),
                )
                .into_any_element()
        }
        "msub" | "msup" | "msubsup" => {
            let base = children
                .next()
                .map(|child| item(child, size))
                .unwrap_or_else(empty);
            let mut scripts = div().flex().flex_col().items_start();
            let first = children.next();
            let second = children.next();
            if let Some(sup) = if name == "msup" { first } else { second } {
                scripts = scripts.child(item(sup, small));
            }
            if let Some(sub) = first.filter(|_| name != "msup") {
                scripts = scripts.child(item(sub, small));
            }
            let expression = math_row(size, color, font).child(base);
            match name {
                "msub" => expression.child(scripts.self_end()),
                "msup" => expression.child(scripts.self_start()),
                _ => expression.child(scripts),
            }
            .min_h(px(size * 1.35))
            .into_any_element()
        }
        "munder" | "mover" | "munderover" => {
            let base = children
                .next()
                .map(|child| item(child, size))
                .unwrap_or_else(empty);
            let first = children.next();
            let upper = if name == "mover" {
                first
            } else {
                children.next()
            };
            let mut stack = math_column();
            if let Some(upper) = upper {
                stack = stack.child(item(upper, small));
            }
            stack = stack.child(base);
            if let Some(lower) = first.filter(|_| name != "mover") {
                stack = stack.child(item(lower, small));
            }
            stack.into_any_element()
        }
        "mtable" => {
            let rows: Vec<Vec<&MathNode>> = children
                .map(|row| {
                    row.children
                        .iter()
                        .filter(|child| {
                            !matches!(child.name.as_str(), "annotation" | "annotation-xml")
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            math_row(size, color, font)
                .gap(px(size * 0.55))
                .children((0..columns).map(|index| {
                    math_column().gap(px(2.)).children(rows.iter().map(|row| {
                        div()
                            .min_h(px(size))
                            .children(row.get(index).map(|node| item(*node, size)))
                    }))
                }))
                .into_any_element()
        }
        "mtr" | "mlabeledtr" | "mtd" => math_row(size, color, font)
            .gap(px(size * 0.55))
            .children(children.map(|child| item(child, size)))
            .into_any_element(),
        "mspace" => {
            let width = node
                .attr("width")
                .and_then(|width| width.strip_suffix("em"))
                .and_then(|width| width.parse::<f32>().ok())
                .unwrap_or(0.15);
            div()
                .w(px(width.clamp(0., 4.) * size))
                .h(px(size * 0.6))
                .into_any_element()
        }
        _ => math_row(size, color, font)
            .children(children.map(|child| item(child, size)))
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::black;

    fn style() -> MathStyle {
        MathStyle::new(16., black(), black())
    }

    #[test]
    fn inline_and_display_math_render_to_mathml() {
        let inline = render_mathml_for_tex("x^2 + y_i", false).expect("inline mathml");
        assert!(inline.contains("<math"), "{inline}");
        assert!(inline.contains("<msup"), "{inline}");
        assert!(inline.contains("<msub"), "{inline}");

        let display = render_mathml_for_tex(r"\frac{1}{2}", true).expect("display mathml");
        assert!(display.contains("<math"), "{display}");
        assert!(display.contains("display=\"block\""), "{display}");
        assert!(display.contains("<mfrac"), "{display}");

        let status = math_render_status(r"\sqrt{2}", false);
        assert!(matches!(status, MathRenderStatus::Rendered { .. }));
    }

    #[test]
    fn malformed_tex_and_merror_fall_back() {
        assert!(matches!(
            render_mathml_for_tex("", false),
            Err(MathError::EmptySource)
        ));

        let malformed = math_render_status(r"\frac{1}{", false);
        assert!(
            matches!(malformed, MathRenderStatus::Fallback { ref tex, .. } if tex == r"\frac{1}{"),
            "{malformed:?}"
        );

        assert_eq!(
            validate_mathml(
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><merror><mtext>bad</mtext></merror></math>"#
            ),
            Err(MathError::Merror)
        );
        assert_eq!(
            validate_mathml("<math><mrow><mi>x</mi></mrow></math>"),
            Ok(())
        );
        assert!(matches!(
            validate_mathml("<math><unknown/></math>"),
            Err(MathError::UnsupportedElement(_))
        ));
        assert_eq!(
            validate_mathml(r#"<span class="katex-error">bad</span>"#),
            Err(MathError::MissingMathElement)
        );
    }

    fn math_nodes_in(source: &str) -> Vec<(String, bool)> {
        use mordant::ast::{Arena, KindData, NodeRef};
        use mordant::math::{MathData, MathParserOptions, math_parser_extension};
        use mordant::parser::{Options, Parser, ParserExtension as _};
        use mordant::text::BasicReader;

        fn walk(arena: &Arena, node_ref: NodeRef, found: &mut Vec<(String, bool)>) {
            let node = &arena[node_ref];
            if let KindData::Extension(data) = node.kind_data()
                && let Some(math) = data.as_any().downcast_ref::<MathData>()
            {
                found.push((math.latex().to_string(), math.display()));
            }
            for child in node.children(arena) {
                walk(arena, child, found);
            }
        }

        let extension = mordant::parser::parser_extension(move |parser: &mut Parser| {
            math_parser_extension(MathParserOptions::default()).apply(parser);
        });
        let parser = Parser::with_extensions(Options::default(), extension);
        let mut reader = BasicReader::new(source);
        let (arena, root) = parser.parse(&mut reader);
        let mut found = Vec::new();
        walk(&arena, root, &mut found);
        found
    }

    #[test]
    fn currency_prose_and_escaped_dollars_stay_text() {
        assert!(math_nodes_in("$5 and $10").is_empty());
        assert!(math_nodes_in(r"$5 and $10.").is_empty());
        assert!(math_nodes_in(r"Cost \$5 and \$10.").is_empty());
        assert!(math_nodes_in("$5").is_empty());

        let math = math_nodes_in("Inline $x^2$ done.");
        assert_eq!(math, vec![("x^2".to_string(), false)]);

        let display = math_nodes_in("$$\\frac{1}{2}$$");
        assert_eq!(display, vec![("\\frac{1}{2}".to_string(), true)]);
    }

    #[gpui_kit::test]
    fn currency_prose_and_escaped_dollars_render_as_text_in_text_view(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_base::text::{MarkdownBackend, MordantOptions, TextViewState};
        use gpui_kit::AppContext as _;

        cx.update(gpui_base::init);
        for (source, expected) in [
            ("$5 and $10", "$5 and $10"),
            (r"Cost \$5 and \$10.", "Cost $5 and $10."),
        ] {
            let state = cx.update(|cx| {
                cx.new(|cx| {
                    TextViewState::markdown_with_backend(
                        source,
                        MarkdownBackend::Mordant,
                        MordantOptions::default(),
                        cx,
                    )
                })
            });
            cx.run_until_parked();
            state.read_with(cx, |state, _| {
                let rendered = state.rendered_text();
                assert_eq!(rendered.source(), source);
                assert_eq!(rendered.as_str().trim_end(), expected);
            });
        }
    }

    #[test]
    fn basic_layout_mapping_covers_common_constructs() {
        let fraction = render_mathml_for_tex(r"\frac{a}{b}", false).unwrap();
        let fraction_tags = mathml_element_names(&fraction).unwrap();
        assert!(fraction_tags.contains(&"mfrac".to_string()));
        assert!(fraction_tags.contains(&"mi".to_string()));

        let root = render_mathml_for_tex(r"\sqrt{x}", false).unwrap();
        assert!(
            mathml_element_names(&root)
                .unwrap()
                .contains(&"msqrt".to_string())
        );

        let script = render_mathml_for_tex(r"x_a^b", false).unwrap();
        assert!(
            mathml_element_names(&script)
                .unwrap()
                .contains(&"msubsup".to_string())
        );

        let matrix =
            render_mathml_for_tex(r"\begin{matrix}a & b\\ c & d\end{matrix}", true).unwrap();
        let matrix_tags = mathml_element_names(&matrix).unwrap();
        assert!(matrix_tags.contains(&"mtable".to_string()));
        assert!(matrix_tags.contains(&"mtr".to_string()));
        assert!(matrix_tags.contains(&"mtd".to_string()));

        // Building the native element does not panic for supported and
        // fallback inputs.
        let _ = math_element(r"\frac{a}{b}", false, &style());
        let _ = math_element(r"\frac{1}{", false, &style());
    }

    #[test]
    fn model_cache_shares_validated_layout_models() {
        let tex = r"\sum_{i=1}^{n} x_i^2 + \frac{1}{2}";
        let first = math_model_for_tex(tex, true).expect("model");
        let second = math_model_for_tex(&format!("  {tex}\n"), true).expect("cached model");
        assert!(
            Arc::ptr_eq(&first, &second),
            "normalized (tex, display) shares one cached Arc model"
        );
        let _ = first.layout(&style());
        assert!(matches!(
            cached_math_model(tex, true),
            Ok(Some(_))
        ));
        assert!(matches!(cached_math_model(tex, false), Ok(None)));
    }

    #[test]
    fn source_and_output_caps_fall_back_without_conversion() {
        let huge = "x".repeat(MAX_MATH_TEX_BYTES + 1);
        assert_eq!(
            precheck_math_source(&huge),
            Err(MathError::SourceTooLarge {
                bytes: huge.len(),
                limit: MAX_MATH_TEX_BYTES,
            })
        );
        assert!(matches!(
            render_mathml_for_tex(&huge, false),
            Err(MathError::SourceTooLarge { .. })
        ));
        let status = math_render_status(&huge, false);
        assert!(
            matches!(status, MathRenderStatus::Fallback { ref tex, error: MathError::SourceTooLarge { .. } } if tex.len() == huge.len()),
            "{status:?}"
        );
        assert_eq!(precheck_math_source(" \n\t "), Err(MathError::EmptySource));
        assert_eq!(precheck_math_source(&"x".repeat(MAX_MATH_TEX_BYTES)), Ok(()));

        assert_eq!(check_mathml_output_size(MAX_MATHML_BYTES), Ok(()));
        assert_eq!(
            check_mathml_output_size(MAX_MATHML_BYTES + 1),
            Err(MathError::OutputTooLarge {
                bytes: MAX_MATHML_BYTES + 1,
                limit: MAX_MATHML_BYTES,
            })
        );
    }

    #[test]
    fn malformed_mathml_html_and_prohibited_elements_fall_back() {
        assert!(matches!(
            validate_mathml("<math><mi>x"),
            Err(MathError::InvalidMathMl(_))
        ));
        assert!(matches!(
            validate_mathml(r#"<span class="katex-error">bad</span>"#),
            Err(MathError::MissingMathElement)
        ));
        assert_eq!(
            validate_mathml(
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><merror><mtext>bad</mtext></merror></math>"#
            ),
            Err(MathError::Merror)
        );
        assert!(matches!(
            validate_mathml("<math><mrow><unknown/></mrow></math>"),
            Err(MathError::UnsupportedElement(_))
        ));
        assert!(mathml_element("<math><merror/></math>", &style()).is_none());
        assert!(mathml_element("<span>not math</span>", &style()).is_none());
        assert!(mathml_element("<math><mi>x", &style()).is_none());
        assert!(mathml_element("<math><mrow><mi>x</mi></mrow></math>", &style()).is_some());

        let malformed = render_mathml_for_tex(r"\frac{1}{", false);
        assert!(
            matches!(malformed, Err(MathError::RenderFailed(_))),
            "{malformed:?}"
        );
    }

    #[test]
    fn model_cache_is_bounded_by_entries_and_bytes() {
        let mut cache = MathModelCache::new(2, MAX_MATH_CACHE_BYTES);
        let keys: Vec<_> = (0..4)
            .map(|ix| MathModelKey {
                tex: format!("x_{ix}"),
                display: false,
            })
            .collect();
        let models: Vec<_> = (0..4)
            .map(|ix| {
                Arc::new(build_math_model(&format!("x_{ix}"), false).expect("model"))
            })
            .collect();
        for (key, model) in keys.iter().zip(models.iter()) {
            cache.insert(key.clone(), model.clone());
        }
        assert_eq!(cache.len(), 2, "entry cap enforced");
        assert!(cache.get(&keys[0]).is_none(), "oldest entry evicted");
        assert!(cache.get(&keys[3]).is_some(), "newest entry retained");
        assert!(cache.total_bytes() <= MAX_MATH_CACHE_BYTES);

        let mut byte_cache = MathModelCache::new(10, 8);
        byte_cache.insert(keys[0].clone(), models[0].clone());
        assert_eq!(byte_cache.len(), 0, "oversized single entry is dropped");
        assert_eq!(byte_cache.total_bytes(), 0);
    }

    #[test]
    fn cache_eviction_and_replacement_release_shared_model_references() {
        let mut cache = MathModelCache::new(1, MAX_MATH_CACHE_BYTES);
        let key_a = MathModelKey {
            tex: "x".into(),
            display: false,
        };
        let key_b = MathModelKey {
            tex: "y".into(),
            display: false,
        };
        let model_a = Arc::new(build_math_model("x", false).expect("model a"));
        let model_b = Arc::new(build_math_model("y", false).expect("model b"));
        let model_b_old = model_b.clone();

        cache.insert(key_a.clone(), model_a.clone());
        assert_eq!(
            Arc::strong_count(&model_a),
            2,
            "cache holds one strong reference"
        );
        cache.insert(key_b.clone(), model_b);
        assert_eq!(
            Arc::strong_count(&model_a),
            1,
            "eviction releases the cache's strong reference"
        );
        assert_eq!(Arc::strong_count(&model_b_old), 2);

        // Replacing an existing key releases the old cached payload.
        let replacement = Arc::new(build_math_model("y", false).expect("replacement"));
        cache.insert(key_b, replacement.clone());
        assert_eq!(
            Arc::strong_count(&model_b_old),
            1,
            "key replacement releases the previous cached model"
        );
        assert_eq!(Arc::strong_count(&replacement), 2);

        cache.clear();
        assert_eq!(Arc::strong_count(&replacement), 1);
    }

    #[test]
    fn model_cache_is_thread_safe_and_poison_safe() {
        let cache = Arc::new(Mutex::new(MathModelCache::new(8, MAX_MATH_CACHE_BYTES)));
        let mut handles = Vec::new();
        for worker in 0..4 {
            let cache = cache.clone();
            handles.push(std::thread::spawn(move || {
                for ix in 0..8 {
                    let tex = format!("a{worker} + b{ix}");
                    let key = MathModelKey {
                        tex: tex.clone(),
                        display: ix % 2 == 0,
                    };
                    let model = Arc::new(build_math_model(&tex, ix % 2 == 0).expect("model"));
                    let mut guard = cache.lock().unwrap_or_else(|p| p.into_inner());
                    guard.insert(key.clone(), model);
                    let _ = guard.get(&key);
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker thread");
        }
        let guard = cache.lock().unwrap_or_else(|p| p.into_inner());
        assert!(guard.len() <= 8);
        assert!(guard.total_bytes() <= MAX_MATH_CACHE_BYTES);

        // Poisoning the lock must not wedge future cache access.
        let poisoned = Arc::new(Mutex::new(MathModelCache::new(2, MAX_MATH_CACHE_BYTES)));
        let clone = poisoned.clone();
        let _ = std::thread::spawn(move || {
            let _guard = clone.lock().unwrap();
            panic!("simulate poisoned cache lock");
        })
        .join();
        let mut recovered = poisoned.lock().unwrap_or_else(|p| p.into_inner());
        recovered.insert(
            MathModelKey {
                tex: "x".into(),
                display: false,
            },
            Arc::new(build_math_model("x", false).expect("model")),
        );
        assert_eq!(recovered.len(), 1);
    }

    #[test]
    fn layout_model_maps_common_constructs_without_reparsing() {
        let model = math_model_for_tex(r"\frac{a}{b} + \sqrt{x} + x_a^b", false).unwrap();
        assert_eq!(model.root.name, "math");
        let _ = model.layout(&style());

        let matrix = math_model_for_tex(r"\begin{matrix}a & b\\ c & d\end{matrix}", true).unwrap();
        assert!(matrix.root.children.iter().any(|child| child.name == "semantics"
            || child.name == "mrow"
            || child.name == "mtable"));
        let _ = matrix.layout(&style());
    }
}
