# Changelog

All notable changes to lace-gpui are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate uses
[Semantic Versioning](https://semver.org/).

## [0.5.16] - 2027-01-01

### Added

- `TranscriptView`: a draggable scrollbar in its own lane, hover actions on
  messages (`MessageActions`, `TranscriptEvent::Message`), and fork lines
  (`BranchLine`, `set_branches`, `TranscriptEvent::BranchClicked`).

### Fixed

- `TranscriptView` leaves its background to the panel that hosts it.
- `ComboBox`: a long list shows 12 rows and scrolls, and opens above the combo
  when there is more room there. It used to run out of the window. Its list
  hangs next to the combo instead of covering it.

## [0.5.15] - 2027-01-01

### Fixed

- The button that folds a dock away goes back to its normal colour once it has
  moved from under the pointer. Its icon kept the hover colour until the next
  thing happened in the window. This holds for every button that moves as it is
  pressed.
- `ScrollArea`: its bar follows at once when the area or what it holds changes
  size, not only with the next redraw.
- `TranscriptView::clear`: the next conversation is shown from its end, also
  after scrolling up in the one before.

### Added

- `PromptComposer::fill`: the prompt takes the height its panel has left, and
  the text box grows with it.
- `ScrollArea::lane_on_overflow`: room for the bar only while there is one.
- `TranscriptView::set_older` and `TranscriptEvent::OlderWanted`: the agent
  transcript asks for older entries by itself when its first ones come near.

## [0.5.14] - 2027-01-01

### Fixed

- The button that folds a dock away has its icon in every app. It used
  gpui-kit's own icons, which only an app that ships them could draw.
- A menu shortcut longer than its label is no longer cut while the row has room.
- Mermaid: a flowchart line that chains several labelled arrows
  (`A -->|yes| B -->|no| C`) draws every arrow. Before, such a diagram came out
  wrong.
- A Mermaid drawing in a narrow place has no empty space above and below it.

### Changed

- The agent transcript tells its speakers apart: your messages are tinted with
  the accent on the right, the agent's are neutral on the left, each with an
  icon, and the panel behind them stays as it was.
- A folded tool call is its header line alone in its frame, and arguments too
  long for the line end in an ellipsis. A call that went well
  has a check mark in place of the `ok` tag.

### Added

- `TranscriptView::set_time` and `TranscriptModel::set_time`: when a message or
  a tool call happened. The transcript shows the time of day, with the date
  before it on any other day.
- Pictures in the transcript: an entry can name PNG, JPEG, GIF, WebP and SVG
  pictures (`set_pictures`). Each is a card that asks the app for its bytes when
  it is first drawn (`FetchPicture`, answered with `supply_picture` or
  `fail_picture`), grows on a click, and has buttons to copy and save. An SVG
  with scripts or outside links is not drawn.
- The composer takes files: a paper clip, drag and drop, and pasting a picture
  (`accept_files`; `AttachRequested`, `FilesOffered`, `PicturePasted`), with a
  small preview on the attachment.
- Six dock icons: `DockIcon::LeftCollapse`, `LeftExpand` and the same for
  `Right` and `Bottom`.

## [0.5.13] - 2026-12-31

### Changed

- Icons, tab bars and menus follow the font size. The icon on a dock tab and on
  a sidebar tab, a title bar's buttons, the tab bar's height, the sidebar's
  rails, and a menu's icons, check marks and arrows grow and shrink with the
  text beside them. At the default font size nothing changes.
- `FONT_SCALE_RANGE` ends at 1.5 (150 %) instead of 2.0.

### Added

- `CheckBox::wrap`: a label wider than its room breaks into lines instead of
  running out of it.

## [0.5.12] - 2026-12-30

### Fixed

- Text fields, spin boxes and the like have a visible outline in Cream. It was
  held to a contrast on the window only, and the nearest colour that had it was
  almost the field's own white. Outlines now show on the field too.

## [0.5.11] - 2026-12-30

### Added

- `dock_icons::set_tab_icon`: an icon before a panel's name, on its dock tab,
  its sidebar tab, the title over its slide-out and the pane being dragged. It
  can change while the panel is open. Until now a panel with a `tab_name` had
  a plain dock tab, and its sidebar icon was fixed when it was made pinnable.

## [0.5.10] - 2026-12-29

### Fixed

- Markdown that starts with a malformed `---` block no longer freezes the app.
  The YAML parser loops forever on an unclosed quote, and panics on an
  undeclared tag. `scan_frontmatter` now leaves such a block out, so
  `MarkdownView`, export, outline, lint and chunks show it as ordinary text.
  A quoted text over several lines counts as unsafe too.

## [0.5.9] - 2026-12-26

### Added

- `controls::TitleBar`: a window's own title bar on the window's ground, with
  the app's icon, the title in the middle, a dot for unsaved changes, room for
  controls, and the window buttons. Dragging, double-click and Windows' snap
  layouts work as before. Open the window with `TitleBar::window_options()`.
- `dialogs::init`: every `Window::prompt` is a question box in the theme, drawn
  in the window.
- `dialogs::pick_path`: a file dialog in the theme, to open or save a file or
  to choose a folder. It has the person's folders and drives, a list that
  sorts, a filter, a new folder, and asks before it replaces a file. **System
  Dialog…** opens the system's. On Windows files, folders and drives have the
  icons Explorer shows.
- `dialogs::DialogFrame`: the box these dialogs share, for the app's own: a
  title bar in the tab strip's colour with a close button, and the body.

### Changed

- Theme Studio uses all three; its menus are in the title bar.

## [0.5.8] - 2026-12-26

### Added

- `MenuHover` decides when submenus open and close under the pointer, so every
  app's menus feel the same. A submenu opens after 150 ms, in the place of
  another's as soon; one that is open stays while the pointer moves sideways,
  on its way into it, until it pauses. The app runs the timer it asks for.

### Changed

- `SUBMENU_OPEN_DELAY` is 150 ms (was 225).
- Theme Studio's submenus wait for the pointer to rest; they opened and closed
  the moment it crossed an item.

### Deprecated

- `MenuNav::settle_delay` and `SUBMENU_CLOSE_DELAY`: use `MenuHover`.

### Fixed

- A menu lights one item. While the pointer rested on another item before a
  submenu closed, that item and the one it was opened from were both lit.

## [0.5.7] - 2026-12-26

### Added

- A menu, or a submenu, with more items than it shows has a thin scrollbar at
  its right edge, which can be dragged. Items keep their width and place.

## [0.5.6] - 2026-12-25

### Fixed

- The widest item of a menu could lose its last letters to an ellipsis: the
  menu was a fraction of a pixel too narrow for it.

## [0.5.5] - 2026-12-25

### Added

- A checkable menu item can have an icon and still show its mark. In a menu
  where one does, the check marks and dots get a column of their own before the
  icons (`MenuItem::mark_column`); until now the icon took the mark's place.
  Other menus look as before.
- `LineEdit::icon`: an icon before the text, such as a search field's lens.
- `MenuNav::settle_delay`, `SUBMENU_OPEN_DELAY` (225 ms) and
  `SUBMENU_CLOSE_DELAY` (400 ms): how long the pointer rests before a submenu
  opens, and before another item closes it.

### Fixed

- A submenu no longer closes under the pointer that crossed another item on its
  way into it: `MenuNav::hover` makes the items the submenu was opened from
  current again. It now returns whether anything changed.

## [0.5.4] - 2026-12-25

### Fixed

- `ProgressRing` no longer panics when the style's font is smaller than 9 px,
  as under `with_font_scale` on a canvas zoomed far out. The least size of its
  label and line now shrink with a style scaled down. At scale 1 and above
  nothing changes.

## [0.5.3] - 2026-12-24

### Added

- Menu items can have a tooltip: `MenuAction::tooltip` (and `MenuItem::tooltip`).
  It looks and waits like Lace's other tooltips, but sits beside the menu,
  level with the item, so it never covers it; below the item for a submenu's,
  or where the window has no room beside. Greyed-out items show theirs. It
  follows the pointer only: the keyboard's current item shows none.
  `MenuAction` gained a public field, so a struct literal of it needs
  `..Default::default()`.

## [0.5.2] - 2026-12-24

### Fixed

- Controls under `with_font_scale` (a zoomed canvas) scale as a whole. Check
  box and radio indicators, combo and spin box arrows, button icons, switches,
  sliders, progress bars, paddings and corner radii kept their size while the
  text and heights followed. At scale 1 nothing changes.

- The Markdown corpus tests build on Linux, and CI checks the feature
  combinations with the libraries GPUI needs there.

## [0.5.1] - 2026-12-22

### Added

- **`lace-widgets::agent`**: generic agent / workbench widgets with no agent
  or contract dependency, bound by host callbacks and events:
  - `TranscriptView` — an append-only transcript on gpui's variable-height
    `list` (tail-following) of messages, tool calls, citations and status
    markers. Streaming deltas concatenate byte-exact and re-measure only
    their row; scrollback prepends preserve stable ids. Tool output above
    4 KiB carries a preview, size and blob key, loads in 256 KiB chunks when
    expanded (in order, byte-exact, via `TranscriptEvent::FetchChunk` /
    `on_fetch`; fetches are deferred outside render and generation-guarded so
    stale or empty chunks are ignored), and renders only its visible lines;
    hosts release far-row chunks with `release_chunks`. Message bodies render
    on `lace-markdown-gpui`'s `ChatMarkdown` with the new
    `lace-widgets/markdown` feature, and as plain text with CommonMark-style
    fenced code blocks (`split_fences`: fence length, backtick info string
    and ≤3-space indent rules) without it.
  - `PromptComposer` — a multi-line input with Enter or Ctrl+Enter submit,
    submit modes, Up/Down command history, removable attachment chips,
    submission restore, and a Stop action (also Escape) while a run is
    active; `allow_submit_while_running` keeps Send, submit modes and Stop
    available mid-run.
  - `DecisionCard` — a pending approval with an optional vertically
    scrollable diff or dry-run preview and Allow / Deny / Always callbacks,
    plus `Y` / `N` / `A` shortcuts on the focused card (Enter never
    approves; a focused card shows its focus ring while pending).
- GitHub Actions CI (`ci.yml`: workspace, Mordant and feature-matrix jobs on
  Linux/Windows plus an all-features Tree-sitter precedence check) and a
  tag-driven GitHub release workflow (`release.yml`) that validates the version
  against `Cargo.toml`, extracts release notes from this changelog and runs CI
  before creating a GitHub release. crates.io publishing remains deferred while
  the workspace has unpublished path crates and local patches.

### Fixed

- `Cargo.lock` now matches the `[patch.crates-io]` `gpui-fast` path entry, so
  `cargo … --locked` resolves again.
- Patched `gpui-fast` 0.1.23 with the dock-canvas paint-cost fixes: a
  background-only rounded quad stays one primitive instead of splitting into
  five, scene layers insert primitives directly instead of cloning and
  reinserting at pop, compiled rounded-clip scenes reserve and reuse their
  batches, and quad insertion plus opacity-1.0 colour conversion take fast
  paths. Dot appearance is unchanged; the upstream-ready diff is in
  `patches/gpui-fast-scene-perf.diff`.

## [0.5.0] - 2026-12-20

### Added

- **`lace-markdown`** (`crates/lace-markdown/`): a pure, GPUI-independent
  Markdown crate containing the canonical `SyntaxPalette` (editor/status
  colours and all 41 GPUI syntax roles), the semantic role ↔ TextMate mapping,
  lossless Zed/GPUI `HighlightTheme` JSON conversion, Syntect theme conversion
  and import of Syntect/`.tmTheme`/VSCode JSONC themes (optional features
  `syntect` and `vscode-jsonc`) with a `ConversionReport` for dropped
  backgrounds, collapsed weights, inferred/defaulted roles and warnings;
  shared `MarkdownFeatures` and closed-frontmatter eligibility scanning; the
  shared `MediaPolicy` link/image allowlist; optional `mermaid` pure theme
  derivation and bare SVG rendering (`render_svg`,
  `render_svg_with_options`, `MermaidError`, bounded source sizes); optional
  `html-export` headless HTML export (`render_html`, `HtmlExportOptions`,
  `RawHtmlPolicy`, `LineBreakStrategy`, `ExportError`, engine switches,
  palette-derived highlight/Mermaid themes, shared URL policy); and optional
  `outline`/`lint`/`chunker`/`harness` helpers (`outline`, `lint`, `fix_lint`,
  `chunk`, `HarnessError`).
- **`lace-markdown-gpui`** (`crates/lace-markdown-gpui/`): the GPUI Markdown
  surface for the opt-in Mordant backend: `MarkdownView` builder,
  `ChatMarkdown`/`ChatMessage`/`ChatSegment`/`NativeSegment` streaming and
  native chat model, shared `TextViewStyle` code styling and copy/actions,
  keyboard-accessible native frontmatter cards (Show all / Fields / Source
  disclosure), async bounded-cap math rendering (shared `katex-rs` context,
  16 KiB TeX / 256 KiB MathML caps, bounded layout-model LRU, literal-TeX
  fallback), `MarkdownPalette` theme projection, and the `mordant-diagram`
  feature's lazy cached Mermaid SVG cards (bounded pending queue/LRU, shared
  `Arc<Image>`, Diagram/Source toggle, copy, error fallback).
