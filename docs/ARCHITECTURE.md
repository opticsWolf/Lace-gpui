# Architecture

lace-gpui ports PySide6 Lace in several layers:

1. a pure colour and theme engine with no GUI dependency;
2. a gpui-kit bridge that paints a running app and rebuilds Lace's dock look
   over gpui-kit's dock;
3. a custom LaceStyle widget layer (`lace-widgets`);
4. a pure visualization core (`lace-viz`) with GPUI adapters
   (`lace-viz-gpui`);
5. an opt-in native Markdown stack (`lace-markdown` pure,
   `lace-markdown-gpui` GPUI) on the Mordant backend, while `markdown-rs`
   remains the default;
6. the Theme Studio application (`theme-studio`) built on the public API.

This document explains how data flows between them and where each
responsibility lives. For the API, see [QUICKREF.md](QUICKREF.md); for what
each piece is for, see [README.md](../README.md).

## Workspace layout

```text
lace-gpui/
├─ src/                    root crate: engine + gpui-kit bridge
│  ├─ color.rs             zero-dependency OKLab/OKLCH colour core
│  ├─ engine.rs            ThemeSpec -> Tokens (chassis, depth, states)
│  ├─ contrast.rs          WCAG, separation, touch and explicit caps
│  ├─ themes.rs            37 curated presets in five menu groups
│  ├─ skin.rs              bridge onto gpui-kit Theme/ThemeColor
│  ├─ syntax.rs            Tokens -> SyntaxPalette -> GPUI HighlightTheme
│  ├─ markdown.rs          Markdown/headless re-exports (feature-gated)
│  ├─ base_style.rs        LaceStyle rules for stock gpui-kit widgets
│  ├─ modern.rs            optional modern look: colour, relief, shadows
│  ├─ button.rs            GlowButton hover/press halos
│  ├─ theme_json.rs        Lace and gpui-kit theme files in/out
│  ├─ overrides.rs         sparse role overrides on a resolved theme
│  ├─ geometry.rs          GeometryDockSkin and DockGeometryStyle
│  ├─ edge_tabs.rs         Lace tab strip, edge chrome, pill tabs
│  ├─ sidebar.rs           auto-hide rails, overlay and focus modes
│  ├─ edge_bands.rs        full-width top/bottom docks owned by Sidebars
│  ├─ floating.rs          drag preview, floating layer, drop overlay
│  ├─ restore.rs           removers and restart-safe group addresses
│  ├─ placeholder.rs       missing-panel stand-ins for saved layouts
│  ├─ icons.rs             named SVG icon-provider registry
│  └─ dock_icons.rs        embedded Lace dock icons
├─ lace-widgets/           custom LaceStyle gpui widgets + item views
├─ crates/lace-viz/        pure plotting, mesh, scene3d and px core
├─ crates/lace-viz-gpui/   SceneView, LinePlot, ChartView, presenters
├─ crates/lace-markdown/   pure Markdown theme bridge, export, harness, Mermaid
├─ crates/lace-markdown-gpui/  MarkdownView, ChatMarkdown, math, diagrams
├─ theme-studio/           lace-theme-studio desktop app
├─ tests/                  root engine/parity fixtures and golden images
├─ docs/                   this document, QUICKREF and design notes
├─ patches/                workspace-pinned patched gpui dependencies
│                          (incl. gpui-base's opt-in Mordant backend seam)
└─ examples/               workbench and focused demos
```

Only the root crate's `color`, `engine`, `contrast` and `themes` modules,
`lace-viz`, and the pure `lace-markdown` crate are usable without gpui-kit.
Everything that touches GPUI sits behind the root `gpui-kit` feature and is
pulled in by `gpui-fast` or `gpui-pre`.

## Theme pipeline

```text
themes.rs      ThemeSpec (seeds, chassis, geometry, derivation knobs)
    │
    ▼  engine::build
engine.rs ───▶ Tokens  (_DEPTH steps, state derivation, keep_tint)
    │
    ▼  contrast::enforce
contrast.rs ─▶ enforced Tokens (WCAG, separation, touch, explicit cap)
color.rs       (OKLab/OKLCH, gamut mapping, contrast, mixing, hex)
    │
    ▼  feature gpui-kit
skin.rs ──────▶ apply_recipe(spec, style, overrides)
    ├─ resolve: optional modern look, then role overrides
    ├─ publish: gpui-kit Theme/ThemeColor + radii + scrollbar mode
    ├─ optional BaseStyle::apply or modern raised fills
    ├─ install TabEdgeStyle, SidebarStyle, DropOverlayStyle
    └─ Theme::sync_base, scrollbar shape, refresh_windows
    │
    ▼  every frame
geometry.rs · edge_tabs.rs · sidebar.rs · edge_bands.rs · floating.rs
```

### Colour engine (`color`, `engine`, `contrast`, `themes`)

**`ThemeSpec`** is a `const` struct holding three kinds of input:

- the seed colours (`base`, `accent`, `text`, optional `surface`, `border`,
  status colours, focus/sidebar/tab colours, title/tooltip colours);
- the chassis: depth tables, hover direction, outline strength, selection
  mode, scrollbar style, tab title rules and dimming;
- the geometry and tab knobs: control/button/frame/corner/tab radii, border
  and focus widths, title height/rule, tab outline, indicator position and
  width, sidebar tab treatment.

The chassis bases are `ThemeSpec::DEFAULT`, `BASIC_CLASSIC`,
`EDITOR_CLASSIC` and `BASIC_NEO`. Curated themes are struct updates over one
of them, so a theme only states where it differs from its family.

**`engine::build`** derives the colour tokens and geometry passthrough into
**`Tokens`**, then **`contrast::enforce`** applies Lace 0.9.7's fixed-order
rulebook: touch targets, then surface separation, then text contrast. Explicit
seed colours may only move within `EXPLICIT_MAX_DE`. The output is plain
`[u8; 4]` RGBA, so the whole engine is testable without a display.
`tests/engine.rs`, `tests/classic_parity.rs` and `src/color.rs` pin it against
the reference values.

### Bridge (`skin`)

`skin` is the only place where the engine meets gpui-kit. Every `apply*`
entry point resolves a spec, builds tokens and publishes them:

1. **Resolve the recipe.** If the app's modern-look toggle is on,
   `modern::theme_spec` adjusts the spec and a fresh token build is used;
   `overrides::resolve` then writes sparse role overrides on top. Overrides
   therefore win over the modern look, and both are held to the contrast
   rules.
