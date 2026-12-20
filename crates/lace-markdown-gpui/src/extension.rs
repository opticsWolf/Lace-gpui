//! Native renderers for the opaque extension nodes produced by the Mordant
//! backend in `gpui-base`:
//!
//! - `frontmatter` -> native metadata card (expanded in the viewer, compact in
//!   chat; invalid/empty YAML falls back to literal source);
//! - `math.block` / `math.inline` -> native MathML layout via [`crate::math`],
//!   with literal-TeX fallback. Conversion runs on GPUI's background executor
//!   through a per-app bounded, keyed scheduler
//!   ([`crate::math::MAX_PENDING_MATH_CONVERSIONS`] pending distinct keys and
//!   [`crate::math::MAX_CONCURRENT_MATH_CONVERSIONS`] active conversions):
//!   identical `(normalized tex, display)` requests share one background
//!   conversion, dead or superseded waiters are dropped before conversion,
//!   and a generation/current-input guard filters publication. The validated
//!   model cache is separately bounded; a live node retains its own
//!   `Arc<MathModel>` outside the cache until its input changes or its keyed
//!   state is dropped. While pending or streaming the node shows plain literal
//!   TeX, and only completed failures add the subtle error marker;
//! - unknown opaque kinds (including `html.block`/`html.inline` when raw HTML
//!   is explicitly enabled) are left to `TextView`'s default plain/Markdown
//!   fallback, which preserves their exact source range and selectable text.
//!   No raw HTML is ever executed.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, LazyLock};

use gpui_base::{
    Button, DocumentExtensionContext, DocumentExtensionRegistry, FRONTMATTER_EXTENSION_KIND,
    FrontmatterData, InlineElement, InlineRenderContext, MATH_BLOCK_EXTENSION_KIND,
    MATH_INLINE_EXTENSION_KIND, MathExtensionData, TestSupportExt as _,
};
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div, px,
};

use crate::math::{
    MAX_CONCURRENT_MATH_CONVERSIONS, MAX_PENDING_MATH_CONVERSIONS, MathError, MathModel,
    MathModelKey, MathStyle, cached_math_model, cached_math_model_for_key, convert_math_model,
    literal_math_fallback, literal_math_pending, precheck_math_source,
};
use crate::theme::MarkdownPalette;

/// Pure view-model of a frontmatter card, also useful for tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontmatterCardModel {
    pub entries: Vec<(String, String)>,
    pub hidden_count: usize,
    pub source_fallback: String,
}

/// Build the frontmatter card model from parsed `FrontmatterData`.
///
/// In compact (chat) mode only the first three entries are shown and the rest
/// are counted; when no mapping entries parsed, the raw YAML or original
/// source is shown as a literal fallback.
pub fn frontmatter_card_model(data: &FrontmatterData, compact: bool) -> FrontmatterCardModel {
    let total = data.entries.len();
    let take = if compact { total.min(3) } else { total };
    FrontmatterCardModel {
        entries: data.entries.iter().take(take).cloned().collect(),
        hidden_count: total - take,
        source_fallback: if data.raw_yaml.is_empty() {
            String::new()
        } else {
            data.raw_yaml.clone()
        },
    }
}

/// Build the default viewer registry (expanded frontmatter card + math).
pub fn document_extensions() -> DocumentExtensionRegistry {
    build_registry(false)
}

/// Build the compact chat registry (compact frontmatter card + math).
pub fn compact_document_extensions() -> DocumentExtensionRegistry {
    build_registry(true)
}

/// Return a process-cached, shared registry for the requested frontmatter mode.
///
/// Sharing the same `Arc` matters for `TextViewState::set_document_extensions`,
/// which compares the supplied `Arc` pointer to avoid redundant notifications
/// on every frame.
pub fn registry_arc(compact_frontmatter: bool) -> &'static Arc<DocumentExtensionRegistry> {
    static VIEWER: LazyLock<Arc<DocumentExtensionRegistry>> =
        LazyLock::new(|| Arc::new(document_extensions()));
    static CHAT: LazyLock<Arc<DocumentExtensionRegistry>> =
        LazyLock::new(|| Arc::new(compact_document_extensions()));
    if compact_frontmatter { &CHAT } else { &VIEWER }
}

fn build_registry(compact_frontmatter: bool) -> DocumentExtensionRegistry {
    DocumentExtensionRegistry::default()
        .block_renderer(FRONTMATTER_EXTENSION_KIND, move |context, window, cx| {
            render_frontmatter(context, compact_frontmatter, window, cx)
        })
        .block_renderer(MATH_BLOCK_EXTENSION_KIND, render_math_block)
        .inline_renderer(MATH_INLINE_EXTENSION_KIND, render_math_inline)
}

/// Keyed interaction state for one rendered frontmatter card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FrontmatterCardState {
    show_all: bool,
    show_source: bool,
}

impl FrontmatterCardState {
    fn toggle_show_all(&mut self) {
        self.show_all = !self.show_all;
    }

    fn toggle_source(&mut self) {
        self.show_source = !self.show_source;
    }
}

fn frontmatter_identity_hash(
    compact: bool,
    source_range: Option<Range<usize>>,
    source_snippet: &str,
    data: &FrontmatterData,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    "lace-frontmatter-card".hash(&mut hasher);
    compact.hash(&mut hasher);
    source_range
        .map(|range| (range.start, range.end))
        .hash(&mut hasher);
    source_snippet.hash(&mut hasher);
    data.raw_yaml.hash(&mut hasher);
    data.entries.hash(&mut hasher);
    hasher.finish()
}

fn frontmatter_card_label(
    accessible_name: &str,
    total_entries: usize,
    hidden_now: usize,
    showing_source: bool,
    showing_all: bool,
) -> String {
    let base = if accessible_name.is_empty() {
        "Frontmatter"
    } else {
        accessible_name
    };
    if total_entries == 0 {
        return base.to_string();
    }
    let noun = if total_entries == 1 {
        "entry"
    } else {
        "entries"
    };
    if showing_source {
        format!("{base} source, {total_entries} {noun}")
    } else if hidden_now > 0 {
        format!("{base}, {total_entries} {noun}, {hidden_now} hidden")
    } else if showing_all {
        format!("{base}, {total_entries} {noun}, showing all")
    } else {
        format!("{base}, {total_entries} {noun}")
    }
}

fn frontmatter_disclosure_text(show_all: bool, hidden_count: usize) -> String {
    if show_all {
        "Show less".to_string()
    } else {
        format!("Show all ({hidden_count} more)")
    }
}

fn frontmatter_disclosure_aria_label(show_all: bool, hidden_count: usize) -> String {
    if show_all {
        "Show fewer frontmatter entries".to_string()
    } else {
        format!("Show all frontmatter entries ({hidden_count} hidden)")
    }
}