- Root features `mordant` (opt-in Mordant backend and GPUI Markdown surface,
  requiring a GPUI backend), `mordant-syntect` (Syntect fallback highlighter
  and pure Syntect conversion/import), `mordant-tree-sitter` (preferred
  Tree-sitter highlighter with the explicit core language set and no
  all-grammars feature), `mordant-diagram` (lazy cached Mermaid SVG cards),
  `mordant-export` (pure headless HTML export) and `mordant-harness` (pure
  headless outline/lint/chunker helpers). The two headless features do not
  enable GPUI, `gpui-kit` or a backend.
- The patched `gpui-base` opt-in Mordant backend: `MarkdownBackend`
  (`Native` default, `Mordant`), `MordantOptions`, dedicated
  `TextView`/`TextViewState` constructors, Mordant AST → GPUI document
  conversion with source spans, backend-neutral `DocumentExtensionRegistry`
  and opaque extension nodes (`frontmatter`, `math.inline`, `math.block`,
  `html.block`, `html.inline`), `CodeBlock::fence_closed()` closure metadata,
  the `TextView::code_block_renderer`/`CodeBlockRenderContext` presentation
  hook, and panic-safe plain-text fallback.
- `src/syntax.rs` derives a contrast-checked `SyntaxPalette` for all 37
  curated Lace themes, and `skin::publish` installs the bridged GPUI
  `HighlightTheme` before `Theme::sync_base`; imported Zed/GPUI, VSCode and
  `.tmTheme` palettes convert with `ConversionReport` warnings. Imported
  syntax overrides are in-memory/session-only for now.