2. **Write the gpui-kit `Theme`.**
   - `apply_to_theme_color` maps about 125 `ThemeColor` fields.
   - `apply_tokens` also sets `Theme::radius`, `radius_lg`, `scrollbar_mode`
     and light/dark mode.
   - With `WidgetStyle::LaceBase`, `BaseStyle::from_spec(..).apply(..)`
     derives LaceStyle's flat outlines, state steps, focus ring, scrollbar
     and slider mixes from the same tokens and writes what gpui-kit can
     express.
   - With `WidgetStyle::Theme` and modern look on, button and primary faces
     get gradient relief from `modern::raised_fill`.
3. **Install the dock globals:** `TabEdgeStyle`, `SidebarStyle` and
   `DropOverlayStyle`. gpui-kit's `Theme` has no fields for Lace's dock
   chrome (tab outlines, accent stripe, pane body, sidebar rings and hover
   gradient, drop overlay), so these travel as typed `Global`s.
4. **Synchronise and repaint.** `Theme::sync_base` rebuilds gpui-base's
   projection, `lace_scrollbar_shape` gives stock scrollbars Lace's 14 px lane
   and slim pill thumb, and `refresh_windows` repaints.

The dock components read the globals with `::current(cx)` every frame, so a
theme switch needs no rewiring.

`skin` also owns the app-level `Appearance` global: the last applied recipe
and the `modern_look`, `pill_tabs` and `pill_radius` settings.
`set_modern_look`, `set_pill_tabs` and `set_pill_radius` repaint through the
stored recipe when one exists, so toggling appearance settings never
requires the caller to re-hand the theme. `ShadowScale` mirrors the active
`LaceStyle`'s `shadow_strength` and `shadow_blur` so dock and sidebar
elevation shadows follow the same controls as widgets.

### Theme files and role overrides

`theme_json` parses two input shapes into `ThemeSpec`s:

- **Lace's own form** — a theme name and/or seeds plus spec knobs; this is
  also what `theme_json::spec_json` writes. Every field is written, so an
  export/import round trip returns the same spec.
- **gpui-kit's form** — a `ThemeConfig` or `ThemeSet`
  (`{"themes":[…]}`), mapped back onto Lace's seeds and tokens where they
  correspond; colours with no single seed (gradients) fall back to Lace's
  derivation.

Errors are values (`ThemeJsonError`), never panics. The parser lives in this
feature-gated module so the core engine stays dependency-free.

`overrides` accepts a sparse map of gpui-kit role names on top of a theme.
`ThemeOverrides::parse` / `from_map` read JSON; `resolve` writes each override
through the rulebook's `Ref` table so shared colour lists stay in step, checks
it against the resolved palette and corrects it only within
`EXPLICIT_MAX_DE`. Roles Lace composes from other tokens are listed with their
reason in `overrides::UNSUPPORTED`; unknown names are reported as problems.
`skin::apply_overrides*` and `skin::apply_theme_json` publish the result and
return a `Published { spec, tokens, report }`.

`modern.rs` holds the modern-look colour adjustments (`vibrant`, `stronger`),
raised-fill gradients, focus glow and the elevation shadow tables used by
`skin::elevation_shadows`, `skin::set_shadow_scale` and `lace-widgets`.

## Markdown stack (Mordant integration)

The native Markdown surface is opt-in. `markdown-rs` remains GPUI's default
(`MarkdownBackend::Native`); selecting `mordant` adds a second parser backend
inside the patched `gpui-base` `TextView` without replacing GPUI's selection,
copy, hit-testing, layout or streaming machinery.

### Data flow

```text
source (UTF-8 SharedString)
  │
  ▼  gpui-base TextView / TextViewState backend dispatch
     MarkdownBackend::Native  (markdown-rs, default, unchanged)
     MarkdownBackend::Mordant (opt-in; requires gpui-base feature `mordant`)
  │
  ▼  Mordant 0.13 parser built from MordantOptions
     core CommonMark + GFM tables/tasks/strikethrough + footnotes
     + closed YAML frontmatter + inline/block math
     (never registers the diagram parser extension in the live path)
  │
  ▼  ParsedDocument / BlockNode / InlineNode with UTF-8 source spans
     opaque extension nodes: `frontmatter`, `math.inline`, `math.block`
     (`html.block` / `html.inline` only when raw_html is explicitly enabled;
      their fallback is always literal source, never executed markup)
  │
  ▼  gpui-base DocumentExtensionRegistry (backend-neutral, keyed by kind)
     renderer receives DocumentExtensionContext: typed data, source,
     exact source range/snippet, text/Markdown fallback, accessible name
  │
  ▼  lace-markdown-gpui renderers
     MarkdownView · ChatMarkdown/ChatSegment · shared code chrome/actions
     native frontmatter card · MathML -> GPUI layout · Mermaid diagram cards
  │
  ▼  TextView owns selection, copy, hit-testing, source mapping and
     streaming append; MarkdownView only configures state/style/extensions/media
```

- **Entry points.** `TextView::markdown` and `TextViewState::markdown` stay on
  `markdown-rs`. `TextView::markdown_with_backend`,
  `TextView::markdown_mordant`, `TextViewState::markdown_with_backend` and
  `TextViewState::markdown_mordant` select Mordant; the backend is fixed for a
  state's lifetime. `MarkdownView` builds a state with explicit backend and
  `MordantOptions`, keyed by view id + backend + every parser option, so a
  parser-setting change reinitializes state while source updates with the same
  configuration retain it.
- **Conversion.** `patches/gpui-base/src/text/format/mordant.rs` maps the
  arena AST to GPUI's model (headings, paragraphs, lists/tasks, tables,
  quotes, code blocks, links/images, emphasis/strong/strikethrough, footnotes,
  the thematic break, inline code) with full-document UTF-8 byte spans
  including delimiters where source copy and block replacement need them.
  `CodeBlock` carries source range, language/meta and `fence_closed()`
  (`Some(true)` closed, `Some(false)` open/streaming, `None` indented or
  constructed). A block renderer hook
  (`TextView::code_block_renderer` + `CodeBlockRenderContext`) can return the
  built-in block (`into_default()`) or replace only matching blocks; Mermaid
  uses this hook. Parsing/conversion runs inside `catch_unwind` and falls back
  to a plain-text document on panic or error.
- **Streaming append.** GPUI's last-block fast path stays the common case.
  Append decisions are centralized in `document::tail_requires_whole_parse`:
  footnotes, link reference definitions, open frontmatter or a backend's
  `whole_parse` flag force a whole-document parse. Frontmatter detection and
  registration run only at absolute document offset zero, a suffix parse that
  sees closed frontmatter is re-parsed whole instead of spliced, and the tail
  heuristic applies only to Mordant Markdown (HTML appends stay on the HTML
  parser; native Markdown keeps its footnote-driven whole-parse path).
  Mordant appends with no reusable last-block span, raw-HTML boundary changes
  (partial tags or a tail opening raw HTML) and list-boundary merges parse the
  whole document so leading indentation and block kinds are preserved.
  Frontmatter scanning accepts LF/CRLF lines only; bare-CR input stays ordinary
  text matching the parser.