fn frontmatter_source_button_text(show_source: bool) -> &'static str {
    if show_source { "Fields" } else { "Source" }
}

fn frontmatter_source_aria_label(show_source: bool) -> &'static str {
    if show_source {
        "Show frontmatter fields"
    } else {
        "Show frontmatter source"
    }
}

#[allow(clippy::too_many_arguments)]
fn frontmatter_control<F>(
    id: ElementId,
    debug_selector: &'static str,
    text: impl Into<SharedString>,
    aria_label: impl Into<SharedString>,
    active: bool,
    palette: &MarkdownPalette,
    on_click: F,
) -> Button
where
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let hover_bg = palette.foreground.opacity(0.08);
    let link = palette.link;
    let foreground = palette.foreground;
    let muted_foreground = palette.muted_foreground;
    let border = palette.border;
    let code_background = palette.code_background;
    let radius_small = palette.radius_small;
    let text: SharedString = text.into();
    Button::new(id)
        .debug_selector(move || debug_selector.to_string())
        .cursor_pointer()
        .px(px(6.))
        .py(px(2.))
        .rounded(radius_small)
        .border_1()
        .border_color(if active { link } else { border })
        .bg(if active {
            link.opacity(0.16)
        } else {
            code_background
        })
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(if active { foreground } else { muted_foreground })
        .hover(move |style| style.bg(hover_bg))
        .focus(move |style| style.border_color(link))
        .accessibility_label(aria_label)
        .aria_expanded(active)
        .on_click(on_click)
        .child(text)
}

fn render_frontmatter(
    context: &DocumentExtensionContext<'_>,
    compact: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let palette = MarkdownPalette::from_theme(theme);
    let empty = FrontmatterData::default();
    let data = context.data::<FrontmatterData>().unwrap_or(&empty);
    let model = frontmatter_card_model(data, compact);
    let total_entries = data.entries.len();

    // Key the interaction state to this node's identity, source content and
    // compact mode. Changing any of these (including streaming content changes
    // at the same offset) starts a fresh default card instead of leaking a
    // previous block's expansion or source state.
    let source_snippet = context.source_snippet().unwrap_or_else(|| context.text());
    let identity = frontmatter_identity_hash(compact, context.source_range(), source_snippet, data);
    let state_key = ElementId::Name(format!("lace-frontmatter-state-{identity:016x}").into());
    let state_entity: Entity<FrontmatterCardState> =
        window.use_keyed_state(state_key, cx, |_, _| FrontmatterCardState::default());
    let (requested_show_all, requested_show_source) = {
        let state = state_entity.read(cx);
        (state.show_all, state.show_source)
    };

    let has_entries = total_entries > 0;
    let raw_source = if data.raw_yaml.is_empty() {
        context.source_snippet().unwrap_or("")
    } else {
        data.raw_yaml.as_str()
    };
    let source_available = has_entries && !raw_source.is_empty();
    let can_expand = compact && model.hidden_count > 0;
    let show_all = can_expand && requested_show_all;
    let show_source = source_available && requested_show_source;

    let entries: &[(String, String)] = if compact && !show_all {
        &model.entries
    } else {
        &data.entries
    };
    let hidden_now = total_entries.saturating_sub(entries.len());
    let accessible_name = context.accessibility_name();
    let base_name = if accessible_name.is_empty() {
        "Frontmatter"
    } else {
        accessible_name
    };
    let card_label =
        frontmatter_card_label(base_name, total_entries, hidden_now, show_source, show_all);

    let card_id = ElementId::Name(format!("lace-frontmatter-card-{identity:016x}").into());
    let mut card = div()
        .id(card_id)
        .test_support()
        .role(Role::Group)
        .aria_label(card_label)
        .debug_selector(|| "lace-frontmatter-card".into())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(12.))
        .py(px(8.))
        .rounded(palette.radius)
        .border_1()
        .border_color(palette.border)
        .bg(palette.card_background());

    card = card.child(
        div()
            .text_size(px(11.))
            .text_color(palette.muted_foreground)
            .child("Frontmatter"),
    );

    if !has_entries {
        let fallback = if model.source_fallback.is_empty() {
            context.text().to_string()
        } else {
            model.source_fallback.clone()
        };
        card = card.child(
            div()
                .debug_selector(|| "lace-frontmatter-fallback".into())
                .font_family(palette.mono_font.clone())
                .text_size(palette.mono_size)
                .text_color(palette.foreground)
                .child(fallback),
        );
        return card.into_any_element();
    }

    if show_source {
        let source_id =
            ElementId::Name(format!("lace-frontmatter-source-group-{identity:016x}").into());
        card = card.child(
            div()
                .id(source_id)
                .test_support()
                .role(Role::Group)
                .aria_label(format!("{base_name} source"))
                .debug_selector(|| "lace-frontmatter-source".into())
                .w_full()
                .font_family(palette.mono_font.clone())
                .text_size(palette.mono_size)
                .text_color(palette.foreground)
                .child(raw_source.to_string()),
        );
    } else {
        let mut entries_container = div()
            .debug_selector(|| "lace-frontmatter-entries".into())
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.));
        for (index, (key, value)) in entries.iter().enumerate() {
            let entry_id =
                ElementId::Name(format!("lace-frontmatter-entry-{identity:016x}-{index}").into());
            entries_container = entries_container.child(
                div()
                    .id(entry_id)
                    .test_support()
                    .role(Role::Group)
                    .aria_label(format!("{key}: {value}"))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w(px(72.))
                            .text_size(px(12.))
                            .text_color(palette.muted_foreground)
                            .child(key.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(palette.foreground)
                            .child(value.clone()),
                    ),
            );
        }
        card = card.child(entries_container);
    }

    let show_disclosure = can_expand && !show_source;
    if show_disclosure || source_available {
        let mut controls = div()
            .debug_selector(|| "lace-frontmatter-controls".into())
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.));
        if show_disclosure {
            let disclosure_id =
                ElementId::Name(format!("lace-frontmatter-disclosure-{identity:016x}").into());
            let entity = state_entity.clone();
            controls = controls.child(frontmatter_control(
                disclosure_id,
                "lace-frontmatter-disclosure",
                frontmatter_disclosure_text(show_all, model.hidden_count),
                frontmatter_disclosure_aria_label(show_all, model.hidden_count),
                show_all,
                &palette,
                move |_: &ClickEvent, _window, cx| {
                    cx.stop_propagation();
                    entity.update(cx, |state, cx| {
                        state.toggle_show_all();
                        cx.notify();
                    });
                },
            ));
        }
        if source_available {
            let source_id =
                ElementId::Name(format!("lace-frontmatter-source-toggle-{identity:016x}").into());
            let entity = state_entity.clone();
            controls = controls.child(frontmatter_control(
                source_id,
                "lace-frontmatter-source-toggle",
                frontmatter_source_button_text(show_source),
                frontmatter_source_aria_label(show_source),
                show_source,
                &palette,
                move |_: &ClickEvent, _window, cx| {
                    cx.stop_propagation();
                    entity.update(cx, |state, cx| {
                        state.toggle_source();
                        cx.notify();
                    });
                },
            ));
        }
        card = card.child(controls);
    }

    card.into_any_element()
}

