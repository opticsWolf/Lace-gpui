# Mordant as an alternative Markdown backend for Lace-gpui

**Status:** Phases 0–4 implemented and released in Lace-gpui 0.5.0 on `dev_mordant` (Mordant opt-in, not default); Phase 5 hardening/release in progress (documentation and review fixes updated 2026-12-20; Mordant 0.13.0 published and adopted)\
**Date:** 2026-12-20\
**Lace-gpui branch:** `dev_mordant` (based on `main` @ `8a28163`, Lace-gpui 0.4.2; released as Lace-gpui 0.5.0; implementation commits through the 0.5.0 docs update)\
**Mordant branch:** `dev_gpui` (from `v0.12.0` @ `eed1bb8`, canonical clone at `D:\User\Documents\Python\mordant`; `register_syntect_theme`/`render_mermaid_svg` released in Mordant 0.13.0 on crates.io)\
**Primary consumers:** Lace-gpui Markdown viewer, LLM chat window, harness/headless Markdown services

---

## 1. Purpose

Bring **Mordant 0.12.0** into Lace-gpui as an alternative Markdown processor alongside GPUI's built-in `markdown-rs` parser, with:

- a native GPUI `TextView` integration rather than an HTML/webview preview;
- a shared Markdown/theme/code chain usable by both a document viewer and an LLM chat/harness interface;
- native inline-code and fenced-code presentation with theme-consistent syntax highlighting;
- a bidirectional mapping between **Mordant/Syntect code themes** and **Zed/GPUI `HighlightTheme`** syntax themes;
- a Lace-derived canonical syntax palette for all built-in themes;
- optional Mordant document features (frontmatter, footnotes, math, GFM, diagrams, export);
- streaming support for LLM output without a second Markdown renderer stack.

### Non-goals for the initial delivery

- Do not replace GPUI's selection, layout, copy, hit-testing or scrolling stack with a new renderer.
- Do not use Mordant's HTML renderer in the live native viewer or chat path.
- Do not make Mordant the only Markdown processor; `markdown-rs` remains available and remains the default until promotion criteria are met.
- Do not encode chat-specific concepts (tool calls, diffs, thinking blocks, attachments, status chips) as Markdown syntax.
- Do not require a browser, webview, JavaScript runtime, Node.js or remote rendering service.
- Do not pull Mordant's linter, chunker, Mermaid renderer or HTML highlighter into the minimal interactive parser build.

### Implementation status (2026-12-20)

- **Phase 1 implemented:** `crates/lace-markdown` theme bridge (`SyntaxPalette` with 41 roles, mapping, Zed/GPUI JSON, Syntect conversion/import with `ConversionReport`), `src/syntax.rs` derivation across all 37 presets and `skin::publish` installing the derived `HighlightTheme` before `Theme::sync_base`. Imported palettes remain session-only/in-memory.
- **Phase 2 implemented:** patched `gpui-base` opt-in Mordant backend (`MarkdownBackend`, `MordantOptions`, constructors, AST conversion, source spans, opaque extension registry, streaming guards, `CodeBlock::fence_closed`, `CodeBlockRenderContext`/`code_block_renderer`, panic fallback). `markdown-rs` remains default.
- **Phase 3 implemented:** `crates/lace-markdown-gpui` (`MarkdownView`, `ChatMarkdown`/segments, shared code styling/actions, frontmatter/math renderers and native MathML layout, `MediaPolicy` composition) plus root features `mordant`, `mordant-syntect`, `mordant-tree-sitter`.
- **Phase 4 implemented:** pure Mermaid SVG (`lace-markdown/mermaid`), lazy cached GPUI diagram cards (`mordant-diagram`), pure headless HTML export (`mordant-export`) and harness (`mordant-harness`); the two headless features require no GPUI or backend.
- **Independent review fixes landed (rounds 1 and 2):** frontmatter only at absolute offset 0 and closed-frontmatter splice guard; HTML append routing and native Markdown footnote whole-parse retention; whole-document append fallback when a Mordant append has no reusable last-block span; raw-HTML boundary and list-boundary whole-parse guards; memoized nested-fence ancestor offsets; LF/CRLF-only frontmatter scanning; unclosed frontmatter preserved in export/harness; AST/line-aware chunk ranges and single shared outline `LineIndex`; single-pass headless escape/entity decoding and footnote fragment exemption; fenced/setext/table/definition/tab-code/multiline-code-span source ranges; shared URL policy parity and image callback/resource validation; keyed `MarkdownView` config identity; root headless feature decoupling and chunker feature isolation; native chat segment and frontmatter disclosure/source accessibility; on-demand/cached export theme registration capped at `MAX_REGISTERED_EXPORT_THEMES = 32`; Lace-owned bounded KaTeX export math; async bounded math conversion with keyed scheduler/coalescing and bounded layout LRU; bounded Mermaid queue/cache/shared per-key outcome+image payloads with SVG/error caps; task-list whole-parse trigger fix; all 9 previously known CommonMark span gaps resolved.
- **Verification status:** CommonMark 0.31.2 (652) + GFM 0.29 extension (24) corpus passes with zero panics/fallback/span-invariant failures; exhaustive public-state probe over all 15,470 char-boundary splits of the 652 examples found 0 streamed-vs-full mismatches; release 50 KB streaming append benchmark measured Mordant 56.65 ms vs native 88.13 ms (0.643x, −35.7%; per-append 0.750x, 4 full parses vs 99 baseline) — within the ≤10% promotion criterion.
- **Still open (Phase 5):** feature-matrix CI jobs are not committed yet, isolated highlighter-choice/token-color snapshots and broader math UI fixtures plus an integrated viewer/chat demo remain; persistent syntax overrides, deferred extensions and resvg/raster fallback remain deferred; upstream `dev_gpui` helper publication/push and an explicit default-promotion decision remain. Details are in sections 16, 19 and 20.

---

## 2. Decisions already made

| Area | Decision |
|---|---|
| Default backend | Mordant is **opt-in** initially. `markdown-rs` remains default. Promote Mordant for new viewer/chat surfaces only after Phase 3 criteria are met. |
| Integration point | Add a **feature-gated parser seam inside patched `gpui-base`**. Do not build a separate GPUI renderer stack. |
| Native rendering | Reuse `TextView`/`TextViewState`, `ParsedDocument`, `BlockNode`, `InlineNode`, `Span`, selection, copy, hit-testing and streaming append machinery. |
| HTML rendering | Mordant HTML renderer is export/headless-only. |
| Interactive highlighter | **Tree-sitter** is the preferred/default interactive desktop highlighter, with **Syntect** as the lightweight/fallback highlighter for minimal builds and unsupported languages. |
| Canonical theme source | Lace-derived `SyntaxPalette` is canonical. Imported Zed/GPUI, VSCode JSONC and `.tmTheme` files are explicit user overrides with conversion warnings. |
| First chat feature set | Core + GFM + footnotes + frontmatter + math. |
| Deferred features | Definition lists, fenced divs, alerts/callouts, sub/superscript and emoji shortcodes are deferred until a concrete chat/document workflow needs them. Architecture must allow adding them later. |
| Chat-specific blocks | Native GPUI segments rendered outside Markdown syntax. |
| Mermaid | Parse as ordinary `CodeBlock` with language `mermaid`; render lazily, asynchronously and cache as SVG. Show raw highlighted source while streaming or on error, with Diagram/Source toggle. |
| Diagram display | Prefer direct GPUI SVG image rendering (`ImageFormat::Svg`). Resvg rasterization is an optional fallback only. |
| Mermaid library API | Mordant's diagram feature already uses `mermaid-rs-renderer` to produce standalone themed SVG, but currently exposes it only through the HTML renderer. Add a public `render_mermaid_svg` entry point in **`mordant::diagram`** on `dev_gpui`, accepting a Lace/Mordant-owned theme input (minimal wrapper or `syntect::Theme`) so `mermaid_rs_renderer::theme::Theme` is not leaked into Lace's public API. |
| Imported syntax override persistence | Imported Zed/GPUI, VSCode JSONC and `.tmTheme` palettes are **session-only overrides initially** (in-memory override struct). Persisting them in `ThemeSpec`/`ThemeOverrides` JSON is deferred to Phase 5 if users need it. |
| Tree-sitter language set | Default desktop build uses the explicit core set: `rust`, `json`, `toml`, `yaml`, `markdown`, `markdown_inline`, `bash`, `python`, `javascript`, `typescript`, `tsx`, `diff`, `html`, `css`. Do not use `tree-sitter-languages` / all-grammars in the default build; add selected languages as opt-in features. |
| Scrim | Scrim is a reference implementation, **not** the defining consumer or compatibility target. Lace's architecture and Mordant 0.12 define behavior. Useful well-tested pieces from Scrim may be ported and adapted. |

---

## 3. Upstream findings

### 3.1 Mordant 0.12.0

Mordant 0.12.0 (`eed1bb8`) is a CommonMark 0.31.2 + GFM parser/renderer with an arena AST, custom parser extensions, and optional engines.

Relevant 0.12 changes:

- **`LineBreakStrategy`** for HTML soft line breaks:
  - `SimpleEastAsian`
  - `CssText3`
  - `Custom(SoftLineBreakFn)`
  This affects HTML output only. Native GPUI wrapping is handled by GPUI and should not duplicate it. Use these strategies for export/HTML.
- **CJK/East Asian width helpers** backing those strategies.
- **`ast::InlineChars`** trait for inline nodes and extension data. Custom inline extensions must implement it; block-only extension data can use defaults.
- **HTML `Options`** gained a field; downstream struct literals must use `..Default::default()`.
- **Performance/memory work** ported from upstream `rushdown`:
  - parse cache for delimiter/scan operations (scratch state within one parse, not a reusable document cache);
  - simple-link fast path;
  - unified linkify algorithm;
  - deep-nesting optimizations;
  - `source_len_hint`/arena memory sizing;
  - faster escaped-text renderer path;
  - stack-buffered ordered-list starts.
- **Parser fixes** for trailing backslashes, HTML blocks, list nesting, link titles, indentation, code-fence language terminators, attribute parsing and other CommonMark edge cases.
- **`MarkdownChunker`** guards against invalid/synthetic ranges after parser transforms.
- Dependencies upgraded, including `katex-rs` 0.4.1 (KaTeX 0.18.5), `hashbrown` 0.17, `phf` 0.14, `jsonc-parser` 0.34, `emojis` 0.9.
- Default features include all engines and heavy dependencies. **Lace must always use `default-features = false`** and enable only needed features.

Important limitations:

- **No streaming or incremental parser API.** `Parser::parse` parses a whole source into an arena.
- The parse cache is internal per-parse scratch state, not a persistent incremental cache.
- Node positions are optional start positions (`pos()`), not guaranteed complete end byte ranges on every node.
- Blocks retain source line segments (`Block::source()`), and inline text values retain decoded/indexed spans.
- The Syntect highlighter is unchanged and HTML-oriented:
  - `highlight_code`/`highlight_spans` produce HTML spans or HTML markup;
  - themes are registered via `register_custom_theme` from VSCode JSONC/`.tmTheme` or built-in assets;
  - no incremental highlighting and no GPUI `HighlightStyle` output.

### 3.2 rushdown relationship

As of 2026-12-20, `rushdown` `main` is at `v0.20.0` (`2805e53`). Mordant 0.12.0 has already ported the relevant core `rushdown` v0.20.0 changes:

- perf: deep-nesting, parse cache, source-size hints, renderer fast paths;
- CJK line breaking and HTML line-break strategies;
- parser fixes and linkify refactor.

There are no newer `rushdown` core commits beyond what 0.12.0 already incorporates.

`rushdown` also lists companion extension crates that target `rushdown`, not Mordant 0.12:

- `rushdown-alert`
- `rushdown-tilde`
- `rushdown-caret`
- plus footnote/meta/emoji/highlighting/diagram/fenced-div/definition-list/link-attribute/math extensions

These are deferred. If alerts/sub/sup are added later, implement them as native Mordant extensions (using `InlineChars`) with Lace tests, rather than assuming the `rushdown-*` crates plug into Mordant.

### 3.3 GPUI `TextView` capabilities

`gpui-base` already has:

- background asynchronous parsing;
- `push_str`/prefix-extending `set_text` streaming appends;
- coalescing of appends that arrive while a parse is in flight;
- append fast path that reparses only the final block;
- whole-document parse path with unchanged-block retention for documents that require it (currently footnotes);
- atomic block replacement, block identity comparison and selection preservation;
- source-range selection, copy-as-Markdown/source, hit-testing;
- `TextViewStyle` for code background, code block container, inline code and tables;
- `MarkdownExtensions` and plugin APIs;
- existing highlighter integration through `gpui-component`.

Important constraint: GPUI's `MarkdownExtensions` API is typed against `markdown::mdast::Node`. It cannot directly consume Mordant nodes. A backend-neutral extension surface or pre-segmentation is required for native custom blocks.

### 3.4 Scrim as reference only

Scrim currently demonstrates several useful patterns:

- block-by-block `TextView`/`TextViewState` rendering with caching in its document view;
- Mordant parsing plus HTML export/source mapping;
- MathML from Mordant's KaTeX path rendered as native GPUI;
- custom Mordant extensions and theme derivation;
- GPUI preview plugins for frontmatter, callouts, diagrams, wiki links and math.

Scrim is **not** the defining consumer:

- Lace defines its own module boundaries, options, theme ownership, semantics and test corpus.
- Scrim's dual-parser architecture (Mordant for services/export, `markdown-rs` for native preview) is not Lace's target; Lace intends Mordant itself to be a native `TextView` backend.
- Scrim's Mordant pin (0.10.1) and extension set are not Lace's target version or feature baseline.
- Copy/adapt only well-tested pieces with clear attribution in code comments where appropriate, especially:
  - native MathML → GPUI layout (`preview/math.rs`);
  - block caching/reuse strategy from `document_view.rs`;
  - source-map/line-range tests as inspiration for Lace's own span tests;
  - custom extension ideas as optional future work.