- **Opaque extensions.** `DocumentExtensionRegistry` stores block and inline
  renderers keyed by stable kind names (`FRONTMATTER_EXTENSION_KIND`,
  `MATH_BLOCK_EXTENSION_KIND`, `MATH_INLINE_EXTENSION_KIND`,
  `HTML_BLOCK_EXTENSION_KIND`, `HTML_INLINE_EXTENSION_KIND`). Without a
  renderer a node draws its plain/Markdown fallback and remains
  selectable/copyable; renderers never receive `mdast` types. The existing
  `markdown-rs` `MarkdownExtensions` API is untouched.
- **Chat surface.** `ChatMarkdown` keeps one `TextViewState` per Markdown
  segment and streams with `TextViewState::push_str` / `set_text`. Native
  segments (`NativeSegment`: thinking, tool call, diff, attachment, status chip
  or custom renderer) are ordinary GPUI elements with their own accessibility
  group/label; they are never encoded as Markdown or passed to the parser.

### Theme and syntax flow

```text
Lace Tokens (37 curated themes, OKLCH + contrast enforcement)
  │  src/syntax.rs::palette_for_tokens
  ▼
SyntaxPalette (editor + status colours, 41 GPUI semantic syntax roles)
  │  editor/code background = Tokens::color_mid (same surface as code chrome);
  │  foreground, line number and every syntax role contrast-checked against it
  ├──────────────────────────────┐
  ▼  lace-markdown::theme::zed    ▼  lace-markdown::theme::syntect
Zed/GPUI HighlightTheme JSON    Syntect Theme
  │  deserialized into            │  Mordant HTML export highlighting
  │  gpui-kit HighlightTheme      │  and Mermaid theme derivation
  ▼                               ▼
skin::publish installs it       Mordant highlighter / mermaid-rs-renderer
before Theme::sync_base
  │
  ▼
GPUI code blocks/editor use the installed Theme.highlight_theme
(Tree-sitter preferred; Syntect fallback when Tree-sitter is not built)
```

- `skin::publish` derives a fresh `SyntaxPalette` from the resolved tokens
  (modern look and role overrides included) and installs the bridged
  `HighlightTheme` before `Theme::sync_base`, so TextView defaults and code
  styling switch atomically with the theme.
- The semantic role ↔ TextMate scope table lives in
  `lace_markdown::theme::mapping` (`MAPPINGS`, ordered probe stacks). The
  inverse import path (`theme::import`, plus `theme::zed` for GPUI/Zed JSON)
  probes Syntect/`.tmTheme`/VSCode JSONC themes into a `SyntaxPalette` and
  returns a `ConversionReport` (dropped token backgrounds, weight collapses,
  inferred roles, defaulted GPUI-only roles and warnings). GPUI/Zed
  `HighlightTheme` JSON round-trips through `theme::zed`.
- Imported palettes are explicit overrides held in memory for now; there is
  no persistent syntax-override field in `ThemeSpec`/`ThemeOverrides` yet.
- On the live GPUI path highlighting comes from gpui-component's installed
  highlighter and `Theme.highlight_theme`; Mordant's HTML highlighter is never
  called there. `mordant-tree-sitter` selects the explicit desktop language
  set (`rust`, `json`, `toml`, `yaml`, `markdown`, `markdown_inline`, `bash`,
  `python`, `javascript`, `typescript`, `tsx`, `diff`, `html`, `css`);
  `mordant-syntect` provides the fallback. When both are enabled
  gpui-component chooses Tree-sitter and Syntect highlighting is not used.
  Unknown languages and builds with neither feature render plain code with the
  normal code chrome.

### Crates, features and headless isolation

- **`lace-markdown`** (pure, no GPUI or `gpui-kit` dependency) owns the
  reusable pieces: `config` (`MarkdownFeatures`, `scan_frontmatter`),
  `policy::MediaPolicy` and single-pass `decode`, `theme` (`palette`,
  `mapping`, `zed`, `report`, feature `syntect` `syntect` conversion,
  `import`), feature `mermaid` (pure Mermaid SVG, implies `syntect`), feature
  `html-export` (Mordant HTML renderer with Lace-owned bounded KaTeX math,
  shared destination decoding and a `MAX_REGISTERED_EXPORT_THEMES = 32` theme
  cap), features `outline`/`lint`/`chunker` and the `harness` union (chunk
  ranges are AST/line-aware and `chunker` does not pull `mordant/chunker`).
  `vscode-jsonc` adds VSCode JSONC theme import. It never depends on GPUI.
- **`lace-markdown-gpui`** is the GPUI surface: `MarkdownView` (including
  policy-filtered link/image overrides and structured `image_resource`),
  `ChatMarkdown` + `ChatMessage`/`ChatSegment`/`NativeSegment`, `code` (shared
  `TextViewStyle` helpers, copy actions, code-block actions), `extension`
  (frontmatter/math renderers with bounded keyed math scheduling), `math`
  (MathML → native GPUI, shared `KatexContext` and validated layout-model LRU),
  `theme` (`MarkdownPalette` projection) and feature `mordant-diagram`
  (`diagram`: bounded queue/cache, shared per-key outcome+image payloads and
  SVG/error caps). It depends on the patched `gpui-base` with its `mordant`
  feature and on Mordant only for `std` + `math` (plus `roxmltree`), leaving
  diagram/export engines out of the minimal parser build.
- **Root features** (`lace-gpui`):

| Feature | Requires GPUI? | Enables |
|---|---|---|
| `mordant` | yes — `gpui-kit` + `gpui-fast`/`gpui-pre` | `gpui-base/mordant`, `lace-markdown`, `lace-markdown-gpui`, `src/syntax.rs`, GPUI re-exports in `lace_gpui::markdown` |
| `mordant-syntect` | yes | `mordant` + `gpui-kit/syntect` + `lace-markdown/syntect` |
| `mordant-tree-sitter` | yes | `mordant` + `gpui-kit/tree-sitter` + the explicit core grammar features (no all-grammars feature) |
| `mordant-diagram` | yes | `mordant` + `lace-markdown/mermaid` + GPUI diagram cards |
| `mordant-export` | no | `lace-markdown/html-export` only (no `gpui-kit`, `mordant`, `lace-markdown-gpui` or backend) |
| `mordant-harness` | no | `lace-markdown/harness` only (no `gpui-kit`, `mordant`, `lace-markdown-gpui` or backend) |