fn math_style_for_theme(cx: &mut App, size: f32) -> MathStyle {
    let theme = cx.theme();
    let palette = MarkdownPalette::from_theme(theme);
    MathStyle::new(size, palette.foreground, palette.subtle_error(theme))
        .with_font_family(theme.font_family.clone())
}

#[derive(Clone, Debug)]
struct MathRequest {
    generation: u64,
    key: MathModelKey,
}

#[derive(Default)]
struct MathNodeState {
    input: Option<(String, bool)>,
    generation: u64,
    in_flight: Option<u64>,
    model: Option<Arc<MathModel>>,
    error: Option<MathError>,
}

impl MathNodeState {
    fn new() -> Self {
        Self::default()
    }

    /// Synchronize the keyed node state with the current normalized input.
    ///
    /// Cached models and immediate precheck errors need no background work;
    /// otherwise one conversion request is returned and tracked by generation.
    /// Changing the input drops any previous `Arc<MathModel>` promptly.
    fn sync_input(
        &mut self,
        tex: &str,
        display: bool,
        precheck_error: Option<MathError>,
        cached: Option<Arc<MathModel>>,
    ) -> Option<MathRequest> {
        let normalized = tex.trim();
        let same_input = self
            .input
            .as_ref()
            .is_some_and(|(current, current_display)| {
                current == normalized && *current_display == display
            });
        if same_input {
            if self.model.is_some() || self.error.is_some() {
                return None;
            }
            if self.in_flight == Some(self.generation) {
                return None;
            }
            if let Some(cached) = cached {
                self.model = Some(cached);
                self.error = None;
                return None;
            }
            if let Some(error) = precheck_error {
                self.model = None;
                self.error = Some(error);
                return None;
            }
        } else {
            self.input = Some((normalized.to_owned(), display));
            self.generation = self.generation.wrapping_add(1);
            self.in_flight = None;
            self.model = cached;
            self.error = precheck_error;
            if self.model.is_some() || self.error.is_some() {
                return None;
            }
        }
        self.in_flight = Some(self.generation);
        Some(MathRequest {
            generation: self.generation,
            key: MathModelKey {
                tex: normalized.to_owned(),
                display,
            },
        })
    }

    /// Whether `(generation, key)` is still the request this node is waiting
    /// for. Used by the scheduler to drop superseded work before conversion
    /// and to guard publication.
    fn is_current(&self, generation: u64, key: &MathModelKey) -> bool {
        self.input
            .as_ref()
            .is_some_and(|(current_tex, current_display)| {
                current_tex == &key.tex && *current_display == key.display
            })
            && self.generation == generation
            && self.in_flight == Some(generation)
    }

    /// Apply a completed background conversion only when it is still current.
    fn apply_result(
        &mut self,
        generation: u64,
        key: &MathModelKey,
        result: Result<Arc<MathModel>, MathError>,
    ) -> bool {
        if !self.is_current(generation, key) {
            return false;
        }
        self.in_flight = None;
        match result {
            Ok(model) => {
                self.model = Some(model);
                self.error = None;
            }
            Err(error) => {
                self.model = None;
                self.error = Some(error);
            }
        }
        true
    }

    /// Clear the in-flight marker when a request could not be admitted to the
    /// pending queue, allowing a later frame to retry.
    fn cancel_pending(&mut self, generation: u64, key: &MathModelKey) {
        if self.generation == generation
            && self.in_flight == Some(generation)
            && self.input.as_ref().is_some_and(|(tex, display)| {
                tex == &key.tex && *display == key.display
            })
        {
            self.in_flight = None;
        }
    }

    fn snapshot(&self) -> MathSnapshot {
        if let Some(model) = &self.model {
            MathSnapshot::Model(model.clone())
        } else if self.error.is_some() {
            MathSnapshot::Error
        } else {
            MathSnapshot::Pending
        }
    }
}

#[derive(Clone)]
enum MathSnapshot {
    Model(Arc<MathModel>),
    Pending,
    Error,
}

fn math_state_key(
    context: &DocumentExtensionContext<'_>,
    tex: &str,
    display: bool,
    kind: &str,
) -> ElementId {
    let mut hasher = DefaultHasher::new();
    kind.hash(&mut hasher);
    context
        .source_range()
        .map(|range| (range.start, range.end))
        .hash(&mut hasher);
    tex.trim().hash(&mut hasher);
    display.hash(&mut hasher);
    ElementId::Name(
        format!("lace-math-state-{kind}-{:016x}", hasher.finish()).into(),
    )
}

#[derive(Clone)]
struct MathWaiter {
    entity: WeakEntity<MathNodeState>,
    generation: u64,
}

impl MathWaiter {
    fn same_target(&self, other: &Self) -> bool {
        self.generation == other.generation
            && self.entity.entity_id() == other.entity.entity_id()
    }
}

struct QueuedMathConversion {
    key: MathModelKey,
    waiters: Vec<MathWaiter>,
}

/// Bounded pending conversion queue with per-key coalescing.
///
/// Kept as a standalone structure so admission, coalescing, saturation and
/// dead/superseded dropping can be unit tested without a GPUI app.
struct MathQueue {
    pending: VecDeque<QueuedMathConversion>,
    max_pending: usize,
}

impl Default for MathQueue {
    fn default() -> Self {
        Self::new(MAX_PENDING_MATH_CONVERSIONS)
    }
}

impl MathQueue {
    fn new(max_pending: usize) -> Self {
        Self {
            pending: VecDeque::new(),
            max_pending: max_pending.max(1),
        }
    }

    fn len(&self) -> usize {
        self.pending.len()
    }

    /// Enqueue `waiter` for `key`, coalescing onto an existing pending entry
    /// for the same normalized `(tex, display)` key. Returns `false` only when
    /// a new distinct key cannot be admitted because the pending bound is full.
    fn enqueue(&mut self, key: MathModelKey, waiter: MathWaiter) -> bool {
        if let Some(existing) = self.pending.iter_mut().find(|entry| entry.key == key) {
            if !existing
                .waiters
                .iter()
                .any(|current| current.same_target(&waiter))
            {
                existing.waiters.push(waiter);
            }
            return true;
        }
        if self.pending.len() >= self.max_pending {
            return false;
        }
        self.pending.push_back(QueuedMathConversion {
            key,
            waiters: vec![waiter],
        });
        true
    }