### Changed

- Upgraded `mordant` from 0.12.0 to 0.13.0 across `lace-markdown`,
  `lace-markdown-gpui`, the patched `gpui-base` crate and their lockfiles.
- HTML export registers palette-derived Syntect themes directly with
  `mordant::highlighter::register_syntect_theme` instead of serializing
  `.tmTheme` XML and calling `register_custom_theme`.
- Pure Mermaid rendering and export Mermaid SVG generation now use the
  published `mordant::diagram::render_mermaid_svg` helper; the direct
  `mermaid-rs-renderer` dependency was removed from `lace-markdown`. Export
  keeps its own server-mode HTML wrapper because Mordant 0.13 still emits a
  stray closing `</div>`.
- Math rendering and export use Lace's own bounded `katex-rs` renderers
  instead of Mordant 0.13's math HTML extensions, whose process-global
  memoization caches remain unbounded.
- `mordant-export` and `mordant-harness` now depend only on the pure
  `lace-markdown` crate and work without a GPUI backend; `lace_gpui::markdown`
  gates GPUI surface re-exports on `mordant` and re-exports pure export/harness
  helpers per headless feature.
- `MarkdownView` keys its `TextViewState` by view id, backend and every
  `MordantOptions` parser field, so changing parser settings reinitializes the
  state while source updates with the same configuration retain it.