`lace_gpui::markdown` exists whenever any of `mordant`, `mordant-export` or
`mordant-harness` is enabled. The GPUI re-exports are gated on `mordant`; the
headless features re-export the pure export/harness helpers and
`MarkdownFeatures` only, so they build without a GPUI backend. `SyntaxPalette`
and `MediaPolicy` are owned by `lace-markdown`; when `mordant` is also enabled
the GPUI surface re-exports `MediaPolicy`.

### Upstream Mordant 0.13 boundaries

Lace uses published `mordant 0.13.0` with `default-features = false` and
enables only the engines each crate needs:

- HTML export registers the palette-derived Syntect `Theme` directly through
  `mordant::highlighter::register_syntect_theme` under a deterministic
  content-derived name, and caches successful normalized registrations
  process-wide; it skips registration when highlighting is off or the AST has
  no code blocks. Lace caps distinct palettes registered through this path at
  `MAX_REGISTERED_EXPORT_THEMES` (32) and fails deterministically with
  `ExportErrorKind::ThemeRegistration` beyond the cap (same-palette cache hits
  still succeed). Published Mordant 0.13 still has no theme-removal API, so
  palettes already registered stay in its process-global registry for the
  process lifetime (a documented limitation; content names avoid collisions).
- Pure Mermaid calls `mordant::diagram::render_mermaid_svg(source,
  Some(&palette_to_syntect(palette)))` directly; `lace-markdown` no longer
  depends on `mermaid-rs-renderer` directly. Lace's public API exposes only
  `SyntaxPalette`, `MermaidRenderOptions` and `MermaidError`, and never leaks
  renderer theme types.
- Export uses `mordant::diagram::render_mermaid_svg` for SVG generation but
  keeps its own server-mode HTML wrapper (`<div class="mermaid">` with the
  standalone SVG and escaped `<pre>` fallback) because published Mordant 0.13's
  diagram HTML renderer still emits a stray closing `</div>` on node exit.
- Math rendering (GPUI and export) uses Lace's own bounded `katex-rs` renderers
  instead of Mordant 0.13's math HTML renderer extensions, whose process-global
  memoization maps are unbounded.
- The diagram parser extension is only registered for headless export when
  diagrams are enabled; the live GPUI parser never registers it, so Mermaid
  fences remain `CodeBlock`s. The `mordant` engine set stays minimal
  (`std`, `html-entities`, `meta`, `footnotes`, `math` in `gpui-base`).

### Security and robustness

- **Untrusted Markdown by default.** `MordantOptions::default()` sets
  `raw_html: false`; raw HTML renders as literal text and is never executed or
  interpreted by GPUI. Enabling `raw_html` only exposes opaque
  `html.block`/`html.inline` nodes whose default fallback is still literal
  source. `RawHtmlPolicy::Escape` is the HTML export default;
  `RawHtmlPolicy::AllowUnsafe` is an explicit trusted-document opt-in for HTML
  output. Raw HTML policy and URL policy are independent axes: only
  `MediaPolicy::trusted()` relaxes link/image filtering.
- **Shared `MediaPolicy`.** The pure policy defaults to links with `http`,
  `https`, `mailto` and internal `#fragment`, and images with `http`/`https`.
  It rejects `javascript:`, `data:`, `file:`, other schemes, control or
  whitespace characters and relative URLs unless callers opt in through
  builders. GPUI blocked links render as plain text and blocked images use a
  no-load custom source; `MarkdownView::link` / `image_source` reject blocked
  inputs before invoking caller callbacks and validate returned structured
  resource URIs/locations, while opaque custom/preloaded image payloads remain
  callback-owned; `image_resource` provides a structured image rewrite API.
  Export decodes destinations in a single non-recursive pass shared with GPUI
  visible text (escaped entities stay literal), emits only visible link/alt
  text when blocked, and exempts generated footnote anchors/backlinks from
  fragment filtering. `link_unfiltered` / `image_source_unfiltered` are
  explicit full overrides, and `trusted_document(true)` selects trusted mode.
- **Defensive failures.** Mordant parse/conversion runs under `catch_unwind`
  and falls back to a plain-text document. HTML export catches third-party
  panics as `ExportError`; math conversion/validation failures and malformed
  Mermaid render as literal TeX / source plus a subtle marker, never a crash.
  MathML is parsed with `roxmltree`, rejects `<merror>`/unsupported elements
  and is laid out as native GPUI elements; there is no HTML/CSS/JS injection,
  webview, browser, Node.js or remote rendering service.
- **Resource bounds.** Export, outline, lint and chunker reject excessive
  block nesting depth before calling Mordant (`MAX_BLOCK_NESTING_DEPTH`);
  headless chunk ranges are AST/line-aware and preserve required indentation so
  they reparse to their reported blocks, and outline builds one `LineIndex` per
  request. Export math uses Lace's bounded KaTeX renderer (shared context,
  64-entry FIFO cache, 16 KiB source / 256 KiB output caps; caught errors become
  escaped `katex-error` spans). Distinct export palette registrations are
  capped at `MAX_REGISTERED_EXPORT_THEMES` (32) with a deterministic
  `ThemeRegistration` error while same-palette cache hits still succeed.
  Mermaid accepts a bounded source size (`MAX_MERMAID_SOURCE_BYTES` /
  `MermaidRenderOptions`). GPUI diagram cards use a bounded pending queue (64,
  per-entity coalescing, at most 2 worker tasks, dead/superseded requests
  dropped before rendering), a bounded LRU keyed by source hash, full palette
  hash and renderer schema version storing one shared `Arc` outcome+image
  payload per key, and per-result SVG (`MAX_DIAGRAM_SVG_BYTES`, 2 MiB) /
  error-message (`MAX_DIAGRAM_ERROR_BYTES`, 1 KiB) caps; live cards hold their
  current shared payload until replaced or dropped. Math conversion runs on
  GPUI background tasks via a shared `KatexContext` and uncached `katex-rs`
  rendering, a bounded keyed scheduler (`MAX_PENDING_MATH_CONVERSIONS` = 64,
  `MAX_CONCURRENT_MATH_CONVERSIONS` = 2, identical requests coalesced,
  dead/superseded waiters dropped before conversion), 16 KiB TeX / 256 KiB
  MathML caps and a validated single-parse layout-model LRU (128 entries /
  4 MiB); live nodes retain their model outside the LRU while displayed.
  Rendering never runs synchronously in parse/render and failures fall back to
  literal TeX.

### Known limitations and deferred work