---

## 4. Target architecture

```text
                         ┌─────────────────────────────────────────────┐
                         │ Viewer / LLM chat / harness surfaces         │
                         │                                             │
                         │ Standard Markdown segments + native GPUI     │
                         │ segments (tool calls, diffs, thinking, …)    │
                         └────────────────────┬────────────────────────┘
                                              │
                                              ▼
                         ┌─────────────────────────────────────────────┐
                         │ lace-markdown-gpui                          │
                         │ MarkdownView · ChatMarkdown · diagram view  │
                         │ math view · code block actions · caching    │
                         └────────────────────┬────────────────────────┘
                                              │
                                              ▼
                         ┌─────────────────────────────────────────────┐
                         │ gpui-base TextView / TextViewState          │
                         │ (patched, feature-gated parser seam)        │
                         │                                             │
                         │ backend: markdown-rs (default)              │
                         │ backend: Mordant (opt-in)                   │
                         │                                             │
                         │ ParsedDocument / BlockNode / InlineNode     │
                         │ Span · selection · copy · hit-test · stream │
                         └────────────────────┬────────────────────────┘
                                              │
                     ┌────────────────────────┴────────────────────────┐
                     ▼                                                 ▼
        ┌──────────────────────────┐                     ┌──────────────────────────┐
        │ GPUI syntax highlighter  │                     │ TextViewStyle             │
        │ Tree-sitter / Syntect     │                     │ inline/fenced code chrome │
        │ uses HighlightTheme       │                     │ from Lace tokens          │
        └────────────┬─────────────┘                     └──────────────────────────┘
                     │
                     ▼
        ┌──────────────────────────┐       ┌──────────────────────────────────────┐
        │ SyntaxPalette (canonical)│◀─────▶│ Imported themes (Zed/VSCode/.tmTheme)│
        └────────────┬─────────────┘       └──────────────────────────────────────┘
                     │
       ┌─────────────┴──────────────┐
       ▼                            ▼
┌────────────────────┐      ┌──────────────────────────┐
│ GPUI HighlightTheme│      │ Syntect Theme            │
│ Zed-compatible JSON│      │ Mordant HTML/export      │
└────────────────────┘      │ + Mermaid theme derivation│
                            └──────────────────────────┘

Headless/export path:
Mordant parser → Mordant AST → HTML renderer / linter / chunker / outline
                    │
                    └─ optional only; not in live GPUI parse path
```

### Core principles

1. **One native document model.** Mordant AST becomes GPUI `ParsedDocument`; GPUI owns layout and interaction.
2. **One parser seam.** Backend choice is explicit and feature-gated. Existing `markdown-rs` behavior remains default.
3. **One streaming pipeline.** Reuse `TextViewState`'s existing append/coalescing/block-reuse machinery; do not add a parallel streaming cache unless measured necessary.
4. **One theme source.** Lace tokens derive `SyntaxPalette`; both GPUI highlighting and Mordant export derive from it.
5. **One code presentation.** Inline code and fenced code chrome come from shared `TextViewStyle` helpers used by viewer and chat.
6. **Lazy heavy work.** Parsing never invokes Mermaid/KaTeX rendering synchronously. Rendering is async, cached and feature-gated.
7. **Untrusted model output is hostile by default.** Raw HTML is literal unless explicitly trusted; resources have protocol/size policies; no script execution.

---

## 5. Branch and repository management

### Current state

- `Lace-gpui`: local branch `dev_mordant` (based on `8a28163`); Phases 0–4 released as Lace-gpui 0.5.0 and pushed to `origin/dev_mordant`; now upgraded to published Mordant 0.13.0.
- Mordant: canonical clone at `D:\User\Documents\Python\mordant`; `dev_gpui` published as Mordant 0.13.0 with `register_syntect_theme` and `render_mermaid_svg`; Lace consumes 0.13.0 from crates.io.

### Planned branch hygiene

1. Use the canonical Orca-registered Mordant clone at `D:\User\Documents\Python\mordant`; the accidental duplicate clone under `Rust\mordant` was removed in Phase 0.
2. Keep `dev_gpui` rebased or merged on top of upstream tags deliberately; do not force-push shared history without coordination.
3. After review and once the `dev_gpui` API surface settles (`register_syntect_theme`, `render_mermaid_svg`, tests), push both `dev_mordant` and `dev_gpui`.
4. Keep Lace's changes split into reviewable commits by phase/component:
   - theme bridge;
   - gpui-base seam;
   - Mordant adapter/spans;
   - GPUI view/chat helpers;
   - diagram/math;
   - export/features;
   - docs/tests.

### Mordant `dev_gpui` planned changes

Initial minimal changes:

- `highlighter`: add public `register_syntect_theme(name: &str, theme: Theme)` (or equivalent upsert API) guarded by `highlighter`/`diagram` needs.
  - Validate/replace deterministic behavior; document thread-safety and global registry semantics.
- `diagram`: add the public standalone render entry point **in `mordant::diagram`** (not `mermaid_theme`):
  ```rust
  pub fn render_mermaid_svg(
      source: &str,
      theme: &MermaidThemeSpec,
  ) -> Result<String, String>;
  ```
  or an equivalent signature returning bare SVG. Keep `mermaid_rs_renderer::theme::Theme` internal to Mordant, or expose it only behind a thin `#[non_exhaustive]` wrapper so future `mermaid-rs-renderer` upgrades remain non-breaking for Lace. A Lace-owned minimal `MermaidThemeSpec` (or direct `syntect::Theme` input) should be sufficient so Lace does not depend on internal renderer types. The helper must not require HTML rendering or expose private internals.
- Tests for:
  - registering a generated Syntect theme and highlighting expected scopes;
  - replacing an existing theme name;
  - standalone Mermaid SVG contains `<svg`, configured theme colors and no wrapper;
  - invalid Mermaid returns an error without panicking.

No parser core changes are planned for the initial integration. Parser changes would only be proposed if a missing API or correctness issue blocks Lace.

---

## 6. Component design

### 6.1 `patches/gpui-base`: parser backend seam

#### Files

```text
patches/gpui-base/
  Cargo.toml                              # optional `mordant` feature + optional dep
  src/lib.rs                              # re-export backend config/API
  src/text/mod.rs                         # re-export new public types if needed
  src/text/format/mod.rs                  # backend dispatch
  src/text/format/markdown.rs             # existing markdown-rs conversion
  src/text/format/mordant.rs              # NEW: Mordant AST -> GPUI document
  src/text/document.rs                    # backend-neutral parse metadata
  src/text/state.rs                       # backend field, parse_content dispatch
  src/text/text_view.rs                   # builder APIs
  src/text/markdown_ext.rs                # backend-neutral extension hooks
  src/text/node.rs                        # generic extension block/inline variants if needed
```

#### Public/configuration API

Keep the API small and explicitly opt-in:

```rust
#[non_exhaustive]
#[derive(Clone, Debug, Default)]
pub enum MarkdownBackend {
    #[default]
    Native,           // existing markdown-rs
    Mordant,          // requires `mordant` feature
}

#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct MordantOptions {
    pub gfm: bool,
    pub frontmatter: bool,
    pub footnotes: bool,
    pub math: bool,
    pub raw_html: bool,
    // deferred until needed:
    pub emoji: bool,
    pub definition_lists: bool,
    pub fenced_divs: bool,
    pub link_attributes: bool,
    pub auto_heading_ids: bool,
    // explicit policy for linkification/autolinks
    pub linkify: bool,
}

impl Default for MordantOptions { /* core + GFM + footnotes + frontmatter + math */ }
```

Constructors/helpers:

- `TextView::markdown_with_backend(id, source, backend)` or `TextView::markdown_mordant(id, source, options)`;
- `TextViewState::markdown_with_backend(source, backend, options, cx)`;
- default existing `TextView::markdown`, `TextViewState::markdown` and `TextView::markdown_extensions` remain unchanged and use `markdown-rs`;
- option to switch backend on an existing state only if cheap and clearly defined; otherwise backend is fixed at state creation.

#### Parser construction

Build the Mordant parser explicitly from options; do not rely on crate-private `parser_extensions()`:

```rust
let mut ext = parser::empty_parser_extension();
if options.gfm {
    ext = ext.and(parser::gfm(GfmOptions { /* explicit linkify policy */ }));
}
if options.frontmatter {
    ext = ext.and(meta::meta_parser_extension(MetaParserOptions::default()));
}
if options.footnotes {
    ext = ext.and(footnote::footnote_parser_extension());
}
if options.math {
    ext = ext.and(math::math_parser_extension(MathParserOptions::default()));
}
// deferred features gated by compiled features
let parser = parser::Parser::with_extensions(parser_options, ext);
```

Notes:

- `parser::Options` should set `attributes`/`auto_heading_ids` deliberately.
- Never register `diagram_parser_extension()` in the GPUI parse path, even when `mordant/diagram` is compiled. Mermaid must remain a `CodeBlock`.
- Configure linkify/autolink deliberately for untrusted model output; do not accidentally turn raw text URLs into active links if policy says otherwise.
- Wrap parsing/conversion in `std::panic::catch_unwind` at the seam, matching `gpui-base`'s defensive posture for untrusted Markdown. On panic/error, fall back predictably (e.g., plain-text block or configured fallback backend) without crashing the app.

#### Parsed document conversion

Map Mordant nodes to GPUI's document model:

| Mordant node | GPUI representation |
|---|---|
| Document | `ParsedDocument` / root blocks |
| Paragraph | `Paragraph` |
| Heading | heading block with level, children |
| Thematic break | horizontal rule |
| CodeBlock (fenced/indented) | `CodeBlock` with language and source span |
| Blockquote | blockquote with children |
| List / ListItem | ordered/unordered list, start number, task marker as supported |
| Task list item | list item + native checkbox/task metadata |
| Table / row / cell | table block/cell with alignment |
| Footnote definition / reference | native footnote content / reference |
| Frontmatter / metadata | opaque extension block (native renderer) |
| Math block/inline | opaque extension block/inline (native renderer) |
| Text | text run with source mapping |
| Emphasis / Strong / Strikethrough | inline marks |
| CodeSpan | inline code |
| Link / Image / Autolink | link/image nodes with URL/title |
| Link reference definition | hidden/definition block or omitted with source metadata |
| Raw HTML | text when raw HTML disabled; sanitized/control path when allowed |
| Deferred extension nodes | opaque extension or readable text fallback |

#### Source span pass

**This is the highest-risk part of the adapter.**

Mordant's AST provides optional node start positions, block source line segments and text values, but not a guaranteed complete byte range on every node. GPUI needs ranges for:

- block replacement and block-level caching;
- selection and copy-as-source/Markdown;
- hit-testing and scroll reveal;
- source map from rendered text back to Markdown;
- custom block renderer invocation;
- inline source mapping around escapes, entities, emphasis delimiters, code spans and links.

Implementation requirements:

1. Use **UTF-8 byte offsets** matching GPUI's source `SharedString` indexing and `Span` conventions.
2. Run a top-down pass to compute `start..end` for every converted block and inline node:
   - start from explicit node position where available;
   - derive end from explicit child/line source data, next sibling start, parent end, or `source.len()` in a controlled way;
   - use block source lines to include block prefixes/delimiters appropriately;
   - clip all ranges to `0..=source.len()` and to UTF-8 boundaries;
   - handle empty/zero-length blocks and synthetic nodes;
   - preserve source ranges for delimiters where selection/source copy needs them, while visible rendered spans exclude Markdown syntax markers.
3. Distinguish:
   - **full source range** of a node (used for block splicing, copy-source and custom block lookup);
   - **visible text ranges** (used for glyph/hit-testing mapping).
4. Handle decoding offsets for:
   - backslash escapes;
   - HTML/numeric entities;
   - tabs/indentation;
   - multi-byte UTF-8, CJK, combining marks and emoji;
   - CRLF and LF line endings;
   - links/autolinks/images with titles/destinations;
   - code spans with variable backtick fences and stripped indentation;
   - raw HTML;
   - math delimiters (`$`/`$$`);
   - table cell source spans;
   - footnote labels/references;
   - frontmatter delimiters.
5. For custom inline extension data, implement/require `InlineChars` and add round-trip source tests so copy/selection never drifts.
6. Add invariants checked in debug/tests:
   - `start <= end <= source.len()`;
   - ranges lie on UTF-8 boundaries;
   - child ranges are within parent ranges (unless explicitly a synthetic/global node);
   - sibling ranges are non-overlapping and monotonic;
   - every visible non-synthetic node has a valid range.
7. For streaming tail parses, maintain absolute offsets using the existing `NodeContext.offset` mechanism; spans must remain absolute in the full source.

#### Streaming and append behavior

Reuse GPUI's existing `parse_content` architecture. Add backend dispatch and backend-specific `parses_whole` decision.

Append invalidation matrix:

| Construct | Handling | Tests required |
|---|---|---|
| Plain paragraph append | Last-block reparse (fast path) | Existing + Mordant backend |
| Open fenced code block / language string | Last-block reparse | Incremental chunk tests |
| Open list / blockquote / lazy continuation | Last-block reparse | Split-point streaming tests |
| Setext underline (`---`/`===`) after paragraph | Last-block reparse for the final paragraph, plus conservative whole-parse guard via `tail_requires_whole_parse` when the appended tail starts with a setext-like line; `---` is ambiguous with a thematic break and a YAML frontmatter closing delimiter | Heading appears without flicker/duplicate; thematic break/frontmatter cases stay correct |
| GFM table delimiter appended | Last-block reparse | Table transforms once delimiter completes |
| Footnote definition/reference anywhere | Whole parse (`parses_whole = true`; see helper below) | Definition appended after reference resolves |
| Link reference definition (`[id]: url`) appended after earlier `[id]` | Whole parse via helper when existing document has definitions/unresolved labels or appended tail contains a definition/reference | Forward references resolve |
| Frontmatter opening/closing delimiter | Last-block while unclosed; helper detects open/being-closed frontmatter and requests whole parse when closing changes an already-parsed block | Frontmatter card appears only when closed/policy says so |
| Fenced div / other cross-block extension (deferred) | Backend sets whole-parse flag when present | Added with extension tests |
| Mermaid code block | Ordinary code block; no whole parse needed | Diagram render only after block closure |