- The default Markdown backend and existing `markdown-rs`/HTML behavior remain
  unchanged unless `mordant` (or an explicit `MarkdownBackend::Mordant`) is
  selected.

### Fixed

- Streaming frontmatter: frontmatter detection now runs only at absolute
  document offset zero, closed synthetic frontmatter is never spliced from a
  suffix append, and closed-frontmatter eligibility is shared by the native
  adapter, export, outline, lint and chunker so unclosed or non-YAML leading
  `---` preserves the document body. Frontmatter requires LF/CRLF lines; bare
  CR input remains ordinary text with no synthetic or duplicate card.
- Streaming append routing: the new tail heuristic applies only to Mordant
  Markdown so HTML appends stay on the HTML parser, and native Markdown keeps
  its footnote-driven whole-parse path. Mordant appends with no reusable
  last-block span parse the whole document, preserving leading
  indentation/block kinds; raw-HTML boundary changes (partial/completed tags
  and raw-HTML openings) and list-boundary merges also whole-parse. Nested
  fence ancestor offsets are memoized per parse instead of repeated
  exponentially. An exhaustive public-state probe over all 15,470
  char-boundary splits of the 652 CommonMark examples found 0 mismatches.
- Source ranges for fenced code blocks (including quote/list-contained and
  nested fences, using `CodeBlock::fence_closed()` metadata), multiline setext
  headings and header-only GFM tables.
- Shared `MediaPolicy` parity between GPUI and export: both filter decoded
  link/image destinations using a single-pass escape/entity decoder shared with
  visible text; GPUI `link`/`image_source` overrides compose with policy by
  default, with explicit `link_unfiltered`/`image_source_unfiltered`
  overrides; export emits only visible link/alt text for blocked destinations.
- Filtered image callbacks (`MarkdownView::image_source`) reject policy-blocked
  inputs before invoking the callback and validate returned structured
  resource URIs/locations; opaque custom/preloaded payloads remain
  callback-owned. `image_resource` provides a structured rewrite API. Export
  exempts generated footnote anchors/backlinks from fragment filtering.
- Export/harness semantics: outline decodes entities/escapes in a single
  non-recursive pass, handles soft line breaks, builds one `LineIndex` per
  request and returns full heading source ranges; chunker classification comes
  from Lace's configured parser AST, chunk ranges are AST/line-aware
  (preserving indented/fenced code and heading context, skipping
  link-reference definitions and reparsing to reported block kinds); unclosed
  frontmatter no longer drops content; bare-CR lines are not frontmatter
  delimiters; parser nesting depth is bounded before calling Mordant;
  chunker-only builds no longer enable `mordant/chunker` (no Mermaid/Syntect
  stack).
- Mermaid/math robustness: pure Mermaid validates source size and converts
  renderer panics/errors to `MermaidError`; GPUI diagram cards use a bounded
  LRU cache storing one shared per-key outcome+`Arc<Image>` payload (bytes
  include outcome and image), a bounded pending queue (64) with per-entity
  coalescing and at most two worker tasks dropping dead/superseded work,
  `CodeBlock::fence_closed()` nested-fence handling, size prechecks,
  per-result SVG (`MAX_DIAGRAM_SVG_BYTES` = 2 MiB) and error-message
  (`MAX_DIAGRAM_ERROR_BYTES` = 1 KiB) caps, generation guards and background
  rendering; live cards retain their current shared payload until replaced or
  dropped. Math conversion runs on GPUI background tasks via a Lace-owned
  shared `KatexContext` and uncached `katex-rs` `render_to_string`, with a
  bounded keyed scheduler (`MAX_PENDING_MATH_CONVERSIONS` = 64,
  `MAX_CONCURRENT_MATH_CONVERSIONS` = 2, identical requests coalesced,
  dead/superseded waiters dropped), 16 KiB TeX / 256 KiB MathML caps, a
  bounded validated single-parse layout-model LRU (128 entries / 4 MiB),
  plain literal TeX while pending, generation-guarded publication and a subtle
  marker only on completed errors; live nodes retain their model outside the
  LRU while displayed. Export math uses Lace's bounded KaTeX renderer
  (64-entry FIFO cache, 16 KiB source / 256 KiB output caps, caught failures as
  escaped `katex-error` spans) instead of Mordant 0.13's unbounded math
  extension caches.
- Theme export registration is on-demand (skipped without code blocks or when
  highlighting is off), content-hash named and cached by normalized theme data;
  Lace calls Mordant 0.13's `register_syntect_theme` directly, caps distinct
  registered palettes at `MAX_REGISTERED_EXPORT_THEMES` (32) and returns
  `ExportErrorKind::ThemeRegistration` past the cap while same-palette cache
  hits succeed. Palettes already registered remain in Mordant 0.13's
  process-global registry because published Mordant has no removal API
  (documented limitation).
- Native chat segments render in an accessible `Role::Group` with their stored
  or plain-text accessible label; frontmatter cards have keyed-state
  pointer/keyboard (Enter/Space) Show all and Fields/Source controls with
  `Role::Group`/`Role::Button`, count/action and per-entry labels.
- All nine CommonMark span-invariant gaps found by the corpus are fixed:
  tab-indented code padding mappings, exact link-reference-definition ranges
  and following-paragraph/list-item starts, and line-normalized multiline code
  span segments (including CRLF and container prefixes). The tail guard now
  skips syntactic GFM task-list markers (`- [x]`, `1. [ ]`, including
  cross-chunk splits), cutting 50 KB streaming benchmark whole reparses from
  99 to 4.