- **Default backend.** Mordant is opt-in; `markdown-rs` (`MarkdownBackend::Native`)
  remains the default. The CommonMark/GFM corpus, exhaustive public-state
  split probe (0 mismatches across 15,470 char-boundary splits) and 50 KB
  append-reparse benchmark pass (Mordant 0.643x native, −35.7%), but
  feature-matrix CI and an explicit promotion decision remain open.
- **Mermaid raster fallback.** Only direct GPUI SVG images
  (`ImageFormat::Svg`) are implemented. `mordant-diagram-raster`
  (resvg/tiny-skia fallback) is reserved and not implemented.
- **Imported syntax palettes.** Zed/GPUI, VSCode JSONC and `.tmTheme` imports
  are in-memory/session-only; persistent syntax override storage in
  `ThemeSpec`/`ThemeOverrides` is deferred.
- **Deferred Markdown extensions.** Definition lists, fenced divs,
  alerts/callouts, sub/superscript, emoji shortcodes, link attributes and
  extra Tree-sitter languages (no all-grammars feature) are not compiled or
  enabled; their `MordantOptions` fields are reserved and have no effect yet.
- **Frontmatter card.** Compact chat cards show the first three entries plus a
  hidden count, with literal YAML/source fallback when entries cannot be parsed.
  Keyboard-accessible Show all and Fields/Source controls (pointer + Enter/Space)
  and `Role::Group`/`Role::Button` labels expose the full metadata and source;
  keyed state is scoped per card identity.
- **Published-theme registry lifetime.** Export palette registration is capped
  at `MAX_REGISTERED_EXPORT_THEMES` (32) with a deterministic
  `ThemeRegistration` error past the cap, but palettes already registered
  remain in Mordant 0.13's process-global theme registry because published
  Mordant has no removal API. Export also keeps its own Mermaid HTML wrapper
  because Mordant 0.13 still emits a stray closing `</div>`; SVG rendering
  itself delegates to `mordant::diagram::render_mermaid_svg`.
- **Demo and CI gaps.** There is no dedicated viewer/chat example or Theme
  Studio Markdown pane, and no CI workflow is committed yet (feature-matrix
  checks are run manually). The repository now includes the CommonMark 0.31.2
  (652) + GFM 0.29 extension (24) corpus tests, streaming split coverage, an
  ignored exhaustive public-state split probe and an ignored 50 KB
  append-reparse benchmark; isolated highlighter-choice/token snapshots and
  broader math UI fixtures remain future hardening.

## The Lace dock

gpui-kit's dock owns the layout tree: splits, tab groups, docks, drag/drop
and drop decisions. It exposes renderer seams (`DockAreaRenderer`,
`TabGroupRenderer`, `ResizeHandleRenderer`). Everything Lace-specific is
built behind those seams and from public dock API.

```text
Sidebars (view; the window's root content)
 ├─ rails (left / right / bottom): sidebar tabs, drag sources
 ├─ overlay: the open or peeked pinned pane (track_focus, Escape)
 ├─ top / bottom EdgeBand DockAreas (full-width, centre-only)
 │    └─ each has the same GeometryDockSkin and a resizable seam
 └─ DockArea (gpui-kit) ── renderer = GeometryDockSkin
      ├─ area frame / centre frame   gaps between dock regions, gap_outer
      ├─ split handles                SplitterStyle bars
      └─ GeometryTabGroup per group   (TabGroupRenderer)
           ├─ frame                    rounded card, outline, effect, panel bg
           ├─ render_tab_bar ─▶ EdgeTabBar: Lace tabs, pills, overflow, close/pin
           │                              └─ tab drag ─▶ FloatingPane preview
           ├─ content_frame            padding that keeps content on the card
           └─ render_drop_indicator ─▶ floating::drop_overlay
```

### `geometry` — `GeometryDockSkin`

`GeometryDockSkin` implements `DockAreaRenderer`. It holds a
`DockGeometryStyle` in a cell plus per-panel `PanelEffect` overrides. Anything
it does not restyle is delegated to gpui-kit's stock `DockSkin`: the stock
tab strip for themes without outlines or a stripe, dock chrome, edge resize
handles and placeholders.

`DockGeometryStyle` has three parts: `GapStyle`, `PanelGeometryStyle` (radius,
outline, shadow, glow) and `SplitterStyle` (thickness, length, cap, colours,
grow duration). `DockGeometryStyle::default()` reproduces the stock look
exactly; an untouched splitter delegates to stock's animated hairline.

Gaps are drawn at two levels:

- **Dock regions** — the area frame and centre frame are flex containers, so
  their `gap` separates left/centre/right/bottom regions and `gap_outer` pads
  the outside, without touching panel geometry.
- **Split seams** — `GroupSides::for_child` / `GroupSides::nested` work out
  which sides of a group face a seam; horizontal seams are real margins and a
  vertical seam insets the card inside its slot.

`GeometryTabGroup::frame` fills the card with `TabEdgeStyle::panel_bg` (Lace's
`PANEL.bg_normal`). Shadows and glows are `BoxShadow`s on that frame. Under
the modern look, elevation shadows are scaled by the app's shadow settings.

### `edge_tabs` — `EdgeTabBar` and `TabEdgeStyle`

When `TabEdgeStyle::draws_tabs()` is true (the theme has tab outlines or an
indicator, or the app turns on pill mode), the skin renders `EdgeTabBar`
instead of gpui-kit's stock tab strip. It rebuilds the strip from public dock
API and keeps the stock interactions:

- select, close and reorder, drag out and merge/swap;
- zoom and the panel toolbar, dock collapse controls;
- overflow arrows (`TabOverflow`) when tabs do not fit;
- the close box and a pin button that reaches `Sidebars` through the
  `PinTarget` trait.

It draws Lace's measured paddings, top-corner radius and outline, the accent
stripe (`TabIndicator::{Top, Bottom}`), the title rule, unfocused dimming,
`below_title` frames and `outline_unfocused`. In pill mode (`pill` true),
tabs are drawn as separate rounded pills with the optional `pill_radius`
override, gap and active-pill fill; modern look adds soft shadows to active
and hovered pills. `Sidebars` uses the same pill settings for rail buttons.

### `sidebar` and `edge_bands`

gpui-kit's dock has no auto-hide sidebars, so `Sidebars` wraps the `DockArea`
in its own view and is rendered in its place.

- **Pin and unpin.** Pinning removes a panel from the dock but keeps its view
  alive; unpinning adds it back into the group it came from when that group
  still exists, or the nearest group when the layout changed. The host names
  each pinnable panel once with `pinnable` and a stable save `key`.