    fn purge_dead(&mut self) {
        for entry in &mut self.pending {
            entry.waiters.retain(|waiter| waiter.entity.is_upgradable());
        }
        self.pending.retain(|entry| !entry.waiters.is_empty());
    }

    /// Pop the next queued conversion whose waiters pass `is_current`,
    /// discarding dead or superseded waiters before they can take a slot.
    #[cfg(test)]
    fn pop_next(
        &mut self,
        mut is_current: impl FnMut(&MathWaiter, &MathModelKey) -> bool,
    ) -> Option<(MathModelKey, Vec<MathWaiter>)> {
        while let Some(mut entry) = self.pending.pop_front() {
            let key = &entry.key;
            entry.waiters.retain(|waiter| is_current(waiter, key));
            if !entry.waiters.is_empty() {
                return Some((entry.key, entry.waiters));
            }
        }
        None
    }

    fn pop_front_entry(&mut self) -> Option<QueuedMathConversion> {
        self.pending.pop_front()
    }
}

/// Per-GPUI-app math conversion scheduler state.
///
/// `active` tracks conversion keys currently running on a background worker
/// together with all nodes waiting for that key, so identical requests that
/// arrive while a conversion is active coalesce onto it and receive the same
/// broadcast result.
#[derive(Default)]
struct MathScheduler {
    queue: MathQueue,
    active_workers: usize,
    active: HashMap<MathModelKey, Vec<MathWaiter>>,
}

impl gpui_kit::Global for MathScheduler {}

fn publish_math_result(
    cx: &mut App,
    key: &MathModelKey,
    waiters: Vec<MathWaiter>,
    result: Result<Arc<MathModel>, MathError>,
) {
    for waiter in waiters {
        let _ = waiter.entity.update(cx, |state, cx| {
            if state.apply_result(waiter.generation, key, result.clone()) {
                cx.notify();
            }
        });
    }
}

fn spawn_math_worker(cx: &mut App) {
    cx.spawn(async move |cx| loop {
        // Take the next queued conversion entry. Waiters are filtered against
        // node liveness and current input before any background work starts.
        let Some(entry) = cx.update(|cx| {
            cx.default_global::<MathScheduler>()
                .queue
                .pop_front_entry()
        }) else {
            cx.update(|cx| {
                let scheduler = cx.default_global::<MathScheduler>();
                scheduler.active_workers = scheduler.active_workers.saturating_sub(1);
            });
            return;
        };
        let QueuedMathConversion { key, waiters } = entry;
        let live_waiters: Vec<MathWaiter> = cx.update(|cx| {
            waiters
                .into_iter()
                .filter(|waiter| {
                    waiter
                        .entity
                        .read_with(&*cx, |state, _| state.is_current(waiter.generation, &key))
                        .unwrap_or(false)
                })
                .collect()
        });
        if live_waiters.is_empty() {
            // Dead/superseded work never consumes a conversion slot.
            continue;
        }

        // Re-check the shared cache before spending background CPU on a key
        // another node may have filled while this request waited.
        match cached_math_model_for_key(&key) {
            Ok(Some(model)) => {
                cx.update(|cx| publish_math_result(cx, &key, live_waiters, Ok(model)));
                continue;
            }
            Err(error) => {
                cx.update(|cx| publish_math_result(cx, &key, live_waiters, Err(error)));
                continue;
            }
            Ok(None) => {}
        }

        // Register the active key so identical requests arriving during the
        // conversion coalesce onto this background task instead of spawning
        // another conversion.
        let already_active = cx.update(|cx| {
            let scheduler = cx.default_global::<MathScheduler>();
            if let Some(existing) = scheduler.active.get_mut(&key) {
                existing.extend(live_waiters);
                true
            } else {
                scheduler.active.insert(key.clone(), live_waiters);
                false
            }
        });
        if already_active {
            continue;
        }

        let work_key = key.clone();
        let conversion = cx
            .background_executor()
            .spawn(async move {
                convert_math_model(&work_key.tex, work_key.display)
            })
            .await;
        let waiters = cx.update(|cx| {
            cx.default_global::<MathScheduler>()
                .active
                .remove(&key)
                .unwrap_or_default()
        });
        cx.update(|cx| publish_math_result(cx, &key, waiters, conversion));
    })
    .detach();
}

/// Enqueue a math conversion request in this app's bounded scheduler and make
/// sure enough bounded workers are running.
///
/// Returns `false` when the pending queue is full for a new distinct key; the
/// caller resets the node's in-flight marker so a later frame can retry.
fn schedule_math_conversion(
    entity: WeakEntity<MathNodeState>,
    request: MathRequest,
    cx: &mut App,
) -> bool {
    let waiter = MathWaiter {
        entity,
        generation: request.generation,
    };
    let key = request.key;
    let spawn_count = {
        let scheduler = cx.default_global::<MathScheduler>();
        scheduler.queue.purge_dead();
        if let Some(active_waiters) = scheduler.active.get_mut(&key) {
            if !active_waiters
                .iter()
                .any(|existing| existing.same_target(&waiter))
            {
                active_waiters.push(waiter);
            }
            return true;
        }
        if !scheduler.queue.enqueue(key, waiter) {
            return false;
        }
        let desired = (scheduler.active.len() + scheduler.queue.len())
            .clamp(1, MAX_CONCURRENT_MATH_CONVERSIONS);
        let spawn_count = desired.saturating_sub(scheduler.active_workers);
        scheduler.active_workers += spawn_count;
        spawn_count
    };
    for _ in 0..spawn_count {
        spawn_math_worker(cx);
    }
    true
}