### Tests

- Added official CommonMark 0.31.2 (652 examples) and GFM 0.29 extension
  (24 examples) corpus fixtures with conversion/no-fallback/span-invariant
  validation, representative streaming split/chunk equivalence tests, and an
  ignored 50 KB append-reparse benchmark (`mordant_append_benchmark_vs_native_50kb`).
  Corpus: zero panics/fallback/span failures. Exhaustive ignored public-state
  probe over all 15,470 char-boundary splits of the 652 examples found 0
  streamed-vs-full mismatches. Benchmark (release): Mordant 56.65 ms vs native
  88.13 ms total (0.643x, −35.7%; per-append 0.750x), within the ≤10%
  promotion criterion.
- Round-2 regression coverage includes streaming split parity for leading
  whitespace, partial raw HTML, list merges and bare-CR inputs; depth 32/64
  nested fence range budgets; bare-CR frontmatter; chunk reparsing/default vs
  `core_only`; single-pass decoding and footnote fragment policy; export math
  caps/errors; 32-theme cap, failure and concurrent registration; 1000-heading
  outline; chunker-only dependency isolation; image callback input/return
  validation; math queue admission/coalescing/liveness; and Mermaid shared
  payload identity, caps, eviction and live retention.

### Notes

- Known limitations while Mordant remains opt-in: `markdown-rs` is still the
  default backend; deferred extensions (definition lists, fenced divs, alerts,
  sub/superscript, emoji, link attributes and extra Tree-sitter languages) are
  not compiled; the resvg/raster Mermaid fallback (`mordant-diagram-raster`) is
  not implemented; and persistent syntax override storage is deferred.
- Additional documented limits: palettes already registered through the export
  path remain in Mordant 0.13's process-global theme registry for the process
  lifetime even after the 32-palette Lace cap; live math nodes and Mermaid
  cards retain their current payload outside bounded caches until replaced or
  dropped; opaque custom/preloaded image payloads are callback-owned; export
  math uses a 64-entry FIFO cache (16 KiB source / 256 KiB output caps); export
  Mermaid keeps its own HTML wrapper because Mordant 0.13's diagram HTML
  renderer still emits a stray closing `</div>`; Mordant 0.13's math HTML
  extensions remain unbounded; bare-CR lines are ordinary Markdown rather than
  frontmatter.
- Feature-matrix CI workflow is not committed yet; feature combinations are
  checked manually (including that Tree-sitter wins when both Tree-sitter and
  Syntect features are enabled). Isolated highlighter-choice/token-color
  snapshots, broader math UI fixtures and an integrated viewer/chat demo remain
  future hardening; promotion to default requires an explicit decision.

## [0.4.2] - 2026-12-19

### Changed

- Dock tabs (regular and pill), sidebar rail tabs/buttons and floating pane
  tabs now share Lace's 10 pt UI font with sidebar titles, expressed through
  a shared rem-based `typography::TEXT_SIZE` so they follow the kit's theme
  font size, Lace's central font scale and Windows DPI scaling. Tab labels
  drop from the stock 14 px `.text_sm()` to 13.33 px at the default rem.
- Pill tabs trim 6 px from the strip's title height instead of 8 px, giving
  a 24 px pill in a 30 px strip (26 px for 32 px title-height themes) and
  bringing the label-to-capsule ratio closer to regular tabs.

## [0.4.1] - 2026-12-18

### Added

- **Pill mode for tabs and sidebar buttons**, independent of the modern
  look: dock pane tab bars, sidebar rail buttons and lace-widgets
  `TabWidget` / `TabBar` draw each tab as a separate rounded pill with a
  small gap, a filled active pill and transparent inactive pills until
  hovered. A separate optional pill radius overrides the theme's tab/control
  radius only in pill mode (`TabEdgeStyle::pill_radius`,
  `SidebarStyle::pill_radius`, `LaceStyle::pill_radius`), with values at
  least half the pill's height clamped to fully round ends. The toggle and
  radius live on the app appearance in `skin` (`set_pill_tabs`,
  `set_pill_radius`) and on `LaceStyle` (`pill_tabs`, `pill_radius`). Pills
  keep the theme's regular dock tab-bar height and sidebar rail tab
  thickness and padding; only their shape and styling change. Each pill is
  outlined in the theme's tab-line colour and thickness, with the active
  pill using the theme's active-tab outline or indicator colour and regular
  hover colours applying on hover, across dock tabs, edge tabs, sidebar
  rail buttons and lace-widgets tabs. With pill mode and the modern look
  both on, active pills cast a raised soft shadow and hovered pills a
  lighter one, scaled by the global `shadow_strength` / `shadow_blur`
  settings; the scroll row extends vertically so the dock pill shadow is
  not clipped while the strip itself keeps its height.
- The workbench gained a "Pill tabs" switch beside "Modern look" and a pill
  radius control in the Appearance panel.
- Theme Studio gained `app.pill_tabs` and optional `app.pill_radius` (null
  follows the theme default), tooltips, JSON round-trip tests, menu entries
  and pill-aware preview/gallery tabs.

### Changed

- Sidebar rail tabs and pills sit 1 px further from the window edge (left
  rail from the left edge, right from the right, bottom from the bottom).
- Workbench chart hints describe the current mouse model (drag box-zooms,
  middle-drag pans).

## [0.4.0] - 2026-12-18

### Added