- **Rails.** Left, right and bottom rails hold vertical tabs with labels
  drawn as canvas/SVG text (gpui has no vertical text layout), tinted like
  icons and painted with the theme's rings, indicator and hover gradient.
- **Overlay.** `open(panel, peek)` slides a panel out. A peek hides when the
  pointer leaves; an open panel stays until Escape, a click outside or a
  click on the tab again. The overlay calls `track_focus` on the panel's own
  focus handle.
- **Focus modes** (`SidebarFocus`): `TakeAndRestore`, `TakeOnly` and
  `NoTransfer`. `TakeAndRestore` returns focus to the previous handle on
  close only if focus is still on or inside the closed pane.
- **Drag to dock.** Dragging a rail tab shows a `FloatingPane` preview;
  `dock_at` drops the panel into the target group or splits it off a side.
- **Persistence and adoption.** `save` / `restore` record pinned entries by
  host key and `SidebarOrigin` (placement, band, path, tab), not by
  run-scoped `PanelId`. `adopt` offers panels rebuilt by `DockArea::load` for
  pinning again through `restore::track` records. Unknown saved entries are
  kept in `missing()` and can be resolved later with `replace_missing` or
  released with `forget_missing`.

The same wrapper owns the full-width **edge bands** (`edge_bands.rs`):
centre-only docks at the top and bottom of the window. Bands are created on
demand from drop targets or `load_bands`, use the same `GeometryDockSkin`
(with outer-edge padding adjusted), have independent save/restore
(`DockBandsState` with optional heights) and resize through a splitter seam
that keeps a minimum centre height.

### `floating`, `restore` and `placeholder`

- **`FloatingPane`** is the in-flight drag preview: the whole pane rendered
  at `FLOAT_OPACITY` (0.88) with a one-tab strip. gpui cannot snapshot an
  element, so the panel renders twice; the group's last painted bounds give
  the preview the docked size.
- **`FloatingLayer`** holds panes genuinely outside the dock (not a second
  copy). `floatable(panel, key)` offers a panel; `float` removes it from its
  source dock/band and stores its `home: DockSpot`; `dock` puts it back in
  that spot or the nearest group. `save` / `restore` keep missing entries,
  and `adopt` re-offers panels rebuilt by a load.
- **`drop_overlay`** paints Lace's translucent drop region and five-target
  cross with the hovered target lit, coloured by `DropOverlayStyle`.
- **`restore::track`** records a typed remover keyed by `PanelId` so a panel
  rebuilt by a `PanelRegistry` can still be pinned or floated later without
  the caller knowing its concrete type. **`DockSpot`** describes where a
  panel sat as placement, optional band, split child indices and tab index,
  so it survives a restart; `resolve_group` clamps to the nearest group when
  the layout has changed.
- **`placeholder`** keeps a saved panel alive when the host cannot
  construct it. `GeometryDockSkin` answers gpui-kit's placeholder hook with
  `MissingPanel`, which stores the original `PanelState` and returns it
  unchanged from `dump`; `missing_panel_view` draws the equivalent body in a
  sidebar slide-out or floating card.

### Icons

`dock_icons` embeds Lace's tabler icons (`DockIcon`, SVG bytes, `tab_label`).
`icons` is a small app-wide provider: `IconSet`s are registered by name and
looked up by bare stem (first registered set wins, with the built-in
`lace-dock` set always last) or by `"set/stem"`. `IconSet::from_static` and
`from_dir` build sets; `icons::lookup` returns SVG bytes and
`icons::element` paints an SVG as a tinted mask.

## Widget layers

There are two ways to put Lace's widget look over a Lace palette, and they
can coexist.

### `BaseStyle` — restyling gpui-kit's stock widgets

`base_style.rs` maps LaceStyle's widget-level rules onto gpui-kit's existing
theme slots through `skin::apply_base` or `WidgetStyle::LaceBase`:

- flat faces, hover `+0.04` and pressed `+0.08` lightness steps toward
  contrast, status buttons included;
- opaque frame borders and field/indicator outlines derived from the spec's
  contrast and outline strength;
- accent progress and slider fills, neutral slider handle, scrollbar colours
  and geometry;
- a shallow top-lit/bottom-shaded depth pass, scaled by
  `BaseStyle::depth_scale` (0 = flat LaceStyle, 1 = spec look, above 1
  deeper). Only gradient stops move; solid token colours stay untouched.

`button::GlowButton` adds theme-driven hover and press halos to a stock
`Button` in one call (`glow`) or a hover-only halo with no wrapper
(`glow_hover`). `docs/lace-style-widgets.md` lists what gpui-kit's theme
surface cannot separate.

### `lace-widgets` — custom LaceStyle widgets

`lace-widgets` re-implements LaceStyle's widget layer rather than restyling
gpui-kit's widgets:

- **`style`** — pure palette/token/rules code. `LaceStyle::new(spec, tokens)`
  and `LaceStyle::preset(name)` build the active and disabled palettes, status
  colours, radii, scrollbar mode/geometry, outline strengths, font sizes,
  shadow scales and `modern_look` / `pill_tabs` / `pill_radius` fields.
  `install` updates the style global, mirrors shadow scales to `skin`,
  keeps the `ModernStyle` variant for `ActiveStyle::lace()` and syncs the
  stock gpui-kit scrollbar.
- **Font scaling** — `set_font_scale` changes one central scale clamped to
  `FONT_SCALE_RANGE` (0.75..=2.0), scaling the installed `LaceStyle` font
  sizes/control height and gpui-kit's rem together. `with_font_scale` and
  `with_accent` install scoped styles for a subtree without adding layout
  nodes.
- **`glyph`** — vector glyphs stroked through canvas paths (chevrons, ticks,
  crosses, arrows, arcs, grips) with round joins and Lace's glyph pen.
- **`controls`** — buttons, check/radio, switches, segmented controls,
  ratings, line edits, combo boxes, spin boxes, text edits, sliders,
  dynamic sliders, dials, progress bars/rings, menus, tabs, group boxes,
  tool boxes, splitters, scroll areas, alerts, tags, badges, avatars, links,
  breadcrumbs, pagination and steppers. Each is a `RenderOnce` component with
  a stable id and internally tracked hover/press/focus state (`Interaction`
  can force a state for galleries).
- **`views`** — `ItemModel` and `ItemView` for list, tree and table modes,
  with delegates (`Text`, `ReadOnly`, `number`, `choice`, `Check`, `Switch`,
  `toggle`, `Radio`, `slider`, `dynamic_slider`, `Progress`, `button`,
  `custom`), sorting, selection, pinned columns, inline editors and lazy
  paged tables (`ModelEvent::FetchRows` + `fill_rows`).