Centralize the append decision in a pure, unit-testable helper rather than scattering conditions through `parse_content`:

```rust
fn tail_requires_whole_parse(document: &ParsedDocument, appended_tail: &str) -> bool
```

The helper returns `true` when any of the following holds:

1. the current document already contains footnotes or link-reference definitions;
2. the appended tail contains a footnote reference/definition, a link-reference definition, or a potentially unresolved reference label;
3. the appended tail starts with a `---`/`===` line (conservative setext/thematic-break guard; may be narrowed only after split-point tests prove the fast path safe in that context);
4. the document's frontmatter block is currently open/being closed, or the tail closes/changes frontmatter.

Keep this helper conservative and well-tested. The last-block fast path remains the default; the helper only forces whole-document parsing when an earlier block or a document-global construct could change.

Rules:

- Keep the last-block fast path for the common streaming cases.
- Mark `ParsedDocument` as whole-parse-required for footnotes, link-reference definitions/unresolved refs, frontmatter closure transitions, and any backend-declared cross-block construct, using `tail_requires_whole_parse` as the single entry point.
- Keep conservative fallback triggers where a construct could mutate earlier blocks; narrow them only after split-point tests prove the fast path safe.
- Do not mutate the user's source to "close" incomplete Markdown. If a tolerant shadow parse is ever needed for streaming presentation, it must be explicitly tracked and mapped back to original offsets; default to CommonMark/GFM behavior and raw-code fallback.
- Keep parser state per parse call; `Parser` is constructed inside the background parse task.

#### Backend-neutral custom block/inline hooks

`MarkdownExtensions` currently accepts `markdown::mdast::Node`; Mordant nodes cannot be passed to it. Add a backend-neutral renderer registry for parsed opaque nodes:

```rust
pub struct DocumentExtensionRegistry {
    // keyed by stable kind name, e.g. "frontmatter", "math.block", "math.inline"
    // renderer receives parsed data, source snippet/range and GPUI context
}
```

Design constraints:

- Parser-side extraction stays independent of `Window`/`App` and runs off the UI thread.
- Renderers are registered per `TextView`/state configuration and receive:
  - kind name;
  - opaque parsed payload;
  - original source slice / full source byte range;
  - plain-text and Markdown fallbacks for copy/accessibility.
- If an extension has no renderer, render its plain text/Markdown fallback and keep the block selectable/copyable.
- Add corresponding `BlockNode`/`InlineNode` extension variants, or reuse/generalize existing `Surface`/inline-element machinery. Do not expose `markdown-rs` `mdast` types through the new API.
- Existing `markdown-rs` `MarkdownExtensions` remains untouched for compatibility.

### 6.2 `crates/lace-markdown` (pure, GPUI-independent)

```text
crates/lace-markdown/
  Cargo.toml
  src/lib.rs
  src/config.rs                 # Markdown options policy shared by GPUI/export/harness
  src/theme/mod.rs
  src/theme/palette.rs          # SyntaxPalette, editor/status/syntax roles
  src/theme/zed.rs              # Zed/GPUI-compatible HighlightTheme schema
  src/theme/syntect.rs          # SyntaxPalette -> syntect::highlighting::Theme
  src/theme/import.rs           # Syntect/VSCode/.tmTheme/Zed -> SyntaxPalette
  src/theme/mapping.rs          # semantic role <-> TextMate scope tables
  src/theme/report.rs           # conversion warnings/lossiness report
  src/export.rs                 # optional Mordant HTML/headless rendering
  src/mermaid.rs                # optional Mermaid theme derivation + bare SVG via mordant::diagram helper; Lace-owned minimal theme spec/wrapper
  tests/...                     # theme, export, palette, fixtures
```

Features:

- default: pure palette/theme types and conversion helpers where dependencies allow;
- `mordant`: Mordant export/config helpers;
- `syntect`: Syntect theme conversion/registration bridge;
- `mermaid` / `diagram`: Mermaid theme derivation + bare SVG generation; public API uses a Lace-owned minimal `MermaidThemeSpec` (or `syntect::Theme`) and never leaks `mermaid_rs_renderer::theme::Theme`;
- `html-export`: Mordant HTML renderer integration;
- `lint` / `chunker`: optional harness features only.

Dependency discipline:

- No GPUI dependency.
- No mandatory Mordant heavy features.
- Syntect optional behind `syntect`.
- Mermaid renderer optional behind `diagram`.
- Keep `mordant` features minimal per build; export features separate from parser features.

**Implemented state:** the pure crate landed with modules `config.rs`, `policy.rs`, `source.rs`, `theme/{palette,mapping,zed,syntect,import,report}.rs`, `mermaid.rs`, `export.rs` and `harness.rs`; its features are `syntect`, `vscode-jsonc`, `mermaid`, `html-export`, `outline`, `lint`, `chunker` and the `harness` union.

### 6.3 `crates/lace-markdown-gpui`

```text
crates/lace-markdown-gpui/
  Cargo.toml
  src/lib.rs
  src/view.rs                   # MarkdownView builder; backend/config/theme wiring
  src/chat.rs                   # ChatMarkdown, native segments, streaming helpers
  src/code.rs                   # TextViewStyle/code block actions/copy helpers
  src/math.rs                   # MathML -> native GPUI layout (adapted from Scrim)
  src/extension.rs              # renderers for frontmatter/math/opaque blocks
  src/diagram.rs                # lazy cached Mermaid diagram view (feature gated)
  src/theme.rs                  # MarkdownPalette projection / shared theme access
  tests/...                     # GPUI unit/UI tests
```

**Implemented state:** all modules above landed, with `mordant-diagram` gating `diagram.rs`; `mordant` is not a feature of `lace-markdown-gpui` (the live parser seam is enabled on patched `gpui-base`).

Responsibilities:

- Construct `TextViewState` with chosen backend and options.
- Apply `TextViewStyle` from Lace tokens and shared inline/fenced code style.
- Register native extension renderers for frontmatter/math and fallback renderers.
- Provide `MarkdownView` for documents and `ChatMarkdown` for streamed messages.
- Provide chat segment composition without parsing custom chat blocks as Markdown.
- Provide async cached Mermaid diagram cards with Diagram/Source toggle.
- Provide optional MathML renderer using `mordant::math::render_math(..., "mathml")` and `roxmltree` (implemented through direct shared `katex-rs` rendering to avoid published Mordant's unbounded cache; see implemented state).

### 6.4 Root `lace-gpui` changes

```text
src/syntax.rs                   # Lace Tokens -> SyntaxPalette derivation and contrast checks
src/markdown.rs                 # optional re-exports/wiring for MarkdownView/ChatMarkdown
src/skin.rs                     # publish syntax theme before Theme::sync_base
src/lib.rs                      # feature flags and module exports
src/theme_json.rs / overrides   # optional syntax override preservation (design below)
```

- `skin::publish` must install the active `HighlightTheme` into `Theme.highlight_theme` before `Theme::sync_base`, so TextView defaults/highlighter and code styling switch atomically.
- `skin::apply_recipe` should compute/cache the derived syntax palette per resolved recipe (after modern-look/overrides).
- When imported syntax overrides exist in a recipe/theme file, apply them after Lace derivation.
- Existing 37 curated presets must all produce readable syntax palettes (light and dark).

Feature flags on root crate (proposed):

| Feature | Enables | Notes |
|---|---|---|
| `mordant` | `lace-markdown/mordant`, `lace-markdown-gpui` core view/chat, Mordant parser backend via patched gpui-base | Requires `gpui-kit` + backend feature |
| `mordant-syntect` | `mordant` + GPUI Syntect highlighter + `lace-markdown/syntect` | Lightweight fallback; ~200 languages |
| `mordant-tree-sitter` | `mordant` + GPUI Tree-sitter core + explicit core language set | Preferred interactive default; explicit list: `rust`, `json`, `toml`, `yaml`, `markdown`, `markdown_inline`, `bash`, `python`, `javascript`, `typescript`, `tsx`, `diff`, `html`, `css` |
| `mordant-tree-sitter-languages` | opt-in extra/all-language tree-sitter set | Not in default build; avoids unpredictable compile time/binary size |
| `mordant-diagram` | Mermaid SVG generation + async cached diagram view | Does not enable diagram parser extension |
| `mordant-diagram-raster` | optional resvg/tiny-skia raster fallback | Only if direct GPUI SVG path fails QA |
| `mordant-export` | Mordant HTML renderer, math/diagram/highlighter export support | Headless/export only |
| `mordant-harness` | optional linter/chunker/outline services | Not in interactive default |

Notes:

- `gpui-component` chooses **Tree-sitter** when `tree-sitter` is enabled; the Syntect backend is compiled only when `syntect` is enabled *and* `tree-sitter` is not. Therefore, if both `mordant-syntect` and `mordant-tree-sitter` are active (for example under `--all-features`), **Tree-sitter wins** and Syntect highlighting is not used. Document this explicitly in feature docs and enforce it in CI:
  - a `cargo test --all-features` job must expect Tree-sitter behavior;
  - a dedicated CI job must test `--features mordant-syntect` **without** `mordant-tree-sitter` so the Syntect fallback path is actually exercised.
- Feature naming and exact dependency forwarding must be tested with `cargo tree`/`cargo check` for minimal, Syntect-only, Tree-sitter and diagram builds.
- The patched `gpui-base` dependency is wired through `lace-markdown-gpui` with its feature enabled; verify Cargo feature unification with the `[patch.crates-io]` entry resolves to one `gpui-base`.

**Implemented root features:** `mordant`, `mordant-syntect`, `mordant-tree-sitter`, `mordant-diagram`, `mordant-export`, `mordant-harness`. The live parser seam is enabled on patched `gpui-base` through `lace-markdown-gpui` (not a `lace-markdown/mordant` feature). `mordant-tree-sitter-languages` and `mordant-diagram-raster` remain proposed/deferred and are not enabled in the root manifest; the two headless features depend only on `lace-markdown` and do not require `mordant`, `gpui-kit` or a backend. Feature combinations have been checked manually with `cargo check`/`cargo test`; CI jobs are still outstanding (section 16 Phase 5).

---

## 7. Theme mapping and syntax palette

### 7.1 Canonical palette

`SyntaxPalette` is the single source of truth for syntax/editor colors:

- editor colors: background, foreground, active line, line number, active line number, gutter, invisible;
- status colors: error/warning/info/success/hint (+ background/border), created/modified/deleted;
- syntax roles matching GPUI `SyntaxColors` keys:
  `attribute`, `boolean`, `comment`, `comment.doc`, `constant`, `constructor`, `embedded`, `emphasis`, `emphasis.strong`, `enum`, `function`, `hint`, `keyword`, `label`, `link_text`, `link_uri`, `number`, `operator`, `predictive`, `preproc`, `primary`, `property`, `punctuation`, `punctuation.bracket`, `punctuation.delimiter`, `punctuation.list_marker`, `punctuation.special`, `string`, `string.escape`, `string.regex`, `string.special`, `string.special.symbol`, `tag`, `tag.doctype`, `text.code.span`, `text.literal`, `title`, `type`, `variable`, `variable.special`, `variant`.

Each role carries:

- foreground color;
- optional font style (`normal`, `italic`, `underline`);
- optional font weight;
- optional background/underline only where GPUI supports it (palette preserves what the model supports; lossy fields reported).

### 7.2 Lace derivation

Initial derivation from Lace `Tokens` (visual tuning after implementation):

| Palette role family | Initial Lace token anchor |
|---|---|
| editor background / code background | `input_bg` or `panel_bg` mix (same surface used by code chrome) |
| editor foreground | `text` |
| comment / muted punctuation | `text_muted` (contrast-checked) |
| keyword / title | `accent_color` / `accent_bright` |
| function / info-like | `info` / accent variant |
| string | `success` |
| number / constant / warning-like | `warning` |
| type | `info` |
| tag / error-like | `error` |
| variable / property / operator | `text` / muted |
| link text / URI | accent/link colors |
| status colors | matching Lace status tokens |

Requirements:

- Use Lace's existing OKLCH/contrast engine to enforce readable contrast of syntax roles against the code/editor background.
- Avoid using the same exact color for too many roles if contrast/gamut allows; tune hue anchors and role mapping after visual review.
- Keep code background consistent with `TextViewStyle` code block/inline code styling.
- Expose per-theme syntax overrides if a curated Lace theme needs specific adjustments.
- Validate all 37 presets in light and dark modes.

### 7.3 Conversion graph

1. **Lace `Tokens` → `SyntaxPalette`** (root `syntax.rs`).
2. **`SyntaxPalette` → GPUI `HighlightTheme`** (direct mapping into gpui-kit types; also serializable Zed-compatible JSON).
3. **GPUI/Zed `HighlightTheme` → `SyntaxPalette`** (lossless for modeled fields).
4. **`SyntaxPalette` → Syntect `Theme`** (ordered TextMate scope rules + settings).
5. **Syntect/VSCode JSONC/`.tmTheme` → `SyntaxPalette`** (probe-based semantic extraction, lossy, warnings).
6. **`SyntaxPalette` → Mordant Mermaid colors** via `mordant::mermaid_theme::derive_mermaid_theme(&syntect_theme)` or a Lace-specific derivation that uses the same palette.

### 7.4 Mapping table: GPUI semantic keys ↔ TextMate scopes

| GPUI `SyntaxColors` key | Primary TextMate scopes for Syntect generation | Notes / inverse fallback |
|---|---|---|
| `keyword` | `keyword`, `keyword.control`, `keyword.other`, `storage.modifier` | Contextual `storage.type.*` declaration scopes map here |
| `operator` | `keyword.operator`, `keyword.operator.*` | |
| `comment` | `comment`, `comment.line`, `comment.block` | |
| `comment.doc` | `comment.block.documentation`, `comment.line.documentation` | fallback to `comment` |
| `string` | `string`, `string.quoted`, `string.unquoted` | |
| `string.escape` | `constant.character.escape` | fallback to `string` |
| `string.regex` | `string.regexp` | fallback to `string` |
| `string.special` | `string.other`, `string.special` | Tree-sitter-oriented; GPUI Syntect resolver may fold to `string` |
| `string.special.symbol` | `constant.other.symbol`, placeholder/string special scopes | explicit fallback needed |
| `number` | `constant.numeric`, `constant.numeric.*` | |
| `constant` | `constant`, `support.constant`, `entity.name.constant` | |
| `boolean` | `constant.language.boolean`, `constant.language` | |
| `function` | `entity.name.function`, `support.function`, `variable.function`, `meta.function-call` | |
| `type` | `entity.name.type`, `.class`, `.struct`, `.enum`, `.trait`, `.interface`, `support.type`, `support.class`, `entity.other.inherited-class`, primitive storage types | Contextual fallback for `storage.type.*` |
| `constructor` | `entity.name.function.constructor`, `support.function.constructor` | fallback `function`/`type` |
| `enum` | `entity.name.type.enum`, `support.type.enum` | fallback `type` |
| `variant` | `entity.name.type.variant`, `constant.other.enum` | fallback `constant`/`type` |
| `variable` | `variable`, `variable.other.readwrite` | |
| `variable.special` | `variable.language` | |
| `property` | `variable.other.member`, `variable.other.property`, `support.variable.property`, `meta.mapping.key` | |
| `label` | `entity.name.label` | |
| `title` | `entity.name.section`, `markup.heading`, `markup.heading.*` | |
| `tag` | `entity.name.tag`, `entity.name.tag.*` | |
| `attribute` | `entity.other.attribute-name` | |
| `tag.doctype` | `entity.name.tag.doctype`, doctype/SGML scopes | |
| `punctuation` | `punctuation`, generic punctuation fallback | |
| `punctuation.bracket` | `punctuation.section`, `punctuation.definition.block`, bracket/block variants | fallback `punctuation` |
| `punctuation.delimiter` | `punctuation.separator`, `punctuation.terminator`, variants | fallback `punctuation` |
| `punctuation.list_marker` | `markup.list`, `markup.list.*` | |
| `punctuation.special` | `punctuation.special` | |
| `link_text` | `markup.link`, `string.other.link.title` | GPUI TextMate resolver has no direct rule; probe explicitly on import |
| `link_uri` | `markup.underline.link`, `markup.underline.link.*` | |
| `text.literal` | `markup.raw`, `markup.raw.block` | |
| `text.code.span` | `markup.raw.inline`, `markup.inline.raw` | |
| `emphasis` | `markup.italic` | italic |
| `emphasis.strong` | `markup.bold` | bold |
| `preproc` | `keyword.control.import`, `meta.preprocessor`, `meta.preprocessor.*` | |
| `embedded` | `meta.embedded`, `meta.embedded.*` | fallback to foreground |
| `hint`, `predictive`, `primary` | No standard TextMate equivalent | GPUI-only; omit in Syntect and derive from Lace palette |
| `variant` / `enum` / `constructor` (inverse) | No consistent `.tmTheme` distinction across all grammars | Document as intentional approximate fallback and report in conversion warnings |

### 7.5 Editor and settings mapping

| `HighlightThemeStyle` field | Syntect `ThemeSettings` field | Notes |
|---|---|---|
| `editor.background` | `background` | |
| `editor.foreground` | `foreground` | |
| `editor.active_line.background` | `line_highlight` | |
| `editor.line_number` | `gutter_foreground` | |
| `editor.active_line_number` | no direct equivalent | fallback to `line_number` or Lace text |
| `editor.gutter.background` | `gutter` | |
| `editor.invisible` | no direct equivalent | Lace fallback |
| `error`/`warning`/`info`/`success`/`hint` (+ background/border) | not represented in Syntect | from Lace tokens |
| `created`/`modified`/`deleted` | not represented in Syntect | from Lace status tokens |
| selection/caret | not in `HighlightThemeStyle` | from Lace `ThemeColor` / palette |

### 7.6 Syntect generation rules

- Emit **specific scopes before broad fallbacks** so a broad `string` rule never overrides `string.regexp`.
- Emit missing fields only; preserve explicit theme overrides.
- Translate font style flags:
  - GPUI `italic` ↔ Syntect `ITALIC`;
  - GPUI `underline` ↔ Syntect `UNDERLINE`;
  - GPUI weight >= 600 ↔ Syntect `BOLD`; other numeric weights collapse.
- Theme settings:
  - background, foreground, caret/line highlight, gutter/selection where Syntect supports it;
  - status colors have no Syntect equivalent; keep them in `SyntaxPalette` and document loss.
- `link_text`/`link_uri`, `text.code.span`/`text.literal`, `title`, `emphasis` need explicit probe rules between Syntect and GPUI.

### 7.7 Inverse conversion (Syntect/imported theme → palette)

- Use a fixed probe table of semantic key → ordered scope stacks.
- Resolve probe style via Syntect's highlighter (`Highlighter::style_for_stack` or equivalent public API) or direct rule matching with matching precedence.
- Apply hierarchical fallbacks:
  - `string.escape`/`string.regex`/`string.special` → `string` → foreground;
  - `comment.doc` → `comment` → muted/foreground;
  - `punctuation.*` → `punctuation` → foreground;
  - `type`/`function` → foreground;
  - `enum`/`variant`/`constructor` → explicit fallback chain.
- Preserve font style flags; nearest weight handling documented.
- Return a `ConversionReport`:
  - dropped token backgrounds;
  - numeric weights collapsed to bold;
  - roles inferred from fallback scopes;
  - unsupported GPUI-only roles defaulted;
  - theme metadata warnings.
- Imported themes are explicit overrides, not replacements for Lace's canonical palette unless user opts in; UI must show warnings where conversion is approximate.

### 7.8 Runtime theme application

- `skin::publish`:
  1. resolve recipe (modern look + overrides);
  2. derive/obtain `SyntaxPalette` (including syntax override if present);
  3. build `ThemeConfig`/`HighlightTheme` for GPUI and assign `theme.highlight_theme` before `Theme::sync_base`;
  4. register/upsert the Syntect theme in Mordant only when export/diagram features need it;
  5. store a syntax revision/theme identity for caches (diagrams, highlighted blocks).
- Theme change must refresh:
  - GPUI `HighlightTheme`;
  - TextView styles;
  - Mermaid diagram cache entries because palette hash changes;
  - any rendered export preview.
- Multi-window: theme is app-global in gpui-kit; avoid per-window stale `HighlightTheme` references.

**Implemented state (Phase 1):** `src/syntax.rs` derives a contrast-checked `SyntaxPalette` for all 37 curated presets and `skin::publish` installs the bridged `HighlightTheme` into `Theme.highlight_theme` before `Theme::sync_base`; all 41 syntax roles are checked against the code background (`Tokens::color_mid`). Imported Zed/GPUI, VSCode and `.tmTheme` themes convert with `ConversionReport` warnings but remain session-only/in-memory; no `ThemeSpec`/`ThemeOverrides` persistence schema exists yet.

---

## 8. Code, inline code and syntax highlighting

### 8.1 Inline code and fenced code chrome

Use GPUI `TextViewStyle` from shared Lace helpers:

- inline code: `with_inline_code(...)` + `with_inline_code_style(...)`;
- fenced code: `with_code_background(...)` + `with_code_block(...)`;
- border/radius/padding/typography from Lace tokens and existing Lace spacing choices;
- one helper used by both `MarkdownView` and `ChatMarkdown`; never duplicate accent tint logic.

Presentation details:

- inline code preserves exact text and copies without delimiters when copy-selected/plain mode requires;
- fenced code blocks:
  - language label;
  - copy button via `code_block_actions`;
  - optional wrap toggle/long-line horizontal scroll policy;
  - copy preserves original source text, including trailing newline policy explicitly tested;
  - no syntax highlight for unknown/plaintext language, but still styled as code.
- Inline code is a `CodeSpan`; it is not syntax-highlighted by a code theme; it uses inline-code foreground/background styling.

### 8.2 Highlighter backend

Interactive GPUI highlighter:

1. **Tree-sitter (preferred):**
   - incremental, structural, injection-aware, supports Markdown code fence injection;
   - language features are additive per grammar;
   - define a core language set based on Lace/chat needs (proposed initial set: Rust, JSON, TOML, YAML, Markdown/Markdown inline, Bash, Python, JavaScript/TypeScript/TSX, diff, HTML/CSS; expandable later).
2. **Syntect (fallback/minimal):**
   - broad language coverage with smaller per-language feature surface;
   - line/regex-based, no syntax tree;
   - uses GPUI's Syntect backend mapping TextMate scopes to `HighlightTheme` semantic names, not Syntect theme colors.
3. If neither feature is enabled:
   - code is unstyled but functional; no crash; inline code chrome still works.

Rules:

- Never call Mordant's highlighter for live GPUI text; it outputs HTML.
- For export/HTML and Mermaid theme derivation, use Mordant/Syntect with the shared palette.
- Unknown language / detection failure: plain code text, no aggressive heuristics that change user-visible language unexpectedly; optional content-based detection only when explicitly configured.
- Code block highlighter state should follow block identity so streaming append only reparses/highlights the active block.
- Test themes against representative snippets for both Tree-sitter and Syntect; colors are palette-consistent, not necessarily token-boundary-identical.

---

## 9. Markdown feature support matrix

### 9.1 First chat iteration

| Feature | Parser/extension | Native representation | Status |
|---|---|---|---|
| Core CommonMark | Mordant default | GPUI blocks/inlines | Implemented (Phase 2) |
| GFM tables | `parser::gfm` | Table block/cells | Implemented (Phase 2) |
| GFM task lists | `parser::gfm` | list + checkbox metadata/action | Implemented (Phase 2) |
| GFM strikethrough | `parser::gfm` | inline strikethrough mark | Implemented (Phase 2) |
| GFM linkify/autolink | explicit `GfmOptions` policy | link nodes | Implemented; defaults off, opt-in restricted to `http`/`https`/`mailto` |
| Footnotes | `footnote_parser_extension` | native refs/definitions | Implemented (Phase 2/3) |
| YAML frontmatter | `meta_parser_extension` | opaque `frontmatter` extension + native card | Implemented (Phase 2/3); closed candidate at byte 0 only; keyboard-accessible Show all/Source disclosure and labels implemented |
| Math (inline/block) | `math` feature + parser extension; MathML | opaque nodes + native GPUI layout | Implemented (Phase 3); literal-TeX fallback; async conversion via shared `katex-rs` context, 16 KiB TeX / 256 KiB MathML caps, bounded LRU layout cache |
| Raw HTML | policy | literal text by default; opaque `html.*` nodes when enabled, never executed | Implemented (Phase 2) |
| Images | core | native image loading with shared `MediaPolicy` resolver | Implemented (Phase 2/3) |
| Links | core | GPUI link handling with shared `MediaPolicy` | Implemented (Phase 2/3) |
| Inline code | core | GPUI `CodeSpan` + shared `TextViewStyle` | Implemented (Phase 2/3) |
| Fenced/indented code | core | GPUI `CodeBlock` + copy + highlighter | Implemented (Phase 2/3) |
| Mermaid fences | not diagram extension in parser; stays `CodeBlock` lang `mermaid` | lazy SVG card | Implemented (Phase 4); raster fallback deferred |

### 9.2 Deferred features

Add only when a concrete workflow needs them:

- definition lists (`definition-list` feature);
- fenced divs (`fenced-div` feature);
- alerts/callouts (custom extension or adapted from Scrim/rushdown-alert idea);
- sub/superscript (`~`, `^`, etc.);
- emoji shortcodes (`emoji` feature);
- link attributes (`link-attributes` feature; sanitize allowed attributes aggressively);
- wiki links / custom marks / callouts beyond alerts;
- Mermaid source features beyond the `mermaid-rs-renderer` supported subset (show clear fallback if unsupported).

### 9.3 Frontmatter details

- Parse via Mordant `meta` feature.
- Do not display raw YAML unless user toggles source mode; show native metadata card (collapsed by default in chat, expanded/compact in viewer).
- Preserve exact source range for copy/source editing.
- Invalid/unclosed frontmatter must remain readable; test unclosed delimiters and `---` thematic breaks that are not frontmatter.
- In chat messages, frontmatter is often absent; if present, render a compact card with option to view source.

### 9.4 Footnotes details

- Map references and definitions to native GPUI elements with stable IDs.
- Keep source ranges for both refs and definitions.
- Whole-document parse semantics for append (see section 6.1).
- Test duplicate labels, numeric labels, nested blocks inside definitions, references before definitions, footnote inside chat stream, missing definitions, backlinks.
- Footnote interactions (click ref scrolls to definition) can reuse GPUI link/scroll machinery and be phase-later if not required in MVP.

### 9.5 Math details

- Enable Mordant `math` feature in parser and `math` rendering helper.
- Rendering pipeline:
  - `mordant::math::render_math(tex, display, "mathml")` → MathML string (implemented via direct shared `katex-rs` `render_to_string` instead, see implemented state);
  - parse with `roxmltree` (or equivalent safe XML parser);
  - inspect for `merror`; if error, render literal TeX with a subtle error indicator;
  - lay out supported MathML nodes as native GPUI elements (adapt Scrim's layout approach, but tune to Lace typography/theme).
- Support inline `$...$`, display `$$...$$` and math code fences if Mordant emits them.
- Verified in Mordant 0.12: `MathParserOptions::default()` enables both inline and display math; for inline math it rejects a space immediately after the opening `$` and a space immediately before the closing `$`. `$5 and $10` therefore remains ordinary text under the default space guards. Add explicit tests for:
  - `$5 and $10` currency prose;
  - `$5 and $10.`, `$5 and$10`, `$5` alone, escaped `\$5 and \$10`;
  - opening/closing delimiter edge spacing and multiline display math.
  If an adjacent-digit or non-space currency false positive is found, do not silently fork Mordant behavior; document it, gate with a parser/options decision or a Lace pre-check, and add regression tests.
- Test streaming split inside `$...$`, `$$...$$`, escaped dollars, currency prose, malformed TeX and unsupported MathML constructs.
- No KaTeX JavaScript/CSS injection in native GPUI.
- Cache MathML conversion/native layout for stable blocks if profiling shows benefit; key by TeX + display flag + typography size + color/theme.

### 9.6 Raw HTML and URL policy

For LLM/untrusted output default:

- `raw_html: false`; show raw HTML source as literal text (GPUI itself already renders inline HTML-related nodes only through its own native parsing; for Mordant backend, disable raw HTML interpretation or escape it).
- Links: allow standard safe schemes (`https`, `http`, `mailto`, internal `#fragment` etc. as policy); block script/data/javascript/file schemes unless explicitly trusted.
- Images: resolver hook in `TextView`; block or constrain network/file/data URLs according to app policy; never allow arbitrary local filesystem reads from model output.
- No external script execution, webview, DOMParser, DOMPurify or browser dependency.
- Provide an explicit trusted-document mode for local viewer use if raw HTML/unsafe links are desired; keep it off for chat by default.

---

## 10. LLM chat and harness surfaces

### 10.1 Message composition

Model each assistant/user message as an ordered list of segments:

```text
Message
 ├─ NativeSegment::Thinking { ... }
 ├─ MarkdownSegment { source, range_in_message, ... }
 ├─ NativeSegment::ToolCall { ... }
 ├─ NativeSegment::Diff { ... }
 ├─ NativeSegment::Attachment { ... }
 ├─ NativeSegment::StatusChip { ... }
 └─ MarkdownSegment { ... }
```

Rules:

- Standard Markdown segments are parsed by `TextViewState` (chosen backend).
- Chat-specific blocks are native GPUI views with their own state/interaction/accessibility; they are never encoded as custom fences or parsed from model output.
- Segment boundaries are explicit in the chat state layer; source offsets are maintained for selection/copy and for any source-mode view.
- Each message can own one state per Markdown segment, or one state per message when contiguous prose; avoid reparsing earlier messages on streaming appends.
- Viewer can reuse the same `MarkdownView` with a document segment containing the whole source.

### 10.2 Streaming behavior

- Use `TextViewState::push_str` or prefix-extending `set_text` for streamed Markdown deltas.
- Coalescing and last-block reparse come from GPUI; no parallel parser cache initially.
- During streaming:
  - plain prose and open fences update without stealing selection or jumping scroll unexpectedly (follow GPUI's existing motion/fade policies, tune chat-specific scroll-follow policy);
  - incomplete emphasis/links/math show readable partial text;
  - Mermaid blocks show highlighted source until the fence closes;
  - frontmatter shows only when complete/policy says so;
  - math conversion runs only when a math node is parsed and stable enough; if conversion fails briefly during streaming, show literal TeX rather than flashing errors.
- If measured need arises (profiling), add debouncing at the UI publish layer or increase coalescing window; do not fork the parser loop without data.
- Long histories:
  - virtualize at message list level;
  - keep completed messages' `TextViewState` stable and immutable;
  - only active streaming message reparses;
  - cap/fallback huge messages gracefully.
- Copy/selection:
  - copy works while streaming and at completion;
  - source copy reconstructs original Markdown including block prefixes;
  - code block copy copies exact code block body; plain/markdown selection modes tested.

### 10.3 Harness/headless APIs

- `lace-markdown` can expose pure parse/export helpers for harness/CLI/back-end use:
  - parse source with backend options into a headless AST/outline if needed;
  - HTML export via Mordant with configured engines and generated Syntect theme;
  - optional lint/fix/chunker features behind separate cargo features.
- Export must apply the same security/raw HTML policy and theme mapping.
- Use `LineBreakStrategy` for CJK export as appropriate; native GPUI does not use it.
- Headless APIs must not require GPUI; encoded in `lace-markdown` pure crate.

---

## 11. Mermaid diagrams

### 11.1 Why two stages

- Mordant diagram feature normally turns mermaid code fences into `Diagram` AST nodes via `diagram_parser_extension`.
- Lace's parser must **not** register that extension, so Mermaid remains a normal `CodeBlock` with language `"mermaid"`.
- This preserves streaming, selection, copy and source maps; no synchronous rendering in parse; invalid/streaming diagrams simply stay source code.
- Only after a fence is closed or sufficiently stable does `lace-markdown-gpui::diagram` render it asynchronously.

### 11.2 Rendering API

Mordant 0.12's diagram feature already has the key capabilities:

- depends on `mermaid-rs-renderer` 0.3 (`0.3.1` in lockfile), `default-features = false`;
- `mermaid_rs_renderer::render_with_options` returns standalone `<svg xmlns="http://www.w3.org/2000/svg" ... viewBox="...">...</svg>` strings;
- `RenderOptions.theme` is a fully configurable `mermaid_rs_renderer::theme::Theme` with fields for background, primary/secondary/tertiary colors, text/border/line colors, sequence colors, git/pie palettes, font family/size;
- SVG uses standard vector shapes/text/`<tspan>`, no browser DOM or `foreignObject`;
- Mordant's `mermaid_theme::derive_mermaid_theme(&syntect::Theme)` derives an `rs_theme` from a Syntect code theme;
- Mordant's public HTML API wraps SVG in `<div class="mermaid">…</div>`; it does not currently expose a bare SVG function.

Implementation choice:

1. Add `mordant::diagram::render_mermaid_svg(source, theme) -> Result<String, String>` (or equivalent) on `dev_gpui`, **not** in `mordant::mermaid_theme`.
   - Put the entry point in `mordant::diagram` so consumers have one obvious rendering API alongside the other diagram code.
   - Accept Mermaid source plus a theme input that does not leak internal renderer types: either a `syntect::Theme` (derived inside Mordant), a minimal `MermaidThemeSpec`, or a thin `#[non_exhaustive]` wrapper around the renderer theme.
   - Keep `mermaid_rs_renderer::theme::Theme` internal to Mordant (or hidden behind the non-exhaustive wrapper) so future `mermaid-rs-renderer` upgrades are not breaking changes for Lace.
   - Calls existing theme resolution + `render_with_options` and returns bare SVG or a structured error. No HTML wrapper required.
2. `lace-markdown::mermaid`:
   - owns a minimal Lace-side `MermaidThemeSpec` (or passes a `syntect::Theme`) and builds the Syntect theme from Lace `SyntaxPalette`;
   - calls `mordant::diagram::render_mermaid_svg`, exposing pure, testable SVG rendering with Lace theme colors;
   - does not re-export or name `mermaid_rs_renderer` types in its public API.
3. Note on Cargo boundaries: enabling `mordant`'s `diagram` feature still compiles `mermaid-rs-renderer` (and Syntect) into the `mordant` package. That is expected for the opt-in diagram/export feature builds; the interactive parse path still never registers `diagram_parser_extension`. If the helper is not accepted into Mordant, `lace-markdown` may directly depend on `mermaid-rs-renderer = { version = "0.3", default-features = false }` and use Mordant's `mermaid_theme` derivation behind the same Lace-owned wrapper.

### 11.3 Async lazy rendering in GPUI

- Feature: `mordant-diagram`.
- Detect `CodeBlock` with language `"mermaid"` and a closed fence (or after block completion/debounce).
- Render on background executor (mermaid renderer is synchronous CPU work; never block UI thread).
- Cache key:
  - Mermaid source hash;
  - diagram theme hash/theme revision (includes overrides/modern theme/font settings);
  - layout/font settings;
  - renderer version/schema version.
- Cache value: SVG string and optionally GPUI `Image` handle / metadata.
- Use generation counters to drop stale results if source/theme changed.
- Bounds:
  - cap input size and node count/time if renderer exposes limits;
  - do not run unbounded concurrent diagram renders; queue/limit background jobs;
  - handle panic/error as source fallback with error badge.
- Theme change (`skin::publish`) updates revision → cache entries invalidate and diagrams re-render lazily.
- Memory: bounded LRU or per-message cache; clear on message removal.

### 11.4 Display in GPUI

Preferred:

```rust
let image = Arc::new(gpui::Image::from_bytes(
    gpui::ImageFormat::Svg,
    svg.into_bytes(),
));
img(image)
```

- GPUI's SVG path rasterizes at window scale factor using `usvg`/`resvg` internally; HiDPI scales crisply.
- Keep natural aspect ratio; constrain max width/height; allow click/toggle to full size if useful.

Fallback (only if QA finds an SVG construct GPUI's SVG path mishandles):

- Feature `mordant-diagram-raster`.
- Parse SVG with `usvg`/`resvg` and render to `tiny_skia::Pixmap` at `window.scale_factor()`, convert to GPUI `RenderImage`/RGBA.
- Add `resvg`/`tiny-skia` dependencies only in this feature; do not make default path carry them solely for Mermaid.

### 11.5 UX

- While source is streaming: highlighted mermaid code block (no half-diagram flicker).
- Once rendered: diagram card with:
  - `Diagram / Source` toggle via `code_block_actions`;
  - `Copy` copying original Mermaid source;
  - optional fullscreen/zoom later.
- Invalid Mermaid: highlighted code + subtle inline error badge; no crash/blank block.
- Very large diagrams: show source fallback or capped preview.
- Accessibility: diagram has text alternative/accessible label; source always available.
- Mermaid's own theme names/presets are not required; Lace theme-derived colors are canonical. If `mermaid_rs_renderer` theme derivation lacks some palette nuance, document and tune via `Theme` fields.

**Implemented state (Phase 4):** `lace-markdown` feature `mermaid` provides pure `render_svg`/`render_svg_with_options` over published Mordant 0.13's `mordant::diagram::render_mermaid_svg` (with Lace's Syntect bridge), with `MermaidError`/source-size bounds and no direct `mermaid-rs-renderer` dependency. GPUI cards (`mordant-diagram`) use direct `ImageFormat::Svg`, a bounded LRU cache keyed by source/palette/schema version storing one shared per-key outcome+`Arc<Image>` payload (`Arc<RenderedDiagram>`, byte-accounted including outcome and image), `CodeBlock::fence_closed()` with a container-aware fallback for nested quote/list fences, a bounded pending queue (`MAX_PENDING_DIAGRAM_RENDERS = 64`) with per-entity coalescing, at most 2 worker tasks, dead/superseded request dropping, pre-enqueue source-size checks, per-result SVG (`MAX_DIAGRAM_SVG_BYTES = 2 MiB`) and error-message (`MAX_DIAGRAM_ERROR_BYTES = 1 KiB`) caps, generation guards, Diagram/Source toggle (click-tested), copy and inline error fallback; open/streaming/invalid fences stay highlighted source. No diagram parser extension is registered in the live parser. `mordant-diagram-raster` remains deferred; live cards retain their current shared payload until replaced/dropped or GPUI drops keyed state.

---

## 12. Math rendering details

- Feature: part of first iteration; requires Mordant `math` feature on parser and `lace-markdown-gpui`.
- Inline and block math are opaque extension nodes/inlines in the GPUI document with their original TeX source.
- Renderer:
  - call `mordant::math::render_math(tex, display, "mathml")` (implemented via direct shared `katex-rs` `render_to_string` instead, see below);
  - parse MathML safely with `roxmltree`;
  - detect `<merror>` or unsupported structure → fallback literal TeX;
  - lay out common MathML constructs (mi/mn/mo/mrow/msup/msub/msubsup/mfrac/msqrt/mroot/mtable/mtr/mtd/mtext etc.) natively in GPUI, borrowing Scrim's tested mapping where helpful and adapting typography to Lace.
- Source ranges cover full `$...$`/`$$...$$`/math fence for selection/copy/source.
- Cache conversion/layout keyed by `(tex, display, font size/typography revision, color/theme revision)` if needed.
- Streaming incomplete math:
  - while delimiters are incomplete, keep literal text or partial math without error bubbles;
  - once parsed as math node and stable, render; if parse fails show readable TeX with subtle marker.
- No HTML/CSS/KaTeX JS injection into GPUI.
- Tests: fractions, roots, sub/superscript, matrices, accents, operators, CJK text in math, escaped dollars, `$5 and $10` non-math prose, malformed TeX, `merror`, big formulas.

**Implemented state (Phase 3):** inline `$...$` and display `$$...$$` become opaque `math.inline`/`math.block` extension nodes with source ranges including delimiters. `lace-markdown-gpui::math` converts TeX on GPUI background tasks through a Lace-owned shared `KatexContext` + uncached `katex-rs` `render_to_string` (same 0.4.1 engine already locked via Mordant, avoiding published Mordant's unbounded cache), a bounded keyed scheduler (`MAX_PENDING_MATH_CONVERSIONS = 64`, `MAX_CONCURRENT_MATH_CONVERSIONS = 2`, identical requests coalesced, dead/superseded waiters dropped before conversion), 16 KiB TeX and 256 KiB MathML caps, panic protection, `roxmltree` validation (rejects `<merror>` and unsupported elements), a bounded validated single-parse owned layout-model LRU (128 entries / 4 MiB), typography/colors applied at element build time, generation-guarded async results, plain literal TeX while pending, and a subtle marker only on completed errors; live nodes retain their own model outside the LRU while displayed. Tests cover `$5 and $10`, escaped dollars, malformed input, caps, cache/scheduler bounds and validation. No HTML/CSS/JS injection; Mordant 0.13's math HTML extensions remain unbounded, so Lace retains its bounded renderer (TODO delegates to an uncached/bounded Mordant API if published).

---

## 13. Performance and robustness

- Parsing:
  - run in GPUI background parse task;
  - reuse existing coalescing/block reuse;
  - measure Mordant full parse vs tail parse on representative chat chunks and large documents;
  - verify `source_len_hint` and parsed document allocation behavior.
- Highlighting:
  - Tree-sitter incremental per code block; Syntect line-based fallback;
  - no highlight work in render loop beyond cached style ranges.
- Source spans:
  - avoid quadratic scans; one or two linear passes over AST/source;
  - cache line start offsets for byte↔line lookup if needed.
- Diagrams/math:
  - async/background, cached, bounded concurrency and input size;
  - never block frame rendering.
- Robustness:
  - `catch_unwind` around third-party parse/conversion (Mordant, MathML, Mermaid SVG where practical);
  - graceful plain-text fallback on parser failure/panic;
  - handle invalid UTF-8 boundaries safely (source is Rust `str`);
  - test deeply nested lists/quotes, huge fences, malformed tables, repeated theme switches, rapid streaming, window resize and scroll anchoring.
- Memory:
  - avoid cloning full source unnecessarily;
  - bounded caches for diagram/math/theme conversions;
  - per-message state cleanup on conversation deletion.

---

## 14. Security and privacy

- Treat LLM output as untrusted Markdown.
- Default raw HTML policy: literal text, no HTML execution/rendering.
- No embedded browser, webview, JavaScript, CDN Mermaid, external KaTeX scripts or remote diagram renderer.
- Link protocol allowlist; block `javascript:`, `data:` (except explicitly safe image policy), `file:`, etc.
- Image loading through GPUI resolver with app policy; no arbitrary local file access from model output.
- Mermaid rendered locally by pure-Rust renderer; no remote fetches.
- Math rendered locally from MathML; no script execution.
- Limit resource consumption:
  - max input length for diagrams/math;
  - background render timeouts/cancellation if feasible;
  - bounded cache sizes and render queue;
  - guard deep nesting in parser/renderers.
- Export follows same raw HTML/URL policy; trusted local-document mode can opt in explicitly.

---

## 15. Testing strategy

**Status (2026-12-20):** tests are in place for Mordant conversion, source-spans/invariants and UTF-8/CRLF fixtures, streaming split points/guards plus an exhaustive public-state split probe, panic fallback, theme conversion/import and 37-preset contrast checks, pure export/harness policy, chunk reparsing, single-pass decoding and feature semantics, shared `MediaPolicy` composition and image callback/resource validation, keyed `MarkdownView` config identity, native chat segment and frontmatter disclosure accessibility, and pure/GPUI Mermaid/math cache/scheduler/fence/cap/error/toggle behavior. The CommonMark 0.31.2 (652) + GFM 0.29 extension (24) corpus passes with zero panics/fallback/span-invariant failures, the exhaustive ignored probe over all 15,470 char-boundary splits found 0 mismatches, and the 50 KB append-reparse benchmark passes (round-2 release run Mordant 56.65 ms vs native 88.13 ms, 0.643x, −35.7%). Still open before promotion: feature-matrix CI jobs, isolated highlighter-choice/token-color snapshots, broader math UI fixtures, and an integrated viewer/chat demo. See Phase 5 and section 19.

### 15.1 Unit and integration layers

1. **`gpui-base` Mordant adapter tests**
   - block/inline mapping for all supported nodes;
   - source span invariants for fixtures including Unicode/CJK/emoji, CRLF/LF, tabs, nested lists/quotes, tables, code spans, links, footnotes, frontmatter, math (`$5 and $10` currency prose, escaped dollars, adjacent digits), raw HTML;
   - selection/copy-as-Markdown/plain/source and hit-testing regression tests;
   - append/streaming split-point tests:
     - every byte/char boundary across representative Markdown;
     - open/closed fences, list/blockquote lazy continuation, setext underline, table delimiter, link reference definitions, footnotes, frontmatter, math, CRLF;
   - panic/fallback tests;
   - parity tests for common Markdown subset against `markdown-rs`.

2. **CommonMark/GFM corpus**
   - run relevant CommonMark 0.31.2 / GFM fixtures through Mordant backend conversion without panic/span errors;
   - compare visible text and structure where GPUI's model is equivalent; document intentional differences.

3. **Streaming tests**
   - feed sample chat responses one character/line/chunk at a time;
   - assert final document equals full parse;
   - assert no panic, no stale block duplication, selection/copy stays correct;
   - measure reparse counts/performance and validate fast path vs whole-parse triggers.

4. **Theme tests**
   - Lace palette derivation for all 37 curated themes, light/dark, contrast checks;
   - `HighlightTheme → SyntaxPalette → HighlightTheme` lossless round-trip;
   - `SyntaxPalette → Syntect Theme → HighlightTheme/palette` supported-field preservation;
   - conversion warnings for lossy imports (weights, backgrounds, enum/variant/constructor fallbacks);
   - generated Syntect scope behavior on probe corpus (Rust, JSON, TOML, YAML, Markdown, Python, shell);
   - snapshot tests of semantic token colors for representative snippets through GPUI highlighter and Mordant HTML highlighter;
   - theme switch updates GPUI highlight theme and invalidates diagram cache.

5. **Feature-matrix CI**
   - minimal root build (no mordant feature);
   - `mordant` only;
   - dedicated `mordant-syntect` **without** `mordant-tree-sitter` (exercises Syntect fallback and proves it is not skipped by feature unification);
   - `mordant-tree-sitter` with the explicit core language set (no all-language feature);
   - `--all-features` job explicitly asserts **Tree-sitter wins over Syntect** when both are active;
   - `mordant-diagram`;
   - `mordant-diagram-raster`;
   - `mordant-export`;
   - `mordant-harness`;
   - enable/disable feature combinations with both `gpui-fast` and `gpui-pre` as applicable.

6. **GPUI UI/golden tests**
   - `TextView` rendering of headings, lists, tables, quotes, inline/fenced code, footnotes, frontmatter, math;
   - selection/copy/hit-testing with multi-byte text;
   - code block copy/toggle;
   - Mermaid source → diagram toggle, theme switch, error fallback;
   - scroll anchoring during streaming and block reuse;
   - accessibility labels for custom blocks/diagrams/math.

7. **Performance benchmarks**
   - parse time for large docs and streamed chat lengths;
   - append reparse cost;
   - span conversion cost;
   - highlight first-paint/latency;
   - Mermaid render time/caching behavior;
   - memory for long message histories.

### 15.2 Scrim test reuse

Port/adapt Scrim fixtures selectively where they test useful behavior:

- source map / line range snapshots;
- math layout mapping;
- extension edge cases;
- block caching scenarios.

Do not treat Scrim snapshots or HTML output as Lace's authoritative baseline. Lace tests define expected behavior; note origin in test comments and adapt to Mordant 0.12 (`InlineChars`, `html::Options` defaults, Lace themes).

---

## 16. Phased implementation plan

### Phase 0 — Baseline and branches (done)

- Created `dev_mordant` in Lace-gpui and `dev_gpui` in Mordant based on `v0.12.0`.
- Reviewed Mordant 0.12 and `rushdown` v0.20.
- Documented architecture decisions in this plan and committed it on `dev_mordant`.
- Consolidated on the canonical Mordant clone at `D:\User\Documents\Python\mordant`; the accidental duplicate `Rust\mordant` clone was removed.

**Exit:** branches exist, plan is committed as Phase 0 baseline, and Mordant working clone is persistent.

### Phase 1 — Theme bridge and Mordant theme APIs (done)

Deliverables:

- `crates/lace-markdown` theme module:
  - `SyntaxPalette`;
  - semantic ↔ TextMate mapping;
  - GPUI/Zed highlight theme conversion;
  - Syntect theme conversion;
  - inverse import conversion + `ConversionReport`;
  - tests and fixtures.
- `dev_gpui`: `highlighter::register_syntect_theme` API + tests.
- Lace `src/syntax.rs`: derive palette from `Tokens`; install `HighlightTheme` in `skin::publish`.
- Imported Zed/VSCode/`.tmTheme` palettes are accepted as **session-only overrides** (in-memory override struct) in Phase 1; no `ThemeSpec`/`ThemeOverrides` JSON schema migration yet.
- Shared `TextViewStyle` code styling helper plan/initial implementation.
- All 37 curated themes contrast/visual tests.

**Status:** implemented; the `dev_gpui` helper is now published in Mordant 0.13.0. `lace-markdown` import/conversion APIs and `src/syntax.rs` derivation/install are in place, with tests across all 37 presets. Export registers prebuilt Syntect themes directly with Mordant 0.13's `register_syntect_theme`. Imported overrides remain in-memory/session-only.

**Exit:** Lace theme switch updates GPUI `HighlightTheme`; a generated Syntect theme registered in Mordant highlights representative code with consistent palette; conversion warnings exist for imported themes.

### Phase 2 — Mordant backend in `patches/gpui-base` (done)

Deliverables:

- backend dispatch seam + optional `mordant` dependency/feature;
- `MordantOptions`, `TextView`/`TextViewState` constructors;
- Mordant parser construction for core + GFM + footnotes + frontmatter (+ math wiring behind feature);
- AST → `ParsedDocument` conversion for supported blocks/inlines;
- complete source-range pass + invariants;
- streaming append dispatch, `parses_whole` rules and tests;
- backend-neutral opaque block/inline hook + fallback behavior;
- panic fallback;
- unit tests and parity/span/streaming test suite.

**Status:** implemented in `patches/gpui-base` (`MarkdownBackend`, `MordantOptions`, `TextView`/`TextViewState` constructors, `format/mordant.rs`, `document.rs` guards, `markdown_ext.rs` extension registry, `CodeBlock::fence_closed`, `code_block_renderer`/`CodeBlockRenderContext`, panic fallback). Review fixes added absolute-offset-0 frontmatter detection, closed-frontmatter splice guard, HTML append routing, native footnote whole-parse retention, and fenced/setext/table source ranges. Round-2 fixes add whole-document parse when a Mordant append has no reusable last-block span (preserving leading indentation), whole parse for raw-HTML boundary changes and list-boundary merges, memoized nested-list fence ancestor offsets, and LF/CRLF-only frontmatter scanning (bare CR stays ordinary text). `markdown-rs` remains the default and unchanged.

**Exit:** native `TextView` renders a Markdown document with Mordant as backend; selection, copy, hit-testing, source ranges, and streaming append work; `markdown-rs` default path has no regressions.

### Phase 3 — GPUI Markdown/chat surface and first feature set (done; default promotion still open)

Deliverables:

- `lace-markdown-gpui`:
  - `MarkdownView` builder with backend/config/theme/options;
  - `ChatMarkdown` message/segment model and streaming wrapper;
  - shared code style/actions/copy;
  - native extension renderers for frontmatter and math;
  - footnote rendering;
  - image/link policy hooks;
- math module (`MathML → GPUI`), adapted/improved from Scrim;
- highlighter feature wiring:
  - Tree-sitter preferred/default for desktop with the explicit core language set (no all-language dependency by default);
  - Syntect fallback build tested without Tree-sitter;
- root feature gates and re-exports;
- chat streaming UX tests and golden tests;
- docs for `MarkdownView`/`ChatMarkdown` API.

**Status:** implemented (`MarkdownView`, `ChatMarkdown`/`ChatMessage`/`ChatSegment`/`NativeSegment`, shared code styling/actions/copy, frontmatter/math renderers, native MathML layout, shared `MediaPolicy` composition, keyed view config identity, native segment accessibility, async bounded math conversion/cache; root features `mordant`, `mordant-syntect`, `mordant-tree-sitter`). Round-2 fixes add filtered image callback validation (inputs rejected before invocation; structured returned resources validated; opaque payloads callback-owned), a bounded keyed math scheduler with identical-request coalescing and live-retention documentation, and shared per-key Mermaid outcome/`Arc<Image>` payloads with SVG/error caps. The CommonMark/GFM corpus and 50 KB append-reparse benchmark now pass; feature-matrix CI is still not committed and promotion of Mordant to default remains an explicit open decision (currently opt-in, so `markdown-rs` remains default).

**Exit:** viewer and a streamed LLM chat pane run on the Mordant backend with core + GFM + footnotes + frontmatter + math, shared code styling and syntax themes; opt-in Mordant meets promotion criteria:
- parity suites pass and there are zero panics/span-invariant failures across the CommonMark/GFM fixture corpus;
- streaming split-point tests pass, including `tail_requires_whole_parse` cases and `$5 and $10` currency prose;
- selection/copy/hit-testing/source-range tests pass;
- **no >10% regression in append-reparse latency versus `markdown-rs` on a 50 KB streaming chat fixture**;
- acceptable highlight first-paint and memory behavior.

After those criteria are met, Mordant may become default for new viewer/chat surfaces by explicit decision.

### Phase 4 — Lazy Mermaid diagrams and export/harness (done; raster fallback deferred)

Deliverables:

- `dev_gpui`: add `render_mermaid_svg` in `mordant::diagram` + tests; keep renderer theme type internal or behind a thin non-exhaustive wrapper;
- `lace-markdown`:
  - Mermaid theme derivation from `SyntaxPalette`/Syntect behind a Lace-owned minimal `MermaidThemeSpec`;
  - bare SVG generation without exposing renderer types;
  - optional Mordant HTML export with theme registration, engine switches, CJK line-break strategies, raw HTML policy;
  - optional harness APIs (lint/chunker/outline) behind separate features;
- `lace-markdown-gpui::diagram`:
  - closed-block detection, async background rendering, cache/generation handling;
  - direct GPUI SVG display via `ImageFormat::Svg`;
  - optional raster fallback feature;
  - Diagram/Source toggle, copy, error fallback, theme-switch invalidation;
- docs and tests.

**Status:** implemented on the Lace side: pure `lace-markdown/mermaid` (`render_svg`, `render_svg_with_options`, `MermaidError`, bounds; backed by published Mordant 0.13 `mordant::diagram::render_mermaid_svg`), `html-export` (`render_html`, `HtmlExportOptions`, `RawHtmlPolicy`, `LineBreakStrategy`, shared `MediaPolicy` with single-pass decoding, palette-derived highlight/diagram themes, direct `register_syntect_theme` registration, Lace-owned bounded KaTeX math renderer, `MAX_REGISTERED_EXPORT_THEMES = 32` cap), `harness` (`outline` with one shared `LineIndex`, `lint`, `fix_lint`, AST/line-aware `chunk` with no `mordant/chunker` edge), and `mordant-diagram` GPUI cards with bounded cache/queue/concurrency, shared per-key outcome/image payloads and SVG/error caps, `CodeBlock::fence_closed()` nested-fence handling, generation guards and live-retention documentation. Lace uses Mordant 0.13's published `register_syntect_theme` and `render_mermaid_svg` directly; export still keeps its own small server-mode diagram HTML wrapper because Mordant 0.13 emits a stray closing `</div>`. `mordant-diagram-raster` is deferred; docs updated.

**Exit:** Mermaid blocks stream safely as code, render lazily to themed SVG, cache correctly, toggle to source, and survive errors/theme changes; export uses the same themes and options without affecting live native parsing.

### Phase 5 — Hardening, optional extensions, release (in progress)

Original deliverables:

- Add deferred extensions only as required (definition lists, fenced divs, alerts, sub/sup, emoji, link attributes, extra tree-sitter languages).
- If users need imported syntax overrides to persist across sessions, add them to Lace theme/override schema in this phase (session-only until then).
- Feature-matrix CI, benchmarks, accessibility audit, security review.
- Update `docs/ARCHITECTURE.md`, `docs/QUICKREF.md`, README, CHANGELOG and crate docs.
- Push `dev_mordant` and `dev_gpui` after API review/settle.
- Decide default promotion for new viewer/chat surfaces; record migration notes.

**Done so far:**

- Independent-review fixes (rounds 1 and 2) for streaming/frontmatter and leading-indent loss, HTML/raw-HTML append routing and list merges, memoized fence ancestor offsets, source ranges (including all 9 CommonMark span gaps), AST/line-aware chunk ranges, single-pass headless decoding and footnote fragment policy, export/harness policy and feature semantics, shared URL policy and image callback/resource validation, keyed `MarkdownView` config identity, native chat segment and frontmatter disclosure accessibility, root headless feature decoupling and chunker feature isolation, bounded export theme registration (`MAX_REGISTERED_EXPORT_THEMES = 32`), Lace-owned bounded export math, async bounded math scheduling/cache/retention, bounded Mermaid queue/cache/shared payloads and caps, and task-list whole-parse trigger optimization (details in section 19).
- CommonMark 0.31.2 (652) + GFM 0.29 extension (24) corpus passes with zero panics/fallback/span-invariant failures; exhaustive public-state probe over all 15,470 char-boundary splits of the 652 examples found 0 mismatches; release 50 KB append-reparse benchmark passes (Mordant 56.65 ms vs native 88.13 ms, 0.643x, −35.7%; per-append 0.750x, 4 full parses vs 99 baseline).
- Documentation updated: `README.md`, `docs/ARCHITECTURE.md`, `docs/QUICKREF.md`, `CHANGELOG.md` and this plan.
- Root `mordant-export`/`mordant-harness` build without GPUI or a backend; feature combinations checked manually.
- Mordant 0.13.0 published and adopted: Lace upgraded its `mordant` dependencies/lockfiles to 0.13.0, registers export themes directly via `register_syntect_theme` (`.tmTheme` XML serialization/registration shim and direct `mermaid-rs-renderer` dependency removed), and renders pure/export Mermaid SVG through `render_mermaid_svg`.

**Remaining:**

- Feature-matrix CI jobs (minimal, `mordant`, `mordant-syntect` without Tree-sitter, `mordant-tree-sitter`, both enabled asserting Tree-sitter wins, `mordant-diagram`, `mordant-export`, `mordant-harness`, both backends); no CI workflow is committed yet.
- Upstream Mordant follow-ups: add a bounded/removable theme registry API; fix the server/hybrid diagram HTML renderer stray closing `</div>` so Lace can drop its wrapper; optionally expose uncached/bounded math conversion. Lace's `.tmTheme` and direct Mermaid-renderer shims are already removed.
- Additional hardening coverage: isolated highlighter-choice/token-color snapshots under Tree-sitter vs Syntect, broader math UI fixtures, optional integrated viewer/chat demo and Theme Studio Markdown pane.
- Deferred/optional: persistent imported syntax-override schema, deferred Markdown extensions and extra grammars, resvg/raster fallback. Decide default promotion (remains opt-in until explicitly approved; default `markdown-rs`).
- Push `dev_mordant` and `dev_gpui` after API review/settle; record migration notes if promotion is later approved.
- Documented runtime limits to revisit with upstream APIs: export palettes already registered remain in Mordant 0.13's process-global registry despite the 32-palette Lace cap; live math/diagram nodes and cards retain their current payload outside bounded caches until replaced/dropped; opaque custom/preloaded image payloads are callback-owned; export math uses a per-request bounded 64-entry FIFO cache; Mordant 0.13's math HTML extensions remain unbounded so Lace keeps its own bounded renderers.

---

## 17. File/module change map

### Lace-gpui root

| Path | Change |
|---|---|
| `Cargo.toml` | Manage features/dependencies for `lace-markdown`, `lace-markdown-gpui`, Mordant backend and highlighter/diagram options |
| `src/lib.rs` | Declare feature-gated modules and re-exports |
| `src/syntax.rs` | New: `Tokens → SyntaxPalette`, contrast checks, theme installation |
| `src/skin.rs` | Install syntax theme/highlight theme from resolved recipe; syntax revision |
| `src/theme_json.rs` / `src/overrides.rs` | Optional syntax override persistence/import policy |
| `crates/lace-markdown/**` | New pure crate: config, theme bridge, export, Mermaid SVG helper |
| `crates/lace-markdown-gpui/**` | New GPUI crate: view/chat/code/math/extension/diagram |
| `patches/gpui-base/Cargo.toml` | Optional `mordant` feature and minimal feature-gated deps |
| `patches/gpui-base/src/text/format/mod.rs` | Backend dispatch |
| `patches/gpui-base/src/text/format/mordant.rs` | New Mordant AST → GPUI document + spans |
| `patches/gpui-base/src/text/format/markdown.rs` | Keep existing parser; share helpers where safe |
| `patches/gpui-base/src/text/document.rs` | Backend-neutral metadata / whole-parse flag |
| `patches/gpui-base/src/text/state.rs` | Backend field/dispatch in parse_content and streaming |
| `patches/gpui-base/src/text/text_view.rs` | `markdown_with_backend`/Mordant builder APIs |
| `patches/gpui-base/src/text/markdown_ext.rs` | Backend-neutral extension hooks if needed |
| `patches/gpui-base/src/text/node.rs` | Generic extension block/inline representation if needed |
| `docs/plans/mordant-markdown-integration.md` | This plan |
| `docs/ARCHITECTURE.md`, `docs/QUICKREF.md`, `README.md`, `CHANGELOG.md` | Document architecture, API and release history in later phases |
| `examples/` / `theme-studio` | Optional sample Markdown viewer/chat demo and theme check surfaces |

### Mordant (`dev_gpui`)

| Path | Change |
|---|---|
| `src/highlighter.rs` | Public `register_syntect_theme` (or equivalent) + tests |
| `src/diagram.rs` | Public `render_mermaid_svg` entry point in `mordant::diagram` + tests |
| `src/mermaid_theme.rs` | Existing Mermaid theme derivation; keep renderer theme type internal or behind a thin non-exhaustive wrapper |
| `tests/...` | Theme registration, SVG output/error tests |

**Implemented layout:** matches the targets above plus `crates/lace-markdown/src/{policy,source,harness}.rs`, `crates/lace-markdown/tests/{export,harness}.rs`, `crates/lace-markdown-gpui/src/{chat,code,diagram,extension,math,theme,view}.rs`, and `patches/gpui-base/src/text/{format/mordant_tests,mordant_state_tests}.rs`. Root `Cargo.toml` enables `mordant`, `mordant-syntect`, `mordant-tree-sitter`, `mordant-diagram`, `mordant-export`, `mordant-harness`; `mordant-tree-sitter-languages` and `mordant-diagram-raster` are not implemented.

### Optional future Mordant extensions

If deferred features are added:

- add parser/renderer/extension modules with `InlineChars` implementations as required;
- keep each extension behind its own Cargo feature;
- do not make the GPUI parser depend on HTML-only engines unless that feature is selected;
- add Lace span/copy tests for every new inline extension.

---

## 18. Risks and mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Mordant AST has incomplete end spans | Selection/copy/hit-testing misalign | Dedicated linear span pass; invariant checks; Unicode/CRLF/prefix fixtures; debug assertions |
| Streaming append fast path invalidates earlier blocks | Stale references/headings/diagrams | Conservative `parses_whole` rules; split-point tests; whole-parse fallback for refs/footnotes/custom cross-block constructs |
| GPUI `MarkdownExtensions` tied to mdast | Frontmatter/math/custom blocks hard to render | Backend-neutral opaque block/inline hooks + native renderer registry; avoid mdast types in new API |
| Patch maintenance against gpui-base updates | Merge conflicts/regressions | Minimal feature-gated seam; isolate adapter in one module; tests; upstream-friendly API |
| Highlighter scope mapping diverges between Tree-sitter/Syntect/Mordant | Colors look inconsistent | Single `SyntaxPalette`; shared fixtures; document approximate mapping; conversion warnings |
| Imported `.tmTheme`/VSCode theme conversion lossy | User surprise | Explicit `ConversionReport`; preserve supported fields; document fallback chains |
| MathML/KaTeX renders differently from browser | Visual mismatch | Native GPUI layout for supported constructs; literal TeX fallback; fixtures; no HTML/CSS injection |
| Mermaid renderer output quirks | Diagram missing/garbled | Pure Rust SVG support; GPUI SVG path; preserve source fallback; optional resvg raw fallback; error badge |
| Mermaid synchronous CPU cost on UI thread | Frame hitching | Background task, debounce, bounded queue, cancellation/generation guard, cache, input caps |
| Heavy Mordant default features inflate build | Slow compile/binary | `default-features = false`; strict feature matrix; diagram/export/harness separated |
| Raw HTML/links/images from LLM output unsafe | Security/privacy | Literal raw HTML default; protocol allowlist; resolver policy; no scripts/webviews |
| Theme cache stale after theme change | Wrong diagram/highlight colors | Theme/syntax revision in cache keys; invalidate on `skin::publish` |
| Scrim differences treated as spec | Wrong compatibility target | Lace tests define behavior; Scrim is reference only; adapt to Mordant 0.12 |

---

## 19. Resolved review decisions and remaining checkpoints

All Phase 0 open questions were resolved in the 2026-12-20 review. They are recorded here as binding implementation decisions; any change requires updating this plan.

| # | Topic | Decision |
|---|---|---|
| 1 | Persistent Mordant clone | Use the canonical Orca-registered clone at `D:\User\Documents\Python\mordant`; make all `dev_gpui` commits there/worktrees from it. Accidental `Rust\mordant` duplicate removed in Phase 0. |
| 2 | Tree-sitter language set | Default desktop build uses the explicit core set: `rust`, `json`, `toml`, `yaml`, `markdown`, `markdown_inline`, `bash`, `python`, `javascript`, `typescript`, `tsx`, `diff`, `html`, `css`. Do not include `tree-sitter-languages`/all-grammars in the default build; add selected languages as opt-in features. |
| 3 | First iteration math/emoji | Include Mordant `math` feature in the first parser/renderer build. Keep `emoji` deferred. |
| 4 | Imported syntax overrides | Zed/VSCode/`.tmTheme` palettes are **session-only overrides** initially (in-memory struct), so Phase 1 is not blocked on `ThemeSpec`/`ThemeOverrides` JSON schema changes. Persistence is Phase 5 if needed. |
| 5 | Promotion criteria for Mordant default | Opt-in through Phase 3. Promote only when parity suites pass, zero panics/span-invariant failures occur across CommonMark/GFM fixtures, streaming split-point and selection/copy/hit-test tests pass, and there is **no >10% regression in append-reparse latency versus `markdown-rs` on a 50 KB streaming chat fixture**, with acceptable highlight first-paint/memory. |
| 6 | Mermaid SVG API placement | Public `render_mermaid_svg` lives in **`mordant::diagram`**, not `mermaid_theme`. `mermaid_rs_renderer::theme::Theme` stays internal or behind a thin `#[non_exhaustive]` wrapper; Lace uses a minimal Lace-owned `MermaidThemeSpec` (or passes `syntect::Theme`) and never exposes renderer types in its public API. |
| 7 | Resvg fallback policy | Ship direct GPUI `ImageFormat::Svg` first. Only activate `mordant-diagram-raster` if QA finds concrete SVG rendering bugs (e.g., arrowheads, markers, font metrics). |
| 8 | Plan location and commit | Plan lives at `docs/plans/mordant-markdown-integration.md` and is committed on `dev_mordant` as the Phase 0 baseline. |

### Review checkpoints and status (2026-12-20)

- Before pushing `dev_gpui`: review the exact `register_syntect_theme` and `render_mermaid_svg` signatures and decide whether a thin non-exhaustive theme wrapper is needed in addition to `syntect::Theme` input.
  - **Resolved:** `register_syntect_theme(name, theme)` and `render_mermaid_svg(source, theme)` shipped in Mordant 0.13.0. Lace depends on 0.13.0 and calls both directly; no `.tmTheme`/direct-renderer shims remain. Lace still wraps server-mode export diagram HTML because Mordant 0.13's diagram HTML renderer emits a stray `</div>`; Mordant still has no theme-removal API.
- At the end of Phase 3: run the quantitative promotion benchmark and decide whether to flip the default for new viewer/chat surfaces.
  - **Status:** 50 KB append-reparse benchmark and 676-example CommonMark/GFM corpus now pass; default remains `markdown-rs` (opt-in) pending explicit promotion decision and feature-matrix CI.
- At the start of Phase 5: decide whether session-only imported syntax overrides need persistence.
  - **Decided/deferred:** imports remain in-memory/session-only; no `ThemeSpec`/`ThemeOverrides` syntax schema was added.
- Before release: verify feature-doc wording that Tree-sitter wins under `--all-features`, and that the dedicated Syntect-only CI job passes.
  - **Docs done; CI open:** README/ARCHITECTURE/QUICKREF/CHANGELOG state that Tree-sitter wins when both features are enabled; no CI workflow or dedicated Syntect-only job is committed yet.

### Independent review findings and resolution (2026-12-20)

The independent reviews of the integrated branch (rounds 1 and 2) reported the following; all findings are resolved with the remaining documented limitations noted.

- **High — streamed frontmatter synthesized on suffix append:** fixed. Frontmatter is scanned only at absolute document offset zero, closed synthetic frontmatter is never spliced from a suffix parse, and split-point/small-append tests were added.
- **High — Markdown append guard routed HTML through Markdown:** fixed. The tail heuristic applies only to Mordant Markdown, HTML appends stay on the HTML parser, and native Markdown retains its footnote-only whole-parse path.
- **High — unclosed frontmatter dropped body in export/harness:** fixed. Shared `scan_frontmatter`/closed-candidate eligibility is applied before registering Mordant's `meta` extension in native, export, outline, lint and chunk paths; unclosed/non-YAML blocks stay ordinary Markdown.
- **Medium — fenced/setext/header-only table ranges:** fixed. Fences are bounded by their containing block/closure metadata (`CodeBlock::fence_closed`), multiline setext ranges include the underline, and header-only GFM tables include the delimiter; tests cover nested quotes/lists and following siblings.
- **Medium — math rendered synchronously with unbounded cache:** fixed. Conversion runs on GPUI background tasks via a Lace-owned shared `KatexContext` and uncached `katex-rs` `render_to_string` (same 0.4.1 engine already locked through Mordant, avoiding published Mordant's unbounded cache), with 16 KiB TeX / 256 KiB MathML caps, panic/validation bounds, a bounded validated single-parse layout-model LRU (128 entries / 4 MiB), a bounded keyed scheduler (`MAX_PENDING_MATH_CONVERSIONS = 64`, `MAX_CONCURRENT_MATH_CONVERSIONS = 2`, identical-request coalescing, dead/superseded dropping), generation guards, typography/colors applied at element build time, and plain literal TeX while pending / subtle marker only on completed errors; live nodes retain their model outside the LRU while displayed.
- **Medium — Mermaid renders queue unbounded work and retain outside cache:** fixed. GPUI diagram cards trust `CodeBlock::fence_closed()` (container-aware fallback for native/list/quote blocks), precheck source size before enqueue, use a bounded pending queue (`MAX_PENDING_DIAGRAM_RENDERS = 64`) with per-entity coalescing and at most 2 worker tasks that drop dead/superseded requests before taking a render slot, cache one shared per-key outcome+`Arc<Image>` payload (`Arc<RenderedDiagram>`) reused by duplicate cards, and enforce SVG (`MAX_DIAGRAM_SVG_BYTES = 2 MiB`) and error-message (`MAX_DIAGRAM_ERROR_BYTES = 1 KiB`) caps; Diagram/Source toggle is click-tested. Live cards retain their current shared payload outside the LRU until replaced/dropped, and hidden/removed cards rely on GPUI dropping keyed state (documented).
- **Medium — default export and live-view URL policy differed:** fixed. Shared `MediaPolicy` drives both GPUI views and export; GPUI overrides compose with policy by default and explicit unfiltered overrides were added; export checks decoded destinations and emits text/alt only for blocked destinations.
- **Medium — headless feature/outline/chunker semantics:** fixed. Chunker classification is derived from Lace's configured AST (respecting GFM off/frontmatter eligibility), outline decodes entities/soft breaks and returns full heading spans, and linter/chunker wrappers share the configured parser policy.
- **Medium — reused `MarkdownView` ID froze parser settings:** fixed. Keyed-state identity includes view ID, backend and every `MordantOptions` field; source updates with unchanged config retain state while parser-setting changes reinitialize.
- **Medium — export theme registration is an unbounded global side effect:** fixed at the Lace boundary with documented upstream limitation. Registration is on-demand (skipped with no code blocks or highlighting off), content-hash named, cached by normalized theme data, and capped at `MAX_REGISTERED_EXPORT_THEMES = 32` distinct palettes with a deterministic `ExportErrorKind::ThemeRegistration` beyond the cap while same-palette cache hits succeed. Palettes already registered remain in Mordant's process-global registry because published Mordant has no removal API (bounded/removable upstream registry remains a follow-up).
- **Low — root headless flags required a GPUI backend:** fixed. `mordant-export` and `mordant-harness` depend only on `lace-markdown`; `lace_gpui::markdown` gates GPUI re-exports on `mordant`.
- **Low — frontmatter/native chat accessibility:** fixed. Native chat segments render in an accessible `Role::Group` with stored/plain-text label; frontmatter cards now have keyed `FrontmatterCardState`, pointer + Enter/Space keyboard activation, `Role::Group`/`Role::Button` labels with counts/action state, per-entry/source labels, a Show all disclosure for compact cards, and a Fields/Source toggle with literal fallback preserved.
- **Test/performance gaps found by follow-up corpus and benchmark review:** fixed. Added CommonMark 0.31.2 (652 examples) + GFM 0.29 extension (24 examples) fixtures/invariants, representative streaming split tests, and an ignored 50 KB append benchmark; fixed all 9 previously xfailed CommonMark span gaps (tab-indented code padding, definition/paragraph/list spans, multiline code-span segments) and the task-list `[x]` whole-parse trigger. Round-2 adds an exhaustive public-state probe over all 15,470 char-boundary splits of the 652 examples with 0 mismatches. Final result: corpus has zero panics/fallback/span-invariant failures; round-2 release benchmark measured Mordant 56.65 ms vs native 88.13 ms (0.643x, −35.7%; per-append 0.750x; 4 full parses vs 99 baseline), passing the ≤10% promotion criterion.

### Round-2 independent review findings and resolution (2026-12-20)

The second independent review re-verified the three prior high-priority repros as fixed and reported the following additional findings; all are resolved (remaining limitations noted).

- **High — leading indentation lost when a Mordant append has no reusable last-block span:** fixed. Such appends parse the whole document (preserving leading whitespace and block kinds); public-state regression tests cover `" "` + `"   ***\\n"`, tab-split CommonMark example 1, headings/fences/lists and repeated tiny appends. The exhaustive ignored public-state probe over all 15,470 char-boundary splits of the 652 CommonMark examples found 0 streamed-vs-full mismatches.
- **High — nested list fence range reconstruction repeated ancestor work exponentially:** fixed. List-item continuation offsets are computed once per item/source position and memoized for the parse; depth 32/64 nested fence tests complete within a call budget and return exact ranges.
- **Medium — partial raw-HTML append split earlier blocks:** fixed. Raw-HTML boundary changes (tails containing `<`/`>`, partial/open tags/comments/raw-HTML openings) and list-boundary merges trigger whole-document parse for Mordant Markdown in both `raw_html` modes; `"a\\n</p"` + `"re>\\n"` and tag/comment/list split tests match full parsing.
- **Medium — bare-CR frontmatter scanner/parser mismatch:** fixed. Both `gpui-base` and pure `config::scan_frontmatter` accept LF/CRLF lines only, matching published Mordant; bare-CR/mixed fixtures stay ordinary text with no synthetic or duplicate card while valid CRLF frontmatter still works.
- **Medium — AST chunk ranges could corrupt reassembled Markdown:** fixed. Headless chunks use AST/line-aware ranges/text: required indentation and fenced-code/heading context are preserved, link-reference definitions are skipped, and each raw chunk reparses to its reported kind (including CRLF/UTF-8, nested lists/quotes, default and `core_only` features).
- **Medium — headless escape/entity decoding diverged from native live parsing:** fixed. A shared single-pass non-recursive decoder (`decode.rs`) matches native visible-text behavior (escaped entities stay literal), export policy checks and href/src emission use the same canonical decoded destination, and generated footnote anchors/backlinks are explicitly exempt from `allow_fragments(false)` with tests and docs.
- **Medium — export math used published Mordant's unbounded process-global cache:** fixed. Export uses Lace's bounded KaTeX renderer (`math_render.rs`: shared `KatexContext`, uncached direct `katex-rs` rendering, 64-entry FIFO cache, 16 KiB source / 256 KiB output caps, caught failures/size rejections as escaped `katex-error` spans) and registers no Mordant math renderer extensions; no katex/Mordant types leak into the public API.
- **Medium — export theme registry remained unbounded for distinct palettes:** fixed at the Lace boundary. `MAX_REGISTERED_EXPORT_THEMES = 32` caps distinct palette registrations with deterministic `ThemeRegistration` errors past the cap, concurrent calls and same-palette cache hits are tested, and the remaining upstream no-removal process-lifetime limitation is documented with a TODO.
- **Medium — outline built a full `LineIndex` per heading:** fixed. One `LineIndex` is shared across an outline request; a 1000-heading test covers CRLF/setext/exact ranges.
- **Low — chunker-only feature pulled Mordant's chunker/Mermaid/Syntect stack:** fixed. The `chunker` feature no longer enables `mordant/chunker`; `cargo tree` confirms no Mermaid/Syntect dependency in chunker-only builds and chunker tests pass.
- **Medium — filtered image callbacks ran before input validation and left returned resources unchecked:** fixed. `MarkdownView::image_source` rejects policy-blocked inputs before invoking the callback, validates returned structured `Resource` URI/Path/Embedded locations, documents opaque custom/preloaded payloads as callback-owned, and adds a structured `image_resource` rewrite API with tests.
- **Medium — GPUI math work lacked bounded scheduling/coalescing and live-retention clarity:** fixed. A per-app bounded keyed scheduler (`MAX_PENDING_MATH_CONVERSIONS = 64`, `MAX_CONCURRENT_MATH_CONVERSIONS = 2`) coalesces identical pending/active requests, drops dead/superseded waiters before conversion, broadcasts results, and documents that displayed nodes retain their model outside the bounded layout LRU while live.
- **Medium — Mermaid cards built per-card image payloads and lacked per-result caps:** fixed. The LRU stores one shared per-key `Arc<RenderedDiagram>` carrying the capped outcome and one `Arc<Image>` shared by all duplicate cards, with byte accounting including outcome+image, `MAX_DIAGRAM_SVG_BYTES = 2 MiB` and `MAX_DIAGRAM_ERROR_BYTES = 1 KiB`, documented live-card retention, and identity/eviction/cap tests.

Docs (`README.md`, `docs/ARCHITECTURE.md`, `docs/QUICKREF.md`, `CHANGELOG.md`, this plan) were updated alongside these fixes; default remains `markdown-rs` (opt-in) pending explicit promotion decision and feature-matrix CI.

---

## 20. Definition of done for initial Mordant integration

**Status (2026-12-20):** the opt-in implementation covers core/GFM/footnotes/frontmatter/math rendering, source spans, streaming/theme/export/harness, and Mermaid/GPUI/math surfaces; documentation is updated; all independent-review findings (rounds 1 and 2) are resolved, including frontmatter disclosure/accessibility, streaming parity, and bounded async math/Mermaid work. Lace now depends on published Mordant 0.13.0 and uses its `register_syntect_theme` and `render_mermaid_svg` helpers directly. The CommonMark/GFM corpus passes with zero panics/fallback/span-invariant failures, the exhaustive public-state split probe found 0 mismatches, and the 50 KB append-reparse benchmark passes (0.643x native time, −35.7%). Still open before the initial integration is complete: feature-matrix CI, isolated highlighter/token-color snapshots and broader math UI fixtures, an explicit promotion decision, and upstream Mordant follow-ups (bounded/removable theme registry, diagram HTML stray `</div>`, optional bounded/uncached math conversion). Deferred extensions and resvg/raster fallback remain intentionally out of scope; default remains `markdown-rs`. Remaining documented limits: registered export palettes persist in Mordant's process-global registry after the 32-palette cap, live math/diagram state retains its current payload outside bounded caches until replaced/dropped, opaque custom image payloads are callback-owned, and export math uses a 64-entry FIFO cache.

- `mordant` feature is opt-in; default build and `markdown-rs` path remain unchanged.
- A document can be rendered with Mordant backend in native GPUI `TextView` with:
  - core Markdown, GFM tables/tasks/strikethrough/link policy;
  - footnotes, frontmatter, inline/block math;
  - inline code and fenced code styling shared with chat.
- Selection, source copy, hit-testing and scroll/reveal map correctly to source for all supported nodes, including Unicode/CJK/emoji and CRLF/LF.
- Streaming append works without losing blocks, selection or source correctness; footnotes/reference definitions use whole-document parse safely; Mermaid remains source while streaming.
- Chat-specific blocks render as native GPUI segments, not Markdown syntax.
- Lace `SyntaxPalette` drives both GPUI `HighlightTheme` and Mordant/Syntect themes; imported themes produce warnings; all 37 curated themes are contrast-checked.
- Interactive highlighter works via Tree-sitter (preferred) or Syntect fallback; unknown languages and disabled highlighter degrade cleanly.
- Mermaid diagrams render lazily from closed `mermaid` code blocks as themed standalone SVG, with async caching, theme invalidation, Diagram/Source toggle, copy, and error fallback; no synchronous diagram engine in parse path.
- Export/headless path uses the same options/palette and is compiled separately from minimal interactive builds.
- Feature-matrix tests, span/streaming/theme/security/UI tests pass; documentation updated; branches pushed after API review.