- **Lace Theme Studio** (`theme-studio/`, crate `lace-theme-studio`): an app
  for building custom themes live, stored as JSON (theme spec, colour
  overrides, style settings and an optional `app` section for toggles such as
  the modern look). It has a Gallery tab covering nearly every widget type,
  and a tooltip on every setting.
- **Dual y-axis chart** (`chart_px::dual_axis`): left and right y-axes with
  independent scale types, each series assigned to one axis (shown in the
  legend). One axis is active and drawn thicker; clicking a series or an axis
  activates it, and pan and zoom move x plus the active y-axis only.
- `LinePlot` follow window: a streaming plot follows the newest data until
  the user pans or zooms; Fit or reset resumes following.
- Shadow settings on `LaceStyle`: `shadow_strength` and `shadow_blur` scale
  every shadow, `popup_shadow` the popup panel only. Theme Studio exposes all
  three.
- Inner shadow on the switch track, checkbox and radio button in the modern
  look.
- gpui-kit's scrollbar (e.g. `Textarea`) takes Lace's colours and geometry,
  through a patched `gpui-base` (`patches/gpui-base`): inset, rounded track,
  centred thumb snapped to device pixels.

- **Zero-copy 3D presentation** (`shared-texture` feature, Windows + gpui-fast):
  the wgpu DX12 renderer draws into a two-texture front/back ring of textures
  shared with gpui-fast's D3D11 renderer, so frames skip the CPU readback and
  GPUI never samples a texture D3D12 is writing. Separate shared write and
  read `ID3D12Fence`s per slot (opened on D3D11 as `ID3D11Fence`s) replace the
  per-frame CPU `device.poll` wait: D3D11 queues a GPU `Wait` on the write
  fence only before first sampling a new write value, while every frame that
  samples the texture queues an increasing `Signal` on the read fence, and the
  D3D12 side waits for the latest read signal before reusing a ring slot. The D3D12 resource relies on documented simultaneous-access decay to
  `COMMON` before D3D11 samples it. A CPU-wait single-buffer fallback is kept
  only when the shared fence cannot be created, and `describe()` names the live
  sync method. Falls back to readback, then CPU. Needs the updated
  `patches/gpui-fast-d3d11` `[patch.crates-io]` entry. The workbench selects it
  with `--view3d-shared` or the 3D toolbar; `LACE_VIZ_SHARED_DEBUG=1` enables
  wgpu/D3D12 debug and validation flags.
- **`crates/lace-viz`**, the pure visualization core, vendored from
  gpui-toolkit's ISC-licensed `gpui-mesh` and `gpui-scene3d` (see
  `crates/lace-viz/NOTICE.md`): mesh data model, orbit camera, transfer
  functions, chunk preparation, a CPU z-buffer rasterizer, volume raycasting,
  legend/colour-bar drawing, time playback and PNG/MP4 movie export. It has no
  GPUI dependency and no default `wgpu` dependency, so it builds on every
  backend and on wasm. Its optional `wgpu` feature adds an offscreen `wgpu` 31
  renderer (`scene3d::gpu`, ported from upstream `gpu_render.rs`) and the
  GPU-preparation helpers it uses. It carries upstream's CPU-only integration
  tests, including the allocation contracts (with a test-only counting
  allocator vendored from `gpui-profiler`), and under `wgpu` the two upstream
  renderer tests (`camera_precision`, `gpu_upload_limits`).
- **`lace-viz::d3`** adds CPU linear, log, time, band, point and ordinal
  scales, ticks, marching-squares contours, and LTTB/min-max decimation from
  gpui-toolkit, with upstream unit tests.
- **`crates/lace-viz-gpui`**: `SceneView` and its presenters. A `Scene` and a
  `Camera` render through a pluggable `ScenePresenter` (the CPU rasterizer by
  default). GPUI element state caches the frame under `presentation::RenderKey`
  and evicts the atlas image when the frame is replaced or the element disappears.
  `SceneView` also has `set_presenter`/`presenter_description`, and `ScenePresenter`
  gained a defaulted `describe`.
- **Offscreen `wgpu` 31 presenter.** With the `wgpu` feature,
  `WgpuPresenter` renders a scene on a standalone headless device into an
  owned target, reads it back as the same `Frame` the CPU rasterizer returns,
  and keeps the uploaded scene cached between frames (geometry by revision,
  materials by value). It is never required: no adapter, a failed device
  request or a device loss switches it permanently to `CpuRaster` and records
  why in its status.
- **`LinePlot`**, a reusable streaming 2D line plot: growing capacity-capped
  series, scales-derived numeric axes, viewport-driven LTTB decimation (only
  visible samples, re-decimated on zoom/pan/resize), drag-to-pan,
  wheel-to-zoom about the pointer, `fit_x`, theme-aware `PlotStyle`, and SVG
  export.
- **Workbench panes.** `examples/lace_workbench.rs` gains a "3D View" pane
  (a torus mesh with drag-to-orbit, wheel-to-zoom, Fit and Wireframe; with
  the `wgpu` feature a GPU button switches between `CpuRaster` and
  `WgpuPresenter` and the status line names the transport) and a
  "2D Graphs" pane (a 4,096-bin spectrum and a 25 Hz streaming series on
  `LinePlot`, Gaussian contours, calibration scatter and channel power bars,
  Grid and Fit toggles, SVG export, and live theme restyling).
  Both arrive through the new `viz` feature, which the backend features carry.