- **`agent`** — generic agent / workbench widgets with no agent or contract
  dependency, driven by host callbacks and events over plain models:
  `TranscriptView` (append-only virtualised transcript with byte-exact
  streaming deltas, stable ids, tool-call folding with a 4 KiB preview and
  deferred 256 KiB chunk fetches that render only visible lines; message
  bodies render on `ChatMarkdown` with the opt-in `markdown` feature and as
  plain text with CommonMark-style fenced blocks via `split_fences` without
  it), `PromptComposer` (multi-line input with submit modes, history,
  attachment chips, Stop/Escape, submission restore and
  `allow_submit_while_running`) and `DecisionCard` (pending approvals with a
  scrollable diff/dry-run preview, Allow/Deny/Always callbacks and
  `Y`/`N`/`A` shortcuts on the focused card).
- **`dynamic_button` / `edge`** — older gpui-kit-skin helpers kept for the
  gallery and tinted fills.

The workbench and Theme Studio use `lace-widgets` for their panes; the
`gallery` and `widgets` examples demonstrate `BaseStyle` and toggle it live.

## Visualization stack

The dependency direction is `lace-viz` ← `lace-viz-gpui` ← application. The
root crate's `viz` feature exposes both crates for the workbench examples;
the core crate has no GPUI dependency.

### `lace-viz` — pure core

- **`d3`** — scales (linear/log/time/ordinal/band), ticks, marching-squares
  contours, LTTB and min-max decimation, hexbin, Delaunay/Voronoi, hierarchy
  layouts, force layout, chord/Sankey helpers, quadtree and array helpers.
- **`mesh`** — validated `DataSet` grids/cells, `Field`s, `CompositeDataSet`,
  time series, chunked surface extraction and allocation/limit contracts.
- **`scene3d`** — `Scene`/`Actor`, `Camera`, transfer functions and LUT
  preparation, clipping planes/boxes, chunk preparation (`GpuChunk`),
  CPU `raster::render`, `VolumeRenderer`/`raycast_volume` volume marching,
  `Player`/animation, `legend`/colorbar drawing, `retained` preparation
  statistics and `movie` frame validation/export. Feature `wgpu` adds
  `scene3d::gpu` (`GpuRenderer`, `GpuScene`, `GpuTarget`, GPU upload limits)
  for offscreen wgpu 31 rendering and shared GPU preparation.
- **`px`** — chart builders and resolved models/layouts, validation, scales,
  frame/legend/colorbar layout, colour scales (`ColorScale`/`ColorRange`),
  annotations, shared `ChartInteraction` and `DualAxisInteraction`. The
  builders cover line, dual y-axis, scatter, bar, area, histogram, heatmap,
  box plot, pie/donut, contour, isoline, treemap, violin, ridgeline,
  polar/radar, hexbin, density contour, sunburst, icicle, circle pack,
  tree/dendrogram, Voronoi, Sankey, chord, network, 3D line/scatter, mesh,
  surface and facet grids.

Dual-axis models assign each series to `YAxisSide::{Left, Right}` with
independent domains and scale kinds, expose the axis in legends and keep an
`active_axis`. `DualAxisInteraction` pans and zooms X plus only the active Y
axis; clicking a series or an axis line/ticks/labels switches the active
axis, while fit/reset cover both.

Optional `lace-viz` features: `png` (PNG frame encoding) and `mp4` (H.264
movie export through a host `ffmpeg`).

### `lace-viz-gpui` — GPUI adapters

- **Presenters** — `ScenePresenter` is the transport seam: it turns a
  `Scene` and `Camera` at a physical pixel size into a `Frame` or a
  `Presented::{Frame, DynamicTexture}`. `CpuRaster` is the software fallback.
  `WgpuPresenter` (`wgpu`) opens an offscreen wgpu 31 device, caches uploaded
  scenes and reads back RGBA; if no adapter/device is available or the device
  is lost, it permanently falls back to `CpuRaster` and reports why.
  `SharedTexturePresenter` (Windows + `gpui-fast` + `shared-texture`) renders
  into a D3D11/D3D12 shared texture ring with write/read fences so GPUI
  samples it without readback; failures fall back to `WgpuPresenter` and
  then `CpuRaster`.
- **`SceneView`** — owns a `Scene`, `Camera` and presenter. Frames are cached
  under `lace_viz::scene3d::presentation::RenderKey` (scene revision, camera,
  pixel size, limits/materials); unchanged repaints reuse the image, and
  eviction goes through `Window::drop_image` or
  `Window::refresh_dynamic_texture`. It exposes orbit, dolly, pan, fit,
  presenter replacement, `render_frame` and `last_error`.
- **`LinePlot`** — a streaming 2D view with growing/capped series, visible
  window slicing, viewport-driven LTTB decimation (one point per pixel
  column plus edge neighbours), linear/log axes, theme-aware `PlotStyle`,
  hover crosshairs/tooltips, SVG export (`to_svg`) from the same resolved
  geometry as paint, and a follow window (`set_follow_window`) that stays
  pinned to the newest sample until the user pans or zooms, resuming on
  double-click, Fit or Reset. Geometry is cached until data, visible X
  range or pixel width changes.
- **`px` (`BuildChart` / `ChartView`)** — the GPUI half of every pure `px`
  builder: `builder.build(cx)` validates/lays out the model and returns an
  entity painted with gpui-kit paths, quads and shaped text using
  `PxStyle::from_theme`. Line charts delegate to `LinePlot`; mesh, surface
  and 3D plots embed `SceneView`; other charts paint from their pure layouts.
  All share hover tooltips/crosshairs, annotations, the right-click chart
  menu, interaction state and clipping to the plot rectangle. Dual-axis
  charts keep a `DualAxisInteraction` alongside the shared state.

Mouse model shared by `LinePlot` and `ChartView`: plain left-drag and
middle-drag pan; **Shift + left-drag** box-zooms; **Ctrl + left-drag**
continuously zooms the axes around the press point; wheel/pinch zoom around
the pointer; double-click resets; right-click opens the chart menu
(reset/views/zoom/fit/tooltips/crosshair/copy values). Rendering and SVG
exports clip lines, areas and points to the plot rectangle.

## Theme Studio

`theme-studio/` is the `lace-theme-studio` binary. It demonstrates the public
API end to end: `skin::apply_overrides_styled`, `lace_widgets::install`,
`GeometryDockSkin` and `Sidebars` with a palette pinned to a rail, and a
`PreviewGallery` pane alongside Controls, Data and Chart previews.