fn math_render_for_node(
    context: &DocumentExtensionContext<'_>,
    tex: &str,
    display: bool,
    style: &MathStyle,
    kind: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> (AnyElement, &'static str) {
    let precheck_error = precheck_math_source(tex).err();
    let cached = if precheck_error.is_none() {
        cached_math_model(tex, display).ok().flatten()
    } else {
        None
    };
    let state_key = math_state_key(context, tex, display, kind);
    let state_entity: Entity<MathNodeState> =
        window.use_keyed_state(state_key, cx, |_, _| MathNodeState::new());
    let (snapshot, request) = state_entity.update(cx, |state, _| {
        let request = state.sync_input(tex, display, precheck_error, cached);
        (state.snapshot(), request)
    });
    if let Some(request) = request {
        let generation = request.generation;
        let key = request.key.clone();
        if !schedule_math_conversion(state_entity.downgrade(), request, cx) {
            // Pending queue is full: clear the in-flight marker so a later
            // frame can retry admission instead of waiting forever.
            state_entity.update(cx, |state, _| {
                state.cancel_pending(generation, &key);
            });
        }
    }

    let inline = kind == "inline";
    let selector = match &snapshot {
        MathSnapshot::Model(_) => {
            if inline {
                "lace-math-inline-rendered"
            } else {
                "lace-math-block-rendered"
            }
        }
        MathSnapshot::Pending => {
            if inline {
                "lace-math-inline-pending"
            } else {
                "lace-math-block-pending"
            }
        }
        MathSnapshot::Error => {
            if inline {
                "lace-math-inline-error"
            } else {
                "lace-math-block-error"
            }
        }
    };
    let element = match snapshot {
        MathSnapshot::Model(model) => model.layout(style),
        MathSnapshot::Pending => literal_math_pending(tex.trim(), style),
        MathSnapshot::Error => literal_math_fallback(tex.trim(), style),
    };
    (element, selector)
}

fn render_math_inline(
    context: &DocumentExtensionContext<'_>,
    inline_context: &InlineRenderContext,
    window: &mut Window,
    cx: &mut App,
) -> Option<InlineElement> {
    let data = context.data::<MathExtensionData>()?;
    let mut style = math_style_for_theme(cx, f32::from(inline_context.font_size()));
    // Follow the surrounding text style (including inversion on a filled
    // surface) while keeping the fallback color subtle.
    style.color = inline_context.text_style().color;
    style.font_family = Some(inline_context.text_style().font_family.clone());
    let (element, selector) = math_render_for_node(
        context,
        data.tex(),
        data.display(),
        &style,
        "inline",
        window,
        cx,
    );
    Some(InlineElement::new(
        div()
            .debug_selector(|| selector.into())
            .child(element),
    ))
}

fn render_math_block(
    context: &DocumentExtensionContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(data) = context.data::<MathExtensionData>() else {
        return div().child(context.text().to_string()).into_any_element();
    };
    let theme = cx.theme();
    let body_size = f32::from(theme.font_size) * 1.1;
    let style = math_style_for_theme(cx, body_size);
    let (element, selector) = math_render_for_node(
        context,
        data.tex(),
        data.display(),
        &style,
        "block",
        window,
        cx,
    );
    div()
        .w_full()
        .flex()
        .justify_center()
        .py(px(4.))
        .debug_selector(|| selector.into())
        .child(element)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_model_uses_entries_and_falls_back_to_source() {
        let data = FrontmatterData {
            raw_yaml: "title: Hi\nauthor: Lace\n".into(),
            entries: vec![
                ("title".into(), "Hi".into()),
                ("author".into(), "Lace".into()),
            ],
        };
        let card = frontmatter_card_model(&data, false);
        assert_eq!(card.entries.len(), 2);
        assert_eq!(card.hidden_count, 0);
        assert_eq!(card.entries[0], ("title".into(), "Hi".into()));

        let compact = frontmatter_card_model(
            &FrontmatterData {
                raw_yaml: String::new(),
                entries: vec![
                    ("a".into(), "1".into()),
                    ("b".into(), "2".into()),
                    ("c".into(), "3".into()),
                    ("d".into(), "4".into()),
                ],
            },
            true,
        );
        assert_eq!(compact.entries.len(), 3);
        assert_eq!(compact.hidden_count, 1);

        let invalid = FrontmatterData {
            raw_yaml: "not: [valid".into(),
            entries: Vec::new(),
        };
        let fallback = frontmatter_card_model(&invalid, true);
        assert!(fallback.entries.is_empty());
        assert_eq!(fallback.source_fallback, "not: [valid");
    }

    #[test]
    fn frontmatter_state_toggles_and_identity_hash_are_content_sensitive() {
        let mut state = FrontmatterCardState::default();
        assert!(!state.show_all);
        assert!(!state.show_source);
        state.toggle_show_all();
        assert!(state.show_all);
        state.toggle_source();
        assert!(state.show_source);
        state.toggle_show_all();
        assert!(!state.show_all);
        state.toggle_source();
        assert!(!state.show_source);

        let data = FrontmatterData {
            raw_yaml: "title: Hi\nextra: Yes\n".into(),
            entries: vec![
                ("title".into(), "Hi".into()),
                ("extra".into(), "Yes".into()),
            ],
        };
        let base = frontmatter_identity_hash(true, Some(0..20), "---\ntitle: Hi\n---", &data);
        assert_eq!(
            base,
            frontmatter_identity_hash(true, Some(0..20), "---\ntitle: Hi\n---", &data),
            "identical node identity keeps the same key"
        );
        assert_ne!(
            base,
            frontmatter_identity_hash(false, Some(0..20), "---\ntitle: Hi\n---", &data),
            "compact and viewer modes do not share state"
        );
        assert_ne!(
            base,
            frontmatter_identity_hash(true, Some(1..20), "---\ntitle: Hi\n---", &data),
            "different source ranges get distinct keys"
        );
        assert_ne!(
            base,
            frontmatter_identity_hash(true, Some(0..20), "---\ntitle: Hi!\n---", &data),
            "changed source content invalidates old state"
        );
        let changed = FrontmatterData {
            raw_yaml: "title: Bye\n".into(),
            entries: vec![("title".into(), "Bye".into())],
        };
        assert_ne!(
            base,
            frontmatter_identity_hash(true, Some(0..20), "---\ntitle: Hi\n---", &changed),
            "changed parsed data invalidates old state"
        );
    }

    #[test]
    fn frontmatter_labels_describe_counts_and_toggle_state() {
        assert_eq!(
            frontmatter_card_label("Frontmatter", 4, 1, false, false),
            "Frontmatter, 4 entries, 1 hidden"
        );
        assert_eq!(
            frontmatter_card_label("Frontmatter", 4, 0, false, true),
            "Frontmatter, 4 entries, showing all"
        );
        assert_eq!(
            frontmatter_card_label("Frontmatter", 4, 0, true, true),
            "Frontmatter source, 4 entries"
        );
        assert_eq!(
            frontmatter_card_label("Frontmatter", 1, 0, false, false),
            "Frontmatter, 1 entry"
        );
        assert_eq!(
            frontmatter_card_label("Frontmatter", 0, 0, false, false),
            "Frontmatter"
        );

        assert_eq!(frontmatter_disclosure_text(false, 1), "Show all (1 more)");
        assert_eq!(frontmatter_disclosure_text(true, 1), "Show less");
        assert_eq!(
            frontmatter_disclosure_aria_label(false, 1),
            "Show all frontmatter entries (1 hidden)"
        );
        assert_eq!(
            frontmatter_disclosure_aria_label(true, 1),
            "Show fewer frontmatter entries"
        );
        assert_eq!(frontmatter_source_button_text(false), "Source");
        assert_eq!(frontmatter_source_button_text(true), "Fields");
        assert_eq!(
            frontmatter_source_aria_label(false),
            "Show frontmatter source"
        );
        assert_eq!(
            frontmatter_source_aria_label(true),
            "Show frontmatter fields"
        );
    }

    #[gpui_kit::test]
    fn compact_frontmatter_card_exposes_disclosure_source_and_accessibility(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_base::text::{TextView, TextViewState};
        use gpui_kit::test::TestQueryExt as _;
        use gpui_kit::{
            AppContext as _, Context, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, Render,
            Window, div,
        };

        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });

        struct Root {
            state: Entity<TextViewState>,
        }
        impl Render for Root {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(640.)).child(TextView::new(&self.state))
            }
        }

        const SOURCE: &str = "---\ntitle: Hi\nauthor: Lace\ncount: 2\nextra: Yes\n---\n\nBody\n";
        let (_root, cx) = cx.add_window_view(|_, cx| {
            let state = cx.new(|cx| TextViewState::markdown_mordant(SOURCE, cx));
            let extensions = crate::extension::registry_arc(true).clone();
            state.update(cx, |state, cx| {
                state.set_document_extensions(extensions, cx)
            });
            Root { state }
        });
        cx.run_until_parked();

        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        };
        let press_key = |cx: &mut gpui_kit::VisualTestContext, key: &str| {
            let keystroke = cx.update(|_, cx| {
                Keystroke::parse_with_os(key, cx.platform_info().os).expect("valid keystroke")
            });
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(KeyUpEvent { keystroke });
            cx.update(|window, cx| window.draw(cx).clear(cx));
        };

        draw(cx);
        assert!(cx.debug_bounds("lace-frontmatter-card").is_some());
        assert!(cx.debug_bounds("lace-frontmatter-entries").is_some());
        assert!(cx.debug_bounds("lace-frontmatter-source").is_none());
        assert!(cx.debug_bounds("lace-frontmatter-disclosure").is_some());
        assert!(cx.debug_bounds("lace-frontmatter-source-toggle").is_some());

        cx.update(|window, _| {
            let card = window.find_by_label("Frontmatter, 4 entries, 1 hidden");
            assert_eq!(card.role(), Some(Role::Group));
            assert!(window.find_by_label("title: Hi").role() == Some(Role::Group));
            assert!(window.try_find_by_label("extra: Yes").is_none());
            let disclosure = window.find_by_label("Show all frontmatter entries (1 hidden)");
            assert_eq!(disclosure.role(), Some(Role::Button));
            assert_eq!(disclosure.expanded(), Some(false));
            assert!(disclosure.bounds().size.width > px(0.));
            let source_toggle = window.find_by_label("Show frontmatter source");
            assert_eq!(source_toggle.role(), Some(Role::Button));
            assert_eq!(source_toggle.expanded(), Some(false));
            assert!(source_toggle.bounds().size.width > px(0.));
        });

        // Pointer activation reveals the hidden fourth entry.
        let disclosure_bounds = cx
            .debug_bounds("lace-frontmatter-disclosure")
            .expect("disclosure control");
        cx.simulate_click(disclosure_bounds.center(), Modifiers::default());
        draw(cx);
        cx.update(|window, _| {
            assert_eq!(
                window
                    .find_by_label("Frontmatter, 4 entries, showing all")
                    .role(),
                Some(Role::Group)
            );
            assert!(window.try_find_by_label("extra: Yes").is_some());
            let disclosure = window.find_by_label("Show fewer frontmatter entries");
            assert_eq!(disclosure.role(), Some(Role::Button));
            assert_eq!(disclosure.expanded(), Some(true));
            assert_eq!(
                window.find_by_label("Show frontmatter source").expanded(),
                Some(false)
            );
        });
        // The expanded state persists across another frame.
        draw(cx);
        assert!(cx.update(|window, _| window.try_find_by_label("extra: Yes").is_some()));

        // Pointer activation switches to the raw YAML source view.
        let source_bounds = cx
            .debug_bounds("lace-frontmatter-source-toggle")
            .expect("source toggle");
        cx.simulate_click(source_bounds.center(), Modifiers::default());
        draw(cx);
        assert!(cx.debug_bounds("lace-frontmatter-source").is_some());
        assert!(cx.debug_bounds("lace-frontmatter-entries").is_none());
        assert!(cx.debug_bounds("lace-frontmatter-disclosure").is_none());
        cx.update(|window, _| {
            assert_eq!(
                window.find_by_label("Frontmatter source, 4 entries").role(),
                Some(Role::Group)
            );
            assert_eq!(
                window.find_by_label("Frontmatter source").role(),
                Some(Role::Group)
            );
            assert!(window.try_find_by_label("extra: Yes").is_none());
            assert!(window.try_find_by_label("title: Hi").is_none());
            let toggle = window.find_by_label("Show frontmatter fields");
            assert_eq!(toggle.role(), Some(Role::Button));
            assert_eq!(toggle.expanded(), Some(true));
            assert_eq!(toggle.focused(), Some(true));
        });

        // Enter on the focused source toggle returns to fields.
        press_key(cx, "enter");
        assert!(cx.debug_bounds("lace-frontmatter-entries").is_some());
        assert!(cx.debug_bounds("lace-frontmatter-source").is_none());
        cx.update(|window, _| {
            assert_eq!(
                window
                    .find_by_label("Frontmatter, 4 entries, showing all")
                    .role(),
                Some(Role::Group)
            );
            let toggle = window.find_by_label("Show frontmatter source");
            assert_eq!(toggle.expanded(), Some(false));
            assert_eq!(toggle.focused(), Some(true));
        });

        // Collapse with the pointer, then expand again with Space on the
        // focused disclosure control.
        let disclosure_bounds = cx
            .debug_bounds("lace-frontmatter-disclosure")
            .expect("disclosure control");
        cx.simulate_click(disclosure_bounds.center(), Modifiers::default());
        draw(cx);
        cx.update(|window, _| {
            assert_eq!(
                window
                    .find_by_label("Frontmatter, 4 entries, 1 hidden")
                    .role(),
                Some(Role::Group)
            );
            assert!(window.try_find_by_label("extra: Yes").is_none());
            let disclosure = window.find_by_label("Show all frontmatter entries (1 hidden)");
            assert_eq!(disclosure.expanded(), Some(false));
            assert_eq!(disclosure.focused(), Some(true));
        });
        press_key(cx, "space");
        cx.update(|window, _| {
            assert!(window.try_find_by_label("extra: Yes").is_some());
            let disclosure = window.find_by_label("Show fewer frontmatter entries");
            assert_eq!(disclosure.expanded(), Some(true));
            assert_eq!(disclosure.focused(), Some(true));
        });
    }

    #[gpui_kit::test]
    fn viewer_frontmatter_shows_source_toggle_and_keeps_fallback(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_base::text::{TextView, TextViewState};
        use gpui_kit::test::TestQueryExt as _;
        use gpui_kit::{AppContext as _, Context, Modifiers, Render, Window, div};

        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });

        struct Root {
            state: Entity<TextViewState>,
        }
        impl Render for Root {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(640.)).child(TextView::new(&self.state))
            }
        }

        const SOURCE: &str = "---\ntitle: Hi\nauthor: Lace\n---\n\nBody\n";
        let (root, cx) = cx.add_window_view(|_, cx| {
            let state = cx.new(|cx| TextViewState::markdown_mordant(SOURCE, cx));
            let extensions = crate::extension::registry_arc(false).clone();
            state.update(cx, |state, cx| {
                state.set_document_extensions(extensions, cx)
            });
            Root { state }
        });
        cx.run_until_parked();
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        };
        draw(cx);
        assert!(cx.debug_bounds("lace-frontmatter-disclosure").is_none());
        cx.update(|window, _| {
            assert_eq!(
                window.find_by_label("Frontmatter, 2 entries").role(),
                Some(Role::Group)
            );
            assert!(window.try_find_by_label("title: Hi").is_some());
            assert!(window.try_find_by_label("author: Lace").is_some());
            assert_eq!(
                window.find_by_label("Show frontmatter source").role(),
                Some(Role::Button)
            );
        });

        let source_bounds = cx
            .debug_bounds("lace-frontmatter-source-toggle")
            .expect("viewer source toggle");
        cx.simulate_click(source_bounds.center(), Modifiers::default());
        draw(cx);
        assert!(cx.debug_bounds("lace-frontmatter-source").is_some());
        assert!(cx.debug_bounds("lace-frontmatter-entries").is_none());
        cx.update(|window, _| {
            assert_eq!(
                window.find_by_label("Show frontmatter fields").expanded(),
                Some(true)
            );
        });

        // A non-mapping YAML block still renders the literal source fallback
        // without controls.
        let state = root.read_with(cx, |root, _| root.state.clone());
        state.update(cx, |state, cx| {
            state.set_text("---\n- a\n- b\n---\n\nBody\n", cx)
        });
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("lace-frontmatter-fallback").is_some());
        assert!(cx.debug_bounds("lace-frontmatter-source-toggle").is_none());
        assert!(cx.debug_bounds("lace-frontmatter-disclosure").is_none());
        cx.update(|window, _| {
            assert_eq!(
                window.find_by_label("Frontmatter").role(),
                Some(Role::Group)
            );
        });
    }

    #[test]
    fn math_state_schedules_once_and_guards_generations() {
        let mut state = MathNodeState::new();
        assert!(matches!(state.snapshot(), MathSnapshot::Pending));
        let request = state
            .sync_input("x^2", false, None, None)
            .expect("first input schedules conversion");
        assert_eq!(request.generation, 1);
        let key_x = request.key.clone();
        assert_eq!(
            key_x,
            MathModelKey {
                tex: "x^2".into(),
                display: false,
            }
        );
        assert!(
            state.sync_input("x^2", false, None, None).is_none(),
            "same input is not scheduled twice while in flight"
        );

        // A queue rejection clears the in-flight marker so a later frame can
        // retry with the same input and generation.
        state.cancel_pending(request.generation, &key_x);
        assert_eq!(state.in_flight, None);
        let retry = state
            .sync_input("  x^2  ", false, None, None)
            .expect("restored pending request can retry");
        assert_eq!(retry.generation, 1);
        assert_eq!(retry.key, key_x);

        let model = convert_math_model("x^2", false).expect("model");
        assert!(state.apply_result(1, &key_x, Ok(model.clone())));
        assert!(matches!(state.snapshot(), MathSnapshot::Model(_)));
        assert!(state.sync_input("x^2", false, None, None).is_none());

        // Changed input bumps the generation and discards stale results.
        let request_b = state
            .sync_input("y^2", false, None, None)
            .expect("changed input schedules conversion");
        assert_eq!(request_b.generation, 2);
        let key_y = request_b.key.clone();
        assert!(!state.apply_result(1, &key_x, Ok(model.clone())));
        assert!(!state.apply_result(2, &key_x, Ok(model.clone())));
        assert!(matches!(state.snapshot(), MathSnapshot::Pending));
        assert!(state.apply_result(
            2,
            &key_y,
            Err(MathError::RenderFailed("bad".into()))
        ));
        assert!(matches!(state.snapshot(), MathSnapshot::Error));

        // Precheck errors and cached models resolve immediately.
        let oversized = "x".repeat(crate::math::MAX_MATH_TEX_BYTES + 1);
        let error = precheck_math_source(&oversized).unwrap_err();
        assert!(state.sync_input(&oversized, false, Some(error), None).is_none());
        assert!(matches!(state.snapshot(), MathSnapshot::Error));

        let cached = convert_math_model("z^3", false).expect("model");
        assert!(state.sync_input("z^3", false, None, Some(cached)).is_none());
        assert!(matches!(state.snapshot(), MathSnapshot::Model(_)));
    }

    #[test]
    fn math_queue_admits_bounds_coalesces_and_drops_stale_work() {
        let key = |tex: &str, display: bool| MathModelKey {
            tex: tex.into(),
            display,
        };
        let waiter = |generation: u64| MathWaiter {
            entity: WeakEntity::<MathNodeState>::new_invalid(),
            generation,
        };
        let key_a = key("a", false);
        let key_b = key("b", false);
        let key_c = key("c", true);

        let mut queue = MathQueue::new(2);
        assert!(queue.enqueue(key_a.clone(), waiter(1)));
        assert!(queue.enqueue(key_a.clone(), waiter(2)));
        assert_eq!(queue.len(), 1, "identical key coalesces onto one entry");
        assert_eq!(queue.pending[0].waiters.len(), 2);

        assert!(queue.enqueue(key_b.clone(), waiter(1)));
        assert_eq!(queue.len(), 2);
        assert!(
            !queue.enqueue(key_c.clone(), waiter(1)),
            "new distinct key rejected at pending bound"
        );
        assert!(
            queue.enqueue(key_a.clone(), waiter(3)),
            "duplicate of an existing key still coalesces at the bound"
        );
        assert_eq!(queue.pending[0].waiters.len(), 3);

        // Superseded waiters and entries for other keys are dropped before
        // taking a conversion slot.
        let (popped_key, popped_waiters) = queue
            .pop_next(|waiter, key| *key == key_b && waiter.generation == 1)
            .expect("next live conversion");
        assert_eq!(popped_key, key_b);
        assert_eq!(popped_waiters.len(), 1);
        assert!(queue.pop_next(|_, _| false).is_none());
        assert_eq!(queue.len(), 0);

        // Dead entities are purged when the queue is probed for capacity.
        let mut dead_queue = MathQueue::new(4);
        assert!(dead_queue.enqueue(key_a, waiter(1)));
        assert_eq!(dead_queue.len(), 1);
        dead_queue.purge_dead();
        assert_eq!(dead_queue.len(), 0);
    }

    #[test]
    fn live_node_model_retention_is_separate_from_cache_bounds() {
        let tex = "x^{live-retention-separate-77}";
        let model = convert_math_model(tex, false).expect("model");
        let cached_count = Arc::strong_count(&model);
        assert!(cached_count >= 2, "global cache holds one reference");

        let mut state = MathNodeState::new();
        assert!(
            state
                .sync_input(tex, false, None, Some(model.clone()))
                .is_none()
        );
        assert!(matches!(state.snapshot(), MathSnapshot::Model(_)));
        assert_eq!(
            Arc::strong_count(&model),
            cached_count + 1,
            "live node retains its own Arc<MathModel> outside the cache"
        );

        // Superseding input drops the live node's reference promptly even
        // though the bounded cache still holds its own reference.
        let request = state
            .sync_input("y^{replacement-live-77}", false, None, None)
            .expect("new input schedules conversion");
        assert_eq!(request.key.tex, "y^{replacement-live-77}");
        assert_eq!(Arc::strong_count(&model), cached_count);
    }

    #[gpui_kit::test]
    fn math_scheduler_coalesces_duplicate_live_nodes(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::AppContext as _;

        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });
        let tex = "x^{coalesce-duplicate-42}";
        let entity_a: Entity<MathNodeState> = cx.update(|cx| cx.new(|_| MathNodeState::new()));
        let entity_b: Entity<MathNodeState> = cx.update(|cx| cx.new(|_| MathNodeState::new()));
        cx.update(|cx| {
            let request_a = entity_a
                .update(cx, |state, _| state.sync_input(tex, false, None, None))
                .expect("node A request");
            let request_b = entity_b
                .update(cx, |state, _| state.sync_input(tex, false, None, None))
                .expect("node B request");
            assert!(schedule_math_conversion(
                entity_a.downgrade(),
                request_a,
                cx
            ));
            assert!(schedule_math_conversion(
                entity_b.downgrade(),
                request_b,
                cx
            ));
            let scheduler = cx.default_global::<MathScheduler>();
            assert_eq!(scheduler.queue.len(), 1, "duplicate keys coalesce");
            assert_eq!(
                scheduler.queue.pending.front().expect("queued").waiters.len(),
                2,
                "both live nodes wait on one conversion entry"
            );
        });

        cx.run_until_parked();
        let model_a = entity_a.read_with(cx, |state, _| {
            assert!(matches!(state.snapshot(), MathSnapshot::Model(_)));
            state.model.clone().expect("node A model")
        });
        let model_b = entity_b.read_with(cx, |state, _| {
            assert!(matches!(state.snapshot(), MathSnapshot::Model(_)));
            state.model.clone().expect("node B model")
        });
        assert!(
            Arc::ptr_eq(&model_a, &model_b),
            "coalesced nodes share one converted model"
        );
        assert!(matches!(
            cached_math_model(tex, false),
            Ok(Some(cached)) if Arc::ptr_eq(&cached, &model_a)
        ));
    }

    #[gpui_kit::test]
    fn math_scheduler_drops_superseded_request_before_conversion(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::AppContext as _;

        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });
        let stale_tex = "x^{stale-before-conversion-93}";
        let next_tex = "y^{replacement-93}";
        let entity: Entity<MathNodeState> = cx.update(|cx| cx.new(|_| MathNodeState::new()));
        cx.update(|cx| {
            let request = entity
                .update(cx, |state, _| {
                    state.sync_input(stale_tex, false, None, None)
                })
                .expect("stale request");
            assert!(schedule_math_conversion(
                entity.downgrade(),
                request,
                cx
            ));
            // Supersede the input before the worker task is polled.
            assert!(
                entity
                    .update(cx, |state, _| state.sync_input(
                        next_tex, false, None, None
                    ))
                    .is_some()
            );
        });
        cx.run_until_parked();
        entity.read_with(cx, |state, _| {
            assert!(state.model.is_none(), "stale result was not applied");
            assert_eq!(
                state.input.as_ref().map(|(tex, display)| (tex.as_str(), *display)),
                Some((next_tex, false))
            );
        });
        assert!(
            matches!(cached_math_model(stale_tex, false), Ok(None)),
            "superseded formula never consumed a conversion slot"
        );
    }

    #[gpui_kit::test]
    fn math_converts_in_background_with_pending_literal_fallback(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_base::text::{TextView, TextViewState};
        use gpui_kit::{AppContext as _, Context, IntoElement, Render, Window, div};

        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_global(gpui_kit::component::theme::Theme::default());
        });

        struct Root {
            state: Entity<TextViewState>,
            show: bool,
        }
        impl Render for Root {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let mut container = div().w(px(640.));
                if self.show {
                    container = container.child(TextView::new(&self.state));
                }
                container
            }
        }

        let source = "Inline $\\alpha_{123} + \\beta_{456}$ here.\n\n$$\\frac{17}{29}$$\n";
        let (root, cx) = cx.add_window_view(|_, cx| {
            let state = cx.new(|cx| TextViewState::markdown_mordant(source, cx));
            let extensions = crate::extension::registry_arc(false).clone();
            state.update(cx, |state, cx| state.set_document_extensions(extensions, cx));
            Root { state, show: false }
        });
        cx.run_until_parked();
        // Render the math document for the first time without ticking the
        // scheduler: the conversion is scheduled but not yet polled, so the
        // pending literal fallback must be visible.
        root.update(cx, |root, cx| {
            root.show = true;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("lace-math-inline-pending").is_some(),
            "inline math shows literal pending fallback before conversion completes"
        );
        assert!(
            cx.debug_bounds("lace-math-block-pending").is_some(),
            "block math shows literal pending fallback before conversion completes"
        );
        assert!(cx.debug_bounds("lace-math-inline-rendered").is_none());
        assert!(cx.debug_bounds("lace-math-inline-error").is_none());

        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("lace-math-inline-rendered").is_some());
        assert!(cx.debug_bounds("lace-math-block-rendered").is_some());
        assert!(cx.debug_bounds("lace-math-inline-pending").is_none());

        // Malformed TeX completes as a subtle error fallback, not pending.
        root.update(cx, |root, cx| {
            root.show = false;
            cx.notify();
        });
        let state = root.read_with(cx, |root, _| root.state.clone());
        state.update(cx, |state, cx| state.set_text("Bad $\\frac{1}{$", cx));
        cx.run_until_parked();
        root.update(cx, |root, cx| {
            root.show = true;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("lace-math-inline-pending").is_some());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("lace-math-inline-error").is_some(),
            "completed conversion failure renders literal TeX with error marker"
        );
        assert!(cx.debug_bounds("lace-math-inline-pending").is_none());
    }
}