- **`px`-style chart builders** ported from `gpui-px`:
  `lace-viz::px` holds pure, GPUI-free builders, validation, data shaping,
  scales (reusing the vendored `d3::scale`), frame/legend/colorbar layout,
  colour scales (`ColorScale`/`ColorRange`), and hover hit-testing with unit
  tests for `line`, `scatter`, `bar`, `area`, `histogram` and `heatmap`.
  `lace-viz-gpui::px` adds `BuildChart::build(cx)` and the `ChartView` entity,
  painting with `gpui_kit` paths, quads and shaped text from the active theme
  (`PxStyle::from_theme`); line charts reuse `LinePlot`, and scatter, bar,
  area, histogram and heatmap have hover tooltips (scatter/heatmap also have
  an optional colorbar). The workbench gains a **Charts** pane showing each
  ported kind through the new builder API. Box plot, pie, contour/isoline,
  treemap, mesh/surface3d, the extra express families and the interaction
  state machine stay out.
- **Extended `px` chart builders and interactions:** ported the remaining
  skipped chart kinds into `lace-viz::px` / `lace-viz-gpui::px` — box plots,
  pie/donut, filled contours and isolines (reusing the vendored `d3::contour`
  marching-squares code), treemaps (all five tiling methods), and 3D mesh and
  height-field surface charts whose builders produce a `scene3d::Scene` and
  `Camera` and paint through the existing `SceneView` CPU/wgpu/shared-texture
  presenters with drag orbit and wheel dolly. Added portable `express`
  helpers: chart annotations (text, hline/vline, bands, arrows), 2x2 facet
  grid small multiples, and scatter size mapping (colour mapping already
  existed). Added a pure `ChartInteraction` state machine (pan, zoom with
  history, brush selection, double-click reset, keyboard navigation, hover
  domain and crosshair) shared by `ChartView` and `LinePlot`; all 2D charts
  now show hover tooltips/crosshairs, drag/wheel editing and annotations.
  `LinePlot` gained log x/y axes, configurable series stroke widths, point
  markers, hover crosshair/tooltips, interactivity flags and legend/title
  painting through `ChartView`. The workbench **Charts** pane now shows 15
  cards (all ten 2D kinds plus log line, box, contour/isoline, treemap, mesh
  torus, 3D surface and facet grid).
- A root `wgpu` feature (`["viz", "lace-viz-gpui/wgpu"]`) enables the GPU
  presenter in the workbench.
- A `rust-toolchain.toml` pinning Rust 1.100.

### Changed

- **Breaking:** the workspace is `edition = "2024"` with
  `rust-version = "1.100"` and workspace `resolver = "3"`. The MSRV of
  `lace-gpui` and `lace-widgets` rises from the 2021 edition's to Rust 1.100.
- `lace-gpui` has two new optional dependencies (`lace-viz`,
  `lace-viz-gpui`) behind the `viz` feature; a default build pulls neither.
- `SceneView` manages painting and cache eviction through its GPUI element.
  The manual `paint_into` and `clear_image` methods were removed.
- **Chart mouse controls:**

  | Gesture | Action |
  |---|---|
  | Left-drag | Box-zooms; in or out by drag direction |
  | Middle-drag | Pans |
  | Ctrl+left-drag | Zooms the axis the drag moves along |
  | Wheel | Zooms about the pointer |
  | Double-click | Resets the view |
  | Right-click | Opens the chart menu |
- Item views (table, tree, list) drop their inner padding. The vertical
  scrollbar lane runs beside the header. The frame line is stronger. Bars keep
  half the corner radius clear of the rounded corners.
- Scrollbars:
  - Pixel-snapped and centred at fractional scale factors.
  - Accent-tinted handle with equal end and side gaps.
  - 300 ms ease-out growth.
  - Auto-hide bars fade in over 300 ms, hold 2 s, then fade out over 500 ms.
- Popup panel shadow: 0.8× in the standard look, 1.8× in the modern look.
- The workbench toolbar no longer draws a bottom border.
- 2D Graphs: the contours slot uses the interactive isoline chart; the live
  plot only redraws itself per sample.
- The chart menu's "Show crosshair" uses a crosshair icon.

### Fixed

- Panning a `LinePlot` no longer zooms:
  - A gesture pins the auto y-axis instead of letting it refit to the newly
    visible data.
  - A user y-range is no longer rounded out to nice ticks on every pan step.
- Lines, areas, scatter points and `LinePlot` series are clipped at the plot
  edge instead of being clamped (flattened) onto it.

## [0.3.0] - 2026-12-16

### Added

- An existing sidebar is a drop target: dropping a pane on its tab rail or on
  its open panel adds the pane to that sidebar. The rail fills and the panel
  outline lights up while a pane hovers them. No sidebar is created when none
  is shown.

## [0.2.1] - 2026-12-16

### Added

- Sidebar panels slide out and back in (145 ms ease-out).
- A sidebar panel can be dragged out of the sidebar by its titlebar.

### Fixed

- Resizing a sidebar panel keeps its edge where it was grabbed instead of
  jumping it under the pointer.

### Changed