Its document model lives in `src/doc.rs`: a versioned JSON object with
`theme` (the existing palette-only theme JSON), `overrides`, `style`
(`LaceStyle` knobs not carried by `ThemeSpec`) and `app` (modern look, pill
tabs/radius, widget style, dock preset/overrides and sidebar focus). The app
profile is deliberately separate from the theme: how a host presents a
palette (dock geometry, focus policy) is not part of the palette itself.
Loading accepts partial studio files and plain theme JSON; saving writes the
studio document or just the palette section. The last session is autosaved
and restored on launch. `src/help.rs` holds the in-app help and tooltip
strings.

## Features and backends

- The root default build is the zero-dependency colour engine; `gpui-kit`
  selects the bridge and dock modules but requires `gpui-fast` or `gpui-pre`.
  Either backend also enables `viz` for the examples.
- `gpui-fast` is GPUI Fast; `gpui-pre` is gpui 0.3. `wgpu` adds the offscreen
  presenter; `shared-texture` implies `wgpu` and is only active on Windows +
  `gpui-fast`.
- `lace-viz` has no default graphical dependency; `lace-viz-gpui` defaults to
  `gpui-fast` and can be built with `gpui-pre`; `lace-widgets` mirrors those
  two backend features.
- Workspace patches: `gpui-fast-windows` (upstream PR #268 so Windows
  windows keep repainting), `gpui-fast` (0.1.23 paint-cost fixes for rounded
  backgrounds, scene layers and rounded-clip compiles), `gpui-fast-d3d11`
  (shared-texture producer and fence hooks for transport 3) and `gpui-base`
  (scrollbar track inset matching Lace plus the opt-in `mordant` parser backend
  seam). The Windows workspace also sets an 8 MB stack linker flag for debug
  examples and tests; downstream applications need to do the same. See
  [../patches/README.md](../patches/README.md).
- Markdown is opt-in: `mordant` (plus `mordant-syntect`, `mordant-tree-sitter`
  and `mordant-diagram`) requires a GPUI backend, while `mordant-export` and
  `mordant-harness` depend only on the pure `lace-markdown` crate and work
  without GPUI or a backend. The default `markdown-rs` backend is unchanged.

## Tests

| Where | What |
|---|---|
| `src/color.rs` | Matrix round trips, gamut mapping, WCAG values, hex, mix and lightness steps |
| `tests/engine.rs` | Every theme derives with a unique fingerprint; contrast/separation floors; `keep_tint`; explicit-colour caps; sidebar ring overrides |
| `tests/classic_parity.rs` | Classic Basics tokens pinned against Lace 0.9.7 |
| `src/{theme_json,overrides,skin}.rs` | JSON round trips, overrides resolution/reporting, theme-to-dock mapping, pill mode, appearance toggles, shadow scaling |
| `src/{geometry,edge_tabs,sidebar,floating,restore}.rs` | Stock geometry defaults, side ownership/effect order, tab overflow, sidebar layout/focus and missing-entry saving, floating state assembly, tracked removers and dock-spot resolution |
| `lace-widgets` | Style tones/rules/paint, font scaling, glyph geometry, controls, menus, item views and lazy model fetch logic; `agent` transcript/composer/decision models, GPUI smoke tests (including `markdown` rendering) and `split_fences` CommonMark cases |
| `crates/lace-viz` | Mesh/data validation, allocation/grid/render limits, camera precision/reference, transfer functions, rasterizer, volume raycasting, playback, d3 scales/contours/decimation, every `px` chart family, dual-axis interaction, annotations; `--features wgpu` adds GPU renderer/upload checks |
| `crates/lace-viz-gpui` | `LinePlot` streaming/decimation/follow/SVG, `SceneView` caching/rendering, presenters and fallback, chart interaction and golden-image tests in `tests/golden.rs` (plus `wgpu` presenter tests) |
| `crates/lace-markdown` | Palette/theme mapping, Zed/GPUI JSON round trips, Syntect conversion/import reports, frontmatter and `MediaPolicy` rules, single-pass decoding, pure Mermaid SVG/errors/limits, HTML export policy/raw HTML/frontmatter/CJK/highlight, bounded KaTeX math and theme-registration caps, harness outline/lint/fix/chunk ranges and feature semantics |
| `crates/lace-markdown-gpui` | Shared code styling/copy, frontmatter/math renderers, `MediaPolicy` composition and image callback/resource validation, keyed-state config identity, chat ranges/native-segment accessibility/streaming, bounded math scheduler/liveness, diagram fence/cache/theme/shared-payload caps/card tests and public API shape |
| `patches/gpui-base` (`--features mordant`) | Mordant AST conversion, source spans/UTF-8/CRLF invariants, streaming split-point and whole-parse guards, exhaustive public-state split probe and 50 KB append benchmark, opaque extension hooks and panic fallback; native/HTML suites alongside |
| `theme-studio` | Studio document defaults, JSON round trips, palette/override conversions and help-link coverage |

Interactive behaviour is also checked by running `lace_workbench` (including
its `--selfcheck` path) and comparing against PySide Lace screenshots:
dragging/docking, sidebar focus modes, peek/pin, floating and missing panels.

## Design rules

- **The colour engine has no GUI dependency.** Anything that touches GPUI is
  behind `gpui-kit`.
- **Theme-driven by default.** Dock chrome reads globals installed by `skin`,
  so a manually installed `TabEdgeStyle` or `SidebarStyle` can override the
  look without forking the bridge.
- **Stock behaviour is kept.** Every replacement (tab strip, sidebars, drop
  overlay, floating layer) keeps gpui-kit's interactions and changes the
  drawing or adds persisted state. Default geometry reproduces stock.
- **Parity is measured.** Paddings, colours and stripe widths come from
  PySide Lace's source and are checked against screenshots and fixtures.
- **Divergences are written down.** Where gpui-kit cannot express something,
  the module docs and the design notes below say so.

## Related documents

| File | Contents |
|---|---|
| [QUICKREF.md](QUICKREF.md) | API cheat sheet and command reference |
| [plans/mordant-markdown-integration.md](plans/mordant-markdown-integration.md) | Mordant integration design, phases, review status and remaining work |
| [lace-style-widgets.md](lace-style-widgets.md) | How LaceStyle maps onto gpui-kit widgets and its limits |
| [gpui-kit-0.8-feasibility.md](gpui-kit-0.8-feasibility.md) | The renderer-seam feasibility study behind the dock skin |
| [gpui-kit-0.8-evaluation.md](gpui-kit-0.8-evaluation.md) | The gpui-kit evaluation |
| [../theme-studio/README.md](../theme-studio/README.md) | Theme Studio usage, file menu and JSON format |
| [../CHANGELOG.md](../CHANGELOG.md) | Release history |