- **Breaking:** the GPUI backend is now chosen by feature. `gpui-fast`
  ([GPUI Fast](https://github.com/longbridge/gpui-fast)) is the recommended
  backend and `gpui-pre` keeps gpui 0.3. `gpui-kit` alone no longer builds;
  dependents that enabled it should enable `gpui-fast` instead.
- gpui-kit is used without its default features, so only the chosen backend
  is built.
- `lace-widgets` defaults to `gpui-fast`.
- The workspace links its examples and tests with an 8 MB stack on Windows,
  because GPUI Fast overflows the default 1 MB stack in debug builds.

## [0.2.0] - 2026-12-16

### Added

- **Item views.**
  - Columns outside the horizontal viewport are culled.
  - Columns can be pinned to either viewport edge.
  - Item views report changes to their visible row and column ranges.
  - Item views can sort by several columns.
- **Lazy tables and trees.**
  - A lazy table fetches only the rows it draws, and measures its row pitch to
    work out the visible ranges.
  - Lazy tree children are requested when a node is expanded.
- **Accessibility:** item views expose accessible row and cell labels.
- **Theme JSON import**, in Lace's own form and as gpui-kit's `ThemeSet`.
- **Colour-role overrides** on a resolved theme. They are checked and bounded.
- **Saved sidebar pins:** pinned sidebar panels are saved and restored.
- **Floating panes:** panes can float out of the dock and keep their own saved
  state.
- **Missing panels:** a dock panel this build cannot construct is drawn as a
  Lace placeholder.
- **Restore tracking (`restore`):** restored panes go back where they were, and
  are pinned again after a load.
- **Window-edge drop targets:** a pane dropped on one docks outermost on that
  side of the window.
- **Edge bands:** full-width top and bottom dock bands.
- **Workbench demos:** wide lazy tables, on-demand tree branches, layout
  save/restore and a theme file.

### Changed

- The drop cross uses theme colours at 75% opacity.
- The collapsed bottom strip fits its contents.
- Tab scroll arrows have hysteresis, so they no longer flicker.
- The title-bar buttons sit on a card with a rounded corner and a soft, tinted
  shade.

### Fixed

- A selected segment in a segmented control shows its full outline.
- Window-edge drop targets no longer appear while a splitter or band is being
  resized.
- Resizing a sidebar panel no longer closes it.
- A maximized sidebar keeps the dock's margins for the current mode.

## [0.1.0] - 2026-12-15

The first release under this version line. It brings together all work from
the 0.0.x series.

### Breaking

- Built on gpui-kit 1.0 (gpui 0.3). Dependents must move to gpui-kit 1.0
  together with this release.

### Theming

- Lace OKLCH theming for gpui-kit. Shared tokens propagate as in Lace, and
  Lace's sidebar tab outline overrides are carried over.
- Themes:
  - 25 themes with per-theme radii;
  - the 37 Edge Treatments presets.
- A central font scale.
- A scoped accent colour, through `with_accent` and `FontScaled::accent`.
- An opt-in modern look applied at runtime, with refined elevation and
  stronger Neo outlines.

### Dock

- **Skin:** a geometric dock skin. Dock regions and the outer frame have gaps,
  which are painted as window-colour seams with no panel shadow.
- **Splitters:**
  - Lace splitters on dock edges, with bars that animate on hover and grow
    faster;
  - even split gaps in columns and nested splits;
  - a restacking splitter with 30 px hysteresis and an across guard.
- **Tabs:**
  - Lace dock chrome and edge tab outlines;
  - tab overflow;
  - rounded strip corners;
  - tabs that reach the top of the tab strip.
- **Sidebars:**
  - auto-hide sidebars that match Lace's sidebar focus, pane colours and tab
    styling;
  - sidebar and dock alignment;
  - thinner indicators.
- **Dragging:** dragged panes float whole, over Lace's drop overlay.

### Widgets (`lace-widgets`)

- **The crate:** LaceStyle controls and tree, table and list item views.
- **Style:** LaceStyle's flat controls with a gradient depth pass.
- **States:**
  - softer borders;
  - glow halos for hover, press, focus and active states;
  - a `depth_scale` parameter;
  - a radio disc with an 8 px dot.
- **Coverage:** Lace widgets for the remaining kit types, and a Kit style
  toggle.
- **Item views:**
  - delegate margins, alternating rows and overlay scrollbars;
  - more table delegates;
  - tables that scale with the font;
  - long cell text elides;
  - item views redraw after a resize.
- **Lazy tables:** an item model is fetched as the view draws it.
- **Controls:**
  - a collapsible group box;
  - a dynamic slider;
  - a typeable spin box, like QSpinBox;
  - larger tags, badges and avatars, with centred text;
  - a centred icon in icon-only push buttons.
- **Icons and menus:**
  - an icon provider;
  - a QMenu with fan-out submenus that open level with their item;
  - menus with a fixed width;
  - long menu labels elide;
  - a widget menu row.
- **Scrollbars:** thumbs centred in their tracks.

### Fixes along the way

- The slider cover's hit area.
- Progress bars embedded in item views are toned to match.
- The button-group repro builds again, with `usize` ids and gated on
  gpui-kit.

### Documentation

- README, quick reference and architecture notes for the Lace dock.
- GPUI ecosystem integration options.
- Demos:
  - a tabbed multi-dock lab;
  - a widget gallery;
  - a kit page;
  - the workbench.

[0.5.3]: https://github.com/opticsWolf/Lace-gpui/compare/v0.5.2...v0.5.3
[0.5.2]: https://github.com/opticsWolf/Lace-gpui/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/opticsWolf/Lace-gpui/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/opticsWolf/Lace-gpui/compare/v0.4.2...v0.5.0
[0.3.0]: https://github.com/opticsWolf/Lace-gpui/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/opticsWolf/Lace-gpui/compare/a5fdcc7...v0.2.1
[0.2.0]: https://github.com/opticsWolf/Lace-gpui/compare/369daf7...a5fdcc7
[0.1.0]: https://github.com/opticsWolf/Lace-gpui/commits/369daf7
